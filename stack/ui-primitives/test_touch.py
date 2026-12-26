# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Touch the long-press menu, the scroll area and the pulled list in a phone-sized
Chrome. The fingers are Chrome's own emulated touch, so the browser itself makes
the scrolls, flings, clicks and context menus, as it does on a phone."""

import base64
from pathlib import Path
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent), str(HERE.parent / "ui-web")]

from build import build
from chrome import Chrome

STYLE = """
body { margin: 500px 0 0; }
#log { display: block; height: 20px; }
[data-part=area] { height: 100px; -webkit-touch-callout: none; user-select: none; }
[data-part=menu] { margin: 0; padding: 0; width: 120px; list-style: none; background: #ddd; }
.apart [data-part=menu] { margin: 20px; }
[data-part=item] { height: 40px; }
[data-part=viewport] { height: 150px; overflow: auto; }
"""


def check(ok, what):
    if not ok:
        raise SystemExit("FAIL " + what)


class Phone:
    def __init__(self, chrome):
        self.chrome = chrome
        self.clock = None

    def touch(self, kind, x=None, y=None):
        points = [] if x is None else [{"x": x, "y": y}]
        when = {} if self.clock is None else {"timestamp": self.clock}
        self.chrome.page("Input.dispatchTouchEvent", {"type": kind, "touchPoints": points, **when})
        if kind == "touchEnd":
            self.clock = None

    def tap(self, x, y):
        self.touch("touchStart", x, y)
        self.touch("touchEnd")

    def hold(self, x, y, seconds):
        self.touch("touchStart", x, y)
        time.sleep(seconds)
        self.touch("touchEnd")

    def move(self, x, start, end, *, rest):
        """Puts a finger down at `start` and moves it to `end`. With `rest`
        it stops there, so that the lift is no fling. The events carry their own
        times until the lift: Chrome takes the finger's speed from them, so a slow
        machine flings as far as a fast one."""
        self.clock = time.time()
        self.touch("touchStart", x, start)
        for step in range(1, 11):
            time.sleep(0.016)
            self.clock += 0.016
            self.touch("touchMove", x, start + (end - start) * step / 10)
        if rest:
            time.sleep(0.3)
            self.clock += 0.3
            self.touch("touchMove", x, end)

    def ask(self, expression):
        return self.chrome.evaluate(expression)

    def middle(self, selector):
        self.ask(f"document.querySelector({selector!r}).scrollIntoView({{block: 'center'}})")
        self.settle("scrollY")
        return self.ask(f"(() => {{ const r = document.querySelector({selector!r}).getBoundingClientRect();"
                        " return [r.x + r.width / 2, r.y + r.height / 2]; })()")

    def settle(self, expression):
        """The value once it has stayed the same for a while."""
        last, since = self.ask(expression), time.monotonic()
        limit = since + 15
        while time.monotonic() - since < 0.4:
            check(time.monotonic() < limit, f"{expression} never came to rest")
            time.sleep(0.05)
            now = self.ask(expression)
            if now != last:
                last, since = now, time.monotonic()
        return last


LOG = "document.querySelector('#log').textContent"
MENU = "!document.querySelector('[role=menu]').hidden"


def long_press_menu(phone):
    x, y = phone.middle("#held [data-part=area]")
    phone.tap(x, y)
    phone.chrome.wait(LOG, "tapped", "a tap is a tap")
    check(phone.ask(MENU) is False, "a tap opens nothing")

    phone.touch("touchStart", x, y)
    phone.chrome.wait(MENU, True, "the menu opens while the finger is down")
    time.sleep(0.5)
    phone.touch("touchEnd")
    time.sleep(0.5)
    check(phone.ask(LOG) == "tapped, held", "a long press is no tap: " + phone.ask(LOG))
    check(phone.ask(MENU) is True, "the lift leaves the menu open")
    style = phone.ask("document.querySelector('[role=menu]').getAttribute('style')")
    check(f"left:{int(x)}px;top:{int(y)}px" in style, "it opens under the finger: " + style)

    phone.tap(x + 20, y + 60)
    phone.chrome.wait(LOG, "tapped, held, chose 1", "a tap on an item chooses it")
    check(phone.ask(MENU) is False, "and closes the menu")

    phone.hold(x, y, 0.8)
    phone.chrome.wait(MENU, True, "it opens again")
    phone.tap(x, y - 20)
    phone.chrome.wait(MENU, False, "a tap beside the menu closes it")

    # Chrome makes a click of the lift: on the item that has come under the
    # finger, or on the area if the app draws the menu further away.
    phone.ask("window.clicked = []; addEventListener('click', e => clicked.push(e.target.id || e.target.dataset.part), true)")
    before = phone.ask(LOG)
    for look, hit in [("", "menu-0"), ("apart", "area")]:
        phone.ask(f"document.body.className = '{look}'; clicked.length = 0")
        phone.hold(x, y, 0.8)
        phone.chrome.wait("clicked.join()", hit, "the lift is a click")
        check(phone.ask(MENU) is True, f"the lift on {hit} leaves the menu open")
        phone.tap(x, y - 20)
        phone.chrome.wait(MENU, False, "the next tap closes it")
    check(phone.ask(LOG) == before + ", held, tapped, held, tapped", "the lift chose nothing: " + phone.ask(LOG))


def scroll_area(phone):
    x, y = phone.middle("#terms")
    top = "document.querySelector('#terms').scrollTop"
    page = phone.ask("scrollY")
    check(page > 0, "the page could scroll both ways")

    phone.move(x, y + 60, y - 60, rest=True)
    phone.touch("touchEnd")
    dragged = phone.settle(top)
    # A browser takes the first few pixels to tell a scroll from a tap.
    check(95 <= dragged <= 121, f"it follows the finger: {dragged}")

    phone.move(x, y + 60, y - 60, rest=False)
    phone.touch("touchEnd")
    flung = phone.settle(top)
    check(flung > 2 * dragged + 30, f"it goes on after the lift: {dragged} to {flung}")
    share = phone.ask("document.querySelector('#scrolled [role=scrollbar]').ariaValueNow")
    check(share == str(int(flung) * 100 // 1850), f"the bar shows {share} % at {flung}")

    # Beyond both ends, from the end itself: only a new touch could move the page.
    for end, start, to in [(0, y - 60, y + 60), (1850, y + 60, y - 60)]:
        phone.ask(f"document.querySelector('#terms').scrollTop = {end}")
        phone.settle(top)
        phone.move(x, start, to, rest=False)
        phone.touch("touchEnd")
        phone.settle(top)
        check(phone.settle("scrollY") == page, f"at {end} the page stays still: {phone.ask('scrollY')}, was {page}")
        check(phone.ask(top) == end, "it is still at its end")


def pull_to_refresh(phone):
    x, y = phone.middle("#mail")
    root = "document.querySelector('#pulled [data-part=root]').dataset.state"
    top = "document.querySelector('#mail').scrollTop"
    status = "document.querySelector('#pulled [role=status]').textContent"
    page, before = phone.ask("scrollY"), phone.ask(LOG)
    news = lambda: phone.ask(LOG)[len(before):]

    phone.move(x, y - 50, y + 10, rest=True)
    phone.chrome.wait(root, "pulled", "a short pull shows")
    phone.touch("touchEnd")
    phone.chrome.wait(root, "still", "and springs back")

    # The list is scrolled: the same finger scrolls it to its top, and goes on.
    phone.ask("document.querySelector('#mail').scrollTop = 30")
    phone.settle(top)
    phone.move(x, y - 70, y + 140, rest=True)
    check(phone.ask(root) == "still" and phone.ask(top) == 0, "a scroll to the top is no pull")
    phone.touch("touchEnd")
    phone.settle(top)
    check(news() == "", "nothing was loaded: " + news())

    phone.move(x, y - 70, y + 80, rest=True)
    phone.chrome.wait(root, "ready", "a long pull")
    phone.touch("touchEnd")
    phone.chrome.wait(status, "Loading mail", "the lift loads")
    check(news() == ", pulled", "once: " + news())
    phone.ask("document.querySelector('#loaded').click()")
    phone.chrome.wait(status, "", "the mail is there")

    # From the top a finger still scrolls the other way.
    phone.move(x, y + 60, y - 60, rest=True)
    phone.touch("touchEnd")
    check(phone.settle(top) > 90, "it scrolls down from the top")
    phone.ask("document.querySelector('#pulled [data-part=refresh]').click()")
    phone.chrome.wait(status, "Loading mail", "the button loads, wherever the list is")
    check(news() == ", pulled, asked", "by the button: " + news())
    check(phone.settle("scrollY") == page, "the page stood still")


def run(directory):
    wasm = directory / "touch.wasm"
    build(HERE / "examples/touch.rs", wasm, also=["datetime", "ui-primitives"])
    if str(HERE.parent).encode() in wasm.read_bytes():
        raise SystemExit("touch.wasm includes the local checkout path")
    page = directory / "touch.html"
    page.write_text(f"""<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<style>{STYLE}</style><main></main><script type="module">
{(HERE.parent / 'ui-web/src/ui.js').read_text(encoding='utf-8')}
const wasm = Uint8Array.from(atob("{base64.b64encode(wasm.read_bytes()).decode()}"), c => c.charCodeAt(0));
mount(document.querySelector("main"), new WebAssembly.Instance(new WebAssembly.Module(wasm)).exports);
</script>""", encoding="utf-8")
    chrome = Chrome(directory / "profile")
    try:
        chrome.page("Emulation.setDeviceMetricsOverride", {"width": 400, "height": 700, "deviceScaleFactor": 1, "mobile": True})
        chrome.page("Emulation.setTouchEmulationEnabled", {"enabled": True})
        chrome.page("Page.navigate", {"url": page.as_uri()})
        chrome.wait("!!document.querySelector('#log')", True, "the app starts")
        phone = Phone(chrome)
        long_press_menu(phone)
        scroll_area(phone)
        pull_to_refresh(phone)
    finally:
        chrome.close()
    print("a long-press menu, a scroll area and a pulled list under a finger passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as work:
        run(Path(work))
