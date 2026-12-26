#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Fail when a YAML document at the root of the repository breaks its own shape.

Every *.yaml at the root must

1. be readable by docs/templates/project-yaml/check_project_yaml.py, which
   refuses a key written twice, a tab and a line at the wrong depth (a common
   YAML reader keeps the last of two equal keys and says nothing);
2. be a mapping with schema: and document:, where document: is its file name
   (NO_DOCUMENT names the one file whose format has none);
3. give every row of a list named under its own row_shapes: the fields listed
   there, and have that list;
4. use an id once in a list.

And every top-level folder with a tracked file is in a lane of AUDIT.yaml, so
a new folder cannot go without an audit; a lane's path must exist.

Usage: root_yaml.py   (no options; exit 1 and one line for each problem)
"""
import subprocess
import sys
from pathlib import Path

from project_yaml import checker

ROOT = Path(__file__).resolve().parents[2]
# Its shape is the Redtest checklist's own, which has no document: key.
NO_DOCUMENT = {"REDTEST-CHECKLIST.yaml"}


def lists(value, where=""):
    """(place, list) for each list anywhere in a document."""
    if isinstance(value, dict):
        for key, inner in value.items():
            yield from lists(inner, f"{where}.{key}" if where else key)
    elif isinstance(value, list):
        yield where, value
        for i, inner in enumerate(value):
            name = inner.get("id", i) if isinstance(inner, dict) else i
            yield from lists(inner, f"{where}[{name}]")


def shape_problems(name, doc):
    out = []
    for key in ("schema", "document"):
        if not doc.get(key) and not (key == "document" and name in NO_DOCUMENT):
            out.append(f"{name}: has no {key}:")
    if doc.get("document") and doc["document"] != Path(name).stem:
        out.append(f"{name}: document is {doc['document']!r}, the file's name says {Path(name).stem!r}")
    for key, fields in (doc.get("row_shapes") or {}).items():
        rows = doc.get(key)
        if not isinstance(rows, list):
            out.append(f"{name}: row_shapes names {key}, which is not a list in the file")
            continue
        for i, row in enumerate(rows):
            label = (row.get("id") if isinstance(row, dict) else None) or i
            missing = [f for f in fields if not isinstance(row, dict) or row.get(f) in (None, "", [])]
            if missing:
                out.append(f"{name}: {key} row {label} has no {', '.join(missing)}")
    for where, rows in lists(doc):
        seen = set()
        for row in rows:
            one = row.get("id") if isinstance(row, dict) else None
            if one is None:
                continue
            if one in seen:
                out.append(f"{name}: the id {one} is twice in {where}")
            seen.add(one)
    return out


def lane_problems(audit, tracked):
    """The folders no lane of AUDIT.yaml names, and the lane paths that are gone."""
    paths = {p.rstrip("/") for lane in audit.get("lanes") or [] for p in lane.get("paths") or []}
    folders = {p.split("/", 1)[0] for p in tracked if "/" in p}
    out = [f"AUDIT.yaml: the folder {f} is in no lane" for f in sorted(folders - paths)]
    there = set(tracked) | {"/".join(p.split("/")[:n]) for p in tracked for n in range(1, p.count("/") + 1)}
    return out + [f"AUDIT.yaml: a lane names {p}, which is not in the repository" for p in sorted(paths - there)]


def problems(root, tracked):
    reader = checker()
    out, audit = [], None
    names = sorted(p for p in tracked if "/" not in p and p.endswith(".yaml"))
    for name in names:
        try:
            doc = reader.load((root / name).read_text(encoding="utf-8"), name)
        except reader.Unreadable as e:
            out.append(str(e))
            continue
        if not isinstance(doc, dict):
            out.append(f"{name}: must be a mapping at the top level")
            continue
        out += shape_problems(name, doc)
        if name == "AUDIT.yaml":
            audit = doc
    if "AUDIT.yaml" not in names:
        out.append("AUDIT.yaml: missing at the root")
    if audit is not None:
        out += lane_problems(audit, tracked)
    return out, len(names)


def main():
    listed = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, check=True, capture_output=True).stdout
    found, count = problems(ROOT, [p for p in listed.decode("utf-8").split("\0") if p])
    for line in found:
        print(f"::error::{line}")
    if found:
        return 1
    print(f"root-yaml: {count} documents, each readable and in its own shape; every top-level folder has an audit lane")
    return 0


if __name__ == "__main__":
    sys.exit(main())
