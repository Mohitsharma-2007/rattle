#!/usr/bin/env python3
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

"""Find names and instances of the library.

find.py NAME...              the import line and the statement of each name, Lean's or this library's
find.py -p REGEX...          the names that match each pattern
find.py -w WORD...           the declarations whose statement or block has each word
find.py -i CLASS [WORD...]   the instances of a class whose type has each word, and the sets that hold them
find.py -i _ WORD...         the same, of any class
find.py -s [SET...]          the sets of instances, or the members of those named
find.py -H FILE [NAME...]    the lines that FILE's header lacks, for its names and each NAME (sets, instances)
find.py -S STATEMENT         a ruleset of the lemmas in the sets for simp that may fit; give the binders too

A WORD is a name, Lean's or this library's, or an operator: Finset.card, ♯, ≃ₗ, ℝ≥0∞.
Words match by their last part, so Finset.card also finds Nat.card.
-H also lists lines that may not mean what they seem to. For a class that FILE binds at a library type (⦃s : Semigroup ℝ⦄),
it imports the instances that lead to simpler classes, so antt reports a clash instead of ignoring the binder.
Beside a dilation of sets that FILE imports, it imports the sumset, so antt refuses n • s.
ANTT names antt's folder, if it isn't where antt-project.json mounts it.
-S reads the whole library once, and keeps its index in ~/.cache/mathlib-antt (or under XDG_CACHE_HOME).
"""

import hashlib
import json
import os
import re
import sys
from collections import defaultdict
from contextlib import suppress
from functools import cache
from itertools import pairwise, takewhile
from multiprocessing import Pool
from pathlib import Path
from string import ascii_uppercase

ROOT = Path(__file__).resolve().parent.parent
MARKS = "instance|instances|pattern|unfoldable|abbrev|axiom|pub|record|data|ruleset"
DECL = re.compile(rf" *((?:(?:{MARKS}) )+)([^\s{{(]+)")
BLOCK = re.compile(r" *(?:pub )?mod(?:ule)? (\S+)")
USE = re.compile(
    r"^((?:unfoldable |pub )*)(?:use (\S+?)\.\{([^}]*)\}|from (\S+) use((?:.|\n )*))",
    re.M,
)
WORD = re.compile(r"[^\s(){}⦃⦄,;]+")
OTHER = {
    "aliases",
    "casts",
    "fields",
    "instances",
    "labels",
    "levels",
    "noinst",
    "notation",
}
OTHER |= {"defaults", "open", "renamed", "renamed-later"}
OTHER |= {"spelling", "unfold", "Unwritten"}
KEYWORDS = set(MARKS.split("|")) | set(
    """module mod where use from open as unfold unfolding mutual infix infixl infixr elim let
    in do λ Type 𝕀 𝔽 coe fcoe tcoe hcom com at with depth rw simp search grw cc omega grind
    hlevel assumption reify grind_qf steps only""".split()
)
# The paths under Base that lead into the library coded
CODED = re.compile(r"^mathlib\.Base\.(?=(Prop|Sets)\b)")
HELPER = re.compile(r"\._|match_\d|proof_\d|-cast(_|$)|-via_|lemma_\d")
INNER = re.compile(r".*'|late_.*_steps")
VARIABLE = re.compile(r"[^\W\d_][₀-₉']*")


# On types these are std.Logic.Iff's; the library's Iff-rfl and its kin are for codes (El a).
PLAIN_IFF = {f"Iff.{n}": n for n in ("rfl", "symm", "trans")}


def rows(path):
    """The rows of a table, each behind the module that the last '# M' line names."""
    module = ""
    for line in path.read_text("utf-8").split("\n")[1:] if path.exists() else []:
        if line.startswith("# "):
            module = "mathlib." + line[2:]
        elif line:
            yield [module, *line.split("\t"), "", "", ""]


def brought(text):
    """(marks, module, name there, name here) for each name on a header's lines."""
    for m in USE.finditer(text):
        for leaf in (m[3] or m[5] or "").split(","):
            if words := leaf.split():
                yield m[1], m[2] or m[4], words[0], words[-1]


@cache
def roots():
    mounts = json.loads((ROOT / "antt-project.json").read_text("utf-8"))["mounts"]
    if antt := os.environ.get("ANTT"):
        lib = Path(antt).resolve() / "lib"
        mounts = {k: f"{lib}{v.rpartition('lib')[2]}" for k, v in mounts.items()}
    found = {k: ROOT / v / "src" for k, v in mounts.items()}
    if not found["std"].is_dir():
        if antt:
            sys.exit(f"find.py: ANTT isn't antt's folder: {found['std']} is missing")
        sys.exit(f"find.py: {found['std']} is missing; name antt's folder in ANTT")
    return found | {"mathlib": ROOT / "src", "coded": ROOT / "coded/src"}


def sources(below=""):
    """The files of the library under a folder, with those of the library coded."""
    coded = (f for f in (ROOT / "coded/src").rglob("*.antt") if f.stem != "Lib")
    return [*(ROOT / "src" / below).rglob("*.antt"), *coded]


def module_of(file):
    """The parts of the name under which users import the file."""
    if file.is_relative_to(ROOT / "src"):
        return "mathlib", *file.relative_to(ROOT / "src").with_suffix("").parts
    parts = file.relative_to(ROOT / "coded/src").with_suffix("").parts
    return "mathlib", "Base", *parts


@cache
def place(module):
    """The file of a module, and the named blocks in it that lead to the module."""
    top, *path = CODED.sub("coded.", module).split(".")
    for n in range(len(path) * (top in roots()), 0, -1):
        file = roots()[top].joinpath(*path[:n]).with_suffix(".antt")
        if file.exists():
            return file, path[n:]
    return None, []


def declarations(file):
    """(named blocks, name, marks, line, lines of the blocks around, lines of the statement)"""
    lines, around, fields = file.read_text("utf-8").split("\n"), [], None
    for n, line in enumerate(lines):
        depth = len(line) - len(line.lstrip())
        if not line.strip() or line[depth:].startswith("--"):
            continue
        if fields is not None and depth > fields:
            continue
        fields = depth if re.match(rf" *(?:(?:{MARKS}) )*record ", line) else None
        while around and around[-1][0] >= depth:
            around.pop()
        block, decl = BLOCK.match(line), DECL.match(line)
        if not (block or decl and "pub" in decl[1].split()):
            continue
        end = n + 1
        while (
            end < len(lines)
            and lines[end].startswith(" " * (depth + 1))
            and not (block and lines[end - 1].endswith("where"))
        ):
            end += 1
        if block:
            around.append((depth, block[1], lines[n:end]))
        else:
            named = [b[1] for b in around if b[1] != "_"]
            yield (
                named,
                decl[2],
                decl[1].split(),
                n + 1,
                [b[2] for b in around],
                lines[n:end],
            )


@cache
def declared(file):
    return {(".".join(d[0]), d[1]): d for d in declarations(file)}


def declaration(module, there):
    file, blocks = place(module)
    return file and declared(file).get((".".join(blocks), there))


def within(module):
    """The text of a module: its file, or what the file's blocks of that name hold."""
    file, blocks = place(module)
    text = file.read_text("utf-8") if file else ""
    for name in blocks:
        head = rf"^(?:pub )?mod {re.escape(name)} where\n((?:  .*\n|\n)*)"
        text = re.sub("(?m)^  ", "", "".join(re.findall(head, text, re.M)))
    return text


def origin(module, there):
    """Where a name that a module passes on is declared."""
    for _ in range(5):
        file, blocks = place(module)
        if not file or declaration(module, there):
            break
        text = within(module)
        if f"\n  {there} : " in text:
            break
        far = [b[1:3] for b in brought(text) if b[0] and b[3] == there]
        below = [] if blocks else file.with_suffix("").glob("*.antt")
        far += [(f.stem, there) for f in below if ("", there) in declared(f)]
        if not far:
            break
        whole = far[0][0].split(".")[0] in (*roots(), "Prim")
        module, there = far[0][0] if whole else f"{module}.{far[0][0]}", far[0][1]
    return module, there


def unfolds(module, there):
    """Whether the module lets a file unfold the name."""
    if d := declaration(module, there):
        return "unfoldable" in d[2]
    return any("unfoldable" in b[0] for b in brought(within(module)) if b[3] == there)


@cache
def gathers():
    """Whether the library's headers have blocks that gather the names T.x."""
    text = (ROOT / "src/Data/Finset/Card.antt").read_text("utf-8")
    return bool(re.search(r"^(pub )?mod [A-Z]\S* where$", text, re.M))


@cache
def table():
    """Rows (Lean's name, name here, module, name there), and the rows by each of their names."""
    found = [("", name, module, name) for name, (module, *_) in sets().items()]
    for path in sorted((ROOT / "names").glob("*.tsv")):
        if path.stem not in OTHER:
            for module, lean, here, there, *_ in rows(path):
                there = there or here[here.rfind(".") + 1 :]
                if not gathers() and "." not in there:
                    here = here.replace(".", "-")
                if path.stem == "Base" and here in prelude():
                    module, there = prelude()[here][:2]
                found.append((lean, here, module, there))
    readme = ROOT / "names/README.md"
    text = readme.read_text("utf-8") if readme.exists() else ""
    given = re.findall(r"^\| `(.+?)` \| `(.+?)` \| `(.+?)` \|", text, re.M)
    found += [(lean, here, module, here.split(".")[-1]) for lean, here, module in given]
    for file in sorted((ROOT / "src/Rules").glob("*.antt")):
        module = "mathlib.Rules." + file.stem
        found += [("", d[1], module, d[1]) for d in declarations(file)]
    for file in sorted(roots()["std"].rglob("*.antt")):
        module = ".".join(
            ("std", *file.relative_to(roots()["std"]).with_suffix("").parts)
        )
        above = file.parent.with_suffix(".antt")
        if above.exists() and f"\nmod {file.stem}\n" in "\n" + above.read_text("utf-8"):
            module = module[: module.rfind(".")]
        end = 0
        for _, name, marks, line, _, lines in declarations(file):
            if line >= end:
                end = line + len(lines)
                made = re.findall(r"^  (\S+) :", "\n".join(lines), re.M)
                found += [("", n, module, n) for n in [name, *made * ("data" in marks)]]
    by_lean, by_name = defaultdict(list), {}
    for row in sorted(found, key=lambda r: bool(HELPER.search(r[0]))):
        by_lean[row[0]].append(row)
        by_name.setdefault(row[1].replace(".", "-"), row)
    for name, (module, there, _) in prelude().items():
        if not (row := by_name.get(name, "-"))[0] and row[2:] != (module, there):
            by_name[name] = ("", name, module, there)
    return found, by_lean, by_name


@cache
def defaults():
    """For the module and name of each definition that fills in Lean's default arguments: Lean's name, and the term."""
    found = rows(ROOT / "names/defaults.tsv")
    return {("mathlib." + r[2], r[3]): (r[1], r[6]) for r in found}


def bare(name):
    return re.sub(r"[-_.]", "", name).lower()


@cache
def loose():
    """The rows by their names here, without dashes, dots, underscores and capitals."""
    found = {}
    for row in table()[0]:
        found.setdefault(bare(row[1]), row)
    return found


@cache
def moved():
    """The new module for each module that has changed."""
    found = rows(ROOT / "names/renamed.tsv")
    return {f"mathlib.{r[1]}": f"mathlib.{r[3]}" for r in found if r[3] and not r[2]}


def module_now(path):
    """A whole path, with the module at its head as it is called now."""
    parts = path.split(".")
    for n in range(len(parts), 1, -1):
        if new := moved().get(".".join(parts[:n])):
            return ".".join([new, *parts[n:]])
    return path


@cache
def renamed():
    """The new name for each name that has changed, by the old one with dashes for its dots."""
    here, found = {r[2:]: r[1] for r in table()[0]}, {}
    files = (ROOT / "names/renamed.tsv", ROOT / "names/renamed-later.tsv")
    listed = [r[1:6] for file in files for r in rows(file) if r[2]]
    made = {(r[0], r[1].split(".")[1]) for r in listed if "." in r[1]}
    for module, name, after, there, written in listed:
        # Skip a constructor's bare row, which has a Type.con row too, and Names.*, which only re-exports.
        if (module, name) not in made and not module.startswith("Names."):
            new = here.get(("mathlib." + after, there), written)
            tail = ".".join([*place("mathlib." + after)[1], there])
            top = new.removesuffix(tail) * new.endswith(tail)
            depth = len(place(module_now("mathlib." + module))[1])
            old = top + ".".join([*module.split("."), name][-depth - 1 :])
            found.setdefault(old.replace(".", "-"), new)
    return found


def now(word):
    """The word's new name, or the word."""
    _, by_lean, by_name = table()
    dashed = word.replace(".", "-")
    kept = word in by_lean or by_name.get(dashed, "--")[1] == word
    return word if kept else renamed().get(dashed) or module_now(word)


def turned(words):
    for word in words:
        if now(word) != word:
            print(f"-- {word} is now {now(word)}")
    return [now(word) for word in words]


@cache
def twins():
    """The names here, grouped by their spelling without dashes, dots, underscores and capitals."""
    found = defaultdict(list)
    for name in sorted({row[1] for row in table()[0]}):
        found[bare(name)].append(name)
    return found


@cache
def prelude():
    """What two much-used modules pass on: module, name there, and the module that passes it."""
    found = {}
    for through in ("mathlib.SolverAdapter.Calls", "mathlib.Prelude.Base"):
        file, inner = place(through)
        for _, module, there, here in brought("" if inner else file.read_text("utf-8")):
            found[here] = (module, there, through)
    return found


@cache
def sets():
    """Each set of instances: its module, its members, and where the module has them from."""
    found = {}
    for file in sorted((ROOT / "src/Instances").rglob("*.antt")):
        text = file.read_text("utf-8")
        far = {here: (module, there) for _, module, there, here in brought(text)}
        for name, body in re.findall(
            r"^pub instances (\S+) =\s*\(([^)]*)\)", text, re.M
        ):
            above = ROOT / "src/Instances" / file.name
            passed = above.exists() and name in WORD.findall(above.read_text("utf-8"))
            home = file.stem if passed else f"{file.parent.name}.{file.stem}"
            found[name] = (f"mathlib.Instances.{home}", WORD.findall(body), far)
    return found


def members(name):
    for m in sets()[name][1]:
        yield from members(m) if m in sets() else [m]


@cache
def inside(name):
    """A set and the sets that it holds, at any depth."""
    return {name}.union(*(inside(m) for m in sets()[name][1] if m in sets()))


def whole(name):
    """Whether a file can use the set alone."""
    return name.startswith("all_") or name == "real_analysis"


def holders(direct):
    """The sets that name an instance, behind the smallest whole sets that hold them."""
    above = [s for s in sets() if whole(s) and inside(s) & {*direct}]
    least = [s for s in above if inside(s) & {*above} == {s}]
    shown = [s for s in direct if s not in least and not INNER.fullmatch(s)]
    rest = [f"{s} ({sets()[s][0]})" for s in shown]
    return "; ".join([", ".join(least) or "in no all_ set", *rest]) if direct else ""


def item(row):
    """The module and the name to import for a row: a field or a constructor comes with its type."""
    _, here, module, there = row
    if prelude().get(here, ())[:2] == (module, there):
        return prelude()[here][2], here
    if there.startswith("."):
        return item(table()[2][here[: here.rfind(".")].replace(".", "-")])
    return module, there.split(".")[0]


def show(name):
    _, by_lean, by_name = table()
    if name in PLAIN_IFF:
        print(
            f"{name}: for types, write `use std.Logic.Iff`. For codes (El a), the library has:"
        )
    for _, old, _, new, *_ in rows(ROOT / "names/aliases.tsv"):
        if old == name:
            print(f"{old}: Lean's {new}")
            name = new
    hits = list(by_lean.get(name, []))
    if (row := by_name.get(name.replace(".", "-"))) and row[2:] not in [
        h[2:] for h in hits
    ]:
        hits.append(row)
    for _, lean, label, owner, module, *_ in rows(ROOT / "names/fields.tsv"):
        if lean == name and not hits:
            print(f"{name}: `{label}` of `{owner}`")
            hits = [
                by_name.get(
                    owner.replace(".", "-"), ("", owner, "mathlib." + module, owner)
                )
            ]
    for file in sources("Base") if hits else []:
        module = ".".join(module_of(file))
        block, _, last = name.rpartition(".")
        module += f".{block}" * bool(block)
        if (block, last) in declared(file) and module not in [h[2] for h in hits]:
            hits.append(("", name, module, last))
    if not hits and name in prelude():
        hits = [("", name, *prelude()[name][:2])]
    if not hits and bare(name) in loose():
        hits = [loose()[bare(name)]]
    if not hits:
        print(f"{name}: no such name; nearest:")
        tail = re.escape(name.split(".")[-1])
        near = pattern(rf"(?i)(^|[.-]){tail}'?$", most=8)
        if near := near or pattern("(?i)" + tail, most=8):
            return near
        parts = set(re.split("[._-]", name.lower()))
        alike = [r for r in table()[0] if r[0] and not HELPER.search(r[0])]
        alike = [r for r in alike if parts & set(re.split("[._]", r[0].lower()))]
        alike.sort(key=lambda r: len(parts ^ set(re.split("[._]", r[0].lower()))))
        return print(
            "\n".join(f"{r[0]}\t{r[1]}\t{r[2]}" for r in alike[:8]) or "-- none"
        )
    for row in [r for r in hits if r[2:] in defaults()]:
        hits = list(dict.fromkeys([row, *hits, *by_lean[row[0]]]))
    for row in hits:
        print(f"{row[0] or row[1]}: {row[1]}")
        module, there = item(row)
        alias = f" as {row[1]}" * (
            not gathers() and there != row[1] and "." not in row[3]
        )
        print(f"from {module} use {there}{alias}")
        module, there = origin(*(row[2:] if "." not in row[3] else item(row)))
        if d := declaration(module, there):
            print(f"-- {place(module)[0]}:{d[3]}")
            print("\n".join([line for block in d[4] for line in block] + d[5][:60]))
            if len(d[5]) > 60:
                print(f"-- and {len(d[5]) - 60} more lines")
        else:
            print("-- a constructor, or one of antt's primitives")
        if row[1] in sets():
            print("-- " + " ".join(sorted(set(members(row[1])))))
        if row[2:] in defaults():
            print(f"-- short for {defaults()[row[2:]][1]}")
        print()


def pattern(*patterns, most=200):
    found = [r for r in table()[0] if not HELPER.search(r[0] + " " + r[1])]
    for p in map(re.compile, patterns):
        found = [r for r in found if p.search(r[0]) or p.search(r[1])]
    for lean, here, module, _ in found[:most]:
        print(f"{lean or '-'}\t{here}\t{module}")
    if len(found) > most:
        print(f"and {len(found) - most} more")
    return found


# How a file writes a name that one of its blocks hides.
HIDDEN = re.compile(r"\b(?:Root|Up\.\w+)\.")


def short(word):
    """The last part of a name, with no opening bracket and no mark of a code or a category."""
    word = re.split(r"(?<=\w)[.-](?=[\w«])", word)[-1].strip("«»")
    word = re.sub(r"^([A-Z]\w*[a-z])ᶜ$", r"\1", word)
    word = word.rstrip("⟨⟬[").removesuffix("ᵖ") or word
    return word[0] if word in ("⊆ₗ", "⊂ₗ") else word


@cache
def signs():
    """The operators that stand for each of Lean's names."""
    found = defaultdict(set, {"Prod": {"×"}, "Nat": {"ℕ"}, "Int": {"ℤ"}, "Not": {"¬"}})
    for _, name, _, _, term, *_ in rows(ROOT / "names/notation.tsv"):
        head = term.lstrip("@").split()[0]
        # The categories that share one of Lean's instances are not spellings of each other.
        if not (name.endswith("ᶜ") and head.endswith((".category", ".instCategory"))):
            found[head].add(short(name.strip("◌").split("◌")[0]))
    return found


def spelled(word):
    """The ways in which a statement can write a word, each by its last part."""
    _, by_lean, by_name = table()
    leans = {word, by_name.get(word.replace(".", "-"), "-")[0]}
    leans |= {n for n, of in signs().items() if short(word) in {*of, short(n)}}
    both = {lean for lean, _ in defaults().values()}
    leans |= {lean for (_, x), (lean, _) in defaults().items() if x == word}
    found = {
        short(r[1])
        for lean in leans
        if lean
        for r in by_lean.get(lean, [])[: 1 + (lean in both)]
    }
    if word not in by_lean:
        found.add(short(word))
    return found.union(*(signs().get(lean, ()) for lean in leans))


def outside(text):
    """The words that stand outside all round brackets."""
    while "(" in text and text != (text := re.sub(r"\([^()]*\)", "", text)):
        pass
    return text.split()


@cache
def shapes():
    """The words of each operator, in order."""
    names = [n for n in {*table()[2], *prelude()} if "◌" in n]
    return {tuple(filter(None, n.split("◌"))) for n in names} | {("→",), ("×",)}


def unfolded(word):
    """The head of the body of an abbreviation, a name or its one operator; else the word itself."""
    _, by_lean, by_name = table()
    row = (by_lean.get(word) or [by_name.get(word.replace(".", "-"))])[0]
    d = row and declaration(*row[2:])
    if d and "abbrev" in d[2]:
        lines = place(row[2])[0].read_text("utf-8").split("\n")[d[3] - 1 + len(d[5]) :]
        left, _, body = " ".join(takewhile(str.strip, lines[:9])).partition(" = ")
        parts = set().union(*shapes())
        if ops := tuple(w for w in outside(body) if w in parts):
            return ops[0] if ops in shapes() else word
        if body.lstrip().startswith("("):
            return word
        bound = {word, *left.split()} | KEYWORDS
        for head in WORD.findall(body):
            if head not in bound and (head in by_name or not VARIABLE.fullmatch(head)):
                below = unfolded(head) if spelled(head) == spelled(word) else head
                return word if spelled(below) == spelled(word) else below
    return word


def instances(cls, asked):
    """Rows of names/instances.tsv: the name in its module, the type that it gives, a remark."""
    found, here = [], {r[2:]: r[1] for r in table()[0]}
    holds = defaultdict(list)
    for name, (_, direct, far) in sets().items():
        for m in direct:
            holds[m].append(name)
            holds[far.get(m)].append(name)
            if far.get(m, ("",))[0].startswith("mathlib.Underlying."):
                holds["late", m].append(name)
    asked = [w for w in asked if w != "_"]
    words, classes, named = [spelled(w) for w in asked], spelled(cls), set()
    classes |= {"SmallCategory", "LargeCategory"} if cls == "Category" else set()
    for module, there, gives, remark, *_ in rows(ROOT / "names/instances.tsv"):
        head, *rest = map(short, WORD.findall(gives))
        if cls != "_" and head not in classes:
            continue
        name = here.get((module, there), there).replace(".", "-")
        lacks = [not w & {*rest, *name.split("-")[:-1]} for w in words]
        free = sum(
            w not in table()[2] and bool(VARIABLE.fullmatch(w))
            for w in outside(gives)[1:]
        )
        if sum(lacks) <= free * (cls != "_"):
            named |= {w for w, no in zip(asked, lacks, strict=True) if not no}
            held = holds[module, there] + holds["late", name]
            held = held or holds[name] * (name != there)
            # Among those that lack a word, the ones that have the last words come first.
            order = sum(lacks), lacks[::-1], not held, len(gives)
            note = "; ".join(filter(None, (remark, holders(held))))
            found.append((*order, module, there, gives, note))
    found.sort()
    if not found or found[0][0]:
        if (below := [w if w in named else unfolded(w) for w in asked]) != asked:
            print(f"-- none; {' '.join(asked)} unfolds to {' '.join(below)}")
            return instances(cls, below)
        more = " These have a variable in place of one:" * bool(found)
        print("-- no instance has every word." + more)
    else:
        found = [f for f in found if not f[0]]
    for *_, module, there, gives, note in found[:60]:
        print(f"{here.get((module, there), there)} : {gives}")
        print(f"    from {module} use {there}" + f"    -- {note}" * bool(note))
    if len(found) > 60:
        print(f"and {len(found) - 60} more; name a type to narrow")


def elsewhere(types, chosen):
    """The types most of whose instances the chosen sets lack, each with a set that has them."""
    inner = set().union(*map(inside, chosen))
    holds, count = defaultdict(set), defaultdict(lambda: defaultdict(int))
    for name, (_, direct, far) in sets().items():
        for m in direct:
            holds[far.get(m)].add(name)
    for module, there, gives, *_ in rows(ROOT / "names/instances.tsv"):
        if held := holds.get((module, there)):
            for t in types & {*map(short, WORD.findall(gives)[1:3])}:
                count[t]["here"] += bool(held & inner)
                for s in sets():
                    count[t][s] += whole(s) and bool(held & inside(s))
    for t, n in count.items():
        most = max(n[s] for s in sets())
        if 5 * n["here"] < most:
            best = min(
                (s for s in sets() if 2 * n[s] >= most), key=lambda s: len(inside(s))
            )
            yield f"{t} (its instances are in {best})"


def codes(types, chosen):
    """The coded instances of the given types (paths, not classes) that the chosen sets lack."""
    inner = set().union(*map(inside, chosen))
    table_ = list(rows(ROOT / "names/instances.tsv"))
    classes = {r[2].split()[0] for r in table_}
    for module, there, gives, *_ in table_:
        if (
            there == "coded"
            and module in types
            and module.rpartition(".")[2] not in classes
        ):
            name = names_here().get((module, there), there).replace(".", "-")
            if not any(name in sets()[s][1] for s in inner):
                yield module, there, name


def processors():
    """How many processors this process may use. Where Python can't tell, as on macOS, all of them."""
    ours = getattr(os, "sched_getaffinity", None)
    return len(ours(0)) if ours else os.cpu_count() or 1


def stating(job):
    """The declarations of a file whose statement, with its blocks, has each word."""
    file, words = job
    text, found = file.read_text("utf-8"), []
    if not all(any(s in text for s in w) for w in words):
        return found
    module = module_of(file)
    end = 0
    for named, name, marks, line, around, lines in declarations(file):
        if line < end or name in KEYWORDS:
            continue
        end = line + len(lines)
        if HELPER.search(name) or {"ruleset", "instances"} & {*marks}:
            continue
        says = HIDDEN.sub("", " ".join(" ".join(lines).split()[len(marks) + 1 :]))
        own = {*map(short, WORD.findall(says))}
        both = own | {short(w) for b in around for w in WORD.findall(" ".join(b))}
        if all(w & both for w in words):
            lacks = sum(not w & own for w in words)
            found.append((lacks, len(says), ".".join((*module, *named)), name, says))
    return found


def stated(asked):
    words, here = [spelled(w) for w in asked], {r[2:]: r[1] for r in table()[0]}
    jobs = [(file, words) for file in sources()]
    with Pool(min(8, processors())) as pool:
        found = sorted(d for ds in pool.imap_unordered(stating, jobs, 50) for d in ds)
    for *_, module, name, says in found[:40]:
        print(here.get((module, name), name), says[:200] + "…" * (len(says) > 200))
        print(f"    from {module} use {name}")
    if len(found) > 40:
        print(f"and {len(found) - 40} more; add a word to narrow")
    if not found:
        print("-- none")


ALIKE = {"0": "𝟘", "1": "𝟙", "≥": "≤", ">": "<", "max": "⊔", "min": "⊓", "≢": "≡"}
ALIKE |= dict.fromkeys(["^ₙ", "^ℤ", "^ℝ"], "^") | {"∉": "∈", "≐": "≡", "⟺": "↔"}
ALIKE |= dict.fromkeys(["#", "#'", "ℤ#", "ℚ#", "ℝ#", "nat_cast"], "ℕ↑")
ALIKE |= {"𝟘ℝ": "𝟘", "𝟙ℝ": "𝟙", "*ₘ": "*", "∑": "∑∈", "∏": "∏∈", "-#": "-"}
PLAIN = set("→×≡↔¬∃∀λ:=_，（）⇑⇓↥⊥⟩⟭⟧") | {"∨₁", "El", "Unit", "Type", "ℕ", "ℕ#", "Ω"}
# Lemmas on these are often stated for a more general form.
WIDER = {"∑'": "tsum_along SummationFilter", "∏'": "tprod_along SummationFilter"}
WIDER |= {"∫⁻": "∫⁻∂ volume", "∫∈": "∫∈∂ volume", "∫": "∫∂ interval_integral volume"}
ARITHMETIC = set("+-*/^𝟘𝟙∣•2") | {"⁻¹", "ℕ↑"}
CARRIERS = set("ℂℤℚ⧸") | {"ℝ≥0", "ℝ≥0∞", "EReal", "[X]", "Matrix", "MvPolynomial"}
CARRIERS |= {"EuclideanSpace", "Lp", "→ₗ", "→L", "→₀", "ZMod", "PowerSeries"}
# Their left side computes to the right, at any type or at ℕ and ℤ, so simp would go on forever.
LOOPS = {"smul-eq-mul", "nsmul-eq-mul", "add-vadd-zero", "Nat.cast-id", "Int.cast-id"}
LOOPS_ON_INTEGERS = {"zsmul-eq-mul", "ring_nsmul"}


def parts(text):
    """The binders of a statement as (bracket, names, type), the side that simp looks for, and the other."""
    binders, depth, start, top = [], 0, 0, []
    for m in re.finditer(r"[({⦃]|[)}⦄]|[^\s(){}⦃⦄]+", text):
        w = m[0]
        if w in "({⦃":
            start = m.start() if not depth else start
            depth += 1
        elif w in ")}⦄":
            depth -= 1
            if not depth:
                names, colon, type_ = text[start + 1 : m.start()].partition(" : ")
                if colon and not re.search(r"[(){}⦃⦄λ→]", names):
                    binders.append((text[start], names.split(), type_))
                else:
                    top.append(text[start : m.end()])
        elif not depth:
            top.append(w)
    stop = top.index("λ") if "λ" in top else len(top)
    arrows = [n for n, w in enumerate(top[:stop]) if w in ("→", ":")]
    top = top[arrows[-1] + 1 :] if arrows else top
    stop -= arrows[-1] + 1 if arrows else 0
    for sign in ("↔", "≡"):
        if sign in top[:stop]:
            n = top.index(sign)
            return binders, " ".join(top[:n]), " ".join(top[n + 1 :])
    return binders, " ".join(top), ""


def constants(text, bound, name):
    """The names and operators in a text, each in one spelling."""
    found = set()
    inner = re.findall(r"λ([^.:]*)|[({⦃]([^(){}⦃⦄:=λ]+?) : ", text)
    bound = bound | set(" ".join(a + b for a, b in inner).replace("(", " ").split())
    text = re.sub(r"[{⦃][^\s{}⦃⦄]+ = ", "(", text)
    for w in WORD.findall(text):
        head, *rest = w.rstrip(".").split(".")
        if head in bound or not head:
            found |= {"." + r for r in rest if not r.isdigit()}
        elif "◌" in w:
            found |= {short(p) for p in w.split("◌") if p}
        else:
            # `I.re` is a field of a constant.
            whole = name(w.rstrip("."))
            if rest and whole == rest[-1] and name(head) != head:
                found |= {name(".".join([head, *rest[:-1]])), "." + whole}
            else:
                found.add(whole)
    return {ALIKE.get(w, w) for w in found} - PLAIN


@cache
def names_here():
    """The name here of each (module, name there)."""
    here = {r[2:]: r[1] for r in table()[0]}
    return here | {(v[2], k): here.get(v[:2], k) for k, v in prelude().items()}


@cache
def gathered():
    """The lemmas that the sets under Rules name by their paths."""
    texts = [f.read_text("utf-8") for f in (ROOT / "src/Rules").glob("*Simps.antt")]
    return set(re.findall(r"(?<=[( ])mathlib\.[^\s,()]+(?=[,)])", " ".join(texts)))


def simp_lemmas(file):
    """The members of a file's sets for simp: words on the left, classes asked, words on the right, path, size of the left side, whether it is a law for any type."""
    here = names_here()
    text, found = file.read_text("utf-8"), []
    sets = re.findall(r"^pub ruleset \S*(?:simps|entries) =\s*\(([^)]*)\)", text, re.M)
    members = {w for s in sets for w in WORD.findall(s)}
    module = ".".join(
        ("mathlib", *file.relative_to(ROOT / "src").with_suffix("").parts)
    )
    members |= {w[len(module) + 1 :] for w in gathered() if w.startswith(module + ".")}
    if not members:
        return found
    far = {b[3]: b[1:3] for b in brought(text)}
    path = []
    for m in re.finditer(
        r"^( *)(?:pub )?mod (\S+) where$|^( +)(?:unfoldable )?pub from (\S+) use((?:.|\n {6})*)",
        text,
        re.M,
    ):
        path = [*path[: len(m[1] or m[3] or "") // 2], *filter(None, [m[2]])]
        for leaf in (m[5] or "").split(","):
            if ws := leaf.split():
                far[".".join([*path, ws[-1].strip("«»")])] = (m[4], ws[0])
    decls = list(declarations(file))
    own = {".".join([*d[0], d[1]]) for d in decls}
    for named, lemma, marks, _, around, lines in decls:
        if ".".join([*named, lemma]) not in members or lemma.endswith("ᵖ"):
            continue

        def name(w, named=named):
            w = HIDDEN.sub("", w)
            for n in range(len(named), -1, -1):
                if (q := ".".join([*named[:n], w])) in own:
                    block, _, last = q.rpartition(".")
                    at = (f"{module}.{block}".rstrip("."), last)
                    return short(q) if at not in here else here[at]
            return here.get(far.get(w)) or short(w)

        blocks = [" ".join(b) for b in around]
        says = " ".join(" ".join(lines).split()[len(marks) + 1 :])
        binders, left, right = parts(says)
        binders += [b for t in blocks for b in parts(t)[0]]
        bound = {n for b in binders for n in b[1]}
        for t in [*blocks, says]:
            bound |= set(
                " ".join(re.findall(r"{([^{}:=]*)}", t)).replace(",", " ").split()
            )
        needs, seen = constants(left, bound, name), set(re.split(r"[\s(){}⦃⦄.]+", left))
        if not needs - {"𝟘", "𝟙"}:
            continue
        size = len(WORD.findall(left))
        for bracket, names, type_ in reversed(binders):
            if bracket != "⦃" and seen & {*names}:
                needs |= constants(type_, bound, name)
                seen |= set(re.split(r"[\s(){}⦃⦄.]+", type_))
        wanted = {
            b[2].split()[0] for b in binders if b[0] == "⦃" and seen & {*b[2].split()}
        }
        path_ = ".".join([module, *named, lemma])
        # A law of arithmetic for any type is looked up at each type that the goal shows.
        generic = needs <= ARITHMETIC and bool(wanted) and " ↔ " not in says
        found.append(
            (needs, wanted, constants(right, bound, name), path_, size, generic)
        )
    return found


def all_simp_lemmas():
    """simp_lemmas of every file, cached in the user's cache folder until a file that they come from changes."""
    files = sorted((ROOT / "src").rglob("*.antt"))
    tables = [*sorted(ROOT.glob("names/*")), *sorted(roots()["std"].rglob("*.antt"))]
    marks = [(f, f.stat().st_mtime_ns) for f in [*files, *tables, Path(__file__)]]
    home = (
        Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
        / "mathlib-antt"
    )
    kept = home / f"simp-{hashlib.sha256(repr(marks).encode()).hexdigest()[:16]}.json"
    with suppress(OSError, ValueError):
        found = json.loads(kept.read_text("utf-8"))
        return [(*map(set, d[:3]), *d[3:]) for d in found]
    gathered()  # before the workers fork, so that they share it
    with Pool(min(8, processors())) as pool:
        found = [d for ds in pool.imap_unordered(simp_lemmas, files, 50) for d in ds]
    with suppress(OSError):
        home.mkdir(parents=True, exist_ok=True)
        for old in sorted(home.glob("simp-*.json"), key=lambda f: f.stat().st_mtime)[
            :-3
        ]:
            old.unlink()
        part = kept.with_suffix(f".{os.getpid()}")
        part.write_text(json.dumps(found, default=sorted), "utf-8")
        part.replace(kept)
    return found


def lacking(words):
    """The classes of the hierarchy to which no instance leads from the classes and types among the words."""
    below, have = defaultdict(set), set(words)
    types = {short(w) for w in words}
    for module, there, gives, *_ in rows(ROOT / "names/instances.tsv"):
        head, *rest = WORD.findall(gives)
        name = names_here().get((module, there), there).replace(".", "-")
        if "-to_" in name and all(VARIABLE.fullmatch(w) for w in rest):
            below[name.split("-to_")[0]].add(head)
        elif {short(w) for w in rest} & types:
            have.add(head)
    todo = list(have)
    while todo:
        new = below[todo.pop()] - have
        have |= new
        todo += new
    return {*below, "Add"} - have


def simp_set(text):
    """Prints a ruleset of the lemmas whose left side has only the statement's words, or words that those lemmas bring in."""
    by_name, here = table()[2], names_here()

    def name(w):
        row = by_name.get(w.replace(".", "-"))
        return row[1] if row else short(w)

    bound = {
        w
        for w in WORD.findall(text)
        if w not in by_name and re.fullmatch("[a-zα-ω]", w)
    }
    for names in re.findall(r"[({⦃]([^(){}⦃⦄:=λ]+?) : ", text):
        bound |= set(names.split())
    words = constants(text, bound - {"π"}, name)
    for row in table()[0]:
        if row[2:] in defaults() and {row[1], row[3]} & words:
            term, block = defaults()[row[2:]][1], row[1].removesuffix(row[3])
            words |= constants(term, set(), lambda w, b=block: name(name(b + w)))
    words |= {w for sign in words & WIDER.keys() for w in WIDER[sign].split()}
    # The types that the names take and give count too: eval speaks of `R [X]`, and ℂ of ℝ.
    maps = set()
    for w in [*WORD.findall(text), *operators(["(", *WORD.findall(text), ")"])]:
        row = by_name.get(w.replace(".", "-"))
        if d := row and w not in bound and declaration(*origin(*row[2:])):
            says = " ".join([*map(" ".join, d[4]), *d[5]])
            says = re.sub(r"⦃[^⦃⦄]*⦄", "", says)
            types = [
                t for t in WORD.findall(says) if t in by_name or "◌" + t in by_name
            ]
            words |= {name(t) for t in types if not t[0].islower() and len(d[5]) < 9}
            maps |= {t for t in WORD.findall(says) if t[0] in "→≃"}
    words |= {"ℝ"} if "ℂ" in words else set()
    words |= {short(w) for w in words}
    lean = {r[1]: r[0] for r in table()[0] if r[1] in words}
    words |= {s for w in lean.values() for s in signs().get(w, ())}
    # `Equiv.symm e` tells that `e` is an `α ≃ β`.
    homes = {w.rpartition(".")[0] for w in lean.values() if short(w)[:1].islower()} - {
        ""
    }
    words |= homes | {s for w in homes for s in signs().get(w, ())}
    words |= {"≃"} if "Equiv" in homes else set()
    words |= {"Finset.univ"} if {"∑", "∏"} & set(text.split()) else set()
    words |= {"ℝ"} if "ℝ" in text else set()
    classes = lacking(words | maps | {"ℕ"} & set(WORD.findall(text)))
    every = [d for d in all_simp_lemmas() if not d[1] & classes]
    # `real_simps` has the laws for any type at ℝ, and `polynomial_simps` those of 𝟘 and 𝟙 at `R [X]`.
    given = set(re.findall(r"⦃\S+ : (\S+)", text))
    real = "ℝ" in words and not words & CARRIERS and "Add" in lacking(given)
    if real or "[X]" in words:
        every = [d for d in every if not d[5]]
    # One round more, with what the lemmas on the statement's own names leave.
    named = {w for w in words if w[0].isalpha() or w[0] == "."} - set("ℝℂℤℚ")
    more = words.union(*(d[2] for d in every if d[0] <= words and d[0] & named))
    more |= {"𝟘", "𝟙"} & set().union(
        *(d[2] for d in every if d[0] <= more and d[0] & named)
    )
    found = sorted(
        (not d[0] <= words, -len(d[0]) - d[4] / 99, d[3]) for d in every if d[0] <= more
    )
    loops = LOOPS | (LOOPS_ON_INTEGERS if "ℤ" in words else set())
    found = [d[2] for d in found if here.get(tuple(d[2].rsplit(".", 1))) not in loops]
    print("ruleset fitting = (" + ",\n    ".join(found[:400]) + ")")
    if len(found) > 400:
        print(f"-- and {len(found) - 400} more, left out")


def bars(words):
    """Tells `∣ x ∣`, `a ∣ b` and `∣ p ∣₁` apart, and puts brackets and `×` for them and for `‖ x ‖`."""
    words, found, level = list(words), set(), [[]]
    stops = set("=→:×,，≡↔≢≤<∈") | {"∨₁", "in"}

    def settle(places):
        while places:
            if len(places) % 2 and words[places[0] - 1] not in stops | set("(（"):
                found.add("◌∣◌")
                words[places.pop(0)] = "×"
            elif places[1:] and places[1] == places[0] + 1:
                places.append(places.pop(0))
                places[:2], inner = [], places[:2]
                words[inner[0]], words[inner[1]] = "(", ")"
            elif places[1:]:
                found.add("∣◌∣")
                a, b = sorted((places.pop(0), places.pop(0)))
                words[a], words[b] = "(", ")"
            else:
                break

    for n, w in enumerate(words):
        if w in ("(", "（", "J⟨"):
            level.append(None if w == "J⟨" else [])
        elif w in (")", "）") or w == "⟩" and level[-1] is None:
            settle(level.pop() or []) if level[1:] else None
        elif level[-1] is None:
            pass
        elif w == "∣":
            level[-1].append(n)
        elif w[0] == "∣" and level[-1] and "◌" not in w:
            # An absolute value may end just before this bar.
            back = 3 if level[-1][-1] == n - 1 and level[-1][2:] else 1
            words[level[-1].pop(-back)], words[n] = "(", ")"
            found.add("∣◌" + w)
        elif w in stops:
            settle(level[-1])
            level[-1] = []
    start = None
    for n, w in enumerate(words):
        if w == "‖" and (start is None or words[n - 1] in set("‖(（，+-*/•")):
            start = (n, start)
        elif w[0] == "‖" and start and "◌" not in w:
            if "⟬" not in w:
                found.add("‖◌" + w)
                words[start[0]], words[n] = "(", ")"
            start = start[1]
    return words, found


def deeper(word):
    """How many brackets the word opens, less those that it closes."""
    return sum(c in "(（｛⟨⟮⁅⟦⦋⟪⟬" for c in word) - sum(
        c in ")）｝⟩⟯⁆⟧⦌⟫⟭" for c in word
    )


def operators(words):
    """The operators whose parts stand among the words, in order and between fitting neighbors."""
    known = {*table()[2], *prelude()}
    words, found = bars(words)
    # A section, `◌∈ᵖ s` or `x +◌`, lacks the places that it fills.
    for w in {w for w in words if "◌" in w} - known:
        found |= {w + "◌", "◌" + w, f"◌{w}◌"}
    seen, found = set(words), list(found & known)
    names = [
        n
        for n in known - {"◌∣◌", "∣◌∣"}
        if "◌" in n and seen >= set(n.split("◌")) - {""}
    ]
    split = [n.split("◌") for n in names]
    starts, ends = {p[0] for p in split}, {p[-1] for p in split}
    before = {w for p in split for w in p[:-1]} - ends | set("(=→:×,¬") | {"in"}
    after = {w for p in split for w in p[1:]} - starts | set(")=→:×,")
    for name, parts in zip(names, split, strict=True):
        inner = [p for p in parts if p]
        for n, w in enumerate(words[1:-1], 1):
            if w != inner[0]:
                continue
            left = words[n - 1] not in before and not words[n - 1].endswith(".")
            if (
                left != (parts[0] == "")
                and parts[-1] == ""
                or not left
                and parts[0] == ""
            ):
                continue
            rest, depth, k = inner[1:], 0, n
            while rest and k + 2 < len(words) and depth >= 0:
                k += 1
                if depth == 0 and words[k] == rest[0]:
                    rest = rest[1:]
                elif depth == 0 and words[k] in (*inner[1:], "，"):
                    break
                else:
                    depth += deeper(words[k]) or (words[k] == inner[0]) - (
                        words[k] == inner[-1]
                    )
            right = words[k + 1] not in after
            if not rest and (
                right if parts[-1] == "" else not right or inner[0] != inner[-1]
            ):
                found.append(name)
                break
    return found


TOKEN = re.compile(r"[(){}⦃⦄]|[^\s(){}⦃⦄]+")
SIGNATURE = re.compile(rf"( *)((?:(?:{MARKS}) )*)([^\s{{(]+)(?: {{[^}}:]*}})? :(?: |$)")
QUOTED = r"""(?<![\w'])b'\\?.'(?![\w'])|("(?:\\.|[^"\\\n])*")|(?:^| )--.*"""
RELATIONS = set("≡≢≤<≥>≐≭") | {r + "ᵖ" for r in "≡≢≤<≥>"}
SAMPLES = set(
    """Measure MeasurableSpace MeasureSpace ProbabilityMeasure FiniteMeasure Kernel Pmf
    Filtration StandardBorelSpace BorelSpace OuterMeasure SignedMeasure""".split()
)
# -H doesn't treat these classes as data: it gives no binder notes and adds no steps for them.
IDLE = re.compile(
    r"Coded|Decidable.*|Fintype|Unique|Invertible|Is(Prop|Set)|Category|Listed"
)
NUMBERS = r"[ℝℂℚ↥]|EReal|ˣ|Group|[Ff]ield|Division|Inv|Matrix|ZMod|Perm|≃|Set|set|Filter|RcLike|Circle|RatFunc|Fraction|Closure| [*/+-] "
# Postfix signs that bind tighter than a call in Lean, each with a pattern for the types it applies to (empty: it applies to a type).
BEHIND = {"⁻¹": NUMBERS, "ᶜ": "Set|set|Boolean|Heyting|Opens|Graph|[∪∩∖⋃⋂⊔⊓]|''"}
BEHIND |= dict.fromkeys("ᵀᴴ", "Matrix|[*]ₘ") | dict.fromkeys("!‼", "^ℕ$| [*+-] ")
BEHIND |= {"^⟨": "→", "ᵒᵖᶜ": "Category"}
BEHIND |= dict.fromkeys("⁺⁻", "[ℝℚℤ]|Lattice|LinearOrder| [+-] ") | {"ᗮ": "Sub|⊔|⊓"}
BEHIND |= dict.fromkeys("[X] ⟦X⟧ ⟮X⟯ ⸨X⸩ [T⁻¹] [ε] ˣ ᵐᵒᵖ ᵃᵒᵖ ᵒᵈ ᵒᵖ".split(), "")
IDLE_BINDER = "{0} isn't an instance and isn't used again. Bind it in ⦃ ⦄, or pass it where you mean it"
OTHER_INSTANCE = "{0} doesn't use {1}, because {1} isn't an instance. Write {0}⟬ {1} ⟭"
PRODUCT = "({0} : …) × … doesn't name {0} again, so it is the product: Lean's Σ is Sigma λ {0}. …"
PROPOSITIONS = "Ω is the type of propositions: bind a space of your own, {Ω₀ : Type ℓ}"
NATURAL = "{0} {1} {2} is computed in ℕ, where it is {3}. In a ring or a field write {4} {1} {5}"
NUMERAL = re.compile("-?#|#⟨|[ℤℚℝℂ]#|ℝ≥0∞?#")
NO_NUMERAL = "{0} is for numerals. With another term it casts what ℕ computes. Write ℕ↑ {{R = ℝ}} n for a cast, (𝟙 / ℝ# 2) for a half, ((ℝ# 2) ⁻¹) for an inverse, and keep the parentheses"
IFF = (
    "A ↔ B → C is (A ↔ B) → C, unlike Lean's: write the parentheses",
    "A → B ↔ C is A → (B ↔ C), unlike Lean's: write the parentheses",
)
BUNDLED = re.compile("(?![→↪≃][rg]$)([↪≃]|→[^ᵖ]).*|×ₗ|⊕ₗ")
# Lean's → doesn't join the right side of these.
SHORT_RIGHT = set(
    "≃ ≃* ≃+ ≃+* ≃+*o ≃ₜ* ≃ₜ+ ≃ᵢ ≃ᵈ ≃ᵤ ≃ₜ ≃ₕ ≃ᵐ ≃o ↪o →+*o →ᵈ ×ₗ ⊕ₗ".split()
)
ARROW = (
    "¬ A {0} B is (¬ A) {0} B: to deny that there is one, write IsEmpty (A {0} B)",
    "M →ₗ⟨ R ⟩ N → P is (M →ₗ⟨ R ⟩ N) → P, unlike Lean's, and so for the other arrows: write the parentheses",
    "{0} takes the statement beside it as one of its sides: put it in parentheses with its two types",
)
REACH = "the λ reaches as far right as it can, so the last term is inside the sum, product or integral, unlike Lean's: write the parentheses"
MINUS = "-# 2 ^ n is -# (2 ^ n): write (-# 2) ^ n or - # 2 ^ n"
POSTFIX = "f x {0} is (f x) {0}: write that, or f (x {0})"
UNFOLDED = "where {0} unfolds, *, ≤, 𝟙 and the like can be those of the type that {0} wraps. Use ⇑ and ⇓"
LEVEL = "braces after {0} give universe levels. Write a set as ｛ {1} ｝ˢ or, if finite, ｛ {1} ｝ᶠ, with ℕ# or the like before the first numeral and ↥ in front where a type is due"
TOO_FEW = "{0} takes {1} arguments. With fewer it is a function, and the line compares all its values"
# With the dilation alone, n • s for n in ℕ or ℤ isn't Lean's sumset. With both, antt refuses it.
SUMSETS = {
    "set": (
        "mathlib.Algebra.Group.Pointwise.Set.Basic",
        {"Set-has_nsmul", "Set-has_zsmul"},
    ),
    "finset": (
        "mathlib.Algebra.Group.Pointwise.Finset.Basic",
        {"Finset-nsmul", "Finset-zsmul"},
    ),
}
DEFINES = {"abbrev", "unfoldable", "instance", "record", "data"}
VALUES = set("ℕ ℤ ℚ ℝ ℂ ℝ≥0 ℝ≥0∞ EReal Ω Set Finset Matrix Measure Filter List".split())
POINTWISE = set("* / 𝟙 ⁻¹ ^ ^ₙ ^ℤ ≤ < ≤ᵖ <ᵖ ‖ dist".split())
SHORT = {"List.extract": 3, "Array.extract": 3, "ByteArray.copy_slice": 6}
SHORT |= {"Rat.normalize": 3}


def statements(text):
    """(marks, words of the statement, of the blocks around it, and of its clauses), each word with its line."""
    text = USE.sub(lambda m: "\n" * m[0].count("\n"), text)
    lines, around = text.split("\n"), []
    deep = [len(x) - len(x.lstrip()) if x.strip() else 999 for x in lines]

    def words(a, z):
        return [(w, n + 1) for n in range(a, z) for w in TOKEN.findall(lines[n])]

    for n, line in enumerate(lines):
        block, m = BLOCK.match(line), SIGNATURE.match(line)
        while around and deep[n] <= around[-1][0]:
            around.pop()
        if not (block or m) or m and m[3] in grammar()[0]:
            continue
        end = n + 1
        while end < len(lines) and deep[end] > deep[n]:
            if block and lines[end - 1].endswith("where"):
                break
            end += 1
        last = end
        while last < len(lines) and (
            deep[last] > deep[n]
            or not block
            and deep[last] == deep[n]
            and lines[last].split()[0] in (m[3], "unfolding")
        ):
            last += 1
        outer = [w for a in around for w in a[1]]
        if block:
            yield {"mod"}, words(n, end), outer, words(end, last)
            around.append((deep[n], words(n, end)))
        else:
            own = words(n, end)
            own = own[[w for w, _ in own].index(":") + 1 :]
            rest = words(end, last)
            yield {*m[2].split()}, own, outer, rest
            # A definition into Type states something: its right side is read as a statement.
            if [w for w, _ in own][-2:-1] == ["Type"] and "=" in (
                r := [w for w, _ in rest]
            ):
                k = r.index("=")
                typed = dict(zip(r[1:k], places([w for w, _ in own])[0], strict=False))
                given = [
                    (w, 0) for x, t in typed.items() for w in ("(", x, ":", *t, ")")
                ]
                yield set(), rest[k + 1 :], outer + own + given, []


def closing(ws, n):
    """The place of the bracket that closes the one at n."""
    depth = 0
    for k in range(n, len(ws)):
        depth += (ws[k] in "({⦃") - (ws[k] in ")}⦄")
        if not depth:
            return k
    return len(ws) - 1


def binders(ws):
    """(place, bracket, names, words of the type) for each binder among the words."""
    for n, w in enumerate(ws):
        if w in "({⦃" and ":" in (inner := ws[n + 1 : closing(ws, n)]):
            names = inner[: inner.index(":")]
            if names and not {*names} & {*"(){}⦃⦄=λ→", "let"}:
                yield n, w, names, inner[len(names) + 1 :]


@cache
def classes():
    """The classes whose instances are data, and the wrapper types."""
    gives = [WORD.findall(r[2]) for r in rows(ROOT / "names/instances.tsv")]
    of = {
        c: {short(g[1]) for g in gives if g[0] == c} for c in ("Coded", "Mere", "Wrap")
    }
    data = {short(g[0]) for g in gives} & of["Coded"] - of["Mere"]
    shut = {t for t in of["Wrap"] if t[0].isupper() and t[1:] and t != "Set"}
    return {c for c in data if not IDLE.fullmatch(c)}, shut


@cache
def wraps(word):
    """Whether the type stands for one of its arguments, or for functions or pairs."""
    row = table()[2].get(word.replace(".", "-"))
    if not (d := row and declaration(*row[2:])):
        return False
    clause = place(row[2])[0].read_text("utf-8").split("\n")[d[3] - 1 + len(d[5])]
    return bool(re.search(r" = (\w|.* [→×] .*)$", clause))


@cache
def takers(cls):
    """The names that also have a form with an instance of the class in brackets."""
    found = set()
    for name, row in table()[2].items():
        if name.endswith("⟬◌⟭") and (d := declaration(*row[2:])):
            if re.search(rf"\(\S+ : (\S+\.)?{cls} ", " ".join(d[5])):
                found.add(row[1].split("⟬")[0])
    return found


@cache
def arity(word):
    """How many arguments a call must have, for a name whose last ones Lean can leave out; else 0."""
    row = table()[2].get(word.replace(".", "-"))
    for _, _, module, _, _, general, term, *_ in rows(ROOT / "names/defaults.tsv"):
        if row and row[2:] == ("mathlib." + module, general):
            ws, n, count = TOKEN.findall(term.split(" λ ")[0]), 1, " λ " in term
            while n < len(ws):
                count += ws[n] != "{"
                n = closing(ws, n) + 1 if ws[n] in "({" else n + 1
            return count
    if row and row[1] in SHORT:
        return SHORT[row[1]]
    if not (d := row and declaration(*row[2:])) or not {"abbrev", "unfoldable"} & {
        *d[2]
    }:
        return 0
    ws = TOKEN.findall(" ".join([*map(" ".join, d[4]), *d[5]]))
    found, types, n = {b[0]: b for b in binders(ws)}, [], 0
    while n < len(ws):
        if n in found and ws[n] == "(":
            types += [short(found[n][3][0])] * len(found[n][2])
        elif ws[n] == "→" and ws[n - 1] not in ")}⦄":
            types.append("")
        n = closing(ws, n) + 1 if ws[n] in "({⦃" else n + 1
    usual = [k for k, t in enumerate(types, 1) if t in ("Measure", "SummationFilter")]
    return max(usual, default=0)


@cache
def steps():
    """Two lists of (class, simpler class, module, name there, name in a set) for the instances from one class
    to another at any type: those in some set, and all."""
    held = {}
    for name in set().union(*(inside(s) for s in sets() if whole(s))):
        held |= {m: sets()[name][2][m] for m in sets()[name][1] if m in sets()[name][2]}
    found = []
    for module, there, gives, remark, *_ in rows(ROOT / "names/instances.tsv"):
        head, *rest = WORD.findall(gives)
        name = names_here().get((module, there), there).replace(".", "-")
        part = "-to_" in name and not remark
        at = gives[len(head) :]
        if (name in held or part) and re.fullmatch(r"( \w[₀-₉']*)+", at):
            d = declaration(module, there)
            says = " ".join([*map(" ".join, d[4]), *d[5]]) if d else ""
            given = re.findall(r"⦃\S+ : (\S+)( [^⦃⦄]*)⦄", says)
            given = [g for g in given if g[0] != "Coded" and {*rest} <= {*g[1].split()}]
            # A projection C-to_D counts even if no set has it. The instance binders before C are C's parameters.
            if part and given and name.startswith(short(given[-1][0]) + "-to_"):
                given = given[-1:]
            elif name not in held:
                continue
            if [g[1] for g in given] == [at] and len({*rest}) == len(rest):
                where = held.get(name, (module, there))
                found.append((short(given[0][0]), short(head), *where, name))
    return [s for s in found if s[4] in held], found


def lacked(cls, chosen):
    """The missing instances without which antt ignores a binder of cls."""
    have = {m for s in chosen for m in members(s)}
    usual, every = ([s for s in x if s[1] in classes()[0]] for x in steps())

    def below(start, among):
        seen, todo = {start}, [start]
        while todo:
            at = todo.pop()
            new = {s[1] for s in among if s[0] == at} - seen
            seen, todo = seen | new, todo + sorted(new)
        return seen

    given, found = [s for s in usual if s[4] in have], []
    known = {c for s in given for c in s[:2]}
    for data in (usual, every):
        while lost := below(cls, data) - (seen := below(cls, given)) & known:
            # The shortest path to a class that the sets know.
            paths = [[s] for s in data if s[0] in seen and s[1] not in seen]
            while not (path := next((r for r in paths if r[-1][1] in lost), None)):
                paths = [[*r, s] for r in paths for s in data if s[0] == r[-1][1]]
            given, found = given + path, found + path
    return found


@cache
def grammar():
    """The words that are no names, and those that open a bracket."""
    parts = {*"({⦃}⦄:=¬|←", "then", "else"}.union(KEYWORDS, *shapes())
    return parts, {p[0] for p in shapes() if p[1:]}


@cache
def claims(word):
    """Whether the word is a relation, a predicate, or a class of proofs."""
    gives = (r[2] for r in rows(ROOT / "names/instances.tsv"))
    return (
        word in "<≤>≥∈∉∣⊆⊂⊇⊃≈∥"
        or word.replace(".", "-") + "ᵖ" in table()[2]
        or word[0].isupper()
        and any(g.startswith(f"Mere ({word} ") for g in gives)
    )


def arrows(words):
    """(line, note) for each arrow between types that has a statement as a side, or that stands left of →."""
    terms = [[]]
    for w, n in [*words, (")", 0)]:
        closes = w in (")", "}", "⦄", "∥₁") or w[0] in "）｝⟩⟯⁆⟧⦌⟫⟭⌝"
        ends = w in ("→", ":", "=", "↔", "in", "λ", "，") or w[-1] in ".,;"
        if closes or ends:
            terms[-1] += [(w.rstrip(".,;"), n)] * (not closes)
            ws = [x for x, _ in terms[-1]]
            if at := [k for k, x in enumerate(ws) if BUNDLED.fullmatch(x)]:
                sign, line = terms[-1][at[-1]]
                shown = sign.replace("⟨", "⟨ R ⟩")
                both = "×" in ws and any(map(claims, ws))
                either = "∨₁" in ws and sign != "×ₗ"
                if "¬" in ws[: at[-1]]:
                    yield line, ARROW[0].format(shown)
                elif both or either or {*ws} & {*"≡≢≐≭"} and sign != "≃":
                    yield line, ARROW[2].format(shown)
                if w == "→" and sign not in SHORT_RIGHT:
                    yield line, ARROW[1]
            terms[-1] = []
            if closes and terms[1:]:
                terms.pop()
        else:
            terms[-1].append((w, n))
        if w in ("(", "{", "⦃", "∥") or w[-1] in "（｛⟨⟮⁅⟦⦋⟪⟬⌜":
            terms.append([])


PASSED = "{0} isn't an instance, so terms that don't mention it use the instance in scope. Pass it with ⟬ {0} ⟭, as in IsOpen⟬ t ⟭ s, or state the line for a type variable"
VALUED = "the topology of {0} isn't an instance, so the line uses the one in scope. State it for a type variable and write let instance u = Valued-to_uniform_space ⦃i = {0}⦄ in"


def places(ws):
    """The words of the type of each explicit argument that a type shows, and those of its result."""
    found, types, part, n = {b[0]: b for b in binders(ws)}, [], [], 0
    while n < len(ws):
        end = closing(ws, n) + 1 if ws[n] in "({⦃" else n + 1
        if n in found:
            types += [found[n][3]] * len(found[n][2]) * (ws[n] == "(")
        elif ws[n] == "→":
            types, part = types + [part] * bool(part), []
        else:
            part += ws[n:end]
        n = end
    return types, part


@cache
def called(word):
    """places() of a library name's type, with its blocks' binders; ([], []) if it isn't found."""
    row = table()[2].get(word.replace(".", "-"))
    if not (d := row and declaration(*row[2:])):
        return [], []
    blocks = " ".join(" ".join(b).rpartition(" where")[0] for b in d[4])
    outer = places([w for w in TOKEN.findall(blocks) if w not in ("pub", "mod")])[0]
    inner, result = places(TOKEN.findall(" ".join(d[5]).partition(" :")[2]))
    return outer + inner, result


def opening(ws, n):
    """The place at which the argument begins that ends at n."""
    if ws[n][0] in "‖∣":
        return next((k for k in range(n - 1, -1, -1) if ws[k] == ws[n][0]), n)
    if ws[n] == ")":
        return next(
            (k for k in range(n, -1, -1) if ws[k] == "(" and closing(ws, k) == n), 0
        )
    return n


def doubts(text):
    """(line, what may be misread there), the classes that are bound at a type of the library, and whether Ω stands for a sample space."""
    found, bound, sample = set(), set(), False
    text = re.sub(
        QUOTED, lambda m: '""' if m[1] else "0" * (m[0][0] == "b"), text, flags=re.M
    )
    apart = "◌#◌" in text
    (parts, opens), (data, shut) = grammar(), classes()
    mine = {m[3] for m in map(SIGNATURE.match, text.split("\n")) if m}

    def atom(w):
        section = "◌" in w and w not in table()[2] and w not in prelude()
        return w in ")⟧⟯⌋⌉" or not (w in parts or w[-1] in ".,;" or section)

    for marks, own, around, rest in statements(text):
        ws, line = [w for w, _ in own], [n for _, n in own]
        here = list(binders(ws))
        every = [*binders([w for w, _ in around]), *here]
        kinds = {x: b[3] for b in every for x in b[2]}
        names = {
            *kinds,
            *WORD.findall(" ".join(re.findall(r"λ ([^.:]*)", " ".join(ws)))),
        }
        result = " ".join(ws).rpartition("→ ")[2].split() or [""]
        value = result[0] in VALUES or "Type" in kinds.get(result[0], ())
        claim = not (marks & DEFINES or value and not {*result} & parts - {*"()"})
        later = [w for w, _ in rest] * (not claim or "mod" in marks)
        # The variables of a definition's clauses have the types of its arguments.
        for n, (w, at) in enumerate(rest * (not claim and "mod" not in marks)):
            if w in mine and (not n or rest[n - 1][1] != at):
                left = [*takewhile("=".__ne__, (x for x, _ in rest[n + 1 :]))]
                if not {*left} & {*"({⦃"}:
                    kinds = dict(zip(left, places(ws)[0], strict=False)) | kinds
        bound_later = re.findall(r"λ ([^.:]*)", " ".join(later))
        names |= {*kinds, *WORD.findall(" ".join(bound_later))}
        for n, bracket, xs, (head, *args) in (b for b in here if b[3]):
            after = ws[closing(ws, n) + 1 :]
            named = {w.split(".")[0] for w in after + later}
            # The last argument: a name, or what its parentheses hold.
            opens_at = [
                k for k in range(len(args)) if closing(args, k) == len(args) - 1
            ]
            inner = [w for w in args[min(opens_at, default=0) :] if w not in "()"]
            known = inner[:1] and inner[0] not in names and inner[0] in table()[2]
            known = known or {*inner[1:2]} & parts
            if head in data and ("→" not in args or args[0] == "("):
                if bracket == "⦃":
                    bound |= {head} if known else set()
                    told = "to_uniform_space" in " ".join(after)
                    if head == "Valued" and {*args[:1]} - {*names} and not told:
                        found.add((line[n], VALUED.format(xs[0])))
                elif idle := [x for x in xs if x not in named and x != "_"]:
                    if known:
                        found.add((line[n], PASSED.format(idle[0])))
                    elif any(
                        b[1] == "⦃" and b[3][1:] == args
                        for b in every
                        if b[3][0] in data
                    ):
                        found.add((line[n], IDLE_BINDER.format(idle[0])))
                elif known and (t := takers(head) & {*after}):
                    found.add((line[n], OTHER_INSTANCE.format(min(t), xs[0])))
                elif known and claim:
                    given = re.findall(r"(?:⟬|=) \(?([^\s.]+)", " ".join(after))
                    told = {*given, *(w.split(".")[0] for w in result)}
                    # A name beside an operator other than a relation (t ⊓ u) is used as a value, so it isn't an ignored instance.
                    signs = parts - RELATIONS - {*"(){}⦃⦄:=→×¬↔λ", "∨₁"}
                    told |= {b for a, b in pairwise(after) if a in signs}
                    told |= {a for a, b in pairwise(after) if b in signs}
                    for x in {*xs} - told - {"_"}:
                        found.add((line[n], PASSED.format(x)))
            if (
                bracket == "("
                and after[:1] == ["×"]
                and not {"∥", "_"} & {*ws[:n], *xs}
            ):
                end = closing(["(", *after], 0)
                if not {*xs} & {w.split(".")[0] for w in after[:end]}:
                    found.add((line[n], PRODUCT.format(xs[0])))
        levels = [[]]
        for w, n in own:
            level = levels[-1]
            if w in "}⦄" or w == "∥₁" or deeper(w) < 0:
                inner = levels.pop() if levels[1:] else []
                levels[-1].append(":" if ":" in inner or w in "}⦄" else ")")
                continue
            if {"λ", "="} & {*level}:
                pass
            elif w == "→" and "↔" in level:
                found.add((n, IFF[0]))
            elif w == "↔" and re.search(r"(^|→ )[^→:]+ → [^→]*$", " ".join(level)):
                found.add((n, IFF[1]))
            level.append(w)
            if w in "{⦃∥" or deeper(w) > 0:
                levels.append([])
        found.update(arrows(own))
        code = own + rest * ("mod" not in marks)
        ws, line = [w for w, _ in code], [n for _, n in code]
        for n, w in enumerate(ws):
            left, right = ["", "", *ws][n : n + 2], [*ws[n + 1 : n + 3], "", ""]
            if claim and n >= len(own) and not NUMERAL.fullmatch(w):
                continue
            if w == "Ω" and w not in names:
                to = right[0] == "→" and right[1] not in ("Ω", "Type", "Bool", "U", "(")
                to = to or right[0] == "×"
                space = (
                    to and left[1] in "(:→×" or {*left} & SAMPLES or left == ["ω", ":"]
                )
                sample |= bool(space)
                counted = {"Set", "Finset", "Fintype", "Finite", "card"}
                if space or short(left[1] or ":") in data | counted and claim:
                    found.add((line[n], PROPOSITIONS))
            elif w in ("/", "-") and re.fullmatch(
                "[0-9]+ [0-9]+", f"{left[1]} {right[0]}"
            ):
                a, b = int(left[1]), int(right[0])
                alone = {left[0], right[1]} <= {*"()=:→×", "", *RELATIONS}
                if alone and (a < b if w == "-" else b and a % b):
                    cast = [{0: "𝟘", 1: "𝟙"}.get(x, f"# {x}") for x in (a, b)]
                    note = NATURAL.format(a, w, b, a // b * (w == "/"), *cast)
                    found.add((line[n], note))
            elif NUMERAL.fullmatch(w) and w not in names | mine and left[1] != "pub":
                k, depth = n + 1, w == "#⟨"
                while depth and k < len(ws):
                    k, depth = k + 1, depth + deeper(ws[k])
                nth, then = [*ws[k : k + 2], "", ""][:2]
                if w == "#" and apart:
                    pass  # apartness, in antt's reals
                elif w == "-#" and then[:1] == "^":
                    found.add((line[n], MINUS))
                elif not nth[:1].isdigit() or then in BEHIND and w in ("#", "-#"):
                    found.add((line[n], NO_NUMERAL.format(w.replace("⟨", "⟨ R ⟩"))))
            elif (
                w == "λ"
                and left[1] != "("
                and {*"∑∏∂"} & {*"".join(ws[:n][-9:] + ws[: opening(ws, n - 1)][-1:])}
            ):
                start = next((k for k in range(n, len(ws)) if ws[k][-1] == "."), n) + 1
                stop = len(own) if n < len(own) else len(ws)
                body = ws[start : start + closing(["(", *ws[start:stop], ")"], 0) - 1]
                body = [*takewhile(lambda x: x not in ("λ", "if"), body)]
                tops = [
                    k
                    for k, x in enumerate(body)
                    if x in ("+", "-", "+ᵥ")
                    and k
                    and not sum(map(deeper, body[:k]))
                    and not sum(y[0] in "‖∣⌊⌋⌈⌉" for y in body[:k]) % 2
                ]
                under = {x.rstrip(".") for x in ws[n:start]}
                if tops and not under & {x.split(".")[0] for x in body[tops[-1] :]}:
                    found.add((line[n], REACH))
            elif w in BEHIND and n > 1 and (atom(left[1]) or left[1][0] in "‖∣"):
                k = opening(ws, n - 1)
                behind = k and atom(ws[k - 1]) and line[k - 1] == line[k]
                if behind and ws[k - 1] != "[" and not {"↑", "#"} & {*ws[k - 1]}:
                    if takes(w, ws[k - 1], ws[k:n], kinds, names, every):
                        found.add((line[n], POSTFIX.format(w.replace("⟨", "⟨ n ⟩"))))
            elif w == "{" and right[0][:1].isdigit() and left[1] not in names | mine:
                k = closing(ws, n)
                bare = {*ws[k + 1 : len(own)][:1]} <= {
                    *")}⦄→×↔+*∣",
                    "∨₁",
                    "∥₁",
                    *RELATIONS,
                }
                given, gives = called(left[1])
                first = (given or [[""]])[0][0]
                wants = (
                    first in ("Set", "Finset")
                    or first == "Type"
                    and gives[:1] != ["Type"]
                )
                if bare and k < len(own) and wants:
                    inside = " ".join(ws[n + 1 : k]).replace(",", " ， ")
                    found.add(
                        (line[n], LEVEL.format(left[1], " ".join(inside.split())))
                    )
            elif w == ("unfold" if n < len(own) else "unfolding"):
                opened = takewhile(
                    lambda x, at=line[n]: x[0] != "in" and x[1] == at, code[n + 1 :]
                )
                opened = [x for x, _ in opened]
                reach = ws[n + len(opened) + 1 : len(own) if w == "unfold" else None]
                seen = [x for x in opened if short(x) in shut and wraps(x)]
                if seen and {*reach} & POINTWISE and "instance" not in marks:
                    found.add((line[n], UNFOLDED.format(seen[0])))
            elif w.split(".")[0] not in names | mine and (want := arity(w)):
                k, have = n + 1, 0
                while k < len(ws) and (ws[k] in "({⦃λ" or ws[k] != ")" and atom(ws[k])):
                    have += ws[k] not in "{⦃"
                    k = closing(ws, k) + 1 if ws[k] in "({⦃" else k + 1
                    k = len(ws) if ws[k - 1] == "λ" else k
                beside = RELATIONS & {left[1], *ws[k : k + 1]}
                if have < want and beside and not opens & {*ws[k : k + 1]}:
                    found.add((line[n], TOO_FEW.format(w, want)))
    return sorted(found), bound, sample


def takes(sign, before, last, kinds, names, binders_):
    """Whether the operator could be meant for the last argument of the call before it; before is the word in front of that."""
    head = last[len(last) > 1]
    kind = kinds.get(head, [""])
    if not BEHIND[sign]:
        return "Type" in kind[-2:] or head not in names and head[0].isupper()
    if last[0] in "‖∣" or "↑" in head:
        return sign == "⁻¹"
    if len(last) > 1:
        result = (places(kind) if head in names else called(head))[1]
        return bool(re.search(BEHIND[sign], " ".join(last + result)))
    if head not in names:
        if head.isdigit():
            return sign in "!‼"
        return head[0].isalpha() and "." in head or head in "πI"
    if head not in kinds:
        wants = places(kinds.get(before, [])) if before in names else called(before)
        kind = (wants[0] or [kind])[-1]
    given = [b[3][0] for b in binders_ if b[1] == "⦃" and b[3][1:2] == kind[:1]]
    return bool(re.search(BEHIND[sign], " ".join(kind + given * (kind[0] in names))))


def header(text, more):
    """The header's lines, and the words for which nothing was found."""
    by_name, first = table()[2], text
    notes, bound, sample = doubts(text)
    paths = set(re.findall(r"(?:from|use) (mathlib\.\S+)", text))
    used = set(re.findall(r"^use .*?([^\s.]+)$", text, re.M))
    own = {here for *_, here in brought(text)} | used
    blocks = r"^mod \S+ where\n(?:\n?  +(?:unfoldable )?pub (?:use|from|mod) .*\n(?:   .*\n|  }\n)*)+"
    for block in re.findall(blocks, text, re.M):
        names = re.findall(r"mod (\S+) where", block)
        inside = brought(re.sub(r"^ +(?=(unfoldable )?pub )", "", block, flags=re.M))
        own |= {f"{n}.{b[3].strip('«»')}" for b in inside for n in names}
        own |= {f"{names[0]}.{n}" for n in names}
    text = re.sub(blocks, "", text, flags=re.M)
    for levels in re.findall(r"^ *(?:pub )?mod(?:ule)? \S+ {([^}:]*)}", text, re.M):
        own |= set(levels.split())
    text = re.sub(r"^use .*|--.*", "", USE.sub("", text), flags=re.M)
    for m in re.finditer(
        r"[({⦃]([^(){}⦃⦄:=λ]+?) : |λ([^.:]*)|let (?:instance )?(\S+)", text
    ):
        own |= set(WORD.findall(m[1] or m[2] or m[3]))
    own |= set(re.findall(r"^ *(?:pub )?(?:ruleset|instances) (\S+)", text, re.M))
    starts = KEYWORDS - {"λ"}
    for m in re.finditer(
        rf"^ *(?:(?:{MARKS}) )*(\S+)(?: {{([^}}:]*)}})?(?: \(.*\))? :", text, re.M
    ):
        own |= {m[1], *WORD.findall(m[2] or "")}
        starts.add(m[1])
    for made in re.findall(r"^ +((?:[^\s(){}⦃⦄=→.λ]+ )+): ", text, re.M):
        own |= set(made.split()) - KEYWORDS
    for m in re.finditer(r"^ *(\S+) ([^:\n]*?) ?=(?: |$)", text, re.M):
        if m[1] in own and "λ" not in m[2]:
            own |= set(WORD.findall(m[2])) - set(prelude())
    for branch in re.findall(r"[\[|]([^\[|↦]*)↦", text):
        own |= set(WORD.findall(branch)) - set(prelude())
    # A type's name that one declaration binds as a variable may be meant by another.
    for word in {w for w in own - starts if w[0].isupper() and w in prelude()} - used:
        at = rf"(?<![^\s(){{⦃]){re.escape(word)}(?![^\s)}}⦄])"
        binds = rf"[({{⦃λ][^(){{}}⦃⦄:=.]*{at}[^(){{}}⦃⦄=.→]*(:|\.)|let (instance )?{at}"
        for part in re.split(r"\n\n(?=\S)", text):
            if re.search(at, part) and not re.search(binds, part):
                own -= {word} - {b[3] for b in brought(first)}
    text = re.sub(r"([{⦃;] *|^ +)[^\s{⦃;]+ =(?= |$)", r"\1 =", text, flags=re.M)
    text = re.sub(r"Type \((?:[^()]|\([^()]*\))*\)|{[^{}:=]*}", "Type", text)
    text = re.sub(
        r"^ *(\S+)", lambda m: ", " * (m[1] in starts) + m[0], text, flags=re.M
    )
    text = text.translate(str.maketrans("{⦃}⦄", "(())"))
    words = re.findall(r"[(),]|[^\s(),;]+", text)
    # `first_of` is antt's tactic, and beside `untag` the lemma of `Base.Codes.Inductive`.
    if "untag" not in words:
        own.add("first_of")
    opened = re.findall(r"unfolding (.*(?:\n {4}.*)*)|unfold (.*?) in", text)
    opened = set(WORD.findall(" ".join(a + b for a, b in opened)))
    lines, blocks, lost, signs = defaultdict(set), defaultdict(set), set(), set()
    prim = roots()["std"].parent.parent / "crates/antt-elab/prelude/Prim.antt"
    if prim.exists():
        given = set(
            re.findall(
                rf"^ *(?:(?:{MARKS}) )*(\S+)[^:\n]* :", prim.read_text("utf-8"), re.M
            )
        ) - set(prelude())
        for word in given & set(words) - own:
            if word[0].isupper() and by_name.get(word, [""])[0]:
                lost.add(f"{word} (antt's own; Lean's is in {by_name[word][2]})")
            elif word[0].isupper() and word + "'" in by_name:
                lost.add(f"{word} (antt's own; Lean's is {word}')")
        own |= given
    if "[" in words and re.search(r"(?<!elim )(?<!\S)\[ [^\[\]|↦]*\]", text):
        more = [*more, *({"[]", "◌∷◌"} - own)]
    if sample and "Ω" not in own:
        own.add("Ω")
        lost.add(
            "Ω (left out; import it yourself if you mean the type of propositions)"
        )
    if "reify" in words and "by_default" in by_name:
        more = [*more, "by_default"]
    for op in operators(["(", *words, ")"]):
        if op.strip("◌") not in own:
            more = [*more, op]
        if op.strip("◌") not in own or op in own:
            signs |= set(op.split("◌"))
    if set("，（") & set(words) - signs:
        lost.add(
            "， (write a pair as （ a ， b ）, and a bracket takes at most six entries)"
        )
    labels = {f"{r[3]}.{r[2]}" for r in rows(ROOT / "names/fields.tsv")}
    for word in sorted({*words, *more} - set("(),") - signs - KEYWORDS):
        path = word.rstrip(".").replace("«", "").replace("»", "").split(".")
        if ".".join(path[:2]) in labels and "-".join(path) not in by_name:
            path = path[:1]
        if (
            path[0][:1].isupper()
            and path[1:]
            and path[0] not in own
            and not path[1].isdigit()
        ):
            if not any("-".join(path[:n]) in by_name for n in range(2, len(path) + 1)):
                lost.add(word)
        if (
            word in own
            or ".".join(path[:2]) in own
            or path[0] in {"", "mathlib", "std"} | used
        ):
            continue
        if (
            path[0] in prelude()
            and not any("-".join(path[:n]) in by_name for n in range(2, len(path) + 1))
            or word in prelude()
        ):
            lines[prelude()[path[0]][2]].add(path[0])
            continue
        n = next(
            (n for n in range(len(path), 0, -1) if "-".join(path[:n]) in by_name), 0
        )
        if path[0] in own and n < 2:
            continue
        if not n:
            if word[0].isalpha():
                lost.add(word)
            continue
        if word == "Iff.refl":
            lost.add("Iff.refl (only for codes; for types write Iff.rfl)")
        if word in PLAIN_IFF:
            blocks[("Iff",), "", "std.Logic.Iff"].add(PLAIN_IFF[word])
            continue
        row = by_name["-".join(path[:n])]
        module, there = item(row)
        if (typed := ".".join(path[:n])) != row[1] and (near := twins()[bare(typed)])[
            1:
        ]:
            alike = ", ".join(near)
            lost.add(
                f"{word} (read as {row[1]}; {alike} differ only in - _ . or capitals)"
            )
        if path[n:] and path[n - 1][0].isupper() and path[n][:1].isalpha():
            d = declaration(*row[2:])
            if d and not {"record", "data", "instance"} & {*d[2]}:
                lost.add(word)
        made = "." in row[3]
        if made and n > 2:
            # A constructor comes with its type, which stands in a block.
            made, n = False, n - 1
        if made or n == 1 or word in more:
            as_ = "-".join(path[: n - made])
            lines[module].add(there if there == as_ else f"{there} as {as_}")
            if module.startswith("std") and word[0].isalpha():
                lost.add(f"{word} (imported from antt's std, check that you meant it)")
        elif not gathers():
            lost.add(f"{word} (write {row[1]})")
        else:
            mark = "unfoldable " * (word in opened and unfolds(module, there))
            same = there.strip("«»") == path[n - 1]
            name = there if same else f"{there} as {path[n - 1]}"
            blocks[tuple(path[: n - 1]), mark, module].add(name)
    wanted = {
        s for m in list(lines) if m.startswith("mathlib.Instances.") for s in lines[m]
    }
    for file in sorted(
        (ROOT / "src/Instances").glob("*.antt"), key=lambda f: f.stat().st_size
    ):
        module, text = f"mathlib.Instances.{file.stem}", file.read_text("utf-8")
        passed = {here for marks, *_, here in brought(text) if marks}
        if module in lines and wanted <= passed | lines[module]:
            lines = {
                m: v for m, v in lines.items() if not m.startswith("mathlib.Instances.")
            }
            lines[module] = wanted
    if chosen := (wanted | own) & sets().keys():
        types = {short(w.strip("◌").split("◌")[0]) for v in lines.values() for w in v}
        types = {
            t
            for t in types
            if t[0].isupper() and t not in ascii_uppercase or t == "[X]"
        }
        lost |= set(elsewhere(types, chosen))
        for _, _, module, there, name in (s for c in bound for s in lacked(c, chosen)):
            if name not in own:
                as_ = there if there == name else f"{there} as {name}"
                lines.setdefault(module, set()).add(as_)
        for kind, (module, names) in SUMSETS.items():
            if any(re.search(f"(smul|action)_{kind}$", x) for x in own) and names - own:
                lines.setdefault(module, set()).update(names - own)
        paths = [*lines.items(), *((k[2], v) for k, v in blocks.items())]
        paths = {f"{m}.{w.split()[0].replace('-', '.')}" for m, v in paths for w in v}
        for module, there, name in codes(paths, chosen):
            if name not in own:
                lost.add(
                    f"{name} (not in the sets you named; from {module} use {there} as {name})"
                )
    out = [f"from {m} use {', '.join(sorted(lines[m]))}" for m in sorted(lines)]
    last = ()
    for (block, mark, module), names in sorted(blocks.items()):
        for n, name in enumerate(block):
            if block[: n + 1] != last[: n + 1]:
                out.append("  " * n + "pub " * bool(n) + f"mod {name} where")
        out.append(
            "  " * len(block)
            + f"{mark}pub from {module} use {', '.join(sorted(names))}"
        )
        last = block
    other = {r[1]: r[3] for r in rows(ROOT / "names/aliases.tsv")}
    for word in set(words) - own - set(prelude()):
        leans, row = (
            table()[1].get(other.get(word, word)),
            by_name.get(word.replace(".", "-")),
        )
        ours = row and (row[0] or row[2].startswith("std"))
        if leans and (not row or ours and row[1] not in [r[1] for r in leans]):
            lost = lost - {word} | {f"{word} (Lean's is {leans[0][1]})"}
    lost |= {f"{p} (now {now(p)})" for p in paths if now(p) != p}
    for word in set(words) - own:
        name = re.sub(r"(\.\d)+$", "", word)
        if (new := now(name)) != name:
            # An instance keeps its dash on a header's line.
            d = declaration(*origin(*by_name.get(name, "----")[2:]))
            if not (d and "instance" in d[2]):
                lost = lost - {word} | {f"{word} (now {new})"}
    for word in lost & set(words):
        name = re.sub(r"(\.\d)+$", "", word)
        ends = [r[1] for r in table()[0] if r[1].endswith("." + name)]
        ends.sort(key=lambda n: not any(w.startswith(n[: -len(name)]) for w in words))
        if row := len(name) > 3 and loose().get(bare(name)):
            ends = [row[1], *ends] if row[1][0] == name[0] else [*ends, row[1]]
        if ends:
            lost = lost - {word} | {f"{word} (write {' or '.join(ends[:3])})"}
    return out, sorted(lost), notes


def main(args):
    if not args or args[0] in ("-h", "--help"):
        print(__doc__, end="")
    elif re.fullmatch("--?[a-zA-Z]+", args[0]) and not (
        args[0] == "-s" or args[0] in ("-p", "-w", "-i", "-H", "-S") and args[1:]
    ):
        sys.exit(__doc__.rstrip())
    elif args[0] == "-p":
        if not pattern(*args[1:]):
            print("-- none")
    elif args[0] == "-w":
        stated(turned(args[1:]))
    elif args[0] == "-S":
        simp_set(" ".join(args[1:]))
    elif args[0] == "-i":
        instances(*turned(args[1:2]), turned(args[2:]))
    elif args[0] == "-s" and len(args) == 1:
        for name, (module, direct, _) in sets().items():
            inner = [m for m in direct if m in sets()]
            print(f"{name}\t{module}\t{len(set(members(name)))}\t{' '.join(inner)}")
    elif args[0] == "-H":
        out, lost, notes = header(Path(args[1]).read_text("utf-8"), args[2:])
        print("\n".join(out))
        if lost:
            print("look again at:", *lost, file=sys.stderr)
        for line, note in notes:
            print(f"line {line} may not mean what it seems to: {note}", file=sys.stderr)
    else:
        names = args[args[0] == "-s" :]
        for old, name in zip(names, turned(names), strict=True):
            if name == old or name not in moved().values():
                show(name)


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
        sys.stdout.flush()
    except BrokenPipeError:
        os.dup2(os.open(os.devnull, os.O_WRONLY), sys.stdout.fileno())
    except re.error as e:
        sys.exit(f"find.py: not a pattern: {e.pattern}: {e}")
    except (OSError, UnicodeError) as e:
        sys.exit(f"find.py: {e}")
