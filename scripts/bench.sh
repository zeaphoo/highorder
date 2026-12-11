#!/usr/bin/env bash
#
# Benchmark entry points. Criterion keeps results under target/criterion, so a
# baseline is local to this checkout/machine unless CI uploads it.
#
#   scripts/bench.sh check          compile every bench without running it
#   scripts/bench.sh save NAME      run and save a criterion baseline
#   scripts/bench.sh compare NAME   run against a saved baseline
set -euo pipefail

cd "$(dirname "$0")/.."

crates=(hola_parser hola_compiler hola_vm)
mode="${1:-check}"

case "$mode" in
    check)
        cargo bench --workspace --no-run
        ;;
    save|compare)
        name="${2:-local}"
        flag=--save-baseline
        [ "$mode" = compare ] && flag=--baseline

        for crate in "${crates[@]}"; do
            cargo bench -p "$crate" -- "$flag" "$name"
        done
        ;;
    *)
        echo "usage: scripts/bench.sh [check|save NAME|compare NAME]" >&2
        exit 2
        ;;
esac
