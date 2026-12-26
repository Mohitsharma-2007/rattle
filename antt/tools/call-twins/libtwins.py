#!/usr/bin/env python3
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

"""libtwins.py PROG OUT.tsv ROOT

Twins of REAL library modules, one argument at a time. ROOT holds copies of libraries' trees (say of lib/ and port/). For every top-level
one-line clause with a recursive call in a module under ROOT, and every explicit argument of such a call: the module with twins.py's mode S,
B or H applied at that argument (S and B with an 'unfold … in' at the head of every such clause of the module). The module is then checked
ALONE, in the project whose antt-project.json stands nearest above it, the other modules as written and out of a warm cache.

OUT.tsv gets a row a twin: project, file, line, column, position, mode, exit, the first refusal's kind, 'panic'.
(Exit 2, NoModule: a file that no 'mod' line names; its twins say nothing.) Prints counts by mode. libcompare.py holds two such tables together. WORKERS=n copies of ROOT are made under TMP (default 8,
/tmp) and removed at the end."""

import os
import re
import shutil
import subprocess
import sys
import tempfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
# (importing twins or antt_words must leave no __pycache__ in the source tree)
sys.dont_write_bytecode = True
try:
    from .twins import HEAD, Z, after_the_header, calls, simple_domains, top_eq
except ImportError:  # run by its path
    from twins import HEAD, Z, after_the_header, calls, simple_domains, top_eq

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
try:
    from ..antt_words import ANY_MARKS
except ImportError:  # run by its path
    from antt_words import ANY_MARKS

prog, out, root = sys.argv[1], sys.argv[2], os.path.abspath(sys.argv[3])
W = int(os.environ.get("WORKERS", "8"))
KIND = re.compile(r"^\S+?:\d+:\d+: (\w+):", re.M)


def project_of(p):
    d = os.path.dirname(p)
    while d.startswith(root):
        if os.path.exists(os.path.join(d, "antt-project.json")):
            return os.path.relpath(d, root)
        d = os.path.dirname(d)
    return None


specs = []
for d, _, fs in sorted(os.walk(root)):
    for f in sorted(fs):
        if not f.endswith(".antt") or f.endswith(".core.antt"):
            continue
        p = os.path.join(d, f)
        project = project_of(p)
        if project is None:
            continue
        lines = open(p, encoding="utf8").read().split("\n")
        rec = {}
        sigs = {}
        for ln in lines:
            m = re.match(ANY_MARKS + r"([^\s=:(){}]+)(?: \{[^}]*\})? : (.*)$", ln)
            if m:
                sigs[m.group(1)] = simple_domains(m.group(2))
        for i, ln in enumerate(lines):
            if ln.startswith("--") or ln.startswith(" ") or not ln.strip():
                continue
            if i + 1 < len(lines) and lines[i + 1].startswith(" "):
                continue
            c = calls(ln)
            if c:
                rec[i] = c
        for i, spans in rec.items():
            for a, b, name, pos in spans:
                doms = sigs.get(name, [])
                for mode in ("S", "B", "H"):
                    if mode == "B" and not (pos < len(doms) and doms[pos]):
                        continue
                    specs.append(
                        (
                            project,
                            os.path.relpath(p, root),
                            i,
                            a,
                            b,
                            pos,
                            mode,
                            doms[pos] if mode == "B" else "",
                            tuple(rec),
                        )
                    )
projects = sorted({s[0] for s in specs})


def twin(text, spec):
    _, _, i, a, b, _, mode, dom, recs = spec
    lines = text.split("\n")
    ln = lines[i]
    e = top_eq(ln)
    arg = ln[a:b]
    if mode == "H":
        lines[i] = ln[:a] + "?" + ln[b:]
        return "\n".join(lines)
    for j in recs:
        if j != i:
            ej = top_eq(lines[j])
            lines[j] = lines[j][: ej + 3] + HEAD + lines[j][ej + 3 :]
    if mode == "S":
        x = ln[:a] + "(zzidw zzm " + arg + ")" + ln[b:]
        lines[i] = (
            x[: e + 3]
            + HEAD
            + "let zzm : ZZ0 = _ in zzsq {b = zzm} ("
            + x[e + 3 :]
            + ") zzrf"
        )
    else:
        x = ln[:a] + "zzb" + ln[b:]
        lines[i] = (
            x[: e + 3]
            + HEAD
            + "let zzb : "
            + dom
            + " = _ in zzsame zzb "
            + arg
            + " ("
            + x[e + 3 :]
            + ") zzjr"
        )
    lines.insert(after_the_header(lines), Z)
    return "\n".join(lines)


tmp = tempfile.mkdtemp(prefix="libtwins-", dir=os.environ.get("TMP", "/tmp"))


def worker(w):
    tree = os.path.join(tmp, "w%d" % w)
    shutil.copytree(root, tree)
    env = dict(os.environ, ANTT_CACHE_DIR=os.path.join(tmp, "c%d" % w))
    rows = []
    base = [
        "nice",
        "-n",
        "19",
        "prlimit",
        "--as=20000000000",
        "timeout",
        "-k",
        "5",
        "600",
        prog,
        "check",
        "--step-limit",
        "100000000",
    ]
    for project in projects:
        subprocess.run(
            base + ["."], cwd=os.path.join(tree, project), env=env, capture_output=True
        )
    for spec in specs[w::W]:
        p = os.path.join(tree, spec[1])
        text = open(p, encoding="utf8").read()
        here = os.path.join(tree, spec[0])
        open(p, "w", encoding="utf8").write(twin(text, spec))
        q = subprocess.run(
            base
            + (["--allow-holes"] if spec[6] == "H" else [])
            + [os.path.relpath(p, here)],
            cwd=here,
            env=env,
            capture_output=True,
        )
        open(p, "w", encoding="utf8").write(text)
        t = (q.stdout + q.stderr).decode("utf8", "replace")
        kinds = [k for k in KIND.findall(t) if k not in ("note", "goal")]
        rows.append(
            (
                spec[0],
                spec[1],
                str(spec[2] + 1),
                str(spec[3] + 1),
                str(spec[5]),
                spec[6],
                str(q.returncode),
                kinds[0] if kinds else "-",
                "panic" if "panicked at" in t else "",
            )
        )
    return rows


with ThreadPoolExecutor(W) as ex:
    rows = sorted(r for rs in ex.map(worker, range(W)) for r in rs)
shutil.rmtree(tmp, ignore_errors=True)
open(out, "w", encoding="utf8").write("".join("\t".join(r) + "\n" for r in rows))
for mode in ("S", "B", "H"):
    rs = [r for r in rows if r[5] == mode]
    print(
        mode,
        len(rs),
        "exit 0:",
        sum(1 for r in rs if r[6] == "0"),
        "| else:",
        Counter((r[6], r[7]) for r in rs if r[6] != "0").most_common(8),
        "| panic",
        sum(1 for r in rs if r[8]),
    )
