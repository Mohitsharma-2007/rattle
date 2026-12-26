# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Print a page and one part of it to a PDF in Chrome, and look at the paper.

A headless Chrome opens no print dialog, so `print()` only counts here. The
paper is then made by the browser's own printing, which tells the page about
it as the dialog does."""

import base64
import json
from pathlib import Path
import re
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent)]

from build import build
from chrome import Chrome

# An app as large as the window, whose list scrolls, with a style that wants
# to be on every paper.
STYLE = """
html, body { height: 100%; margin: 0; overflow: hidden; }
body { display: flex; }
#app { height: 100%; overflow: hidden; transform: translateX(10px); }
#frame { height: 200px; overflow: auto; }
#menu { display: block !important; visibility: visible; }
#bill { position: absolute; top: 300px; }
"""
SETUP = """(async () => {
    const style = document.createElement("style");
    style.textContent = STYLE;
    document.head.append(style);
    document.body.innerHTML = "<aside id=beside>beside</aside><main></main>";
    window.asked = 0;
    window.print = () => { asked++; };
    window.text = id => document.getElementById(id).textContent;
    window.marks = () => document.querySelectorAll("[data-ui-print]").length + document.adoptedStyleSheets.length;
    window.press = async name => {
        document.getElementById(name).click();
        await new Promise(done => setTimeout(done));
        return [asked, text("answer")];
    };
    window.seen = () => ["beside", "menu", "answer", "row1", "row200", "bill", "total"].filter(id =>
        document.getElementById(id).checkVisibility({visibilityProperty: true}));
    const {mount} = await import(URL.createObjectURL(new Blob([UI_JS], {type: "text/javascript"})));
    const bytes = Uint8Array.from(atob(WASM), c => c.charCodeAt(0));
    const {instance} = await WebAssembly.instantiate(bytes);
    window.unmount = mount(document.querySelector("main"), instance.exports);
    return true;
})()"""
ALL = ["beside", "menu", "answer", "row1", "row200", "bill", "total"]


def check(ok, what):
    if not ok:
        raise SystemExit("FAIL " + what)


def run(chrome, directory):
    build(HERE / "examples/print.rs", directory / "print.wasm")
    wasm = base64.b64encode((directory / "print.wasm").read_bytes()).decode()
    ui_js = (HERE / "src/ui.js").read_text(encoding="utf-8")
    ask = chrome.evaluate

    def sheets():
        """How many sheets the browser prints now."""
        pdf = base64.b64decode(chrome.page("Page.printToPDF")["data"])
        return len(re.findall(rb"/Type\s*/Page\b", pdf))

    def on_paper():
        """What can be seen, and where the bill is, with the styles for paper."""
        chrome.page("Emulation.setEmulatedMedia", {"media": "print"})
        seen = ask("seen()")
        place = ask("(() => { const r = document.querySelector('#total').getBoundingClientRect(); return [r.x, r.y]; })()")
        chrome.page("Emulation.setEmulatedMedia", {"media": ""})
        return seen, place

    ask(f"window.UI_JS = {json.dumps(ui_js)}; window.WASM = {json.dumps(wasm)}; window.STYLE = {json.dumps(STYLE)}; true")
    check(ask(SETUP), "the app starts")
    check(ask("marks()") == 0 and ask("seen()") == ALL, "the page starts whole")

    check(ask("press('all')") == [1, "open"], "the page asks for the dialog once")
    check(ask("marks()") == 0 and on_paper()[0] == ALL, "all of the page is on the paper")
    sheets()
    chrome.wait("text('answer')", "closed", "the app hears that the dialog is closed")

    check(ask("press('one')") == [2, "open"], "a part asks for the dialog once")
    check(ask("seen()") == ALL, "the screen shows the whole page meanwhile")
    seen, (x, y) = on_paper()
    check(seen == ["bill", "total"], f"only the part is on the paper: {seen}")
    check(x == 0 and 0 <= y < 100, f"it starts at the top left: {x}, {y}")
    check(sheets() == 1, "it takes one sheet")
    chrome.wait("text('answer')", "closed", "the app hears that the dialog for the part is closed")
    check(ask("marks()") == 0 and on_paper()[0] == ALL, "nothing is left behind")

    # A long part goes over as many sheets as it needs, though it scrolls in a
    # frame on the screen.
    ask("document.querySelector('#bill').style.height = '4000px'; true")
    ask("press('one')")
    long = sheets()
    check(long >= 4, f"a long part is not cut: {long}")
    chrome.wait("text('answer')", "closed", "the long part is done")

    asked, answer = ask("press('none')")
    check(asked == 3 and "Failed" in answer and "nothing" in answer, f"no such part: {asked} {answer}")
    check(ask("marks()") == 0, "a part that is not there leaves nothing behind")

    ask("press('one')")
    check(ask("marks()") > 0, "a part is marked while the dialog is open")
    check(ask("(async () => { unmount(); await new Promise(done => setTimeout(done)); return marks(); })()") == 0,
          "the end of the app leaves nothing behind")
    print(f"printing passed: the bill took 1 sheet, and {long} when long")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as work:
        chrome = Chrome(Path(work) / "profile")
        try:
            run(chrome, Path(work))
        finally:
            chrome.close()
