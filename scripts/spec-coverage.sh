#!/usr/bin/env bash
# Which specification sections have executable cases?
#
# Every case under the three corpora starts with `// spec: <file>.md §n`.
# This script is the cheap half of the coverage gate: it fails when a case
# forgets the tag, and prints how many cases each section has. Whether a
# section *should* have a case is `docs/hola/roadmap.md`'s decision, not this
# script's.
#
#   scripts/spec-coverage.sh          # report, fail on a missing tag
#   scripts/spec-coverage.sh --check  # same, intended for CI
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
corpora=(semantics compile_errors runtime_errors)

missing=0
total=0
declare -A counts=()

for corpus in "${corpora[@]}"; do
    directory="$root/crates/highorder_core/tests/$corpus"

    if [ ! -d "$directory" ]; then
        continue
    fi

    while IFS= read -r -d '' file; do
        total=$((total + 1))
        spec="$(sed -n 's|^// spec:[[:space:]]*||p' "$file" | head -n 1)"

        if [ -z "$spec" ]; then
            echo "missing // spec: ${file#"$root"/}" >&2
            missing=$((missing + 1))
            continue
        fi

        current="${counts["$spec"]:-0}"
        counts["$spec"]=$((current + 1))
    done < <(find "$directory" -maxdepth 1 -name '*.hola' -print0 | sort -z)
done

echo "executable cases: $total"

while IFS= read -r spec; do
    printf '  %3d  %s\n' "${counts["$spec"]}" "$spec"
done < <(printf '%s\n' "${!counts[@]}" | sort)

if [ "$missing" -ne 0 ]; then
    echo "$missing case(s) have no // spec: tag" >&2
    exit 1
fi
