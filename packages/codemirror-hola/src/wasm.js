// The Hola parser, compiled to WebAssembly.
//
// There is one parser in this repository: `crates/hola_parser`, the same code
// the compiler and the runtime use. `crates/hola_wasm` compiles it for the
// browser and hands back a flat node table, which is exactly the shape
// CodeMirror's `Tree.build` reads. The editor therefore highlights what the
// runtime would actually accept — the lezer grammar this replaces had drifted
// three syntax generations behind before anyone noticed.
//
// The ABI is three `extern "C"` functions over a `u32` blob (see
// `crates/hola_wasm/src/lib.rs`), so there is no wasm-bindgen and no glue code
// to keep in step:
//
//   hola_alloc(len) -> ptr            memory for the source
//   hola_parse(ptr, len) -> ptr       a blob; its first u32 is its own length
//   hola_free(ptr, len)               release either
//   hola_names_ptr() / hola_names_len()   node kind names, '\n' separated
//
// # Offsets
//
// Every offset in the blob is a **UTF-8 byte** offset, because that is what a
// span is on the Rust side. CodeMirror counts **UTF-16 code units** (a
// JavaScript string index). `byteToUtf16` converts once per parse; the
// difference is invisible on ASCII and wrong on everything else.

const BLOB_HEADER = 16
const NODE_SIZE = 16
const DIAGNOSTIC_SIZE = 12

/**
 * Load the module and wrap it.
 *
 * @param {string|URL|ArrayBuffer} source where the `.wasm` is, or its bytes
 * @returns {Promise<HolaWasm>}
 */
export async function loadHolaWasm(source) {
    const module =
        source instanceof ArrayBuffer || source instanceof Uint8Array
            ? await WebAssembly.instantiate(source, {})
            : await WebAssembly.instantiateStreaming(fetch(source), {})

    return new HolaWasm(module.instance)
}

export class HolaWasm {
    constructor(instance) {
        this.exports = instance.exports
        this.memory = this.exports.memory

        // Ask for the names before reading the buffer: the call allocates, and
        // an allocation can grow memory, which detaches every view of it.
        const pointer = this.exports.hola_names_ptr()
        const length = this.exports.hola_names_len()

        this.names = new TextDecoder()
            .decode(new Uint8Array(this.memory.buffer, pointer, length))
            .split('\n')
    }

    /**
     * Parse a source string.
     *
     * @param {string} source
     * @returns {{ nodes: {kind: number, from: number, to: number, extent: number}[],
     *             diagnostics: {from: number, to: number, message: string}[] }}
     *   `from`/`to` are UTF-16 offsets, ready for CodeMirror.
     */
    parse(source) {
        const input = new TextEncoder().encode(source)
        const pointer = this.exports.hola_alloc(input.length)

        // The view has to be taken after `hola_alloc`: it may have grown memory.
        new Uint8Array(this.memory.buffer, pointer, input.length).set(input)

        const blob = this.exports.hola_parse(pointer, input.length)
        this.exports.hola_free(pointer, input.length)

        const view = new DataView(this.memory.buffer)
        const total = view.getUint32(blob, true)
        const nodeCount = view.getUint32(blob + 4, true)
        const diagnosticCount = view.getUint32(blob + 8, true)
        const messageBytes = view.getUint32(blob + 12, true)

        const decode = byteToUtf16(source)

        const nodes = []
        for (let index = 0; index < nodeCount; index++) {
            const at = blob + BLOB_HEADER + index * NODE_SIZE
            nodes.push({
                kind: view.getUint32(at, true),
                from: decode(view.getUint32(at + 4, true)),
                to: decode(view.getUint32(at + 8, true)),
                extent: view.getUint32(at + 12, true),
            })
        }

        const pool = blob + BLOB_HEADER + nodeCount * NODE_SIZE + diagnosticCount * DIAGNOSTIC_SIZE
        const diagnostics = []
        const text = new TextDecoder()

        for (let index = 0; index < diagnosticCount; index++) {
            const at = blob + BLOB_HEADER + nodeCount * NODE_SIZE + index * DIAGNOSTIC_SIZE
            const offset = view.getUint32(at + 8, true)
            const next =
                index + 1 < diagnosticCount
                    ? view.getUint32(at + DIAGNOSTIC_SIZE + 8, true)
                    : messageBytes

            diagnostics.push({
                from: decode(view.getUint32(at, true)),
                to: decode(view.getUint32(at + 4, true)),
                message: text.decode(new Uint8Array(this.memory.buffer, pool + offset, next - offset)),
            })
        }

        this.exports.hola_free(blob, total)

        return { nodes, diagnostics }
    }
}

/**
 * A byte offset to a UTF-16 offset, for one source string.
 *
 * Builds the table once: the offsets a parse reports are scattered, and a
 * linear scan per lookup would make a large file quadratic.
 *
 * @param {string} source
 * @returns {(byte: number) => number}
 */
export function byteToUtf16(source) {
    // Byte length of each code point, in code units as well: a code point above
    // the basic plane is two UTF-16 units.
    const utf8 = new TextEncoder()
    const bytes = [0]
    const units = [0]

    let byte = 0
    let unit = 0

    for (const character of source) {
        byte += utf8.encode(character).length
        unit += character.length

        bytes.push(byte)
        units.push(unit)
    }

    return (offset) => {
        // The common case: a blob offset landing exactly on a character
        // boundary, which is every offset the parser reports.
        let low = 0
        let high = bytes.length - 1

        while (low <= high) {
            const middle = (low + high) >> 1

            if (bytes[middle] === offset) return units[middle]
            if (bytes[middle] < offset) low = middle + 1
            else high = middle - 1
        }

        // Not on a boundary: report the character it is inside, rather than
        // dropping the node.
        return units[Math.max(0, high)]
    }
}
