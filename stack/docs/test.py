# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Search the pages of a crate in headless Chrome, opened as files.

1. write a crate whose doc comment holds markup, and its pages;
2. `/` moves to the search box, and typing lists the matching items, the
   best first, with the comment's markup as text;
3. a result on another page opens that page at the item, and one on the same
   page closes the list; Escape empties the box.
"""

import os
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from chrome import Chrome  # noqa: E402

KEY = "document.dispatchEvent(new KeyboardEvent('keydown', {key: %r, cancelable: true}))"
TYPE = "(() => { const b = document.querySelector('input'); b.value = %r; b.dispatchEvent(new Event('input')); })()"
FOUND = "[...document.querySelectorAll('#results a')].map((a) => a.textContent).join(' ')"


def main():
    # Chrome's children may still write to its profile for a moment after it was killed.
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        tmp = Path(tmp).resolve()
        out = tmp / "out"
        subprocess.run([str(HERE.parent / "test.sh"), "docs"], check=True, stdout=subprocess.DEVNULL,
                       env={**os.environ, "STACK_OUT": str(out)})
        source = tmp / "sample" / "src"
        source.mkdir(parents=True)
        (source / "lib.rs").write_text("//! See [`part::Gear`].\npub mod part;\n/// <img src=x> Turns.\npub fn turn() {}\n")
        (source / "part.rs").write_text("/// Has teeth.\npub struct Gear {}\n")
        pages = tmp / "pages"
        subprocess.run([str(out / "docs"), str(tmp / "sample"), str(pages)], check=True, stdout=subprocess.DEVNULL)
        chrome = Chrome(tmp / "profile")
        try:
            chrome.page("Page.navigate", {"url": (pages / "index.html").as_uri()})
            chrome.wait("document.querySelector('p a').getAttribute('href')", "sample.part.html#struct.Gear", "the link")
            chrome.wait("document.querySelectorAll('input[type=search]').length", 1, "the search box")
            chrome.evaluate(KEY % "/")
            chrome.wait("document.activeElement.tagName", "INPUT", "the key /")
            chrome.evaluate(TYPE % "turn")
            chrome.wait(FOUND, "sample::turn", "a search")
            chrome.wait("document.querySelector('#results li').textContent", "fn sample::turn <img src=x> Turns.", "the summary")
            chrome.wait("document.querySelectorAll('img').length", 0, "markup from a comment")
            chrome.wait("document.querySelector('[role=status]').textContent", "1 found", "the count")
            chrome.evaluate("document.querySelector('#results a').click()")
            chrome.wait("location.hash + document.querySelectorAll('#results li').length", "#fn.turn0", "a result on this page")
            chrome.evaluate(TYPE % "sample")
            chrome.wait(FOUND, "sample sample::part sample::turn sample::part::Gear", "a search for the crate")
            chrome.evaluate(KEY % "/")
            chrome.evaluate("document.querySelector('input').focus()")
            chrome.evaluate(KEY % "Escape")
            chrome.wait(FOUND + " + document.querySelector('input').value", "", "the key Escape")
            chrome.evaluate(TYPE % "gear")
            chrome.wait(FOUND, "sample::part::Gear", "another search")
            chrome.evaluate("document.querySelector('#results a').click()")
            chrome.wait("location.href", (pages / "sample.part.html").as_uri() + "#struct.Gear", "a result on another page")
        finally:
            chrome.close()
    print("ok search and links in Chrome")


if __name__ == "__main__":
    main()
