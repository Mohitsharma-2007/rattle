#!/usr/bin/env python3
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0
# Modified by the Open Rattle contributors, 2026.

"""Plants small slips in admitted texts to get long type mismatches, and measures whether antt's refusal shows where the two sides differ.

A refusal's quoted terms can lose their middles just where its two sides differ (a known fault). Whether a new way
of wording or cutting is better can only be judged on long refusals, and admitted text has none. This tool takes admitted
texts, plants ONE small slip in a proof or a statement, keeps what antt then says, and holds that against what it knows: the
slip, and the two sides written out whole. README.md beside this file says what each figure means and where it fails.

  long_mismatches.py --antt PROGRAM --tree DIR --out OUT [options] plant     plant slips, run antt, write OUT/rows.jsonl and OUT/table.txt
  long_mismatches.py --antt PROGRAM --tree DIR --out OUT again ROWS.jsonl    plant the slips of an earlier run's rows, or of a list, under another PROGRAM
  long_mismatches.py list ROWS.jsonl OUT.jsonl                               a run's slips as a list for 'again': the slips, which were kept whole, the truth
  long_mismatches.py measure ROWS.jsonl OUT.jsonl                            measure an earlier run's rows again, from what they hold
  long_mismatches.py table ROWS.jsonl                                        print a run's tables again
  long_mismatches.py corpus ROWS.jsonl... OUT.jsonl                          of the rows kept whole, one of each kind, place and length in each definition
  long_mismatches.py compare A.jsonl B.jsonl                                 join two runs slip by slip: which class each refusal had and has
  long_mismatches.py slips --tree DIR [options]                              count the slips that would be planted; runs no antt
  long_mismatches.py --cases                                                 run this tool's own cases, which need no antt

Options:
  --project P      a project's folder below DIR, once for each (default: lib port/cubical port/collections port/seplogic)
  --seed N         every choice among places goes by it (default 1): the same texts, options and seed give the same first slips;
                   what --deep adds depends on PROGRAM's refusals
  --per-kind N     at most N slips of one kind in one definition's statement, and N in its proof (default 1)
  --kinds "a b:4 c/3"  only these kinds of slip (default: all; see KINDS); b:4: four times as many of kind b as --per-kind and --deep say;
                   c/3: kind c in one definition of three, by the seed (in a definition that gave a long refusal, all the same)
  --long BYTES     a refusal is kept as long if a side of it has more bytes than this (default 1224, past which antt takes a middle out);
                   the tables' LONG ONES stay at 1,224
  --whole-antt P   a build of the same antt whose caps on a message's terms are raised: what it tells of a refusal's two sides is the truth
  --hole           ask for the two sides by a hole at the error's place too (under 'plant' without --whole-antt that is done anyway)
  --beside P       under 'again': give each slip to P too, right after PROGRAM or right before it, by turns, so that the two programs' seconds are
                   taken under one load; P's rows go to OUT/beside/rows.jsonl
  --deep N         in a definition that gave a long refusal, N slips of each kind in its statement, and N in its proof, in all (default 4)
  --one-in N       of the refusals that are not long, one in N is kept whole, by its name's hash (default 10)
  --chunk N        how many definitions of a file make one job (default 12)
  --jobs N         how many jobs run at a time (default 8)
  --only PART      only the files whose path below DIR holds PART (this, --except and --kinds: not under 'again')
  --except PART    not the files whose path below DIR holds PART, once for each
  --flags "F"      flags that every call of PROGRAM gets, such as a consumer's own limits
  --seconds N      how long one call of PROGRAM may take (default 300)

DIR is never written to: the tool works in copies under OUT, as tools/paste-back does, whose reader of texts and whose copies it uses.
Exit status: 0 the run ended, or the cases pass; 1 a case fails; 2 the tool was called incorrectly; 3 antt gave no report for some slip, this
tool failed on a file, or a file is no longer the one that a slip of 'again' was made for.
"""

import argparse
import bisect
import collections
import concurrent.futures
import contextlib
import hashlib
import importlib.util
import io
import itertools
import json
import multiprocessing
import os
import random
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
import typing

HERE = os.path.dirname(os.path.abspath(__file__))


def _paste_back():
    # The imported module sets this too, but that runs after importlib can write its .pyc.
    sys.dont_write_bytecode = True
    path = os.path.join(HERE, "..", "paste-back", "paste_back.py")
    spec = importlib.util.spec_from_file_location("paste_back", path)
    module = importlib.util.module_from_spec(spec)
    sys.modules["paste_back"] = module
    spec.loader.exec_module(module)
    return module


pb = _paste_back()  # (it puts tools/ on the path)
try:
    from ..antt_words import ALONE, RESERVED
except ImportError:  # run by its path
    from antt_words import ALONE, RESERVED


def called_incorrectly(what):
    print(f"long_mismatches.py: {what}", file=sys.stderr)
    sys.exit(2)


# Raised whenever this tool changes which slips it plants or how it measures: two runs' rows can then differ though antt is the same.
VERSION = 7
KINDS = (
    "swap", "variable", "sibling", "numeral", "constructor", "field", "step-dropped", "step-doubled",
    "argument-dropped", "argument-doubled", "signature-gains", "unfolding-dropped", "refl",
)  # fmt: skip

# Reading a term by tokens: its calls and its chains. (Tokens, brackets and the outline are tools/paste-back's.)

WORDS = RESERVED - {"[", "]"} | {"←", "≔", ",", ";", ".", "@", "?"}
CHAINS = ("$", "∙", "∘")


def operator_parts(sources):
    """The parts of each operator's name anywhere in the texts: ≡ of ◌≡◌, if, then and else of if◌then◌else◌.
    A token that is one of them is taken for an operator wherever it stands, and ends a call."""
    found = set()
    for source in sources:
        for word in re.findall(f'[^\\s{ALONE}"]*◌[^\\s{ALONE}"]*', source):
            word = word.split(".")[-1]
            # (only names that begin or end with a place count)
            if "«" not in word and (word.startswith("◌") or word.endswith("◌")):
                found.update(p for p in word.split("◌") if p)
    return found


class Unit(typing.NamedTuple):
    lo: int  # its tokens: lo to hi
    hi: int
    kind: str  # "name", "numeral", "string", "group" (round brackets), "implicit" (braces)


class Read:
    """What a range of tokens holds: its calls (a head and its arguments, each a Unit) and its chains (the members between the $ of one level)."""

    def __init__(self, text, ops):
        self.text, self.ops = text, ops
        self.calls, self.chains = [], []

    def atom(self, word):
        return (
            word not in WORDS
            and word not in self.ops
            and word not in pb.OPENS
            and word not in pb.CLOSES
        )

    def term(self, lo, hi):
        text, toks, pairs = self.text, self.text.toks, self.text.pairs
        if lo >= hi:
            return
        for op in CHAINS:
            members = text.split(lo, hi, op)
            if (
                len(members) > 1
                and sum(b - a for a, b in members) + len(members) - 1 == hi - lo
            ):
                self.chains.append((op, members))
        call = []

        def close():
            nonlocal call
            if call:
                self.calls.append(call)
            call = []

        k = lo
        while k < hi:
            word = toks[k].text
            if k in pairs:
                c = pairs[k]
                if word == "(":
                    sign = text.find(k + 1, c, ":", ".", "λ")
                    mark = toks[sign].text if sign is not None else None
                    if mark == ":":  # a binder, (x : A)
                        close()
                        self.term(sign + 1, c)
                    else:
                        call.append(Unit(k, c + 1, "group"))
                        if mark == ".":  # a line, (i. A)
                            self.term(sign + 1, c)
                        else:
                            for a, b in text.split(k + 1, c, ","):
                                self.term(a, b)
                elif word == "{":
                    for a, b in text.split(k + 1, c, ";"):
                        sign = text.find(a, b, "=", ":")
                        if sign is not None:
                            self.term(sign + 1, b)
                    if k > lo and toks[k - 1].text == "record":
                        close()
                    else:
                        call.append(Unit(k, c + 1, "implicit"))
                elif word == "[":
                    close()
                    for a, b in text.split(k + 1, c, "|"):
                        arrow = text.find(a, b, "↦")
                        self.term(a if arrow is None else arrow + 1, b)
                else:
                    close()
                k = c + 1
            elif word == "λ":
                close()
                dot = text.find(k, hi, ".")
                if dot is not None:
                    self.term(dot + 1, hi)
                return
            elif word == "let":
                close()
                depth, end = 0, None
                for j in text.level(k, hi):
                    depth += (toks[j].text == "let") - (toks[j].text == "in")
                    if depth == 0:
                        end = j
                        break
                if end is None:
                    return
                colon, equals = text.find(k, end, ":"), text.find(k, end, "=")
                if equals is not None:
                    if colon is not None and colon < equals:
                        self.term(colon + 1, equals)
                    self.term(equals + 1, end)
                self.term(end + 1, hi)
                return
            else:
                if word.startswith(".") and len(word) > 1 and call:
                    call[-1] = call[-1]._replace(
                        hi=k + 1
                    )  # a projection belongs to what it is taken of
                elif self.atom(word):
                    kind = (
                        "numeral"
                        if word.isdigit()
                        else "string"
                        if word[0] == '"'
                        else "name"
                    )
                    call.append(Unit(k, k + 1, kind))
                else:
                    close()
                k += 1
        close()


# What the texts declare: each name's shape, the constructors of each data type, the fields of each record.


def positions(text, lo, hi):
    """The types, as written, of the explicit arguments of the type that the tokens from lo to hi write, and the first word of its result."""
    toks, found = text.toks, []
    parts = text.split(lo, hi, "→")
    for n, (a, b) in enumerate(parts):
        groups = list(text.level(a, b))
        binders = all(
            k in text.pairs
            and toks[k].text in "({"
            and text.find(k + 1, text.pairs[k], ":") is not None
            for k in groups
        )
        if binders and n + 1 < len(parts):
            for k in groups:
                colon = text.find(k + 1, text.pairs[k], ":")
                if toks[k].text == "(":
                    found += [pb.squeezed(text.written(colon + 1, text.pairs[k]))] * (
                        colon - k - 1
                    )
        elif n + 1 < len(parts):
            found.append(pb.squeezed(text.written(a, b)))
        else:
            return found, toks[a].text
    return found, ""


class Index:
    """By a name's last part: the shapes that definitions of that name have, and its fellows, if it is a constructor or a field."""

    def __init__(self):
        self.shapes = collections.defaultdict(
            set
        )  # name -> {(how many explicit arguments, the result's first word)}
        self.types = collections.defaultdict(
            list
        )  # name -> [the explicit arguments' types as written]
        self.fellows = collections.defaultdict(
            set
        )  # ("constructor" | "field", name) -> the other constructors of its data type with as many explicit arguments, or the other fields of its record

    def add(self, source):
        text = pb.Text(source)
        if text.pairs is None:
            return

        def of(definitions):
            for d in definitions:
                types, head = positions(text, d.colon + 1, d.signature_end)
                self.shapes[d.name].add((len(types), head))
                self.types[d.name].append(types)
                for clause in d.clauses:
                    of(clause.helpers)

        of(pb.outline(text))
        self.blocks(text, 0, len(text.toks))

    def blocks(self, text, lo, hi):
        toks = text.toks
        for a, b in pb.items(text, lo, hi):
            head = pb.past_marks(toks, a, b)
            word = pb.first_word(text, head, b)
            if word in ("module", "mutual"):
                body = (
                    head + 1
                    if word == "mutual"
                    else (text.find(head, b, "where") or b - 1) + 1
                )
                self.blocks(text, body, b)
            elif word in ("data", "record"):
                where = text.find(head, b, "where")
                if where is None:
                    continue
                members = collections.defaultdict(list)
                for x, y in pb.items(text, where + 1, b):
                    colon = text.find(x, y, ":")
                    if colon is None:
                        continue
                    names = [
                        toks[k].text
                        for k in range(x, colon)
                        if toks[k].text not in RESERVED
                    ]
                    types, result = positions(text, colon + 1, y)
                    for name in names:
                        members[len(types) if word == "data" else 0].append(name)
                        self.shapes[name].add((len(types), result))
                        self.types[name].append(types)
                what = "constructor" if word == "data" else "field"
                for names in members.values():
                    for name in names:
                        self.fellows[what, name] |= set(names) - {name}


def in_scope(text):
    """The items that the file's use and from lines bring, each with the name that it has where it is declared."""
    toks, found = text.toks, {}
    for a, b in pb.items(text, 0, len(toks)):
        head = pb.past_marks(toks, a, b)
        if pb.first_word(text, head, b) != "use":
            continue
        # (the list begins behind the dot of a.b.{c}, or behind the use of a from line; a line with no list brings a module)
        before = text.find(head + 1, b, ".", "use")
        words = [t.text for t in toks[before + 1 : b]] if before else []
        if words[:1] == ["*"]:
            continue  # a glob
        for k, word in enumerate(words):
            if word in WORDS | {"{", "}"} or words[k + 1 : k + 2] in (["."], ["as"]):
                continue
            declared = words[k - 2] if k > 1 and words[k - 1] == "as" else word
            found[word.split(".")[-1]] = declared.split(".")[-1]
    return found


# The slips. Each is one small change by tokens, with what stood there and what stands there now.


def other_fields(field, index):
    """The labels that a slip may put for the label 'field'."""
    if field.isdigit():
        return [str(int(field) + 1)] + ([str(int(field) - 1)] if int(field) else [])
    return close_to(field, index.fellows.get(("field", field), ()))[:2]


class Slip(typing.NamedTuple):
    kind: str
    where: str  # "statement", "proof", or "line" (a definition's unfolding line)
    definition: (
        str  # the definition of the file, or of a mod _ block, that it stands in
    )
    edits: tuple  # ((start, end, new text), ...): the characters of the source from start to end give way to the new text
    was: str  # what an author would say stood there
    now: str  # and what stands there now
    pair: tuple  # the words by which the slip may show in a refusal: (those of the one side, those of the other)
    like_typed: bool  # by the signatures as written, what was put there looks like what stood there: such slips are chosen first


def distinct(was, now):
    """The words that the one text has and the other lacks, each way; brackets, commas and the like are no words."""
    dull = WORDS | set(pb.OPENS) | pb.CLOSES
    a = collections.Counter(t.text for t in pb.tokens(was) if t.text not in dull)
    b = collections.Counter(t.text for t in pb.tokens(now) if t.text not in dull)
    return tuple(sorted((a - b).keys())), tuple(sorted((b - a).keys()))


def close_to(name, others):
    """The others, those that are spelled most like the name first."""

    def apart(other):
        front = len(os.path.commonprefix([name, other]))
        back = len(os.path.commonprefix([name[::-1], other[::-1]]))
        return max(len(name), len(other)) - min(front + back, len(name), len(other))

    return sorted(others, key=lambda o: (apart(o), o))


class Maker:
    """The slips that can be planted in one file."""

    def __init__(self, source, index, ops):
        self.source, self.index, self.ops = source, index, ops
        self.text = pb.Text(source)
        self.toks = self.text.toks
        if self.text.pairs is None:
            raise ValueError("this tool cannot pair the file's brackets")
        self.definitions = pb.outline(self.text)
        self.brought = in_scope(self.text)
        own = Index()
        own.blocks(self.text, 0, len(self.toks))
        self.brought.update(
            {name: name for what, name in own.fellows if what == "constructor"}
        )

    def written(self, unit):
        return self.text.written(unit.lo, unit.hi)

    def span(self, lo, hi):
        return self.toks[lo].start, self.toks[hi - 1].end

    def one(self, kind, where, d, lo, hi, now, like_typed=False, pair=None):
        start, end = self.span(lo, hi)
        was = self.source[start:end]
        return Slip(
            kind,
            where,
            d.name,
            ((start, end, now),),
            was,
            now,
            pair or distinct(was, now),
            like_typed,
        )

    def gone(self, kind, where, d, lo, hi):
        """The tokens from lo to hi go, with the spaces before them."""
        start, end = self.span(lo, hi)
        was = self.source[start:end]
        while start > 0 and self.source[start - 1] == " ":
            start -= 1
        return Slip(
            kind, where, d.name, ((start, end, ""),), was, "", distinct(was, ""), False
        )

    def names_here(self, d):
        """The names that can be written in d: what the use lines bring, the file's constructors, and the file's definitions that begin before d."""
        found = dict(self.brought)
        for other in self.definitions:
            if other.lo < d.lo:
                found[other.name] = other.name
        return found

    def ranges(self, d):
        """(where, lo, hi, the variables that the clause's left-hand side names) for d's statement and for each right-hand side of d and its helpers."""
        found = [("statement", d.colon + 1, d.signature_end, ())]
        known = self.names_here(d)

        def of(definition):
            for clause in definition.clauses:
                left = tuple(
                    dict.fromkeys(
                        t.text
                        for t in self.toks[clause.lo + 1 : clause.equals]
                        if pb.PLAIN_NAME.match(t.text)
                        and t.text not in known
                        and t.text not in WORDS
                    )
                )
                found.append(("proof", clause.equals + 1, clause.body_end, left))
                for helper in clause.helpers:
                    of(helper)

        of(d)
        return found

    def of(self, d):
        """Every slip that this tool knows to plant in d, by kind and by where it stands."""
        found = collections.defaultdict(list)
        toks, index = self.toks, self.index
        names = self.names_here(d)
        declared = {
            written: index.shapes.get(real, set()) for written, real in names.items()
        }
        for where, lo, hi, variables in self.ranges(d):
            read = Read(self.text, self.ops)
            read.term(lo, hi)
            for call in read.calls:
                explicit = [u for u in call[1:] if u.kind != "implicit"]
                head = self.written(call[0]) if call[0].kind == "name" else None
                types = next(
                    (
                        t
                        for t in index.types.get(names.get(head, head), [])
                        if len(t) >= len(explicit)
                    ),
                    None,
                )
                # two arguments change places: of one type by the head's signature, or failing that two neighbors
                pairs = [
                    (a, b, True)
                    for i, a in enumerate(explicit)
                    for j, b in enumerate(explicit)
                    if i < j and types and types[i] == types[j]
                ] or [(a, b, False) for a, b in itertools.pairwise(explicit)]
                for a, b, alike in pairs:
                    x, y = self.written(a), self.written(b)
                    if x != y:
                        edits = (
                            (*self.span(a.lo, a.hi), y),
                            (*self.span(b.lo, b.hi), x),
                        )
                        found["swap", where].append(
                            Slip(
                                "swap",
                                where,
                                d.name,
                                edits,
                                f"{x} … {y}",
                                f"{y} … {x}",
                                distinct(x, y),
                                alike,
                            )
                        )
                for n, u in enumerate(explicit):
                    found["argument-dropped", where].append(
                        self.gone("argument-dropped", where, d, u.lo, u.hi)
                    )
                    text = self.written(u)
                    found["argument-doubled", where].append(
                        self.one(
                            "argument-doubled",
                            where,
                            d,
                            u.lo,
                            u.hi,
                            f"{text} {text}",
                            pair=(tuple(distinct(text, "")[0]), ()),
                        )
                    )
                for u in call:
                    if u.kind == "implicit":
                        continue
                    word = toks[u.lo].text
                    if (
                        u.kind == "numeral"
                        and u.hi == u.lo + 1
                        and toks[u.lo - 1].text != "Type"
                    ):
                        n = int(word)
                        for other in (n + 1, n - 1):
                            if other >= 0:
                                found["numeral", where].append(
                                    self.one(
                                        "numeral",
                                        where,
                                        d,
                                        u.lo,
                                        u.hi,
                                        str(other),
                                        True,
                                    )
                                )
                    if u.kind == "name":
                        real = names.get(word, word)
                        first, *labels = word.split(".")  # (x.f.g)
                        if first in variables:
                            for other in variables:
                                if other != first:
                                    now = ".".join([other, *labels])
                                    found["variable", where].append(
                                        self.one(
                                            "variable", where, d, u.lo, u.lo + 1, now
                                        )
                                    )
                        for n, field in enumerate(labels):
                            for other in other_fields(field, index):
                                now = [first, *labels[:n], other, *labels[n + 1 :]]
                                found["field", where].append(
                                    self.one(
                                        "field", where, d, u.lo, u.lo + 1, ".".join(now)
                                    )
                                )
                        fellows = [
                            w
                            for w, r in names.items()
                            if r in index.fellows.get(("constructor", real), ())
                        ]
                        for other in close_to(word, fellows)[:3]:
                            found["constructor", where].append(
                                self.one(
                                    "constructor", where, d, u.lo, u.lo + 1, other, True
                                )
                            )
                        if not fellows and word in declared and word not in variables:
                            alike = [
                                w
                                for w, s in declared.items()
                                if w != word and s & declared[word] and w != d.name
                            ]
                            for other in close_to(word, alike)[:3]:
                                found["sibling", where].append(
                                    self.one(
                                        "sibling", where, d, u.lo, u.lo + 1, other, True
                                    )
                                )
                    for k in range(u.lo + 1, u.hi):
                        if u.kind != "group" or k >= self.text.pairs[u.lo] + 1:
                            before, _, last = toks[k].text.rpartition(".")
                            for other in other_fields(last, index):
                                now = f"{before}.{other}"
                                found["field", where].append(
                                    self.one("field", where, d, k, k + 1, now)
                                )
            if where == "proof":
                for op, members in read.chains:
                    for n, (a, b) in enumerate(members):
                        if toks[a].text in ("λ", "let") or (
                            op == "$" and n + 1 == len(members)
                        ):
                            continue
                        # (qed W [] ∵ a $ b $ c: the chain's first member is a; a member with another operator in it is left alone)
                        others = [
                            k
                            for k in self.text.level(a, b)
                            if toks[k].text in self.ops or toks[k].text in WORDS
                        ]
                        if others and n == 0:
                            a = others[-1] + 1
                        elif others:
                            continue
                        if a >= b:
                            continue
                        # (a member goes with the operator after it; the last one with the operator before it)
                        if n + 1 < len(members):
                            start, end = (
                                toks[a].start,
                                toks[members[n + 1][0]].start,
                            )  # (a may have moved: see above)
                        else:
                            start, end = (
                                toks[members[n - 1][1] - 1].end,
                                toks[b - 1].end,
                            )
                        was = self.text.written(a, b)
                        found["step-dropped", where].append(
                            Slip(
                                "step-dropped",
                                where,
                                d.name,
                                ((start, end, ""),),
                                was,
                                "",
                                ((toks[a].text,), ()),
                                False,
                            )
                        )
                        found["step-doubled", where].append(
                            Slip(
                                "step-doubled",
                                where,
                                d.name,
                                ((toks[a].start, toks[a].start, f"{was} {op} "),),
                                was,
                                f"{was} {op} {was}",
                                ((toks[a].text,), ()),
                                False,
                            )  # fmt: skip
                        )
                found["refl", where].append(self.one("refl", where, d, lo, hi, "refl"))
        self.line(d, found)
        self.gains(d, found)
        return found

    def line(self, d, found):
        """d's unfolding line goes, or one of its names."""
        toks = self.toks
        if not (
            d.clauses
            and d.signature_end < d.clauses[0].lo
            and toks[d.signature_end].text == "unfolding"
        ):
            return
        first, last = d.signature_end, d.clauses[0].lo
        start, end = toks[first - 1].end, toks[last - 1].end
        was = pb.squeezed(self.text.written(first, last))
        found["unfolding-dropped", "line"].append(
            Slip(
                "unfolding-dropped",
                "line",
                d.name,
                ((start, end, ""),),
                was,
                "",
                distinct(was, ""),
                False,
            )
        )
        if last - first > 2:
            for k in range(first + 1, last):
                found["unfolding-dropped", "line"].append(
                    self.gone("unfolding-dropped", "line", d, k, k + 1)
                )

    def gains(self, d, found):
        """d's signature gets one more explicit argument, a second one of a type that it has, and each clause a _ for it: what d's users then meet."""
        toks, text = self.toks, self.text
        used_later = any(t.text == d.name for t in toks[d.hi :])
        itself = any(t.text == d.name for c in d.clauses for t in toks[c.equals : c.hi])
        if not used_later or itself or not d.clauses:
            return
        # the signature's leading binders: (where it opens, its colon, where it closes, how many explicit arguments stand up to its end)
        leading, k, so_far = [], d.colon + 1, 0
        while k < d.signature_end and k in text.pairs and toks[k].text in "({":
            colon = text.find(k + 1, text.pairs[k], ":")
            if colon is None:
                break
            if toks[k].text == "(":
                so_far += colon - k - 1
                leading.append((k, colon, text.pairs[k], so_far))
            k = text.pairs[k] + 1
            if k < d.signature_end and toks[k].text == "→":
                k += 1
        for opened, colon, closed, so_far in leading:
            edits = [
                (
                    toks[closed].end,
                    toks[closed].end,
                    f" (lm· : {text.written(colon + 1, closed)})",
                )
            ]
            for clause in d.clauses:
                if toks[clause.lo].text != d.name:
                    return
                patterns = [
                    j
                    for j in text.level(clause.lo + 1, clause.equals)
                    if toks[j].text != "{"
                ]
                if len(patterns) < so_far:
                    break
                last = patterns[so_far - 1]
                at = toks[text.pairs.get(last, last)].end
                edits.append((at, at, " _"))
            else:
                was = pb.squeezed(text.written(opened, closed + 1))
                found["signature-gains", "statement"].append(
                    Slip(
                        "signature-gains",
                        "statement",
                        d.name,
                        tuple(edits),
                        was,
                        was + edits[0][2],
                        ((), ()),
                        True,
                    )
                )


def chosen(found, seed, path, per_kind, kinds, taken=()):
    """At most per_kind * times slips of each kind and place, by the seed; those that are like_typed go first. 'kinds': kind -> (times, one_in): the
    kind is planted in one definition of one_in. 'taken': leave these out, and ignore one_in."""
    out = []
    for (kind, where), slips in sorted(found.items()):
        if kind not in kinds:
            continue
        times, one_in = kinds[kind]
        lot = hashlib.sha256(
            f"{seed}:{path}:{slips[0].definition}:{kind}".encode()
        ).digest()
        if one_in > 1 and not taken and int.from_bytes(lot[:4], "big") % one_in:
            continue
        most = per_kind * times
        fresh = [s for s in dict.fromkeys(slips) if s not in taken]
        order = random.Random(
            f"{seed}:{path}:{fresh[0].definition}:{kind}:{where}" if fresh else ""
        )
        order.shuffle(fresh)
        fresh.sort(key=lambda s: not s.like_typed)
        out += fresh[:most]
    return out


def planted(source, slip):
    """The text with the slip in it, and the first byte of the slip's first edit there."""
    text, ranges = pb.lay(source, [(a, b, [("slip", new)]) for a, b, new in slip.edits])
    return text, ranges[0][0]


def name_of(path, slip):
    return hashlib.sha256(
        json.dumps([path, slip.kind, slip.edits], ensure_ascii=False).encode("utf8")
    ).hexdigest()[:16]


# Planting a slip, alone in its file, and keeping what antt says.

MIDDLE = re.compile(r"…\[(\d+) bytes\]…")
MARK = re.compile(
    r"…\[\d+ bytes\]…|…\[\+\d+ bytes\]|…\[cut: [^\]]*\]|…\[not reached\]|\((?:this type is )?not shown: [^)]*\)"
)
HOLE = "lm"
LET = "lm·"


def size(text):
    return len(text.encode("utf8"))


def told_size(quoted):
    """How long a quoted text says that it is: its bytes, with what its marks say was taken out. And whether that is a floor: the text's end is cut."""
    if quoted is None:
        return None, False
    out = sum(int(n) - size(f"…[{n} bytes]…") for n in MIDDLE.findall(quoted))
    return size(quoted) + out, bool(
        re.search(r"…\[cut: |…\[\+\d+ bytes\]|not shown: ", quoted)
    )


def glued(shown):
    return shown.get("glued") if isinstance(shown, dict) else None


def block_of(output, error):
    """What antt check prints of the error: its line, and the lines under it that are indented."""
    span = error.get("span") or {}
    if not span.get("start"):
        return None
    head = f":{span['start'][0]}:{span['start'][1]}: {error.get('kind')}"
    lines = output.split("\n")
    for n, line in enumerate(lines):
        if head in line and not line.startswith(" "):
            m = n + 1
            while m < len(lines) and lines[m].startswith("  "):
                m += 1
            return "\n".join(lines[n:m])
    return None


def whole_sides(farm, text, error):
    """The two sides written out whole, by a second text: what stands at the error's place, T, gives way to (let lm· = (T) in ?lm). The hole's goal
    is the type that is expected there and lm·'s line has the type that was found, each up to the 64 KiB of a goal's record."""
    span = (error.get("span") or {}).get("bytes")
    if not span or span[0] >= span[1]:
        return {"why_not": "the error has no place"}
    raw = text.encode("utf8")
    # (antt's spans count bytes, and leave out the brackets that close an application's last argument)
    first, after = pb.with_its_brackets(
        text, len(raw[: span[0]].decode("utf8")), len(raw[: span[1]].decode("utf8"))
    )
    why = "antt gave no report"
    for form in ("(let {} = ({}) in ?{})", "(let {} : _ = ({}) in ?{})"):
        new = text[:first] + form.format(LET, text[first:after], HOLE) + text[after:]
        report = farm.report(new, holes=True)
        if pb.stop_of(report):
            why = "the file stops: " + str(pb.stop_of(report).get("kind"))
            continue
        goals = pb.goals_by_name(report).get(HOLE)
        if not goals:
            why = "the hole is not reached"
            continue
        goal = goals[0]
        line = next(
            (e for e in goal.get("context") or [] if e.get("name") == LET), None
        )
        return {
            "expected": glued(goal.get("goal")),
            "found": glued((line or {}).get("type")),
            "expected_unfolded": (goal.get("goal") or {}).get("normal"),
            "form": form.format(LET, "T", HOLE),
        }
    return {"why_not": why}


def uncapped(farm, path, text, name, error):
    """The same error as a build of antt tells it whose caps on a message's terms are raised (README.md, "The uncapped build"): its two sides and its message."""
    o = farm.options
    cache = farm.cache + "-whole"
    if not os.path.exists(cache):
        pb.linked_copy(os.path.join(o.out, "work", "cache-whole"), cache)
    farm.put(text)
    try:
        ran = subprocess.run(
            [o.whole_antt, "report", os.path.join(farm.root, path), *o.flags], capture_output=True, timeout=o.seconds,
            env=dict(os.environ, ANTT_CACHE_DIR=cache),
        )  # fmt: skip
        report = json.loads(ran.stdout)
    except (subprocess.TimeoutExpired, ValueError):
        return {"why_not": "no report"}
    mine = next(
        (d for d in report.get("declarations") or [] if d["name"] == name), None
    )
    if (
        pb.stop_of(report)
        or not mine
        or mine["status"] in ("admitted", "axiom", "skipped")
    ):
        return {"why_not": "not refused there"}
    its = pb.first_fault(mine)
    if (its.get("kind"), (its.get("span") or {}).get("bytes")) != (
        error.get("kind"),
        (error.get("span") or {}).get("bytes"),
    ):
        return {"why_not": "another error"}
    expected, found = sides_of(its)
    return {
        "expected": expected,
        "found": found,
        "message": str(its.get("message") or ""),
    }


def tried(farm, project, path, source, slip, options, keep=False):
    """The slip's row: what antt says of the file with that one slip in it. 'keep': if the refusal tells two sides it is kept whole, however short."""
    text, at = planted(source, slip)
    before = source[: slip.edits[0][0]]
    a_row = {
        "tool": VERSION, "id": name_of(path, slip), "seed": options.seed, "project": project, "file": path,
        "source": hashlib.sha256(source.encode("utf8")).hexdigest()[:16], "definition": slip.definition, "kind": slip.kind,
        "where": slip.where, "edits": [list(e) for e in slip.edits], "was": slip.was, "now": slip.now, "pair": [list(p) for p in slip.pair],
        "like_typed": slip.like_typed, "line": before.count("\n") + 1, "column": len(before) - before.rfind("\n"), "byte": at,
    }  # fmt: skip
    began = time.monotonic()
    report = farm.report(text, holes=False)
    # (wall clock, of the one call of 'antt report' that every slip gets: for what a way of printing costs, on two builds run alike)
    a_row["seconds"] = round(time.monotonic() - began, 3)
    stopped = pb.stop_of(report)
    if stopped:
        a_row.update(
            outcome="no report" if stopped is pb.NO_REPORT else "the file stops",
            error_kind=str(stopped.get("kind")),
        )
        return a_row
    unadmitted = [
        d for d in report["declarations"] if d["status"] not in ("admitted", "axiom")
    ]
    refused = [d for d in unadmitted if d["status"] != "skipped"]
    if not refused:
        a_row.update(outcome="admitted")
        return a_row
    error = pb.first_fault(refused[0])
    sides = sides_of(error)
    told = [told_size(s) for s in sides]
    kin = None not in sides
    long = kin and any(n > options.long or floor for n, floor in told)
    a_row.update(
        outcome="refused", declaration=pb.short(refused[0]["name"]), refused=len(refused), skipped=len(unadmitted) - len(refused),
        own=pb.short(refused[0]["name"]) == pb.reported(slip.definition), error_kind=str(error.get("kind")), kin=kin, long=bool(long),
        message_bytes=size(str(error.get("message") or "")), told=[n for n, _ in told], floor=[f for _, f in told],
        form=None if not kin else "expected and found" if None not in (error.get("expected"), error.get("actual")) else FROM_THE_SENTENCE,
    )  # fmt: skip
    if not kin or not (long or keep or int(a_row["id"], 16) % options.one_in == 0):
        return a_row
    a_row["error"] = error
    a_row["help"] = (refused[0].get("unfolding_help") or {}).get("outcome")
    # (as an author calls it: in the project's folder, so that the lines begin with the path below it)
    ran = farm.antt(
        ["check", os.path.relpath(path, project)], cwd=os.path.join(farm.root, project)
    )
    output = ran.stdout.decode("utf8", "replace") if ran else ""
    a_row["check"] = block_of(output, error)
    a_row["check_before"] = (
        size(output.split(a_row["check"])[0]) if a_row["check"] else None
    )
    if options.whole_antt:
        a_row["uncapped"] = uncapped(farm, path, text, refused[0]["name"], error)
    # (a hole shows the types that meet at a place, not the two sides of a comparison that had to wait)
    if options.hole and a_row["form"] == "expected and found":
        a_row["whole"] = whole_sides(farm, text, error)
    return a_row


INDEX, OPS, FARM, BESIDE = None, None, None, None


def take_a_farm(options, numbers, index, ops):
    global INDEX, OPS, FARM, BESIDE
    INDEX, OPS = index, ops
    number = numbers.get()
    FARM = pb.Farm(options, number)
    BESIDE = pb.Farm(options.second, number) if options.second else None


def as_slip(r):
    return Slip(
        r["kind"], r["where"], r["definition"], tuple(tuple(e) for e in r["edits"]), r["was"], r["now"],
        tuple(tuple(p) for p in r["pair"]), r["like_typed"],
    )  # fmt: skip


def tripped(path, e):
    return {
        "file": path,
        "outcome": "this tool failed",
        "why": f"{type(e).__name__}: {e}"[:300],
    }


def work(job):
    """Some definitions of one file, or some slips of an earlier run: their rows, and if this tool trips, one more row that says what went wrong."""
    project, path, first, after, again = job
    options = FARM.options
    rows = []
    try:
        with open(os.path.join(options.tree, path), encoding="utf8") as f:
            source = f.read()
        FARM.begin(path)
        if BESIDE:
            BESIDE.begin(path)
        if again is not None:
            for r in again:
                if (
                    r["source"]
                    != hashlib.sha256(source.encode("utf8")).hexdigest()[:16]
                ):
                    rows.append(
                        {
                            **{k: r[k] for k in ("id", "file", "kind", "where")},
                            "outcome": "the file has changed",
                        }
                    )
                else:
                    # (which of two programs goes first hangs on the slip's name, so neither has the first turn more often)
                    both = [FARM, BESIDE] if BESIDE else [FARM]
                    made = {
                        farm: tried(farm, project, path, source, as_slip(r), farm.options, bool(r.get("measure") or r.get("kept")))
                        for farm in (both if int(r["id"], 16) % 2 == 0 else both[::-1])
                    }  # fmt: skip
                    for farm in both:
                        # (the two whole sides depend on the slip and the text, not on how a build words its message: what this run's first
                        # program or an earlier run was told of them holds for every program)
                        for truth in ("uncapped", "whole"):
                            known = made[FARM].get(truth) or r.get(truth)
                            if (
                                made[farm].get("error")
                                and known
                                and not made[farm].get(truth)
                            ):
                                made[farm][truth] = known
                        if farm is BESIDE:
                            made[farm]["beside"] = True
                        rows.append(made[farm])
            return rows
        maker = Maker(source, INDEX, OPS)
        for d in maker.definitions[first:after]:
            found = maker.of(d)
            taken = chosen(found, options.seed, path, options.per_kind, options.kinds)
            mine = [tried(FARM, project, path, source, s, options) for s in taken]
            # where a definition gives a long refusal, more slips of every kind are planted in it
            if options.deep > options.per_kind and any(r.get("long") for r in mine):
                more = chosen(
                    found,
                    options.seed,
                    path,
                    options.deep - options.per_kind,
                    options.kinds,
                    set(taken),
                )
                mine += [tried(FARM, project, path, source, s, options) for s in more]
            rows += mine
        return rows
    except Exception as e:
        # a file that this tool trips over is counted, and the run goes on
        return rows + [tripped(path, e)]
    finally:
        shutil.rmtree(FARM.cache + "-whole", ignore_errors=True)
        for farm in (FARM, BESIDE):
            try:
                if farm:
                    farm.end()
            except Exception as e:
                rows.append(tripped(path, e))


def sources_of(options):
    found = {}
    # (in one order whatever the run: of two definitions of one name the first that is met is asked for its arguments' types)
    for project in options.all_projects:
        for folder in sorted({project, *pb.library_folders(options.tree, project)}):
            for at, below, names in os.walk(os.path.join(options.tree, folder)):
                below.sort()
                for n in sorted(names):
                    if n.endswith(".antt"):
                        p = os.path.join(at, n)
                        if p not in found:
                            with open(p, encoding="utf8") as f:
                                found[p] = f.read()
    return found


def files_of(options):
    return [
        (project, p)
        for project in options.projects
        for p in pb.texts_of(options.tree, project)
        if (not options.only or options.only in p)
        and not any(part in p for part in options.excepted)
    ]


def made_ready(options):
    """OUT/work made anew, an earlier run's rows and table gone, and the cache filled by a check of each project. Gives the Farm that filled it."""
    work_folder = os.path.join(options.out, "work")
    for earlier in (work_folder, os.path.join(options.out, "beside")):
        if os.path.exists(earlier):
            shutil.rmtree(earlier)
    os.makedirs(work_folder)
    for earlier in ("rows.jsonl", "table.txt"):
        if os.path.exists(os.path.join(options.out, earlier)):
            os.remove(os.path.join(options.out, earlier))
    first = pb.Farm(options, "fill")
    first.cache = os.path.join(work_folder, "cache")
    os.makedirs(first.cache)
    for project in options.all_projects:
        ran = first.antt(
            ["check", "-j", str(options.jobs), "."],
            cwd=os.path.join(first.root, project),
        )
        last = (
            ran.stderr.decode("utf8", "replace").strip().split("\n")[-1]
            if ran
            else "it did not end in time"
        )
        print(
            f"filling the cache of {os.path.basename(options.antt)}, {project}: {last[:200]}",
            flush=True,
        )
    return first


def run(options, again=None):
    work_folder = os.path.join(options.out, "work")
    sources = sources_of(options)
    ops, index = operator_parts(sources.values()), Index()
    for source in sources.values():
        index.add(source)
    jobs = []
    if again is None:
        for project, p in files_of(options):
            text = pb.Text(sources[os.path.join(options.tree, p)])
            # (a file whose brackets this tool cannot pair gets one job, which trips over it and says so)
            n = len(pb.outline(text)) if text.pairs is not None else 1
            jobs += [
                (project, p, a, min(a + options.chunk, n), None)
                for a in range(0, n, options.chunk)
            ]
    else:
        by_file = collections.defaultdict(list)
        for r in again:
            by_file[r["project"], r["file"]].append(r)
        for (project, p), rows in sorted(by_file.items()):
            jobs += [
                (project, p, 0, 0, rows[a : a + 4 * options.chunk])
                for a in range(0, len(rows), 4 * options.chunk)
            ]
    if not jobs:
        called_incorrectly(
            "no file is left to work on: see --project, --only and --except"
        )
    first = made_ready(options)
    if options.second:
        made_ready(options.second)
    if options.whole_antt:
        os.makedirs(os.path.join(work_folder, "cache-whole"))
        for project in options.all_projects:
            subprocess.run(
                [options.whole_antt, "check", "-j", str(options.jobs), ".", *options.flags], cwd=os.path.join(first.root, project),
                capture_output=True, env=dict(os.environ, ANTT_CACHE_DIR=os.path.join(work_folder, "cache-whole")),
            )  # fmt: skip
    numbers = multiprocessing.Manager().Queue()
    for number in range(options.jobs):
        numbers.put(number)
    random.Random(options.seed).shuffle(
        jobs
    )  # (so that one long file's parts do not all come last)
    done = 0
    second_rows = (
        os.path.join(options.second.out, "rows.jsonl") if options.second else os.devnull
    )
    with (
        open(os.path.join(options.out, "rows.jsonl"), "w", encoding="utf8") as f,
        open(second_rows, "w", encoding="utf8") as g,
    ):
        with concurrent.futures.ProcessPoolExecutor(
            options.jobs,
            initializer=take_a_farm,
            initargs=(options, numbers, index, ops),
        ) as pool:
            for rows in pool.map(work, jobs):
                for r in rows:
                    if r.get("error"):
                        r["measure"] = measure(r)
                    (g if r.pop("beside", False) else f).write(
                        json.dumps(r, ensure_ascii=False) + "\n"
                    )
                done += 1
                if done % 100 == 0:
                    f.flush()
                    print(f"{done} of {len(jobs)} jobs", flush=True)
    shutil.rmtree(work_folder)
    if options.second:
        shutil.rmtree(os.path.join(options.second.out, "work"))
    rows = read_rows(os.path.join(options.out, "rows.jsonl"))
    text = table(rows)
    with open(os.path.join(options.out, "table.txt"), "w", encoding="utf8") as f:
        f.write(text)
    print(text, end="")
    if options.second:
        rows += read_rows(second_rows)
    not_whole = ("no report", "this tool failed", "the file has changed")
    return 3 if any(r["outcome"] in not_whole for r in rows) else 0


def write_rows(path, rows):
    """(The rows are all made before the file is opened: it may be one that they were read from.)"""
    with open(path, "w", encoding="utf8") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")


def read_rows(path):
    with open(path, encoding="utf8") as f:
        return [json.loads(line) for line in f if line.strip()]


# The measure: does the refusal show the place where its two sides differ? It reads a row's texts alone, so it can be run again.

LEADS = (
    ("as printed, the", "as printed"),
    ("computed as far as they go, the", "computed"),
    ("compared part by part", "part by part"),
)
CLASSES = (
    "POINTED",
    "IN VIEW",
    "COMPUTED PAIR",
    "CUT AWAY",
    "ALIKE",
    "NOTHING",
    "NOT KNOWN",
)
# (a mismatch of types tells what is expected and found; of values, found and required; of an equation's sides, left and right)
ROLES = {"expected": 0, "required": 0, "left": 0, "found": 1, "right": 1}
# (a comparison that had to wait is told as its two sides with this sign between them, and its report has no 'expected' and 'actual')
HELD_TO = "≟"
FROM_THE_SENTENCE = "L ≟ R"
AFTER = re.compile(r"^\((" + "|".join(ROLES) + r")\)")
BETWEEN = re.compile(r"^\((?:" + "|".join(ROLES) + r")\) and$")


def plain(text):
    """A text with the numbers taken off its unsolved ?N: ?774 of one run is ?12 of another."""
    return re.sub(r"\?(ℓ?)\d+", r"?\1", text)


class Quoted(typing.NamedTuple):
    clause: str  # "sentence", "as printed", "computed", "part by part", or None
    shape: str  # "pair": the two parts that differ; "sides": the two sides
    role: int  # 0: of the expected side; 1: of the found one; None: of neither
    text: str
    start: int  # where the text begins in the message, in characters


def quoted_in(message):
    """What stands between backticks in a message, and what the words around it say that it is."""
    parts, found, at, clause = message.split("\x60"), [], 0, None
    for n, part in enumerate(parts):
        if n % 2 == 0:
            place, label = max((part.rfind(lead), label) for lead, label in LEADS)
            if place >= 0:
                clause = label
        else:
            before = pb.squeezed(parts[n - 1])
            following = pb.squeezed(parts[n + 1]) if n + 1 < len(parts) else ""
            after = AFTER.match(following)
            role, where, shape = None, clause, "pair"
            if before.endswith("expected type") or following.startswith(HELD_TO):
                role, where, shape, clause = 0, "sentence", "sides", None
            elif before.endswith(("but this has type", HELD_TO)):
                role, where, shape, clause = 1, "sentence", "sides", None
            elif after and not before.endswith("right after"):
                role = ROLES[after.group(1)]
                shape = (
                    "sides"
                    if before.endswith(" are") or BETWEEN.match(before)
                    else "pair"
                )
            found.append(Quoted(where, shape, role, part, at))
        at += len(part) + 1
    return found


def told_together(message, sides=(None, None)):
    """The places of a message that quote something of the expected side and something of the found one: (clause, shape, the one, the other).
    'sides': the two sides as the report's data has them, by which a sentence in other words than a type mismatch's is known."""
    found, waiting = [], None
    spans = quoted_in(message)
    for q in spans:
        if q.role is None:
            continue
        if (
            waiting
            and waiting.role != q.role
            and (waiting.clause, waiting.shape) == (q.clause, q.shape)
        ):
            found.append(
                (q.clause, q.shape, *sorted((waiting, q), key=lambda x: x.role))
            )
            waiting = None
        else:
            waiting = q
    if not any(c == "sentence" for c, *_ in found) and None not in sides:
        one = next((q for q in spans if q.text == sides[0]), None)
        other = next((q for q in spans if q.text == sides[1] and q is not one), None)
        if one and other:
            found.append(("sentence", "sides", one, other))
    return found


def sides_of(error):
    """The two sides of a refusal: the report's 'expected' and 'actual'; if one is missing, what its message's sentence quotes; if there is no such
    sentence either, None for what is missing."""
    sides = [glued(error.get("expected")), glued(error.get("actual"))]
    if None in sides:
        told = [
            (a.text, b.text)
            for clause, _, a, b in told_together(str(error.get("message") or ""))
            if clause == "sentence"
        ]
        sides = list(told[0]) if told else sides
    return sides


def pieces(text):
    """What a quoted text shows: (where it begins in the text, the piece), for each piece between its marks."""
    found, at = [], 0
    for mark in MARK.finditer(text):
        found.append((at, text[at : mark.start()]))
        at = mark.end()
    found.append((at, text[at:]))
    return [(a, p) for a, p in found if p.strip()]


# A text that antt's printer cuts is written in full, ◌∷◌ {A = ℕ} 1 [] for 1 ∷ []; the uncapped build writes the short form of the same
# term. Both have the same WORDS: the tokens in order, without brackets, what stands in braces (but a record's) and operators, each name by its last part.
DULL = set(pb.OPENS) | pb.CLOSES | {",", ";", "record"}


def operators_in(*texts):
    """The parts of an operator's name which some text writes in front: ∷ of ◌∷◌."""
    found = set()
    for text in texts:
        for word in re.findall(f"[^\\s{ALONE}]*◌[^\\s{ALONE}]*", text or ""):
            word = word.split(".")[-1]
            if word.startswith("◌") or word.endswith("◌"):
                found.update(p for p in word.split("◌") if p)
    return found


class Words:
    """A printed text as its words, each with the characters of the text that it stands at."""

    def __init__(self, text, operators):
        found, braces = [], []
        toks = pb.tokens(text)
        for n, t in enumerate(toks):
            if t.text == "{":
                braces.append(n > 0 and toks[n - 1].text == "record")
            elif t.text == "}":
                if braces:
                    braces.pop()
                else:
                    found = []  # (the text begins inside braces)
            elif all(braces) and t.text not in DULL:
                word = (
                    t.text
                    if t.text.startswith(".") or t.text.endswith(".")
                    else t.text.split(".")[-1]
                )
                if word not in operators and not (
                    word.startswith("◌") or word.endswith("◌")
                ):
                    found.append((word, t.start, t.end))
        self.all = found
        self.line = "\0" + "".join(w + "\0" for w, _, _ in self.all)
        self.at, place = [], 1
        for w, _, _ in self.all:
            self.at.append(place)
            place += len(w) + 1

    def places_of(self, other):
        """At which of these words the other's words stand, as one run."""
        if not other.all:
            return
        k = self.line.find(other.line)
        while k >= 0:
            yield bisect.bisect_left(self.at, k + 1)
            k = self.line.find(other.line, k + 1)


def pieces_as_words(text, operators):
    """(where it begins in the text, its words, whether the text ends with it) for each piece of a quoted text. What stands at a cut, up to the next
    space, may be what is left of a name: it is no word."""
    found = []
    for at, piece in pieces(text):
        last = at + len(piece) == len(text)
        if at > 0:
            spaces = len(piece) - len(piece.lstrip())
            skip = piece.find(" ", spaces) + 1 or len(piece)
            at, piece = at + skip, piece[skip:]
        if not last:
            # (the printer's own mark stands after a space, whatever it has cut)
            piece = piece.rstrip()
            piece = piece[: max(piece.rfind(" "), 0)]
        found.append((at, Words(piece, operators), last))
    return found


def shows(text, whole, span, operators, part=False):
    """Where in a quoted text the words of 'whole' (a Words) from span[0] up to span[1] end, if some piece of it stands in 'whole' over them; else None.
    'part': the text is a part of 'whole', may stand anywhere in it, and may end right before those words: of f (a ++ b) c against f a d the parts that
    differ are a ++ b and a, while word by word the second text first differs at d. Else it is 'whole' with something taken out: its first piece is held
    to the beginning and its last to the end, since of T ≡ T the head stands again after the ≡."""
    for at, piece, last in pieces_as_words(text, operators):
        for k in whole.places_of(piece):
            if not part and (
                (at == 0 and k > 0) or (last and k + len(piece.all) < len(whole.all))
            ):
                continue
            if k <= span[0] and span[1] <= k + len(piece.all):
                return at + piece.all[span[1] - 1 - k][2]
            if part and last and span[0] == k + len(piece.all):
                return at + piece.all[-1][2]
    return None


def parting_of_the_heads(one, other, operators):
    """The offset in each of two quoted sides where the first word that differs between their heads ends. None if a side has no head or the heads agree as
    far as both go. A head is the text before the first mark, less the chunk cut at the mark."""
    heads = [
        [p for at, p, _ in pieces_as_words(text, operators) if at == 0]
        for text in (one, other)
    ]
    if not all(h and h[0].all for h in heads):
        return None
    # (a lone quote is what a cut has left of a string: nothing from there on is compared)
    a, b = (list(itertools.takewhile(lambda w: w[0] != '"', h[0].all)) for h in heads)
    k = next((n for n in range(min(len(a), len(b))) if a[n][0] != b[n][0]), None)
    return None if k is None else (a[k][2], b[k][2])


def stands_in(text, whole, operators):
    """Whether each piece of a quoted text stands in 'whole' (a Words). A piece of fewer than three words says nothing."""
    return all(
        len(p.all) < 3 or next(whole.places_of(p), None) is not None
        for _, p, _ in pieces_as_words(text, operators)
    )


def difference(one, other):
    """Where two texts (each a Words) differ: for each, (the first word that differs, the word after it) and (the first word that differs, the word after
    the last that does). Where a text has nothing in the place of the other's words, the two words around the place stand for the first."""
    a, b = [w for w, _, _ in one.all], [w for w, _, _ in other.all]
    most = min(len(a), len(b))
    p = next((k for k in range(most) if a[k] != b[k]), most)
    s = next((k for k in range(most - p) if a[-1 - k] != b[-1 - k]), most - p)
    found = []
    for words in (a, b):
        if p < len(words) - s:
            found.append(((p, p + 1), (p, len(words) - s)))
        else:
            around = (max(p - 1, 0), min(p + 1, len(words)))
            found.append((around, around))
    return found


def reached(message, quotes, ends):
    """How far a reader reads to the later of two offsets, one in each of two quotes: in bytes of the message, and in characters of its line."""
    at = [q.start + e for q, e in zip(quotes, ends, strict=True)]
    return max(size(message[:k]) for k in at), max(
        k - message.rfind("\n", 0, k) - 1 for k in at
    )


def verdicts(message, sides, whole, whole_message=None):
    """For each place of the message that quotes both sides, whether it shows where the two differ (README.md, "The measure", says what it is held to).
    'whole': the two sides written out whole, as the report's data has them. 'whole_message': the message of a build that cuts nothing.
    'serves': it shows the first word that differs, on both sides; None: no truth fits it, and its heads tell nothing. 'all': all from that word to the last
    that differs. 'by_the_heads': no truth fits two quoted sides, and 'serves' is known by their heads alone ('all' is then None).
    'reach', in bytes of the message, and 'column', in characters of its line: where that first word ends, on the side where that is later.
    'in_the_sentences_print', of a part as printed: it stands over the first difference of the sides as the uncapped sentence prints them; None: no such part or sentence."""
    operators = operators_in(message, whole_message, *(whole or ()))
    elsewhere = {}
    for clause, shape, one, other in told_together(whole_message or ""):
        elsewhere.setdefault((clause, shape), (one.text, other.text))
    found = []
    for clause, shape, one, other in told_together(message, sides):
        cut = bool(MARK.search(one.text + other.text))
        part = shape == "pair"
        if clause in ("computed", "part by part"):
            held_to = [
                elsewhere.get((clause, shape)),
                None if cut else (one.text, other.text),
            ]
        elif part:
            # (a part of the sides as printed may be of either print)
            held_to = [whole, elsewhere.get(("sentence", "sides"))]
        elif not cut:
            # (a sentence that quotes both sides whole is its own truth, whatever print another build has of them)
            held_to = [(one.text, other.text)]
        else:
            held_to = [elsewhere.get(("sentence", "sides")), whole]
        serves, reach, all_of_it, column = None, None, None, None
        empty = not pieces(one.text) or not pieces(other.text)
        # whether a part as printed stands over the first difference of the sides as the SENTENCE prints them, which are what a reader sees
        seen = None
        if (
            part
            and clause == "as printed"
            and not empty
            and elsewhere.get(("sentence", "sides"))
        ):
            shown_sides = [Words(t, operators) for t in elsewhere["sentence", "sides"]]
            seen = shown_sides[0].line != shown_sides[1].line and None not in [
                shows(q.text, t, first, operators, True)
                for q, t, (first, _) in zip(
                    (one, other), shown_sides, difference(*shown_sides), strict=True
                )
            ]
        for texts in [] if empty else held_to:
            if not texts or serves:
                continue
            truth = [Words(t, operators) for t in texts]
            if not all(
                stands_in(q.text, t, operators)
                for q, t in zip((one, other), truth, strict=True)
            ):
                continue
            if truth[0].line == truth[1].line:
                serves = False
                continue
            places = difference(*truth)
            ends = [
                shows(q.text, t, first, operators, part)
                for q, t, (first, _) in zip((one, other), truth, places, strict=True)
            ]
            serves = None not in ends
            if serves:
                reach, column = reached(message, (one, other), ends)
                all_of_it = all(
                    shows(q.text, t, stretch, operators, part) is not None
                    for q, t, (_, stretch) in zip(
                        (one, other), truth, places, strict=True
                    )
                )
            elif not part:
                break  # (a side's pieces stand in this print: it is the one that the message quotes)
        by_the_heads = False
        if serves is None and not part:
            # No truth fits these sides. A head is the start of its whole side, so the first word at which two heads differ is the first difference.
            ends = parting_of_the_heads(one.text, other.text, operators)
            if ends:
                serves = by_the_heads = True
                reach, column = reached(message, (one, other), ends)
        found.append(
            {
                "clause": clause,
                "shape": shape,
                "cut": cut,
                "serves": False if empty else serves,
                "all": all_of_it,
                "reach": reach,
                "column": column,
                "empty": empty,
                "in_the_sentences_print": seen,
                "by_the_heads": by_the_heads,
                "bytes": [size(one.text), size(other.text)],
            }  # fmt: skip
        )
    return found


def alike(whole):
    operators = operators_in(*whole)
    return Words(whole[0], operators).line == Words(whole[1], operators).line


def classed(found, whole):
    """One word for a message, from its places' verdicts, and how many of its bytes a reader reads to the end of the first place that serves."""
    serving = [v for v in found if v["serves"]]
    reach = min((v["reach"] for v in serving), default=None)
    printed = [v for v in serving if v["clause"] not in ("computed", "part by part")]
    if any(v["shape"] == "pair" for v in printed):
        return "POINTED", reach
    if printed or any(v["shape"] == "sides" for v in serving):
        return "IN VIEW", reach
    if serving:
        return "COMPUTED PAIR", reach
    quoting = [v for v in found if not v["empty"]]
    if not quoting:
        return "NOTHING", None
    # (a sentence that quotes both sides whole, and does not serve, quotes two sides that have the same words, or one that has none)
    if (whole and alike(whole)) or any(
        (v["clause"], v["cut"], v["serves"]) == ("sentence", False, False)
        for v in quoting
    ):
        return "ALIKE", None
    return (
        "NOT KNOWN" if all(v["serves"] is None for v in quoting) else "CUT AWAY"
    ), None


def by_the_slips_words(message, pair):
    """Whether some pair that the message quotes holds the slip's own words: those of the one side in one half, those of the other in the other.
    None if the slip has no words of its own."""
    a, b = (set(p) for p in pair)
    if not a and not b:
        return None
    for _, shape, one, other in told_together(message):
        if shape == "pair":
            x, y = (
                {t.text for _, p in pieces(q.text) for t in pb.tokens(p)}
                for q in (one, other)
            )
            if (a <= x and b <= y) or (a <= y and b <= x):
                return True
    return False


TWO = r"two (?:types|sides|values|indices)"
SAID = {
    "the sentence: expected type … but this has type": "but this has type",
    "as printed: differ only where": f"as printed, the {TWO} differ only where",
    "as printed: first differ where": f"as printed, the {TWO} first differ where",
    "as printed: identical": f"as printed, the {TWO} are identical",
    "as printed: the first 4096 bytes identical": f"as printed, the first \\d+ bytes of the {TWO} are identical",
    "computed: differ only where": f"computed as far as they go, the {TWO} differ only where",
    "computed: first differ where": f"computed as far as they go, the {TWO} first differ where",
    "computed: the two are … and …": f"computed as far as they go, the {TWO} are \x60",
    "computed: identical, or its first 4096 bytes": f"computed as far as they go, the (?:first \\d+ bytes of the )?{TWO} are identical",
    "too long to quote": "is too long to quote",
    "could not be computed": r"compute to is not shown, because",
    "part by part: a pair": f"compared part by part, the {TWO} first differ where",
    "part by part: waits": f"compared part by part, the {TWO} first differ at a computation",
    "…[N bytes]…": r"…\[\d+ bytes\]…",
    "…[+N bytes]": r"…\[\+\d+ bytes\]",
    "[cut: …": r"…\[cut: ",
    "(not shown: … 65536 steps": "not shown: writing it out takes",
    "…[not reached]": r"…\[not reached\]",
    "‹private …›": "‹private ",
}


def measure(a_row):
    error = a_row["error"]
    message = plain(str(error.get("message") or ""))
    check = plain(a_row.get("check") or "")
    sides = [plain(s or "") for s in sides_of(error)]
    # The truth: the two sides as a build that cuts nothing tells them; failing that, as a hole at the place shows them; each only if what the
    # report has of the sides stands in them. Failing both, the report's own sides, if nothing is cut from them.
    truth, texts, sizes, heard = None, None, None, {}
    for name, key in (("the uncapped build", "uncapped"), ("the hole", "whole")):
        got = a_row.get(key)
        if got is None:
            continue
        both = [plain(got[k]) if got.get(k) else None for k in ("expected", "found")]
        raw = [size(got[k]) if got.get(k) else None for k in ("expected", "found")]
        operators = operators_in(*sides, *(t or "" for t in both))
        heard[key] = got.get("why_not") or (
            "one side only" if None in both
            else "cut" if any(MARK.search(t) for t in both)
            else "agrees to the letter" if all(p in t for s, t in zip(sides, both, strict=True) for _, p in pieces(s))
            else "agrees" if all(stands_in(s, Words(t, operators), operators) for s, t in zip(sides, both, strict=True))
            else "differs"
        )  # fmt: skip
        if heard[key].startswith("agrees") and not truth:
            truth, texts, sizes = name, both, raw
    if not truth and all(sides) and not any(MARK.search(s) for s in sides):
        truth, texts, sizes = "the report itself", sides, a_row["told"]
    found = {
        "message_bytes": size(message), "check_bytes": size(check), "check_lines": check.count("\n") + 1 if check else 0,
        "told": a_row["told"], "floor": a_row["floor"], "truth": truth, "heard": heard,
        "whole": sizes,
        "said": sorted(k for k, words in SAID.items() if re.search(words, pb.squeezed(check or message))),
        "middles": [int(n) for n in MIDDLE.findall(check or message)],
        "slips_words": by_the_slips_words(check or message, a_row["pair"]),
        "related": sorted({str(x.get("kind")) for x in error.get("related") or []}),
    }  # fmt: skip
    told_whole = [
        (one.text, other.text)
        for clause, _, one, other in told_together(
            plain((a_row.get("uncapped") or {}).get("message") or "")
        )
        if clause == "sentence"
    ]
    # (of the print that the sentence quotes, where the uncapped build's message has it)
    texts_here = (
        told_whole[0]
        if told_whole and not MARK.search("".join(told_whole[0]))
        else texts
    )
    if texts_here:
        words = [Words(t, operators_in(*texts_here)) for t in texts_here]
        if words[0].line != words[1].line and all(w.all for w in words):
            places = difference(*words)
            # (in bytes of the truth's own text)
            found["first_at"] = [
                size(t[: w.all[first[0]][1]])
                for t, w, (first, _) in zip(texts_here, words, places, strict=True)
            ]
            found["differing"] = [
                size(t[w.all[a][1] : w.all[b - 1][2]]) if a < b else 0
                for t, w, (_, (a, b)) in zip(texts_here, words, places, strict=True)
            ]
    whole_message = plain((a_row.get("uncapped") or {}).get("message") or "")
    # what antt's own matcher of two printed texts finds where it reads the sides whole: the two parts, uncut, in bytes
    theirs = [
        (one, other)
        for clause, shape, one, other in told_together(whole_message)
        if (clause, shape) == ("as printed", "pair")
    ]
    found["matcher_on_the_whole"] = (
        [size(q.text) for q in theirs[0]] if theirs else None
    )
    # the two sides as the SENTENCE quotes them, whole, in bytes: another print than the report's data has, where a call stands for an eliminator
    raw_message = (a_row.get("uncapped") or {}).get("message") or ""
    sentence = [
        (one, other)
        for clause, _, one, other in told_together(raw_message)
        if clause == "sentence"
    ]
    found["sentence_whole"] = (
        [size(q.text) for q in sentence[0]]
        if sentence and not MARK.search(sentence[0][0].text + sentence[0][1].text)
        else None
    )
    for name, text in (("check", check), ("json", message)):
        if text:
            places = verdicts(text, sides, texts, whole_message)
            found[name] = {
                "places": places,
                **dict(zip(("class", "reach"), classed(places, texts), strict=True)),
            }
        else:
            found[name] = None
    return found


BANDS = (
    (184, "to 184"),
    (1224, "185 to 1,224"),
    (4096, "1,225 to 4,096"),
    (16384, "4,097 to 16,384"),
    (1 << 62, "over 16,384"),
)


def larger_side(r):
    """The bytes of a refusal's larger side: as the uncapped build's sentence quotes it; failing that, as its report's data has it; failing that, what the
    refusal tells (of a side that its printer cut, only that it has over 4,096)."""
    m = r.get("measure") or {}
    return max(
        m.get("sentence_whole")
        or m.get("whole")
        or r["told"] + [4097] * any(r["floor"])
    )


def band(r):
    return next(name for most, name in BANDS if larger_side(r) <= most)


def middle(values):
    values = [v for v in values if v is not None]
    return int(statistics.median(values)) if values else "-"


def grid(title, rows, down, across, columns=None, cell=len):
    """A table: one line for each value of 'down', one column for each of 'across'; a cell is cell(its rows), by default how many."""
    cells = collections.defaultdict(list)
    for r in rows:
        cells[down(r), across(r)].append(r)
    columns = columns or sorted({c for _, c in cells}, key=str)
    order = (
        [b for _, b in BANDS]
        + ["to 40", "41 to 160", "161 to 1,224", "over 1,224"]
        + list(CLASSES)
    )
    lines = sorted(
        {d for d, _ in cells},
        key=lambda d: (order.index(d), "") if d in order else (99, str(d)),
    )
    wide = max([len(str(d)) for d in lines] + [len(title)])
    out = [
        title.ljust(wide)
        + "".join(str(c).rjust(max(9, len(str(c)) + 2)) for c in columns)
        + "      all"
    ]
    for d in lines:
        got = [cells.get((d, c), []) for c in columns]
        out.append(
            str(d).ljust(wide) + "".join(str(cell(g)).rjust(max(9, len(str(c)) + 2)) for g, c in zip(got, columns, strict=True))
            + str(cell([r for g in got for r in g])).rjust(9)
        )  # fmt: skip
    got = [[r for d in lines for r in cells.get((d, c), [])] for c in columns]
    out.append(
        "all".ljust(wide) + "".join(str(cell(g)).rjust(max(9, len(str(c)) + 2)) for g, c in zip(got, columns, strict=True))
        + str(cell([r for g in got for r in g])).rjust(9)
    )  # fmt: skip
    return "\n".join(out) + "\n\n"


def told_band(r):
    """A slip's row by what came of it: for a refusal that tells two sides, the larger side's bytes as the refusal tells them."""
    if not r.get("kin"):
        return "no two sides"
    return next(
        name
        for most, name in BANDS
        if (5000 if any(r["floor"]) else max(r["told"])) <= most
    )


def decile(values):
    return sorted(values)[(9 * len(values)) // 10] if values else 0


def seconds(groups):
    """Lines on how long 'antt report' took: for each group (its name, then one list of seconds for each run). Of two runs, whose lists must hold the
    same slips in the same order, also the mean of the second's seconds less the first's, with its standard error."""
    out = []
    for name, *runs in groups:
        if runs[0]:
            told = "; ".join(
                f"median {statistics.median(v):.2f}, ninth decile {decile(v):.2f}, sum {sum(v):.0f}"
                for v in runs
            )
            if len(runs) == 2 and len(runs[0]) > 1:
                more = [b - a for a, b in zip(*runs, strict=True)]
                error = statistics.stdev(more) / len(more) ** 0.5
                told += f"; in the second run a slip takes {statistics.mean(more):+.4f} s more (standard error {error:.4f} s)"
            out.append(f"{name.ljust(18)}{str(len(runs[0])).rjust(7)} slips: {told}\n")
    return "".join(out) + "\n"


def table(rows):
    planted_ones = sum(
        r["outcome"] not in ("the file has changed", "this tool failed") for r in rows
    )
    out = [
        f"long-mismatches, version {VERSION}: {planted_ones} slips planted, each alone in its file (README.md beside the tool says what each class means)\n\n"
    ]
    out.append(
        grid(
            "WHAT CAME OF THE SLIPS",
            rows,
            lambda r: r.get("kind", '(a whole file: see "why" in rows.jsonl)'),
            lambda r: r["outcome"],
        )
    )
    refused = [r for r in rows if r["outcome"] == "refused"]
    kinds = [
        k
        for k, _ in collections.Counter(r["error_kind"] for r in refused).most_common(7)
    ]
    out.append(
        grid("THE FIRST ERROR's KIND", refused, lambda r: r["kind"], lambda r: r["error_kind"] if r["error_kind"] in kinds else "other", kinds + ["other"])
    )  # fmt: skip
    kin = [r for r in refused if r.get("kin")]
    names = [b for _, b in BANDS]
    out.append(
        "Of the refusals that tell two sides (a type mismatch and its kin), by the larger side's bytes as the refusal tells them:\n"
    )
    out.append(
        grid(
            "ALL SUCH REFUSALS",
            kin,
            lambda r: r["kind"] + ", " + r["where"],
            told_band,
            names,
        )
    )
    out.append(grid("BY PROJECT", kin, lambda r: r["project"], told_band, names))
    timed = [r for r in rows if r.get("seconds") is not None]
    if timed:
        out.append(
            "SECONDS OF 'antt report', one call for each slip, wall clock beside whatever else ran:\n"
        )
        out.append(
            seconds(
                [
                    (b, [r["seconds"] for r in timed if told_band(r) == b])
                    for b in ["no two sides"] + names
                ]
                + [("all", [r["seconds"] for r in timed])]
            )
        )
    kept = [r for r in kin if r.get("measure")]
    out.append(
        f"KEPT WHOLE, with antt check's lines and the two sides written out: {len(kept)} (every long one, and a sample of the others)\n\n"
    )
    if not kept:
        return "".join(out)
    out.append(
        grid(
            "THE TRUTH IS TAKEN FROM",
            kept,
            band,
            lambda r: r["measure"]["truth"] or "no truth",
        )
    )
    for key, name in (
        ("uncapped", "DOES THE UNCAPPED BUILD AGREE"),
        ("whole", "DOES THE HOLE AGREE"),
    ):
        if any(key in r["measure"]["heard"] for r in kept):
            out.append(
                grid(
                    name,
                    kept,
                    band,
                    lambda r, key=key: r["measure"]["heard"].get(key, "not asked")[:28],
                )
            )
    out.append(
        "From here on a side's length is that of the side written out whole, where that is known.\n"
    )
    klass = lambda r: (r["measure"]["check"] or r["measure"]["json"])["class"]
    reach = lambda g: middle(
        (r["measure"]["check"] or r["measure"]["json"])["reach"] for r in g
    )
    out.append(grid("DOES IT SHOW THE DIFFERENCE", kept, band, klass, list(CLASSES)))
    out.append(
        grid("BYTES TO REACH IT (median)", kept, band, klass, list(CLASSES[:3]), reach)
    )
    out.append(
        grid(
            "THE MESSAGE's BYTES (median)",
            kept,
            band,
            klass,
            list(CLASSES),
            lambda g: middle(r["measure"]["check_bytes"] for r in g),
        )
    )
    out.append(
        "Many readers cut each line of a check's output, at 240 characters at the median (docs/elaborator/s7-report-and-formatter.md). Is the place within that?\n"
    )
    columns = lambda r: [
        v["column"]
        for v in (r["measure"]["check"] or r["measure"]["json"])["places"]
        if v["serves"]
    ]
    out.append(
        grid(
            "WITH EACH LINE CUT AT 240", kept, band,
            lambda r: "not shown at all" if not columns(r) else "still shown" if min(columns(r)) <= 240 else "lost",
            ["still shown", "lost", "not shown at all"],
        )
    )  # fmt: skip
    long = [r for r in kept if larger_side(r) > 1224]
    out.append(
        f"LONG ONES (a side over 1,224 bytes): {len(long)}, from {len({(r['file'], r['definition']) for r in long})} definitions of "
        f"{len({r['file'] for r in long})} files; over 4,096 bytes: {sum(larger_side(r) > 4096 for r in long)}, from "
        f"{len({(r['file'], r['definition']) for r in long if larger_side(r) > 4096})} definitions\n\n"
    )
    out.append(
        grid(
            "LONG ONES, BY KIND OF SLIP",
            long,
            lambda r: r["kind"] + ", " + r["where"],
            klass,
            list(CLASSES),
        )
    )
    out.append(
        grid(
            "LONG ONES, BY PROJECT", long, lambda r: r["project"], klass, list(CLASSES)
        )
    )
    out.append(
        grid(
            "LONG ONES, BY WHAT THE SENTENCE TELLS",
            long,
            lambda r: r.get("form") or "expected and found",
            klass,
            list(CLASSES),
        )
    )
    pointing = [
        (r, [v for v in (r["measure"]["check"] or r["measure"]["json"])["places"] if v["serves"] and (v["clause"], v["shape"]) == ("as printed", "pair")])
        for r in long
        if klass(r) == "POINTED"
    ]  # fmt: skip
    if any(
        v.get("in_the_sentences_print") is not None for _, vs in pointing for v in vs
    ):
        out.append(
            "A message's sentence can print a call where the report's data, which the clause \"as printed\" reads, has an eliminator. Over whose first difference does the pair stand?\n"
        )
        out.append(
            grid(
                "LONG AND POINTED: THE PAIR STANDS IN", pointing, lambda p: band(p[0]),
                lambda p: "the sentence's print" if any(v.get("in_the_sentences_print") for v in p[1])
                else "not known" if all(v.get("in_the_sentences_print") is None for v in p[1]) else "the report's alone",
                ["the sentence's print", "the report's alone", "not known"],
            )
        )  # fmt: skip
    known = [r for r in long if r["measure"].get("differing")]
    stretch = lambda r: next(
        n
        for most, n in (
            (40, "to 40"),
            (160, "41 to 160"),
            (1224, "161 to 1,224"),
            (1 << 62, "over 1,224"),
        )
        if max(r["measure"]["differing"]) <= most
    )
    out.append(
        "From the first token that differs to the last, on the side where that is longer, in bytes:\n"
    )
    out.append(
        grid("LONG ONES, BY HOW MUCH DIFFERS", known, stretch, klass, list(CLASSES))
    )
    all_shown = lambda r: any(
        v["all"] for v in (r["measure"]["check"] or r["measure"]["json"])["places"]
    )
    out.append(
        grid(
            "… AND IS ALL OF THAT SHOWN SOMEWHERE",
            known,
            stretch,
            lambda r: "all of it" if all_shown(r) else "not all",
        )
    )
    if any(r.get("uncapped") for r in long):
        halves = lambda r: (
            "no pair" if not r["measure"]["matcher_on_the_whole"]
            else next(n for most, n in ((40, "to 40"), (160, "41 to 160"), (1224, "161 to 1,224"), (1 << 62, "over 1,224")) if max(r["measure"]["matcher_on_the_whole"]) <= most)
        )  # fmt: skip
        out.append(
            "What antt's own matcher of two printed texts tells in the uncapped build, where it reads the sides whole: the larger of its two parts, in bytes:\n"
        )
        out.append(
            grid(
                "LONG ONES: THE MATCHER ON THE WHOLE SIDES",
                long,
                klass,
                halves,
                ["to 40", "41 to 160", "161 to 1,224", "over 1,224", "no pair"],
            )
        )
    places = [
        {**v, "band": band(r)} for r in kept for v in (r["measure"]["check"] or r["measure"]["json"])["places"]
    ]  # fmt: skip
    word = {True: "shows it", False: "does not", None: "not known"}
    out.append(
        "Each place of a message that quotes both sides, by itself (cut: a mark stands in what it quotes):\n"
    )
    out.append(
        grid("PLACE BY PLACE, ALL", places, lambda v: f"{v['clause'] or 'no clause'}, {v['shape']}", lambda v: ("cut, " if v["cut"] else "whole, ") + word[v["serves"]])
    )  # fmt: skip
    out.append(
        grid(
            "PLACE BY PLACE, LONG", [v for v in places if v["band"] in names[2:]], lambda v: f"{v['clause'] or 'no clause'}, {v['shape']}",
            lambda v: ("cut, " if v["cut"] else "whole, ") + word[v["serves"]],
        )
    )  # fmt: skip
    said = collections.defaultdict(collections.Counter)
    for r in kept:
        for s in r["measure"]["said"]:
            said[s][band(r)] += 1
    sizes = collections.Counter(band(r) for r in kept)
    wide = max(len(s) for s in SAID)
    out.append(
        "WHAT THE MESSAGE HOLDS".ljust(wide)
        + "".join(n.rjust(18) for n in names)
        + "\n"
    )
    out.append(
        "(rows)".ljust(wide) + "".join(str(sizes[n]).rjust(18) for n in names) + "\n"
    )
    for s in SAID:
        out.append(
            s.ljust(wide) + "".join(str(said[s][n]).rjust(18) for n in names) + "\n"
        )
    out.append("\n")
    out.append(
        grid("THE SLIP's OWN WORDS IN A QUOTED PAIR", kept, lambda r: r["kind"], lambda r: f"{klass(r)}/{'yes' if r['measure']['slips_words'] else 'no'}")
    )  # fmt: skip
    return "".join(out)


def corpus(rows, most):
    """Of the rows that are kept whole, at most 'most' of one kind, place and length in one definition, by their names, so that no one definition outweighs the rest."""
    groups = collections.defaultdict(list)
    for r in sorted((r for r in rows if r.get("measure")), key=lambda r: r["id"]):
        groups[r["file"], r["definition"], r["kind"], r["where"], band(r)].append(r)
    return [r for _, group in sorted(groups.items()) for r in group[:most]]


SLIP = (
    "tool", "id", "seed", "project", "file", "source", "definition", "kind", "where", "edits", "was", "now", "pair", "like_typed", "line",
    "column", "byte",
)  # fmt: skip


def listed(rows):
    """A run's slips as a list that 'again' takes: each slip, whether its refusal was kept whole, and the truth that was had for it."""
    return [
        {
            **{k: r[k] for k in SLIP},
            "kept": bool(r.get("measure")),
            **{k: r[k] for k in ("uncapped", "whole") if r.get(k)},
        }
        for r in rows
        if r.get("edits")
    ]


def compare(before, after):
    a = {r["id"]: r for r in before if r.get("measure")}
    b = {r["id"]: r for r in after if r.get("measure")}
    both = sorted(set(a) & set(b))
    klass = lambda r: (r["measure"]["check"] or r["measure"]["json"])["class"]
    out = [f"{len(a)} and {len(b)} refusals kept whole; {len(both)} slips in both\n\n"]
    versions = [
        sorted({r["tool"] for r in rows if r.get("tool")}) for rows in (before, after)
    ]
    if versions[0] != versions[1]:
        out.append(
            f"THE TWO RUNS ARE OF TWO VERSIONS OF THIS TOOL, {versions[0]} and {versions[1]}: they may differ though antt is the same\n\n"
        )
    pairs = [{"a": a[k], "b": b[k]} for k in both]
    for name, some in (
        ("ALL", pairs),
        (
            "LONG (a side over 1,224 bytes)",
            [p for p in pairs if larger_side(p["a"]) > 1224],
        ),
    ):
        out.append(
            grid(
                f"{name}: lines, the first run; columns, the second",
                some,
                lambda p: klass(p["a"]),
                lambda p: klass(p["b"]),
                list(CLASSES),
            )
        )
    for name, key in (("the message's bytes", "check_bytes"),):
        out.append(
            f"{name}, median: {middle(a[k]['measure'][key] for k in both)} before, {middle(b[k]['measure'][key] for k in both)} after\n"
        )
    reach = lambda r: (r["measure"]["check"] or r["measure"]["json"])["reach"]
    out.append(
        f"bytes to reach the difference, median where both show it: {middle(reach(a[k]) for k in both if reach(a[k]) and reach(b[k]))} before, {middle(reach(b[k]) for k in both if reach(a[k]) and reach(b[k]))} after\n\n"
    )
    every = {r["id"]: r for r in before if r.get("id")}
    again = {r["id"]: r for r in after if r.get("id") and r["id"] in every}
    word = lambda r: (r["outcome"], r.get("error_kind"), r.get("declaration"))
    out.append(
        f"of {len(again)} slips in both runs, {sum(word(every[k]) != word(r) for k, r in again.items())} came to another outcome, kind of error or declaration\n\n"
    )
    timed = [
        k
        for k, r in again.items()
        if r.get("seconds") is not None and every[k].get("seconds") is not None
    ]
    if timed:
        out.append(
            "SECONDS OF 'antt report', before; after (by the refusal's length before):\n"
        )
        groups = [
            (b, [k for k in timed if told_band(every[k]) == b])
            for b in ["no two sides"] + [n for _, n in BANDS]
        ] + [("all", timed)]
        out.append(
            seconds(
                [
                    (
                        b,
                        [every[k]["seconds"] for k in ks],
                        [again[k]["seconds"] for k in ks],
                    )
                    for b, ks in groups
                ]
            )
        )
    return "".join(out)


# This tool's own cases, which need no antt.

CASE = """use lib.A.{ℕ, ◌+◌, ◌$◌, ◌∙◌, left, right, both}

data Colors : Type 0 where
  red green : Colors
  mix : Colors → Colors → Colors

record Pair : Type 0 where
  one : ℕ
  two : ℕ

add3 : (a b : ℕ) (c : ℕ) → ℕ
add3 a b c = a + b + c

twice : (p : Pair) (m n : ℕ) → Same (add3 m n 2) (add3 n m (p.one))
unfolding add3 both
twice p m n = start m $ step red (p.0) $ step green n $ done

uses : ℕ
uses = add3 1 2 3

up : ℕ → ℕ
up n = n

down : ℕ → ℕ
down n = n

goes : ℕ
goes = up 4
"""


def cases():
    failed = []

    def expect(what, got, wanted):
        if got != wanted:
            failed.append(f"{what}: got {got!r}, wanted {wanted!r}")

    ops = operator_parts([CASE, "if◌then◌else◌ max_len ◌≡◌"])
    expect("operators", sorted(ops), ["$", "+", "else", "if", "then", "∙", "≡"])
    index = Index()
    index.add(CASE)
    expect("a shape", index.shapes["add3"], {(3, "ℕ")})
    expect("the arguments' types", index.types["twice"], [["Pair", "ℕ", "ℕ"]])
    expect("fellow constructors", index.fellows["constructor", "red"], {"green"})
    expect("fellow fields", index.fellows["field", "one"], {"two"})
    for lines in (
        "use a.B.{x, C.{y as z}, D.w}\nunfoldable pub use (a.E t).{v}\nuse (a.F t) as G\nuse a.H.*\nuse a.I\n",
        "from a.B use\n    x, C.y as z, D.w\nunfoldable pub from a.E t use v\nuse a.F t as G\nfrom a.H use *\nuse a.I\n",
    ):
        expect(
            "what the lines bring: " + lines,
            in_scope(pb.Text(lines + "from : T\n")),
            {"x": "x", "z": "y", "w": "w", "v": "v"},
        )
    for word in ("module", "mod"):
        inner = Index()
        inner.add(word + " _ (x : A) where\n  data T : Type 0 where\n    a b : T\n")
        expect(f"a {word} _ block is read", inner.fellows["constructor", "a"], {"b"})
    maker = Maker(CASE, index, ops)
    expect(
        "the definitions",
        [d.name for d in maker.definitions],
        ["add3", "twice", "uses", "up", "down", "goes"],
    )
    found = maker.of(maker.definitions[1])
    short = lambda key: sorted({(s.was, s.now) for s in found[key]})
    line_of = lambda text, begins: next(
        x for x in text.split("\n") if x.startswith(begins)
    )
    expect("swaps of one type in the statement", sorted({(s.was, s.now) for s in found["swap", "statement"] if s.like_typed}), sorted([("m … 2", "2 … m"), ("m … n", "n … m"), ("n … (p.one)", "(p.one) … n"), ("n … 2", "2 … n"), ("n … m", "m … n"), ("m … (p.one)", "(p.one) … m")]))  # fmt: skip
    expect(
        "neighbors, where the head is not known",
        [(s.was, s.like_typed) for s in found["swap", "statement"] if not s.like_typed],
        [("(add3 m n 2) … (add3 n m (p.one))", False)],
    )
    expect("numerals", short(("numeral", "statement")), [("2", "1"), ("2", "3")])
    expect(
        "constructors",
        short(("constructor", "proof")),
        [("green", "red"), ("red", "green")],
    )
    expect("fields", short(("field", "proof")), [("p.0", "p.1")])
    expect("named fields", short(("field", "statement")), [("p.one", "p.two")])
    expect(
        "steps dropped",
        short(("step-dropped", "proof")),
        [("start m", ""), ("step green n", ""), ("step red (p.0)", "")],
    )
    expect("variables", ("m", "n") in short(("variable", "proof")), True)
    expect(
        "an argument dropped",
        ("(p.one)", "") in short(("argument-dropped", "statement")),
        True,
    )
    expect(
        "an argument doubled",
        ("2", "2 2") in short(("argument-doubled", "statement")),
        True,
    )
    expect(
        "refl for a right-hand side",
        short(("refl", "proof")),
        [("start m $ step red (p.0) $ step green n $ done", "refl")],
    )
    expect(
        "a sibling: another definition in scope of the same shape",
        sorted(
            {(s.was, s.now) for s in maker.of(maker.definitions[5])["sibling", "proof"]}
        ),
        [("up", "down")],
    )
    expect(
        "the line",
        short(("unfolding-dropped", "line")),
        [("add3", ""), ("both", ""), ("unfolding add3 both", "")],
    )
    dropped = next(s for s in found["step-dropped", "proof"] if s.was == "step green n")
    expect(
        "a step dropped",
        line_of(planted(CASE, dropped)[0], "twice p"),
        "twice p m n = start m $ step red (p.0) $ done",
    )
    doubled = next(s for s in found["step-doubled", "proof"] if s.was == "step green n")
    expect(
        "a step doubled",
        line_of(planted(CASE, doubled)[0], "twice p"),
        "twice p m n = start m $ step red (p.0) $ step green n $ step green n $ done",
    )
    gains = maker.of(maker.definitions[0])["signature-gains", "statement"]
    expect("a signature gains", [[line_of(planted(CASE, s)[0], "add3 :"), line_of(planted(CASE, s)[0], "add3 a")] for s in gains], [
        ["add3 : (a b : ℕ) (lm· : ℕ) (c : ℕ) → ℕ", "add3 a b _ c = a + b + c"],
        ["add3 : (a b : ℕ) (c : ℕ) (lm· : ℕ) → ℕ", "add3 a b c _ = a + b + c"],
    ])  # fmt: skip
    one = chosen(found, 1, "p", 2, dict.fromkeys(KINDS, (1, 1)))
    expect(
        "the same seed, the same slips",
        one,
        chosen(maker.of(maker.definitions[1]), 1, "p", 2, dict.fromkeys(KINDS, (1, 1))),
    )
    expect(
        "at most two of a kind and place",
        max(collections.Counter((s.kind, s.where) for s in one).values()),
        2,
    )
    expect(
        "no slip twice",
        len(chosen(found, 1, "p", 2, dict.fromkeys(KINDS, (1, 1)), set(one)))
        + len(one),
        len(
            set(chosen(found, 1, "p", 2, dict.fromkeys(KINDS, (1, 1)), set(one)))
            | set(one)
        ),
    )

    every = dict.fromkeys(KINDS, (1, 1))
    swaps = lambda *a: [
        s for s in chosen(found, *a) if (s.kind, s.where) == ("swap", "statement")
    ]
    expect(
        "those that look alike by the signatures go first",
        [s.like_typed for s in swaps(1, "p", 7, every)],
        [True] * 6 + [False],
    )
    expect(
        "another seed, another choice",
        len({tuple(swaps(seed, "p", 2, every)) for seed in range(8)}) > 1,
        True,
    )
    expect(
        "only the kinds that are wanted",
        {s.kind for s in chosen(found, 1, "p", 2, {"swap": (1, 1)})},
        {"swap"},
    )
    expect("three times as many of a kind", len(swaps(1, "p", 2, {"swap": (3, 1)})), 6)
    in_some = [
        bool(chosen(found, seed, "p", 1, {"swap": (1, 4)})) for seed in range(40)
    ]
    expect("a kind in one definition of four, by the seed", 2 < sum(in_some) < 20, True)
    expect(
        "and all the same where more are asked for",
        bool(chosen(found, in_some.index(False), "p", 1, {"swap": (1, 4)}, {one[0]})),
        True,
    )

    expect("a told size", told_size("ab…[100 bytes]…cd"), (104, False))
    expect(
        "a floor",
        told_size("ab…[cut: the text would exceed the display's cap]")[1],
        True,
    )
    tick = "\x60"
    say = lambda s: s.replace("'", tick)
    long = " ".join(f"(w{n} x)" for n in range(400))
    e, f = f"P {long} (q 7) z", f"P {long} (q 8) z"
    we, wf = Words(e, set()), Words(f, set())
    expect(
        "the first difference",
        [
            w.all[first[0]][0]
            for w, (first, _) in zip((we, wf), difference(we, wf), strict=True)
        ],
        ["7", "8"],
    )
    cut = lambda s: s[:900] + f"…[{len(s) - 1200} bytes]…" + s[-300:]
    cut_away = lambda s: s[:900] + f"…[{len(s) - 902} bytes]…" + s[-2:]
    pointed = say(
        f"as printed, the two types differ only where one has '7' (expected), right after '(q', and the other has '8' (found): expected type '{cut_away(e)}', but this has type '{cut_away(f)}'"
    )
    word = lambda message, whole=(e, f), other=None: classed(
        verdicts(message, (None, None), whole, other), whole
    )
    expect(
        "pointed", word(pointed), ("POINTED", size(pointed.split(" (found)")[0]) - 1)
    )
    expect(
        "in view",
        word(say(f"expected type '{cut(e)}', but this has type '{cut(f)}'"))[0],
        "IN VIEW",
    )
    away = say(f"expected type '{cut_away(e)}', but this has type '{cut_away(f)}'")
    expect("cut away", word(away), ("CUT AWAY", None))
    expect("a half that is cut at the place", word(say("as printed, the two types first differ where one has '(w399 x) (q…[9 bytes]…z' (expected) and the other has '(w399 x) (q 8) z' (found): ") + away)[0], "CUT AWAY")  # fmt: skip
    computed = say(
        "computed as far as they go, the two types differ only where one has 'a' (expected) and the other has 'b' (found): "
    )
    expect("a computed pair", word(computed + away)[0], "COMPUTED PAIR")
    sides_cut = say(
        "computed as far as they go, the two types are 'k a b c d…[50 bytes]…w x y z' (expected) and 'k a b c d…[51 bytes]…w x y z' (found): "
    )
    expect(
        "computed sides that are cut, and nothing to hold them to",
        word(sides_cut + away)[0],
        "CUT AWAY",
    )
    expect(
        "that place is not known",
        verdicts(sides_cut + away, (None, None), (e, f))[0]["serves"],
        None,
    )
    mid = "m " * 24
    told_whole = say(
        f"computed as far as they go, the two types are 'k a b c d {mid}p w x y z' (expected) and 'k a b c d {mid}qq w x y z' (found): "
    )
    expect(
        "held to the uncapped message, the cut falls on the difference",
        verdicts(sides_cut + away, (None, None), (e, f), told_whole)[0]["serves"],
        False,
    )
    told_early = say(
        f"computed as far as they go, the two types are 'k a b c d {mid}p w x y z' (expected) and 'k a c b d' (found): "
    )
    expect(
        "a text that does not stand in the uncapped one is not held to it",
        verdicts(sides_cut + away, (None, None), (e, f), told_early)[0]["serves"],
        None,
    )
    expect(
        "values: found and required",
        word(
            say(
                "as printed, the two values differ only where one has '8' (found) and the other has '7' (required): x"
            )
        )[0],
        "POINTED",
    )
    t_long = "T " + "a " * 700 + "z"
    recurs = (f"{t_long} ≡ 1", f"{t_long} ≡ {t_long}")
    expect(
        "a head that stands again under the mark shows nothing there",
        word(
            say(
                f"expected type '{recurs[0]}', but this has type '{cut_away(recurs[1])}'"
            ),
            recurs,
        )[0],
        "CUT AWAY",
    )
    folded = (f"shadow {long} (q 7) z", f"shadow {long} (q 8) z")
    expect(
        "a sentence in another print than the report's data is held to the uncapped message's sentence",
        word(
            say(
                f"expected type '{cut(folded[0])}', but this has type '{cut(folded[1])}'"
            ),
            (e, f),
            say(f"expected type '{folded[0]}', but this has type '{folded[1]}'"),
        )[0],
        "IN VIEW",
    )
    expect(
        "and is not known where there is none",
        word(
            say(
                f"expected type '{cut(folded[0])}', but this has type '{cut(folded[1])}'"
            ),
            (e, f),
        )[0],
        "NOT KNOWN",
    )
    only_a_path = (f"P {long} (lib.A.q 7) z", f"P {long} (lib.B.q 7) z")
    expect(
        "alike by their words, though the sentence is cut",
        word(
            say(
                f"expected type '{cut_away(only_a_path[0])}', but this has type '{cut_away(only_a_path[1])}'"
            ),
            only_a_path,
        )[0],
        "ALIKE",
    )
    waited = lambda a, b: say(
        f"'{a}' ≟ '{b}': does not hold (this comparison, made at this position, had to wait for a metavariable)"
    )
    expect(
        "a comparison that had to wait: its two sides",
        sides_of({"message": waited("f a", "f b")}),
        ["f a", "f b"],
    )
    expect(
        "the report's own sides go first",
        sides_of(
            {
                "expected": {"glued": "E"},
                "actual": {"glued": "F"},
                "message": waited("f a", "f b"),
            }
        ),
        ["E", "F"],
    )
    expect("no two sides", sides_of({"message": "no such field"}), [None, None])
    expect(
        "one side of the report, and no sentence",
        sides_of({"expected": {"glued": "E"}, "message": "no such field"}),
        ["E", None],
    )
    expect(
        "one side of the report, and a sentence",
        sides_of({"expected": {"glued": "E"}, "message": waited("f a", "f b")}),
        ["f a", "f b"],
    )
    expect(
        "the sign inside a quoted term makes no sentence",
        [q.role for q in quoted_in(say("'a ≟ b' is no type, and neither is 'c'"))],
        [None, None],
    )
    expect(
        "a clause's parts are no sides",
        sides_of(
            {
                "message": say(
                    "as printed, the two sides differ only where one has '7' (left) and the other has '8' (right): "
                )
                + waited("f 7", "f 8")
            }
        ),
        ["f 7", "f 8"],
    )
    expect("its sides in view", word(waited(cut(e), cut(f)))[0], "IN VIEW")
    expect("its sides cut away", word(waited(cut_away(e), cut_away(f)))[0], "CUT AWAY")
    expect(
        "its pair, in lines",
        word(
            say(
                "as printed, the two sides differ only where one has '7' (left), right after 'q',\n  and the other has '8' (right)\n  "
            )
            + waited(cut_away(e), cut_away(f)).replace(" ≟", "\n  ≟")
        )[0],
        "POINTED",
    )
    expect(
        "nothing",
        word(
            "what the two types compute to is not shown, because one could not be computed (…)"
        )[0],
        "NOTHING",
    )
    expect("not known", word(away, None)[0], "NOT KNOWN")
    expect(
        "a sentence that quotes both sides whole is not held to another build's print of them",
        word(
            say("expected type 'Lfts n', but this has type 'List N'"),
            ("elim n x", "elim n x y"),
            say("expected type 'elim n x', but this has type 'elim n x y'"),
        )[0],
        "IN VIEW",
    )
    expect(
        "two whole sides that have the same words are alike, whatever another build prints, or none",
        [
            word(say("expected type 'F {0} n', but this has type 'F {1} n'"), truth)[0]
            for truth in (None, ("elim n x", "elim n x y"))
        ],
        ["ALIKE", "ALIKE"],
    )
    early = (f"P (q 7) {long} z", f"P (q 8) {long} z")
    parted = say(
        f"expected type '{cut(early[0])}', but this has type '{cut(early[1])}'"
    )
    expect(
        "with no truth, two heads that part show the place",
        word(parted, None)[0],
        "IN VIEW",
    )
    its = verdicts(parted, (None, None), None)[0]
    expect(
        "the place where the heads differ",
        (its["by_the_heads"], its["reach"], its["column"], its["all"]),
        (
            True,
            size(parted[: parted.index("(q 8") + 4]),
            parted.index("(q 8") + 4,
            None,
        ),
    )
    in_lines = parted.replace(", but this", "\n  but this")
    expect(
        "the column is counted from the line's start",
        verdicts(in_lines, (None, None), None)[0]["column"],
        in_lines.index("(q 8") + 4 - in_lines.index("\n") - 1,
    )
    expect(
        "with a truth the heads are not asked",
        verdicts(parted, (None, None), early)[0]["by_the_heads"],
        False,
    )
    expect(
        "heads that are alike as far as both are shown tell nothing",
        parting_of_the_heads("f a b…[9 bytes]…z", "f a b c…[9 bytes]…z", set()),
        None,
    )
    expect(
        "a side that shows no head tells nothing",
        parting_of_the_heads("…[9 bytes]…q z y x", "f a b", set()),
        None,
    )
    expect(
        "a string that a cut has opened is compared no further",
        parting_of_the_heads('f w "a b…[99 bytes]…z', 'f w "a b c" y', set()),
        None,
    )
    expect(
        "the parts of a pair have no heads: with no truth a cut pair is not known",
        word(
            say(
                "as printed, the two types first differ where one has 'a b c…[9 bytes]…h' (expected) and the other has 'x y z…[9 bytes]…t' (found): x"
            ),
            None,
        )[0],
        "NOT KNOWN",
    )
    expect(
        "a truth that says that the sides are alike is not overruled by the heads",
        verdicts(
            say(
                "expected type 'P 7 x…[9 bytes]…z', but this has type 'P 8 x…[9 bytes]…z'"
            ),
            (None, None),
            ("T u", "T u"),
        )[0]["serves"],
        False,
    )
    expect(
        "a side of which nothing is shown",
        word(
            say(
                "expected type '(not shown: writing it out takes more than 65536 steps. antt prints …)', but this has type 'P a'"
            ),
            None,
        )[0],
        "NOTHING",
    )
    expect(
        "alike",
        word(
            say(
                "as printed, the two types are identical: expected type 'P a', but this has type 'P a'"
            ),
            ("P a", "P a"),
        )[0],
        "ALIKE",
    )
    expect(
        "in lines too",
        word(
            pointed.replace(", and the other", "\n  and the other").replace(
                ": expected", "\n  expected"
            )
        )[0],
        "POINTED",
    )
    first_place = verdicts(
        pointed.replace(": expected", "\n  expected"), (None, None), (e, f)
    )[0]
    expect("all that differs is shown there", first_place["all"], True)
    plain_print = (e.replace("P ", "elim P "), f.replace("P ", "elim R "))
    raw_pair = (
        say(
            "as printed, the two types first differ where one has 'P' (expected) and the other has 'R' (found): "
        )
        + away
    )
    its = verdicts(
        raw_pair,
        (None, None),
        plain_print,
        say(f"expected type '{e}', but this has type '{f}'"),
    )[0]
    expect(
        "a pair of the report's print alone",
        (its["serves"], its["in_the_sentences_print"]),
        (True, False),
    )
    its = verdicts(
        pointed,
        (None, None),
        (e, f),
        say(f"expected type '{e}', but this has type '{f}'"),
    )[0]
    expect(
        "a pair that stands in the sentence's print too",
        (its["serves"], its["in_the_sentences_print"]),
        (True, True),
    )
    cut_pair = say(
        "as printed, the two types first differ where one has 'a b…[9 bytes]…h' (expected) and the other has 'x y…[9 bytes]…t' (found): x"
    )
    its = verdicts(cut_pair, (None, None), ("f a b c d e g h", "f x y z w v u t"))[0]
    expect(
        "a part that is cut further on shows the first word and not all",
        (its["serves"], its["all"]),
        (True, False),
    )
    filler = "m " * 50
    tail_recurs = (f"P 1 {filler}x u v w", f"P u v w {filler}x u v w")
    expect(
        "a tail that also stands earlier, over the difference, shows nothing there",
        word(
            say(
                f"expected type '{tail_recurs[0]}', but this has type 'P…[120 bytes]…x u v w'"
            ),
            tail_recurs,
        )[0],
        "CUT AWAY",
    )
    expect(
        "how far into the message, and into its line",
        (first_place["reach"], first_place["column"]),
        (size(pointed.split(" (found)")[0]) - 1,) * 2,
    )
    expect(
        "a side that the printer cut has over 4,096 bytes",
        larger_side({"told": [10, 20], "floor": [False, True]}),
        4097,
    )
    expect(
        "a side's length is the uncapped sentence's",
        larger_side(
            {
                "told": [10, 20],
                "floor": [False, False],
                "measure": {"sentence_whole": [5000, 3], "whole": [9, 9]},
            }
        ),
        5000,
    )
    expect("the slip's words", by_the_slips_words(pointed, (("7",), ("8",))), True)
    expect("not the slip's words", by_the_slips_words(pointed, (("7",), ("9",))), False)
    expect(
        "one side lacks what the other has",
        [
            first
            for first, _ in difference(Words("f a b", set()), Words("f a c b", set()))
        ],
        [(1, 3), (2, 3)],
    )
    full, short_form = (
        "P {M = M} (◌∷◌ (lib.A.f {0} 1) (◌∷◌ 2 [])) record {x = 3}",
        "P (f 1 ∷ 2 ∷ []) record {x = 3}",
    )
    ops_here = operators_in(full, short_form)
    expect("the operators that a text writes in front", ops_here, {"∷"})
    expect(
        "one term in two forms has the same words",
        Words(full, ops_here).line,
        Words(short_form, ops_here).line,
    )
    expect(
        "its words",
        [w for w, _, _ in Words(full, ops_here).all],
        ["P", "f", "1", "2", "[]", "x", "=", "3"],
    )
    in_full = lambda t: t.replace("(q 7)", "(◌+◌ {0} q 7)").replace(
        "(q 8)", "(◌+◌ {0} q 8)"
    )
    expect(
        "a message in the full form is held to sides in the short form",
        word(
            in_full(pointed).replace("'(q'", "'(◌+◌ {0} q'"),
            (e.replace("(q 7)", "(q + 7)"), f.replace("(q 8)", "(q + 8)")),
        )[0],
        "POINTED",
    )
    expect(
        "a part that ends where the other side goes on",
        word(
            say(
                "as printed, the two types first differ where one has '(a ++ b)' (expected) and the other has 'a' (found): x"
            ),
            ("f (a ++ b) c", "f a d"),
        )[0],
        "POINTED",
    )
    expect(
        "what a cut has left of a name is no word",
        [
            w
            for w, _, _ in pieces_as_words("f a lib.Ki…[9 bytes]…it.g b c", set())[0][
                1
            ].all
            + pieces_as_words("f a lib.Ki…[9 bytes]…it.g b c", set())[1][1].all
        ],
        ["f", "a", "b", "c"],
    )
    expect("the numbers of unsolved ?N", plain("fsep ?774 ?ℓ3"), "fsep ? ?ℓ")
    expect("a block", block_of("x.antt:1:2: note: n\nx.antt:3:4: TypeMismatch: in t\n  more\nx.antt:9:9: Other: o", {"kind": "TypeMismatch", "span": {"start": [3, 4]}}), "x.antt:3:4: TypeMismatch: in t\n  more")  # fmt: skip

    # A stand-in for antt: it refuses 'twice' wherever the text has "step red" twice, and shows a goal at a hole.
    class StandIn:
        root, cache = "/nowhere", "/nowhere/cache"

        def __init__(self):
            self.asked = []

        def report(self, text, holes=True):
            self.asked.append("report --allow-holes" if holes else "report")
            at = size(text[: text.find("step red")])
            if "?lm" in text:
                goal = {
                    "name": "lm",
                    "goal": {"glued": "Whole E"},
                    "context": [{"name": LET, "type": {"glued": "Whole F"}}],
                }
                return {
                    "stopped": None,
                    "declarations": [
                        {"name": "m.twice", "status": "has-holes", "goals": [goal]}
                    ],
                }
            if text.count("step red") < 2:
                return {
                    "stopped": None,
                    "declarations": [{"name": "m.twice", "status": "admitted"}],
                }
            error = {
                "kind": "TypeMismatch", "message": say("expected type 'E " + "x " * 700 + "', but this has type 'F'"),
                "span": {"bytes": [at, at + 15], "start": [17, 23]}, "expected": {"glued": "E " + "x " * 700}, "actual": {"glued": "F"},
            }  # fmt: skip
            return {
                "stopped": None,
                "declarations": [
                    {"name": "m.add3", "status": "admitted"}, {"name": "m.twice", "status": "rejected", "errors": [error]},
                    {"name": "m.uses", "status": "skipped", "errors": [{"kind": "DependsOnUnadmitted"}]},
                ],
            }  # fmt: skip

        def antt(self, arguments, cwd=None):
            # (as antt does, it names the file as it was named to it: below the folder that it is called in)
            named = arguments[1] if cwd == "/nowhere/proj" else "elsewhere"
            return argparse.Namespace(
                stdout=f"lib/A.antt:1:1: note: n\n{named}:17:23: TypeMismatch: in t\n  more\n".encode()
            )

    options = argparse.Namespace(
        seed=1, long=1224, one_in=10, whole_antt=None, hole=True
    )
    twice_red = next(
        s for s in found["step-doubled", "proof"] if s.was == "step red (p.0)"
    )
    farm = StandIn()
    got = tried(farm, "proj", "proj/T.antt", CASE, twice_red, options)
    expect("a refusal's row", [got[k] for k in ("outcome", "declaration", "own", "refused", "skipped", "error_kind", "kin", "long", "told")], ["refused", "twice", True, 1, 1, "TypeMismatch", True, True, [1402, 1]])  # fmt: skip
    expect(
        "where the slip stands",
        (got["line"], got["column"], got["was"]),
        (16, 25, "step red (p.0)"),
    )
    expect("what antt was asked for", farm.asked, ["report", "report --allow-holes"])
    expect(
        "check's lines",
        (got["check"], got["check_before"]),
        ("T.antt:17:23: TypeMismatch: in t\n  more", 24),
    )
    expect(
        "the sides by a hole",
        (got["whole"]["expected"], got["whole"]["found"]),
        ("Whole E", "Whole F"),
    )
    expect(
        "the row can be planted again",
        planted(CASE, as_slip(json.loads(json.dumps(got)))),
        planted(CASE, twice_red),
    )
    expect(
        "a slip that does no harm",
        tried(StandIn(), "proj", "proj/T.antt", CASE, dropped, options)["outcome"],
        "admitted",
    )
    expect("it is measured", measure(got)["check"]["class"], "NOTHING")
    expect(
        "by the report's one line",
        (measure(got)["json"]["class"], measure(got)["truth"]),
        ("IN VIEW", "the report itself"),
    )
    as_listed = listed([{**got, "measure": measure(got)}])[0]
    expect(
        "a list has the slip and no more of the refusal",
        ("error" in as_listed, as_listed["kept"], as_slip(as_listed) == twice_red),
        (False, True, True),
    )
    short_one = {
        **got,
        "id": "1",
        "told": [10, 10],
        "floor": [False, False],
        "seconds": 1.0,
    }
    expect(
        "a run's seconds",
        "all" in table([short_one]) and "median 1.00" in table([short_one]),
        True,
    )
    expect(
        "two runs' seconds",
        "median 1.00, ninth decile 1.00, sum 1; median 2.00"
        in compare([short_one], [{**short_one, "seconds": 2.0}]),
        True,
    )
    expect(
        "what a slip takes more, with its standard error",
        "in the second run a slip takes +1.5000 s more (standard error 0.5000 s)"
        in compare(
            [short_one, {**short_one, "id": "2"}],
            [{**short_one, "seconds": 2.0}, {**short_one, "id": "2", "seconds": 3.0}],
        ),
        True,
    )
    expect(
        "another outcome is counted",
        "1 came to another outcome"
        in compare([short_one], [{**short_one, "error_kind": "Scope"}]),
        True,
    )
    # The words by which a message is read are antt's: a change to them there has to be made here too.
    sources = os.path.join(HERE, "..", "..", "crates", "antt-elab", "src")
    with open(os.path.join(sources, "report.rs"), encoding="utf8") as f:
        report_rs = f.read()
    for words in [lead for lead, _ in LEADS] + [
        "(expected)",
        "(found)",
        "right after",
        " bytes]…",
        "…[+",
        "expected type",
        "but this has type",
    ]:
        expect(
            f"antt's report.rs still has the words: {words}", words in report_rs, True
        )

    class Waits(StandIn):
        def report(self, text, holes=True):
            told = super().report(text, holes)
            for d in told["declarations"]:
                for error in d.get("errors", []):
                    if error["kind"] == "TypeMismatch":
                        del error["expected"], error["actual"]
                        error["message"] = waited("L " + "x " * 700, "R")
            return told

    farm = Waits()
    got = tried(farm, "proj", "proj/T.antt", CASE, twice_red, options)
    expect(
        "a comparison that had to wait tells two sides, though its report has none",
        [got[k] for k in ("kin", "form", "long", "told")],
        [True, "L ≟ R", True, [1402, 1]],
    )
    expect("no hole is asked for its sides", farm.asked, ["report"])

    class HalfTold(Waits):
        def report(self, text, holes=True):
            told = super().report(text, holes)
            for d in told["declarations"]:
                for error in d.get("errors", []):
                    if error["kind"] == "TypeMismatch":
                        error["expected"] = {"glued": "E"}
            return told

    expect(
        "a report with one side alone does not make it the other form",
        tried(HalfTold(), "proj", "proj/T.antt", CASE, twice_red, options)["form"],
        "L ≟ R",
    )
    expect(
        "it is measured by its sentence",
        (measure(got)["json"]["class"], measure(got)["truth"]),
        ("IN VIEW", "the report itself"),
    )

    # Two programs side by side: each slip goes to both, by turns the one first and the other first.
    global FARM, BESIDE
    calls = []

    class Turn(StandIn):
        def __init__(self, name, tree):
            super().__init__()
            self.name = name
            self.options = argparse.Namespace(**vars(options), tree=tree)

        def begin(self, path):
            pass

        def end(self):
            pass

        def report(self, text, holes=True):
            calls.append(self.name)
            return super().report(text, holes)

    with tempfile.TemporaryDirectory() as tree:
        with open(os.path.join(tree, "T.antt"), "w", encoding="utf8") as f:
            f.write(CASE)
        options.hole = False
        FARM, BESIDE = Turn("one", tree), Turn("other", tree)
        listed_twice = [
            listed([tried(StandIn(), ".", "T.antt", CASE, s, options)])[0]
            for s in (twice_red, dropped)
        ]
        listed_twice[0]["whole"] = {"expected": "Whole E", "found": "Whole F"}
        paired = work((".", "T.antt", 0, 0, listed_twice))
        FARM, BESIDE = None, None
    turns = [
        ["one", "other"][:: 1 if int(r["id"], 16) % 2 == 0 else -1]
        for r in listed_twice
    ]
    expect(
        "each slip goes to both programs, and its name says which goes first",
        calls,
        turns[0] + turns[1],
    )
    expect("both orders are met", sorted(turns), [["one", "other"], ["other", "one"]])
    expect(
        "whose row is whose",
        [bool(r.get("beside")) for r in paired],
        [False, True, False, True],
    )
    expect(
        "what an earlier run's hole gave goes to both programs' rows",
        [r.get("whole", {}).get("found") for r in paired],
        ["Whole F", "Whole F", None, None],
    )
    expect("and a list keeps it", as_listed["whole"]["found"], "Whole F")

    # A whole run of 'again', two programs side by side, on a small tree, with a script that stands in for antt.
    stand_in = """#!/usr/bin/env python3
import json, os, sys
name, args = os.path.basename(sys.argv[0]), sys.argv[1:]
if args[0] == "check" and "-j" in args:
    open(os.path.join(os.environ["ANTT_CACHE_DIR"], "filled-by-" + name), "w").close()
elif args[0] == "check":
    print(f"{args[1]}:2:3: TypeMismatch: from {name}")
elif os.path.exists(sys.argv[0] + ".silent") or "filled-by-" + name not in os.listdir(os.environ["ANTT_CACHE_DIR"]):
    sys.exit(101)
else:
    error = {
        "kind": "TypeMismatch", "message": f"from {name}: expected type `E`, but this has type `F`",
        "span": {"bytes": [1, 2], "start": [2, 3]}, "expected": {"glued": "E"}, "actual": {"glued": "F"},
    }
    if os.path.exists(os.path.join(os.path.dirname(sys.argv[0]), "it-had-to-wait")):
        del error["expected"], error["actual"]
        error["message"] = f"`L of {name}` ≟ `R`: does not hold"
    print(json.dumps({"stopped": None, "declarations": [{"name": "m.twice", "status": "rejected", "errors": [error]}]}))
"""
    with tempfile.TemporaryDirectory() as top:
        os.makedirs(os.path.join(top, "tree", "proj"))
        with open(
            os.path.join(top, "tree", "proj", "antt-project.json"), "w", encoding="utf8"
        ) as f:
            json.dump({"name": "m", "src": "."}, f)
        with open(
            os.path.join(top, "tree", "proj", "T.antt"), "w", encoding="utf8"
        ) as f:
            f.write(CASE)
        for name in ("one", "other", "whole"):
            with open(os.path.join(top, name), "w", encoding="utf8") as f:
                f.write(stand_in)
            os.chmod(os.path.join(top, name), 0o755)
        write_rows(
            os.path.join(top, "list.jsonl"),
            [
                {**r, "project": "proj", "file": "proj/T.antt", "kept": True}
                for r in listed_twice
            ],
        )
        out = os.path.join(top, "out")
        call = [
            "--antt", os.path.join(top, "one"), "--beside", os.path.join(top, "other"), "--whole-antt", os.path.join(top, "whole"),
            "--tree", os.path.join(top, "tree"), "--out", out, "--jobs", "2", "again", os.path.join(top, "list.jsonl"),
        ]  # fmt: skip
        with contextlib.redirect_stdout(io.StringIO()):
            status = main(call)
        mine, theirs = (
            read_rows(os.path.join(out, "rows.jsonl")),
            read_rows(os.path.join(out, "beside", "rows.jsonl")),
        )
        expect("a whole run of two programs ends well", status, 0)
        expect(
            "each program's rows lie in its own file",
            [{r["error"]["message"][:10] for r in rows} for rows in (mine, theirs)],
            [{"from one: "}, {"from other"}],
        )
        expect(
            "each slip has a row in both",
            [sorted(r["was"] for r in rows) for rows in (mine, theirs)],
            [sorted(r["was"] for r in listed_twice)] * 2,
        )
        expect(
            "the uncapped build's word goes to both",
            {r["uncapped"]["message"][:10] for r in mine + theirs},
            {"from whole"},
        )
        expect(
            "what a run leaves",
            (sorted(os.listdir(out)), os.listdir(os.path.join(out, "beside"))),
            (["beside", "rows.jsonl", "table.txt"], ["rows.jsonl"]),
        )
        # (a file says so, not the environment: a fork server's workers keep the environment that the server started with)
        open(os.path.join(top, "other.silent"), "w").close()
        with contextlib.redirect_stdout(io.StringIO()):
            status = main(call)
        os.remove(os.path.join(top, "other.silent"))
        expect("the second program's silence is told by the exit status", status, 3)
        with contextlib.redirect_stdout(io.StringIO()):
            main([a for a in call if a not in ("--beside", os.path.join(top, "other"))])
        expect(
            "a run of one program leaves nothing of an earlier pair",
            sorted(os.listdir(out)),
            ["rows.jsonl", "table.txt"],
        )
        open(os.path.join(top, "it-had-to-wait"), "w").close()
        with contextlib.redirect_stdout(io.StringIO()):
            main(call)
        os.remove(os.path.join(top, "it-had-to-wait"))
        mine = read_rows(os.path.join(out, "rows.jsonl"))
        expect(
            "of a comparison that had to wait the uncapped build's sentence gives the sides",
            {
                (r["form"], r["uncapped"]["expected"], r["uncapped"]["found"])
                for r in mine
            },
            {("L ≟ R", "L of whole", "R")},
        )
    for line in failed:
        print("FAILED " + line)
    print(f"long-mismatches: {'a case fails' if failed else 'the cases pass'}")
    return 1 if failed else 0


def main(argv):
    if argv == ["--cases"]:
        return cases()
    if argv and argv[0] in ("table", "measure", "compare", "corpus", "list"):
        if argv[0] == "table" and len(argv) == 2:
            print(table(read_rows(argv[1])), end="")
        elif argv[0] == "compare" and len(argv) == 3:
            print(compare(read_rows(argv[1]), read_rows(argv[2])), end="")
        elif argv[0] == "list" and len(argv) == 3:
            write_rows(argv[2], listed(read_rows(argv[1])))
        elif argv[0] == "corpus" and len(argv) >= 3:
            write_rows(
                argv[-1], corpus([r for path in argv[1:-1] for r in read_rows(path)], 1)
            )
        elif argv[0] == "measure" and len(argv) == 3:
            write_rows(
                argv[2],
                [
                    {**r, "tool": VERSION, "measure": measure(r)}
                    if r.get("error")
                    else r
                    for r in read_rows(argv[1])
                ],
            )
        else:
            called_incorrectly(
                "wrong number of arguments: the usage is at the top of long_mismatches.py"
            )
        return 0
    p = argparse.ArgumentParser(
        add_help=False, usage="the usage is at the top of long_mismatches.py"
    )
    p.add_argument("--antt")
    p.add_argument("--whole-antt", dest="whole_antt")
    p.add_argument("--hole", action="store_true")
    p.add_argument("--beside")
    p.add_argument("--tree", required=True)
    p.add_argument("--out")
    p.add_argument("--project", action="append", dest="projects")
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--per-kind", type=int, default=1, dest="per_kind")
    p.add_argument("--deep", type=int, default=4)
    p.add_argument("--kinds", default=" ".join(KINDS))
    p.add_argument("--one-in", type=int, default=10, dest="one_in")
    p.add_argument("--long", type=int, default=1224)
    p.add_argument("--jobs", type=int, default=8)
    p.add_argument("--chunk", type=int, default=12)
    p.add_argument("--only")
    p.add_argument("--except", action="append", dest="excepted", default=[])
    p.add_argument("--flags", default="")
    p.add_argument("--seconds", type=int, default=300)
    p.add_argument("command", choices=("plant", "again", "slips"))
    p.add_argument("rows", nargs="?")
    o = p.parse_args(argv)
    o.tree = os.path.realpath(o.tree)
    if o.command == "again" and o.rows and not o.projects:
        o.projects = sorted(
            {r["project"] for r in read_rows(o.rows) if r.get("project")}
        )
    o.projects = [os.path.normpath(p) for p in o.projects or pb.PROJECTS]
    for project in o.projects:
        if not os.path.exists(os.path.join(o.tree, project, "antt-project.json")):
            called_incorrectly(
                f"no antt-project.json stands in {project}, below {o.tree}"
            )
    o.all_projects = list(o.projects)
    o.flags = o.flags.split()
    o.kinds = {
        re.split("[:/]", k)[0]: (
            int(k.split(":")[1]) if ":" in k else 1,
            int(k.split("/")[1]) if "/" in k else 1,
        )
        for k in o.kinds.split()
    }
    if unknown := set(o.kinds) - set(KINDS):
        called_incorrectly(
            f"no such kind of slip: {' '.join(sorted(unknown))}; the kinds are: {' '.join(KINDS)}"
        )
    if o.command == "slips":
        sources = sources_of(o)
        ops, index = operator_parts(sources.values()), Index()
        for source in sources.values():
            index.add(source)
        can, would, all_names = (
            collections.Counter(),
            collections.Counter(),
            hashlib.sha256(),
        )
        for project, path in files_of(o):
            try:
                maker = Maker(sources[os.path.join(o.tree, path)], index, ops)
            except ValueError as e:
                print(f"{path}: {e}")
                continue
            for d in maker.definitions:
                found = maker.of(d)
                for (kind, where), slips in found.items():
                    can[kind, where] += len(set(slips))
                for s in chosen(found, o.seed, path, o.per_kind, o.kinds):
                    would[s.kind, s.where] += 1
                    all_names.update(name_of(path, s).encode("utf8"))
        for key in sorted(can):
            print(
                f"{key[0]}, {key[1]}: {can[key]} slips possible, {would[key]} chosen before --deep"
            )
        print(
            f"in all: {sum(can.values())} slips possible, {sum(would.values())} chosen before --deep; a fingerprint of those chosen: {all_names.hexdigest()[:16]}"
        )
        return 0
    if not o.antt or not o.out:
        called_incorrectly("--antt and --out are needed")
    o.antt, o.out = os.path.realpath(o.antt), os.path.realpath(o.out)
    o.whole_antt = os.path.realpath(o.whole_antt) if o.whole_antt else None
    o.hole = o.hole or (not o.whole_antt and o.command != "again")
    o.second = None
    if o.beside:
        if o.command != "again":
            called_incorrectly("--beside goes with 'again'")
        o.second = argparse.Namespace(
            **{
                **vars(o),
                "antt": os.path.realpath(o.beside),
                "out": os.path.join(o.out, "beside"),
                "second": None,
                # (the first program's row asks for the two sides whole, and 'work' carries the answer over)
                "whole_antt": None,
                "hole": False,
            }
        )
    # (a run first deletes OUT/work, OUT/rows.jsonl, OUT/table.txt and OUT/beside)
    if pb.inside(o.tree, o.out) or pb.inside(o.out, o.tree):
        called_incorrectly("--out must lie outside --tree, and --tree outside --out")
    os.makedirs(o.out, exist_ok=True)
    if o.command == "again":
        if not o.rows:
            called_incorrectly("again needs an earlier run's ROWS.jsonl")
        return run(o, [r for r in read_rows(o.rows) if r.get("edits")])
    return run(o)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
