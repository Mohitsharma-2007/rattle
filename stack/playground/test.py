# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""The Try it page in headless Chrome, served from this computer.

1. the page loads, shows its default example and the output recorded for it;
2. each example shows its files and what was said about it;
3. a changed program hides the recording, and undoing the change brings it back;
4. a link gives the changed text back, as text, also when it holds markup;
5. a link that is damaged, foreign or too long opens the default example;
6. the page keeps nothing, and asks for nothing but its own files.
"""

import functools
import http.server
import json
from pathlib import Path
import sys
import tempfile
import threading

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from chrome import Chrome  # noqa: E402

OUTPUT = "document.getElementById('output').textContent"
SOURCE = "document.getElementById('source').value"
NOTICE = "document.getElementById('notice').textContent"
HIDDEN = "document.getElementById('recording').hidden"
# Typing: the new text, and the event that the browser sends for it.
TYPE = "(() => { const s = document.getElementById('source'); s.value = %s; s.dispatchEvent(new Event('input')); return true; })()"
PRESS = "(() => { const b = [...document.querySelectorAll('button')].find(b => b.textContent === %s); b.click(); return true; })()"


def check(ok, what):
    if not ok:
        raise SystemExit("FAIL " + what)


class Files(http.server.SimpleHTTPRequestHandler):
    """The folder of the page; it keeps the path of each request."""
    asked = []

    def do_GET(self):
        self.asked.append(self.path)
        super().do_GET()

    def log_message(self, *_):
        pass


def run(chrome, address):
    examples = json.loads((HERE / "recorded.json").read_text(encoding="utf-8"))["examples"]
    first = examples[0]
    ask = chrome.evaluate

    def press(text):
        check(ask(PRESS % json.dumps(text)), f"there is a button {text!r}")

    def visit(url):
        # Another page in between, so that a link that differs only after its # is loaded afresh.
        chrome.page("Page.navigate", {"url": "about:blank"})
        chrome.wait("location.href", "about:blank", "the page is left")
        chrome.page("Page.navigate", {"url": url})
        chrome.wait(f"{SOURCE}.length > 0", True, "the page loads")

    visit(address)
    check(first["output"] and ask(OUTPUT).startswith(first["output"]), "the default example shows its recorded output: " + ask(OUTPUT))
    check(ask(SOURCE) == first["files"][0]["text"], "and its program")
    check(ask(NOTICE) == "", "with no notice")

    for example in examples:
        press(example["title"])
        check(ask("document.getElementById('covers').textContent") == example["covers"], example["name"] + ": what it proves")
        for file in example["files"]:
            press(file["path"])
            check(ask(SOURCE) == file["text"], f"{example['name']}: the text of {file['path']}")
        said = ask("document.getElementById('said').textContent")
        check(said == example["said"] if example["said"] else "printed nothing" in said, example["name"] + ": what was said")
        if example["expect"] == "refused":
            check("no program" in ask(OUTPUT), example["name"] + ": a refused program has no output")
        else:
            check(f"the status {example['status']}." in ask(OUTPUT), example["name"] + ": its status")

    changed = "<img src=x onerror=\"document.title='run'\"> // größer ≡"
    ask(TYPE % json.dumps(changed))
    check(ask(HIDDEN) is True, "a changed program has no result")
    check("cannot compile" in ask(NOTICE), "and the page says so")
    press("Make a link to this text")
    link = ask("document.getElementById('link').value")
    check(link.startswith(address + "#"), "the text is behind the #: " + link)
    press("Undo my changes")
    check(ask(HIDDEN) is False and ask(NOTICE) == "", "undoing it brings the recording back")

    visit(link)
    check(ask(SOURCE) == changed, "the link gives the text back")
    check(ask(HIDDEN) is True, "with no result")
    check(ask("document.querySelectorAll('img').length") == 0 and ask("document.title") == "Try Open Rattle", "as text, not as HTML")

    ask(TYPE % json.dumps("x" * 9000))
    press("Make a link to this text")
    check("too long" in ask(NOTICE) and ask("document.getElementById('link').hidden"), "a long text gets no link")

    foreign = "btoa(JSON.stringify(%s))"
    for name, hash in [("damaged", "1.%%%"), ("another version", "2.W10"), ("too long", "1." + "A" * 9000),
                       ("an unknown example", "1." + ask(foreign % '["nothing", {}]')),
                       ("an unknown file", "1." + ask(foreign % json.dumps([first["name"], {"src/other.rt": "x"}]))),
                       ("no text", "1." + ask(foreign % json.dumps([first["name"], {first["files"][0]["path"]: 5}]))),
                       ("a list", "1." + ask(foreign % json.dumps([first["name"], []])))]:
        visit(address + "#" + hash)
        check(ask(SOURCE) == first["files"][0]["text"], name + ": the first example opens")
        check("damaged or too long" in ask(NOTICE), name + ": the page says so")

    check(ask("document.cookie + localStorage.length + sessionStorage.length") == "00", "nothing is kept")
    own = {"/index.html", "/style.css", "/page.js", "/recorded.json", "/favicon.ico"}
    check(set(Files.asked) <= own, f"only its own files are asked for: {sorted(set(Files.asked) - own)}")


def main():
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Files, directory=str(HERE)))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    # Chrome's children may still write to its profile for a moment after it was killed.
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as profile:
        chrome = Chrome(profile)
        try:
            run(chrome, f"http://127.0.0.1:{server.server_address[1]}/index.html")
        finally:
            chrome.close()
            server.shutdown()
    print("the Try it page passed")


if __name__ == "__main__":
    main()
