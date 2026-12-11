#!/usr/bin/env bash
# Which specification sections have executable cases?
#
# Every case under the three corpora starts with `// spec: <file>.md §n`.
# This script fails when a case forgets the tag, when it points at a document
# that does not exist, or when a section in `spec-coverage.required` has fewer
# cases than its minimum. It also prints the count per section.
#
#   scripts/spec-coverage.sh          # report and check (intended for CI)
#   scripts/spec-coverage.sh --check  # same, kept for the CI spelling
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
corpora=(semantics compile_errors runtime_errors pages http services serve)

required_file="$root/scripts/spec-coverage.required"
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

        file_name="${spec%% *}"
        if [ ! -f "$root/docs/hola/$file_name" ]; then
            echo "unknown spec document in ${file#"$root"/}: $spec" >&2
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

if [ ! -f "$required_file" ]; then
    echo "missing required-section list: ${required_file#"$root"/}" >&2
    exit 1
fi

required=0
while IFS=$'\t' read -r spec minimum; do
    case "$spec" in
        ''|'#'*) continue ;;
    esac

    if ! [[ "$minimum" =~ ^[0-9]+$ ]]; then
        echo "invalid minimum for $spec: $minimum" >&2
        missing=$((missing + 1))
        continue
    fi

    count="${counts["$spec"]:-0}"
    if [ "$count" -lt "$minimum" ]; then
        echo "coverage gap: $spec has $count case(s), needs at least $minimum" >&2
        missing=$((missing + 1))
    fi
    required=$((required + 1))
done < "$required_file"

if [ "$missing" -ne 0 ]; then
    echo "$missing coverage problem(s)" >&2
    exit 1
fi

echo "required sections: $required (all at minimum)"
