# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""The web page in a real browser, at the widths of phones, tablets and
computers: the text of every table cell stays inside its cell, and nothing is
wider than the window. The page is built as build_site.sh builds it, with the
tables of this checkout's checklist. A test that only reads style.css cannot
tell: the owner found text running over the next cell on a phone while such a
test was green (24 Dec 2026)."""

import functools
import http.server
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import unittest

ROOT = Path(__file__).resolve().parents[2]
WIDTHS = [320, 360, 390, 430, 600, 768, 1000, 1280]
CHROMES = ("google-chrome", "chromium", "chromium-browser", "chrome",
           "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
HAS_CHROME = bool(os.environ.get("CHROME")) or any(shutil.which(n) for n in CHROMES)

# Each piece of text that leaves its cell by more than a rounding error, and
# each element that ends beyond the window.
MEASURE = r"""(() => {
  const cells = [...document.querySelectorAll("th, td")], out = [];
  for (const cell of cells) {
    const box = cell.getBoundingClientRect(), walk = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT);
    while (walk.nextNode()) {
      const range = document.createRange();
      range.selectNodeContents(walk.currentNode);
      if ([...range.getClientRects()].some(r => r.right > box.right + .5 || r.left < box.left - .5 || r.bottom > box.bottom + 1.5))
        out.push(cell.textContent.slice(0, 60));
    }
  }
  const zoom = document.documentElement.style.zoom;
  document.documentElement.style.zoom = "";  // what made fit.js shrink the page is only seen at full size
  const wide = [...document.body.querySelectorAll("*")]
    .filter(e => !e.closest(".skip") && e.getBoundingClientRect().right > innerWidth + 1)
    .map(e => e.tagName + " " + e.textContent.slice(0, 40));
  return {cells: cells.length, out, wide, zoom};
})()"""
SETTLED = """document.readyState === "complete" && document.fonts.status === "loaded" && document.fonts.size > 0"""


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *_):
        pass


@unittest.skipUnless((ROOT / "site" / "index.html").is_file(), "a copy of .github alone (ci_controls); the checkout's CI runs this")
@unittest.skipUnless(HAS_CHROME or os.environ.get("CI"), "no Chrome or Chromium found; set CHROME to one")
class SiteFit(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        sys.path.append(str(ROOT / "stack"))
        from chrome import Chrome

        work = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        cls.addClassCleanup(work.cleanup)
        cls.site = Path(work.name) / "site"
        shutil.copytree(ROOT / "site", cls.site)
        page = cls.site / "index.html"
        subprocess.run([sys.executable, "-B", str(ROOT / ".github/scripts/support_matrix.py"), "--page", str(page),
                        "--source", str(ROOT), "--as-of", "2026-01-01T00:00:00Z"], check=True, capture_output=True)
        # The two scripts that ask GitHub for newer numbers stay out: a test needs no network.
        text, taken = re.subn(r'<script src="/live-[^"]*" defer></script>\n?', "", page.read_text(encoding="utf-8"))
        assert taken == 2, taken
        page.write_text(text, encoding="utf-8")
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=str(cls.site)))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        cls.addClassCleanup(server.server_close)
        cls.addClassCleanup(server.shutdown)
        cls.url = f"http://127.0.0.1:{server.server_address[1]}/"
        cls.chrome = Chrome(Path(work.name) / "profile")
        cls.addClassCleanup(cls.chrome.close)

    def measure(self, width, style=""):
        self.chrome.page("Emulation.setDeviceMetricsOverride",
                         {"width": width, "height": 800, "deviceScaleFactor": 2, "mobile": width < 900})
        self.chrome.page("Page.navigate", {"url": f"{self.url}?{width}-{len(style)}"})
        self.chrome.wait(f"location.search === '?{width}-{len(style)}' && {SETTLED}", True, f"the page at {width}")
        if style:
            self.chrome.evaluate(f"document.head.insertAdjacentHTML('beforeend', '<style>{style}</style>'); true")
        self.chrome.evaluate("dispatchEvent(new Event('resize')); true")
        # fit.js answers in the next frame.
        self.chrome.evaluate("new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(true))))")
        time.sleep(0.1)
        found = self.chrome.evaluate(MEASURE)
        self.assertGreater(found["cells"], 1000, "the tables are on the page")
        return found

    def test_no_text_leaves_its_table_cell_at_any_width(self):
        for width in WIDTHS:
            with self.subTest(width=width):
                found = self.measure(width)
                self.assertEqual(found["out"][:5], [], f"{len(found['out'])} pieces of text leave their cell at {width}px")
                self.assertEqual(found["wide"][:5], [], f"wider than the window at {width}px")
                self.assertEqual(found["zoom"], "", f"the whole page had to be zoomed out at {width}px")

    def test_the_rules_that_let_the_text_out_are_seen(self):
        # Both mistakes of 22 and 23 Dec 2026, put back one at a time.
        for style in ("table.support.by-platforms td { white-space: nowrap; } table.support { table-layout: fixed; }",
                      "table.support { table-layout: fixed; }"):
            for width in (390, 1280):
                with self.subTest(style=style, width=width):
                    self.assertNotEqual(self.measure(width, style)["out"], [])


if __name__ == "__main__":
    unittest.main()
