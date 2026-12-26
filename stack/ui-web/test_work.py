# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Run a two-second computation in a browser worker while the page keeps drawing."""

from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import queue
import shutil
import subprocess
import tempfile
import threading

from build import HERE, build
from test import browser

PAGE = """<!doctype html><meta charset="utf-8"><main></main>
<script type="module">
import {mount} from "./ui.js";
import {workers} from "./work.js";
function check(ok, message) {
    if (!ok) throw new Error(message);
}
// Counts the workers that nobody has ended.
let open = 0;
globalThis.Worker = class extends Worker {
    constructor(url) { super(url); open++; }
    terminate() { super.terminate(); open--; }
};
try {
    const host = document.querySelector("main");
    const module = await WebAssembly.compileStreaming(fetch("heavy.wasm"));
    const start = options => mount(host, new WebAssembly.Instance(module).exports, options);
    const press = name => host.querySelector("#" + name).click();
    const answer = () => host.querySelector("#answer").textContent;
    const ask = rounds => {
        const field = host.querySelector("input");
        field.value = String(rounds);
        field.dispatchEvent(new InputEvent("input", {bubbles: true}));
    };
    const frame = () => new Promise(done => requestAnimationFrame(done));
    // Presses `name`, and gives the time to the answer and the longest time
    // from one frame to the next until then.
    async function timed(name) {
        await frame();
        const from = performance.now();
        let last = from, gap = 0;
        press(name);
        do {
            await frame();
            const now = performance.now();
            gap = Math.max(gap, now - last);
            last = now;
        } while (answer() === "working");
        return {took: last - from, gap};
    }

    let unmount = start();
    press("worker");
    await frame();
    check(answer().includes("mount was given no"), "a page without work.js says so: " + answer());
    unmount();

    unmount = start({work: workers(module)});
    press("page");
    const expected = answer();
    check(expected.startsWith("1000 rounds gave "), "the page can run it too: " + expected);
    await timed("worker");
    check(answer() === expected, "a worker gives the same answer: " + answer());

    // Another program can hold up a frame too, so one good run of three will
    // do. A run counts once it has the rounds to take two seconds here.
    let rounds = 200_000_000;
    const runs = [];
    do {
        ask(rounds);
        const run = await timed("worker");
        check(answer().startsWith(rounds + " rounds gave "), "the answer arrives: " + answer());
        if (run.took >= 2000) runs.push(run);
        else rounds = Math.round(rounds * Math.max(1.2, 2600 / run.took));
        check(rounds < 2 ** 32, "this machine is too fast for the test");
    } while (!runs.length || (runs.at(-1).gap > 50 && runs.length < 3));
    const {took, gap} = runs.at(-1);
    check(gap <= 50, "a frame at least every 50 ms: " + JSON.stringify(runs));

    // The measure does see a blocked page.
    ask(Math.round(rounds / 8));
    const blocked = await timed("page");
    check(blocked.gap > 100, "the same work on the page holds up the frames: " + JSON.stringify(blocked));

    ask(rounds);
    press("worker");
    await frame();
    ask(1000);
    check(answer() === "working" && host.querySelector("input").value === "1000", "typing works meanwhile");
    press("cancel");
    await frame();
    check(answer() === "Some(Cancelled)", "a cancel ends it: " + answer());

    ask(rounds);
    press("worker");
    await frame();
    ask(1000);
    press("worker");
    while (answer() === "working") await frame();
    check(answer() === expected, "new work replaces the old: " + answer());

    ask("many");
    await timed("worker");
    check(answer().startsWith("Some(Failed(") && answer().includes("unreachable"), "a panic is an answer: " + answer());
    check(open === 0, "every worker so far has ended: " + open);

    ask(rounds);
    press("worker");
    await frame();
    check(open === 1, "one worker runs: " + open);
    unmount();
    check(open === 0, "the end of the app ends its worker: " + open);
    const times = [took, gap, blocked.gap].map(Math.round);
    const body = `passed: ${times[0]} ms of work, longest frame ${times[1]} ms; on the page ${times[2]} ms`;
    await fetch("result", {method: "POST", body});
} catch (error) {
    await fetch("result", {method: "POST", body: error.stack});
}
</script>"""


class Handler(SimpleHTTPRequestHandler):
    results = queue.Queue()
    extensions_map = {**SimpleHTTPRequestHandler.extensions_map, ".wasm": "application/wasm", ".js": "text/javascript"}

    def do_POST(self):
        Handler.results.put(self.rfile.read(int(self.headers["Content-Length"])).decode())
        self.send_response(204)
        self.end_headers()

    def log_message(self, *_):
        pass


def run(directory):
    site = directory / "site"
    site.mkdir()
    build(HERE / "examples/heavy.rs", site / "heavy.wasm")
    if os.fsencode(HERE.parent) in (site / "heavy.wasm").read_bytes():
        raise SystemExit("heavy.wasm includes the local checkout path")
    shutil.copyfile(HERE / "src/ui.js", site / "ui.js")
    shutil.copyfile(HERE / "work.js", site / "work.js")
    (site / "index.html").write_text(PAGE, encoding="utf-8")
    with ThreadingHTTPServer(("127.0.0.1", 0), partial(Handler, directory=str(site))) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        url = f"http://127.0.0.1:{server.server_address[1]}/index.html"
        # Real time, not --virtual-time-budget: the test is about real frames.
        chrome = subprocess.Popen([browser(), "--headless", "--no-first-run", "--disable-background-networking",
                                   f"--user-data-dir={directory / 'profile'}", url],
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            result = Handler.results.get(timeout=90)
        except queue.Empty:
            result = "no result within 90 seconds"
        finally:
            chrome.kill()
            chrome.wait()
            server.shutdown()
    if not result.startswith("passed"):
        raise SystemExit(result)
    print("heavy work in a worker " + result)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as work:
        run(Path(work))
