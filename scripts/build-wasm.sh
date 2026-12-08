#!/usr/bin/env bash
#
# Build the editor's parser for the browser.
#
# `crates/hola_wasm` is the one parser in this repository compiled to
# `wasm32-unknown-unknown`. `packages/codemirror-hola` loads the result and turns
# the flat node table into a CodeMirror syntax tree, so the editor highlights
# what the runtime would actually accept.
#
# No `wasm-bindgen`: the interface is three `extern "C"` functions over a `u32`
# blob, so the only requirement is the target itself:
#
#   rustup target add wasm32-unknown-unknown
#
# Usage: scripts/build-wasm.sh [--copy]
#
#   --copy   also install the artifact into packages/codemirror-hola/src, which
#            is what the package's own build script does.

set -euo pipefail

cd "$(dirname "$0")/.."

cargo build --release --target wasm32-unknown-unknown -p hola_wasm

built="target/wasm32-unknown-unknown/release/hola_wasm.wasm"
printf 'built %s (%s bytes)\n' "$built" "$(wc -c <"$built" | tr -d ' ')"

if [ "${1:-}" = "--copy" ]; then
    cp "$built" packages/codemirror-hola/src/hola_wasm.wasm
    printf 'copied to packages/codemirror-hola/src/hola_wasm.wasm\n'
fi
