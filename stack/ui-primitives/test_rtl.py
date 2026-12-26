# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Use the components in a page from left to right and in the same page from
right to left, with Chrome's own keys and mouse, and look where on the screen
things are: an arrow must move them the way it points in both."""

import base64
from pathlib import Path
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent), str(HERE.parent / "ui-web")]

from build import build
from chrome import Chrome

STYLE = """
body { margin: 0; }
main { width: 400px; }
[role=tab] { width: 60px; }
#page > [data-part=root] { position: relative; }
#page > [data-orientation=horizontal]:has([data-part=divider]) { display: flex; height: 50px; }
[data-part=divider] { flex: 0 0 10px; background: #888; touch-action: none; }
[data-part=viewport] { height: 60px; overflow: auto; }
[data-part=bar] { position: relative; height: 10px; }
[data-part=thumb] { height: 10px; background: #444; }
"""

SELECTED = "[role=tab][aria-selected=true]"


def check(ok, what):
    if not ok:
        raise SystemExit("FAIL " + what)


def use(chrome, direction):
    """Tries the page, which now runs in `direction`."""
    ask = chrome.evaluate
    # What is further on is to the right, or to the left.
    on = 1 if direction == "ltr" else -1
    ahead, back = ("ArrowRight", "ArrowLeft")[::on]

    def left(selector):
        return ask(f"document.querySelector({selector!r}).getBoundingClientRect().x")

    def press(selector, key):
        ask(f"document.querySelector({selector!r}).focus()")
        for kind in ("keyDown", "keyUp"):
            chrome.page("Input.dispatchKeyEvent", {"type": kind, "key": key, "code": key})
        ask("new Promise(done => requestAnimationFrame(() => setTimeout(() => done(true))))")

    check(ask("getComputedStyle(document.querySelector('#page')).direction") == direction, "the page runs " + direction)
    start = [left(f"#pages-tab-{at}") for at in range(3)]
    check(start == sorted(start, reverse=on < 0), f"{direction}: the tabs stand in line: {start}")

    # An arrow selects the tab on the side it points to.
    first = left(SELECTED)
    press(SELECTED, ahead)
    second = left(SELECTED)
    check((second - first) * on > 0, f"{direction}: {ahead} went from {first} to {second}")
    press(SELECTED, back)
    check(left(SELECTED) == first, f"{direction}: {back} goes back")

    value = "Number(document.querySelector('[role=slider]').ariaValueNow)"
    before = ask(value)
    press("[role=slider]", ahead)
    check(ask(value) == before + 1, f"{direction}: {ahead} gives more")
    press("[role=slider]", back)

    # The arrow and the mouse move the divider the way they go.
    divider = "[data-part=divider]"
    before = left(divider)
    press(divider, "ArrowRight")
    moved = left(divider)
    check(moved > before, f"{direction}: ArrowRight moved the divider from {before} to {moved}")
    press(divider, "ArrowLeft")
    check(left(divider) == before, f"{direction}: ArrowLeft moves it back")
    y = ask(f"document.querySelector({divider!r}).getBoundingClientRect().y") + 20
    for kind, x in [("mousePressed", before + 5), ("mouseMoved", 260), ("mouseReleased", 260)]:
        chrome.page("Input.dispatchMouseEvent", {"type": kind, "x": x, "y": y, "button": "left", "buttons": 1, "clickCount": 1})
    chrome.wait(f"Math.abs(document.querySelector({divider!r}).getBoundingClientRect().x + 5 - 260) <= 10", True,
                f"{direction}: the divider is under the mouse")

    # The thumb starts where the lines do, and goes the way of the content.
    thumb = "[data-part=thumb]"
    edge = "(() => { const r = document.querySelector('[data-part=thumb]').getBoundingClientRect(); return %s; })()"
    from_start = edge % ("r.left" if on > 0 else "400 - r.right")
    check(ask(from_start) == 0, f"{direction}: the thumb is at the start: {ask(from_start)}")
    ask(f"document.querySelector('#wide').scrollLeft = {300 * on}")
    chrome.wait("document.querySelector('[role=scrollbar]').ariaValueNow", "50", f"{direction}: half of the way")
    check(ask(from_start) == 120, f"{direction}: the thumb went along: {ask(from_start)}")
    ask("document.querySelector('#wide').scrollLeft = 0")
    chrome.wait("document.querySelector('[role=scrollbar]').ariaValueNow", "0", f"{direction}: back at the start")


def run(directory):
    wasm = directory / "rtl.wasm"
    build(HERE / "examples/rtl.rs", wasm, also=["datetime", "ui-primitives"])
    if str(HERE.parent).encode() in wasm.read_bytes():
        raise SystemExit("rtl.wasm includes the local checkout path")
    page = directory / "rtl.html"
    page.write_text(f"""<!doctype html><meta charset="utf-8">
<style>{STYLE}</style><main></main><script type="module">
{(HERE.parent / 'ui-web/src/ui.js').read_text(encoding='utf-8')}
const wasm = Uint8Array.from(atob("{base64.b64encode(wasm.read_bytes()).decode()}"), c => c.charCodeAt(0));
mount(document.querySelector("main"), new WebAssembly.Instance(new WebAssembly.Module(wasm)).exports);
</script>""", encoding="utf-8")
    chrome = Chrome(directory / "profile")
    try:
        chrome.page("Page.navigate", {"url": page.as_uri()})
        chrome.wait("!!document.querySelector('#page')", True, "the app starts")
        for direction in ("ltr", "rtl", "ltr"):
            use(chrome, direction)
            chrome.evaluate("document.querySelector('#language').click()")
            other = "rtl" if direction == "ltr" else "ltr"
            chrome.wait("document.querySelector('#page').dir", other, "the language changes the direction")
    finally:
        chrome.close()
    print("tabs, a slider, panels and a scroll area passed from left to right and from right to left")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as work:
        run(Path(work))
