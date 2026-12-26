# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Run a gated, chunked response through the native server and headless Chrome."""

from pathlib import Path
import subprocess
import tempfile

from build import HERE, build
from test import browser


def run(directory):
    app = HERE / "tests/stream.rs"
    binary = directory / "server"
    wasm = directory / "counter.wasm"
    build(app, binary, native=True, server=True)
    build(app, wasm)
    with subprocess.Popen([binary, wasm], stdout=subprocess.PIPE, text=True) as server:
        try:
            url = server.stdout.readline().strip()
            if not url.startswith("http://127.0.0.1:"):
                raise SystemExit("streaming server did not start")
            result = subprocess.run([browser(), "--headless", "--dump-dom", "--no-first-run",
                                     "--disable-background-networking", f"--user-data-dir={directory / 'profile'}",
                                     url], capture_output=True, timeout=60)
            if result.returncode or b"<body>passed</body>" not in result.stdout:
                raise SystemExit(result.stdout[:800] + result.stderr[-500:])
        finally:
            server.terminate()
    print("streamed shell, fast click before slow arrival, independent hydration and teardown passed")


if __name__ == "__main__":
    # Chrome's children may still write to its profile for a moment after it was killed.
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as work:
        run(Path(work))
