#!/usr/bin/env python3
"""Find or close an X11 window by title, for `scripts/desktop-smoke.sh`.

There is no `xdotool` in every CI image and no Tauri driver yet, so this uses
the Xlib the window system already has: enumerate windows, match a substring of
the title, then send `WM_DELETE_WINDOW` — the same thing a title-bar × does.

    desktop-x11.py wait  <substring> [timeout-seconds]
    desktop-x11.py close <substring> [timeout-seconds]

`DISPLAY` is honoured; under `xvfb-run` that is already set.
"""

import ctypes
import ctypes.util
import sys
import time

X = ctypes.CDLL(ctypes.util.find_library("X11"))
X.XOpenDisplay.restype = ctypes.c_void_p
X.XInternAtom.restype = ctypes.c_ulong
X.XDefaultRootWindow.restype = ctypes.c_ulong


class ClientMessage(ctypes.Structure):
    _fields_ = [
        ("type", ctypes.c_int),
        ("serial", ctypes.c_ulong),
        ("send_event", ctypes.c_int),
        ("display", ctypes.c_void_p),
        ("window", ctypes.c_ulong),
        ("message_type", ctypes.c_ulong),
        ("format", ctypes.c_int),
        ("data", ctypes.c_long * 5),
    ]


class Event(ctypes.Union):
    _fields_ = [("xclient", ClientMessage), ("pad", ctypes.c_long * 24)]


display = ctypes.c_void_p(X.XOpenDisplay(None))
if not display:
    sys.exit("cannot open the display")


def title(window):
    value = property_of(window, b"_NET_WM_NAME") or property_of(window, b"WM_NAME") or b""
    return value.decode("utf-8", "replace")


def property_of(window, name):
    atom = ctypes.c_ulong(X.XInternAtom(display, name, 0))
    actual_type, actual_format = ctypes.c_ulong(), ctypes.c_int()
    count, remaining = ctypes.c_ulong(), ctypes.c_ulong()
    data = ctypes.POINTER(ctypes.c_ubyte)()
    status = X.XGetWindowProperty(
        display,
        ctypes.c_ulong(window),
        atom,
        0,
        1024,
        0,
        0,
        ctypes.byref(actual_type),
        ctypes.byref(actual_format),
        ctypes.byref(count),
        ctypes.byref(remaining),
        ctypes.byref(data),
    )
    if status != 0 or not data:
        return None
    value = bytes(bytearray(data[index] for index in range(count.value)))
    X.XFree(data)
    return value


def children_of(window):
    root, parent = ctypes.c_ulong(), ctypes.c_ulong()
    children, count = ctypes.POINTER(ctypes.c_ulong)(), ctypes.c_uint()
    if not X.XQueryTree(
        display,
        ctypes.c_ulong(window),
        ctypes.byref(root),
        ctypes.byref(parent),
        ctypes.byref(children),
        ctypes.byref(count),
    ):
        return []
    return [children[index] for index in range(count.value)]


def find(window, needle):
    if needle in title(window):
        return window
    for child in children_of(window):
        found = find(child, needle)
        if found:
            return found
    return None


def wait_for(needle, timeout):
    deadline = time.time() + timeout
    while time.time() < deadline:
        found = find(X.XDefaultRootWindow(display), needle)
        if found:
            return found
        time.sleep(0.2)
    return None


def main(argv):
    if len(argv) < 3:
        sys.exit(__doc__)

    command, needle = argv[1], argv[2]
    timeout = float(argv[3]) if len(argv) > 3 else 20.0

    window = wait_for(needle, timeout)
    if not window:
        sys.exit(f"no window with {needle!r} after {timeout}s")

    if command == "wait":
        print(f"window {needle!r} is up")
        return

    if command == "close":
        event = Event()
        event.xclient.type = 33  # ClientMessage
        event.xclient.send_event = 1
        event.xclient.window = window
        event.xclient.message_type = X.XInternAtom(display, b"WM_PROTOCOLS", 0)
        event.xclient.format = 32
        event.xclient.data[0] = X.XInternAtom(display, b"WM_DELETE_WINDOW", 0)
        X.XSendEvent(display, ctypes.c_ulong(window), 0, 0, ctypes.byref(event))
        X.XFlush(display)
        print(f"closed {needle!r}")
        return

    sys.exit(f"unknown command {command!r}")


if __name__ == "__main__":
    main(sys.argv)
