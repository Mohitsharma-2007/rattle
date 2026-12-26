"""Fail when a document links to a file or a heading in the repo that isn't there.

Checks relative links ([text](path) and [text](path#anchor)) in every
tracked .md file outside third_party/ and in the YAML documents at the root
(CONTRIBUTING.yaml, ROADMAP.yaml and the rest hold Markdown links too). The
file must exist, and an #anchor into a .md file must be one of its headings,
as GitHub names them. Web links, mailto: and in-page #anchors are not
checked. Prints a GitHub error per broken link.

Usage: md_links.py [FILE ...]   (no files: every tracked document)
"""
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# [text](target) or [text](target "title"); not images of web URLs, not code.
LINK = re.compile(r"(?<!\\)\[(?:[^\]\\]|\\.)*\]\(\s*<?([^)\s>]+)>?(?:\s+\"[^\"]*\")?\s*\)")
FENCE = re.compile(r"^\s*(`{3,}|~{3,})(.*)$")
SKIP = ("http://", "https://", "mailto:", "#", "ftp://")


def tracked_markdown():
    """Every tracked .md file outside third_party/, and the root's YAML documents."""
    out = subprocess.run(["git", "ls-files", "-z", "*.md", ":(glob)*.yaml"], cwd=ROOT, capture_output=True,
                         check=True).stdout
    return [p for p in out.decode().split("\0") if p and "third_party/" not in p]


def anchors(text):
    """The anchors GitHub gives a Markdown file: one per heading, and each id="..." written by hand."""
    out, seen, opener = set(re.findall(r"""\b(?:id|name)=["']([^"']+)["']""", text)), {}, ""
    for line in text.splitlines():
        fence = FENCE.match(line)
        if fence and (not opener or (fence[1][0] == opener[0] and len(fence[1]) >= len(opener))):
            opener = "" if opener else fence[1]
            continue
        heading = None if opener else re.match(r" {0,3}#{1,6}[ \t]+(.*?)[ \t]*#*[ \t]*$", line)
        if not heading:
            continue
        words = re.sub(r"\[((?:[^\]\\]|\\.)*)\]\([^)]*\)", r"\1", heading[1])  # a link counts by its text
        words = re.sub(r"<[^>]+>", "", words).strip().lower()
        slug = "".join(c for c in words if c.isalnum() or c in " -_").replace(" ", "-")
        n = seen.get(slug, 0)
        seen[slug] = n + 1
        out.add(slug if n == 0 else f"{slug}-{n}")
    return out


def broken(rel, text):
    """Yield (line number, target) for each relative link whose file is missing."""
    base = (ROOT / rel).parent
    opener = ""
    for n, line in enumerate(text.splitlines(), 1):
        fence = FENCE.match(line)
        if opener:
            if fence:
                marker, tail = fence.groups()
                if marker[0] == opener[0] and len(marker) >= len(opener) and not tail.strip(" \t"):
                    opener = ""
            continue
        if fence:
            marker, tail = fence.groups()
            if marker[0] == "~" or "`" not in tail:
                opener = marker
                continue
        line = re.sub(r"`[^`]*`", "", line)  # inline code is not a link
        for target in LINK.findall(line):
            if target.startswith(SKIP):
                continue
            path, _, anchor = target.partition("#")
            path = path.split("?", 1)[0]
            if not path:
                continue
            where = ROOT / path.lstrip("/") if path.startswith("/") else base / path
            if not where.exists():
                yield n, target
            elif anchor and where.suffix == ".md" and where.is_file():
                if anchor.lower() not in anchors(where.read_text(encoding="utf-8", errors="replace")):
                    yield n, target


def main(argv):
    files = argv or tracked_markdown()
    bad = 0
    for rel in files:
        for n, target in broken(rel, (ROOT / rel).read_text(encoding="utf-8")):
            print(f"::error file={rel},line={n}::broken link to {target}")
            bad += 1
    print(f"md-links: {len(files)} files, {bad} broken links")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
