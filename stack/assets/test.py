# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Load a site built by the assets program in headless Chrome.

Drives Chrome over --remote-debugging-pipe with the standard library alone:
1. build a folder with modules that import each other by their plain
   relative names, and sheets that import each other and name an image;
2. serve the page with the import map that `assets --import-map` prints
   and the hashed URLs of the manifest, and the hashed folder at /assets;
3. the modules ran (each import found its hashed file through the import
   map), the imported sheet styled the page, the image loaded, and every
   request under /assets was a hashed name and was answered 200;
4. build a folder of awkward sheets and the site's own style.css with
   --minify-css: Chrome reads each minified sheet into the same rules, as
   cssText, as the sheet it came from;
5. build every script of the repository and a script of awkward cases with
   --minify-js: the parser that ships with Node (acorn, behind
   --expose-internals) reads each minified one into the same syntax tree,
   and the awkward script prints the same when it runs. The modules of
   step 1 were minified too, and ran in Chrome;
6. build two pictures of the repository (a progressive JPEG photo and a PNG
   with alpha) with --image-widths: a page whose <img> has the `srcset` of
   the manifest and `sizes="320px"` makes Chrome pick and load the 320
   pixel copy, which Chrome decodes at that size and which looks like
   Chrome's own smaller drawing of the original.
"""

from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import functools
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import zlib

HERE = Path(__file__).resolve().parent
STACK = HERE.parent
sys.path.insert(0, str(STACK))
from chrome import Chrome  # noqa: E402


class Logged(SimpleHTTPRequestHandler):
    """Serves the site, and notes each request and its status."""

    seen = []

    def log_request(self, code="-", size="-"):
        Logged.seen.append((self.path, int(code) if str(code).isdigit() else code))

    def log_message(self, *args):
        pass


def png():
    """A 1x1 opaque PNG."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    header = struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(b"\x00\x10\x20\x30")) + chunk(b"IEND", b""))


SOURCE = {
    "js/app.js": 'import { word } from "./util.js";\nimport { more } from "../lib/more.mjs";\n'
                 'document.getElementById("out").textContent = word + more;\n',
    "js/util.js": 'export const word = "hashed";\n',
    "lib/more.mjs": 'export const more = "-ok";\n',
    "css/app.css": '@import "theme.css";\n'
                   '#box { width: 4px; height: 4px; background-image: url(../img/dot.png); }\n',
    "css/theme.css": "#out { color: rgb(1, 2, 3); }\n",
}

TRICKY = r"""/*! license kept */
/* a comment */ a :hover , a  b , a>b , a + b , a ~ b , *::before { color : red ; }
.\31 23 , #x\:y , [data-x = "a b"] , [lang|=en] , a:not( .b , .c ) , a:is(.b) .c { margin : 1px -2px 0 auto }
a { width : calc( 100% - 2px ) ; height : calc(1px + -2px) ; margin : -1px -2px ; font : 12px/1.5 "Fira Sans" , serif }
a { color : red !important ; transition : opacity .2s ease-in-out , transform .2s ; grid-template-areas : "a b" "c d" }
a/* x */b , a/* x */.b { margin:1px/* x */2px }
a::before { content : "\201C  two  spaces  " }
@media screen and (min-width : 600px) , print and (orientation:landscape) { a { display : none ; } }
@media (width >= 600px) { a { b : c } }
@supports (display : grid) and (not (display : inline-grid)) { a { display : grid } }
@font-face { font-family : "X" ; src : url( data:font/woff2;base64,AA== ) format( "woff2" ) ; unicode-range : U+0025-00FF , u+4?? }
@keyframes spin { from { transform : rotate( 0deg ) } 50.5% { opacity : .5 } to { transform : rotate( 360deg ) } }
@page :first { margin : 1in }
@layer base , theme ;
@layer base { a { color : blue } }
@container card (min-width : 400px) { a { b : c } }
.card { color : red ; & .title { color : blue ; } &:hover { color : green } > p { margin : 0 } }
a { background : image-set( url(data:image/png;base64,AA==) 1x ) ; }
a { --x :  a   b  ; --y : { c : d } ; color : var( --x , red ) }
:is(.safe, a: first-child) { outline : 1px solid }
:root { \2d\2d mode : left   right }
"""

SCRIPT = r"""#!/usr/bin/env node
/*! license kept */
"use strict"
const out = []
// Line ends that end statements, and ones that do not.
function f() {
  return
  1
}
out.push(f())
let a = 1
let b = 2
a
++b
out.push(a, b)
const g = (x) =>
  x * 2
out.push(g(3))
// Slashes: division and regular expressions.
const n = 10, m = 2, k = 5
out.push(n / m / k, (n) / m, [n][0] / m, `${n}` / m)
out.push(/ a b /g.source, [/x/, / y/][1].source, "a/b".split(/\//).length)
if (n) / z /.test("z") && out.push("tested")
out.push(typeof n / 2, n + +m, n - -m, n + ++a, n ** -1)
out.push(1 .toString(), .5e-3, 0x1F + 1_000n.toString().length, m ? .5 : 1)
out.push(`a  ${ n + `b ${ m }` }  c`, 'it\'s  "q"', "line\
continued")
class A { #x = 1; static s = 2; get x() { return this.#x } }
out.push(new A().x, A.s, null ?? "d", ({ a: 1 })?.a)
label: for (const i of [1, 2]) { if (i) continue label }
// After extends, and on the line after debugger, break or continue, a slash
// starts a regular expression whose spaces count.
class R extends / a +b /.constructor {}
out.push(new R(" a  b ").source, " a  b ".replace(new R(" a +b "), "-"))
debugger
/ a +b /.test(" a  b ") && out.push("debugger")
for (const i of [1]) { if (i) break
/ x /.test(" x ") }
for (const i of [1]) { if (i) continue
/ y /.test(" y ") }
async function* gen() { yield 1; yield* [2] }
const seen = []
for await (const v of gen()) seen.push(v)
out.push(seen)
console.log(JSON.stringify(out))
"""

PAGE = """<!doctype html>
<script type="importmap">{import_map}</script>
<link rel="stylesheet" href="{sheet}">
<main id="out">loading</main>
<div id="box"></div>
<script type="module" src="{app}"></script>
"""


def node():
    if os.environ.get("NODE"):
        return os.environ["NODE"]
    if path := shutil.which("node"):
        return path
    raise SystemExit("Set NODE to a Node.js executable (22 or later).")


# Reads each pair of scripts with acorn, the parser inside Node, and compares
# their syntax trees without positions. acorn is internal to Node, so this
# needs --expose-internals; it is only a test.
SAME_TREE = r"""
const acorn = require("internal/deps/acorn/acorn/dist/acorn");
const fs = require("fs");
function parse(text) {
  let error;
  for (const sourceType of ["module", "script"]) {
    try {
      return acorn.parse(text, { ecmaVersion: "latest", sourceType, allowHashBang: true,
        allowReturnOutsideFunction: true, allowAwaitOutsideFunction: true });
    } catch (e) { error = e; }
  }
  throw error;
}
const positions = (key, value) =>
  ["start", "end", "loc", "range"].includes(key) ? undefined : typeof value === "bigint" ? `${value}n` : value;
let bad = 0, same = 0, before = 0, after = 0;
for (const [original, minified] of JSON.parse(fs.readFileSync(0, "utf8"))) {
  const a = fs.readFileSync(original, "utf8"), b = fs.readFileSync(minified, "utf8");
  before += a.length; after += b.length;
  let x, y;
  try { x = JSON.stringify(parse(a), positions); } catch (e) { console.log(`FAIL ${original} itself: ${e.message}`); bad++; continue; }
  try { y = JSON.stringify(parse(b), positions); } catch (e) { console.log(`FAIL ${original}: ${e.message}`); bad++; continue; }
  if (x !== y) { console.log(`FAIL ${original}: another syntax tree`); bad++; } else same++;
}
console.log(JSON.stringify({ same, bad, before, after }));
process.exit(bad ? 1 : 0);
"""


def check_scripts(tmp, out):
    """Every script of the repository, and SCRIPT, minified: the same syntax
    trees, and SCRIPT prints the same."""
    scripts = tmp / "scripts"
    scripts.mkdir()
    listed = subprocess.run(["git", "ls-files", "*.js", "*.mjs", "*.cjs"], cwd=STACK.parent, check=True,
                            capture_output=True, text=True).stdout.split()
    names = {}
    for path in listed:
        if path.startswith("third_party/") or "/third_party/" in path:
            continue
        name = path.replace("/", "_").lstrip("._")
        shutil.copy(STACK.parent / path, scripts / name)
        names[name] = path
    (scripts / "awkward.js").write_text(SCRIPT)
    small = tmp / "small-scripts"
    subprocess.run([str(out / "assets"), "--minify-js", str(scripts), str(small)], check=True, stdout=subprocess.DEVNULL)
    hashed = json.loads((small / "assets.json").read_text())
    unchanged = [name for name in hashed if (scripts / name).read_bytes() == (small / hashed[name]).read_bytes()]
    if unchanged:
        raise SystemExit(f"FAIL left as they were: {unchanged}")
    pairs = [[str(scripts / name), str(small / hashed[name])] for name in sorted(hashed)]
    result = subprocess.run([node(), "--expose-internals", "-e", SAME_TREE], input=json.dumps(pairs),
                            capture_output=True, text=True)
    print(result.stdout.strip().replace("\n", "\n  "))
    if result.returncode != 0:
        raise SystemExit("FAIL a minified script reads differently")
    print(f"ok {len(pairs)} scripts ({len(pairs) - 1} of the repository) minified to the same syntax trees")
    runs = [subprocess.run([node(), path], capture_output=True, text=True, check=True).stdout
            for path in (scripts / "awkward.js", small / hashed["awkward.js"])]
    if runs[0] != runs[1] or len(runs[0]) < 50:
        raise SystemExit(f"FAIL the awkward script printed {runs[1]!r}, not {runs[0]!r}")
    print("ok the awkward script prints the same minified")


PICTURES = ["rattle/examples/ray_tracer/room.jpg", "rattle/examples/ray_tracer/embree.png"]

# How far, on average over all channels of all pixels, a smaller copy may be
# from Chrome's own smaller drawing of the original. They are not meant to
# be equal: Chrome draws in sRGB numbers, the copy is made in linear light.
LIKENESS = 6


def check_pictures(tmp, out, chrome, origin, site):
    source = tmp / "pictures"
    source.mkdir()
    for path in PICTURES:
        shutil.copy(STACK.parent / path, source / Path(path).name)
    subprocess.run([str(out / "assets"), "--image-widths", "160,320,640", str(source), str(site / "pics")],
                   check=True, stdout=subprocess.DEVNULL)
    names = json.loads((site / "pics" / "assets.json").read_text())
    for path in PICTURES:
        name = Path(path).name
        stem, ext = name.rsplit(".", 1)
        srcset = subprocess.run([str(out / "assets"), "--srcset", "/pics", name, str(site / "pics" / "assets.json")],
                                check=True, capture_output=True, text=True).stdout.strip()
        want = f"/pics/{names[f'{stem}.320w.{ext}']}"
        sizes = {w: (site / "pics" / names[f"{stem}.{w}w.{ext}"]).stat().st_size for w in (160, 320, 640)}
        check = f"""new Promise((done) => {{
            const img = document.createElement("img");
            img.sizes = "320px";
            img.srcset = {json.dumps(srcset)};
            img.src = "/pics/{names[name]}";
            document.body.append(img);
            img.decode().then(() => {{
                const original = new Image();
                original.src = img.src;
                return original.decode().then(() => {{
                    const w = img.naturalWidth, h = img.naturalHeight;
                    const pixels = (source) => {{
                        const c = document.createElement("canvas");
                        c.width = w; c.height = h;
                        const g = c.getContext("2d");
                        g.imageSmoothingQuality = "high";
                        g.drawImage(source, 0, 0, w, h);
                        return g.getImageData(0, 0, w, h).data;
                    }};
                    const a = pixels(img), b = pixels(original);
                    let sum = 0;
                    for (let i = 0; i < a.length; i++) sum += Math.abs(a[i] - b[i]);
                    done([new URL(img.currentSrc).pathname, w, h, sum / a.length]);
                }});
            }}, () => done(null));
        }})"""
        got = chrome.evaluate(check)
        if not got or got[0] != want or got[1] != 320 or got[3] > LIKENESS:
            raise SystemExit(f"FAIL {name}: Chrome showed {got}, wanted {want} at 320 pixels, near the original")
        print(f"ok {name}: Chrome picked the 320 pixel copy from its srcset ({got[1]} x {got[2]}, mean difference "
              f"{got[3]:.2f} from its own drawing); copies of {sizes[160]}, {sizes[320]} and {sizes[640]} bytes "
              f"from {(source / name).stat().st_size}")


def main():
    # Chrome's children may still write to its profile for a moment after it was killed.
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        tmp = Path(tmp)
        out = tmp / "out"
        subprocess.run([str(STACK / "test.sh"), "assets"], check=True, stdout=subprocess.DEVNULL,
                       env={**os.environ, "STACK_OUT": str(out)})
        source = tmp / "source"
        for name, text in SOURCE.items():
            (source / name).parent.mkdir(parents=True, exist_ok=True)
            (source / name).write_text(text)
        (source / "img").mkdir()
        (source / "img" / "dot.png").write_bytes(png())
        site = tmp / "site"
        subprocess.run([str(out / "assets"), "--minify-js", str(source), str(site / "assets")], check=True,
                       stdout=subprocess.DEVNULL)
        manifest = json.loads((site / "assets" / "assets.json").read_text())
        assert sorted(manifest) == sorted([*SOURCE, "img/dot.png"]), manifest
        for name in ["js/app.js", "js/util.js", "lib/more.mjs"]:
            assert len((site / "assets" / manifest[name]).read_text()) < len(SOURCE[name]), f"{name} is not minified"
        import_map = subprocess.run([str(out / "assets"), "--import-map", "/assets", str(site / "assets" / "assets.json")],
                                    check=True, capture_output=True, text=True).stdout.strip()
        (site / "index.html").write_text(PAGE.format(
            import_map=import_map,
            sheet=f"/assets/{manifest['css/app.css']}", app=f"/assets/{manifest['js/app.js']}"))

        server = ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Logged, directory=str(site)))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        chrome = Chrome(tmp / "profile")
        try:
            origin = f"http://127.0.0.1:{server.server_address[1]}"
            chrome.page("Page.navigate", {"url": f"{origin}/index.html"})
            chrome.wait("document.getElementById('out')?.textContent", "hashed-ok", "modules through the import map")
            print("ok modules found each other through the import map")
            chrome.wait("getComputedStyle(document.getElementById('out')).color", "rgb(1, 2, 3)", "imported sheet")
            print("ok the imported sheet styled the page")
            dot = f"/assets/{manifest['img/dot.png']}"
            chrome.wait(f"performance.getEntriesByType('resource').some((e) => e.name.endsWith({dot!r}))",
                        True, "image named by the sheet loaded")
            chrome.wait(f"new Promise((done) => {{ const i = new Image(); i.onload = () => done(i.width); "
                        f"i.onerror = () => done(0); i.src = {dot!r}; }})", 1, "image decodes")
            print("ok the sheet's image loaded")
            hashed = {f"/assets/{name}" for name in manifest.values()}
            asked = [(path, code) for path, code in Logged.seen if path.startswith("/assets/")]
            wrong = [(path, code) for path, code in asked if path not in hashed or code != 200]
            if wrong or len({path for path, _ in asked}) != len(hashed):
                raise SystemExit(f"FAIL requests under /assets: {asked}")
            print(f"ok all {len(hashed)} files were asked for by their hashed names, and none other")

            corpus = tmp / "corpus"
            corpus.mkdir()
            (corpus / "tricky.css").write_text(TRICKY)
            shutil.copy(STACK.parent / "site" / "style.css", corpus / "style.css")
            small = tmp / "small"
            subprocess.run([str(out / "assets"), "--minify-css", str(corpus), str(small)], check=True,
                           stdout=subprocess.DEVNULL)
            names = json.loads((small / "assets.json").read_text())
            rules = ("(text) => { const s = document.createElement('style'); s.textContent = text; "
                     "document.head.append(s); const r = [...s.sheet.cssRules].map((r) => r.cssText); "
                     "s.remove(); return r; }")
            for name in ["tricky.css", "style.css"]:
                before = (corpus / name).read_text()
                after = (small / names[name]).read_text()
                if len(after) >= len(before):
                    raise SystemExit(f"FAIL {name} did not get smaller: {len(before)} -> {len(after)}")
                read = [chrome.evaluate(f"({rules})({json.dumps(text)})") for text in (before, after)]
                if read[0] is None or read[0] != read[1] or len(read[0]) < 10:
                    for one, two in zip(read[0] or [], read[1] or []):
                        if one != two:
                            print(f"  before: {one}\n  after:  {two}")
                    raise SystemExit(f"FAIL {name}: Chrome reads the minified sheet differently")
                print(f"ok {name}: {len(before)} -> {len(after)} bytes, the same {len(read[0])} rules in Chrome")

            check_scripts(tmp, out)
            check_pictures(tmp, out, chrome, origin, site)
        finally:
            chrome.close()
            server.shutdown()
            server.server_close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
