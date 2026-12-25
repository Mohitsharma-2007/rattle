# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Build a static page with one island, check what its Wasm leaves out, and run it in Chrome.

The page (examples/islands.rs) has ten static sections. The Wasm of its island
is compared with a build where the whole page is one app. tests/islands.js then
runs the island in the served page, and runs again on each fault that FAULTS
plants in islands.js, where the tests named there, and no others, have to fail.
controls.py can't do this: it sees only what the Rust tests see.
"""

from functools import partial
import gzip
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import queue
import re
import shutil
import subprocess
import tempfile
import threading

from build import HERE, build
from test import browser

LABEL = """Likes "'><b>&amp;</b></script><script>window.broken = 1</script><!-- \\ \u2028 名"""
TEXT = b"Static text 7f3a"
# With src/ui.js, what a page of islands serves. A planted fault may import the others.
SCRIPTS = ("hydrate.js", "islands.js")
OTHERS = ("element.js", "lazy.js")

RUNS = "the_served_page_runs_its_one_island"
NO_TAG = "a_page_of_islands_registers_no_lazy_tag"
TWO = "two_of_a_kind_share_the_file_and_no_state"
FAILS = "an_island_that_fails_keeps_its_html_and_the_next_one_runs"
AGAIN = "a_download_that_failed_is_tried_again"
ENDS = "an_island_that_ends_while_it_starts_keeps_its_html"
THROWS = "a_callback_that_throws_is_the_pages_error"
NAMES = "only_a_function_named_for_an_island_is_called"
FILES = "only_a_file_beside_the_loader_is_fetched"
NESTED = "an_island_inside_another_is_refused_and_the_outer_one_runs"
EMITS = "what_an_island_emits_reaches_the_page"
STOPS = "stop_ends_the_running_ones_and_those_still_loading"
MOVED = "a_file_that_redirects_is_not_loaded"
LATE = "what_an_island_emits_after_stop_is_dropped"
HELD = "an_island_that_throws_while_it_stops_leaves_none_running"
ALL = {RUNS, NO_TAG, TWO, FAILS, AGAIN, ENDS, THROWS, NAMES, FILES, NESTED, EMITS, STOPS, MOVED, LATE, HELD}

# (what is wrong, the text of islands.js, what stands there instead, every test that has to fail)
FAULTS = [
    ("lazy.js is imported", 'import {hydrate} from "./hydrate.js";', 'import {hydrate} from "./hydrate.js"; import "./lazy.js";', {NO_TAG}),
    ("a failed download is kept", "modules.delete(url)", "{}", {AGAIN}),
    ("any name goes to the exports", "if (!isName(name)) throw new Error(missing);", "", {NAMES}),
    ("a name may have capitals", "/^[a-z][a-z0-9_]*$/", "/^[a-z][a-z0-9_]*$/i", {NAMES}),
    ("what is no function is called", 'typeof resume !== "function"', "resume === null", {NAMES}),
    ("any file is fetched", "if (!isSource(source))", "if (false)", {FILES}),
    ("a file may have any character", "[A-Za-z0-9._~\\/-]*", ".*", {FILES}),
    ("a file may be of any kind", "\\.wasm$/", "/", {FILES}),
    ("a file may be in the folder above", ' && part !== ".."', "", {FILES}),
    ("a file may be on another site", 'part !== "" && ', "", {FILES}),
    ("a file that the page's script did not name is fetched", "if (!files.includes(source))", "if (false)", {FILES}),
    ("files are named from the page", "import.meta.url", "document.baseURI", ALL - {FILES}),
    ("an island inside another starts", "if (outer) {", "if (false) {", {NESTED}),
    ("only the first island starts", 'root.querySelectorAll("[data-ui-island]")',
     '[root.querySelector("[data-ui-island]")]', {TWO, FAILS, NESTED, HELD}),
    ("a failure clears the tag", "if (!stopped) onError", "host.replaceChildren(); if (!stopped) onError", {FAILS, ENDS, MOVED}),
    ("an app that ends while it starts takes the HTML along", "if (drawn && host.innerHTML !== drawn.innerHTML)", "if (false)", {ENDS}),
    ("a failure is not told", "if (!stopped) onError(name, error, host);", "", {FAILS, AGAIN, ENDS, NAMES, FILES, NESTED, MOVED}),
    ("each island fetches the file", "import.meta.url).href", 'import.meta.url).href + "?" + Math.random()', {TWO}),
    ("what an island emits is lost", "host.dispatchEvent(", "void (", {EMITS, LATE}),
    ("an island starts after stop", "if (stopped) return;", "", {STOPS}),
    ("stop misses an island that is starting", "if (stopped) return end();", "", {STOPS, HELD}),
    ("stop leaves the islands running", "for (const end of stops.splice(0)) end();", "", {STOPS, HELD}),
    ("a redirect is followed", ', {redirect: "error"}', "", {MOVED}),
    ("what an island emits after stop reaches the page", "if (!stopped) host.dispatchEvent", "host.dispatchEvent", {LATE}),
    ("an island that throws while it stops ends the stop", "(async () => onError(name, error, host))();", "throw error;", {HELD}),
    ("an onError that throws ends the stop", "(async () => onError(name, error, host))();", "onError(name, error, host);", {HELD}),
    ("a starting island that throws while it stops is not told", "return end();", "return stop();", {HELD}),
]


def number(n):
    """`n` as Wasm writes a length (LEB128)."""
    out = bytearray()
    while n > 0x7f:
        out.append(n & 0x7f | 0x80)
        n >>= 7
    return bytes([*out, n])


def odd():
    """A Wasm file with one function, exported under names that no island may have, and under one that it may."""
    def section(kind, content):
        return bytes([kind]) + number(len(content)) + content

    def export(name, kind):
        text = name.encode()
        return number(len(text)) + text + bytes([kind, 0])

    functions = ["", "Upper", "9a", "_a", "a-b", 'a"b', "__proto__", "a\nb", "plain"]
    exports = [export("island_" + name, 0) for name in functions] + [export("island_store", 2), export("memory", 2)]
    return (b"\0asm\1\0\0\0" + section(1, b"\1\x60\0\1\x7f") + section(3, b"\1\0") + section(5, b"\1\0\1")
            + section(7, number(len(exports)) + b"".join(exports)) + section(10, b"\1\4\0\x41\0\x0b"))


def sizes(directory):
    """Check what the island's Wasm holds, and give it back."""
    source = HERE / "examples/islands.rs"
    names = re.findall(r"^pub fn (static_\w+)\(", source.read_text(encoding="utf-8"), re.M)
    if len(names) != 10:
        raise SystemExit(f"examples/islands.rs has {len(names)} static sections, not ten")
    wasm = {}
    for kind, options in (("island", []), ("whole", ["--cfg", "whole_page"])):
        for form, more in (("", []), (" with names", ["-Cstrip=none"])):
            built = directory / "built.wasm"
            build(source, built, options=[*options, *more])
            wasm[kind + form] = built.read_bytes()
    # Each name has to be in the whole page's build, or its absence says nothing.
    named = {kind: [name for name in names if name.encode() in wasm[kind + " with names"]] for kind in ("whole", "island")}
    if named["whole"] != names:
        raise SystemExit(f"the whole page's Wasm names only {named['whole']}, so the check proves nothing")
    if named["island"]:
        raise SystemExit(f"the island's Wasm holds the code of {named['island']}")
    island, whole = wasm["island"], wasm["whole"]
    if whole.count(TEXT) != 10 or TEXT in island:
        raise SystemExit(f"static text: {whole.count(TEXT)} in the whole page's Wasm, {island.count(TEXT)} in the island's")
    if len(island) >= len(whole):
        raise SystemExit(f"the island's Wasm has {len(island)} bytes, and the whole page's {len(whole)}")
    if os.fsencode(HERE.parent) in island:
        raise SystemExit("the island's Wasm includes the local checkout path")
    small, large = (len(gzip.compress(data, mtime=0)) for data in (island, whole))
    print(f"Wasm of the island: {len(island)} bytes, {small} gzipped; of the whole page: {len(whole)} bytes, {large} gzipped")
    return island


class Site(SimpleHTTPRequestHandler):
    extensions_map = {".js": "text/javascript", ".wasm": "application/wasm", ".html": "text/html; charset=utf-8",
                      ".txt": "text/plain; charset=utf-8"}
    fetched = []
    results = queue.Queue()
    next = {}

    def answer(self, body, kind):
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path == "/requests":
            return self.answer(json.dumps(Site.fetched).encode(), "application/json")
        Site.fetched.append(self.path.split("?")[0])
        if self.path.split("?")[0].endswith("/moved.wasm"):
            self.send_response(302)
            self.send_header("Location", "islands.wasm")
            self.send_header("Content-Length", "0")
            return self.end_headers()
        super().do_GET()

    def do_POST(self):
        said = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.answer(Site.next[said["code"]].encode(), "text/plain")
        Site.results.put(said)

    def log_message(self, *_):
        pass


def run(directory):
    island = sizes(directory)
    server = directory / "server"
    build(HERE / "examples/islands.rs", server, native=True)
    page = subprocess.check_output([server, LABEL], text=True, encoding="utf-8")
    site = directory / "site"
    # The page is some folders down, and the code in a folder of its own.
    (site / "guide/start").mkdir(parents=True)
    (site / "guide/start/index.html").write_text(page, encoding="utf-8")
    shutil.copyfile(HERE / "tests/islands.js", site / "page.js")
    shutil.copyfile(HERE / "src/tests/sources.txt", site / "sources.txt")
    text = (HERE / "islands.js").read_text(encoding="utf-8")
    codes = ["code", *(f"fault{i}" for i in range(len(FAULTS)))]
    for i, code in enumerate(codes):
        folder = site / code
        folder.mkdir()
        shutil.copyfile(HERE / "src/ui.js", folder / "ui.js")
        for name in (*SCRIPTS, *(OTHERS if i else ())):
            shutil.copyfile(HERE / name, folder / name)
        (folder / "islands.wasm").write_bytes(island)
        (folder / "again.wasm").write_bytes(island)
        (folder / "odd.wasm").write_bytes(odd())
        (folder / "text.wasm").write_text("not Wasm", encoding="utf-8")
        if i:
            what, old, new, _ = FAULTS[i - 1]
            if text.count(old) != 1:
                raise SystemExit(f"{what}: its text occurs {text.count(old)} times in islands.js, not once")
            (folder / "islands.js").write_text(text.replace(old, new), encoding="utf-8")
        Site.next[code] = codes[i + 1] if i + 1 < len(codes) else ""
    wrong = []
    with ThreadingHTTPServer(("127.0.0.1", 0), partial(Site, directory=str(site))) as http:
        threading.Thread(target=http.serve_forever, daemon=True).start()
        url = f"http://127.0.0.1:{http.server_address[1]}/guide/start/?code=code"
        chrome = subprocess.Popen([browser(), "--headless", "--no-first-run", "--disable-background-networking",
                                   # The test names files on other sites, and none of them may be asked.
                                   "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
                                   f"--user-data-dir={directory / 'profile'}", url],
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            for i, code in enumerate(codes):
                said = Site.results.get(timeout=90)
                failed = said["failed"]
                if said["code"] != code or set(said["tests"]) != ALL:
                    raise SystemExit(f"{code}: ran {said['tests']} of {said['code']}")
                if i == 0:
                    if failed:
                        raise SystemExit("\n".join(f"{name}: {why}" for name, why in failed.items()))
                    print(f"islands: {len(ALL)} tests passed")
                    continue
                what, _, _, expected = FAULTS[i - 1]
                if set(failed) != expected:
                    wrong.append(f"{what}: {sorted(failed) or 'no test'} failed, not {sorted(expected)}: {failed}")
                else:
                    print(f"planted: {what}: caught by {', '.join(sorted(expected))}")
        except queue.Empty:
            raise SystemExit("no result within 90 seconds") from None
        finally:
            chrome.kill()
            chrome.wait()
            http.shutdown()
    if wrong:
        raise SystemExit("\n".join(wrong))


if __name__ == "__main__":
    # Chrome's children may still write to its profile for a moment after it was killed.
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as work:
        run(Path(work))
