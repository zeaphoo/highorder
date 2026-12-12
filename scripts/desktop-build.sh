#!/usr/bin/env bash
# Build the desktop shell, with the web client it shows inside it.
#
# `docs/desktop.md` §6: the window's content is `apps/webapp/dist`, carried as a
# Tauri resource. Building the client first is what keeps the two halves one
# build; a stale dist would still launch and render the previous client.
#
# Usage:
#   scripts/desktop-build.sh            # installers via `cargo tauri build`
#   scripts/desktop-build.sh --no-bundle # just target/release/highorder-desktop
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

# `cargo tauri` is installed by rustup's bin directory on most machines; a
# non-login shell does not always have it on PATH.
export PATH="$HOME/.cargo/bin:$PATH"

pnpm build:webapp

if [[ "${1:-}" == "--no-bundle" ]] || ! command -v cargo-tauri >/dev/null 2>&1; then
    if ! command -v cargo-tauri >/dev/null 2>&1; then
        echo "cargo-tauri is not installed; building the binary only." >&2
        echo "install it with: cargo install tauri-cli --version '^2'" >&2
    fi
    cargo build -p highorder_desktop --release
    exit 0
fi

cargo tauri build
