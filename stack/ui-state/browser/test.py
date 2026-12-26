# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Compile the sample and exercise real browser history on a loopback origin."""

from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import queue
import shutil
import subprocess
import sys
import tempfile
import threading

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1]))
import programs  # noqa: E402


def build(work, output):
    # The page's program is rustc's until Rattle has the browser for a target.
    built = programs.build(work / "out", ["ui-state"], {"example": (HERE / "example.rs", "--crate-type=cdylib")},
                           flags="--target=wasm32-unknown-unknown -Copt-level=s", compiler="rustc")
    shutil.copyfile(built["example"], output)


def browser():
    if os.environ.get("CHROME"):
        return os.environ["CHROME"]
    for name in ["google-chrome", "chromium", "chromium-browser", "chrome",
                 "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"]:
        if path := shutil.which(name):
            return path
    raise SystemExit("Set CHROME to a Chrome or Chromium executable.")


class Handler(SimpleHTTPRequestHandler):
    results = queue.Queue()

    def do_POST(self):
        Handler.results.put(self.rfile.read(int(self.headers["Content-Length"])).decode())
        self.send_response(204)
        self.end_headers()


def run(work):
    root = work / "site"
    root.mkdir()
    build(work, root / "pages.wasm")
    for file in ["history.js", "test.html"]:
        shutil.copyfile(HERE / file, root / file)
    with ThreadingHTTPServer(("127.0.0.1", 0), partial(Handler, directory=root)) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        # The page posts its result: --dump-dom with a budget of virtual time
        # often printed the page before its fetch was done on a busy machine.
        chrome = subprocess.Popen([browser(), "--headless", "--no-first-run", "--disable-background-networking",
                                   f"--user-data-dir={work / 'profile'}",
                                   f"http://127.0.0.1:{server.server_port}/test.html"],
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            result = Handler.results.get(timeout=60)
        except queue.Empty:
            result = "no result within 60 seconds"
        finally:
            chrome.kill()
            chrome.wait()
            server.shutdown()
    if result != "passed":
        raise SystemExit(result)
    print("browser history passed")


if __name__ == "__main__":
    # Chrome's children may still write to its profile for a moment after it was killed.
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as temp:
        run(Path(temp))
