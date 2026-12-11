#!/usr/bin/env bash
#
# Run the unsafe-heavy crates under Miri.
#
# Miri interprets MIR and reports undefined behaviour: out-of-bounds and
# use-after-free, aliasing violations (Stacked/Tree Borrows), uninitialised
# reads, invalid values and data races. It is the check for the `unsafe` the
# runtime does contain:
#
# - `hola_bytecode::stack::AssertSync` — a `static` holding `Value` (a `!Sync`
#   type) so that out-of-bounds reads can hand out `&'static Value`;
# - `hola_vm::vm_execution` — the no-op waker (`Waker::from_raw` over a null
#   data pointer) and `Pin::get_unchecked_mut` for `VmResume`.
#
# Two tests are skipped because they are deliberately huge (50k nested values
# and a 300-deep recursion): they are stack-overflow tests, not UB tests, and
# would take hours under Miri.
#
# Requires: `rustup component add --toolchain nightly miri rust-src`.
#
# Usage: scripts/miri.sh [extra cargo-miri args]

set -euo pipefail

cd "$(dirname "$0")/.."

# Strict provenance: no int-to-pointer casts (the runtime has none).
export MIRIFLAGS="${MIRIFLAGS:--Zmiri-strict-provenance}"

run() {
    echo "== miri: $*"
    cargo +nightly miri test "$@"
}

run -p hola_core
run -p hola_bytecode -- --skip dismantles_nested_values --skip every_row_points_at_a_real_document --skip joining_and_clamping
run -p hola_compiler --lib
run -p hola_system --test system

# The wasm ABI does raw pointer allocation; Miri checks the alloc/free pair.
# The two corpus tests read files, which Miri isolation forbids by design.
run -p hola_wasm --lib -- --skip the_syntax_corpus_produces_a_tree --skip the_semantics_corpus_has_no_semantic_diagnostics

# The VM's own tests: library + every integration target, minus the deep
# recursion case which is about stack depth rather than memory safety.
run -p hola_vm --lib
for target in vm_p1 vm_p2 vm_p3 vm_p4 vm_p5 vm_values; do
    run -p hola_vm --test "$target"
done
run -p hola_vm --test vm_instructions -- --skip deep_recursion_keeps_frames_separate
run -p hola_vm --test vm_properties
