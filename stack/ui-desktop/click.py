# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Open a real window with examples/click.rs on Windows and use it as a person does: click its button twice with the
mouse, then the X in its title bar. First the app sends its page a message, which must not count as a click, and the
page tries to leave for another site. The window fills the screen before the clicks, and has to stay that way when the
app calls `focus`. The mouse pointer is taken for a moment and put back. Then examples/window.rs changes the size and
the colours of its own window, and has to hear of each.

    python -B stack/ui-desktop/click.py
"""

from ctypes import wintypes
from pathlib import Path
import ctypes
import http.server
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time

from test import CRATES, HERE
from test import window as change_window

ON_TOP, KEEP_PLACE_AND_SIZE = -1, 0x3
MAXIMIZE = 3
ROOT = 2
HIT_TEST, CLOSE_BUTTON = 0x84, 20
LEFT_DOWN, LEFT_UP = 0x2, 0x4
WANTED = ["message: whole, the user did nothing yet", "mouse: Clicked 1 times", "mouse: Clicked 2 times", "closed"]


def build(directory):
    flags = ["rustc", "--edition=2024", "-Dwarnings", "-L", str(directory)]
    for folder, name in CRATES:
        target = directory / f"lib{name}.rlib"
        subprocess.run([*flags, "--crate-type=rlib", "--crate-name", name, HERE.parent / folder / "src/lib.rs",
                        "-o", target], check=True)
        flags.extend(["--extern", f"{name}={target}"])
    for example in ("click", "window"):
        subprocess.run([*flags, HERE / f"examples/{example}.rs", "-o", directory / f"{example}.exe"], check=True)
    return directory / "click.exe"


def system():
    """user32, with the types of what is called here. This process counts in real pixels, as the page does."""
    user = ctypes.WinDLL("user32", use_last_error=True)
    window, number = wintypes.HWND, ctypes.c_int
    user.FindWindowW.restype = user.WindowFromPoint.restype = user.GetAncestor.restype = window
    user.FindWindowW.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR]
    user.WindowFromPoint.argtypes = [wintypes.POINT]
    user.GetAncestor.argtypes = [window, wintypes.UINT]
    user.GetWindowThreadProcessId.argtypes = [window, ctypes.POINTER(wintypes.DWORD)]
    user.ClientToScreen.argtypes = [window, ctypes.POINTER(wintypes.POINT)]
    user.GetWindowRect.argtypes = [window, ctypes.POINTER(wintypes.RECT)]
    user.SetWindowPos.argtypes = [window, window, number, number, number, number, wintypes.UINT]
    user.ShowWindow.argtypes = [window, number]
    user.IsZoomed.argtypes = [window]
    user.SendMessageW.argtypes = [window, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
    user.SendMessageW.restype = ctypes.c_ssize_t
    user.mouse_event.argtypes = [wintypes.DWORD, wintypes.DWORD, wintypes.DWORD, wintypes.DWORD, ctypes.c_size_t]
    user.mouse_event.restype = None
    user.SetProcessDpiAwarenessContext.argtypes = [wintypes.HANDLE]
    user.SetProcessDpiAwarenessContext(-4)
    return user


def click(user, window, x, y):
    """Clicks there, but only if `window` is what the user would hit."""
    user.SetCursorPos(x, y)
    time.sleep(0.1)
    at = wintypes.POINT()
    user.GetCursorPos(ctypes.byref(at))
    if (at.x, at.y) != (x, y) or user.GetAncestor(user.WindowFromPoint(at), ROOT) != window:
        raise SystemExit(f"click: the mouse was moved, or another window is in front at {x},{y}")
    user.mouse_event(LEFT_DOWN, 0, 0, 0, 0)
    user.mouse_event(LEFT_UP, 0, 0, 0, 0)


def close_button(user, window):
    """The middle of the X, which the window itself knows."""
    edge = wintypes.RECT()
    user.GetWindowRect(window, ctypes.byref(edge))
    y = edge.top + 16
    hits = [x for x in range(edge.left, edge.right)
            if user.SendMessageW(window, HIT_TEST, 0, (y & 0xFFFF) << 16 | x & 0xFFFF) == CLOSE_BUTTON]
    if not hits:
        raise SystemExit("click: the window has no X")
    return hits[len(hits) // 2], y


class Site(http.server.BaseHTTPRequestHandler):
    """A site of this computer that writes down what it is asked for."""
    asked = []

    def do_GET(self):
        self.asked.append(self.path)
        self.send_error(404)

    def log_message(self, *_):
        pass


def heard(running):
    """The next line of the program, which is ended when it takes too long."""
    line = running.stdout.readline().strip()
    if not line:
        raise SystemExit("click: the program stopped, or did not answer in time")
    return line


def use(user, running):
    """Every line the program printed."""
    lines = [heard(running)]
    x, y = map(int, heard(running).split())
    window, owner = user.FindWindowW("OpenRattleWebView", "Click"), wintypes.DWORD()
    user.GetWindowThreadProcessId(window, ctypes.byref(owner))
    if owner.value != running.pid:
        raise SystemExit("click: the program's window was not found")
    # A program that another one starts may open its window behind the one in use.
    user.SetWindowPos(window, ON_TOP, 0, 0, 0, 0, KEEP_PLACE_AND_SIZE)
    user.ShowWindow(window, MAXIMIZE)
    time.sleep(0.3)
    page = wintypes.POINT(0, 0)
    user.ClientToScreen(window, ctypes.byref(page))
    for _ in range(2):
        click(user, window, page.x + x, page.y + y)
        lines.append(heard(running))
        if not user.IsZoomed(window):
            raise SystemExit("click: `focus` made a window smaller that filled the screen")
    click(user, window, *close_button(user, window))
    return lines + running.stdout.read().splitlines()


def main():
    if sys.platform != "win32":
        raise SystemExit("click: this test is for Windows")
    work = Path(tempfile.mkdtemp())
    user, before = system(), wintypes.POINT()
    site = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site)
    threading.Thread(target=site.serve_forever, daemon=True).start()
    try:
        program = build(work)
        user.GetCursorPos(ctypes.byref(before))
        # WebView2 keeps its files under this folder; they go with the test.
        home = {**os.environ, "LOCALAPPDATA": str(work)}
        command = [program, f"http://127.0.0.1:{site.server_port}/"]
        with subprocess.Popen(command, stdout=subprocess.PIPE, text=True, env=home) as running:
            late = threading.Timer(30, running.kill)
            late.start()
            try:
                lines = use(user, running)
                running.wait()
            finally:
                late.cancel()
                running.kill()
                user.SetCursorPos(before.x, before.y)
        change_window(work, home)
    finally:
        # WebView2's own processes end a little after the program, and hold their files until then.
        for _ in range(50):
            shutil.rmtree(work, ignore_errors=True)
            if not work.exists():
                break
            time.sleep(0.2)
    if running.returncode or lines != WANTED or Site.asked:
        raise SystemExit(f"click: exit {running.returncode}\n{lines}\nthe site was asked for {Site.asked}")
    print("desktop window on Windows: two clicks of the mouse reached the app, and its X closed it")


if __name__ == "__main__":
    main()
