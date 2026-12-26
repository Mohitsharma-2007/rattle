#!/usr/bin/env python3
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

"""Counts what docs/overview.md quotes of this folder, and writes the figures between its marks.

  counts.py           prints the figures
  counts.py --write   renews them there, with today's date

A code line holds a character once comments are removed; tests and test-only items do not count.
"""

import datetime
import pathlib
import re
import sys
import tomllib
from functools import cache

ROOT = pathlib.Path(__file__).resolve().parents[2]
TOKEN = re.compile(
    r"""//[^\n]*|/\*|(?<![A-Za-z0-9_])[bc]?r(#*)"|"(?:\\.|[^"\\])*"|'\\.[^']*'|'[^'\n]'""",
    re.S,
)
TEST = re.compile(
    r"#\[cfg\((test|antt_second_reading)\)\]"
    r"|#\[cfg\(any\((?:test,\s*antt_\w+|antt_\w+,\s*test)\)\)\]"
    r"|#\[cfg\(all\(test\b[^\]]*\)\]"
)
ITEM = re.compile(
    r'(pub(\s*\([^)]*\))?\s+)?((unsafe|const|async|extern(\s*"S*")?|default)\s+)*'
    r"(fn|mod|impl|struct|enum|trait|use|const|static|type|macro_rules|union|extern)\b"
)
# A crate is in no figure if a file of this name lies in its folder or in the one above.
NOT_COUNTED = "NOT-COUNTED"
ELABORATOR = ("elab", "matches", "tree", "values", "refiner", "tactics")
MOD = re.compile(r"(pub(\s*\([^)]*\))?\s+)?mod\s+(\w+)\s*;")


def fill(text: str, by: str) -> str:
    return re.sub(r"[^\n]", by, text)


def mask(src: str) -> str:
    """Blanks comments, and writes S over what strings and characters hold."""
    out, at = [], 0
    while found := TOKEN.search(src, at):
        start, end = found.span()
        out.append(src[at:start])
        if found[0] == "/*":
            depth = 1
            while depth and (mark := re.compile(r"/\*|\*/").search(src, end)):
                depth += 1 if mark[0] == "/*" else -1
                end = mark.end()
            out.append(fill(src[start:end], " "))
        elif found[0].startswith("//"):
            out.append(fill(found[0], " "))
        elif found[0].startswith("'"):
            out.append(fill(found[0], "S"))
        else:
            if found[1] is not None:
                close = '"' + found[1]
                end = src.index(close, end) + len(close)
            out.append('"' + fill(src[start + 1 : end - 1], "S") + '"')
        at = end
    return "".join(out) + src[at:]


def item_end(text: str, at: int, is_item: bool) -> int:
    depth = 0
    for j in range(at, len(text)):
        c = text[j]
        if c in "([{":
            depth += 1
        elif c in ")]}":
            if depth == 0:
                return j
            depth -= 1
            if depth == 0 and c == "}":
                rest = re.compile(r"[ \t]*([,;\n])").match(text, j + 1)
                # A braced use, const or macro_rules item ends in a ';' that is part of the item.
                if rest and rest[1] == ";":
                    return rest.end()
                if is_item or (rest and rest[1] == "\n"):
                    return j + 1
                if rest:
                    return rest.end()
        elif depth == 0 and (c == ";" or (c == "," and not is_item)):
            return j + 1
    return len(text)


def without_tests(text: str) -> tuple[str, list[str]]:
    """The text with test-only items blanked, and the modules that such items declare."""
    out, modules, at = [], [], 0
    while found := TEST.search(text, at):
        head = found.end()
        while True:
            head += len(text[head:]) - len(text[head:].lstrip())
            if not text.startswith("#[", head):
                break
            depth = 0
            for head in range(head + 1, len(text)):  # noqa: B020
                depth += (text[head] == "[") - (text[head] == "]")
                if depth == 0:
                    break
            head += 1
        end = item_end(text, head, bool(ITEM.match(text, head)))
        if declared := MOD.match(text, head):
            modules.append(declared[3])
        out += [text[at : found.start()], fill(text[found.start() : end], " ")]
        at = end
    return "".join(out) + text[at:], modules


@cache
def crates() -> dict[str, pathlib.Path]:
    """The folder of each crate that is counted, by the crate's name."""
    folders = ("crates/*", "kernels/*", "kernels/*/*")
    found = {
        tomllib.loads(path.read_text())["package"]["name"]: path.parent
        for at in folders
        for path in ROOT.glob(f"{at}/Cargo.toml")
    }
    return {
        name: at
        for name, at in found.items()
        if not any((it / NOT_COUNTED).exists() for it in (at, at.parent))
    }


@cache
def code_lines(crate: str) -> dict[str, int]:
    src = crates()[crate] / "src"
    lines, gated = {}, []
    for path in src.rglob("*.rs"):
        name = path.relative_to(src).as_posix()
        text, modules = without_tests(mask(path.read_text()))
        lines[name] = sum(1 for line in text.split("\n") if line.strip())
        at_root = name in ("lib.rs", "main.rs")
        folder = (
            ""
            if at_root
            else name.removesuffix("mod.rs").removesuffix(".rs").rstrip("/") + "/"
        )
        gated += [folder + module for module in modules]
    return {
        name: n
        for name, n in lines.items()
        if not any(name == g + ".rs" or name.startswith(g + "/") for g in gated)
    }


def figures() -> dict[str, int]:
    def total(crate: str, names: str = "") -> int:
        return sum(n for name, n in code_lines(crate).items() if re.match(names, name))

    def texts(folder: str) -> list[pathlib.Path]:
        return list((ROOT / folder).rglob("*.antt"))

    ports = texts("port/collections") + texts("port/cubical") + texts("port/seplogic")
    heads = [path.read_text()[:40] for path in texts("fixtures")]
    return {
        "terms": total("antt-terms"),
        "judge": total("antt-judge"),
        "proved": sum(total(it) for it in crates() if it.startswith("antt-proved")),
        "unproved": total("antt-proved", "(?!grammar)")
        + total("antt-proved-kernel", r"knot\.rs")
        + total("antt-proved-store", r"(raw|life|pool)\.rs")
        + total("antt-proved-wide"),
        "advice": total("antt-proved-kernel", "advice/")
        + total("antt-proved", "grammar")
        + total("antt-proved-store", r"hint\.rs"),
        "wire": total("antt-text", r"door(\.rs|/(client|read|write)\.rs)")
        + total("antt-bytes", r"wire\.rs")
        + total("antt-elab", r"session/kernel\.rs")
        + total("antt-terms", r"(behind|globals|published|syntax|native|trust)\.rs")
        + total("antt-appendvec"),
        "arena": total("antt-appendvec"),
        "native": total("antt-native"),
        "reader": total("antt-text", r"(binary|digest|hashed|wire)\.rs")
        + total("antt-bytes", r"(checksum|hash|items)\.rs"),
        "cache": total(
            "antt-elab",
            r"(artifact|records|judged|incr/|by_need|carried|stated|atomic_write|directory|appended|evacuate)",
        )
        + total("antt-formats")
        + total("antt-bytes", r"(bytes|reads)\.rs"),
        "core": total("antt-core")
        + total("antt-bytes", r"(straight|wire|items)\.rs")
        + total("antt-terms", r"prelude\.rs"),
        "printer": total(
            "antt-text",
            r"(print|names|quoted|digest|lexer|invisible_table|session|hashed|door(/write)?)\.rs",
        )
        + total(
            "antt-terms",
            r"(globals|published|syntax(/scratch)?|native|data|record|level)\.rs",
        )
        + total("antt-bytes", r"(hash|made|atoms)\.rs")
        + total("antt-appendvec"),
        "session": total("antt-elab", "session"),
        "elaborator": sum(total(f"antt-{crate}") for crate in ELABORATOR),
        # (neither `antt` nor `antt-core` links antt-export)
        "whole": sum(total(crate) for crate in crates() if crate != "antt-export"),
        "library-lines": sum(
            path.read_text().count("\n") for path in texts("lib") + ports
        ),
        "accept": sum(head.startswith("-- expect: accept") for head in heads),
        "reject": sum(head.startswith("-- expect: reject") for head in heads),
        "tests": sum(
            path.read_text().count("#[test]")
            for path in {p for at in crates().values() for p in at.rglob("*.rs")}
        ),
    }


def main() -> None:
    found = {name: f"{n:,}" for name, n in figures().items()}
    if sys.argv[1:] != ["--write"]:
        print("\n".join(f"{name}\t{n}" for name, n in found.items()))
        return
    found["counted"] = datetime.datetime.now(tz=datetime.UTC).date().isoformat()
    page = ROOT / "docs" / "overview.md"
    text = page.read_text()
    for name, n in found.items():
        text = re.sub(rf"(<!--{name}-->)[^<]*(<!---->)", rf"\g<1>{n}\g<2>", text)
    page.write_text(text)


if __name__ == "__main__":
    main()
