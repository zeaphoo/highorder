//! The Hola parser for the browser.
//!
//! `packages/codemirror-hola` used to carry a lezer grammar of its own. It
//! drifted three syntax generations behind the parser before anyone noticed,
//! because a grammar in a package cannot fail a Rust build. This crate is the
//! replacement: the one parser in this repository, compiled to
//! `wasm32-unknown-unknown`, so the editor's tree and the runtime's tree come
//! from the same code.
//!
//! ```text
//! packages/codemirror-hola ──▶ hola_wasm.wasm ──▶ hola_parser
//!        (lezer tree + lint)                     (the authority)
//! ```
//!
//! # The interface is three functions over a `u32` blob
//!
//! No `wasm-bindgen`: the output is a flat node table (see [`tree`]), which a
//! `Uint32Array` over the module's memory reads directly. That keeps this
//! crate's dependency list to the parser alone, and the build to
//! `cargo build --target wasm32-unknown-unknown --release`.
//!
//! ```text
//! hola_alloc(len) -> ptr          memory to copy the source into
//! hola_parse(ptr, len) -> ptr     a blob; its first u32 is its own length
//! hola_free(ptr, len)             release either
//! hola_names_ptr() / hola_names_len()   the node kind names, '\n' separated
//! ```
//!
//! # Offsets are UTF-8 bytes
//!
//! Every `start`/`end` in the blob is a **byte** offset into the UTF-8 source,
//! because that is what `hola_parser` records and what slicing a Rust `&str`
//! means. CodeMirror positions are UTF-16 code units — a JavaScript string
//! index — so the JavaScript side has to convert, which it does once per parse
//! by walking the decoded string and summing `TextEncoder` lengths. Getting this
//! wrong is invisible on ASCII and wrong on everything else, so it is a test in
//! `packages/codemirror-hola` and not a comment here.
//!
//! # Testability
//!
//! Everything which decides anything lives in [`tree`] and is covered by
//! `cargo test`. The `extern "C"` functions below only move bytes, so the
//! browser is not where the logic is debugged.

pub mod tree;

use std::sync::OnceLock;

/// Memory for the caller to copy a source string into.
///
/// The length is the caller's to remember: the pointer it gets back must be
/// released with the same length ([`hola_free`]).
#[no_mangle]
pub extern "C" fn hola_alloc(len: usize) -> *mut u8 {
    let mut buffer = Vec::<u8>::with_capacity(len);
    let pointer = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    pointer
}

/// Release memory from [`hola_alloc`] or from [`hola_parse`].
///
/// # Safety
///
/// `pointer` and `len` must be exactly what they were when the block was
/// allocated.
#[no_mangle]
pub unsafe extern "C" fn hola_free(pointer: *mut u8, len: usize) {
    if pointer.is_null() {
        return;
    }

    drop(Vec::from_raw_parts(pointer, 0, len));
}

/// Parse a source string into the blob [`tree::encode`] describes.
///
/// The returned pointer owns `total_len` bytes of a capacity-`total_len` vector,
/// so the caller releases it with `hola_free(pointer, total_len)` after reading
/// the first `u32` (the total length).
///
/// # Safety
///
/// `pointer`/`len` must describe a valid UTF-8 block, as written by the caller
/// into memory from [`hola_alloc`].
#[no_mangle]
pub unsafe extern "C" fn hola_parse(pointer: *const u8, len: usize) -> *mut u8 {
    let source = match std::str::from_utf8(std::slice::from_raw_parts(pointer, len)) {
        Ok(source) => source,
        Err(_) => "",
    };

    let blob = tree::encode(&tree::parse(source));
    let total = blob.len();
    let mut blob = blob;
    let pointer = blob.as_mut_ptr();
    debug_assert_eq!(blob.capacity(), total);
    std::mem::forget(blob);
    pointer
}

/// The node kind names, in id order, separated by `\n`.
///
/// The JavaScript side builds its lezer node types from this, so the ids and
/// the names cannot disagree.
#[no_mangle]
pub extern "C" fn hola_names_ptr() -> *const u8 {
    names().as_ptr()
}

/// The length of [`hola_names_ptr`].
#[no_mangle]
pub extern "C" fn hola_names_len() -> usize {
    names().len()
}

fn names() -> &'static [u8] {
    static NAMES: OnceLock<std::string::String> = OnceLock::new();

    NAMES.get_or_init(|| tree::NAMES.join("\n")).as_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blob_round_trips_through_the_abi() {
        let source = "Program { a: 1 }\n";

        unsafe {
            let input = hola_alloc(source.len());
            std::ptr::copy_nonoverlapping(source.as_ptr(), input, source.len());

            let output = hola_parse(input, source.len());
            hola_free(input, source.len());

            let total =
                u32::from_le_bytes(std::slice::from_raw_parts(output, 4).try_into().unwrap())
                    as usize;
            let blob = std::slice::from_raw_parts(output, total).to_vec();
            hola_free(output, total);

            let nodes = u32::from_le_bytes(blob[4..8].try_into().unwrap());

            assert_eq!(blob.len(), total);
            assert!(nodes > 0);
            // No diagnostic: the source parses.
            assert_eq!(u32::from_le_bytes(blob[8..12].try_into().unwrap()), 0);
        }
    }

    #[test]
    fn invalid_utf8_is_an_empty_document() {
        let bytes = [0xffu8, 0xfe];

        unsafe {
            let output = hola_parse(bytes.as_ptr(), bytes.len());
            let total =
                u32::from_le_bytes(std::slice::from_raw_parts(output, 4).try_into().unwrap())
                    as usize;
            let blob = std::slice::from_raw_parts(output, total).to_vec();
            hola_free(output, total);

            // One node: the document.
            assert_eq!(u32::from_le_bytes(blob[4..8].try_into().unwrap()), 1);
        }
    }

    #[test]
    fn the_names_come_out_in_id_order() {
        let names = std::str::from_utf8(names()).expect("utf-8");
        let split = names.split('\n').collect::<Vec<_>>();

        assert_eq!(split.len(), tree::NAMES.len());
        assert_eq!(split[0], "Document");
        assert_eq!(split[split.len() - 1], "Unknown");
    }
}
