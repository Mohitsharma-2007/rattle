#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Check a repository's root YAML documents against the project YAML templates.

Copy this file and the templates folder into your repository (or point
--templates at them) and run it in CI and in a pre-commit hook:

    python3 check_project_yaml.py --templates docs/templates/project-yaml --root .

It fails, with one line per problem, when:

1. a template has no file of the same name at the root (every one is mandatory);
2. a root file's `schema:` or `document:` differs from its template's;
3. a top-level key of the template is missing from the root file;
4. a row in a list named under the template's `row_shapes:` lacks one of the
   fields listed there for it;
5. a `*.yaml` or `*.md` file at the root is not listed under DOCUMENTATION.yaml's
   `body: ownership:`.

It needs only Python 3 (no YAML library): it reads the block-style subset of
YAML the templates use, and says so when a line is outside that subset.
"""
import argparse
import json
import re
import sys
from pathlib import Path


class Unreadable(ValueError):
    pass


def _scalar(text):
    text = text.strip()
    if text in ("", "~", "null"):
        return None
    if text == "[]":
        return []
    if text == "{}":
        return {}
    if text[0] in "[{" and not _is_closed(text):
        raise Unreadable(f"the brackets of {text!r} do not match on this line")
    if text[0] == "[":
        return [_scalar(p) for p in _split_flow(text[1:-1])]
    if text[0] == "{":
        out = {}
        for part in _split_flow(text[1:-1]):
            key, _, value = part.partition(":")
            name = _unquote(key.strip())
            if name in out:
                raise Unreadable(f"duplicate key {name!r}")
            out[name] = _scalar(value)
        return out
    return _unquote(text)


def _unquote(text):
    if len(text) < 2 or text[0] != text[-1] or text[0] not in "\"'":
        return text
    if text[0] == "'":
        return text[1:-1].replace("''", "'")
    # YAML's double-quoted escapes are JSON's and a few more.
    as_json = re.sub(r"\\(?:x([0-9a-fA-F]{2})|(.))", lambda m: f"\\u00{m[1]}" if m[1] else {"\\ ": " ", "\\e": "\\u001b", "\\0": "\\u0000"}.get(m[0], m[0]), text)
    try:
        return json.loads(as_json, strict=False)
    except ValueError:
        raise Unreadable(f"an escape this reader does not know in {text!r}") from None


def _quote_end(text, start):
    """The index after the quoted text opening at start, or None if it stays open."""
    quote, i = text[start], start + 1
    while i < len(text):
        if quote == '"' and text[i] == "\\":
            i += 2
        elif text[i] != quote:
            i += 1
        elif quote == "'" and text[i + 1 : i + 2] == "'":
            i += 2
        else:
            return i + 1
    return None


def _is_closed(text):
    """Whether the bracket that opens a flow list or mapping closes at the very end of it."""
    closers, i = [], 0
    while i < len(text):
        ch = text[i]
        if ch in "\"'" and text[:i].rstrip()[-1:] in (":", "[", "{", ","):
            i = _quote_end(text, i) or len(text)
            continue
        if ch in "[{":
            closers.append("]" if ch == "[" else "}")
        elif ch in "]}":
            if closers.pop() != ch:
                return False
            if not closers:
                return i + 1 == len(text)
        i += 1
    return False


def _split_flow(text):
    """Split a flow list or mapping body on top-level commas."""
    parts, depth, start, i = [], 0, 0, 0
    while i < len(text):
        ch = text[i]
        if ch in "\"'" and text[start:i].rstrip()[-1:] in ("", ":", "[", "{", ","):
            i = _quote_end(text, i) or len(text)
            continue
        if ch in "[{":
            depth += 1
        elif ch in "]}":
            depth -= 1
        elif ch == "," and depth == 0:
            parts.append(text[start:i])
            start = i + 1
        i += 1
    if text[start:].strip():
        parts.append(text[start:])
    return [p.strip() for p in parts if p.strip()]


KEY = re.compile(r"^([^\s:#\-\[{\"'][^:]*?|\"(?:[^\"\\]|\\.)*\"|'(?:[^']|'')*'):(?:\s+(.*))?$")
BLOCK = re.compile(r"[>|][+-]?")


def _value_start(body):
    """Where the value on this line begins, after its dashes and its key, and
    where its owner does: the key, or the last dash if there is no key."""
    at = dash = 0
    while body.startswith("- ", at):
        dash = at
        at += 2
        at += len(body) - at - len(body[at:].lstrip())
    match = KEY.match(body[at:])
    if match:
        return at + (match.start(2) if match.group(2) is not None else match.end()), at
    return at, dash


def _comment_at(text, start):
    """Where a comment opens in a value: (index or None, is a quote still open)."""
    i, flow = start, text[start : start + 1] in ("[", "{")
    while i < len(text):
        before = text[start:i].rstrip()[-1:]
        if text[i] in "\"'" and (not before or (flow and before in "[{,:")):
            i = _quote_end(text, i)
            if i is None:
                return None, True
        elif text[i] == "#" and (i == 0 or text[i - 1] in " \t"):
            return i, False
        else:
            i += 1
    return None, False


def _lines(text, name):
    """(number, indent, body) for each line with content, comments removed and
    quoted text that runs over several lines joined into one."""
    out, raws, at = [], text.splitlines(), 0
    while at < len(raws):
        raw, number = raws[at], at + 1
        at += 1
        body = raw.strip()
        if not body or body.startswith("#"):
            continue
        if "\t" in raw[: len(raw) - len(raw.lstrip())]:
            raise Unreadable(f"{name}:{number}: indent with spaces, not tabs")
        indent = len(raw) - len(raw.lstrip())
        start, owner = _value_start(body)
        comment, is_open = _comment_at(body, start)
        while is_open:
            if at == len(raws):
                raise Unreadable(f"{name}:{number}: a quote opens here and never closes")
            follow = raws[at].strip()
            at += 1
            if body[start] == '"' and re.search(r"(?<!\\)(?:\\\\)*\\$", body):
                body = body[:-1] + follow
            else:
                body += " " + follow
            comment, is_open = _comment_at(body, start)
        if comment is not None:
            body = body[:comment].rstrip()
        out.append((number, indent, body))
        if BLOCK.fullmatch(body[start:]):
            # Block text is taken as written: a # or a quote in it means nothing.
            # Under "- key: |" it ends at the key's column, where the row's next key stands.
            while at < len(raws) and (not raws[at].strip() or len(raws[at]) - len(raws[at].lstrip()) > indent + owner):
                if raws[at].strip():
                    out.append((at + 1, len(raws[at]) - len(raws[at].lstrip()), raws[at].strip()))
                at += 1
    return out


def load(text, name="<yaml>"):
    """Parse the block-style YAML subset the templates use."""
    lines = _lines(text, name)
    value, at = _block(lines, 0, 0, name)
    if at != len(lines):
        raise Unreadable(f"{name}:{lines[at][0]}: unexpected indentation")
    return value


def _block(lines, at, indent, name):
    if at >= len(lines):
        return None, at
    if lines[at][2].startswith("- ") or lines[at][2] == "-":
        return _list(lines, at, lines[at][1], name)
    return _mapping(lines, at, lines[at][1], name)


def _folded(lines, at, indent):
    parts = []
    while at < len(lines) and lines[at][1] > indent:
        parts.append(lines[at][2])
        at += 1
    return " ".join(parts), at


def _value(lines, at, indent, rest, name):
    """The value after `key:` (rest) on a line at `indent`; returns (value, next)."""
    if rest and BLOCK.fullmatch(rest):
        return _folded(lines, at, indent)
    if rest is None or rest == "":
        if at < len(lines) and (lines[at][1] > indent or (lines[at][1] == indent and lines[at][2].startswith("- "))):
            return _block(lines, at, lines[at][1], name)
        return None, at
    try:
        value = _scalar(rest)
    except Unreadable as e:
        raise Unreadable(f"{name}:{lines[at - 1][0]}: {e}") from None
    # A plain scalar may continue on more deeply indented lines.
    while at < len(lines) and lines[at][1] > indent and isinstance(value, str) and rest[0] not in "\"'":
        if KEY.match(lines[at][2]) or lines[at][2].startswith("- "):
            raise Unreadable(f"{name}:{lines[at][0]}: a value cannot hold a nested block; is the indentation wrong?")
        value += " " + lines[at][2]
        at += 1
    return value, at


def _mapping(lines, at, indent, name):
    out = {}
    while at < len(lines) and lines[at][1] == indent and not lines[at][2].startswith("- "):
        number, _, body = lines[at]
        match = KEY.match(body)
        if not match:
            raise Unreadable(f"{name}:{number}: expected `key: value`, got {body!r}")
        key = _unquote(match.group(1).strip())
        if key in out:
            raise Unreadable(f"{name}:{number}: duplicate key {key!r}")
        out[key], at = _value(lines, at + 1, indent, match.group(2), name)
    return out, at


def _list(lines, at, indent, name):
    out = []
    while at < len(lines) and lines[at][1] == indent and (lines[at][2].startswith("- ") or lines[at][2] == "-"):
        number, _, body = lines[at]
        rest = body[1:].strip()
        match = KEY.match(rest)
        if match:
            # A mapping item: its first key sits on the dash line.
            inner = indent + 2
            item = {}
            key = _unquote(match.group(1).strip())
            item[key], at = _value(lines, at + 1, inner, match.group(2), name)
            if at < len(lines) and lines[at][1] == inner and not lines[at][2].startswith("- "):
                more, at = _mapping(lines, at, inner, name)
                for k in more:
                    if k in item:
                        raise Unreadable(f"{name}:{number}: duplicate key {k!r}")
                item.update(more)
            out.append(item)
        elif rest:
            item, at = _value(lines, at + 1, indent, rest, name)
            out.append(item)
        else:
            item, at = _block(lines, at + 1, indent + 2, name)
            out.append(item)
    return out, at


def problems(templates, root):
    """Every way the documents at `root` break the templates in `templates`."""
    out = []
    templates, root = Path(templates), Path(root)
    names = sorted(p.name for p in templates.glob("*.yaml"))
    if not names:
        return [f"{templates}: no templates found"]
    for name in names:
        try:
            template = load((templates / name).read_text(encoding="utf-8"), f"template {name}")
        except Unreadable as e:
            out.append(str(e))
            continue
        path = root / name
        if not path.is_file():
            out.append(f"{name}: missing at the root; copy it from {templates} and fill it in")
            continue
        try:
            doc = load(path.read_text(encoding="utf-8"), name)
        except Unreadable as e:
            out.append(str(e))
            continue
        if not isinstance(doc, dict):
            out.append(f"{name}: must be a mapping at the top level")
            continue
        for key in ("schema", "document"):
            if doc.get(key) != template.get(key):
                out.append(f"{name}: {key} is {doc.get(key)!r}, the template's is {template.get(key)!r}")
        for key in template:
            if key not in doc:
                out.append(f"{name}: the top-level key {key!r} is missing")
        for list_key, fields in (template.get("row_shapes") or {}).items():
            rows = doc.get(list_key)
            if rows in (None, []):
                continue
            if not isinstance(rows, list):
                out.append(f"{name}: {list_key} must be a list")
                continue
            for i, row in enumerate(rows):
                if not isinstance(row, dict):
                    out.append(f"{name}: {list_key}[{i}] must be a mapping with {', '.join(fields)}")
                    continue
                label = row.get("id") or row.get("name") or row.get("path") or i
                for field in fields:
                    if field not in row:
                        out.append(f"{name}: {list_key} row {label} has no {field!r}")
    documentation = root / "DOCUMENTATION.yaml"
    if documentation.is_file():
        try:
            listed = ((load(documentation.read_text(encoding="utf-8"), "DOCUMENTATION.yaml") or {})
                      .get("body") or {}).get("ownership") or {}
        except Unreadable:
            listed = None
        if listed is not None:
            for path in sorted(root.iterdir()):
                if path.is_file() and path.suffix in (".yaml", ".md") and path.name not in listed:
                    out.append(f"DOCUMENTATION.yaml: the root document {path.name} is not under body.ownership")
            for name in sorted(listed):
                if not (root / name).exists():
                    out.append(f"DOCUMENTATION.yaml: lists {name}, which is not at the root")
    return out


def main(argv=None):
    here = Path(__file__).resolve().parent
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--templates", default=str(here), help="the templates folder (default: this file's folder)")
    ap.add_argument("--root", default=".", help="the repository root to check (default: .)")
    args = ap.parse_args(argv)
    found = problems(args.templates, args.root)
    for message in found:
        print(message, file=sys.stderr)
    if found:
        return 1
    print(f"project-yaml: {args.root} follows every template in {args.templates}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
