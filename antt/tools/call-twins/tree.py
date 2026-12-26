#!/usr/bin/env python3
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

"""tree.py SRC DST

A copy of a tree of libraries (say a folder that holds copies of lib/ and port/) in which EVERY one-line clause that has a recursive call,
at the top level or indented (under 'where', in a block), begins with an 'unfold … in': twins.py's mode U for whole libraries at once, so that real texts go down the road on which nothing is
carried from the reading of a clause as written. 'antt check' on a library of DST should say what it says of the one in SRC, with two
declarations more for each file changed. Prints how many files and clauses it changed.

A clause counts as recursive if its right-hand side names its first word. So a clause of an infix operator, 'P ⊢ Q = …', is taken too where
the right-hand side names P: that changes nothing of what it says. NOT REACHED: a clause that runs over several lines; those are counted."""

import os
import re
import shutil
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
# (importing antt_words must leave no __pycache__ in the source tree)
sys.dont_write_bytecode = True
try:
    from ..antt_words import MARKS, RESERVED
    from .twins import after_the_header
except ImportError:  # run by its path
    from antt_words import MARKS, RESERVED
    from twins import after_the_header

if len(sys.argv) != 3:
    sys.exit(__doc__)
src, dst = sys.argv[1:3]
# DST is removed whole below, so it must not be SRC, hold SRC, or stand inside SRC.
src_at, dst_at = os.path.realpath(src), os.path.realpath(dst)
if os.path.commonpath([src_at, dst_at]) in (src_at, dst_at):
    sys.exit("tree.py: DST must stand apart from SRC: " + dst)
Z = "data ZZ0 : Type 0 where\n  zz0c : ZZ0\n  zz1c : ZZ0\n\nzzdd : ZZ0 → ZZ0\nzzdd x = x\n\n"
HEAD = "let zz00 : ZZ0 = unfold zzdd in zz0c in "


def top_eq(ln):
    d = 0
    for i, c in enumerate(ln):
        if c in "({[":
            d += 1
        elif c in ")}]":
            d -= 1
        elif d == 0 and ln.startswith(" = ", i):
            return i
    return -1


if os.path.exists(dst):
    shutil.rmtree(dst)
shutil.copytree(src, dst)
files = clauses = multi = indented = 0
for d, _, fs in os.walk(dst):
    for f in fs:
        if not f.endswith(".antt") or f.endswith(".core.antt"):
            continue
        p = os.path.join(d, f)
        lines = open(p, encoding="utf8").read().split("\n")
        n = 0
        for i, ln in enumerate(lines):
            s = ln.lstrip(" ")
            ind = len(ln) - len(s)
            if not s or s.startswith("--"):
                continue
            m = re.match(r"^([^\s=:(){}]+)\s", s)
            e = top_eq(ln)
            if not m or m.group(1) in RESERVED or m.group(1) in MARKS or e < 0:
                continue
            name = m.group(1)
            body = ln[e + 3 :]
            j = i + 1
            while j < len(lines) and (
                not lines[j].strip() or len(lines[j]) - len(lines[j].lstrip(" ")) > ind
            ):
                body += "\n" + lines[j]
                j += 1
            if not re.search(
                r"(?:^|(?<=[\s(]))" + re.escape(name) + r"(?=[\s)])", body
            ):
                continue
            if any(x.strip() for x in lines[i + 1 : j]):
                multi += 1
                continue
            lines[i] = ln[: e + 3] + HEAD + ln[e + 3 :]
            n += 1
            indented += ind > 0
        if n:
            lines.insert(after_the_header(lines), Z)
            open(p, "w", encoding="utf8").write("\n".join(lines))
            files += 1
            clauses += n
print(
    "files changed",
    files,
    "clauses",
    clauses,
    "of which on an indented line",
    indented,
    "| recursive clauses that run over several lines, left as they are",
    multi,
)
