#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Build the static package website (crates.openrattle.org) from an index folder (rfcs/0554-package-index.md, section 4 and step 8).

  crate_site.py INDEX OUT [--packages DIR] [--index-at DIR] [--site-url URL] [--add-by-name]

INDEX is an index folder (config.json, reserved.txt, packages/XX/NAME.json). The index is read and checked with
crate_index.py (`lint`), and if it refuses the index nothing is built and its reason is printed. OUT is a folder
that does not exist or is empty. DIR, if given, holds the archives themselves, `DIR/NAME-VERSION.zip`. For each
version that has one, the bytes are hashed and compared with the record's `sha256` and `size`, and then checked and read
by the archive checker of crate_index.py (`check_archive`), which reads the zip itself and writes nothing. A package
page then shows that version's readme and what its manifest declares, and says that it read them from the archive whose
SHA-256 the index records. A version with no zip in DIR is fine: its page shows no declaration. A zip that is there and
is wrong (other bytes or another size than the record, or refused by the checker) is a mistake of whoever runs the
build: the page says that it did not read the archive and why, and the build ends with exit status 4.

OUT is a static site for Cloudflare Pages (`crates.openrattle.org`, built straight from the index repository) and
also for GitHub Pages, which serves it under a path (`https://OWNER.github.io/REPO/`). So every
address in a page is relative to the page, and one build is right at a path and at the root of a domain. OUT then
holds (a package costs two files):

  index.html, 404.html          the home page (search, the list of all packages) and the page for a wrong address
  p/NAME/index.html             one page per package                                       (1 file a package)
  INDEX_AT/config.json, reserved.txt, packages/XX/NAME.json
                                the index files, byte for byte, so `cargo rattle` reads them   (1 file a package)
                                INDEX_AT is `index` unless --index-at says otherwise; `--index-at .` puts them at the
                                top of the site, which is where the index repository has them
  search.json                   name, description, latest version and yanked or not, of each package, for other tools
  search.js, style.css, logo.svg
  fonts.css, fonts/             the faces and their files, the main page's own (site/fonts), with their licences
  _headers                      Cloudflare Pages' response headers: the policy below with `frame-ancestors`, and more
  .nojekyll                     an empty file: GitHub Pages then copies every file as it is and runs no Jekyll

The site is static files only: the output never holds a `functions/` folder, a `_worker.js` or a `_routes.json`.

The Content-Security-Policy is in two places. Each page carries it in a `<meta http-equiv>` element, which is all that
GitHub Pages can give (it sends no custom header). A policy in a meta element ignores `frame-ancestors`, `report-uri`
and `sandbox` (https://www.w3.org/TR/CSP3/#meta-element), so the page has none of them. `_headers` carries the same
policy for Cloudflare Pages and adds `frame-ancestors 'none'`. Both are enforced at once, so a page may do only what
both allow: the header also allows the hashes of the 404 page's one script and one style, because the 404 page is
served under any path, whatever rule that path matches.

The 404 page is served for a missing path at any depth, so it cannot link to anything with a relative address. It
carries its style sheet inline, links to `--site-url` (the address of the site, `https://crates.openrattle.org/`
unless it is given) and has one small script, allowed by its hash, that points the links at
the site's top when the page is served under the path of `--site-url` and at `/` when it is not (a domain).

`cargo rattle add NAME` is step 2 of the RFC and does not exist yet. Until `--add-by-name` is given, a package page offers
the one command that works, `cargo rattle add URL` with the archive address of the index record.

Nothing here calls the network or another program, and the output is the same bytes on every run: no time, no random
order, everything sorted. Every string that an author controls is escaped, and a link is made only from an
`https://` address. This program is written for a page that strangers write into, so each rule below has a test.

A package page is the readme with the facts beside it. The first of them is what the author declares unproved, and the
page says there, once, that it is the author's word and that only the reader's own build checks a proof. The site does
not build or check a package. The home page is the list of all packages, and its search filters that list.

The readme is read as a small subset of Markdown, and everything else is shown as text:
  block   ATX headings (`#` to `######`, shown one level lower), paragraphs, bullet lists (`-`, `*`, `+`) and
          numbered lists (`1.` or `1)`) in one level (a deeper item is shown at the same level), fenced code
          (``` or ~~~).
  inline  `code`, **strong**, *emphasis*, _emphasis_ and [text](https://address).
  A raw HTML tag, a table, a quote, an image, a rule or a link reference is text, as written. A link to anything but
  `https://` (`http://`, `javascript:`, `data:`, a relative path) is not a link: its text is shown, and its address
  after it in brackets. An image is shown as its alt text and address. A heading that only repeats the package name,
  at the top, is dropped. A readme of more than 256 KiB is cut there, and the page says so.

Standard library only. Python 3.13 and 3.14.
"""
import argparse
import base64
import hashlib
import html
import json
import os
import re
import stat
import sys

import crate_index as bi

HERE = os.path.dirname(os.path.abspath(__file__))
ASSETS = os.path.join(HERE, "crate_site")
ASSET_FILES = ("search.js", "logo.svg", "fonts.css")  # copied as they are

# GitHub Pages (https://docs.github.com/en/pages/getting-started-with-github-pages/github-pages-limits): "Published
# GitHub Pages sites may be no larger than 1 GB." The page names no limit on the number of files.
MOST_SITE_BYTES = 1 << 30
# Cloudflare Pages (https://developers.cloudflare.com/pages/platform/limits/): "Cloudflare Pages sites can contain up to 20,000
# files on the Free plan." At two files a package that is about 10,000 packages.
MOST_PAGES_FILES = 20_000
MOST_SEARCH_BYTES = 4 << 20  # search.json: the build fails above this, since the whole file is one download
MOST_README = 256 << 10  # bytes of a readme that are shown
MOST_README_READ = 4 << 20  # bytes of a readme that are inflated to cut it; a larger one is not read
MOST_INLINE = 2000  # characters of one paragraph that are read for emphasis and links; more is plain text
MOST_ITEMS = 100  # entries of one list of a manifest that are shown
MOST_ITEM = 200  # characters of one entry that are shown
MOST_CRATES = 20  # crates of a version whose Bazel label the page writes out
MOST_NAMES = 10  # names of one fact that are in sight; the others are behind a disclosure

SITE_URL = "https://crates.openrattle.org/"  # where the site is; --site-url says another (a path works too)
INDEX_AT = "index"  # the folder of the site that holds the index files (the RFC's); --index-at says another
RFC_URL = "https://github.com/openrattleorg/rattle/blob/main/rfcs/0554-package-index.md"
MAIN_URL = "https://openrattle.org/"
INDEX_REPO_URL = "https://github.com/openrattleorg/crates-index"  # true wherever the site is hosted
CARGO_RATTLE_URL = "https://github.com/openrattleorg/rattle/tree/main/stack/cargo-rattle"
# What the page says of a version that has `requires`. rattle/bazel/crates.bzl line 53 is `_LATER = ["requires"]` ("The
# RFC has this, and no code reads it yet"), and `_check_keys` (lines 66 and 67) refuses a manifest that has a key of
# it: "has `requires`, which cargo rattle does not support yet". When that changes, change this sentence.
REQUIRES_NOTE = "This version depends on other packages. Rattle's Bazel rules cannot build such a package yet."
REL = "noopener noreferrer nofollow"
# The main page's own font files, each with its licence, copied into the site: no page asks another host for one.
FONTS_FROM = os.path.join(HERE, "..", "..", "site", "fonts")
FONT_FILES = ("fira-mono.woff2", "fira-sans-400.woff2", "fira-sans-400-italic.woff2", "fira-sans-500.woff2",
              "fira-sans-700.woff2", "OFL-firamono.txt", "OFL-firasans.txt")
# A page of the site, or a file that it holds at the top. An index folder of this name would be written over it.
_TOP_NAMES = ("p", "index.html", "404.html", "search.json", "search.js", "style.css", "fonts.css", "fonts", "logo.svg",
              ".nojekyll")
# A command is written with an address only if every character of it is the same plain text to sh, cmd.exe and
# PowerShell. The index validator lets much more through, and the visitor pastes what the Copy button gives them.
# Left in the path: letters, digits and `. - _ ~ / : + @`. Why each is safe: `~` is expanded by sh only at the start of
# a word, and a word here starts with `https://`; `:` `/` `.` `-` `_` `+` are nothing to any of the three; `@` is a
# splat or a label only at the start of a word. Left out, and why:
#   `%`   cmd.exe replaces %NAME% by the value of a variable, also inside double quotes, so `%USERNAME%` in an address
#         would send the visitor's user name to the author's server. (`%2B` and the like are left out with it.)
#   `,`   PowerShell reads a bare `a,b` as a list and passes two arguments; cmd.exe also takes it as a separator.
#   `=`   cmd.exe takes it as a separator of arguments in a batch file, which `cargo-rattle` may be called through.
#   `$ & ; | < > ( ) { } [ ] * ? ! # ' " ` ^ \ space`   command syntax, globbing or quoting in at least one of the three.
_SHELL_SAFE = re.compile(r"https://[A-Za-z0-9.-]+(?::[0-9]{1,5})?(?:/[A-Za-z0-9._~:/+@-]*)?")


class SiteError(Exception):
    """The site cannot be built, for a reason that is not the index's fault (a folder, a limit)."""


# ---------------------------------------------------------------------------------------------------------------------
# Text from strangers.

# Controls, zero-width and direction characters, separators, surrogates and private use. `\t` and `\n` stay.
_CONTROLS = re.compile(
    "[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u00ad\u061c\u180e\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff"
    "\ufff9-\ufffb\ud800-\udfff\ue000-\uf8ff\ufdd0-\ufdef]"
)
_HTTPS = re.compile(
    r"https://[A-Za-z0-9](?:[A-Za-z0-9.-]{0,251}[A-Za-z0-9])?(?::[0-9]{1,5})?"
    r"(?:[/?#][A-Za-z0-9._~:/?#\[\]@!$&'()*+,;=%-]*)?"
)


def clean(text):
    """`text` with every control and direction character replaced by U+FFFD, which is shown as a mark."""
    return _CONTROLS.sub("\ufffd", str(text))


def E(text):
    """`text` as HTML text or as the value of a double-quoted attribute: `& < > " '` are escaped."""
    return html.escape(clean(text), quote=True)


def https_url(text):
    """`text` if it is an `https://` address of a plain form (a host with no user name, no spaces or quotes), or None.
    `http://`, `javascript:`, `data:`, `//host` and a relative path are all None."""
    if type(text) is not str or len(text) > bi.MOST_URL or _HTTPS.fullmatch(text) is None:
        return None
    return text


def ext(url, label_html):
    """A link to a stranger's address, in HTML, or the label alone if the address is not `https://`."""
    good = https_url(url)
    if good is None:
        return label_html
    return '<a href="%s" rel="%s">%s</a>' % (E(good), REL, label_html)


def size_text(count):
    """`812 bytes`, `48.4 kB`, `3.1 MB`."""
    if count < 1000:
        return "%d bytes" % count
    return "%.1f kB" % (count / 1000) if count < 999_950 else "%.1f MB" % (count / 1_000_000)


# ---------------------------------------------------------------------------------------------------------------------
# A readme, as the subset of Markdown that the module doc lists.

_FENCE = re.compile(r" {0,3}(`{3,}|~{3,})[^\n]*")
_HEADING = re.compile(r" {0,3}(#{1,6})[ \t]+(.*)")  # linear: `_heading_text` cuts the closing marks
_ITEM = re.compile(r"( {0,3})([-*+]|[0-9]{1,9}[.)])[ \t]+(.*)")
_LINK = re.compile(r"\[([^\[\]\n]{1,500})\]\(([^()\s]{1,1024})(?:[ \t]+\"[^\"\n]*\")?\)")
_PUNCT = "\\`*_{}[]()#+-.!<>~|\"'&"


def _closer(text, start, mark):
    """Where the text between `start` and the next `mark` ends, if it is a span: not empty, no space at either end."""
    end = text.find(mark, start)
    if end <= start or text[start].isspace() or text[end - 1].isspace():
        return -1
    return end


def inline(text, depth=0, links=True):
    """The HTML of one paragraph's text. Only `code`, strong, emphasis and an https link become tags."""
    if len(text) > MOST_INLINE or depth > 3:
        return E(text)
    out, plain, i, n = [], [], 0, len(text)

    def flush():
        if plain:
            out.append(E("".join(plain)))
            plain.clear()

    while i < n:
        c = text[i]
        if c == "`":
            j = i
            while j < n and text[j] == "`":
                j += 1
            run = text[i:j]
            k = text.find(run, j)
            if k > j:
                flush()
                out.append("<code>%s</code>" % E(text[j:k]))
                i = k + len(run)
            else:
                plain.append(run)
                i = j
            continue
        if c == "\\" and i + 1 < n and text[i + 1] in _PUNCT:
            plain.append(text[i + 1])
            i += 2
            continue
        if c == "!" and text.startswith("![", i):
            found = _LINK.match(text, i + 1)
            if found:
                plain.append("%s (%s)" % (found.group(1), found.group(2)))
                i = found.end()
                continue
        if c == "[" and links:
            found = _LINK.match(text, i)
            if found:
                flush()
                label, target = found.group(1), found.group(2)
                good = https_url(target)
                if good is None:
                    out.append("%s (%s)" % (inline(label, depth + 1, False), E(target)))
                else:
                    out.append('<a href="%s" rel="%s">%s</a>' % (E(good), REL, inline(label, depth + 1, False)))
                i = found.end()
                continue
        if c in "*_":
            double = text.startswith(c * 2, i)
            mark = c * 2 if double else c
            start = i + len(mark)
            end = _closer(text, start, mark) if start < n else -1
            if end > 0 and c == "_" and ((i > 0 and text[i - 1].isalnum()) or (end + len(mark) < n and text[end + len(mark)].isalnum())):
                end = -1
            if end > 0:
                flush()
                tag = "strong" if double else "em"
                out.append("<%s>%s</%s>" % (tag, inline(text[start:end], depth + 1, links), tag))
                i = end + len(mark)
                continue
        plain.append(c)
        i += 1
    flush()
    return "".join(out)


def _heading_text(text):
    """The text of a heading without spaces at its ends and without the closing `#`s, which a space has to come before."""
    text = text.strip()
    bare = text.rstrip("#")
    return bare.rstrip() if bare != text and (not bare or bare[-1] in " \t") else text


def _block_start(line):
    return _FENCE.fullmatch(line) or _HEADING.fullmatch(line) or _ITEM.fullmatch(line)


def render_markdown(text, name=""):
    """The HTML of a readme: see the module doc for what is read. Everything else is text, escaped."""
    lines = text.replace("\r\n", "\n").replace("\r", "\n").split("\n")
    blocks, i, n = [], 0, len(lines)
    while i < n:
        line = lines[i]
        if not line.strip():
            i += 1
            continue
        fence = _FENCE.fullmatch(line)
        if fence:
            mark = fence.group(1)
            closing = re.compile(" {0,3}" + re.escape(mark[0]) + "{%d,}[ \t]*" % len(mark))
            body, i = [], i + 1
            while i < n and not closing.fullmatch(lines[i]):
                body.append(lines[i])
                i += 1
            i += 1
            blocks.append("<pre><code>%s</code></pre>" % E("\n".join(body)))
            continue
        heading = _HEADING.fullmatch(line)
        if heading:
            i += 1
            words = _heading_text(heading.group(2))
            if not blocks and name and words.lower() == name:
                continue
            level = min(len(heading.group(1)) + 2, 6)
            blocks.append("<h%d>%s</h%d>" % (level, inline(words), level))
            continue
        item = _ITEM.fullmatch(line)
        if item:
            kind = "ul" if item.group(2) in ("-", "*", "+") else "ol"
            items = []
            while i < n:
                found = _ITEM.fullmatch(lines[i])
                if found and (("ul" if found.group(2) in ("-", "*", "+") else "ol") == kind):
                    items.append([found.group(3)])
                    i += 1
                elif lines[i].startswith("    ") and lines[i].strip():
                    items[-1].append(lines[i].strip())
                    i += 1
                else:
                    break
            blocks.append("<%s>%s</%s>" % (kind, "".join("<li>%s</li>" % inline(" ".join(p)) for p in items), kind))
            continue
        paragraph = [line.strip()]
        i += 1
        while i < n and lines[i].strip() and not _block_start(lines[i]):
            paragraph.append(lines[i].strip())
            i += 1
        blocks.append("<p>%s</p>" % inline(" ".join(paragraph)))
    return "\n".join(blocks)


# ---------------------------------------------------------------------------------------------------------------------
# The index as pages need it.


def version_key(vers):
    return tuple(int(part) for part in vers.split("."))


class Version:
    def __init__(self, record, yanked, reason):
        self.record, self.yanked, self.reason = record, yanked, reason
        self.vers = record["vers"]


class Package:
    def __init__(self, name, state):
        self.name = name
        self.owners = state.owners
        reasons = {}
        for record in state.records:
            if record["t"] == "yank":
                reasons[record["vers"]] = record["reason"]
            elif record["t"] == "unyank":
                reasons.pop(record["vers"], None)
        self.versions = sorted(
            (Version(rec, vers in state.yanked, reasons.get(vers)) for vers, rec in state.versions.items()),
            key=lambda v: version_key(v.vers), reverse=True)
        self.dependents = []  # (name, vers, needed), filled by `load_packages`

    @property
    def latest(self):
        """The newest version that is not yanked, which is what `cargo rattle add` picks, or None."""
        return next((v for v in self.versions if not v.yanked), None)

    @property
    def shown(self):
        """The version that the page leads with: the latest, or the newest one if every version is yanked."""
        return self.latest or self.versions[0]

    @property
    def description(self):
        return self.shown.record.get("description", "")


def load_packages(tree):
    """Every package of an index that `bi.lint` has passed, sorted by name, with its dependents."""
    packages = []
    for path in sorted(tree.files):
        name = bi.package_name(path)
        if name is None:
            continue
        packages.append(Package(name, bi.parse_file(tree.read(path, bi.MOST_FILE + 1), name, path)))
    by_name = {p.name: p for p in packages}
    found = {}
    for package in packages:
        for version in package.versions:  # newest first, so the first one that asks is the newest
            for needed, vers in version.record["requires"].items():
                found.setdefault(needed, {}).setdefault(package.name, (version.vers, vers))
    for needed, askers in found.items():
        if needed in by_name:
            by_name[needed].dependents = [(who, v, req) for who, (v, req) in sorted(askers.items())]
    return packages


# ---------------------------------------------------------------------------------------------------------------------
# An archive: its readme and what its manifest declares.

_OPEN = (("axioms", "Axioms"), ("unproved", "Unproved modules"), ("unproved_tests", "Unproved tests"))  # what a package leaves open


def _read_plain(path, limit):
    """The first `limit` bytes of a plain file, None if there is none, and a refusal for a link or a special file."""
    try:
        info = os.lstat(path)
    except FileNotFoundError:
        return None
    if not stat.S_ISREG(info.st_mode):
        raise SiteError("%s is not a plain file" % os.path.basename(path))
    flags = os.O_RDONLY | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0)
    handle = os.open(path, flags)
    with os.fdopen(handle, "rb") as file:
        if not stat.S_ISREG(os.fstat(file.fileno()).st_mode):
            raise SiteError("%s is not a plain file" % os.path.basename(path))
        return file.read(limit)


class Archive:
    """What an archive says. `problem` is a sentence if it was there and could not be read, then there is nothing else."""

    def __init__(self):
        self.problem = None
        self.crates = []  # (name, {"axioms": [...], ...})
        self.readme = None
        self.cut = False


def _readme_of(data, name, vers):
    """(bytes of README.md, cut) of an archive that `check_archive` has passed; (None, False) if it has none. The helpers
    are the checker's own, so the entry is found, inflated and checked (CRC-32, size, budget) the way the checker does."""
    prefix = "%s-%s" % (name, vers)
    entries, directory = bi._central(data, prefix)
    bi._names(entries)
    bi._local(data, entries, directory)
    entry = next((e for e in entries if e.text == prefix + "/README.md"), None)
    if entry is None:
        return None, False
    if entry.usize > MOST_README_READ:
        return b"", True
    content, _ = bi._read(data, entry, bi.MOST_UNPACKED, True)
    return content[:MOST_README], len(content) > MOST_README


def read_archive(folder, package, version):
    """The Archive of `FOLDER/NAME-VERSION.zip`, or None if there is no such file. The bytes are hashed and compared with
    the record's `sha256` and `size` by `check_archive`, which also reads the zip (names, sizes, CRC-32, the manifest)
    and finds the manifest to be the one that the record is made from. Nothing is written."""
    result = Archive()
    try:
        data = _read_plain(os.path.join(folder, "%s-%s.zip" % (package.name, version.vers)), bi.MOST_ARCHIVE + 1)
        if data is None:
            return None
        try:
            found = bi.check_archive(data, package.name, version.vers, version.record)
            readme, result.cut = _readme_of(data, package.name, version.vers)
        except bi.Stop as stop:
            result.problem = clean(stop.detail)[:300]
            return result
        crates = found.manifest["crates"]
        for crate in sorted(crates):
            settings = crates[crate]
            if type(settings) is not dict:
                result.problem = "the crate %s has no settings object" % crate
                break
            lists = {}
            for key, _ in _OPEN:
                value = settings.get(key, [])
                if type(value) is not list or any(type(item) is not str for item in value):
                    result.problem = "the crate %s has %s that is not a list of text" % (crate, key)
                    break
                lists[key] = value
            if result.problem:
                break
            result.crates.append((crate, lists))
        if result.problem:
            result.crates = []
            result.problem = clean(result.problem)[:300]
            return result
        if readme is not None:
            result.readme = readme.decode("utf-8", errors="replace")
    except SiteError as error:
        result.problem = str(error)
        result.crates = []
    return result


# ---------------------------------------------------------------------------------------------------------------------
# Options, and the style sheet.

_SEGMENT = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]*")  # no `_`, `.` or `#` first: Jekyll would skip such a path
_NAME_OK = re.compile(r"[a-z][a-z0-9]{2,31}")
_DEVICES = bi._WINDOWS_DEVICES
_NOJEKYLL = ".nojekyll"
_HEADERS = "_headers"
_ROOT_FILES = (_NOJEKYLL, _HEADERS)  # the only names that start with a dot or an underscore


class Options:
    """What a build can be told. The defaults are the RFC's folder and today's address, with no `add NAME`."""

    def __init__(self, index_at=INDEX_AT, site_url=SITE_URL, add_by_name=False):
        parts = [] if index_at == "." else str(index_at).split("/")
        if index_at != "." and (not parts or any(_SEGMENT.fullmatch(p) is None or p.endswith(".") for p in parts)):
            raise SiteError("--index-at has to be . or a folder name (letters, digits, - _ .), not %r" % clean(index_at)[:40])
        if parts and parts[0] in _TOP_NAMES:
            raise SiteError("--index-at %s would collide with a page or file of the site" % clean(index_at)[:40])
        if https_url(site_url) is None or not site_url.endswith("/") or "?" in site_url or "#" in site_url:
            raise SiteError("--site-url has to be an https:// address that ends in / and has no ? or #, not %r" % clean(site_url)[:60])
        self.index_at, self.site_url, self.add_by_name = index_at, site_url, bool(add_by_name)

    def index_path(self, path):
        """Where the index file `path` is in the site."""
        return path if self.index_at == "." else "%s/%s" % (self.index_at, path)

    @property
    def index_address(self):
        return self.site_url if self.index_at == "." else "%s%s/" % (self.site_url, self.index_at)

    @property
    def base_path(self):
        """The path of the site's address: `/crates-index/` for the default, `/` for a site at the root."""
        return re.match(r"https://[^/]+(/.*)", self.site_url).group(1)


def style_sheet():
    with open(os.path.join(ASSETS, "style.css"), "rb") as file:
        return file.read().decode("utf-8").replace("\r\n", "\n")


# ---------------------------------------------------------------------------------------------------------------------
# Pages.

TAGS = {"latest": '<span class="tag">Latest</span>', "yanked": '<span class="tag">Yanked</span>'}


def csp(scripts, styles):
    """The page's policy, for a `<meta http-equiv>` element: the same sources as the main page's, less `frame-ancestors`,
    which a meta element cannot carry. No outside host: the fonts are files of the site. The one form is the search, which
    opens the home page."""
    return "; ".join([
        "default-src 'self'", "script-src " + " ".join(scripts), "style-src " + " ".join(styles),
        "font-src 'self'", "img-src 'self'", "connect-src 'self'", "base-uri 'none'", "form-action 'self'",
        "object-src 'none'"])


def sha256_source(text):
    return "'sha256-%s'" % base64.b64encode(hashlib.sha256(text.encode("utf-8")).digest()).decode("ascii")


def _page(title, description, body, *, policy, root, home, inline_css=None, script=None):
    """A whole page. `root` is the address of the site's top as this page writes it (`""` or `"../../"`), `home` the
    address of the home page. A page with `inline_css` is the 404 page: no relative address, so no logo, no search
    and no font file (it has the visitor's own sans face), and one inline script."""
    standalone = inline_css is not None
    stylesheet = "<style>%s</style>" % inline_css if standalone else '<link rel="stylesheet" href="%sstyle.css">' % root
    faces = "" if standalone else '<link rel="stylesheet" href="%sfonts.css">\n' % root
    icon = "" if standalone else '<link rel="icon" type="image/svg+xml" href="%slogo.svg">\n' % root
    logo = "" if standalone else '<img src="%slogo.svg" alt="" width="32" height="32">' % root
    search = "" if standalone else """
    <form role="search" action="%s" method="get">
      <label class="sr" for="q">Search packages</label>
      <input type="search" id="q" name="q" placeholder="Search packages" autocomplete="off" autocapitalize="none" spellcheck="false" maxlength="100">
    </form>""" % E(home)
    data_home = " data-home" if standalone else ""
    tail = "<script>%s</script>" % script if standalone else '<script src="%ssearch.js" defer></script>' % root
    return """<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="{policy}">
<meta name="referrer" content="strict-origin-when-cross-origin">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<meta name="description" content="{description}">
<meta name="theme-color" content="#ffffff">
{icon}{faces}{stylesheet}
</head>
<body>
<a class="skip" href="#main">Skip to the content</a>
<header class="bar">
  <div class="wrap">
    <a class="brand" href="{home}"{data_home}>{logo}Rattle crates</a>{search}
    <a class="more" href="{guide}" rel="{rel}">Docs</a>
  </div>
</header>
<main id="main" class="wrap">
{body}
</main>
<footer>
  <div class="wrap">
    <p>Open Rattle is a community project. It is not affiliated with or endorsed by Anthropic.</p>
    <ul>
      <li><a href="{main}" rel="{rel}">Open Rattle</a></li>
      <li><a href="{index_repo}" rel="{rel}">Index on GitHub</a></li>
      <li><a href="{rfc}" rel="{rel}">How the index works</a></li>
    </ul>
  </div>
</footer>
{tail}
</body>
</html>
""".format(policy=E(policy), title=E(title), description=E(description), icon=icon, faces=faces, stylesheet=stylesheet,
           home=E(home), data_home=data_home, logo=logo, search=search, guide=CARGO_RATTLE_URL, rfc=RFC_URL, rel=REL, main=MAIN_URL,
           body=body, index_repo=INDEX_REPO_URL, tail=tail)


def shell(title, description, body, root):
    """A page of the site that has a place in it: its addresses are relative to it."""
    return _page(title, description, body, policy=csp(["'self'"], ["'self'"]), root=root, home=root or "./")


def _plural(count, one, many):
    return "%s %s" % (format(count, ","), one if count == 1 else many)


def declared_counts(archive):
    """{key: number of entries in all crates} of what an archive declares, or None if it was not read."""
    if archive is None or archive.problem:
        return None
    return {key: sum(len(lists[key]) for _, lists in archive.crates) for key, _ in _OPEN}


def row_facts(package, counts):
    """The small line of a package in the list: its license, who uses it, and what it declares unproved, if that was read."""
    parts = [package.shown.record["license"]]
    if package.dependents:
        parts.append("used by " + _plural(len(package.dependents), "package", "packages"))
    if counts is not None:
        parts.append("declares %s, %s" % (_plural(counts["axioms"], "axiom", "axioms") if counts["axioms"] else "no axioms",
                                          "%d unproved" % counts["unproved"] if counts["unproved"] else "nothing unproved"))
    return " \u00b7 ".join(parts)


def home_page(packages, decl):
    if packages:
        rows = []
        for p in packages:
            about = '<p class="about">%s</p>' % E(p.description) if p.description else ""
            rows.append('<li><a class="name" href="p/%s/">%s</a> <span class="v">%s</span>%s%s<p class="meta">%s</p></li>' % (
                E(p.name), E(p.name), E(p.shown.vers), TAGS["yanked"] if p.shown.yanked else "", about, E(row_facts(p, decl(p)))))
        count = _plural(len(packages), "package", "packages")
        listing = """<noscript><p>Search needs JavaScript. This is the whole list.</p></noscript>
<ul class="list" id="packages">
%s
</ul>
<div class="empty" id="no-match" hidden>
  <h2>No packages found</h2>
  <p>No name or description contains &ldquo;<span data-query></span>&rdquo;.</p>
</div>""" % "\n".join(rows)
    else:
        count = "0 packages"
        listing = """<div class="empty">
  <h2>No packages yet</h2>
  <p>A package appears here once its record is merged into the index.</p>
  <p><a href="%s" rel="%s">Publish a package</a></p>
</div>""" % (RFC_URL, REL)
    body = """<div class="lead">
  <h1>Rattle packages</h1>
  <p class="muted num" id="status" role="status">%s</p>
</div>
%s""" % (count, listing)
    return shell("Rattle crates", "The packages of Open Rattle, a language whose compiler checks proofs.", body, "")


def headers_file(opt, css):
    """`_headers` for Cloudflare Pages: one rule, `/*`, so every response has them, a missing path included. The policy is
    each page's own, with the hashes of the 404 page's script and style added (a response for a missing path has the
    headers of the path that was asked for, and the body of 404.html), and `frame-ancestors 'none'`."""
    script, style = not_found_sources(opt, css)
    policy = csp(["'self'", script], ["'self'", style]) + FRAME_ANCESTORS
    return """# Cloudflare Pages response headers (https://developers.cloudflare.com/pages/configuration/headers/): one rule, so far
# under the 100 that a project may have. GitHub Pages ignores this file. Each page also carries its policy in a meta
# element, which cannot have frame-ancestors, so that is set here. Cloudflare Pages sends an ETag and serves a file from
# its cache until the next deployment, so no Cache-Control is set (its page advises against).
/*
  X-Content-Type-Options: nosniff
  Referrer-Policy: strict-origin-when-cross-origin
  Strict-Transport-Security: max-age=31536000
  X-Frame-Options: DENY
  Permissions-Policy: camera=(), microphone=(), geolocation=()
  Content-Security-Policy: %s
""" % policy


# The 404 page is served for a missing path at any depth, so no relative address in it means anything. It links to the
# site's address, and this script, which its policy allows by hash, points the links at the top of the site that
# served it: the path of the site's address if the missing path is below it, else `/` (a custom domain).
NOT_FOUND_SCRIPT = """(function () {
  var base = BASE;
  var root = location.pathname.indexOf(base) === 0 ? base : "/";
  var links = document.querySelectorAll("[data-home]");
  for (var i = 0; i < links.length; i++) links[i].setAttribute("href", root);
})();"""


FRAME_ANCESTORS = "; frame-ancestors 'none'"


def not_found_script(opt):
    return NOT_FOUND_SCRIPT.replace("BASE", json.dumps(opt.base_path))


def not_found_sources(opt, css):
    """The CSP sources of the 404 page's inline script and style: their hashes."""
    return sha256_source(not_found_script(opt)), sha256_source(css)


def not_found_page(opt, css):
    body = """<h1>Page not found</h1>
<p class="desc">There is no package or page at this address.</p>
<p class="note"><a href="%s" data-home>See all packages</a></p>""" % E(opt.site_url)
    script = not_found_script(opt)
    policy = csp([sha256_source(script)], [sha256_source(css)])
    return _page("Page not found | Rattle crates", "This address has no page.", body, policy=policy, root="", home=opt.site_url,
                 inline_css=css, script=script)


def _build_snippet(name, crates):
    """What a program's MODULE.bazel and BUILD.bazel need. The label of a crate is `@PACKAGE//CRATE` (see
    rattle/bazel/crates.bzl and rattle/tests/packages), and `cargo rattle add` writes neither line."""
    shown = crates[:MOST_CRATES]
    deps = ",\n".join('    "@%s//%s"' % (name, crate) for crate in shown)
    more = "\n    # and %d more crates" % (len(crates) - MOST_CRATES) if len(crates) > MOST_CRATES else ""
    return '# MODULE.bazel\nuse_repo(crates, "%s")\n\n# BUILD.bazel\ndeps = [\n%s,%s\n]' % (name, deps, more)


def _add(package, opt):
    """The command that adds the package, and behind a disclosure what it does not write and the same by hand."""
    name, latest = package.name, package.latest
    if latest is None:
        return ('<p class="note"><strong>Every version of %s is yanked.</strong> A lock that already names one keeps building.</p>' % E(name))
    url, sha = latest.record["url"], latest.record["sha256"]
    command = None
    if opt.add_by_name:
        command = "cargo rattle add %s" % name
        check = ""
    elif _SHELL_SAFE.fullmatch(url):
        command = "cargo rattle add %s" % url
        check = "The command prints the SHA-256 of what it downloaded. It has to be the one shown here."
    if command:
        html_ = '<div class="cmd" data-copy><pre tabindex="0" aria-label="Command"><code>%s</code></pre></div>' % E(command)
        hand = "The command writes this entry. %s" % check if check else "The command writes this entry."
    else:
        html_ = ('<p class="note">The archive address of %s has characters that a shell reads as commands, so there is no command to '
                 'copy. Add the entry by hand.</p>' % E(latest.vers))
        hand = "Bazel refuses an archive with another SHA-256."
    note = '<p class="note">%s</p>' % E(REQUIRES_NOTE) if latest.record["requires"] else ""
    lock = {"packages": {name: {"version": latest.vers, "url": url, "sha256": sha}}}
    return """{command}
{note}<details class="use">
  <summary>Build files and checksum</summary>
  <div>
    <section>
      <h2>Your build</h2>
      <pre class="code"><code>{snippet}</code></pre>
      <p>Add these lines yourself.</p>
    </section>
    <section>
      <h2>Rattle.json</h2>
      <pre class="code"><code>{lock}</code></pre>
      <p>{hand}</p>
    </section>
  </div>
</details>""".format(command=html_, note=note, snippet=E(_build_snippet(name, latest.record["crates"])), lock=E(json.dumps(lock, indent=2)),
                     hand=E(hand))


def _items(crates, key):
    """The entries of one declared list, crate by crate. The name of the crate is said only if there are several."""
    out = []
    for crate, lists in crates:
        items = lists[key]
        if not items:
            continue
        if len(crates) > 1:
            out.append('<li class="crate">%s</li>' % E(crate))
        out += ["<li>%s</li>" % E(i[:MOST_ITEM] + ("\u2026" if len(i) > MOST_ITEM else "")) for i in items[:MOST_ITEMS]]
        if len(items) > MOST_ITEMS:
            out.append('<li class="crate">and %d more</li>' % (len(items) - MOST_ITEMS))
    return "<ul>%s</ul>" % "".join(out)


def _proofs(version, archive, shown):
    """What the author declares unproved: the one thing that no other registry can say, so it leads the facts. `version`
    is the one whose archive was read, and the sentence names it if it is not the version that the page leads with."""
    counts = declared_counts(archive)
    if counts is None:
        why = "This site has not read the archive." if archive is None else \
            "This site did not read the archive of %s: %s." % (version.vers, archive.problem)
        return '<section aria-labelledby="proofs">\n<h2 id="proofs">Proofs</h2>\n<p class="small">%s</p>\n</section>' % E(why)
    rows = []
    for key, label in _OPEN:
        if counts[key]:
            rows.append('<li><details><summary><span>%s</span> <span class="num">%d</span></summary>%s</details></li>' % (
                label, counts[key], _items(archive.crates, key)))
        elif key != "unproved_tests":
            rows.append('<li><div><span>%s</span> <span class="num">0</span></div></li>' % label)
    return """<section aria-labelledby="proofs">
<h2 id="proofs">Proofs</h2>
<ul class="proofs">%s</ul>
<p>Declared by the author%s. Only your own build checks the proofs.</p>
</section>""" % ("".join(rows), " for %s" % E(version.vers) if version.yanked or version is not shown else "")


def _names(items):
    """A list of names, the first MOST_NAMES in sight and the others behind a disclosure."""
    more = ""
    if len(items) > MOST_NAMES:
        more = "<details><summary>%d more</summary>%s</details>" % (len(items) - MOST_NAMES, "<br>".join(items[MOST_NAMES:]))
    return "<br>".join(items[:MOST_NAMES]) + more


def _facts(package, by_name):
    """The facts of the version that the page leads with. A fact that the package does not have is not there."""
    record = package.shown.record

    def pack(other):
        return '<a href="../%s/">%s</a>' % (E(other), E(other)) if other in by_name else "%s (not in this index)" % E(other)

    facts = []
    repo = record.get("repository")
    if repo:
        facts.append(("Repository", ext(repo, E(re.sub(r"^https://|/$", "", repo)) if https_url(repo) else E(repo))))
    facts.append(("License", E(record["license"])))
    facts.append(("Owner" if len(package.owners) == 1 else "Owners", _names([E(o["login"]) for o in package.owners])))
    if record["requires"]:
        facts.append(("Depends on", _names(['%s <span class="v">%s+</span>' % (pack(k), E(v)) for k, v in record["requires"].items()])))
    if package.dependents:
        facts.append(("Used by", _names([pack(who) for who, _, _ in package.dependents])))
    if record["crates"] != [package.name]:
        facts.append(("Crates", _names(["<code>%s</code>" % E(c) for c in record["crates"]])))
    return '<dl class="facts">\n%s\n</dl>' % "\n".join("<dt>%s</dt><dd>%s</dd>" % fact for fact in facts)


def _versions(package):
    """Every version, newest first. The hash and the download are behind the version's own disclosure."""
    rows = []
    for v in package.versions:
        tag = TAGS["yanked"] if v.yanked else TAGS["latest"] if v is package.latest else ""
        reason = '<p class="reason">%s</p>' % E(v.reason) if v.yanked and v.reason else ""
        rows.append("""<li%s>
<details><summary><span class="v">%s</span>%s<span class="size num">%s</span></summary>
<p class="sha"><span class="sr">SHA-256 </span>%s</p>
<p>%s</p></details>%s
</li>""" % (' class="yanked"' if v.yanked else "", E(v.vers), tag, E(size_text(v.record["size"])), E(v.record["sha256"]),
            ext(v.record["url"], "Download %s" % E(v.vers)), reason))
    return '<section class="history" aria-labelledby="versions">\n<h2 id="versions">Versions</h2>\n<ul class="versions">\n%s\n</ul>\n</section>' % "\n".join(rows)


def package_page(package, by_name, archive_for, opt):
    name, shown = package.name, package.shown
    chosen, archive = shown, archive_for(package, shown)
    for version in package.versions:  # the version of the page, or else the newest one that has an archive
        if archive is not None:
            break
        chosen, archive = version, archive_for(package, version)
    if archive is None:
        chosen = shown
    readme = ""
    if archive is not None and not archive.problem and archive.readme is not None:
        cut = '<p class="muted">The readme is cut here: it is more than %d KiB. The rest is in the archive.</p>' % (MOST_README >> 10) if archive.cut else ""
        readme = '<section class="readme" aria-labelledby="readme">\n<h2 class="sr" id="readme">Readme</h2>\n%s%s\n</section>\n' % (
            render_markdown(archive.readme, name), cut)
    description = package.description
    body = """<h1>{name} <span class="v">{vers}</span>{yank}</h1>
{desc}{add}
<div class="cols">
{readme}<aside aria-label="About {name}">
{proofs}
<section>
{facts}
</section>
</aside>
{versions}
</div>""".format(name=E(name), vers=E(shown.vers), yank=TAGS["yanked"] if shown.yanked else "",
                 desc='<p class="desc">%s</p>\n' % E(description) if description else "", add=_add(package, opt), readme=readme,
                 versions=_versions(package), proofs=_proofs(chosen, archive, shown), facts=_facts(package, by_name))
    title = "%s %s%s | Rattle crates" % (name, shown.vers, " (yanked)" if shown.yanked else "")
    return shell(title, (description or "A package of Open Rattle.")[:200], body, "../../")


# ---------------------------------------------------------------------------------------------------------------------
# Files.


class Writer:
    """Writes files below one folder and nowhere else. A path is checked here on its own, so the site does not rely
    on the validator alone: each segment is plain (a letter or a digit first, so Jekyll would skip none of them), none is
    `.` or `..`, no two paths differ only by case, a file is never overwritten, no file is also a folder, and the real
    path stays inside the folder. The one file that starts with a dot is `.nojekyll`."""

    def __init__(self, root):
        self.root = os.path.realpath(root)
        self.files = {}  # lower-case path -> path
        self.dirs = set()  # lower-case paths of the folders made so far
        self.bytes = 0

    def path(self, rel):
        parts = rel.split("/")
        if rel not in _ROOT_FILES and (not parts or any(_SEGMENT.fullmatch(p) is None or p.endswith(".") for p in parts)):
            raise SiteError("a file named %r would not stay inside the output folder" % clean(rel)[:80])
        key = rel.lower()
        if key in self.files:
            raise SiteError("two files have the same name when case is ignored: %r" % clean(rel)[:80])
        prefixes = ["/".join(parts[:n]).lower() for n in range(1, len(parts))]
        if key in self.dirs or any(prefix in self.files for prefix in prefixes):
            raise SiteError("a file and a folder would have the same name: %r" % clean(rel)[:80])
        full = os.path.realpath(os.path.join(self.root, *parts))
        if os.path.commonpath([self.root, full]) != self.root or full == self.root:
            raise SiteError("a file named %r would be outside the output folder" % clean(rel)[:80])
        self.files[key] = rel
        self.dirs.update(prefixes)
        return full

    def write(self, rel, data):
        full = self.path(rel)
        os.makedirs(os.path.dirname(full), exist_ok=True)
        data = data.encode("utf-8") if isinstance(data, str) else data
        with open(full, "xb") as file:
            file.write(data)
        self.bytes += len(data)

    @property
    def count(self):
        return len(self.files)


def check_names(packages):
    """A page is written under the package's name, so the name is checked again here, whatever the validator did."""
    seen = set()
    for package in packages:
        if _NAME_OK.fullmatch(package.name) is None or package.name in _DEVICES:
            raise SiteError("the package name %r cannot be a folder of the site" % clean(package.name)[:48])
        if package.name.lower() in seen:
            raise SiteError("two packages have the same name when case is ignored")
        seen.add(package.name.lower())


def search_json(packages):
    """Name, description and latest version of each package, for other tools. The search of the home page reads its list."""
    entries = [{"name": p.name, "description": clean(p.description), "version": p.shown.vers, "yanked": p.shown.yanked} for p in packages]
    text = json.dumps(entries, separators=(",", ":"), ensure_ascii=True)
    text = text.replace("<", "\\u003c").replace(">", "\\u003e").replace("&", "\\u0026")
    if len(text.encode("ascii")) > MOST_SEARCH_BYTES:
        raise SiteError("search.json would have %d bytes, and the most is %d" % (len(text), MOST_SEARCH_BYTES))
    return text + "\n"


def build(tree, out, packages_dir=None, log=None, options=None):
    """Check the index `tree` with the validator and write the site into the folder `out`. Returns the counts.
    Raises `bi.Stop` if the validator refuses the index, and SiteError if the site cannot be written."""
    verdict = bi.lint(tree)
    packages = load_packages(tree)
    return write_site(tree, packages, out, packages_dir, log, verdict.detail, options)


def write_site(tree, packages, out, packages_dir=None, log=None, detail="", options=None):
    opt = options or Options()
    check_names(packages)
    css = style_sheet()
    if os.path.lexists(out):
        if not os.path.isdir(out) or os.path.islink(out) or os.listdir(out):
            raise SiteError("the output folder %r exists and is not an empty folder" % clean(out)[:100])
    else:
        os.makedirs(out)
    by_name = {p.name: p for p in packages}
    writer = Writer(out)
    cache = {}
    counts_of, problems = {}, []
    if packages_dir is not None:
        # every archive once, for what the home page and search.json show and for the mistakes of the caller; only the
        # numbers are kept, so that 10,000 readmes are never in memory at once
        for package in packages:
            for version in package.versions:
                archive = read_archive(packages_dir, package, version)
                if archive is None:
                    continue
                if archive.problem:
                    problems.append("%s %s: %s" % (package.name, version.vers, archive.problem))
                if version is package.shown:
                    counts_of[package.name] = declared_counts(archive)

    def archive_for(package, version):
        if packages_dir is None:
            return None
        key = (package.name, version.vers)
        if key not in cache:
            cache[key] = read_archive(packages_dir, package, version)
        return cache[key]

    def decl(package):
        return counts_of.get(package.name)

    writer.write("index.html", home_page(packages, decl))
    writer.write("404.html", not_found_page(opt, css))
    for package in packages:
        cache.clear()
        writer.write("p/%s/index.html" % package.name, package_page(package, by_name, archive_for, opt))
    writer.write("search.json", search_json(packages))
    writer.write("style.css", css)
    for asset in ASSET_FILES:
        with open(os.path.join(ASSETS, asset), "rb") as file:
            writer.write(asset, file.read())
    for font in FONT_FILES:
        with open(os.path.join(FONTS_FROM, font), "rb") as file:
            writer.write("fonts/" + font, file.read())
    writer.write(_NOJEKYLL, b"")
    writer.write(_HEADERS, headers_file(opt, css))
    for path in sorted(tree.files):
        if path in ("config.json", "reserved.txt") or bi.package_name(path) is not None:
            data = b"".join(tree.chunks(path))
            writer.write(opt.index_path(path), data)
    counts = {"packages": len(packages), "versions": sum(len(p.versions) for p in packages), "files": writer.count,
              "bytes": writer.bytes, "archive_problems": problems}
    if writer.count > MOST_PAGES_FILES and log:
        log("warning: %d files, and Cloudflare Pages allows %s on the Free plan" % (writer.count, format(MOST_PAGES_FILES, ",")))
    if writer.bytes > MOST_SITE_BYTES and log:
        log("warning: the site is %s bytes, and GitHub Pages sites may be no larger than %s bytes (1 GB)" % (
            format(writer.bytes, ","), format(MOST_SITE_BYTES, ",")))
    return counts


def main(argv=None):
    parser = argparse.ArgumentParser(description="Build the package website (crates.openrattle.org) from an index folder.")
    parser.add_argument("index", help="the index folder")
    parser.add_argument("out", help="the folder to write the site into (new or empty)")
    parser.add_argument("--packages", metavar="DIR", help="the archives, DIR/NAME-VERSION.zip")
    parser.add_argument("--index-at", metavar="DIR", default=INDEX_AT,
                        help="the folder of the site that holds the index files; `.` for the top of the site (default: %(default)s)")
    parser.add_argument("--site-url", metavar="URL", default=SITE_URL,
                        help="the address of the site, https and ending in / (default: %(default)s)")
    parser.add_argument("--add-by-name", action="store_true",
                        help="offer `cargo rattle add NAME` and not `cargo rattle add URL` (for when step 2 of the RFC exists)")
    args = parser.parse_args(argv)

    def log(text):
        print(text, file=sys.stderr)

    try:
        options = Options(args.index_at, args.site_url, args.add_by_name)
        tree = bi.DirTree(args.index)
        counts = build(tree, args.out, args.packages, log, options)
    except bi.Stop as stop:
        log("the index is refused, and no site is built: %s %s: %s" % (stop.status, stop.code, stop.detail))
        return 1
    except (SiteError, OSError) as error:
        log("cannot build the site: %s" % clean(error))
        return 3
    print("built %d packages, %d versions, %d files" % (counts["packages"], counts["versions"], counts["files"]))
    for problem in counts["archive_problems"]:
        log("error: an archive in %s was not read, and its page says so. %s" % (clean(args.packages)[:100], problem))
    return 4 if counts["archive_problems"] else 0


if __name__ == "__main__":
    sys.exit(main())
