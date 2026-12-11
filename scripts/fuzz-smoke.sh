#!/usr/bin/env bash
#
# Short fuzz smoke for CI. Each target gets FUZZ_SECONDS (default 15) seconds;
# a crash is copied to fuzz/artifacts by libFuzzer and fails this script.
#
# Requires nightly + `cargo install cargo-fuzz`.
set -euo pipefail

cd "$(dirname "$0")/.."

seconds="${FUZZ_SECONDS:-15}"

for target in tokenize parse compile regex vm; do
    echo "== fuzz: $target (${seconds}s)"
    cargo +nightly fuzz run "$target" -- -max_total_time="$seconds" -rss_limit_mb=2048
done
