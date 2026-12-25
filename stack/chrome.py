# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Headless Chrome for the stack's browser tests, driven over
--remote-debugging-pipe with the standard library alone. Set CHROME to pick
the executable and CHROME_DEBUG=1 to see its own output."""

import json
import os
import select
import shutil
import subprocess
import time


def browser():
    if os.environ.get("CHROME"):
        return os.environ["CHROME"]
    mac = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
    if os.path.exists(mac):
        return mac
    for name in ["google-chrome", "chromium", "chromium-browser", "chrome"]:
        if path := shutil.which(name):
            return path
    raise SystemExit("Set CHROME to a Chrome or Chromium executable.")


class Chrome:
    """One headless Chrome, one page, spoken to over the debugging pipe."""

    def __init__(self, profile):
        to_chrome_r, self.to_chrome = os.pipe()
        self.from_chrome, from_chrome_w = os.pipe()

        def fds():
            os.dup2(to_chrome_r, 3)
            os.dup2(from_chrome_w, 4)

        self.process = subprocess.Popen(
            [browser(), "--headless=new", "--remote-debugging-pipe", "--no-first-run",
             "--no-default-browser-check", f"--user-data-dir={profile}", "about:blank"],
            preexec_fn=fds, pass_fds=(3, 4), stdout=subprocess.DEVNULL, stderr=None if os.environ.get("CHROME_DEBUG") else subprocess.DEVNULL)
        os.close(to_chrome_r)
        os.close(from_chrome_w)
        self.buffer = b""
        self.next_id = 0
        # The first answer waits for the whole browser to start, which a busy CI machine took over 30 s for.
        target = self.send("Target.createTarget", {"url": "about:blank"}, timeout=120)["targetId"]
        self.session = self.send("Target.attachToTarget", {"targetId": target, "flatten": True})["sessionId"]

    def send(self, method, params=None, session=None, timeout=30):
        self.next_id += 1
        message = {"id": self.next_id, "method": method, "params": params or {}}
        if session:
            message["sessionId"] = session
        os.write(self.to_chrome, json.dumps(message).encode() + b"\0")
        deadline = time.monotonic() + timeout
        while True:
            while b"\0" in self.buffer:
                raw, self.buffer = self.buffer.split(b"\0", 1)
                reply = json.loads(raw)
                if reply.get("id") == self.next_id:
                    if "error" in reply:
                        raise RuntimeError(f"{method}: {reply['error']}")
                    return reply["result"]
            left = deadline - time.monotonic()
            if left <= 0 or not select.select([self.from_chrome], [], [], left)[0]:
                raise TimeoutError(method)
            chunk = os.read(self.from_chrome, 1 << 16)
            if not chunk:
                raise RuntimeError("Chrome closed the pipe")
            self.buffer += chunk

    def page(self, method, params=None):
        return self.send(method, params, self.session)

    def evaluate(self, expression):
        """The value of expression in the page, awaited; None while it reloads."""
        try:
            result = self.page("Runtime.evaluate", {
                "expression": expression, "awaitPromise": True, "returnByValue": True})
        except RuntimeError:
            return None
        if "exceptionDetails" in result:
            return None
        return result["result"].get("value")

    def wait(self, expression, want, what, timeout=30):
        deadline = time.monotonic() + timeout
        got = None
        while time.monotonic() < deadline:
            got = self.evaluate(expression)
            if got == want:
                return
            time.sleep(0.1)
        raise SystemExit(f"FAIL {what}: {expression} gave {got!r}, wanted {want!r}")

    def close(self):
        self.process.kill()
        self.process.wait()
