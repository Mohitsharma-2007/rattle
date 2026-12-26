# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Share a link and vibrate from an app in Chrome.

The share sheet belongs to the system and waits for a person, so `share()` is
replaced: it keeps what it was given and ends as the browser's own can.
`vibrate()` is Chrome's own, which refuses until the page was clicked."""

import base64
import json
from pathlib import Path
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent)]

from build import build
from chrome import Chrome

SETUP = """(async () => {
    document.body.innerHTML = "<main></main>";
    window.shared = [];
    window.ending = "";
    navigator.share = async given => {
        shared.push([JSON.stringify(given), navigator.userActivation.isActive]);
        if (ending) throw new DOMException("the reason", ending);
    };
    window.patterns = [];
    navigator.vibrate = times => {
        patterns.push(times.join());
        return Navigator.prototype.vibrate.call(navigator, times);
    };
    const {mount} = await import(URL.createObjectURL(new Blob([UI_JS], {type: "text/javascript"})));
    const bytes = Uint8Array.from(atob(WASM), c => c.charCodeAt(0));
    const {instance} = await WebAssembly.instantiate(bytes);
    window.unmount = mount(document.querySelector("main"), instance.exports);
    return true;
})()"""
ANSWER = "document.getElementById('answer').textContent"


def check(ok, what):
    if not ok:
        raise SystemExit("FAIL " + what)


def run(chrome, directory):
    build(HERE / "examples/share.rs", directory / "share.wasm")
    wasm = base64.b64encode((directory / "share.wasm").read_bytes()).decode()
    ui_js = (HERE / "src/ui.js").read_text(encoding="utf-8")
    ask = chrome.evaluate
    ask(f"window.UI_JS = {json.dumps(ui_js)}; window.WASM = {json.dumps(wasm)}; true")
    check(ask(SETUP), "the app starts")

    def click(name):
        """A click with the mouse, which the browser takes for a person's."""
        x, y = ask(f"(() => {{ const r = document.getElementById({name!r}).getBoundingClientRect();"
                   " return [r.x + r.width / 2, r.y + r.height / 2]; })()")
        for kind in ("mousePressed", "mouseReleased"):
            chrome.page("Input.dispatchMouseEvent", {"type": kind, "x": x, "y": y, "button": "left", "clickCount": 1})

    # Nobody has touched the page yet: this click is the page's own.
    ask("document.getElementById('shake').click()")
    chrome.wait(ANSWER, "Some(Refused)", "Chrome refuses to vibrate before a click")
    click("shake")
    chrome.wait(ANSWER, "Some(Accepted)", "it vibrates after a click")
    click("stop")
    chrome.wait("patterns.join(' ')", "200,100,200 200,100,200 ", "the pattern arrives, and an empty one to stop")
    chrome.wait(ANSWER, "Some(Accepted)", "it stops")

    click("share")
    chrome.wait(ANSWER, "Some(Shared)", "the link is shared")
    given, active = ask("shared[0]")
    check(json.loads(given) == {"title": "News", "text": 'Read "this"', "url": "/news?a=1&b=2"}, "all three parts: " + given)
    check(active, "the sheet is asked for while the click still counts")
    click("nothing")
    chrome.wait("shared[1]?.[0]", "{}", "parts that are not given are left out")

    for ending, outcome in [("AbortError", "Dismissed"), ("NotAllowedError", "Refused"),
                            ("DataError", 'Failed("the reason")')]:
        ask(f"window.ending = {ending!r}")
        click("share")
        chrome.wait(ANSWER, f"Some({outcome})", ending)

    check(ask("shared.length") == 5, "each click asked once")

    ask("navigator.share = undefined; true")
    click("share")
    chrome.wait(ANSWER, "Some(Unsupported)", "a browser with no share sheet says so")
    click("shake")
    chrome.wait(ANSWER, "Some(Accepted)", "and still vibrates")
    ask("navigator.vibrate = undefined; true")
    click("shake")
    chrome.wait(ANSWER, "Some(Unsupported)", "a browser that cannot vibrate says so")
    print("sharing and vibrating passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as work:
        chrome = Chrome(Path(work) / "profile")
        try:
            run(chrome, Path(work))
        finally:
            chrome.close()
