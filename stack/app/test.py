# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Hot reload in a real browser: `app serve` a new app in headless Chrome.

1. hold one of the starter's scripts back, as a slow network does: the counter
   can't be pressed until the page listens, and then the first click counts;
2. click the counter of an app as it is three times;
3. edit the page before it has asked the server for changes: the edit shows;
4. edit a text node of index.html: the new text shows and the counter still
   reads three, in the same page (nothing reloaded);
5. edit the style sheet: it swaps in place and the counter stays;
6. add an element to the page: that needs a reload, which starts the counter
   over and shows the new element.

Run: python3 -B stack/app/test.py (CHROME picks the browser).
"""

import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
STACK = HERE.parent
sys.path.insert(0, str(STACK))
from chrome import Chrome  # noqa: E402


def build(out):
    """The `app` command, from the same rlibs `test.sh` builds."""
    env = {**os.environ, "STACK_OUT": str(out), "STACK_BUILD_ONLY": "1"}
    if sys.platform == "win32":
        subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", STACK / "test.ps1", "app"], check=True, env=env)
        return out / "app.exe"
    subprocess.run([STACK / "test.sh", "app"], check=True, env=env, cwd=STACK)
    program = out / "app"
    externs = []
    for name in ["http", "json", "crypto", "assets", "server", "datetime", "files", "compress", "app"]:
        externs += ["--extern", f"{name}={out / f'lib{name}.rlib'}"]
    subprocess.run(["rustc", "--edition", "2024", "-D", "warnings", "-L", out, *externs,
                    HERE / "src/main.rs", "-o", program], check=True)
    return program


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def edit(path, old, new):
    text = path.read_text(encoding="utf-8")
    assert text.count(old) == 1, f"{old!r} in {path}"
    path.write_text(text.replace(old, new), encoding="utf-8")


class Served:
    """The files of a new app, and `app serve` of them until the end of a `with`."""

    def __init__(self, program, work, name):
        subprocess.run([program, "new", name], check=True, cwd=work, stdout=subprocess.DEVNULL)
        self.command, self.work, self.site = [program, "serve", name], work, work / name

    def __enter__(self):
        port = free_port()
        self.url = f"http://127.0.0.1:{port}/"
        self.server = subprocess.Popen([*self.command, "--port", str(port)], cwd=self.work,
                                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        end = time.monotonic() + 30
        while True:
            try:
                socket.create_connection(("127.0.0.1", port), timeout=1).close()
                return self
            except OSError:
                if time.monotonic() > end:
                    self.__exit__()
                    raise
                time.sleep(0.05)

    def __exit__(self, *_):
        self.server.kill()
        self.server.wait()


BUTTON = "document.getElementById('count')?.textContent"
# The page says itself when it listens: until then its button takes no click.
DISABLED = "document.getElementById('count')?.disabled"


# The page's connection for changes is made only when the test calls connect().
HELD = """window.EventSource = class {
  constructor(url) {
    this.asked = [];
    window.connect = () => { const real = new Real(url); for (const each of this.asked) real.addEventListener(...each); };
  }
  addEventListener(...each) { this.asked.push(each); }
};"""
# The test learns when the server watches for the page: an edit before that reloads the page.
WATCHED = """window.EventSource = class extends Real {
  constructor(url) { super(url); this.addEventListener("open", () => { window.watching = true; }); }
};"""


def early_edit(chrome, app):
    """An edit from before the page asks for changes is not lost."""
    script = chrome.page("Page.addScriptToEvaluateOnNewDocument", {"source": "{ const Real = EventSource; " + HELD + " }"})
    chrome.page("Page.navigate", {"url": app.url})
    chrome.wait("typeof window.connect", "function", "the page is about to ask for changes")
    edit(app.site / "index.html", "<h1>early</h1>", "<h1>Edited early</h1>")
    chrome.page("Page.removeScriptToEvaluateOnNewDocument", script)
    chrome.evaluate("window.connect()")
    chrome.wait("document.querySelector('h1')?.textContent", "Edited early", "an edit before the page asks for changes")
    print("ok an edit before the page asks for changes shows")


def first_click(chrome, app):
    """A click is heard as soon as the button takes one, however late the scripts come."""
    label = app.site / "assets/label.js"
    label.write_text("await new Promise((go) => { window.go = go; });\n" + label.read_text(encoding="utf-8"), encoding="utf-8")
    with app:
        chrome.page("Page.navigate", {"url": app.url})
        chrome.wait("typeof window.go", "function", "the script is held back")
        chrome.wait(BUTTON, "Clicked 0 times", "the button shows")
        chrome.wait(DISABLED, True, "the button can't be pressed before the page listens")
        chrome.evaluate("window.go()")
        chrome.wait(DISABLED, False, "the button can be pressed")
        chrome.evaluate("document.getElementById('count').click()")
        chrome.wait(BUTTON, "Clicked 1 time", "the first click")
        print("ok the button takes no click before the page listens, and counts the first one after")


def main():
    # Chrome's children may still write to its profile for a moment after it was killed.
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as work:
        work = Path(work)
        program = build(work / "out")
        chrome = Chrome(work / "profile")
        try:
            chrome.page("Runtime.enable")
            chrome.page("Page.enable")
            first_click(chrome, Served(program, work, "slow"))
            with Served(program, work, "early") as app:
                early_edit(chrome, app)
            with Served(program, work, "shop") as app:
                hot_reload(chrome, app)
        finally:
            chrome.close()


def hot_reload(chrome, app):
    site = app.site
    chrome.page("Page.addScriptToEvaluateOnNewDocument", {"source": "{ const Real = EventSource; " + WATCHED + " }"})
    chrome.page("Page.navigate", {"url": app.url})
    chrome.wait(BUTTON, "Clicked 0 times", "first load")
    chrome.wait("window.watching", True, "the server watches for the page")
    chrome.wait(DISABLED, False, "the button can be pressed")
    chrome.evaluate("window.same = true; for (let i = 0; i < 3; i++) document.getElementById('count').click()")
    chrome.wait(BUTTON, "Clicked 3 times", "three clicks")

    edit(site / "index.html", "<h1>shop</h1>", "<h1>Shop for tea</h1>")
    chrome.wait("document.querySelector('h1').textContent", "Shop for tea", "edited text shows")
    chrome.wait(BUTTON, "Clicked 3 times", "counter state kept across the text edit")
    chrome.wait("window.same", True, "the page did not reload for a text edit")
    print("ok text edit shows with the counter unchanged")

    edit(site / "assets/style.css", "padding: 1rem;", "padding: 1rem;\n  color: rgb(1, 2, 3);")
    chrome.wait("getComputedStyle(document.body).color", "rgb(1, 2, 3)", "edited style applies")
    chrome.wait(BUTTON + " + ' ' + window.same", "Clicked 3 times true", "style swapped in place")
    print("ok style edit swaps in place")

    edit(site / "index.html", "</main>", "<p id=\"new\">new</p>\n</main>")
    chrome.wait("document.getElementById('new')?.textContent", "new", "added element shows")
    chrome.wait(BUTTON + " + ' ' + window.same", "Clicked 0 times undefined", "a new element reloads")
    print("ok a new element reloads the page")


if __name__ == "__main__":
    main()
