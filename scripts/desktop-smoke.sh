#!/usr/bin/env bash
# The desktop shell's smoke test: real window, real port, real close button.
#
# `docs/desktop.md` §9.5. What only this can see: the server really binds, the
# webview really opens, the launcher really appears when there is no input, and
# closing the window really stops the server instead of leaving a listener
# behind. Unit tests cover the decisions; this covers the lifecycle.
#
# Usage:
#   scripts/desktop-smoke.sh                 # target/debug binary, xvfb-run if needed
#   DESKTOP_BIN=path/to/binary scripts/desktop-smoke.sh
#
# Requirements: a built `highorder_desktop`, `curl`, `python3`, and Xvfb (the
# script re-executes itself under `xvfb-run -a` when DISPLAY is empty).
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
bin=${DESKTOP_BIN:-$root/target/debug/highorder-desktop}
x11="$root/scripts/desktop-x11.py"

if [[ -z "${DISPLAY:-}" ]]; then
    exec xvfb-run -a "$0" "$@"
fi

[[ -x "$bin" ]] || {
    echo "no binary at $bin (cargo build -p highorder_desktop)" >&2
    exit 1
}
command -v curl >/dev/null || {
    echo "curl is required" >&2
    exit 1
}

work=$(mktemp -d)
pids=()

cleanup() {
    for pid in "${pids[@]:-}"; do
        kill "$pid" 2>/dev/null || true
    done
    rm -rf "$work"
}
trap cleanup EXIT

wait_for_exit() {
    local pid=$1 limit=${2:-15}
    for _ in $(seq $((limit * 10))); do
        if ! kill -0 "$pid" 2>/dev/null; then
            wait "$pid" 2>/dev/null || return $?
            return 0
        fi
        sleep 0.1
    done
    echo "process $pid did not exit within ${limit}s" >&2
    return 1
}

expect_no_error() {
    if grep -qE '^(Error:|error:)' "$1"; then
        echo "unexpected error in $1:" >&2
        cat "$1" >&2
        exit 1
    fi
}

echo "== run: a Program gets a window =="
cat >"$work/hello.hola" <<'HOLA'
Program {
    name: "hello"
    ConsoleOut { text: "smoke" }
}
HOLA
# Keep the app's own data (recents, per-session stores) inside the sandbox.
export XDG_DATA_HOME="$work/data"
"$bin" "$work/hello.hola" >"$work/run.log" 2>&1 &
pids+=($!)
run_pid=$!
python3 "$x11" wait "hello.hola" 30 >/dev/null
python3 "$x11" close "hello.hola" >/dev/null
wait_for_exit "$run_pid"
expect_no_error "$work/run.log"
echo "   ok"

echo "== serve: an application gets a port =="
mkdir -p "$work/shop"
cat >"$work/shop/app.hola" <<'HOLA'
Page {
    name: "home"
    route: "/inbox"
    Column { Title { title: "smoke" } }
}
HOLA
"$bin" "$work/shop" --serve >"$work/serve.log" 2>&1 &
pids+=($!)
serve_pid=$!
python3 "$x11" wait "shop" 30 >/dev/null

url=$(grep -oE 'http://127\.0\.0\.1:[0-9]+' "$work/serve.log" | head -1)
[[ -n "$url" ]] || {
    echo "the server never logged a URL:" >&2
    cat "$work/serve.log" >&2
    exit 1
}
# `/inbox` is the Page the fixture declares: it proves routing, not just liveness.
status=$(curl -s -o "$work/page.json" -w '%{http_code}' "$url/inbox")
[[ "$status" == "200" ]] || {
    echo "GET $url/inbox -> $status" >&2
    cat "$work/page.json" >&2
    exit 1
}
curl -fsS "$url/_ho/api/health" >/dev/null

python3 "$x11" close "shop" >/dev/null
wait_for_exit "$serve_pid"
expect_no_error "$work/serve.log"

# The listener must be gone, not just the window: a closed session that keeps
# answering would make the next launch fail on the same port.
if curl -s --max-time 1 -o /dev/null "$url" 2>/dev/null; then
    echo "the server still answers on $url after the window closed" >&2
    exit 1
fi
echo "   ok"

echo "== launcher: no input opens the picker window =="
"$bin" >"$work/launcher.log" 2>&1 &
pids+=($!)
launcher_pid=$!
python3 "$x11" wait "选择要运行的程序" 30 >/dev/null
python3 "$x11" close "选择要运行的程序" >/dev/null
wait_for_exit "$launcher_pid"
expect_no_error "$work/launcher.log"
echo "   ok"

echo "desktop smoke: all cases passed"
