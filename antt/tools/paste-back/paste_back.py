#!/usr/bin/env python3
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0
# Modified by the Open Rattle contributors, 2026.

"""Pastes what antt prints back into the text, at the place where antt printed it, and counts what antt then refuses.

antt's user pastes what a goal or a refusal shows back into its text. A print that antt does not read back, or reads
as something else, costs that user a check and a guess. This tool measures how often that happens on real text, so
that a change to the printer or to the reader of names can be held against the count before it. README.md beside
this file says what each count means, what the tool cannot reach, and how a run and a comparison are read.

  paste_back.py --antt PROGRAM --tree DIR --out OUT [options] MAKER...   make prints, paste them back, write OUT/rows.jsonl
  paste_back.py compare A.jsonl B.jsonl                                  join two runs' whole rows check by check
  paste_back.py rows ROWS.jsonl [--no-texts]                             print the rows; --no-texts: without their texts
  paste_back.py refused ROWS.jsonl [--no-texts]                          print the rows that antt refused
  paste_back.py summary ROWS.jsonl                                       print a run's summary again
  paste_back.py --cases                                                  run this tool's own cases, which need no antt

A MAKER makes prints and pastes each back where it was printed:
  signatures   the type of each definition of a file or of a mod _ block, as a goal shows it, pasted after the
               definition as the type of a new definition whose body is the old one's name
  goals        holes made in real clauses (a clause's whole right-hand side, the body of a λ or of a let, a case of an
               elim, an argument), in where-bound functions and mod _ blocks too; each goal, the second forms that it
               shows (computed, unfolded), its boundary and its "given" line, and each line of its context with its value,
               pasted at the hole; a goal or a line that antt check prints over several lines is pasted so too
  refusals     the two terms that a refusal of a text under --rejects shows as data, each pasted as a probe in place
               of the text that was refused; held: it parses, its names are in scope, and its labels name something;
               whether it also fits there is kept beside the verdict
  commands     what antt type prints of each definition of a file, pasted after the file's last line as the type of a new
               definition whose body is the old one's name
  advice       what antt says to write for an implicit argument that nothing determines ("to decide it, write: f {A = ▢}"): each
               name that a file's clauses write is handed to a function that forgets its type, and the edit is made as told
  lines        the unfolding line that antt advises: a definition's own line is taken away, and the advised one written in its place
  sentences    the terms that a refusal's sentences quote, as the report lists them, each pasted as "refusals" pastes: of the texts
               under --rejects, and of each definition of a project's file that is refused once its unfolding line is taken away

Options:
  --project P    a project's folder below DIR, once for each (default: lib port/cubical port/collections port/seplogic)
  --rejects R    the folder below DIR whose texts the makers "refusals" and "sentences" take (default: fixtures/surface/reject)
  --jobs N       how many files are worked on at a time (default 8)
  --most N       the maker "goals": at most N holes in one definition, spread evenly over those that could be made (default 24; 0: all)
  --alone        the maker "goals" makes each hole as its file's only hole: slow, and what an author sees who makes one hole
  --places LIST  the maker "goals" makes only the holes of LIST, rows of an earlier run over the same texts, each as with --alone
  --beside P     with --places: each hole is given to P too, right after PROGRAM or right before it, by turns, so that the two programs'
                 seconds are taken under one load; P's rows go to OUT/beside/rows.jsonl
  --as-written   the maker "goals" leaves each clause's left-hand side as it is, and names no implicit argument that it passes over
  --only PART    only the files whose path below DIR holds PART
  --except PART  not the files whose path below DIR holds PART, once for each
  --flags "F"    flags that every call of PROGRAM gets, such as a consumer's own limits
  --seconds N    how long one call of PROGRAM may take (default 900)

DIR is never written to. The tool works in copies under OUT that share DIR's files by hard links, and replaces a file
there by a new one, never by writing into it. It needs Python 3.10 or later.
Exit status: 0 the run ended, whatever it counted, or the cases pass; 1 a case fails; 2 the tool was called
incorrectly; 3 the run ended but is not whole: somewhere antt gave no report, or the tool failed on a file.
"""

import argparse
import bisect
import collections
import concurrent.futures
import contextlib
import hashlib
import io
import itertools
import json
import multiprocessing
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
import typing

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
# (importing antt_words must leave no __pycache__ in the source tree)
sys.dont_write_bytecode = True
try:
    from ..antt_words import (
        ALONE,
        BEGINS,
        BYTE,
        LINE_COMMENT,
        MARKS,
        TEXT,
        leading_marks,
        use_of_a_from_line,
    )
except ImportError:  # run by its path
    from antt_words import (
        ALONE,
        BEGINS,
        BYTE,
        LINE_COMMENT,
        MARKS,
        TEXT,
        leading_marks,
        use_of_a_from_line,
    )

# Raised whenever this tool changes how it makes, pastes or judges prints: two runs' rows can then differ though antt is the same.
# Every row has it, and 'compare' says so if two runs differ in it. (Rows without it: 1, or 2 if they have the field 'alone'.)
VERSION = 28
MAKERS = ("signatures", "goals", "refusals", "commands", "advice", "lines", "sentences")
PROJECTS = ("lib", "port/cubical", "port/collections", "port/seplogic")
REJECTS = "fixtures/surface/reject"

# ---------------------------------------------------------------------------------------------------------------
# Reading antt's text by layout and brackets, not by antt's parser: tokens, a file's outline, the places for holes.
# A place that is none shows as a hole that antt refuses, and is counted as "not tried", never as a refused print.
# A place or a definition that is missed leaves no row at all.
# ---------------------------------------------------------------------------------------------------------------


class Token(typing.NamedTuple):
    text: str
    start: int  # where it begins and ends in the file's text, in characters
    end: int
    line: int  # from 0
    column: int  # from 0
    first: bool  # no token stands before it on its line


OPENS = {"(": ")", "{": "}", "⦃": "⦄", "[": "]", "{!": "!}"}
CLOSES = set(OPENS.values())


def tokens(source):
    """The tokens of a text, without its comments. A dot that ends a λ's binders is a token; any other dot is part of
    the name around it, so Nat.add, .0 and x are one token each. A quoted text is one token, and so is a byte, b'('."""
    found, at, end, probes = [], 0, len(source), 0
    starts = [0] + [k + 1 for k, c in enumerate(source) if c == "\n"]

    def add(start, stop):
        line = bisect.bisect_right(starts, start) - 1
        first = not found or found[-1].line < line
        found.append(
            Token(source[start:stop], start, stop, line, start - starts[line], first)
        )

    while at < end:
        c = source[at]
        if c.isspace():
            at += 1
        elif source.startswith("{-", at):
            depth = 0
            while at < end:
                if source.startswith("{-", at):
                    depth, at = depth + 1, at + 2
                elif source.startswith("-}", at):
                    depth, at = depth - 1, at + 2
                    if depth == 0:
                        break
                else:
                    at += 1
        elif comment := LINE_COMMENT.match(source, at):
            at = comment.end()
        elif closed := BYTE.match(source, at) or TEXT.match(source, at):
            add(at, closed.end())
            at = closed.end()
        elif (probes and source.startswith("!}", at)) or (
            source.startswith("{!", at)
            and source[at - 1 : at] != "."
            and not (found and found[-1].text == "use")
        ):
            # (!} closes a probe only where a token begins: in {x = n!} the name is n!. And use M.{!} brings the name !.)
            probes += 1 if c == "{" else -1
            add(at, at + 2)
            at += 2
        elif c in ALONE:
            add(at, at + 1)
            at += 1
        else:
            stop = at
            while (
                stop < end
                and not source[stop].isspace()
                and source[stop] not in ALONE + '"'
            ):
                stop += 1
            if stop == at:  # a quote that nothing closes
                stop = at + 1
            elif source[stop - 1] == "." and stop - at > 1:
                stop -= 1  # the dot after a λ's last binder
            add(at, stop)
            at = stop
    return found


def brackets(toks):
    """For each opening bracket's index the index of the one that closes it, or None if they do not match up."""
    pairs, open_now = {}, []
    for k, t in enumerate(toks):
        if t.text in OPENS:
            open_now.append(k)
        elif t.text in CLOSES:
            if not open_now or OPENS[toks[open_now[-1]].text] != t.text:
                return None
            pairs[open_now.pop()] = k
    return None if open_now else pairs


class Text:
    """A file's text with its tokens and brackets."""

    def __init__(self, source):
        self.source = source
        self.toks = tokens(source)
        self.pairs = brackets(self.toks)

    def level(self, lo, hi):
        """The indices of the tokens from lo to hi that stand inside no bracket that opens in that range."""
        k = lo
        while k < hi:
            yield k
            k = self.pairs[k] + 1 if k in self.pairs else k + 1

    def find(self, lo, hi, *words):
        """The first token from lo to hi, inside no bracket, that is one of the words; None if there is none."""
        return next((k for k in self.level(lo, hi) if self.toks[k].text in words), None)

    def split(self, lo, hi, word):
        """The ranges between the tokens `word` that stand from lo to hi inside no bracket. Empty ranges are left out."""
        cuts = [k for k in self.level(lo, hi) if self.toks[k].text == word]
        edges = [lo - 1] + cuts + [hi]
        return [(a + 1, b) for a, b in itertools.pairwise(edges) if a + 1 < b]

    def written(self, lo, hi):
        return self.source[self.toks[lo].start : self.toks[hi - 1].end]


def past_marks(toks, lo, hi):
    """The index of the first token of the item from lo to hi that is not a mark."""
    return lo + leading_marks([t.text for t in toks[lo : min(hi, lo + len(MARKS) + 1)]])


def first_word(text, head, hi):
    """The word at 'head', which begins an item that ends at hi. Two spellings of one thing give one word: "module" for a block that begins 'mod' too,
    and "use" for a line 'from a.b use c' too."""
    word = text.toks[head].text if head < hi else ""
    if word == "mod" and (text.find(head, hi, "where") or hi) + 1 < hi:
        return "module"
    if word == "from" and use_of_a_from_line([t.text for t in text.toks[head:hi]]):
        return "use"
    return word


NO_DEFINITION = {
    "data", "record", "use", "mod", "infix", "infixl", "infixr", "open", "ruleset",
}  # fmt: skip


class Clause(typing.NamedTuple):
    lo: int  # its tokens: lo to hi, with its where block
    equals: int
    body_end: int  # its right-hand side: equals + 1 to body_end
    hi: int
    helpers: list  # the definitions of its where block


class Level(str):
    """A level parameter's name. 'declared' is how a group of braces declares it, with its bound."""

    declared: str


def level_parameters(text, lo, hi):
    """The parameters of {ℓ κ}, {h ≥ 1} or {ℓ (h ≥ ℓ + 1)}, whose tokens inside the braces are lo to hi."""
    if text.find(lo, hi, "≥"):
        parts = [(lo, lo, hi)]
    else:
        parts = [
            (k + 1, k + 1, text.pairs[k]) if k in text.pairs else (k, k, k + 1)
            for k in text.level(lo, hi)
        ]
    found = []
    for name, a, b in parts:
        found.append(Level(text.toks[name].text))
        written = squeezed(text.written(a, b))
        found[-1].declared = written if b == a + 1 else f"({written})"
    return found


def declaring(levels):
    return " {" + " ".join(it.declared for it in levels) + "}" if levels else ""


class Definition(typing.NamedTuple):
    name: str
    lo: int  # its first token, marks included
    name_at: int
    colon: int
    signature_end: int  # its type as written: colon + 1 to signature_end
    levels: list  # the level parameters after its name
    clauses: list
    # Where a new declaration can follow it, and at which indentation: at its end, or for a
    # member of a mutual block at the block's end.
    hi: int
    column: int
    under: tuple  # "module" and "where", outermost first: the blocks that it stands in
    outer: tuple = ()  # the level parameters of the mod _ blocks that it stands in, outermost first


def items(text, lo, hi):
    """The ranges of the items of a block: an item begins at the block's indentation, outside every bracket, and holds all
    that is indented more. (The bracket that closes a record's or a system's lines may stand at that indentation.)"""
    if lo >= hi:
        return []
    indent = text.toks[lo].column
    begins = [
        k
        for k in text.level(lo, hi)
        if text.toks[k].first and text.toks[k].column <= indent
    ]
    return list(itertools.pairwise(begins + [hi]))


def outline(text, lo=0, hi=None, under=(), mutual=None, outer=()):
    """The definitions that stand from lo to hi: each a signature and the clauses that follow it. Those of a mod _
    block and of a mutual block are listed like the file's own; a where block's are listed under their clause."""
    toks, found, current = text.toks, [], None
    for a, b in items(text, lo, len(toks) if hi is None else hi):
        head = past_marks(toks, a, b)
        word = first_word(text, head, b)
        if word == "unfolding" and current:
            continue
        if word == "module" or word == "mutual":
            current = None
            body = (
                head + 1
                if word == "mutual"
                else (text.find(head, b, "where") or b - 1) + 1
            )
            inner = under + ("module",) if word == "module" else under
            # (mod _ {ℓ κ} (A : Type ℓ) where: a group of braces with no colon in it, right after the name, holds levels)
            group = text.pairs.get(head + 2) if word == "module" else None
            its_levels = (
                tuple(level_parameters(text, head + 3, group))
                if group
                and toks[head + 2].text == "{"
                and not text.find(head + 3, group, ":")
                else ()
            )
            found += outline(
                text,
                body,
                b,
                inner,
                mutual or ((b, toks[a].column) if word == "mutual" else None),
                outer + its_levels,
            )
            continue
        sign = None if word in NO_DEFINITION else text.find(head, b, ":", "=")
        if sign is None:
            current = None
        elif toks[sign].text == ":":
            group = text.pairs.get(head + 1) if toks[head + 1].text == "{" else None
            levels = (
                level_parameters(text, head + 2, group) if group == sign - 1 else []
            )
            after = mutual or (b, toks[a].column)
            current = (
                Definition(word, a, head, sign, b, levels, [], *after, under, outer)
                if sign == head + 1 or levels
                else None
            )
            if current:
                found.append(current)
        elif current:
            where = text.find(sign, b, "where")
            helpers = (
                outline(text, where + 1, b, under + ("where",), None, outer)
                if where
                else []
            )
            current.clauses.append(Clause(a, sign, where or b, b, helpers))
            if not mutual:
                found[-1] = current = current._replace(hi=b)
    return found


class Place(typing.NamedTuple):
    kind: str  # "clause", "λ", "let", "elim" (the body of each), "argument"
    lo: int  # its tokens
    hi: int
    # What binds around it, outermost first: "module", "where", "λ", "let", "elim".
    under: tuple
    # The definition of the file, or of a mod _ block, that it stands in.
    definition: str


def places_in(text, lo, hi, under, found):
    """Adds (kind, lo, hi, under) for the places in the term that the tokens from lo to hi write."""
    toks = text.toks
    here = list(text.level(lo, hi))
    for n, k in enumerate(here):
        word = toks[k].text
        if word == "do":
            return  # its lines are laid out by indentation: a hole would break that
        if word == "λ":
            dot = text.find(k, hi, ".")
            if dot and dot + 1 < hi:
                found.append(("λ", dot + 1, hi, under + ("λ",)))
                places_in(text, dot + 1, hi, under + ("λ",), found)
            return
        if word == "let":
            depth, close = 0, None
            for j in here[n:]:
                depth += (toks[j].text == "let") - (toks[j].text == "in")
                if depth == 0:
                    close = j
                    break
            if close and close + 1 < hi:
                value = text.find(k, close, "=")
                if value:
                    places_in(text, value + 1, close, under, found)
                found.append(("let", close + 1, hi, under + ("let",)))
                places_in(text, close + 1, hi, under + ("let",), found)
            return
        if k not in text.pairs:
            continue
        close = text.pairs[k]
        if (
            word == "["
            and any(toks[j].text == "elim" for j in here[:n])
            and not any(toks[j].text == "[" for j in here[:n])
        ):
            for a, b in text.split(k + 1, close, "|"):
                arrow = text.find(a, b, "↦")
                if arrow and arrow + 1 < b:
                    found.append(("elim", arrow + 1, b, under + ("elim",)))
                    places_in(text, arrow + 1, b, under + ("elim",), found)
        elif (
            word == "("
            and toks[text.find(k + 1, close, ":", ".", "λ") or k].text in "(λ"
        ):
            # (It is no binder, (x : A), and no line, (i. A).)
            parts = text.split(k + 1, close, ",")
            if n > 0 and len(parts) == 1 and toks[here[n - 1]].text != "elim":
                found.append(("argument", k, close + 1, under))
            for a, b in parts:
                places_in(text, a, b, under, found)
        elif word == "{":
            for a, b in text.split(k + 1, close, ";"):
                value = text.find(a, b, "=")
                if value:
                    places_in(text, value + 1, b, under, found)
    last = toks[hi - 1]
    if (
        len(here) > 1
        and here[-1] == hi - 1
        and PLAIN_NAME.match(last.text)
        and last.text not in RESERVED
    ):
        found.append(("argument", hi - 1, hi, under))


PLAIN_NAME = re.compile(r"^[^\W\d_][\w'′″.₀-₉-]*$")
RESERVED = {"Type", "𝕀", "𝔽"}


def places(text, definitions):
    """The places of the definitions' clauses and of their where blocks' clauses, in the order of the text."""
    found = []

    def of(definition, top):
        for clause in definition.clauses:
            mine = [("clause", clause.equals + 1, clause.body_end, definition.under)]
            places_in(text, clause.equals + 1, clause.body_end, definition.under, mine)
            found.extend(
                Place(kind, lo, hi, under, top) for kind, lo, hi, under in mine
            )
            for helper in clause.helpers:
                of(helper, top)

    for definition in definitions:
        of(definition, definition.name)
    return sorted(found, key=lambda p: (p.lo, -p.hi))


# ---------------------------------------------------------------------------------------------------------------
# Writing a new text from an old one, and finding whose piece of it an error points at.
# ---------------------------------------------------------------------------------------------------------------


def lay(source, edits):
    """The text with each edit made, and where the pieces lie in it. An edit is (start, end, parts): the characters of
    'source' from start to end give way to the parts, each (owner, text). For each part with an owner, (first byte, byte
    after the last, owner) is returned: antt's spans count bytes."""
    out, ranges, at, size = [], [], 0, 0
    for start, end, parts in sorted(edits, key=lambda e: (e[0], e[1])):
        for owner, piece in [(None, source[at:start])] + parts:
            length = len(piece.encode("utf8"))
            if owner is not None:
                ranges.append((size, size + length, owner))
            out.append(piece)
            size += length
        at = end
    return "".join(out) + source[at:], ranges


def brought(lines):
    """What lines of the form "use M.{a, b}" or "from M use a, b" bring: {name: a line of the same form that brings that name alone}."""
    found = {}
    for line in lines or ():
        read = re.fullmatch(r"(use .*?\.\{) ?(.*?) ?(\})", line) or re.fullmatch(
            r"(from .*? use) (.*)()", line
        )
        before, names, after = read.groups()
        for name in names.split(", "):
            found[name] = f"{before} {name} {after}".rstrip()
    return found


def at_the_head(names):
    """The edits that put the lines which bring 'names', {name: line}, at the head of a text: a print supposes them."""
    lines = "".join(line + "\n" for line in names.values())
    return [(0, 0, [(None, lines)])] if lines else []


def that_agree(keys, supposed):
    """The first of 'keys' and those after it whose lines, supposed[key] = {name: line}, bring no name from two modules; and all that they bring."""
    kept, names = [], {}
    for key in keys:
        its = supposed.get(key, {})
        if all(names.get(name, line) == line for name, line in its.items()):
            kept.append(key)
            names.update(its)
    return kept, names


def owner_at(ranges, span):
    """Whose piece the span begins in, or failing that begins right after; None if nobody's."""
    byte = span["bytes"][0] if span else -1
    inside_one = (owner for first, after, owner in ranges if first <= byte < after)
    return next(
        inside_one, next((owner for _, after, owner in ranges if byte == after), None)
    )


def squeezed(printed):
    # (a quoted text keeps its blanks)
    return re.sub(
        rf"({TEXT.pattern})|\s+", lambda m: m.group(1) or " ", printed
    ).strip()


# What a print can hold that cannot mean the same when it is pasted: with one of these it cannot read back, whatever
# else it holds.
MARKS_IN_A_PRINT = (
    (
        "x@N",
        re.compile(r"(?<!\.)@[0-9]"),
    ),  # a variable that a nearer binder of its spelling hides; not f.@3, a name that antt made
    (
        "‹",
        re.compile("‹"),
    ),  # ‹hidden›: a binder that has no name to show; ‹private lib.M.f›
    (
        "…",
        re.compile("…"),
    ),  # something was left out; a print that was cut at its cap has it too
    (
        "(not shown",
        re.compile(r"^\((this goal is )?not shown: "),
    ),  # words that stand in for a term, or for a whole goal, that was not written out
)


# A blank: a metavariable as antt prints it, ?12 with its arguments or ?ℓ3. antt reads one as it reads _, so a
# print that holds one can be pasted. (The pattern also matches a hole's name, ?x. A hole made by itself shows no other hole.)
BLANK = re.compile(BEGINS + r"\?")


def leaves_a_bracket_open(printed):
    """Such a print stops the file somewhere after itself, where nothing says whose fault it is."""
    return brackets(tokens(printed)) is None


def mark_in(printed):
    return next(
        (name for name, pattern in MARKS_IN_A_PRINT if pattern.search(printed)), None
    )


def blanks_in(printed):
    return len(BLANK.findall(printed or ""))


class Group:
    """What underscores_in knows of a bracket that is open, or of the print outside every bracket."""

    def __init__(self, among_binders=False):
        self.sure = 0  # the _ that stand as terms
        # The _ since the last place where binders or a pattern can begin. They are dropped if a colon, a dot or ↦ shows that they were binders or a pattern.
        self.maybe = 0
        self.binds = None  # "λ" from a λ to its dot, "let" from a let to its colon or =
        self.among_binders = among_binders  # the bracket opens among such binders
        self.colon = False  # a colon has ended its names

    def found(self):
        """How many _ of this bracket stand as terms. A bracket among binders holds only names and patterns, unless a colon ends them:
        λ {_} (a , _) (_ : F _)."""
        names_alone = self.among_binders and not self.colon
        return 0 if names_alone else self.sure + self.maybe


def underscores_in(printed):
    """How many bare _ of a print stand as a term: an argument, a field's value, the whole print. antt's printer writes one for an argument
    that the function never uses, and antt reads it as a blank.
    Not counted: a binder, of a λ, of a let, of a group (_ : A), of a line (_. A) or of a tube's φ ↦ _. t; what stands before the ↦ of a
    case; a name that holds the character, max_len; the variable _@0; a _ right before …, most likely what a cut has left of a name (antt cuts a long print at a byte).
    The tokens are read once from the left, so a print that leaves a bracket open is counted as far as it goes."""
    toks, open_now = tokens(printed or ""), [Group()]
    for k, t in enumerate(toks):
        here = open_now[-1]
        if t.text in OPENS:
            open_now.append(Group(here.binds is not None))
        elif t.text in CLOSES:
            if len(open_now) > 1:
                open_now[-2].maybe += open_now.pop().found()
        elif t.text in ("λ", "let"):
            here.binds = t.text
        elif t.text == "." and here.binds == "λ":
            here.binds = None
        elif t.text in (":", "=") and here.binds == "let":
            here.binds = None
        elif t.text in (".", "↦", ":"):
            here.maybe, here.colon = 0, here.colon or t.text == ":"
        elif t.text in ("|", ";"):
            here.sure, here.maybe = here.sure + here.maybe, 0
        elif t.text == "_" and here.binds is None:
            after = toks[k + 1].text if k + 1 < len(toks) else ""
            here.maybe += not after.startswith(("@", "…"))
    while len(open_now) > 1:
        open_now[-2].maybe += open_now.pop().found()
    return open_now[0].found()


def shows(a_row, printed):
    """Gives a row its print, and what is read off it."""
    a_row.update(
        text=printed,
        sum=sum_of(printed),
        bytes=bytes_of(printed),
        blanks=blanks_in(printed),
        underscores=underscores_in(printed),
    )


def something_open(a_row):
    """Whether antt reads a blank in a row's print, or in the type that its probe writes beside it: ?N, or the printer's _."""
    beside = written_beside(a_row)
    return bool(
        a_row["blanks"]
        or a_row["underscores"]
        or blanks_in(beside)
        or underscores_in(beside)
    )


def by_shape(goal):
    """A goal's display by shape as antt check prints it: its lines, from the second on set four
    columns in. None if it has none."""
    return "\n    ".join((goal.get("by_shape") or {}).get("lines") or []) or None


# Three of the texts that antt check prints over lines where one line would be too wide have a row of their own for their
# lines. Each is the one-line text, which has its row too, with line breaks in it:
#   "stated-lines"   a goal's type as stated, under its computed form; its one-line text is the row "goal"
#   "context-lines"  the type of a line of the context; its one-line text is the row "context"
#   "unfolded-lines" a goal's normal form; its one-line text is the row "unfolded"
# A value and a boundary that are printed over lines have no second row: their own row has the lines.
IN_LINES = ("stated-lines", "context-lines", "unfolded-lines")


def stated_lines(goal):
    """A goal's type as stated, filled over lines, as antt check prints it after "(computed from:": its lines, from the second on set six
    columns in. None if it has none, or only one: that is the goal on one line."""
    lines = goal.get("stated_lines") or []
    return "\n      ".join(lines) if len(lines) > 1 else None


def unfolded_lines(goal):
    """stated_lines of a goal's normal form, which antt check prints after "(unfolded:"."""
    return stated_lines({"stated_lines": goal.get("unfolded_lines")})


def type_lines(entry):
    """The type of a context's line, filled over lines, as antt check prints it behind "name : ": its lines, from the second on set four
    columns in, or six under a value. None if it has none, or only one."""
    lines = entry.get("type_lines") or []
    margin = "\n      " if entry.get("value") else "\n    "
    return margin.join(lines) if len(lines) > 1 else None


def value_of(entry):
    """The value of a context's line as antt check prints it: on one line, or in lines that are set four columns in from the second on."""
    return "\n    ".join(entry.get("value_lines") or []) or shown(entry.get("value"))


# The second forms of a goal's type in the report: "computed", the type computed only where something fires,
# and "goal.normal", its normal form. antt check prints one of them after the goal, "(computed: …)" if
# there is one and else "(unfolded: …)".
SECOND_FORMS = ("computed", "unfolded")


def second_form(goal, what):
    """One of a goal's SECOND_FORMS, on one line. None if the goal shows none: it reads as the goal does, or was not computed."""
    form = (
        goal.get("computed")
        if what == "computed"
        else (goal.get("goal") or {}).get("normal")
    )
    return squeezed(form) if form else None


# What a goal's record shows beside its type and the types of its context. Each is a print of its own:
#   "value"     what a defined entry of the context stands for: the v of "n ≔ v : T"
#   "boundary"  what the goal's filling has to be on each face: "i = 0 ↦ a | i = 1 ↦ b"
#   "given"     the cofibration that is assumed at the hole: "i = 0 ∧ j = 1"
REST_OF_A_GOAL = ("value", "boundary", "given")
# What a line of a context says, as its note, where its type or its value takes too many steps to write out (crates/antt-elab/src/elab/mod.rs, 'line_not_shown').
NOT_WRITTEN_OUT = re.compile(r"its (?:type|value) (?:begins `|is not shown)")
# A "given" line begins with the symbols of the definitions that unfold at the hole, Υ f or, of a mutual block, Υ {f, g}. No face can hold
# one: its name is read on an unfolding line, and after the word unfold.
SYMBOL = "Υ"
SYMBOLS_FIRST = re.compile(r"(?:Υ ?(?:\{[^}]*\}|[^\s{}]+)(?: ∧ |$))*")


def symbols_and_faces(given):
    """Of a "given" line: the names of the symbols that it begins with, one space apart, and the rest, a cofibration. Either can be empty."""
    first = SYMBOLS_FIRST.match(given).group(0)
    names = re.sub(r"[Υ{},\s]+", " ", first.replace(" ∧ ", " ")).strip()
    return names, given[len(first) :]


def boundary_of(goal):
    """A goal's boundary, as a system's faces are written: on one line, but for a value that antt check prints in lines. None if it has none,
    or if a face shows words in the place of a term ("the function's value where ...")."""
    faces = [
        (
            f.get("face"),
            shown(f.get("term"))
            and ("\n      ".join(f.get("lines") or []) or shown(f.get("term"))),
        )
        for f in goal.get("boundary") or []
    ]
    if not faces or not all(face and term for face, term in faces):
        return None
    return " | ".join(f"{squeezed(face)} ↦ {term}" for face, term in faces)


def given_of(goal):
    """What is assumed at a goal's hole, on one line: the symbols, then the cofibration. None if there is nothing. antt
    lists the definitions that unfold apart, by their names."""
    parts = [f"{SYMBOL} {name}" for name in goal.get("unfolding") or []]
    parts += [goal["cofibration"]] if goal.get("cofibration") else []
    return squeezed(" ∧ ".join(parts)) or None


def written_beside(a_row):
    """The type that a row's probe writes beside its print. None if it writes none: the row is not of REST_OF_A_GOAL, it has no print, or
    it is a "given" line of symbols alone."""
    printed = a_row["text"]
    if a_row["what"] not in REST_OF_A_GOAL or printed is None:
        return None
    if a_row["what"] == "given" and not symbols_and_faces(printed)[1]:
        return None
    return a_row["beside"]


def in_probes(batch):
    """The rows of a batch as the probes that hold them: a probe holds one print of the goal's type, so a display by shape
    and each second form have a probe of their own. So have the boundary and the "given" line, which are pasted beside the goal's
    type, and the values, whose probe writes their types a second time. So have the texts in lines, which come last."""
    alone = ("shape", *SECOND_FORMS, *REST_OF_A_GOAL, *IN_LINES)
    apart = [[r for r in batch if r["what"] == what] for what in alone]
    rest = [r for r in batch if r["what"] not in alone]
    return [b for b in (rest, *apart) if b]


def shown(record):
    """The text of one of the report's Shown objects, on one line; None if there is none."""
    return squeezed(record["glued"]) if record and record.get("glued") else None


def short(name):
    """A declaration's name in the report, without what may stand in front of it."""
    return name if name.endswith(".") else name.split(".")[-1]


def reported(written):
    """A declaration's name as the text writes it, in the spelling that the report gives it: antt drops the « » around each atom, so «use»
    is reported as use and ◌«+»◌ as ◌+◌ (crates/antt-bytes/src/atoms.rs, 'canonical')."""
    return re.sub("[«»]", "", written)


def said(error):
    return {
        "kind": str(error.get("kind")),
        "message": str(error.get("message") or error.get("error") or "")[:300],
    }


# ---------------------------------------------------------------------------------------------------------------
# Running antt, on a copy of the tree.
# ---------------------------------------------------------------------------------------------------------------


def projects_of(tree, project):
    """The project's folder and those of all the projects that it mounts, each with its source root."""
    found, waiting = {}, [project]
    while waiting:
        at = os.path.normpath(waiting.pop(0))
        if at not in found:
            with open(
                os.path.join(tree, at, "antt-project.json"), encoding="utf8"
            ) as f:
                said = json.load(f)
            found[at] = os.path.normpath(os.path.join(at, said.get("src", "src")))
            waiting += [os.path.join(at, m) for m in said.get("mounts", {}).values()]
    return found


def library_folders(tree, project):
    return list(projects_of(tree, project).values())


def inside(folder, path):
    return folder == "." or path == folder or path.startswith(folder + os.sep)


def texts_of(tree, project, below=None):
    """The .antt files of the project's own libraries, as paths below the tree; with 'below', only those under it."""
    found = []
    for src in library_folders(tree, project):
        if inside(project, src):
            for folder, below_it, names in os.walk(os.path.join(tree, src)):
                # (a folder with a project file of its own is another project)
                below_it[:] = [
                    b
                    for b in below_it
                    if not os.path.exists(os.path.join(folder, b, "antt-project.json"))
                ]
                found += [
                    os.path.relpath(os.path.join(folder, n), tree)
                    for n in names
                    if n.endswith(".antt")
                ]
    return sorted(p for p in set(found) if below is None or inside(below, p))


def called_incorrectly(what):
    print(f"paste_back.py: {what}", file=sys.stderr)
    sys.exit(2)


def project_above(tree, folder):
    """The folder's project: the nearest folder at or above it, below the tree, that has a project file."""
    at = folder
    while not os.path.exists(os.path.join(tree, at, "antt-project.json")):
        if at in ("", "."):
            called_incorrectly(
                f"no antt-project.json stands in {folder} or above it, below {tree}"
            )
        at = os.path.dirname(at) or "."
    return at


def linked_copy(source, target):
    """A copy that shares its files with the source by hard links; a plain copy where the file system gives no links."""
    os.makedirs(os.path.dirname(target), exist_ok=True)
    if (
        subprocess.run(
            ["cp", "-al", source, target], stderr=subprocess.DEVNULL
        ).returncode
        != 0
    ):
        shutil.rmtree(target, ignore_errors=True)
        subprocess.run(["cp", "-a", source, target], check=True)
    # (a symbolic link to a file may lead out of the copy, so the file takes its place)
    for at, _, names in os.walk(target):
        for link in filter(os.path.islink, (os.path.join(at, it) for it in names)):
            real = os.path.join(source, os.path.relpath(link, target))
            if os.path.isfile(real):
                os.remove(link)
                shutil.copy(real, link)


class Farm:
    """One worker's copy of the folders that the projects need, and how it runs antt there."""

    def __init__(self, options, number):
        self.options = options
        self.root = os.path.join(options.out, "work", f"farm-{number}")
        self.cache = os.path.join(options.out, "work", f"cache-{number}")
        need = set()
        for project in options.all_projects:
            need |= {
                *projects_of(options.tree, project),
                *library_folders(options.tree, project),
            }
        for folder in sorted(need):
            # (an absolute path makes the copy its own source, and a failed cp then deletes it)
            if os.path.isabs(folder) or folder.split(os.sep)[0] == os.pardir:
                called_incorrectly(
                    f"{folder}: a project, its mounts and its src have to be relative paths inside --tree"
                )
        for folder in sorted(need):
            if not any(other != folder and inside(other, folder) for other in need):
                linked_copy(
                    os.path.join(options.tree, folder),
                    os.path.normpath(os.path.join(self.root, folder)),
                )

    def antt(self, arguments, cwd=None):
        o = self.options
        try:
            return subprocess.run(
                [o.antt, *arguments, *o.flags], cwd=cwd, capture_output=True, timeout=o.seconds,
                env=dict(os.environ, ANTT_CACHE_DIR=self.cache),
            )  # fmt: skip
        except subprocess.TimeoutExpired:
            return None

    def begin(self, path):
        """Before a file's work: a cache of its own, as the run that filled the shared one left it."""
        self.path = path
        shutil.rmtree(self.cache, ignore_errors=True)
        linked_copy(os.path.join(self.options.out, "work", "cache"), self.cache)

    def end(self):
        """After it: the file as the tree has it."""
        self.put(None)
        shutil.rmtree(self.cache, ignore_errors=True)

    def put(self, text):
        """The file gets a new text (None: the tree's own again). The old file is replaced, never written into: the
        tree shares it."""
        target = os.path.join(self.root, self.path)
        if not inside(os.path.realpath(self.root), os.path.realpath(target)):
            raise AssertionError("a symbolic link leads from the copy back to the tree")
        beside = target + ".new"
        if os.path.lexists(beside):
            os.remove(
                beside
            )  # (the tree may hold a file of that name, which the copy shares)
        if text is None:
            shutil.copyfile(os.path.join(self.options.tree, self.path), beside)
        else:
            with open(beside, "w", encoding="utf8") as f:
                f.write(text)
        os.replace(beside, target)

    def report(self, text, holes=True):
        """antt's report of the file with this text, as data; None if antt gave none."""
        self.put(text)
        began = time.monotonic()
        ran = self.antt(
            ["report"]
            + (["--allow-holes"] if holes else [])
            + [os.path.join(self.root, self.path)]
        )
        # (how long that call took, by the wall clock)
        self.took = round(time.monotonic() - began, 3)
        try:
            return json.loads(ran.stdout)
        except (AttributeError, ValueError):
            return None


def goals_by_name(report):
    """The report's goals by the names of their holes. A hole that was elaborated more than once has several."""
    found = collections.defaultdict(list)
    for declaration in report["declarations"]:
        for goal in declaration.get("goals") or []:
            if goal.get("name"):
                found[goal["name"]].append(goal)
    return found


def unnamed(goal):
    """The names under which a goal's context shows the variables that the text does not name."""
    return [
        e["name"]
        for e in goal.get("context") or []
        if not e.get("in_scope") and e["name"] != "_"
    ]


NO_REPORT = {
    "kind": "NoReport",
    "message": "antt gave no report: it crashed, or did not end in time",
}


def stop_of(report):
    """What kept antt from judging the file's declarations: the error that stopped the file, NO_REPORT, or None."""
    return report.get("stopped") if report else NO_REPORT


def pinned(stopped, ranges, prints):
    """Whose piece stops the file: the one that the error's span begins in. If the file stops after all the pieces, the
    first of the prints, (owner, text), that leaves a bracket open. None if nothing says, as after a crash."""
    if stopped is NO_REPORT:
        return None
    owner = owner_at(ranges, stopped.get("span"))
    if owner is None:
        owner = next((o for o, text in prints if leaves_a_bracket_open(text)), None)
    return owner


def not_judged(report):
    """What a probe without a record is told: antt's own note on why it did not judge one, if the report has such a note."""
    notes = [
        str(n.get("message") or n)
        for d in report["declarations"]
        for n in d.get("notes") or []
        if "probe not judged" in str(n)
    ]
    return {
        "kind": "NotJudged",
        "message": notes[0]
        if notes
        else "antt did not judge the probe, and says nothing of it",
    }


def first_fault(declaration):
    """What a declaration that is not admitted is told first, as an error's kind, message and span."""
    for error in declaration.get("errors") or []:
        return error
    for open_one in declaration.get("obligations") or []:
        return {
            "kind": "Unsolved",
            "message": shown(open_one.get("type")) or "",
            "span": open_one.get("span"),
        }
    return {"kind": str(declaration.get("status")), "message": "", "span": None}


# ---------------------------------------------------------------------------------------------------------------
# The makers. Each takes a file and gives rows, one for each print.
# ---------------------------------------------------------------------------------------------------------------


def bytes_of(printed):
    return None if printed is None else len(printed.encode("utf8"))


def sum_of(printed):
    return hashlib.sha256((printed or "").encode("utf8")).hexdigest()[:16]


def row(maker, project, path, declaration, token, what, printed, **more):
    """A row of the output. Its first eight fields name the check: 'compare' joins two runs by them."""
    return {
        "maker": maker, "project": project, "file": path, "declaration": declaration,
        "line": token.line + 1, "column": token.column + 1, "what": what, "entry": more.pop("entry", None),
        "text": printed, "sum": sum_of(printed), "bytes": bytes_of(printed),
        "verdict": None, "kind": None, "message": None, "whose": None, "at": None, "tool": VERSION,
        "blanks": blanks_in(printed), "underscores": underscores_in(printed), **more,
    }  # fmt: skip


def settle(a_row, verdict, kind=None, message=None, whose=None):
    a_row.update(verdict=verdict, kind=kind, message=message, whose=whose, at=None)


def refuse(a_row, error, whose="the print's", at=None):
    """'at' says where in a probe the refusal stands: "print", "held", "frame", or "outside" the probe."""
    settle(a_row, "refused", whose=whose, **said(error))
    a_row["at"] = at


def can_be_pasted(a_row, out_of_scope=(), beside_other_holes=False):
    """Settles a row whose print is not worth pasting, and says whether it is worth it. A print that holds a blank beside other holes is
    not: its hole is made again by itself (class Holes), and the mark ?N stands until then. The binders that a sentence's term is pasted beneath
    are looked at too: they are pasted with it."""
    printed, beneath = a_row["text"], a_row.get("beneath") or ""
    if printed is None:
        settle(a_row, "not tried", "nothing is printed")
    elif a_row["what"] == "note":
        settle(
            a_row,
            "not tried",
            "a note that a context line is too large to show: nothing to paste",
        )
    elif mark_in(printed) or mark_in(beneath):
        settle(a_row, "marked", mark_in(printed) or mark_in(beneath))
    elif beside_other_holes and blanks_in(printed):
        settle(a_row, "marked", "?N")
    # (Of the print every token counts, a label too, as in every version: "f {α = M}" is taken to mention α. That errs toward "not tried". To
    # mend it would move rows of goals, refusals and sentences, and wants a version and a count of its own.)
    elif set(out_of_scope) & (
        {
            name
            for word in {t.text for t in tokens(printed)} | names_used_in(beneath)
            for name in (word, word.split(".")[0])  # (x.f mentions x)
        }
    ):
        settle(a_row, "not tried", "it mentions a variable that the text does not name")
    return a_row["verdict"] is None


def names_used_in(printed):
    """The tokens of a text, without the labels: in "f {α = M}" and "record {α = M; β = N}" α and β name an argument or a field, and no variable.
    (A record TYPE's labels, "record {α : ℕ}", are left in: that errs toward "not tried".)"""
    toks = tokens(printed)
    return {
        t.text
        for k, t in enumerate(toks)
        if not (
            0 < k < len(toks) - 1
            and toks[k - 1].text in ("{", ";")
            and toks[k + 1].text == "="
        )
    }


def telescope(text, definition):
    """The arguments that the signature names or counts, in order: (its opening bracket if it is implicit or an instance,
    else "", its name or None). What stands between two arrows is a row of binders, (x y : A) {z : B} ⦃w : C⦄, or the type
    of one argument without a name. What stands after the last arrow is the result."""
    found = []
    for lo, hi in text.split(definition.colon + 1, definition.signature_end, "→"):
        groups = [k for k in text.level(lo, hi)]
        if all(
            text.toks[k].text in "({⦃" and text.find(k + 1, text.pairs[k], ":")
            for k in groups
        ):
            for k in groups:
                names = range(k + 1, text.find(k + 1, text.pairs[k], ":"))
                bracket = text.toks[k].text.strip("(")
                found += [(bracket, text.toks[j].text) for j in names]
        elif hi < definition.signature_end:
            found.append(("", None))
    return found


def leading_implicits(text, definition):
    """The leading implicit and instance arguments: (its opening bracket, its name)."""
    return list(
        itertools.takewhile(lambda argument: argument[0], telescope(text, definition))
    )


def bracketed(bracket, words):
    return bracket + words + OPENS[bracket]


def naming_the_implicits(text, definition, clause):
    """The edits that make the clause bind, as {x = x} or ⦃x = x⦄, each implicit or instance argument that it passes over;
    none if the clause's patterns cannot be laid beside the signature's arguments."""
    toks = text.toks
    if toks[clause.lo].text != definition.name:
        return []  # it is written with its operator between the patterns
    patterns, edits = list(text.level(clause.lo + 1, clause.equals)), []
    for implicit, name in telescope(text, definition):
        braces = bool(patterns) and toks[patterns[0]].text in ("{", "⦃")
        if implicit and braces and toks[patterns[0] + 1].text == name:
            patterns.pop(0)
        elif implicit and patterns:
            edits.append(
                (
                    toks[patterns[0]].start,
                    toks[patterns[0]].start,
                    [(None, bracketed(implicit, f"{name} = {name}") + " ")],
                )
            )
        elif implicit == "⦃" and toks[clause.equals + 1].text == "λ":
            break  # the λ may bind it
        elif implicit:
            edits.append(
                (
                    toks[clause.equals - 1].end,
                    toks[clause.equals - 1].end,
                    [(None, " " + bracketed(implicit, f"{name} = {name}"))],
                )
            )
        elif braces:
            return []
        elif not patterns:
            break
        else:
            patterns.pop(0)
    return edits


def signatures(farm, project, path, source):
    """After each definition stands a copy of its signature, pb·K, with a hole for its body. The hole's goal, with the
    leading implicit binders in front, is the print. Then pb·K gets the print for its type and the definition's name
    for its body, so it is admitted if the print reads back as a type that the definition has."""
    text = Text(source)
    definitions = [d for d in outline(text) if d.clauses]
    rows = [
        row(
            "signatures", project, path, d.name, text.toks[d.name_at], "signature", None
        )
        for d in definitions
    ]

    def texts(heads, live, names=()):
        """The file with, after each live definition K, the two lines that heads[K] = (type, left, right) gives, under the lines that bring 'names'."""
        edits = at_the_head(dict(names))
        for k in live:
            d, (its_type, left, right) = definitions[k], heads[k]
            pad, at = " " * d.column, text.toks[d.hi - 1].end
            levels = declaring(d.levels)
            lines = f"{pad}pb·{k}{levels} : {its_type}\n{pad}pb·{k}{left} = {right}"
            edits.append((at, at, [(None, "\n\n"), (k, lines)]))
        return lay(source, edits)

    def judged(heads, live, on_refusal, names=()):
        """Runs the file with those lines until it parses. Calls on_refusal(K, error) for each K that is not admitted."""
        live = set(live)
        while live:
            laid, ranges = texts(heads, sorted(live), names)
            report = farm.report(laid, holes=False)
            stopped = stop_of(report)
            if not stopped:
                listed = {short(d["name"]): d for d in report["declarations"]}
                for k in sorted(live):
                    mine = listed.get(f"pb·{k}")
                    if not mine:
                        on_refusal(
                            k,
                            {
                                "kind": "NotJudged",
                                "message": "the report does not list the check",
                            },
                        )
                    elif mine["status"] != "admitted":
                        on_refusal(k, first_fault(mine))
                return
            culprit = pinned(stopped, ranges, ((k, heads[k][0]) for k in sorted(live)))
            if culprit is None and len(live) > 1:
                # Nothing says which check it is: each is run by itself.
                for k in sorted(live):
                    judged(heads, [k], on_refusal, names)
                return
            culprit = min(live) if culprit is None else culprit
            on_refusal(culprit, stopped)
            live.discard(culprit)

    written = {
        k: text.written(d.colon + 1, d.signature_end) for k, d in enumerate(definitions)
    }
    everyone = list(range(len(definitions)))
    # For each definition's leading implicits: (its bracket, its own name, the name that the goal shows it under).
    binds = {k: [] for k in everyone}

    def by_name(triples):
        return "".join(
            " " + bracketed(bracket, f"{label} = {value}")
            for bracket, label, value in triples
        )

    found, why_none = {}, "the copy of the signature shows no goal"
    for naming in (False, True):
        heads = {
            k: (
                written[k],
                by_name(binds[k]),
                f"?pb{k}",
            )
            for k in everyone
        }
        report = farm.report(texts(heads, everyone)[0])
        if not report or report.get("stopped"):
            why_none = (
                "with the copies the file stops: " + str(report["stopped"].get("kind"))
                if report
                else "antt gave no report of the text with the copies"
            )
            break
        for k, goals in (
            (int(name[2:]), goals)
            for name, goals in goals_by_name(report).items()
            if name[:2] == "pb"
        ):
            if len(goals) == 1 and (not naming or not unnamed(goals[0])):
                found[k] = goals[0]
            if not naming and len(goals) == 1:
                own = leading_implicits(text, definitions[k])
                names = unnamed(goals[0])
                if len(own) != len(names):
                    own = [("{", name) for name in names]
                binds[k] = [
                    (bracket, label, name)
                    for (bracket, label), name in zip(own, names, strict=True)
                ]
    heads, controls = {}, {}
    for k, a_row in enumerate(rows):
        goal = found.get(k)
        if goal is None:
            settle(a_row, "not tried", why_none)
            continue
        named = not unnamed(goal)
        brackets = {name: bracket for bracket, _, name in binds[k]}
        front = [e for e in goal.get("context") or [] if e["name"] in brackets]
        pieces = [shown(e.get("type")) for e in front] + [shown(goal.get("goal"))]
        if None in pieces or any(e.get("kind") != "term" for e in front):
            settle(
                a_row, "not tried", "a leading binder is no plain variable with a type"
            )
            continue
        shows(
            a_row,
            "".join(
                bracketed(brackets[e["name"]], f"{e['name']} : {t}") + " → "
                for e, t in zip(front, pieces[:-1], strict=True)
            )
            + pieces[-1],
        )
        if can_be_pasted(a_row):
            d = definitions[k]
            call = d.name + (" {" + ", ".join(d.levels) + "}" if d.levels else "")
            bound = binds[k] if named else []
            heads[k] = (
                a_row["text"],
                by_name((b, name, name) for b, _, name in bound),
                call + by_name(bound),
            )
            as_written = by_name((b, own, own) for b, own, _ in bound)
            controls[k] = (written[k], as_written, call + as_written)
    no_answer = ("NoReport", "NotJudged")

    def refused(k, error):
        refuse(
            rows[k],
            error,
            "the harness's" if error["kind"] in no_answer else "the print's",
        )

    def control_refused(k, error):
        if error["kind"] not in no_answer:
            rows[k]["whose"] = "the harness's"

    supposed = {k: brought(found[k].get("uses")) for k in heads}
    left = sorted(heads)
    while left:
        together, names = that_agree(left, supposed)
        judged(heads, together, refused, names)
        left = [k for k in left if k not in together]
    # (another print's line can change what this one says: one that is refused is asked again under its own lines alone)
    if any(supposed.values()):
        for k in [k for k in heads if rows[k]["verdict"] == "refused"]:
            settle(rows[k], None)
            judged(heads, [k], refused, supposed[k])
    for k in heads:
        if rows[k]["verdict"] is None:
            settle(rows[k], "read back")
    # The control: the same two lines with the signature as the source writes it. If that is refused too, the fault
    # lies in the two lines or in where they stand, and not in the print.
    judged(
        controls,
        [k for k in heads if rows[k]["whose"] == "the print's"],
        control_refused,
    )
    return rows


def leading_binders(a_type):
    """What a type's leading implicit and instance binders bind, each with its bracket: A and x of "{A : T} → ⦃x : C A⦄ → B"."""
    text, names, k = Text(a_type), [], 0
    while text.pairs is not None and k < len(text.toks) and text.toks[k].text in "{⦃":
        colon = text.find(k + 1, text.pairs[k], ":")
        if not colon:
            break
        names += [(text.toks[k].text, text.toks[j].text) for j in range(k + 1, colon)]
        k = text.pairs[k] + 1
        if k < len(text.toks) and text.toks[k].text == "→":
            k += 1
    return names


def module_line_as_a_block(source):
    """A file with the line module {ℓ}, or mod M {ℓ} where, has no place outside its section, so the line becomes a block round the declarations."""
    levels = r"(\{[^:\n]*\})"
    line = re.search(rf"^(module) {levels}\n\n", source, re.M) or re.search(
        rf"^(mod) (?!_ )\S+ {levels} where\n\n", source, re.M
    )
    if not line:
        return source
    body = "".join("  " + it for it in source[line.end() :].splitlines(keepends=True))
    return f"{source[: line.start()]}{line[1]} _ {line[2]} where\n\n{body}"


def commands(farm, project, path, source):
    """What antt type prints of each definition of the file, those of its mod _ blocks too. It is printed for a reader who writes after the
    file's last line, so there it is pasted:
        pb·tK : TYPE
        pb·tK = the name
    pb·tK is admitted only if the print reads back as a type that the definition has."""
    source = module_line_as_a_block(source)
    text = Text(source)
    definitions = [d for d in outline(text) if d.clauses]
    file = os.path.join(farm.root, path)
    rows = [
        row("commands", project, path, d.name, text.toks[d.name_at], "type", None)
        for d in definitions
    ]
    farm.put(None)
    for a_row, d in zip(rows, definitions, strict=True):
        ran = farm.antt(["type", file, d.name])
        if ran is None:
            refuse(a_row, NO_REPORT, "the harness's")
        elif ran.returncode != 0:
            settle(
                a_row,
                "not tried",
                f"antt type gives no answer: exit status {ran.returncode}",
            )
        else:
            printed = squeezed(ran.stdout.decode("utf8", "replace")) or None
            shows(a_row, printed)
            can_be_pasted(a_row)

    def laid(live):
        parts = []
        for k in live:
            d = definitions[k]
            # (after the file's last line a block's level parameters are the definition's own, and come first)
            every = [*d.outer, *d.levels]
            levels = declaring(every)
            call = d.name + (" {" + ", ".join(every) + "}" if every else "")
            # (The leading implicit arguments are handed on by name. Left to antt, one that stands only under a call, A in {x : A 0}, stays open.)
            # (Under names of this tool's own: one spelled like a constructor in scope would be a pattern.)
            binders = enumerate(leading_binders(rows[k]["text"]))
            binds = "".join(
                " " + bracketed(bracket, f"{x} = a·{j}") for j, (bracket, x) in binders
            )
            parts += [
                (None, f"\n\npb·t{k}{levels} : "),
                ((k, "print"), rows[k]["text"]),
                ((k, "held"), f"\npb·t{k}{binds} = {call}{binds}"),
            ]
        return lay(source, [(len(source), len(source), parts + [(None, "\n")])])

    def whose(k, ranges, fault):
        """A refusal inside the print is the print's, and so is a mismatch at the name that is held against it: the print was read, as another
        type. Any other is laid on what this tool wrote."""
        at = owner_at(ranges, fault.get("span"))
        mine = at == (k, "print") or (
            at == (k, "held") and fault["kind"] == "TypeMismatch"
        )
        return "the print's" if mine else "the harness's"

    def judged(live):
        """Runs the file with these checks after it until it parses, and gives each its verdict."""
        live = list(live)
        while live:
            whole, ranges = laid(live)
            report = farm.report(whole, holes=False)
            stopped = stop_of(report)
            if not stopped:
                break
            # (A print that leaves a bracket open comes first: the file then stops at its end, which is where the last check ends.)
            prints = [((k, "print"), rows[k]["text"]) for k in live]
            left_open = (at for at, printed in prints if leaves_a_bracket_open(printed))
            culprit = (
                None
                if stopped is NO_REPORT
                else next(left_open, None) or pinned(stopped, ranges, prints)
            )
            if culprit is None and len(live) > 1:
                # Nothing says which check it is: each is run by itself.
                for k in live:
                    judged([k])
                return
            k = live[0] if culprit is None else culprit[0]
            in_the_print = culprit is not None and culprit[1] == "print"
            refuse(rows[k], stopped, "the print's" if in_the_print else "the harness's")
            live.remove(k)
        if not live:
            return
        listed = {short(d["name"]): d for d in report["declarations"]}
        for k in live:
            mine = listed.get(f"pb·t{k}")
            if not mine:
                said_so = "the report does not list the check"
                refuse(
                    rows[k], {"kind": "NotJudged", "message": said_so}, "the harness's"
                )
            elif mine["status"] != "admitted":
                fault = first_fault(mine)
                at = owner_at(ranges, fault.get("span"))
                refuse(rows[k], fault, whose(k, ranges, fault), at[1] if at else None)
            else:
                settle(rows[k], "read back")

    judged(k for k, a_row in enumerate(rows) if a_row["verdict"] is None)
    # The control: the same two lines with the signature as the source writes it. If antt takes those, the fault lies in the print after all.
    # (A block's definition has none: its signature leaves the block's parameters out.)
    doubted = [
        k
        for k, a_row in enumerate(rows)
        if a_row["whose"] == "the harness's"
        and a_row["kind"] not in ("NoReport", "NotJudged")
        and not definitions[k].under
    ]
    prints = {k: rows[k]["text"] for k in doubted}
    for k in doubted:
        d = definitions[k]
        rows[k]["text"] = text.written(d.colon + 1, d.signature_end)
    report = farm.report(laid(doubted)[0], holes=False) if doubted else None
    listed = {short(d["name"]): d for d in (report or {}).get("declarations") or []}
    for k in doubted:
        rows[k]["text"] = prints[k]
        mine = listed.get(f"pb·t{k}")
        taken = bool(mine) and mine["status"] == "admitted"
        rows[k]["control"] = (
            "admitted" if taken else "not admitted" if mine else "not judged"
        )
        if taken:
            rows[k]["whose"] = "the print's"
    return rows


# What the maker "advice" writes after a file's last line: a function that forgets its argument's type. So the implicit arguments of what it is
# handed are determined by nothing.
FORGETS = (
    "\n\ndata pb·U : Type 0 where\n  pb·u : pb·U\n\n"
    "pb·k {pb·ℓ} : {C : Type pb·ℓ} → C → pb·U\npb·k c = pb·u\n"
)
SLOT = "▢"


def advice(farm, project, path, source):
    """antt says of an implicit argument that nothing determines: "to decide it, write: f {A = ▢}". Is that so?
    Each name that the file's clauses write is handed, after the file's last line, to a function that forgets its type:
        pb·dK : pb·U
        pb·dK = pb·k (NAME)
    Where NAME has implicit arguments, antt cannot decide them, and its report gives for each an edit as data: the text to write, and the
    place that it is to stand at. The edit is the print. It is made in a declaration of its own, with _ for ▢ (for a level: 0). It has read back
    if its head is the name as the file writes it, antt then refuses nothing there, and its report no longer lists that argument as undetermined.
    A name that draws no edit has a row that says why."""
    text = Text(source)
    names, within = [], {}
    for clause, _, top in every_clause(outline(text)):
        for token in text.toks[clause.equals + 1 : clause.body_end]:
            if PLAIN_NAME.match(token.text) and token.text not in RESERVED:
                if token.text not in within:
                    names.append((token.text, token))
                    # (the definition of the file in which the name is first written: the row's 'declaration')
                    within[token.text] = top

    def judged(bodies):
        """The report's word on each of these declarations, {key: its right-hand side}, after the file's last line: {key: (its declaration in the
        report, where its right-hand side begins, in bytes)}. One that stops the file has {"stopped": the error} for its declaration."""
        live, found = dict(bodies), {}
        while live:
            parts = [(None, FORGETS)]
            for key, body in live.items():
                parts += [
                    (None, f"\npb·d{key} : pb·U\npb·d{key} = "),
                    (key, body),
                    (None, "\n"),
                ]
            whole, ranges = lay(source, [(len(source), len(source), parts)])
            report = farm.report(whole, holes=False)
            stopped = stop_of(report)
            if not stopped:
                listed = {short(d["name"]): d for d in report["declarations"]}
                begins = {key: first for first, _, key in ranges}
                for key in live:
                    found[key] = (listed.get(f"pb·d{key}"), begins[key])
                return found
            culprit = (
                None if stopped is NO_REPORT else owner_at(ranges, stopped.get("span"))
            )
            if culprit is None and len(live) > 1:
                # Nothing says which it is: each half is run by itself.
                keys = list(live)
                for half in (keys[: len(keys) // 2], keys[len(keys) // 2 :]):
                    found.update(judged({key: live[key] for key in half}))
                return found
            culprit = next(iter(live)) if culprit is None else culprit
            found[culprit] = ({"stopped": stopped}, 0)
            del live[culprit]
        return found

    def a_row_for(name, token, printed, **more):
        rows.append(
            row(
                "advice",
                project,
                path,
                within[name],
                token,
                "decide",
                printed,
                written=name,
                **more,
            )
        )
        return rows[-1]

    first = judged({str(k): f"pb·k ({name})" for k, (name, _) in enumerate(names)})
    rows, edited = [], {}
    for k, (name, token) in enumerate(names):
        mine, begins = first[str(k)]
        body = f"pb·k ({name})".encode()
        undetermined = (mine or {}).get("obligations") or []
        asked = [
            (o, e)
            for o in undetermined
            for e in (o.get("decided_by") or [])[:1]
            # (the forgetful function's own arguments are undetermined too: that is this tool's doing)
            if not e["edit"].startswith("pb·k")
        ]
        if not mine:
            said_so = "the report does not list the declaration"
            refuse(
                a_row_for(name, token, None),
                {"kind": "NotJudged", "message": said_so},
                "the harness's",
            )
        elif mine.get("stopped") and mine["stopped"]["kind"] == "NoReport":
            refuse(a_row_for(name, token, None), mine["stopped"], "the harness's")
        elif mine.get("stopped"):
            settle(
                a_row_for(name, token, None),
                "not tried",
                "the name by itself stops the file: a keyword",
            )
        elif mine.get("errors"):
            why = "the name by itself is refused after the file's last line: " + str(
                mine["errors"][0]["kind"]
            )
            settle(a_row_for(name, token, None), "not tried", why)
        elif not asked:
            others = [o for o in undetermined if not (o.get("decided_by") or [])]
            why = (
                "antt advises no edit for what is undetermined"
                if others
                else "nothing of it is undetermined"
            )
            settle(a_row_for(name, token, None), "not tried", why)
        for j, (o, e) in enumerate(asked):
            a_row = a_row_for(
                name, token, e["edit"], entry=j, asks=o["origin"].get("describe")
            )
            lo, hi = (at - begins for at in e["at"]["bytes"])
            if "…" in e["edit"]:
                settle(a_row, "marked", "…")
            elif SLOT not in e["edit"] or not 0 <= lo <= hi <= len(body):
                settle(
                    a_row,
                    "not tried",
                    "the edit has no slot, or its place is not in what this tool wrote",
                )
            elif e["edit"].lstrip("(").split(" {")[0].rstrip(")") != (
                body[lo:hi].decode("utf8")
            ):
                said_so = "the edit's head is not the name as the file writes it"
                refuse(a_row, {"kind": "AnotherHead", "message": said_so})
            else:
                # (A blank and no hole: beside a hole antt lists what hangs on it under the hole, and no longer as undetermined.)
                level = shown(e.get("slot_type")) == "Level"
                fills = "0" if level else "_"
                done = (
                    body[:lo]
                    + e["edit"].replace(SLOT, fills).encode("utf8")
                    + body[hi:]
                )
                edited[f"{k}·{j}"] = (a_row, done.decode("utf8"))
    second = judged({key: body for key, (_, body) in edited.items()})
    for key, (a_row, _) in edited.items():
        mine, _ = second[key]
        if not mine:
            said_so = "the report does not list the declaration"
            refuse(a_row, {"kind": "NotJudged", "message": said_so}, "the harness's")
        elif mine.get("stopped"):
            whose = (
                "the harness's"
                if mine["stopped"]["kind"] == "NoReport"
                else "the print's"
            )
            refuse(a_row, mine["stopped"], whose)
        elif mine.get("errors"):
            refuse(a_row, mine["errors"][0])
        elif any(
            (o.get("origin") or {}).get("describe") == a_row["asks"]
            for o in mine.get("obligations") or []
        ):
            said_so = (
                "with the edit made, antt still lists that argument as undetermined"
            )
            refuse(a_row, {"kind": "StillUndetermined", "message": said_so})
        else:
            settle(a_row, "read back")
    return rows


def every_clause(definitions):
    """(clause, its definition, the name of the file's definition that it belongs to), where blocks' clauses too."""
    found = []

    def of(definition, top):
        for clause in definition.clauses:
            found.append((clause, definition, top))
            for helper in clause.helpers:
                of(helper, top)

    for definition in definitions:
        of(definition, definition.name)
    return found


def not_admitted(report):
    """The declarations that are refused for a reason of their own; if there is none, those that rest on one."""
    bad = [
        d
        for d in report["declarations"]
        if d["status"] not in ("admitted", "has-holes")
    ]
    own = [
        d
        for d in bad
        if str(first_fault(d).get("kind")) != "DependsOnUnadmitted"
        and d["status"] != "skipped"
    ]
    return own or bad


def with_the_implicits_named(farm, source):
    """The text with each clause binding the implicit arguments of its signature that it passes over. A goal shows a
    variable that the clause does not name as "(not in scope)", and a print that mentions it cannot be pasted. The
    clauses of a definition that antt does not admit with the new binders stay as they are; if the file stops with
    them, or antt gives no report, all the file's clauses do."""
    text = Text(source)
    binders = collections.defaultdict(list)  # by the file's definition
    for clause, definition, top in every_clause(outline(text)):
        binders[top] += naming_the_implicits(text, definition, clause)
    while binders:
        laid = lay(source, [edit for edits in binders.values() for edit in edits])[0]
        report = farm.report(laid, holes=False)
        if not report or report.get("stopped"):
            return source
        named = {short(d["name"]) for d in not_admitted(report)}
        refused = {top for top in binders if reported(top) in named}
        if not refused:
            return laid
        for top in refused:
            del binders[top]
    return source


def spread(all_places, most):
    """At most 'most' places of each definition, spread evenly over its places: {its number among all: the place}."""
    by_definition = collections.defaultdict(list)
    for n, place in enumerate(all_places):
        by_definition[place.definition].append(n)
    kept = []
    for mine in by_definition.values():
        kept += (
            [mine[i * len(mine) // most] for i in range(most)]
            if most and len(mine) > most
            else mine
        )
    return {n: all_places[n] for n in sorted(kept)}


def outermost(some_places):
    """Those of the places that stand inside no other of them."""
    found, end = {}, 0
    for n, place in sorted(
        some_places.items(), key=lambda item: (item[1].lo, -item[1].hi)
    ):
        if place.lo >= end:
            found[n], end = place, place.hi
    return found


def one_alone(some_places):
    """The first of the places, by itself."""
    return dict(sorted(some_places.items())[:1])


def one_of_each_definition(some_places):
    """One place of each definition: {its number: the place}. A where-bound function counts with its definition, and each
    member of a mutual block is a definition of its own."""
    found = {}
    for n, place in some_places.items():
        found.setdefault(place.definition, (n, place))
    return dict(found.values())


class Holes:
    """The maker "goals" on one file. Holes are made in the clauses, as many at a time as do not stand inside one
    another. Each hole's goal and the lines of its context are the prints. Then the hole becomes a probe,
        {! let c·0 : LINE 0 = x0 in ... let hh : GOAL = ?q in hh !}
    so antt reads each print where it was printed, compares each line's type with the variable's, and the goal with
    the type that is expected there. antt judges each probe of a declaration alone, and its refusal has a span, which
    says whose print it is about. That print is taken out and the rest is asked again.
    A GOAL LAID OUT BY SHAPE is a print more, in a probe of its own, pasted over its lines.
    A TEXT FILLED OVER LINES, a goal's stated type or a line's type, is a print more beside the same text on one line,
    pasted over its lines where that is pasted and held as that is. Its row says how the one line fared ('on_one_line').
    A HOLE BY ITSELF. Beside another hole a hole can show a blank, ?N, that it would not show alone. So each hole with
    a print that holds ?N is made once more with no other hole in its definition, and what it shows replaces those
    prints.
    THE SECOND HEARING. A print can be refused only because of the holes: a definition with a hole does not compute,
    and something that the term at the hole decided stays open. So in the end the refused prints of each
    place, and every print that holds a blank, are asked once more, in a text without a hole: round brackets for the probe's, the term that stood there
    for ?q, and no other change to the file. The definition is then admitted or not, and that verdict counts.
    A BLANK THAT STAYS. What a hole shows by itself is pasted also where it still holds ?N, which antt reads as _
    (a blank). Beside ?q such a blank may stay open without harm. So every print that holds one gets the
    second hearing, whatever the first said: there an open blank keeps the definition from being admitted.
    THE PRINTER'S OWN BLANK. For an argument that a function never uses antt prints _. The other holes do not cause
    it, so no hole is made again for it. A print that holds one is pasted as it stands and gets the second hearing too.
    EACH HOLE ALONE (--alone). A definition with a hole does not compute, so beside holes in other definitions a goal's second forms
    can stop early. With this option each hole is its file's only hole from the first, none is made again, and its rows say so
    ('only_hole')."""

    def __init__(self, farm, project, path, source, listed=None):
        self.farm, self.project, self.path = farm, project, path
        # The rows give lines and columns of the tree's own text.
        self.original = Text(source)
        self.where = places(self.original, outline(self.original))
        # (the clauses keep their own left-hand sides)
        self.as_written = getattr(farm.options, "as_written", False)
        self.source = (
            source if self.as_written else with_the_implicits_named(farm, source)
        )
        self.text = Text(self.source)
        self.places = places(self.text, outline(self.text))
        if [p.kind for p in self.places] != [p.kind for p in self.where]:
            raise AssertionError("naming the implicits moved the places")
        self.pending = spread(self.places, farm.options.most)
        if listed is not None:
            # (the holes of a list are known by where they stand in the tree's own text, and by their definitions)
            self.pending = {
                n: place
                for n, place in enumerate(self.places)
                if listed.get(self.span(n)) == place.definition
            }
            if len(self.pending) != len(listed):
                raise AssertionError(
                    f"{len(listed) - len(self.pending)} of the list's {len(listed)} holes here stand at no place of this text: "
                    "the list was made for another text"
                )
        # (each hole is made as the file's only hole)
        self.only = farm.options.alone
        # {a hole's number: (how long antt took for its report of the text with that one hole, by the wall clock; the steps of elaborating the hole's definition)}
        self.cost = {}
        # {a hole's number: what the 'use' lines bring that its prints suppose}
        self.supposed = {}
        self.rows, self.asked, self.contexts_done, self.second_hearing = (
            [],
            [],
            set(),
            False,
        )
        # {a hole's number: its rows whose prints held ?N when it was first made}
        self.blank = {}
        # (the holes whose display by shape has a row; and each hole with a second form of it that has one)
        self.shaped = set()
        self.second_forms = set()
        # (the holes whose stated type in lines has a row; and each hole with the number of a line of its context whose type in lines has one)
        self.stated = set()
        self.lined = set()
        # (the holes that are made again by itself for a row of REST_OF_A_GOAL alone; and the contexts whose values have rows)
        self.for_the_rest = set()
        self.values_done = set()

    def span(self, n):
        """Where place n stands in the tree's own text, in characters: its first, and the one after its last."""
        toks, place = self.original.toks, self.where[n]
        return toks[place.lo].start, toks[place.hi - 1].end

    def row(self, n, place, what, printed, **more):
        token = self.original.toks[self.where[n].lo]
        more.update(
            place=place.kind,
            under=" ".join(place.under),
            alone=False,
            span=list(self.span(n)),
        )
        if self.only:
            more.update(only_hole=True)
            more.update(
                zip(("seconds", "steps"), self.cost.get(n, (None, None)), strict=True)
            )
        if self.as_written:
            more.update(as_written=True)
        self.rows.append(
            row(
                "goals",
                self.project,
                self.path,
                place.definition,
                token,
                what,
                printed,
                **more,
            )
        )
        return self.rows[-1]

    @staticmethod
    def shows_by_itself(a_row, printed):
        shows(a_row, printed)
        a_row["alone"] = True
        settle(a_row, None)

    def give_up(self, live, ns, why):
        for n in list(ns):
            place = live.pop(n)
            del self.pending[n]
            for r in self.blank.get(n, ()):
                self.shows_by_itself(r, None)
            for r in self.blank.get(n) or [self.row(n, place, "goal", None)]:
                settle(r, "not tried", why)

    def laid(self, parts_of, names=()):
        """The text with each of these places giving way to its parts, under the lines that bring 'names'."""
        toks = self.text.toks
        return lay(
            self.source,
            at_the_head(dict(names))
            + [(toks[p.lo].start, toks[p.hi - 1].end, parts) for p, parts in parts_of],
        )

    def begin_turn(self, choose):
        """Makes holes at the pending places that 'choose' picks. Returns those places and antt's report."""
        live = choose(self.pending)
        return live, self.bare(live)

    def end_turn(self, live, report):
        """Asks what the holes of a turn show. The texts in lines are asked when all else has its verdict, so what is asked before them is
        what it would be without them."""
        waiting = self.prints(live, report)
        first, then = (
            {
                n: [b for b in probes if (b[0]["what"] in IN_LINES) == in_lines]
                for n, probes in waiting.items()
            }
            for in_lines in (False, True)
        )
        self.ask(live, first)
        self.ask(live, then)
        for n in live:
            del self.pending[n]

    def turns(self, choose):
        """Until no place is pending, makes holes at the places that 'choose' picks, and asks what they show."""
        while self.pending:
            self.end_turn(*self.begin_turn(choose))

    def all(self):
        # (a hole that is the file's only one shows at once what it shows by itself, so none is made again)
        self.turns(one_alone if self.only else outermost)
        return self.rest()

    def rest(self):
        """What follows the first turns: the holes that are made again by themselves, and the second hearing. Returns the rows."""
        # (The holes that only a row of REST_OF_A_GOAL has made again come in later turns of their own: which holes share a turn can move what
        # they show, and the other rows are to be what they were before those kinds were looked at.)
        self.for_the_rest = {
            n
            for n, held in self.blank.items()
            if all(r["what"] in REST_OF_A_GOAL for r in held)
        }
        for later in (False, True):
            self.pending = {
                n: self.places[n]
                for n in self.blank
                if (n in self.for_the_rest) == later
            }
            self.turns(one_of_each_definition)
        self.second_hearing = True
        again = collections.defaultdict(list)
        for r, n, place in self.asked:
            # (A print with a blank, ?N or the printer's _, is heard a second time whatever the first hearing said. Beside ?q a blank may stay
            # open. With the term put back and no hole left, the definition is admitted only if every blank is decided.)
            # (So is every value and every boundary. Beside ?q a face that the place does not require is held to nothing: with the term put back it
            # is held to the term.)
            if (
                r["verdict"] == "refused"
                or something_open(r)
                or r["what"] in ("value", "boundary")
            ):
                settle(r, None)
                again[n, place].append(r)
        for (n, place), batch in again.items():
            self.ask({n: place}, {n: in_probes(batch)})
        self.not_beside_a_refused_type()
        self.beside_the_one_line()
        return self.rows

    def beside_the_one_line(self):
        """Tells each row of IN_LINES how the same text stands on one line, in the goal's row or the line's. Where that has read back and the
        lines have not, the line breaks are at fault."""
        one_line = {
            (tuple(r["span"]), r["entry"], r["what"] == "unfolded"): standing(r)
            for r in self.rows
            if r["what"] in ("goal", "context", "unfolded")
        }
        for r in self.rows:
            if r["what"] in IN_LINES:
                unfolded = r["what"] == "unfolded-lines"
                r["on_one_line"] = one_line[tuple(r["span"]), r["entry"], unfolded]

    def not_beside_a_refused_type(self):
        """The type that a probe writes beside its print has a row of its own, the goal's or the line's. Where that print is refused, a refusal of
        the probe says nothing of the print beside it."""
        refused = {
            (r["declaration"], r["text"])
            for r in self.rows
            if r["what"] in ("goal", "context")
            and r["verdict"] == "refused"
            and r["whose"] == "the print's"
        }
        for r in self.rows:
            beside = (r["declaration"], written_beside(r))
            if r["verdict"] == "refused" and beside in refused:
                settle(r, "not tried", "the type beside it does not read back")

    def bare(self, live):
        """Makes bare holes at the live places and gives antt's report of that text. A hole that antt refuses is given
        up. A definition can also be refused because another one, which it unfolds, has a hole for its body now: its
        places leave 'live' and wait for a later turn, when that other one has its own text again. If every definition
        is refused, nothing is left to wait for: those with a fault of their own are given up, and the rest is tried
        again; if none has one, all are given up."""
        while live:
            laid, ranges = self.laid((p, [(n, f"?pb{n}")]) for n, p in live.items())
            report = self.farm.report(laid)
            if self.only and report:
                for n, p in live.items():
                    steps = [
                        (d.get("steps") or {}).get("elaboration")
                        for d in report.get("declarations") or []
                        if short(d["name"]) == reported(p.definition)
                    ]
                    self.cost.setdefault(
                        n, (self.farm.took, steps[0] if steps else None)
                    )
            if not report:
                self.give_up(
                    live, live, "antt gave no report of the text with the holes"
                )
                continue
            if report.get("stopped"):
                culprit = owner_at(ranges, report["stopped"].get("span"))
                self.give_up(
                    live,
                    [culprit] if culprit in live else live,
                    "with a hole here the file stops: "
                    + str(report["stopped"].get("kind")),
                )
                continue
            refused = {
                short(d["name"]): first_fault(d)
                for d in report["declarations"]
                if d["status"] not in ("admitted", "has-holes")
            }
            culprits = {}
            for first, after, n in ranges:
                fault = refused.get(reported(live[n].definition))
                span = (fault or {}).get("span") or {"bytes": (0, 0)}
                # Is the refused text the hole, or does it hold the hole?
                if span["bytes"][0] <= first and after <= span["bytes"][1]:
                    culprits[n] = "a hole is refused here: " + str(fault["kind"])
            if not culprits and all(
                reported(p.definition) in refused for p in live.values()
            ):
                kinds = {
                    n: str(refused[reported(p.definition)]["kind"])
                    for n, p in live.items()
                }
                own = {
                    n: kind
                    for n, kind in kinds.items()
                    if kind != "DependsOnUnadmitted"
                }
                culprits = {
                    n: "with the holes the definition is refused: " + kind
                    for n, kind in (own or kinds).items()
                }
            for n, why in culprits.items():
                self.give_up(live, [n], why)
            if not culprits:
                for n in [
                    n for n, p in live.items() if reported(p.definition) in refused
                ]:
                    del live[n]
                return report
        return None

    def first_rows(self, n, place, goal):
        """A row for the goal of hole n; one for its display by shape, one for each of its second forms and one for its stated type in
        lines, if it has them; and, if no hole of the definition has shown this context, one for each of its lines that can be asked, and
        one more for each of those that is printed over lines."""
        context = goal.get("context") or []
        faces = bool(given_of(goal) or goal.get("boundary"))
        made = [self.row(n, place, "goal", shown(goal.get("goal")), faces=faces)]
        if goal.get("by_shape"):
            made.append(self.shape_row(n, place, goal))
        made += self.second_form_rows(n, place, goal)
        made += self.stated_lines_rows(n, place, goal)
        whole = (
            place.definition,
            tuple((e["name"], shown(e.get("type"))) for e in context),
        )
        # (Two holes under the same binders have the same lines, read the same way.)
        if whole not in self.contexts_done:
            self.contexts_done.add(whole)
            for at, entry in enumerate(context):
                if (
                    entry.get("in_scope")
                    and entry["name"] != "_"
                    and entry.get("kind") in ("term", "def")
                ):
                    made.append(
                        self.row(
                            n,
                            place,
                            "context",
                            shown(entry.get("type")),
                            entry=at,
                            name=entry["name"],
                            faces=faces,
                        )
                    )
                    made += self.type_lines_rows(n, place, goal, at)
                if NOT_WRITTEN_OUT.search(entry.get("note") or ""):
                    made.append(
                        self.row(
                            n,
                            place,
                            "note",
                            squeezed(entry["note"]),
                            entry=at,
                            name=entry["name"],
                            faces=faces,
                            # (what a note quotes is not pasted, so a ?N in it makes no hole again)
                            blanks=0,
                            underscores=0,
                        )
                    )
        with_values = (*whole, tuple(shown(e.get("value")) for e in context))
        if with_values not in self.values_done:
            self.values_done.add(with_values)
            for at, entry in enumerate(context):
                if (
                    entry.get("in_scope")
                    and entry["name"] != "_"
                    and entry.get("kind") == "def"
                    and entry.get("value")
                ):
                    made.append(
                        self.row(
                            n,
                            place,
                            "value",
                            value_of(entry),
                            entry=at,
                            name=entry["name"],
                            beside=shown(entry.get("type")),
                            faces=faces,
                        )
                    )
        return made + self.rows_of_the_faces(n, place, goal)

    def rows_of_the_faces(self, n, place, goal):
        """A row for the boundary of hole n and one for its "given" line, if it has them. 'beside' is the goal's type, which the probe
        writes beside the print."""
        made = []
        for what, printed, there in (
            ("boundary", boundary_of(goal), goal.get("boundary")),
            ("given", given_of(goal), given_of(goal)),
        ):
            if there:
                made.append(
                    self.row(
                        n,
                        place,
                        what,
                        printed,
                        beside=shown(goal.get("goal")),
                        faces=True,
                    )
                )
        return made

    def shape_row(self, n, place, goal):
        """A row for the display by shape of hole n."""
        self.shaped.add(n)
        return self.row(
            n,
            place,
            "shape",
            by_shape(goal),
            faces=bool(given_of(goal) or goal.get("boundary")),
            whole=goal["by_shape"]["whole"],
        )

    def second_form_rows(self, n, place, goal):
        """A row for each second form of hole n that has none yet."""
        faces = bool(given_of(goal) or goal.get("boundary"))
        made = []
        for what in SECOND_FORMS:
            if second_form(goal, what) and (n, what) not in self.second_forms:
                self.second_forms.add((n, what))
                made.append(
                    self.row(n, place, what, second_form(goal, what), faces=faces)
                )
        return made

    def stated_lines_rows(self, n, place, goal):
        """A row for the stated type of hole n in lines, and one for its normal form, if it has that and no such row yet."""
        faces = bool(given_of(goal) or goal.get("boundary"))
        made = []
        for what, lines in (
            ("stated-lines", stated_lines(goal)),
            ("unfolded-lines", unfolded_lines(goal)),
        ):
            if lines and (n, what) not in self.stated:
                self.stated.add((n, what))
                made.append(self.row(n, place, what, lines, faces=faces))
        return made

    def type_lines_rows(self, n, place, goal, at):
        """A row for the type in lines of line 'at' of the context of hole n, if it has that and no such row yet."""
        entry = goal["context"][at]
        if not type_lines(entry) or (n, at) in self.lined:
            return []
        self.lined.add((n, at))
        return [
            self.row(
                n,
                place,
                "context-lines",
                type_lines(entry),
                entry=at,
                name=entry["name"],
                faces=bool(given_of(goal) or goal.get("boundary")),
            )
        ]

    def rows_by_itself(self, n, place, goal):
        """The rows of hole n whose prints held ?N. Each gets the print that the hole shows in its place now that it is made
        by itself. A display by shape, a second form, or a text in lines, that it shows only now gets its row."""
        lines = {
            (at, entry["name"]): entry.get("type")
            for at, entry in enumerate(goal.get("context") or [])
        }
        values = {
            (at, entry["name"]): value_of(entry)
            for at, entry in enumerate(goal.get("context") or [])
        }
        in_lines = {
            (at, entry["name"]): type_lines(entry)
            for at, entry in enumerate(goal.get("context") or [])
        }
        for r in self.blank[n]:
            r["faces"] = bool(given_of(goal) or goal.get("boundary"))
            line = (r["entry"], r.get("name"))
            if r["what"] in REST_OF_A_GOAL:
                r["beside"] = shown(
                    lines.get(line) if r["what"] == "value" else goal.get("goal")
                )
            self.shows_by_itself(
                r,
                by_shape(goal)
                if r["what"] == "shape"
                else second_form(goal, r["what"])
                if r["what"] in SECOND_FORMS
                else stated_lines(goal)
                if r["what"] == "stated-lines"
                else unfolded_lines(goal)
                if r["what"] == "unfolded-lines"
                else in_lines.get(line)
                if r["what"] == "context-lines"
                else boundary_of(goal)
                if r["what"] == "boundary"
                else given_of(goal)
                if r["what"] == "given"
                else values.get(line)
                if r["what"] == "value"
                else shown(
                    goal.get("goal") if r["what"] == "goal" else lines.get(line)
                ),
            )
            if r["what"] == "shape":
                r["whole"] = (goal.get("by_shape") or {}).get("whole")
        if n in self.for_the_rest:
            return self.blank[n]
        if goal.get("by_shape") and n not in self.shaped:
            self.blank[n].append(self.shape_row(n, place, goal))
            self.blank[n][-1]["alone"] = True
        more = self.second_form_rows(n, place, goal)
        more += self.stated_lines_rows(n, place, goal)
        for r in self.blank[n]:
            if r["what"] == "context" and in_lines.get((r["entry"], r["name"])):
                more += self.type_lines_rows(n, place, goal, r["entry"])
        for r in more:
            r["alone"] = True
            self.blank[n].append(r)
        return self.blank[n]

    def prints(self, live, report):
        """Gives each live hole's prints their rows, and returns for each hole the rows to be asked, as a list of batches:
        the rows of a batch go into one probe."""
        waiting = {}
        shown_goals = goals_by_name(report) if report else {}
        for n, place in list(live.items()):
            mine = shown_goals.get(f"pb{n}", [])
            if len(mine) != 1:
                self.give_up(
                    live,
                    [n],
                    "the hole shows several goals"
                    if mine
                    else "the hole shows no goal",
                )
                continue
            goal, by_itself = mine[0], n in self.blank
            self.supposed.setdefault(n, {}).update(brought(goal.get("uses")))
            made = (
                self.rows_by_itself(n, place, goal)
                if by_itself
                else self.first_rows(n, place, goal)
            )
            beside_others = not by_itself and not self.only
            batch = [
                r
                for r in made
                if can_be_pasted(r, unnamed(goal), beside_others)
                and self.can_stand_beside(r, unnamed(goal), beside_others)
            ]
            blank = [r for r in made if r["blanks"] or blanks_in(written_beside(r))]
            if beside_others and blank:
                self.blank[n] = blank
            self.asked += [(r, n, place) for r in batch]
            waiting[n] = in_probes(batch)
        return waiting

    @staticmethod
    def can_stand_beside(a_row, out_of_scope, beside_other_holes):
        """Settles a row of REST_OF_A_GOAL whose probe cannot be written, and says whether it can. The probe writes a type beside
        the print, the entry's or the goal's: if that type is not worth pasting, nothing would be learned of the print."""
        if a_row["what"] not in REST_OF_A_GOAL:
            return True
        if a_row["what"] == "given":
            faces = symbols_and_faces(a_row["text"])[1]
            if SYMBOL in faces:
                settle(a_row, "not tried", "a symbol Υ stands inside its cofibration")
                return False
            if not faces:
                # (no type is written beside the names)
                return True
        beside = dict(a_row, text=a_row["beside"], verdict=None)
        if not can_be_pasted(beside, out_of_scope, beside_other_holes):
            if beside["kind"] == "?N":
                # (the hole is made again by itself, as for a blank of the print's own)
                settle(a_row, "marked", "?N")
            else:
                settle(a_row, "not tried", "the type beside it is not worth pasting")
            return False
        return True

    def stood(self, place):
        """The term that stood at the place, in brackets. It is put on one line, because a closing bracket at its block's
        indentation is refused inside another bracket. A term with a comment, a quoted text or a do block keeps its
        lines."""
        written = self.text.written(place.lo, place.hi)
        plain = not re.search(r'--|\{-|"', written) and all(
            t.text != "do" for t in self.text.toks[place.lo : place.hi]
        )
        return "(" + (squeezed(written) if plain else written) + ")"

    def probe(self, n, place, batch):
        """A probe's parts, each owned by (n, k, what it is): the k-th print of the batch, what is held against it (the
        variable of a context line; for the goal, what fills it and hh), or (k is None) the rest."""
        frame = (n, None, "frame")
        opens, fills, closes = (
            ("(", self.stood(place), ")")
            if self.second_hearing
            else ("{! ", "?q", " !}")
        )
        # (Lines are pasted as an author pastes them: each set further in than the text around the place.)
        start = self.text.toks[place.lo].start
        margin = "\n" + " " * (start - (self.source.rfind("\n", 0, start) + 1))
        parts = [(frame, opens)]
        for k, r in enumerate(batch):
            if r["what"] in ("context", "context-lines"):
                parts += [
                    (frame, f"let c·{k} : "),
                    ((n, k, "print"), r["text"].replace("\n", margin)),
                    ((n, k, "held"), f" = {r['name']}"),
                    (frame, " in "),
                ]
        # A value is held to its variable: the constant path at the variable has the value for its other end only if the two convert.
        # ('plainly': its type is a pretype, in which no path runs, so it is held to that type alone.)
        for k, r in enumerate(batch):
            if r["what"] == "value" and r.get("plainly"):
                parts += [
                    (frame, f"let v·{k} : ({r['beside']}) = "),
                    ((n, k, "print"), r["text"].replace("\n", margin)),
                    (frame, " in "),
                ]
            elif r["what"] == "value":
                parts += [
                    (
                        frame,
                        f"let v·{k} : (i· : 𝕀) → ({r['beside']}) [ i· = 0 ↦ {r['name']} | i· = 1 ↦ ",
                    ),
                    ((n, k, "print"), r["text"].replace("\n", margin)),
                    (frame, " ] "),
                    ((n, k, "held"), f"= λ _. {r['name']}"),
                    (frame, " in "),
                ]
        for k, r in enumerate(batch):
            # The boundary is pasted as the faces of a subtype of the goal's type. What has that type is, on each face, what the print
            # says, and antt compares that with what the place requires.
            if r["what"] == "boundary":
                return parts + [
                    (frame, f"let hh : ({r['beside']}) [ "),
                    ((n, k, "print"), r["text"].replace("\n", margin)),
                    (frame, " ] "),
                    ((n, k, "held"), f"= {fills} in hh"),
                    (frame, closes),
                ]
            # Of the "given" line the symbols' names are pasted after the word unfold. Its cofibration is pasted as the face of a partial
            # element, which can be used at the place only if the face holds there.
            if r["what"] == "given":
                names, faces = symbols_and_faces(r["text"])
                if names:
                    parts += [
                        (frame, "unfold "),
                        ((n, k, "print"), names),
                        (frame, " in "),
                    ]
                if not faces:
                    return parts + [(frame, fills + closes)]
                return parts + [
                    (frame, "let gg : [ "),
                    ((n, k, "print"), faces),
                    (frame, f" ] → ({r['beside']}) = [ {faces} ↦ {fills} ] "),
                    ((n, k, "held"), "in gg"),
                    (frame, closes),
                ]
        for k, r in enumerate(batch):
            if r["what"] in (
                "goal",
                "shape",
                "stated-lines",
                "unfolded-lines",
                *SECOND_FORMS,
            ):
                return parts + [
                    (frame, "let hh : "),
                    ((n, k, "print"), r["text"].replace("\n", margin)),
                    ((n, k, "held"), f" = {fills} in hh"),
                    (frame, closes),
                ]
        return parts + [(frame, fills + closes)]

    def faults(self, report, ranges, asked, live):
        """For each hole that was asked about, what antt says of its probe: None if it fits, else the fault. At the second
        hearing: of its definition."""
        if self.second_hearing:
            listed = {short(d["name"]): d for d in report["declarations"]}
            found = {}
            for n in asked:
                mine = listed.get(reported(live[n].definition))
                if not mine:
                    found[n] = {
                        "kind": "NotJudged",
                        "message": "the report does not list the definition",
                    }
                else:
                    found[n] = (
                        None if mine["status"] == "admitted" else first_fault(mine)
                    )
            return found
        begins = {owner[0]: first for first, _, owner in reversed(ranges)}
        probes = {
            g["span"]["bytes"][0]: g.get("probe")
            for d in report["declarations"]
            for g in d.get("goals") or []
        }
        found = {}
        for n in asked:
            probe = probes.get(begins[n])
            if not probe:
                found[n] = not_judged(report)
            elif probe["fits"] and not probe.get("unchecked"):
                found[n] = None
            else:
                # ("Undetermined" is no kind of antt's, and stays in no row: the second hearing gives antt's own.)
                found[n] = dict(
                    probe.get("refusal") or {"kind": "Undetermined"},
                    message=probe.get("error") or probe.get("unchecked"),
                )
        return found

    def whose(self, culprit, fault, place, what=None):
        """Whose fault a refusal is that stands at 'culprit', a piece of a probe, or (None) at none.
        Where antt gave no answer, the harness's: nothing was learned of the print.
        Inside a print, the print's.
        An error that stops the file is the print's wherever it stands: the file parsed with a bare hole there, and
        the words around the prints are this tool's own, or a type that has a row of its own, so a print ended too soon or too late. (Not so at the second
        hearing, if the term that stood there keeps its own lines: the brackets around it can upset those.)
        At what is held against a print, two kinds are the print's: a mismatch, since the print was read, as another
        type; and a name that is not in scope, since that is the name under which the context shows the variable.
        A boundary that does not agree is the print's too, at what is held against a value, and wherever it stands for a goal's
        boundary: the print was read, as something else.
        Any other refusal is laid on what the harness wrote around the prints."""
        if fault["kind"] == "NoReport":
            return "the harness's"
        if fault["kind"] == "BoundaryMismatch" and (
            what == "boundary" or (what == "value" and culprit and culprit[2] == "held")
        ):
            return "the print's"
        if culprit and culprit[2] == "print":
            return "the print's"
        if fault.get("stops"):
            on_its_lines = self.second_hearing and "\n" in self.stood(place)
            return "the harness's" if on_its_lines else "the print's"
        at_the_held = culprit and culprit[2] == "held"
        of_the_print = at_the_held and fault["kind"] in ("TypeMismatch", "Scope")
        return "the print's" if of_the_print else "the harness's"

    def ask(self, live, waiting):
        """Probes, until every row that waits has its verdict."""

        def lay_on(r, n, culprit, fault):
            at = culprit[2] if culprit else "outside" if fault.get("span") else None
            refuse(r, fault, self.whose(culprit, fault, live[n], r["what"]), at)

        def blame(n, batch, culprit, fault):
            """The probe at hole n, which held the batch, is refused."""
            if culprit and culprit[0] != n:
                culprit = None
            if culprit and culprit[1] is not None:
                lay_on(batch.pop(culprit[1]), n, culprit, fault)
                rest = [batch]
            elif len(batch) > 1:
                # Nothing says for which print: each is asked by itself.
                rest = [[r] for r in batch]
            elif (
                batch[0]["what"] == "value"
                and fault["kind"] == "ExpectedType"
                and not batch[0].get("plainly")
            ):
                # (No path runs in a pretype. Such a value is held to its type alone.)
                batch[0]["plainly"] = True
                rest = [batch]
            else:
                lay_on(batch[0], n, culprit, fault)
                rest = []
            waiting[n] = [b for b in rest if b] + waiting[n]

        while any(waiting.values()):
            together, names = that_agree([n for n in live if waiting[n]], self.supposed)
            asked = {n: waiting[n].pop(0) for n in together}
            laid, ranges = self.laid(
                (
                    (p, self.probe(n, p, asked[n]) if n in asked else [(None, "?")])
                    for n, p in live.items()
                ),
                names,
            )
            report = self.farm.report(laid, holes=not self.second_hearing)
            stopped = stop_of(report)
            if stopped:
                prints = (
                    ((n, k, "print"), r["text"])
                    for n, batch in asked.items()
                    for k, r in enumerate(batch)
                )
                culprit = pinned(stopped, ranges, prints)
                for n, batch in asked.items():
                    if culprit and n != culprit[0]:
                        waiting[n].insert(0, batch)
                    elif culprit or len(asked) == 1:
                        blame(n, batch, culprit, dict(stopped, stops=True))
                    else:
                        # Nothing says which probe it is. The second hearing takes each place by itself.
                        for r in batch + [r for later in waiting[n] for r in later]:
                            refuse(r, stopped, "the harness's")
                        waiting[n] = []
                continue
            faults = self.faults(report, ranges, asked, live)
            for n, batch in asked.items():
                if faults[n] is None:
                    for r in batch:
                        settle(r, "read back")
                elif faults[n]["kind"] == "NotJudged":
                    for r in batch:
                        refuse(r, faults[n], "the harness's")
                else:
                    blame(n, batch, owner_at(ranges, faults[n].get("span")), faults[n])


def goals(farm, project, path, source):
    return Holes(farm, project, path, source).all()


def file_row(maker, project, path, why, message=None):
    """The one row of a file of which nothing was learned."""
    lost = row(maker, project, path, "", Token("", 0, 0, 0, 0, True), "file", None)
    settle(lost, "not tried", why, message)
    return lost


def with_its_brackets(source, first, after):
    """The span from 'first' to 'after', widened by the brackets that it cuts off. An application's span ends with its last argument's own text, "f (g x"
    of "f (g x)" (docs/elaborator/s7-report-and-formatter.md), and a projection's begins with what is projected from, "d x).f" of "(d x).f". A text
    with such a span taken out no longer pairs its brackets. A bracket is taken in only if nothing but white space stands between it and the
    span. (A comment between stops the widening. One that itself ends in the bracket looked for is taken for it: the text then stays unpaired, and the
    caller's control finds that out.)"""
    owed, owing = [], []
    for t in tokens(source[first:after]):
        if t.text in OPENS:
            owed.append(OPENS[t.text])
        elif t.text in CLOSES and owed:
            owed.pop()
        elif t.text in CLOSES:
            owing.append(next(o for o, c in OPENS.items() if c == t.text))
    for opener in owing:
        kept = source[:first].rstrip()
        if not kept.endswith(opener):
            break
        first = len(kept) - len(opener)
    while owed:
        blank = len(source) - after - len(source[after:].lstrip())
        if not source.startswith(owed[-1], after + blank):
            break
        after += blank + len(owed.pop())
    return first, after


# What antt says of a label that names nothing: an implicit argument's, "f {zq = a}", or a field's, "x.zq". It is the reader of names' business, but antt
# finds it out only when it has the type, and tells it as a TypeMismatch. The report has no data for it, so it is known by these words.
NO_SUCH_LABEL = re.compile(
    "no implicit argument `[^`]*` is expected here|names no implicit|is not a field of|has no field `"
    "|projects from a record|the components of a .* type are projected with"
)


def pasted_at_an_error(farm, maker, project, path, source, declaration, error, prints, taken_out=None):  # fmt: skip
    """The rows of 'prints', [(what, entry, text, more)], which antt shows in 'error', an error of 'declaration' in its report. The text at the error's
    span, with the brackets that the span cuts off, gives way to a probe that holds the print. The print is refused if it does not parse, if a name
    in it is not in scope there (Scope), or if a label in it names nothing (NoSuchLabel, this tool's kind). Any other refusal leaves
    the verdict "read back": the term is most often a type, and stands where a term of that type was. So "read back" does not say that the term fits. That is
    kept beside it: 'fits', antt's own answer to the probe, and where it is False 'misfit', the kind of the probe's refusal (BoundaryMismatch: most often the
    term has the place's type and misses a face), or "unchecked" where something stays undetermined. One that does not fit is tried again on the faces that the
    error names ('on_a_face', below).
    Not pasted: a print with a variable of which the error itself says that the text does not name it there. An error that has no place in this file
    gets one row, "not tried".
    'source' is the text that the probe is put into. The report is of that text or, with 'taken_out' = (start, end), of it without those characters."""
    name, kind = short(declaration["name"]), str(error.get("kind"))
    span = error.get("span") or {}
    if os.path.basename(str(span.get("file"))) != os.path.basename(path):
        nowhere = row(maker, project, path, name, Token("", 0, 0, 0, 0, True), "error", None, refused_as=kind)  # fmt: skip
        settle(nowhere, "not tried", "the error has no place in this file")
        return [nowhere]
    cut, cut_end = taken_out or (0, 0)
    raw = (source[:cut] + source[cut_end:]).encode("utf8")
    starts = [0] + [k + 1 for k, c in enumerate(source) if c == "\n"]
    first, after = (len(raw[:b].decode("utf8")) for b in span["bytes"])
    # (a span that begins where the characters were taken out begins after them; one that ends there ends before them)
    first += cut_end - cut if first >= cut else 0
    after += cut_end - cut if after > cut else 0
    first, after = with_its_brackets(source, first, after)
    line = bisect.bisect_right(starts, first) - 1
    token = Token("", first, after, line, first - starts[line], False)
    head = at_the_head(
        brought(
            its["line"]
            for added in (error.get("matter") or {}).get("added") or []
            if added.get("form") == "names-as-with-these-lines"
            for its in added["lines"]
        )
    )

    def probed(r):
        """Settles the row of a print by the probe that holds it."""
        # (what antt prints beneath binders which the place does not bind is pasted beneath them)
        under = f"λ {r['beneath']}. " if r.get("beneath") else ""
        held = r["text"]
        # (A formula stands in no term's place, and "{! i = 0 !}" does not parse. It is pasted as the face of a partial type, as the maker "goals" pastes a
        # cofibration: that holds it to the same things, that it parses and its names are in scope. An end of the interval would be read as a numeral, and is
        # pasted as one side of such a face. A line, "(i. A)", stands only as an argument of coe and its kin, and is pasted as coe's.)
        around = {"formula": ("[ ", " ] → Type 0"), "point": ("[ ", " = 0 ] → Type 0"), "line": ("coe 0 1 ", " _")}  # fmt: skip
        opens, closes = around.get(r.get("sort"), ("", ""))
        parts = [("probe", "{! "), ("print", under + opens + held), ("print", closes + " !}")]  # fmt: skip
        laid, ranges = lay(source, head + [(first, after, parts)])
        again = farm.report(laid)
        stopped = stop_of(again)
        if stopped:
            mine = pinned(stopped, ranges, [("print", under + opens + held)]) == "print"
            return refuse(r, stopped, "the print's" if mine else "the harness's")
        goals_there = (g for d in again["declarations"] for g in d.get("goals") or [])
        probe = next(
            (
                g.get("probe")
                for g in goals_there
                if g["span"]["bytes"][0] == ranges[0][0]
            ),
            None,
        )
        if not probe:
            refuse(r, not_judged(again), "the harness's")
        elif not probe["fits"] and probe["refusal"]["kind"] == "Scope":
            refuse(r, dict(probe["refusal"], message=probe.get("error")))
        elif not probe["fits"] and NO_SUCH_LABEL.search(str(probe.get("error"))):
            refuse(r, {"kind": "NoSuchLabel", "message": probe.get("error")})
        else:
            settle(r, "read back")
            # (not asked of a formula, a point or a line, which is pasted as a part of something else)
            if not r.get("sort"):
                r["fits"] = bool(probe["fits"]) and not probe.get("unchecked")
                if not r["fits"]:
                    r["misfit"] = "unchecked" if probe["fits"] else probe["refusal"]["kind"]  # fmt: skip
                    on_a_face(r, under, held)

    def framed(under, face, term):
        """antt's report of the text with 'hcom 0 0 ?q [ FACE ↦ _. TERM ]' in a probe at the place, after 'under', "λ BINDERS. " or nothing; and whether the probe fits
        with nothing left undetermined. (None, False) if antt gave no report, or the file stopped."""
        opens = f"{{! {under}hcom 0 0 ?q [ {face} ↦ _. "
        parts = [("probe", opens), ("print", term), ("print", " ] !}")]
        laid, ranges = lay(source, head + [(first, after, parts)])
        again = farm.report(laid)
        if stop_of(again):
            return None, False
        goals_there = [g for d in again["declarations"] for g in d.get("goals") or []]
        fits = any(
            g["probe"]["fits"]
            for g in goals_there
            if g["span"]["bytes"][0] == ranges[0][0] and g.get("probe")
        )
        # (beside ?q antt does not call the probe unchecked: what stays undetermined is listed at that hole, as what its filling decides)
        return again, fits and not any(g.get("decides") for g in goals_there if g.get("name") == "q")  # fmt: skip

    def serving(under):
        """Of 'faces', those on which a term can be asked beneath 'under': with a hole in the term's place the probe fits, and the hole shows a goal. If not, the
        face does not read back there, or it cannot hold there, where a tube may be anything and the hole shows no goal."""
        if under not in kept:
            kept[under] = []
            for entry, face in faces:
                again, fits = framed(under, face, "?zz")
                if fits and any(
                    g.get("goal") for g in goals_by_name(again).get("zz", [])
                ):
                    kept[under].append((entry, face))
        return kept[under]

    def on_a_face(r, under, held):
        """Asks a term that does not fit on each face that the error names, until it fits on one ('framed'). Sets 'on_a_face', and 'face', the number in the
        error's list of the formula, or of the point at which a tube starts. 'on_a_face' is None where it could not be asked: no face serves, or antt gave
        no report."""
        if not faces:
            return
        answers = []
        for entry, face in serving(under):
            again, fits = framed(under, face, held)
            if fits:
                r["on_a_face"], r["face"] = True, entry
                return
            answers.append(again)
        r["on_a_face"] = False if answers and all(answers) else None

    faces, kept = [], {}
    rows = [
        row(maker, project, path, name, token, what, printed, entry=entry, refused_as=kind, **more)
        for what, entry, printed, more in prints
    ]  # fmt: skip
    # (antt says itself of these that the text does not name them there)
    unnamed_there = [
        x.get("name") for x in error.get("related") or [] if x.get("kind") == "not-in-scope"
    ]  # fmt: skip
    to_paste = [r for r in rows if can_be_pasted(r, unnamed_there)]
    if not to_paste:
        return rows
    # The control: a bare hole there. Where that shows no goal, no term stands at the span, or the declaration is
    # refused for something else too, and antt judges no probe.
    bare = farm.report(lay(source, [(first, after, [(None, "?pb")])])[0])
    if not bare:
        why_not = "antt gave no report of the text with a hole at the error's place"
    elif bare.get("stopped") or len(goals_by_name(bare).get("pb", [])) != 1:
        why_not = "a hole at the error's place shows no goal"
    else:
        why_not = None
    if not why_not:
        faces = [
            (r["entry"], r["text"]) for r in to_paste if r.get("sort") == "formula"
        ]
        # ("this tube starts with `a` (at `1`)" quotes terms that stand at the start of the tube's binder, which the place leaves free)
        binder = re.search(r"↦\s*([^\s.()_]+)\.\s*$", source[:first])
        starts = [(r["entry"], f"{binder.group(1)} = {r['text']}") for r in to_paste if binder and r.get("sort") == "point"]  # fmt: skip
        faces += [(entry, f"({face}) ∧ ({start})") for _, face in faces for entry, start in starts] + starts  # fmt: skip
    for r in to_paste:
        settle(r, "not tried", why_not) if why_not else probed(r)
    return rows


def refusals(farm, project, path, source):
    """For each error of the text that shows a term as data, 'expected' or 'actual': the term is pasted at the error's place
    (pasted_at_an_error)."""
    report = farm.report(source)
    if not report:
        return [file_row("refusals", project, path, "antt gave no report of the text")]
    if report.get("stopped"):
        return []  # (an error that stops a file shows no term as data)
    rows = []
    for declaration in report["declarations"]:
        for error in declaration.get("errors") or []:
            sides = [
                (side, None, shown(error[side]), {})
                for side in ("expected", "actual")
                if error.get(side)
            ]
            if sides:
                rows += pasted_at_an_error(
                    farm, "refusals", project, path, source, declaration, error, sides
                )
    return rows


def terms_in(error):
    """The terms that an error's message holds as terms, which the report lists, and after them those that only its data hold
    ("in": "matter"), which are prints for the same place and should read back as well; as prints for pasted_at_an_error: what: the
    part of the message that a term stands in, or "matter"; entry: its number in the list. One that antt cut gets " …" at its end, which makes its row "marked".
    One that antt says is printed beneath binders has them in its row's 'beneath'. One of which antt says that it is a formula, a point of the interval or a
    line has that in its row's 'sort'."""
    return [
        (
            str(t.get("in")),
            k,
            squeezed(t["text"]) + (" …" if t.get("cut") and "…" not in t["text"] else ""),
            {
                **({"beneath": squeezed(t["beneath"])} if t.get("beneath") else {}),
                **({"sort": str(t["sort"])} if t.get("sort") else {}),
            },
        )
        for k, t in enumerate(error.get("terms") or [])
        if t.get("text")
    ]  # fmt: skip


def sentences(farm, project, path, source):
    """A refusal's sentences quote terms, and its reader pastes those too. The report lists the terms that a message holds as terms. Each is
    pasted at the error's place (pasted_at_an_error says what that holds it to).
    A text under --rejects is taken as it is: every error of every declaration. A file of a project is admitted, so refusals are made of it as the
    maker "lines" makes them: each definition that has an unfolding line loses it, one at a time, and the first error of that definition
    is taken. Its terms are pasted into the file as it was, with the line: there nothing else is refused, and the line changes neither what parses
    nor what is in scope."""
    if inside(farm.options.rejects, path):
        report = farm.report(source)
        if not report:
            return [file_row("sentences", project, path, "antt gave no report of the text")]  # fmt: skip
        if report.get("stopped"):
            return []  # (its place is where the file stops being read: no probe can stand there)
        return [
            r
            for declaration in report["declarations"]
            for error in declaration.get("errors") or []
            for r in pasted_at_an_error(
                farm, "sentences", project, path, source, declaration, error, terms_in(error)
            )
        ]  # fmt: skip
    text = Text(source)
    toks, rows = text.toks, []
    for d in outline(text):
        if not (
            d.clauses
            and d.signature_end < d.clauses[0].lo
            and toks[d.signature_end].text == "unfolding"
        ):
            continue
        # (the line goes with the break before it)
        first, after = toks[d.signature_end - 1].end, toks[d.clauses[0].lo - 1].end
        laid = lay(source, [(first, after, [(None, "")])])[0]
        report = farm.report(laid, holes=False)
        if stop_of(report):
            lost = row("sentences", project, path, d.name, toks[d.signature_end], "error", None)  # fmt: skip
            refuse(lost, stop_of(report), "the harness's")
            rows.append(lost)
            continue
        for mine in report["declarations"]:
            if short(mine["name"]) == reported(d.name) and mine.get("errors"):
                error = mine["errors"][0]
                rows += pasted_at_an_error(
                    farm, "sentences", project, path, source, mine, error, terms_in(error), (first, after)
                )  # fmt: skip
    return rows


def unfolding_lines(farm, project, path, source):
    """A definition that is refused because something does not unfold is told the unfolding line that helps: antt has run it again with that line, and
    its report gives the line as data (unfolding_help.line). Can the file write that line?
    Each definition of the file that has an unfolding line loses it, one at a time, with the rest of the file as it is. Where antt then refuses
    the definition and advises a line with which it has seen it admitted, that line is the print. It is written where the old one stood. It has
    read back if the definition is admitted again. A line that is the old one letter for letter gives the file as it was, and is not run.
    That antt admits the definition with those definitions unfolded is antt's own run over again. What this adds is the text: whether the names
    as antt spells them are read there, and as something that the definition may unfold."""
    text = Text(source)
    toks = text.toks
    with_a_line = [
        d
        for d in outline(text)
        if d.clauses
        and d.signature_end < d.clauses[0].lo
        and toks[d.signature_end].text == "unfolding"
    ]

    def told(d, line):
        """antt's word on the file with 'line', or nothing, in the place of d's line: the error that stops it or None, d's declaration in the report, and
        how many other declarations are not admitted."""
        # (the line goes with the break before it)
        first, after = toks[d.signature_end - 1].end, toks[d.clauses[0].lo - 1].end
        indent = " " * toks[d.signature_end].column
        written = f"\n{indent}{line}" if line else ""
        report = farm.report(
            lay(source, [(first, after, [(None, written)])])[0], holes=False
        )
        stopped = stop_of(report)
        if stopped:
            return stopped, None, 0
        mine = [
            x for x in report["declarations"] if short(x["name"]) == reported(d.name)
        ]
        others = sum(x["status"] != "admitted" for x in report["declarations"]) - sum(
            x["status"] != "admitted" for x in mine
        )
        return None, (mine[0] if mine else None), others

    not_listed = {
        "kind": "NotJudged",
        "message": "the report does not list the definition",
    }
    rows = []
    for d in with_a_line:
        stood = squeezed(text.written(d.signature_end, d.clauses[0].lo))
        a_row = row(
            "lines",
            project,
            path,
            d.name,
            toks[d.signature_end],
            "unfolding",
            None,
            stood=stood,
        )
        rows.append(a_row)
        stopped, mine, _ = told(d, None)
        help_given = (mine or {}).get("unfolding_help") or {}
        if stopped:
            refuse(a_row, stopped, "the harness's")
        elif not mine:
            refuse(a_row, not_listed, "the harness's")
        elif mine["status"] == "admitted":
            settle(
                a_row,
                "not tried",
                "without its line the definition is admitted all the same",
            )
        elif not help_given:
            why = "without its line the definition is refused, and antt tries no line: "
            settle(a_row, "not tried", why + str(first_fault(mine)["kind"]))
        elif help_given.get("outcome") != "admitted":
            why = f"the line that antt tried did not help: {help_given.get('outcome')}"
            # (antt's own words on why go where --no-texts takes them away: they can quote the text)
            settle(a_row, "not tried", why, help_given.get("why"))
        elif not help_given.get("line"):
            settle(
                a_row,
                "not tried",
                "antt has seen the definition admitted, and knows no way to write the line",
            )
        else:
            printed = squeezed(help_given["line"])
            shows(a_row, printed)
            if printed == stood:
                a_row["as_it_stood"] = True
                settle(a_row, "read back")
                continue
            stopped, mine, others = told(d, printed)
            # (Unfolding goes on through a definition's line: one that names less can leave another, which unfolds this one, refused.)
            a_row["others_refused"] = others
            if stopped:
                whose = (
                    "the harness's" if stopped["kind"] == "NoReport" else "the print's"
                )
                refuse(a_row, stopped, whose)
            elif not mine:
                refuse(a_row, not_listed, "the harness's")
            elif mine["status"] != "admitted":
                refuse(a_row, first_fault(mine))
            else:
                settle(a_row, "read back")
    return rows


# ---------------------------------------------------------------------------------------------------------------
# A run: every file of every project through every maker, several files at a time.
# ---------------------------------------------------------------------------------------------------------------

FARM, BESIDE = None, None
HOLES_IN_A_LOT = 8


def take_a_farm(options, numbers):
    global FARM, BESIDE
    number = numbers.get()
    FARM = Farm(options, number)
    BESIDE = Farm(options.second, number) if options.second else None


def listed_goals(farms, project, path, source, spans):
    """The listed holes of one file ({where a hole stands: its definition}), each as the file's only hole, under each farm's program. Returns each program's rows.
    The programs are given a hole one right after the other, so that their seconds are taken under one load, and they go first by turns. (Which has the first
    turn of all hangs on the first hole's place, so that over many lots with an odd number of holes neither has it more often.)"""
    each = [Holes(farm, project, path, source, spans) for farm in farms]
    for turn in itertools.count(min(spans)[0]):
        if not any(holes.pending for holes in each):
            return [holes.rest() for holes in each]
        begun = [
            (holes, holes.begin_turn(one_alone))
            for holes in (each if turn % 2 == 0 else each[::-1])
            if holes.pending
        ]
        for holes, its_turn in begun:
            holes.end_turn(*its_turn)


def work(job):
    """One file through one maker, or some listed holes of it: PROGRAM's rows, and those of the program beside it, if there is one. If something went wrong
    in this tool, one row for each program says what."""
    maker, project, path, spans = job
    farms = [FARM, BESIDE] if BESIDE else [FARM]
    with open(os.path.join(FARM.options.tree, path), encoding="utf8") as f:
        source = f.read()
    try:
        for farm in farms:
            farm.begin(path)
        if Text(source).pairs is None:
            raise AssertionError("this tool cannot pair the file's brackets")
        if spans is not None:
            return (*listed_goals(farms, project, path, source, spans), [])[:2]
        makers = (signatures, goals, refusals, commands, advice, unfolding_lines, sentences)  # fmt: skip
        return dict(zip(MAKERS, makers, strict=True))[maker](
            FARM, project, path, source
        ), []
    except Exception as e:
        # A file that this tool trips over is counted, and the run goes on.
        why = f"this tool failed on the file: {type(e).__name__}"
        lost = [[file_row(maker, project, path, why, str(e)[:300])] for _ in farms]
        for (a_row,) in lost:
            # (of a lot of listed holes: where its first hole stands, so that two lots' rows have two names)
            a_row["entry"] = min(spans)[0] if spans else None
        return (*lost, [])[:2]
    finally:
        for farm in farms:
            farm.end()


def made_ready(options):
    """Clears what an earlier run left (OUT/work, OUT/beside, the rows, the summary), so that a run that dies leaves no rows to be taken for its own. Then fills
    the cache once, by a check of each project, so that a file's imports are not elaborated again each time."""
    work_folder = os.path.join(options.out, "work")
    for earlier in (work_folder, os.path.join(options.out, "beside")):
        if os.path.exists(earlier):
            shutil.rmtree(earlier)
    os.makedirs(work_folder)
    for earlier in ("rows.jsonl", "summary.txt"):
        if os.path.exists(os.path.join(options.out, earlier)):
            os.remove(os.path.join(options.out, earlier))
    first = Farm(options, "fill")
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
            f"filling the cache of {options.antt}, {project}: {last[:200]}", flush=True
        )


def run(options):
    jobs = []
    for maker in options.makers:
        if maker == "refusals":
            jobs += [
                (maker, options.rejects_project, p)
                for p in texts_of(
                    options.tree, options.rejects_project, options.rejects
                )
            ]
        else:
            jobs += [
                (maker, project, p)
                for project in options.projects
                for p in texts_of(options.tree, project)
            ]
        if maker == "sentences":
            jobs += [
                (maker, options.rejects_project, p)
                for p in texts_of(
                    options.tree, options.rejects_project, options.rejects
                )
            ]
    if options.places is not None:
        strangers = sorted(set(options.places) - {path for _, _, path in jobs})
        if strangers:
            called_incorrectly(
                f"--places lists holes in {len(strangers)} file(s) that the projects do not have, such as {strangers[0]}: the list was made for another text, or for other projects"
            )
    jobs = [
        (*j, None)
        for j in jobs
        if (not options.only or options.only in j[2])
        and not any(part in j[2] for part in options.excepted)
    ]
    if options.places is not None:
        # (a file's listed holes go in lots, so that a file with many does not keep one worker to the end)
        jobs = [
            (maker, project, path, dict(spans[at : at + HOLES_IN_A_LOT]))
            for maker, project, path, _ in jobs
            for spans in [sorted(options.places.get(path, {}).items())]
            for at in range(0, len(spans), HOLES_IN_A_LOT)
        ]
    if not jobs:
        called_incorrectly(
            "no file is left to work on: see --project, --only and --except"
            + (" and --places" if options.places is not None else "")
        )
    made_ready(options)
    if options.second:
        made_ready(options.second)
    numbers = multiprocessing.Manager().Queue()
    for number in range(options.jobs):
        numbers.put(number)
    # (the largest files first, so that none of them is begun last)
    order = sorted(
        range(len(jobs)),
        key=lambda k: -os.path.getsize(os.path.join(options.tree, jobs[k][2])),
    )
    rows_of, beside_of = {}, {}
    with concurrent.futures.ProcessPoolExecutor(
        options.jobs, initializer=take_a_farm, initargs=(options, numbers)
    ) as pool:
        for done, (k, rows) in enumerate(
            zip(order, pool.map(work, [jobs[k] for k in order]), strict=True), start=1
        ):
            rows_of[k], beside_of[k] = rows
            if done % 50 == 0:
                print(
                    f"{done} of {len(jobs)} jobs (a file through a maker)", flush=True
                )
    whole = True
    for o, its in [(options, rows_of)] + (
        [(options.second, beside_of)] if options.second else []
    ):
        rows = [r for k in range(len(jobs)) for r in its[k]]
        with open(os.path.join(o.out, "rows.jsonl"), "w", encoding="utf8") as f:
            for r in rows:
                f.write(json.dumps(r, ensure_ascii=False) + "\n")
        shutil.rmtree(os.path.join(o.out, "work"))
        text = summary(rows)
        with open(os.path.join(o.out, "summary.txt"), "w", encoding="utf8") as f:
            f.write(text)
        if o is options:
            print(text, end="")
        elif unanswered(rows):
            print(
                f"THE RUN OF THE PROGRAM BESIDE IS NOT WHOLE: see {os.path.join(o.out, 'summary.txt')}"
            )
        whole = whole and not unanswered(rows)
    return 0 if whole else 3


# ---------------------------------------------------------------------------------------------------------------
# Reading a run's rows.
# ---------------------------------------------------------------------------------------------------------------


def tally(rows):
    """One line of counts. A check is a print that was pasted and that antt judged, the harness's own faults left out."""
    c = collections.Counter(r["verdict"] for r in rows)
    harness = [
        r for r in rows if r["verdict"] == "refused" and r["whose"] == "the harness's"
    ]
    refused = [
        r for r in rows if r["verdict"] == "refused" and r["whose"] != "the harness's"
    ]
    kinds = collections.Counter(r["kind"] for r in refused)
    by_kind = ", ".join(f"{kind} {n}" for kind, n in kinds.most_common())
    marks = collections.Counter(r["kind"] for r in rows if r["verdict"] == "marked")
    by_mark = ", ".join(f"{mark} {n}" for mark, n in marks.most_common())
    return (
        f"checks {c['read back'] + len(refused)}, read back {c['read back']}, refused {len(refused)}"
        + (f" (for a name {kinds['Scope']}; by kind: {by_kind})" if refused else "")
        + f"; marked {c['marked']}" + (f" ({by_mark})" if marks else "")
        + f"; the harness's own {len(harness)}; not tried {c['not tried']}"
    )  # fmt: skip


def unanswered(rows):
    """How many rows say that antt gave no report (it crashed, or did not end in time) or that this tool failed."""
    return sum(
        r["what"] == "file"
        or (r["kind"] or "").startswith(("NoReport", "antt gave no report"))
        for r in rows
    )


WHERE_IN_A_PROBE = {
    "held": ", at what is held against the print",
    "frame": ", in the words around the prints",
    "outside": ", outside the probe",
}


def summary(rows):
    lines = []
    for maker in MAKERS:
        mine = [r for r in rows if r["maker"] == maker]
        if not mine:
            continue
        lines.append(f"{maker}: {tally(mine)}")
        for project in sorted({r["project"] for r in mine}):
            lines.append(
                f"  {project}: {tally([r for r in mine if r['project'] == project])}"
            )
        if maker == "goals":
            only_holes = [r for r in mine if r.get("only_hole")]
            if only_holes:
                lines.append(
                    "  each hole was made as its file's only hole (--alone): "
                    + tally(only_holes)
                )
            if any(r.get("as_written") for r in mine):
                lines.append(
                    "  the clauses kept their own left-hand sides (--as-written): no implicit argument was named for them"
                )
            for what, title in (
                ("goal", "goal"),
                ("shape", "shape (a goal's display in lines)"),
                (
                    "stated-lines",
                    "stated-lines (a goal as stated, over lines under its computed form)",
                ),
                ("computed", "computed (a goal computed only where something fires)"),
                ("unfolded", "unfolded (a goal's normal form)"),
                ("unfolded-lines", "unfolded-lines (a goal's normal form over lines)"),
                ("context", "context"),
                ("context-lines", "context-lines (a context line's type over lines)"),
                ("value", "value (what a defined entry of the context stands for)"),
                ("boundary", "boundary (what the filling has to be on each face)"),
                ("given", "given (what is assumed at the hole)"),
            ):
                lines.append(
                    f"  of these, {title}: {tally([r for r in mine if r['what'] == what])}"
                )
            broken = collections.Counter(
                r["what"]
                for r in mine
                if r["what"] in IN_LINES
                and r["verdict"] == "refused"
                and r["on_one_line"] == "read back"
            )
            lines.append(
                "    texts in lines that are refused, the harness's own among them, where the same text on one line read back (the line breaks' fault): "
                + ", ".join(f"{what} {broken[what]}" for what in IN_LINES)
            )
            matched = sum(
                r["what"] == "context" and r["kind"] == "ScrutineeInCase" for r in mine
            )
            lines.append(
                f"    context lines refused as ScrutineeInCase (an enclosing elim matches the variable; the harness's own): {matched}"
            )
            plainly = [r for r in mine if r.get("plainly")]
            lines.append(
                "    of the values, held to their type alone, a pretype, and not to their variable: "
                + tally(plainly)
            )
            faced = [r for r in mine if r["what"] == "given" and written_beside(r)]
            lines.append(
                "    of the given lines, with a cofibration, which is held to the place (of the others only symbols' names are read): "
                + tally(faced)
            )
            for title, binders in (
                ("under a λ, a let or a case of an elim", {"λ", "let", "elim"}),
                ("in a where-bound function", {"where"}),
                ("in a mod _ block", {"module"}),
            ):
                under = [r for r in mine if binders & set(r.get("under", "").split())]
                lines.append(f"  {title}: {tally(under)}")
            if only_holes:
                lines.append(
                    "  prints that hold a blank (?N): "
                    + tally([r for r in only_holes if r.get("blanks")])
                )
            elif any("alone" in r for r in mine):
                alone = [r for r in mine if r.get("alone")]
                lines.append(
                    "  prints that held a blank (?N) beside other holes, asked again with the hole by itself: "
                    + tally(alone)
                )
                # (rows of a version before 4 do not say)
                if any("blanks" in r for r in alone):
                    lines.append(
                        "  of those, prints that still hold a blank: "
                        + tally([r for r in alone if r.get("blanks")])
                    )
            # (rows of a version before 12 do not say)
            if any("underscores" in r for r in mine):
                lines.append(
                    "  prints that hold a _ of the printer's, for an argument that the function never uses: "
                    + tally([r for r in mine if r.get("underscores")])
                )
        # (rows of a version before 16 do not say)
        asked = [r for r in mine if "fits" in r]
        if asked:
            misfits = collections.Counter(r["misfit"] for r in asked if not r["fits"])
            faces = misfits.pop("BoundaryMismatch", 0)
            by_kind = ", ".join(f"{kind} {n}" for kind, n in misfits.most_common())
            lines.append(
                f"  of those that read back, {len(asked)} were asked whether they fit: {sum(r['fits'] for r in asked)} fit, "
                f"{faces} miss a face (BoundaryMismatch), {sum(misfits.values())} do not fit otherwise"
                + (f" (by kind: {by_kind})" if misfits else "")
            )
            # (rows of a version before 19 do not say)
            named = [r for r in asked if "on_a_face" in r]
            if named:
                again = [r for r in named if r["on_a_face"] is not None]
                there = [r for r in again if r["on_a_face"]]
                lines.append(
                    f"  of those that do not fit, {len(again)} were tried again on a face that their refusal names: {len(there)} have the place's type on one, "
                    f"{sum(r['misfit'] == 'BoundaryMismatch' for r in there)} of them among those that miss a face; {len(named) - len(again)} could not be "
                    "tried: no face could be asked at that place"
                )
        if maker == "lines":
            same = [r for r in mine if r.get("as_it_stood")]
            lines.append(
                f"  of these, the line that stood, letter for letter, which gives the file as it was and is not run: {len(same)}"
            )
            breaks = [r for r in mine if r.get("others_refused")]
            lines.append(
                "  lines with which the definition is admitted and other declarations of the file are not: "
                f"{len(breaks)}, which leave {sum(r['others_refused'] for r in breaks)} refused"
            )
        for verdict, title in (
            ("not tried", "not tried, why"),
            ("refused", "the harness's own, by kind"),
        ):
            why = collections.Counter(
                r["kind"] + WHERE_IN_A_PROBE.get(r.get("at"), "")
                for r in mine
                if r["verdict"] == verdict
                and (verdict == "not tried" or r["whose"] == "the harness's")
            )
            for reason, n in why.most_common(12):
                lines.append(f"  {title}: {n} {reason}")
            if len(why) > 12:
                rest = sum(n for _, n in why.most_common()[12:])
                lines.append(f"  {title}: {rest} for {len(why) - 12} other reasons")
    if unanswered(rows):
        lines.append(
            f"THE RUN IS NOT WHOLE: for {unanswered(rows)} row(s) antt gave no report, or this tool failed on the file."
        )
    lines += [
        "A check: a print that was pasted, and read back or refused for a fault of its own. For a name: the kind Scope.",
        "Marked: it holds something that cannot mean the same when pasted, and was not pasted.",
        "The harness's own: refused for what this tool wrote around the print, or antt gave no answer.",
        "The lines on where a goal's hole stands, and the lines on blanks, overlap with the others.",
        "tools/paste-back/README.md says more.",
    ]
    return "\n".join(lines) + "\n"


def read_rows(path):
    with open(path, encoding="utf8") as f:
        return [json.loads(line) for line in f if line.strip()]


KEY = ("maker", "project", "file", "declaration", "line", "column", "what", "entry")


def where_it_is(r):
    entry = f" line {r['entry']} ({r.get('name')})" if r["entry"] is not None else ""
    if r["maker"] == "sentences" and entry:
        entry = f", term {r['entry']}"
    return f"{r['maker']} {r['file']}:{r['line']}:{r['column']} {r['declaration']} {r['what']}{entry}"


def standing(r):
    """How a print stands in a run: "read back"; "not read back" (refused for a fault of its own, or marked); or "not
    judged" (the run has no such row, the print was not tried, or the refusal is the harness's own)."""
    if r is not None and r["verdict"] == "read back":
        return "read back"
    own = (
        r is not None
        and r["verdict"] in ("refused", "marked")
        and r["whose"] != "the harness's"
    )
    return "not read back" if own else "not judged"


def version_of(r):
    """Which VERSION of this tool made the row; None if the row cannot tell."""
    if "tool" in r:
        return r["tool"]
    return (2 if "alone" in r else 1) if r["what"] in ("goal", "context") else None


# (past this many bytes a message's term is cut: crates/antt-elab/src/report.rs, SHOWN_CAP; a goal's record has sixteen times as many, GOAL_CAP)
LONG = 4096


def lengths_and_costs(a, b, both):
    """Lines on how long the prints of two runs are, and, where both runs made each hole as its file's only one, on what a hole costs. 'a', 'b': the runs' rows
    by their keys; 'both': the keys that both have."""
    if not any("bytes" in a[k] and "bytes" in b[k] for k in both):
        return []
    lines = ["BYTES OF THE PRINTS, rows of both runs"]
    for what in sorted({a[k]["what"] for k in both}):
        mine = [
            (a[k].get("bytes"), b[k].get("bytes")) for k in both if a[k]["what"] == what
        ]
        printed = [(x, y) for x, y in mine if None not in (x, y)]
        long = [(x, y) for x, y in printed if max(x, y) > LONG]
        lines.append(
            f"  {what}: {len(printed)} rows with a print in both runs ({sum(y is None for x, y in mine if x is not None)} have one then alone, "
            f"{sum(x is None for x, y in mine if y is not None)} now alone); over {LONG} bytes: {sum(x > LONG for x, _ in printed)} then, "
            f"{sum(y > LONG for _, y in printed)} now"
            + (
                f"; of those: {sum(y < x for x, y in long)} shorter, {sum(y > x for x, y in long)} longer, {sum(y == x for x, y in long)} the same; "
                f"median {statistics.median(x for x, _ in long):.0f} then, {statistics.median(y for _, y in long):.0f} now"
                if long
                else ""
            )
        )
    # (a hole's rows all have its cost: its first row with a print in both runs stands for it; a hole that a run gave up has none)
    holes, alone = {}, set()
    for k in both:
        if a[k].get("only_hole") and b[k].get("only_hole"):
            alone.add((a[k]["file"], tuple(a[k]["span"])))
            if None not in (
                a[k].get("seconds"),
                b[k].get("seconds"),
                a[k].get("bytes"),
                b[k].get("bytes"),
            ):
                holes.setdefault((a[k]["file"], tuple(a[k]["span"])), k)
    if len(holes) > 1:
        steps = [
            (a[k]["steps"], b[k]["steps"])
            for k in holes.values()
            if None not in (a[k]["steps"], b[k]["steps"])
        ]
        if steps:
            lines.append(
                f"STEPS of elaborating the definition with the one hole in it, {len(steps)} holes: sum {sum(x for x, _ in steps)} then, "
                f"{sum(y for _, y in steps)} now; more now in {sum(y > x for x, y in steps)}, fewer in {sum(y < x for x, y in steps)}"
            )
        more = [b[k]["seconds"] - a[k]["seconds"] for k in holes.values()]
        lines.append(
            f"SECONDS that antt took for its report of the text with the one hole in it, {len(more)} holes ({len(alone) - len(holes)} left out: a run shows "
            f"nothing for them): median {statistics.median(a[k]['seconds'] for k in holes.values()):.2f} then, "
            f"{statistics.median(b[k]['seconds'] for k in holes.values()):.2f} now; a hole takes {statistics.mean(more):+.4f} s against then "
            f"(standard error {statistics.stdev(more) / len(more) ** 0.5:.4f} s). Seconds can be compared only between the two programs of one run with --beside."
        )
    return lines


def compare(before, after):
    """Two whole runs over the same texts, joined check by check. Rows come and go between runs (a hole that one run
    gave up shows its goal and its context in the other), so a row that only one run has is "not judged" in the other."""
    a = {tuple(r[k] for k in KEY): r for r in before}
    b = {tuple(r[k] for k in KEY): r for r in after}
    both = [k for k in a if k in b]
    moved = collections.defaultdict(list)
    for k in list(a) + [k for k in b if k not in a]:
        then, now = standing(a.get(k)), standing(b.get(k))
        if then != now:
            moved[then, now].append(k)
        elif then == "not read back" and (a[k]["verdict"], a[k]["kind"]) != (
            b[k]["verdict"],
            b[k]["kind"],
        ):
            moved["another reason"].append(k)
    lines = [
        f"rows: {len(before)} then, {len(after)} now, {len(both)} in both, "
        f"{len(a) - len(both)} only then, {len(b) - len(both)} only now",
        f"prints that differ: {sum(1 for k in both if a[k]['sum'] != b[k]['sum'])}",
    ]
    versions = {version_of(r) for r in before + after} - {None}
    if len(versions) > 1:
        lines.append(
            f"THE RUNS WERE MADE BY DIFFERENT VERSIONS OF THIS TOOL ({', '.join(map(str, sorted(versions)))}). A later one judges "
            "prints that an earlier one marked. So a print that the earlier run marked can count below as "
            '"cured", "for another reason now" or "out of sight" though antt is the same. Make the earlier run again with '
            "this version before you lay a move on antt."
        )
    lost = moved["read back", "not read back"]
    if versions and min(versions) < 12 <= max(versions) and lost:
        hold_one = sum(bool(b[k].get("underscores")) for k in lost)
        lines.append(
            "A version before 12 tried a print that holds the printer's _ only beside a hole, where a blank may stay open. So such a "
            f"print can count below as LOST though antt is the same: {hold_one} of the {len(lost)} hold one."
        )
    if any(r.get("only_hole") for r in before) != any(
        r.get("only_hole") for r in after
    ):
        lines.append(
            "ONE RUN WAS MADE WITH --alone AND THE OTHER WITHOUT IT. With antt the same, goals and their second forms differ "
            "between the two, so a print can count below as LOST or cured. Make both runs the same way before you lay a move "
            "on antt."
        )
    if any(r.get("as_written") for r in before) != any(
        r.get("as_written") for r in after
    ):
        lines.append(
            "ONE RUN WAS MADE WITH --as-written AND THE OTHER WITHOUT IT. With antt the same, more prints of the first mention a variable "
            "that the text does not name, so a print can count below as LOST FROM SIGHT or new in sight. Make both runs the same way "
            "before you lay a move on antt."
        )
    twice = len(before) - len(a) + len(after) - len(b)
    if twice:
        lines.append(
            f"ROWS WITH ONE NAME: {twice}. Each has the maker, file, place and entry of an earlier row of its run, and "
            "was left out. That is a fault of this tool's."
        )

    def verdict(r):
        return f"{r['verdict']} {r['kind'] or ''}".strip() if r else "no such row"

    for title, key in (
        ("LOST: read back then, not read back now", ("read back", "not read back")),
        (
            "LOST FROM SIGHT: read back then, not judged now",
            ("read back", "not judged"),
        ),
        ("cured: not read back then, read back now", ("not read back", "read back")),
        ("not read back in either, for another reason now", "another reason"),
        (
            "new in sight, and not read back: not judged then",
            ("not judged", "not read back"),
        ),
        ("new in sight, and read back: not judged then", ("not judged", "read back")),
        (
            "out of sight: not read back then, not judged now",
            ("not read back", "not judged"),
        ),
    ):
        lines.append(f"{title}: {len(moved[key])}")
        for k in moved[key][:40]:
            lines.append(
                f"  {where_it_is(b.get(k) or a[k])}: {verdict(a.get(k))} -> {verdict(b.get(k))}"
            )
        if len(moved[key]) > 40:
            lines.append(f"  and {len(moved[key]) - 40} more")
    lines.append(
        '"Not judged": no such row, not tried, or the harness\'s own fault. The two LOST lines are to be 0, or explained.'
    )
    return "\n".join(lines + lengths_and_costs(a, b, both)) + "\n"


def chosen(rows, refused_only, texts):
    """The rows, or those that were refused, the harness's own faults among them. Without texts: no print, no message
    and no variable's name, for a consumer whose texts may not leave the machine. Files' and definitions' names stay,
    and 'kind', which holds this tool's words and the names of antt's kinds alone."""
    found = [dict(r) for r in rows if r["verdict"] == "refused" or not refused_only]
    if not texts:
        for r in found:
            r.update(text=None, message=None, name=None)
            for more in ("beside", "asks", "written", "stood", "beneath"):
                if more in r:
                    r[more] = None
    return found


# ---------------------------------------------------------------------------------------------------------------
# This tool's own cases, which --cases runs. They need no antt: where a maker asks antt, a stand-in answers.
# ---------------------------------------------------------------------------------------------------------------

CASE = """-- a made-up text: every kind of place
use std.Nat.{ℕ, suc} -- and a comment (with a bracket
{- a block {- in a block -} with f = ( -}
data Two : Type 0 where
  a b : Two

pub const′ {ℓ κ} : {A : Type ℓ} {B : Type κ}
  → A → B → A
const′ x y = x

module _ (A : Type 0) (a₀ : A) where
  rec : R
  unfolding R
  rec = record {
    f = λ x. g (h x) a₀;
    s = "a ) text"
  }

  two : Vec A 2
  two = go (suc zero)
    where
      go : (k : ℕ) → Vec A (suc k)
      go k = let y : A = a₀ in cons y (rep k)

      up : A
      up = coe 0 1 (i. L i) (λ z. k z) a₀

mutual
  ev : ℕ → Two
  ev n = elim n [ zero ↦ a | suc (m → ih) ↦ flip ih ]

  od : ℕ → Two
  od n = (ev n , b).0

x + y = plus x y
"""


class StandIn:
    """Answers for antt's report, by the words in the text. Hole N shows the N-th of 'goals' and all of 'context'.
    What a print does that holds one of these words, at the first hearing (in a probe) and at the second (no hole left):
      BAD     a name that is not in scope, at both
      OTHER   it is read, as another type, at both
      OPEN(   it leaves a bracket open, so the file stops at its end
      HALT    the file stops at its end, and nothing says why
      CRASH   antt gives no report
      LATER   something stays undetermined beside the hole; then it is taken
      NEVER   something stays undetermined beside the hole; then it is refused
      SILENT  the probe gets no record; then the name is not in scope
      GONE    a name that is not in scope; then the report does not list the definition
      AFAR    it makes other text wrong: the refusal stands at the file's first character, at both
      UNLISTED  the report does not list the check of a signature
      FACES   the goal has a boundary, φ ↦ Good
      APART   the goal has a boundary, φ ↦ APART, which is not what the place requires: the refusal stands at the probe's first words
      MOVED   the goal has a boundary, φ ↦ MOVED, on a face that the place does not require: beside the hole it is taken; the term that stood
              there is something else on that face
      WORDS   the goal has a boundary one of whose faces shows words and no term
      HAZY    the goal has a boundary, φ ↦ Good ?3 beside other holes ?pbN, and φ ↦ Clear by itself
      GIVEN   the goal is given i = 0; NOTHELD: it is given NOTHELD = 0, which does not hold at the place; SYMBOL: it is given
              Υ f ∧ Υ {g, h} ∧ i = 0; SYMBAD: it is given Υ BADf; INSIDE: it is given i = 0 ∨ Υ f; ONLYSYM: it is given Υ f
      UNLIKE  a value that is read, and is not what its variable stands for
      PRETYPE a type in which no path runs
    The variable s may not be written, and the text does not name the variable hid.
    A line of the context that is laid down as three has a value, the third.
    A hole whose goal is laid down as None is refused. With one whose goal is "(crashes)" antt gives no report, and with
    "(stops)" the file stops at the hole. One whose goal is "(nothing)" shows no goal, and "(twice)" is shown twice.
    Of a goal, a line or a line's variable that is laid down as a pair, the first is shown beside other holes ?pbN, and
    the second by a hole that is the only one between two empty lines."""

    # (how long its last answer took, as a Farm says it)
    took = 0.25

    def __init__(self, goals, context=()):
        self.options = argparse.Namespace(most=0, alone=False)
        self.goals, self.context = goals, context

    @staticmethod
    def fault(text, lo, hi, first_hearing):
        """The first fault in the text from lo to hi: (kind, where it begins), or None."""
        for kind, pattern in (
            ("Scope", "BAD|GONE" if first_hearing else "BAD|SILENT"),
            ("TypeMismatch", r"(?<=: OTHER = )\S"),
            (
                "TypeMismatch",
                r"(?<=\] )in gg\b" if "[ NOTHELD" in text[lo:hi] else "$^",
            ),
            ("BoundaryMismatch", r"(?<=UNLIKE \] )=|let hh(?= : \(.*\) \[ φ ↦ APART)"),
            ("ExpectedType", r"(?<=\(i· : 𝕀\) → )\(PRETYPE"),
            (
                "BoundaryMismatch",
                "$^" if first_hearing else r"let hh(?= : \(.*\) \[ φ ↦ MOVED)",
            ),
            ("ScrutineeInCase", r"(?<= = )s\b"),
            ("Undetermined", "LATER|NEVER") if first_hearing else ("Unsolved", "NEVER"),
        ):
            found = re.compile(pattern).search(text, lo, hi)
            if found:
                return kind, found.start()
        return ("TypeMismatch", 0) if "AFAR" in text[lo:hi] else None

    def report(self, text, holes=True):
        def span(at, length=1):
            first = len(text[:at].encode("utf8"))
            return {
                "bytes": [first, first + len(text[at : at + length].encode("utf8"))]
            }

        def error(fault, length=1):
            return {
                "kind": fault[0],
                "message": "words",
                "span": span(fault[1], length),
            }

        if "CRASH" in text:
            return None
        if "OPEN(" in text or "HALT" in text:
            return {
                "stopped": {
                    "kind": "Layout",
                    "message": "still open",
                    "span": span(len(text) - 1),
                }
            }
        f = {
            "name": "m.f",
            "status": "admitted",
            "errors": [],
            "goals": [],
            "notes": [],
            "obligations": [],
        }
        for hole in re.finditer(r"\?pb([0-9]+)", text):
            f["status"] = "has-holes"
            around = text[text.rfind("\n\n", 0, hole.start()) + 1 :].split("\n\n")[0]
            only_one = len(re.findall(r"\?pb[0-9]+", around)) == 1

            def now(printed, only_one=only_one):
                return printed[only_one] if isinstance(printed, tuple) else printed

            goal = now(self.goals[int(hole.group(1))])
            if goal == "(crashes)":
                return None
            if goal == "(stops)":
                return {
                    "stopped": {
                        "kind": "Layout",
                        "message": "words",
                        "span": span(hole.start()),
                    }
                }
            if goal is None:
                f["errors"].append(
                    error(("CannotInfer", hole.start()), len(hole.group(0)))
                )
                continue
            lines = [
                {
                    "name": now(name),
                    "kind": "def" if value else "term",
                    "in_scope": name != "hid",
                    "type": {"glued": now(printed)},
                    "value": {"glued": now(value[0])} if value else None,
                }
                for name, printed, *value in self.context
            ]
            face = {
                "face": "φ",
                "term": {
                    "glued": "MOVED"
                    if "MOVED" in goal
                    else "APART"
                    if "APART" in goal
                    else now(("Good ?3", "Clear"))
                    if "HAZY" in goal
                    else "Good"
                },
            }
            no_term = {"face": "ψ", "term": None, "value_of": "words"}
            f["goals"] += {"(nothing)": 0, "(twice)": 2}.get(goal, 1) * [
                {
                    "name": hole.group(0)[1:],
                    "span": span(hole.start()),
                    "goal": {"glued": goal},
                    "boundary": [face, no_term]
                    if "WORDS" in goal
                    else [face]
                    if re.search("FACES|APART|HAZY|MOVED", goal)
                    else None,
                    "cofibration": "i = 0"
                    if "GIVEN" in goal
                    else "NOTHELD = 0"
                    if "NOTHELD" in goal
                    else "Υ f ∧ Υ {g, h} ∧ i = 0"
                    if "SYMBOL" in goal
                    else "Υ f"
                    if "ONLYSYM" in goal
                    else "Υ BADf"
                    if "SYMBAD" in goal
                    else "i = 0 ∨ Υ f"
                    if "INSIDE" in goal
                    else None,
                    "context": lines,
                }
            ]
        for probe in re.finditer(r"\{! .*? !\}", text):
            f["status"] = "has-holes"
            fault = self.fault(text, probe.start(), probe.end(), True)
            if "SILENT" in probe.group(0):
                judged = None
            elif not fault:
                judged = {"fits": True}
            elif fault[0] == "Undetermined":
                judged = {"fits": True, "unchecked": "something stays undetermined"}
            else:
                judged = {"fits": False, "error": "words", "refusal": error(fault)}
            f["goals"].append(
                {"name": None, "span": span(probe.start()), "probe": judged}
            )
        if f["status"] == "admitted" and self.fault(text, 0, len(text), False):
            f["errors"] = [error(self.fault(text, 0, len(text), False))]
        if f["errors"]:
            f["status"] = "rejected"
        checks = []
        for check in re.finditer(
            r"^pb·([0-9]+) : (?!.*UNLISTED).*\npb·[0-9]+ = (?!\?).*$", text, re.M
        ):
            fault = self.fault(text, check.start(), check.end(), False)
            status, errors = ("rejected", [error(fault)]) if fault else ("admitted", [])
            checks.append(
                {"name": "m.pb·" + check.group(1), "status": status, "errors": errors}
            )
        return {
            "stopped": None,
            "declarations": ([] if "GONE" in text and not holes else [f]) + checks,
        }


class StandInForRefusals:
    """A text whose word 'wrong' is refused, with two terms shown. A probe that holds BAD has a name out of scope; one that holds FITS fits; FACE misses a
    face; SIDE has not the place's type; either fits as the tube of a composition, and START fits as one where k = 1. With LOOSE something stays undetermined, which
    antt says of the probe, or beside a hole ?q of that hole. Any other probe does not fit, for its type. A hole ?zz fits, and shows a goal unless 0 = 1."""

    def __init__(self, crashes_on):
        self.crashes_on = crashes_on

    def report(self, text, holes=True):
        def span(word):
            at = len(text[: text.index(word)].encode("utf8"))
            return {"file": "F.antt", "bytes": [at, at + len(word.encode("utf8"))]}

        if self.crashes_on in text:
            return None
        f = {"name": "f", "status": "rejected", "errors": [], "goals": [], "notes": []}
        if "wrong" in text:
            shown_terms = {
                "expected": {"glued": "BAD.x é"},
                "actual": {"glued": "Good"},
            }
            f["errors"] = [
                {
                    "kind": "TypeMismatch",
                    "message": "words",
                    "span": span("wrong"),
                    **shown_terms,
                }
            ]
        if "?pb" in text:
            f["goals"] = [{"name": "pb", "span": span("?pb"), "goal": {"glued": "T"}}]
        if "{!" in text:
            kind = "Scope" if "BAD" in text else "BoundaryMismatch" if "FACE" in text else "TypeMismatch"  # fmt: skip
            refusal = {"kind": kind, "span": span("{!")}
            partial = "hcom 0 0 ?q [" in text
            as_one = ("FACE", "SIDE", "LOOSE", "?zz") + (("START",) if "(k = 1)" in text else ())  # fmt: skip
            if kind != "Scope" and ("FITS" in text or (partial and any(w in text for w in as_one))):  # fmt: skip
                probe = {"fits": True}
            elif "LOOSE" in text:
                probe = {"fits": True, "unchecked": "something stays undetermined"}
            else:
                probe = {"fits": False, "error": "words", "refusal": refusal}
            f["goals"] = [{"name": None, "span": span("{!"), "probe": probe}]
            if partial:
                decides = {"decides": ["?0"]} if "LOOSE" in text else {}
                f["goals"].append({"name": "q", "span": span("?q"), "goal": {"glued": "T"}, **decides})  # fmt: skip
            if "?zz" in text:
                shows = {} if "0 = 1" in text else {"goal": {"glued": "T"}}
                f["goals"].append({"name": "zz", "span": span("?zz"), **shows})
        return {"stopped": None, "declarations": [f]}


class StandInForSentences(StandInForRefusals):
    """StandInForRefusals' text. Its refusal lists sixteen terms: one with a name out of scope, one that is fine, one that antt cut, one with a variable of
    which antt says itself that the text does not name it, one with a label that names nothing, four that are printed beneath binders (fit to
    paste, with that variable in a binder's type, with a mark there, and with a label there that is spelled like that variable), a formula, one that fits, one
    that misses a face, one with which something stays undetermined, a point of the interval, a line, and one that has the place's type on a face alone.
    With an unfolding line in the text nothing is refused. Every text is kept."""

    options = argparse.Namespace(rejects="r")

    def __init__(self, crashes_on):
        super().__init__(crashes_on)
        self.texts = []

    def report(self, text, holes=True):
        self.texts.append(text)
        answer = super().report(text, holes)
        for f in answer["declarations"] if answer else []:
            if "unfolding" in text:
                f["errors"] = []
            f["status"] = "rejected" if f["errors"] else "admitted"
            for error in f["errors"]:
                del error["expected"], error["actual"]
                error["related"] = [{"kind": "not-in-scope", "name": "n"}]
                error["terms"] = [
                    {"in": "finding", "text": "BAD.x é"},
                    {"in": "finding", "text": "Good"},
                    {"in": "advice", "text": "Long", "cut": True},
                    {"in": "finding", "text": "suc n"},
                    {"in": "finding", "text": "f {zq = a}"},
                    {"in": "finding", "text": "suc m", "beneath": "(m : ℕ)"},
                    {
                        "in": "finding",
                        "text": "suc c",
                        "beneath": "(c : ℕ) (v : Box n)",
                    },
                    {
                        "in": "finding",
                        "text": "suc d",
                        "beneath": "(d : ‹private M.S›)",
                    },
                    {"in": "finding", "text": "suc e", "beneath": "(e : F {n = ℕ})"},
                    {"in": "finding", "text": "i = 0", "sort": "formula"},
                    {"in": "finding", "text": "FITS"},
                    {"in": "finding", "text": "FACE"},
                    {"in": "finding", "text": "LOOSE"},
                    {"in": "finding", "text": "0", "sort": "point"},
                    {"in": "finding", "text": "(i. A)", "sort": "line"},
                    {"in": "finding", "text": "SIDE"},
                ]
            for goal in f["goals"]:
                if "zq" in text and goal.get("probe"):
                    goal["probe"]["error"] = (
                        "no implicit argument `zq` is expected here"
                    )
        return answer


class StandInForFaces(StandInForSentences):
    """StandInForSentences, with a refusal that lists 'terms'."""

    def __init__(self, crashes_on, terms):
        super().__init__(crashes_on)
        self.terms = terms

    def report(self, text, holes=True):
        answer = super().report(text, holes)
        for f in answer["declarations"] if answer else []:
            for error in f["errors"]:
                error["related"], error["terms"] = [], [{"in": "finding", **t} for t in self.terms]  # fmt: skip
        return answer


class StandInForCommands:
    """Answers for antt type and antt report, by the words in the text. 'types': what antt type prints of each name; None: no answer; "(hangs)":
    it does not end in time. A check whose print holds BAD has a name out of scope there; OTHER is read, as another type, which is told at the
    name that is held against it; AFAR is refused at the file's first character; OPEN( stops the file at its end; with LOOSE something stays
    undetermined at the name. The written signature T is taken, and Tight leaves something undetermined too."""

    root = ""

    def __init__(self, types):
        self.types, self.text, self.texts = types, None, []

    def put(self, text):
        self.text = text
        self.texts.append(text or "")

    def antt(self, arguments):
        _, _, name = arguments
        printed = self.types.get(name)
        if printed == "(hangs)":
            return None
        if printed is None:
            return argparse.Namespace(returncode=3, stdout=b"no answer, in words")
        return argparse.Namespace(returncode=0, stdout=(printed + "\n").encode("utf8"))

    def report(self, text, holes=True):
        def span(at):
            first = len(text[:at].encode("utf8"))
            return {"bytes": [first, first + 1]}

        self.put(text)
        if "OPEN(" in text:
            stop = {
                "kind": "Layout",
                "message": "still open",
                "span": span(len(text) - 1),
            }
            return {"stopped": stop}
        checks = []
        for check in re.finditer(
            r"^(pb·t[0-9]+)(?: \{[^}]*\})? : (.*)\npb·t[0-9]+ = .*$", text, re.M
        ):
            errors = []
            for word, kind, at in (
                ("BAD", "Scope", check.start(2)),
                ("OTHER", "TypeMismatch", check.end(2) + 1),
                ("AFAR", "TypeMismatch", 0),
                ("LOOSE", "Unsolved", check.end(2) + 1),
                ("Tight", "Unsolved", check.end(2) + 1),
            ):
                if word in check.group(2):
                    errors = [{"kind": kind, "message": "words", "span": span(at)}]
            status = "rejected" if errors else "admitted"
            checks.append(
                {"name": "m." + check.group(1), "status": status, "errors": errors}
            )
        return {"stopped": None, "declarations": checks}


class StandInForAdvice:
    """Answers for antt's report of the declarations that the maker "advice" writes, by the name that each hands to pb·k:
    f       its implicit argument A is undetermined, and the edit is f {A = ▢}; so too, always, an argument of pb·k's own
    two     two are undetermined, A and B
    alias   the edit writes another name, real
    bad     the edit is made, and antt refuses a name in it
    lvl     a level is undetermined, and the edit is lvl { ▢ }; a blank there stops the file
    stay    the edit is made, and antt still lists the argument
    far     the edit holds …
    mute    something is undetermined, and no edit is advised
    local   it is not in scope after the file's last line
    let     a keyword: the file stops at it
    dies    antt gives no report of a text that holds it
    plain   nothing is undetermined"""

    def __init__(self):
        self.options = argparse.Namespace(most=0)

    def report(self, text, holes=True):
        def at(first, length):
            lo = len(text[:first].encode("utf8"))
            return {
                "bytes": [lo, lo + len(text[first : first + length].encode("utf8"))]
            }

        def asks(head, binder, edit, where, slot="Type 0"):
            advised = (
                [{"edit": edit, "at": where, "slot_type": {"glued": slot}}]
                if edit
                else []
            )
            origin = {"head": head, "binder": binder, "describe": f"{binder} of {head}"}
            return {"origin": origin, "decided_by": advised}

        if "(dies" in text:
            return None
        found = []
        for d in re.finditer(r"^(pb·d\S+) : pb·U\n\S+ = (.*)$", text, re.M):
            body, begins = d.group(2), d.start(2)
            if re.search(r"\(let\)|\{ _ \}", body):
                stop = {"kind": "Parse", "message": "words", "span": at(begins + 6, 1)}
                return {"stopped": stop}
            name = re.match(r"pb·k \((\S+?)[ )]", body).group(1)
            where, edited = at(begins + 6, len(name)), "{" in body
            mine = [asks("pb·k", "C", "pb·k {C = ▢}", at(begins, 4))]
            errors = []
            if name == "local" or (name == "bad" and edited):
                errors = [{"kind": "Scope", "message": "words", "span": where}]
            elif name in ("f", "alias", "bad", "stay", "far", "two") and (
                not edited or name == "stay"
            ):
                head = "real" if name == "alias" else name
                middle = " …" if name == "far" else ""
                mine.append(asks(name, "A", f"{head}{middle} {{A = ▢}}", where))
            if name == "two" and "{B" not in body:
                mine.append(asks(name, "B", "two {B = ▢}", where))
            if name == "two" and "{B" in body:
                mine.append(asks(name, "A", "two {A = ▢}", where))
            if name == "lvl" and not edited:
                mine.append(asks(name, "ℓ", "lvl { ▢ }", where, "Level"))
            if name == "mute":
                mine.append(asks(name, "A", None, where))
            status = "rejected" if errors else "undetermined"
            found.append(
                {
                    "name": "m." + d.group(1),
                    "status": status,
                    "errors": errors,
                    "obligations": mine,
                }
            )
        return {"stopped": None, "declarations": found}


class StandInForLines:
    """Answers for antt's report of the texts that the maker "lines" writes. A definition is a paragraph: name : T, perhaps an unfolding line, one clause;
    it may be indented. What antt says of one WITHOUT a line goes by its name:
      needs     refused; antt has seen it admitted with the line "unfolding a b", and says so; so it is with any name that is not listed here
      same      refused; antt says the same of "unfolding a", which is the line that stood
      wrong     refused; antt says the same of "unfolding BAD", with which it is refused all the same
      broken    refused; antt says the same of "unfolding OPEN(", which stops the file
      dies      refused; antt says the same of "unfolding DIES", of which it gives no report
      gone      refused; antt says the same of "unfolding GONE", with which the report does not list it
      narrow    refused; antt says the same of "unfolding n", with which it is admitted and the definition named user is not
      wordless  refused; antt has seen it admitted, and knows no way to write the line
      stuck     refused; antt has tried a line, and it was still refused
      unknown   refused; what came of antt's line is not known, and antt says why
      silent    refused, and antt tries no line
      idle      admitted all the same
      halts     the file stops without its line
      absent    the report does not list it without its line"""

    def __init__(self):
        self.options, self.texts = argparse.Namespace(most=0), []

    def report(self, text, holes=True):
        self.texts.append(text)
        if "DIES" in text:
            return None
        if "OPEN(" in text or re.search(r"^halts : T\nhalts", text, re.M):
            return {"stopped": {"kind": "Parse", "message": "words", "span": None}}
        found = []
        for d in re.finditer(
            r"^ *(\S+) : T\n( *unfolding .*\n)? *\S+ = .*$", text, re.M
        ):
            name, line = d.group(1), d.group(2)
            mine = {"name": "m." + name, "status": "admitted", "errors": []}
            bad = [{"kind": "TypeMismatch", "message": "words", "span": None}]
            if (name == "absent" and not line) or (line and "GONE" in line):
                continue
            if line and "BAD" in line:
                mine.update(
                    status="rejected",
                    errors=[{"kind": "Scope", "message": "words", "span": None}],
                )
            elif name == "user" and "unfolding n\n" in text:
                mine.update(status="rejected", errors=bad)
            elif not line and name not in ("idle", "user"):
                advised = {
                    "same": "unfolding a",
                    "wrong": "unfolding BAD",
                    "broken": "unfolding OPEN(",
                    "dies": "unfolding DIES",
                    "gone": "unfolding GONE",
                    "narrow": "unfolding n",
                    "wordless": None,
                }.get(name, "unfolding a  b")
                outcome = {"stuck": "still-refused", "unknown": "not-known"}.get(
                    name, "admitted"
                )
                mine.update(status="rejected", errors=bad)
                if name != "silent":
                    why = "words of antt's" if name == "unknown" else None
                    mine["unfolding_help"] = {
                        "outcome": outcome,
                        "line": advised,
                        "why": why,
                    }
            found.append(mine)
        return {"stopped": None, "declarations": found}


def stand_in_cases(expect):  # noqa: C901 (a list of cases, each with its stand-in)
    """The makers with a stand-in for antt: is each verdict laid at the right print's door?"""

    def verdicts(rows):
        return {
            (r["what"], r["text"]): (r["verdict"], r["kind"], r["whose"]) for r in rows
        }

    def held_to(title, got, wanted):
        for key, want in wanted:
            expect(
                f"{title}: {key} is {want}, not {got.get(key)}", got.get(key) == want
            )

    # The places of this text, in order: the whole body, (h x), x, (λ y. k y), k y, y, (a b), b, (c d), d, (e {v = n!}), w.
    source = (
        "f : {A : T} → é → T\nf x = g (h x) (λ y. k y) (a b) (c d) (e {v = n!}) w\n"
    )
    shown_goals = (
        "Good",
        "BAD.name x",
        "OTHER",
        "LATER",
        "Good ?3",
        "HALT",
        "SILENT",
        "GONE",
        "NEVER",
        "CRASH",
        "AFAR",
        None,
    )
    context = (
        ("x", "Good"),
        ("y", "a BAD"),
        ("s", "Good"),
        ("z", "OPEN( a"),
        ("BADv", "Fine"),
    )
    rows = goals(StandIn(shown_goals, context), "p", "p/F.antt", source)
    held_to(
        "goals",
        verdicts(rows),
        (
            (("goal", "Good"), ("read back", None, None)),
            (("goal", "BAD.name x"), ("refused", "Scope", "the print's")),
            (("goal", "OTHER"), ("refused", "TypeMismatch", "the print's")),
            (("goal", "LATER"), ("read back", None, None)),
            (("goal", "Good ?3"), ("read back", None, None)),
            (("goal", "HALT"), ("refused", "Layout", "the print's")),
            (("goal", "SILENT"), ("refused", "Scope", "the print's")),
            (("goal", "GONE"), ("refused", "NotJudged", "the harness's")),
            (("goal", "NEVER"), ("refused", "Unsolved", "the print's")),
            (("goal", "CRASH"), ("refused", "NoReport", "the harness's")),
            (("goal", "AFAR"), ("refused", "TypeMismatch", "the harness's")),
            (
                ("goal", None),
                ("not tried", "a hole is refused here: CannotInfer", None),
            ),
            (("context", "a BAD"), ("refused", "Scope", "the print's")),
            (("context", "OPEN( a"), ("refused", "Layout", "the print's")),
            (("context", "Fine"), ("refused", "Scope", "the print's")),
        ),
    )
    lines = {
        r["name"]: (r["verdict"], r["whose"], r["at"])
        for r in rows
        if r["what"] == "context"
    }
    expect(
        "a line beside refused ones is read back",
        lines["x"] == ("read back", None, None),
    )
    expect(
        "a variable that may not be written is the harness's fault",
        lines["s"] == ("refused", "the harness's", "held"),
    )
    expect(
        "a variable's name that is not in scope is the print's",
        lines["BADv"] == ("refused", "the print's", "held"),
    )
    expect(
        "holes with one context have its lines asked once",
        sum(r["what"] == "context" for r in rows) == 5,
    )
    expect(
        "every place has its row, and every row a verdict",
        len(rows) == 12 + 5 and all(r["verdict"] for r in rows),
    )
    # An unfolding line taken away.
    liner = StandInForLines()
    named = (
        "needs", "same", "wrong", "broken", "dies", "gone", "narrow", "wordless", "stuck", "unknown", "silent", "idle",
        "halts", "absent",
    )  # fmt: skip
    with_lines = "".join(f"{name} : T\nunfolding a\n{name} = t\n\n" for name in named)
    in_a_block = "module _ (x : A) where\n  inner : T\n  unfolding a\n  inner = t\n\n"
    lined = unfolding_lines(
        liner, "p", "p/F.antt", with_lines + "user : T\nuser = t\n\n" + in_a_block
    )
    refused_without = "without its line the definition is refused, and antt tries no line: TypeMismatch"
    held_to(
        "lines",
        {
            r["declaration"]: (r["text"], r["verdict"], r["kind"], r["whose"])
            for r in lined
        },
        (
            ("needs", ("unfolding a b", "read back", None, None)),
            ("inner", ("unfolding a b", "read back", None, None)),
            ("same", ("unfolding a", "read back", None, None)),
            ("narrow", ("unfolding n", "read back", None, None)),
            ("wrong", ("unfolding BAD", "refused", "Scope", "the print's")),
            ("broken", ("unfolding OPEN(", "refused", "Parse", "the print's")),
            ("dies", ("unfolding DIES", "refused", "NoReport", "the harness's")),
            ("gone", ("unfolding GONE", "refused", "NotJudged", "the harness's")),
            (
                "wordless",
                (
                    None,
                    "not tried",
                    "antt has seen the definition admitted, and knows no way to write the line",
                    None,
                ),
            ),
            (
                "stuck",
                (
                    None,
                    "not tried",
                    "the line that antt tried did not help: still-refused",
                    None,
                ),
            ),
            (
                "unknown",
                (
                    None,
                    "not tried",
                    "the line that antt tried did not help: not-known",
                    None,
                ),
            ),
            ("silent", (None, "not tried", refused_without, None)),
            (
                "idle",
                (
                    None,
                    "not tried",
                    "without its line the definition is admitted all the same",
                    None,
                ),
            ),
            ("halts", (None, "refused", "Parse", "the harness's")),
            ("absent", (None, "refused", "NotJudged", "the harness's")),
        ),
    )
    expect(
        "a definition without an unfolding line has no row, and a row says which line stood",
        len(lined) == 15 and {r["stood"] for r in lined} == {"unfolding a"},
    )
    expect(
        "one line is taken away at a time, and the advised one is written where it stood, as far in as it stood",
        all(text.count("unfolding a\n") >= 14 for text in liner.texts)
        and any("needs : T\nunfolding a b\nneeds = t" in text for text in liner.texts)
        and any(
            "  inner : T\n  unfolding a b\n  inner = t" in text for text in liner.texts
        ),
    )
    expect(
        "a line that is the one that stood is not run, and its row says so",
        [r["declaration"] for r in lined if r.get("as_it_stood")] == ["same"]
        and sum("same : T\nunfolding a\nsame = t" in text for text in liner.texts)
        == len(liner.texts) - 1,
    )
    expect(
        "a row says how many other declarations its line leaves refused, and so does the summary",
        {
            r["declaration"]: r["others_refused"]
            for r in lined
            if r.get("others_refused")
        }
        == {"narrow": 1}
        and "and other declarations of the file are not: 1, which leave 1 refused"
        in summary(lined)
        and "letter for letter, which gives the file as it was and is not run: 1"
        in summary(lined),
    )
    expect(
        "antt's own words on why its line did not help stand in the message, and not in the kind",
        [r["message"] for r in lined if r["declaration"] == "unknown"]
        == ["words of antt's"],
    )
    expect(
        "without texts a row keeps neither the line that stood nor any words of antt's",
        not any(
            r.get("stood")
            or r.get("text")
            or r.get("message")
            or "words of antt's" in str(r["kind"])
            for r in chosen(lined, False, False)
        ),
    )

    # What antt says to write.
    advised = advice(
        StandInForAdvice(),
        "p",
        "p/F.antt",
        "g : T\ng x = h f two (alias lvl) stay far plain f let bad mute local dies\n",
    )
    held_to(
        "advice",
        {
            (r["written"], r["text"]): (r["verdict"], r["kind"], r["whose"])
            for r in advised
        },
        (
            (("f", "f {A = ▢}"), ("read back", None, None)),
            (("two", "two {A = ▢}"), ("read back", None, None)),
            (("two", "two {B = ▢}"), ("read back", None, None)),
            (("alias", "real {A = ▢}"), ("refused", "AnotherHead", "the print's")),
            (("bad", "bad {A = ▢}"), ("refused", "Scope", "the print's")),
            (("lvl", "lvl { ▢ }"), ("read back", None, None)),
            (("stay", "stay {A = ▢}"), ("refused", "StillUndetermined", "the print's")),
            (("far", "far … {A = ▢}"), ("marked", "…", None)),
            (("plain", None), ("not tried", "nothing of it is undetermined", None)),
            (
                ("mute", None),
                ("not tried", "antt advises no edit for what is undetermined", None),
            ),
            (
                ("let", None),
                ("not tried", "the name by itself stops the file: a keyword", None),
            ),
            (
                ("local", None),
                (
                    "not tried",
                    "the name by itself is refused after the file's last line: Scope",
                    None,
                ),
            ),
            (("dies", None), ("refused", "NoReport", "the harness's")),
        ),
    )
    expect(
        "a name is asked once, each has a row, and the forgetful function's own arguments have none",
        len(advised) == 14,
    )
    expect(
        "a name of which antt gives no report makes the run not whole",
        unanswered(advised) == 1,
    )
    expect(
        "without texts a row keeps neither antt's words for the argument nor the name, which can be a variable's",
        not any(
            r.get("asks") or r.get("written") for r in chosen(advised, False, False)
        )
        and {r["declaration"] for r in advised} == {"g"},
    )

    # What antt type prints.
    printed_types = (
        "Good",
        "BAD.t",
        "OTHER",
        None,
        "AFAR",
        "OPEN( a",
        "(hangs)",
        "LOOSE",
    )
    names = ("f", "g", "h", "k", "l", "m", "n", "o")
    asked = StandInForCommands(dict(zip(names, printed_types, strict=True)))
    asked.types["inner"] = "Good"
    text_of_them = "".join(f"{name} : T\n{name} = a\n\n" for name in names)
    inner = "module _ {ℓ κ} (x : A) where\n  inner {μ} : T\n  inner = go\n    where\n      go : T\n      go = x\n"
    asked.types["q"] = "LOOSE"
    tight = "q : Tight\nq = a\n\n"
    told = commands(asked, "p", "p/F.antt", text_of_them + tight + inner)
    held_to(
        "commands",
        {r["declaration"]: (r["verdict"], r["kind"], r["whose"]) for r in told},
        (
            ("f", ("read back", None, None)),
            ("g", ("refused", "Scope", "the print's")),
            ("h", ("refused", "TypeMismatch", "the print's")),
            ("k", ("not tried", "antt type gives no answer: exit status 3", None)),
            # (the control is taken, so the fault lies in the print after all)
            ("l", ("refused", "TypeMismatch", "the print's")),
            ("o", ("refused", "Unsolved", "the print's")),
            ("q", ("refused", "Unsolved", "the harness's")),
            ("m", ("refused", "Layout", "the print's")),
            ("n", ("refused", "NoReport", "the harness's")),
            ("inner", ("read back", None, None)),
        ),
    )
    expect(
        "a definition of a module _ block is asked of antt type, and a where-bound one is not",
        [r["declaration"] for r in told] == [*names, "q", "inner"],
    )
    expect(
        "a type's leading implicit binders are found",
        [
            leading_binders(t)
            for t in (
                "{A B : T} → {x : A 0} → (y : B) → {z : C} → D",
                "A → B",
                "{A : T} ⦃x : A⦄ → B",
            )
        ]
        == [[("{", "A"), ("{", "B"), ("{", "x")], [], [("{", "A"), ("⦃", "x")]],
    )
    expect(
        "a block's level parameters come before the definition's own",
        any(
            "pb·t9 {ℓ κ μ} : Good\npb·t9 = inner {ℓ, κ, μ}" in text
            for text in asked.texts
        ),
    )
    expect(
        "a command that does not end in time makes the run not whole",
        unanswered(told) == 1,
    )
    commands(asked, "p", "p/F.antt", "module {ℓ}\n\nf : T\nf = a\n")
    expect(
        "a print is pasted outside the section of a module line",
        asked.texts[-1].startswith("module _ {ℓ} where\n\n  f : T\n  f = a\n")
        and "\npb·t0 {ℓ} : Good\npb·t0 = f {ℓ}" in asked.texts[-1],
    )
    commands(asked, "p", "p/F.antt", "mod F {ℓ} where\n\nf : T\nf = a\n")
    a_block = "mod _ {ℓ} where\n\n  f : T\n  f = a\n"
    expect(
        "and outside the section of a line mod F … where; a block stays as it is",
        asked.texts[-1].startswith(a_block)
        and "\npb·t0 {ℓ} : Good\npb·t0 = f {ℓ}" in asked.texts[-1]
        and module_line_as_a_block(a_block) == a_block,
    )

    # The rest of a goal's record. The places of this text, in order: the whole body, (h x), x, (k y), y, (l z), z, (m v), v, (n u), u, (o t), t.
    rest = goals(
        StandIn(
            (
                "FACES",
                "APART",
                "WORDS",
                "GIVEN",
                "NOTHELD",
                "SYMBOL",
                "HAZY",
                ("Good ?3 FACES", "FACES Mended"),
                "SYMBAD",
                "INSIDE",
                ("Good ?3 ONLYSYM", "Mended"),
                "MOVED",
                "Good",
            ),
            (
                ("x", "Good", "Fine"),
                ("y", "Good", "UNLIKE"),
                ("z", "Good", "a BAD"),
                ("u", "a BAD", "Fine2"),
                ("hid", "Good", "Fine3"),
                ("p", "PRETYPE", "Fine4"),
                ("p2", "PRETYPE", "b BAD"),
                ("w", "Good"),
            ),
        ),
        "p",
        "p/F.antt",
        "f : T\nf x = g (h x) (k y) (l z) (m v) (n u) (o t)\n",
    )
    held_to(
        "the rest of a goal",
        verdicts(rest),
        (
            (("value", "Fine"), ("read back", None, None)),
            (("value", "UNLIKE"), ("refused", "BoundaryMismatch", "the print's")),
            (("value", "a BAD"), ("refused", "Scope", "the print's")),
            (
                ("value", "Fine2"),
                ("not tried", "the type beside it does not read back", None),
            ),
            (("value", "Fine4"), ("read back", None, None)),
            (("value", "b BAD"), ("refused", "Scope", "the print's")),
            (("boundary", "φ ↦ Good"), ("read back", None, None)),
            (("boundary", "φ ↦ APART"), ("refused", "BoundaryMismatch", "the print's")),
            (("boundary", "φ ↦ MOVED"), ("refused", "BoundaryMismatch", "the print's")),
            (("boundary", None), ("not tried", "nothing is printed", None)),
            (("boundary", "φ ↦ Clear"), ("read back", None, None)),
            (("given", "i = 0"), ("read back", None, None)),
            (("given", "NOTHELD = 0"), ("refused", "TypeMismatch", "the print's")),
            (("given", "Υ f ∧ Υ {g, h} ∧ i = 0"), ("read back", None, None)),
            (("given", "Υ BADf"), ("refused", "Scope", "the print's")),
            # (beside its names no type is written: a blank in the goal's type does not have it asked again)
            (("given", "Υ f"), ("read back", None, None)),
            (
                ("given", "i = 0 ∨ Υ f"),
                ("not tried", "a symbol Υ stands inside its cofibration", None),
            ),
        ),
    )
    expect(
        "a given line is taken apart into its symbols' names and its cofibration",
        [
            symbols_and_faces(given)
            for given in (
                "Υ f ∧ Υ {g, h} ∧ i = 0 ∧ j = 1",
                "Υ ◌∧◌ ∧ Υ _⁻¹",
                "i = 0",
                "i = 0 ∨ Υ f",
            )
        ]
        == [
            ("f g h", "i = 0 ∧ j = 1"),
            ("◌∧◌ _⁻¹", ""),
            ("", "i = 0"),
            ("", "i = 0 ∨ Υ f"),
        ],
    )
    expect(
        "a goal's list of what unfolds goes into its given line",
        [
            given_of({"unfolding": ["f", "g"], "cofibration": "i = 0 ∨ i = 1"}),
            given_of({"unfolding": ["f"], "cofibration": None}),
            given_of({"cofibration": None}),
        ]
        == ["Υ f ∧ Υ g ∧ i = 0 ∨ i = 1", "Υ f", None],
    )
    expect(
        "without texts a row does not keep the type beside its print",
        not any(r.get("beside") for r in chosen(rest, False, False)),
    )
    said = summary(rest)
    expect(
        "the summary tells the values that are held to a pretype alone, and the given lines that have a cofibration",
        "held to their type alone, a pretype, and not to their variable: checks 1, read back 1"
        in said
        and "with a cofibration, which is held to the place (of the others only symbols' names are read): checks 3, read back 2"
        in said,
    )

    class Listening(StandIn):
        """A stand-in that keeps the texts that it was asked about."""

        texts = ()

        def report(self, text, holes=True):
            self.texts += (text,)
            return super().report(text, holes)

    # The places: f's whole body, (a b), b, (c d), d, and the same five of h. The second is made again for its goal, the seventh for its
    # boundary alone.
    shown_there = ["Good"] * 10
    shown_there[1], shown_there[6] = ("Good ?3", "Mended"), "HAZY"
    listening = Listening(shown_there)
    two = "f : T\nf = g (a b) (c d)\n\nh : T\nh = k (e i) (m n)\n"
    goals(listening, "p", "p/F.antt", two)
    expect(
        "a hole that is made again for a boundary alone does not share its turn with one that is made again for its goal",
        sum("?pb1" in text and "?pb6" in text for text in listening.texts) == 1,
    )
    # The clauses as they are written.
    passes_over = "f : {A : T} → é → T\nf x = g x\n"
    named_for_it = Listening(("Good", "Good"))
    goals(named_for_it, "p", "p/F.antt", passes_over)
    kept = Listening(("Good", "Good"))
    kept.options = argparse.Namespace(most=0, alone=False, as_written=True)
    as_they_are = goals(kept, "p", "p/F.antt", passes_over)
    expect(
        "with --as-written no implicit argument is named for a clause, and the rows say so",
        any("f {A = A} x" in text for text in named_for_it.texts)
        and not any("{A = A}" in text for text in kept.texts)
        and all(r["as_written"] for r in as_they_are),
    )
    expect(
        "compare warns if one run was made with --as-written and the other without it",
        "ONE RUN WAS MADE WITH --as-written" in compare(as_they_are, rows)
        and "ONE RUN WAS MADE WITH --as-written" not in compare(rows, rows),
    )

    mended = [r for r in rest if r.get("beside") == "FACES Mended"]
    expect(
        "a boundary beside a type that holds a blank is asked again with the hole by itself",
        [(r["what"], r["verdict"], r["alone"]) for r in mended]
        == [("boundary", "read back", True)],
    )
    whats = ("context-lines", "stated-lines", "context-lines", "goal", "context", "value", "value", "boundary", "given", "shape")  # fmt: skip
    expect(
        "the values, the boundary and the given line have probes of their own, and so have the texts in lines, which come last",
        [[r["what"] for r in b] for b in in_probes([{"what": w} for w in whats])]
        == [
            ["goal", "context"],
            ["shape"],
            ["value", "value"],
            ["boundary"],
            ["given"],
            ["stated-lines"],
            ["context-lines", "context-lines"],
        ],
    )
    expect(
        "a variable that the text does not name has no row for its value",
        not any(r["text"] == "Fine3" for r in rest),
    )
    expect(
        "a value that is something else is refused at what is held against it",
        next(r for r in rest if r["text"] == "UNLIKE")["at"] == "held",
    )
    expect(
        "a value whose type is a pretype is held to that type alone, and its row says so",
        [r["text"] for r in rest if r.get("plainly")] == ["Fine4"],
    )
    expect(
        "holes with one context have its values asked once",
        sum(r["what"] == "value" for r in rest) == 6,
    )
    afar = next(r for r in rows if r["text"] == "AFAR")
    expect("a refusal outside the probe is marked so", afar["at"] == "outside")
    expect(
        "and the summary lists it apart",
        "  the harness's own, by kind: 1 TypeMismatch, outside the probe\n"
        in summary(rows),
    )
    expect(
        "one crash makes the run not whole",
        unanswered(rows) == 1 and "THE RUN IS NOT WHOLE: for 1 row(s)" in summary(rows),
    )
    expect(
        "rows tell the place in the tree's own text, not in the text with the implicits named",
        [(r["line"], r["column"]) for r in rows if r["text"] in ("BAD.name x", "HALT")]
        == [(2, 9), (2, 23)],
    )

    rows = goals(
        StandIn(("CRASH",), (("z", "OPEN( a"), ("x", "Good"))),
        "p",
        "p/F.antt",
        "f : T\nf = a\n",
    )
    held_to(
        "a crash beside a print that leaves a bracket open",
        verdicts(rows),
        (
            (("goal", "CRASH"), ("refused", "NoReport", "the harness's")),
            (("context", "OPEN( a"), ("refused", "Layout", "the print's")),
            (("context", "Good"), ("read back", None, None)),
        ),
    )

    class Watched(StandIn):
        """Notes the texts that it is asked about."""

        texts = []

        def report(self, text, holes=True):
            self.texts.append(text)
            return super().report(text, holes)

    # The places, in order: 0 the whole body, 1 (a b), 2 b, 3 (c d), 4 d, 5 (e i), 6 i, 7 (k l), 8 l, 9 (λ y. m y), 10 m y,
    # 11 y, 12 (n o), 13 o, 14 (p q), 15 q, 16 (r z), 17 z, 18 (t u), 19 u, 20 w.
    beside_and_alone = {
        2: ("‹private m.f› ?3", "Plain"),
        3: ("?1 x", "BAD.z"),
        4: ("… ?4", "… still"),
        6: ("x@2 ?5", None),
        8: "what? x",
        5: ("T ?0", "T ?ℓ1"),
        7: ("?2", None),
        9: ("Good ?3", "FACES Mended"),
        10: ("L ?4", "Lambda"),
        12: ("?5", "(crashes)"),
        14: ("?6", "(stops)"),
        16: ("?7", "(nothing)"),
        18: ("?8", "(twice)"),
        20: ("?9", "P hid"),
    }
    rows = goals(
        Watched(
            [beside_and_alone.get(n, "Good") for n in range(21)],
            (
                ("x", "Good"),
                ("v", ("V ?0", "V")),
                (("u", "u′"), ("U ?0", "U")),
                ("w", ("x@1 ?0", "W")),
                ("q", "x@1 q"),
                ("hid", "Good"),
            ),
        ),
        "p",
        "p/F.antt",
        "f : {A : T} → T\nf = g (a b) (c d) (e i) (k l) (λ y. m y) (n o) (p q) (r z) (t u) w\n",
    )
    got = [
        (r["column"], r["what"], r["text"], r["verdict"], r["kind"])
        for r in rows
        if r["alone"]
    ]
    for want in (
        (7, "context", "V", "read back", None),
        (7, "context", None, "not tried", "nothing is printed"),
        (7, "context", "W", "read back", None),
        (10, "goal", "Plain", "read back", None),
        (16, "goal", "… still", "marked", "…"),
        (22, "goal", None, "not tried", "a hole is refused here: CannotInfer"),
        (13, "goal", "BAD.z", "refused", "Scope"),
        (19, "goal", "T ?ℓ1", "read back", None),
        (25, "goal", None, "not tried", "a hole is refused here: CannotInfer"),
        (31, "goal", "FACES Mended", "read back", None),
        (37, "goal", "Lambda", "read back", None),
        (42, "goal", None, "not tried", "antt gave no report of the text with the holes"),
        (48, "goal", None, "not tried", "with a hole here the file stops: Layout"),
        (54, "goal", None, "not tried", "the hole shows no goal"),
        (60, "goal", None, "not tried", "the hole shows several goals"),
        (66, "goal", "P hid", "not tried", "it mentions a variable that the text does not name"),
    ):  # fmt: skip
        expect(
            f"a print that held ?N gives way to what its hole shows by itself: {want}",
            want in got,
        )
    expect("and no other print does", len(got) == 16)
    expect(
        "the hole's other rows stay, a marked one that holds no ?N among them, and none comes twice",
        len(rows) == 21 + 5 + 5
        and len({tuple(r[k] for k in KEY) for r in rows}) == len(rows)
        and [(r["text"], r["kind"]) for r in rows if not r["alone"] and r["kind"]]
        == 2 * [("x@1 q", "x@N")]
        and sum(r["verdict"] == "read back" for r in rows if not r["alone"]) == 13
        and all(r["sum"] == sum_of(r["text"]) for r in rows),
    )
    expect(
        "whether the goal has faces is what the hole shows by itself",
        [r["text"] for r in rows if r.get("faces")] == ["FACES Mended"],
    )
    expect("a crash at a hole by itself makes the run not whole", unanswered(rows) == 1)
    expect(
        "the summary counts them apart",
        "  prints that held a blank (?N) beside other holes, asked again with the hole by itself: checks 7, read back 6, "
        "refused 1 (for a name 1; by kind: Scope 1); marked 1 (… 1); the harness's own 0; not tried 8\n"
        "  of those, prints that still hold a blank: checks 1, read back 1, refused 0; marked 0; "
        "the harness's own 0; not tried 0\n" in summary(rows),
    )
    older = [{k: v for k, v in r.items() if k != "blanks"} | {"tool": 3} for r in rows]
    expect(
        "of an earlier version's rows, which do not count blanks, the summary has no such line",
        "asked again with the hole by itself" in summary(older)
        and "still hold a blank" not in summary(older),
    )
    made = [
        " ".join(re.findall(r"\?pb[0-9]+|\{!|\?(?= )", text)) for text in Watched.texts
    ]
    expect(
        "first all the holes that do not stand inside one another, then each hole with a blank, alone in the text",
        made[3] == "?pb1 ?pb3 ?pb5 ?pb7 ?pb9 ?pb12 ?pb14 ?pb16 ?pb18 ?pb20"
        and ", ".join(made).endswith(
            ", ?pb11, {!, ?pb1, {!, ?pb3, {!, ?pb5, {!, ?pb7, ?pb9, {!, ?pb12, ?pb14, ?pb16, ?pb18, ?pb20, ?pb2, {!, "
            "?pb4, ?pb6, ?pb10, {!, , "
        ),
    )
    expect(
        "a print that holds a blank beside other holes is not pasted",
        not any("T ?0" in text or "?1 x" in text for text in Watched.texts),
    )
    expect(
        "a print that still holds a blank is pasted, and though it fits beside ?q it is heard again with the term put back",
        ["{!" in text for text in Watched.texts if "T ?ℓ1" in text] == [True, False],
    )
    expect(
        "a hole by itself stands where it stood, in the text with the implicits named",
        "f {A = A} = g (a b) ?pb3 (e i) (k l) (λ y. m y) (n o) (p q) (r z) (t u) w\n"
        in "".join(Watched.texts),
    )

    class Stays(StandIn):
        """Its one hole shows a print with a blank, which fits beside ?q. 'answer' is what the second hearing of the goal gets, and 'blank'
        the words at which something stays open then. 'texts': what it was asked."""

        def __init__(self, answer, printed="W ?1 k", blank="?1", line="Good"):
            super().__init__([printed] * 4, (("x", line),))
            self.answer, self.blank, self.texts = answer, blank, []

        def report(self, text, holes=True):
            self.texts.append(text)
            if holes or "let hh" not in text:
                return super().report(text, holes)
            at = len(text[: text.index(self.blank)].encode("utf8"))
            open_blank = {"type": {"glued": "Level"}, "span": {"bytes": [at, at + 1]}}
            f = {"name": "m.f", "status": "admitted", "errors": [], "goals": []}
            f.update(notes=[], obligations=[])
            if self.answer == "unsolved":
                f.update(status="unsolved", obligations=[open_blank])
            return {
                "no report": None,
                "not listed": {"stopped": None, "declarations": []},
            }.get(self.answer, {"stopped": None, "declarations": [f]})

    for answer, printed, want in (
        ("admitted", "W ?1 k", ("read back", None, None)),
        ("admitted", "?1", ("read back", None, None)),
        ("unsolved", "W ?1 k", ("refused", "Unsolved", "the print's")),
        ("not listed", "W ?1 k", ("refused", "NotJudged", "the harness's")),
        ("no report", "W ?1 k", ("refused", "NoReport", "the harness's")),
    ):
        rows = goals(Stays(answer, printed), "p", "p/F.antt", "f : T\nf = a\n")
        got = [
            (r["verdict"], r["kind"], r["whose"]) for r in rows if r["what"] == "goal"
        ]
        expect(
            f"a print with a blank, {printed}, goes by the second hearing: {answer}: {got}",
            got == [want],
        )
    rows = signatures(
        StandIn(["T ?3"] + ["Good"] * 5), "p", "p/F.antt", "f : T\nf = a\n"
    )
    expect(
        f"a signature that holds a blank is pasted, and its row counts the blank: {verdicts(rows)}",
        [(r["text"], r["blanks"], r["verdict"]) for r in rows]
        == [("T ?3", 1, "read back")],
    )

    def hearings(farm, words):
        """Of the texts that held the words, in order: whether it was a probe beside a hole (the first hearing)."""
        return ["{!" in text for text in farm.texts if words in text]

    # The printer's own blank: _ for an argument that the function never uses.
    for answer, printed, want, heard in (
        # (a later argument's type decides it, as v : Vec A n does in g _ v)
        ("admitted", "g _ v", ("read back", None, None, None), [True, False]),
        ("unsolved", "W _ k", ("refused", "Unsolved", "the print's", "print"), [True, False]),
        ("admitted", "_", ("read back", None, None, None), [True, False]),
        # (no term: a binder, and a case's pattern)
        ("unsolved", "(λ _ y. W) k", ("read back", None, None, None), [True]),
        ("unsolved", "elim k [ c _ ↦ W ]", ("read back", None, None, None), [True]),
    ):  # fmt: skip
        farm = Stays(answer, printed, "_")
        rows = goals(farm, "p", "p/F.antt", "f : T\nf = a\n")
        got = [
            (r["verdict"], r["kind"], r["whose"], r["at"])
            for r in rows
            if r["what"] == "goal"
        ]
        expect(
            f"a print with a _ that stands as a term, and no other, goes by the second hearing: {printed}, {answer}: {got}, "
            f"{hearings(farm, 'hh : ' + printed)}",
            got == [want] and hearings(farm, "hh : " + printed) == heard,
        )
        expect(
            f"its row counts the _ apart from the blanks ?N, and its hole is not made again: {printed}",
            [(r["underscores"], r["blanks"], r["alone"]) for r in rows]
            == [(len(heard) - 1, 0, False), (0, 0, False)]
            and sum("?pb" in text for text in farm.texts) == 1,
        )
    open_one = goals(Stays("unsolved", "W _ k", "_"), "p", "p/F.antt", "f : T\nf = a\n")
    expect(
        "the summary has a line for such prints",
        "  prints that hold a _ of the printer's, for an argument that the function never uses: checks 1, read back 0, "
        "refused 1 (for a name 0; by kind: Unsolved 1); marked 0; the harness's own 0; not tried 0\n"
        in summary(open_one),
    )
    older = [
        {k: v for k, v in r.items() if k != "underscores"} | {"tool": 11}
        for r in open_one
    ]
    for r in older:
        settle(r, "read back")
    expect(
        "of an earlier version's rows, which do not count them, the summary has no such line",
        "of the printer's" not in summary(older),
    )
    joined = compare(older, open_one)
    for piece in (
        f"VERSIONS OF THIS TOOL (11, {VERSION})",
        "can count below as LOST though antt is the same: 1 of the 1 hold one.",
        "LOST: read back then, not read back now: 1\n",
        "p/F.antt:2:5 f goal: read back -> refused Unsolved",
        "prints that differ: 0",
    ):
        expect(
            f"compare joins the rows of version 11 and of a version from 12 on, and says: {piece}",
            piece in joined,
        )
    expect(
        "between two runs of one version, or where nothing is lost, it says nothing of the kind",
        "A version before 12"
        not in compare(open_one, open_one)
        + compare(older, older)
        + compare(open_one, older)
        + compare([r | {"tool": 12} for r in older], open_one),
    )
    farm = Stays("admitted", "Good", line="V _ k")
    rows = goals(farm, "p", "p/F.antt", "f : T\nf = a\n")
    expect(
        f"a line of the context that holds a _ is heard a second time, and the goal beside it is not: {verdicts(rows)}",
        verdicts(rows)
        == {
            ("goal", "Good"): ("read back", None, None),
            ("context", "V _ k"): ("read back", None, None),
        }
        and hearings(farm, "V _ k") == [True, False]
        and hearings(farm, "hh : Good") == [True],
    )
    for beside in ("GIVEN W _ k", "GIVEN W ?1 k"):
        farm = Stays("admitted", beside, beside[8])
        rows = goals(farm, "p", "p/F.antt", "f : T\nf = a\n")
        expect(
            f"so is a print whose probe writes a type beside it that holds a blank of either kind, {beside}: {verdicts(rows)}",
            verdicts(rows)[("given", "i = 0")] == ("read back", None, None)
            and [(r["underscores"], r["blanks"]) for r in rows if r["what"] == "given"]
            == [(0, 0)]
            and hearings(farm, "let gg") == [True, False],
        )
    rows = signatures(
        StandIn(["T _"] + ["Good"] * 5), "p", "p/F.antt", "f : T\nf = a\n"
    )
    expect(
        f"a signature's row counts them too: {verdicts(rows)}",
        [(r["text"], r["underscores"], r["verdict"]) for r in rows]
        == [("T _", 1, "read back")],
    )
    expect(
        "a print of antt type has its _ counted",
        [
            r["underscores"]
            for r in commands(
                StandInForCommands({"f": "T _"}), "p", "p/F.antt", "f : T\nf = a\n"
            )
        ]
        == [1],
    )

    class ShowsABlank(StandInForRefusals):
        def report(self, text, holes=True):
            report = super().report(text, holes)
            for e in report["declarations"][0]["errors"]:
                e.update({"expected": {"glued": "?3 k"}} if "expected" in e else {})
            return report

    rows = refusals(ShowsABlank("NEVER"), "p", "p/F.antt", "f : T\nf = wrong\n")
    expect(
        f"a refusal's term that holds a blank is pasted: {verdicts(rows)}",
        ("?3 k", 1, "read back")
        in [(r["text"], r["blanks"], r["verdict"]) for r in rows],
    )

    class Shaped(StandIn):
        """Hole N also shows the N-th of 'shapes', if that is not None, as its display by shape. Of a pair, the first is shown
        beside other holes and the second by a hole that is the text's only one. 'texts': what it was asked."""

        def __init__(self, goals, shapes):
            super().__init__(goals)
            self.shapes, self.texts = shapes, []

        def report(self, text, holes=True):
            self.texts.append(text)
            # (the stand-in finds a probe on one line: a line break in one counts as a space, and no place moves)
            one_line = re.sub(
                r"\{! .*? !\}",
                lambda m: m.group(0).replace("\n", " "),
                text,
                flags=re.S,
            )
            report = super().report(one_line, holes)
            only_one = len(re.findall(r"\?pb[0-9]+", text)) == 1
            for d in (report or {}).get("declarations", ()):
                for g in d["goals"]:
                    lines = g["name"] and self.shapes[int(g["name"][2:])]
                    if isinstance(lines, tuple):
                        lines = lines[only_one]
                    if lines:
                        g["by_shape"] = {
                            "lines": lines,
                            "whole": "…" not in "".join(lines),
                        }
            return report

    def displays(goal, lines, source="f : T\nf =\n      a\n"):
        """The rows of 'source', whose first hole shows this goal and this display, and the texts that antt was asked."""
        farm = Shaped([goal, "Good", "Good"], [lines, None, None])
        return goals(farm, "p", "p/F.antt", source), farm.texts

    rows, pasted = [], []
    for lines in (
        ["Good →", "    Good"],
        ["Good →", "    BAD.x"],
        ["Good →", "    …"],
        None,
    ):
        made, texts = displays("Good", lines)
        rows += made
        pasted += [t for t in texts if "let hh : Good →\n" in t and "{!" in t]
    expect(
        f"a display by shape is a print of its own, pasted over its lines: {verdicts(rows)}",
        [
            (r["text"], r["verdict"], r["kind"], r["whole"], r["tool"])
            for r in rows
            if r["what"] == "shape"
        ]
        == [
            ("Good →\n        Good", "read back", None, True, VERSION),
            ("Good →\n        BAD.x", "refused", "Scope", True, VERSION),
            ("Good →\n        …", "marked", "…", False, VERSION),
        ]
        and [r["verdict"] for r in rows if r["what"] == "goal"] == ["read back"] * 4,
    )
    expect(
        "its lines are set further in than the place, and it has a probe of its own",
        len(pasted) == 2
        and all(
            re.search(
                r"\n      \{! let hh : Good →\n {14}(Good|BAD\.x) = \?q in hh !\}\n", t
            )
            for t in pasted
        ),
    )
    expect(
        "the summary counts the displays apart",
        "  of these, shape (a goal's display in lines): checks 2, read back 1, refused 1 (for a name 1; by kind: Scope 1); marked 1 (… 1)"
        in summary(rows),
    )
    made, texts = displays("Good", ["Good →", "    Good"], "f : T\nf =\n      g a\n")
    expect(
        "the column is that of the place's first word",
        any(
            "\n      {! let hh : Good →\n" + 14 * " " + "Good = ?q in hh !}\n" in t
            for t in texts
        ),
    )
    made, texts = displays("LATER", ["Good →", "    BAD.x"])
    expect(
        f"beside a goal that is heard again, a display is heard by itself and keeps its own refusal: {verdicts(made)}",
        [(r["verdict"], r["kind"]) for r in made if r["what"] == "shape"]
        == [("refused", "Scope")]
        and any("BAD.x" in t and "{!" not in t and "?pb" not in t for t in texts),
    )
    made, texts = displays("Good", ["Good →", "    LATER"])
    expect(
        f"a display with something undetermined beside the hole is taken at the second hearing: {verdicts(made)}",
        [(r["verdict"], r["kind"]) for r in made if r["what"] == "shape"]
        == [("read back", None)]
        and any("LATER" in t and "{!" not in t and "?pb" not in t for t in texts),
    )
    for beside, title in (
        (["Good ?1 →", "    Good"], "a hole by itself renews its display"),
        (None, "a display that a hole shows only by itself gets its row"),
    ):
        farm = Shaped(
            ["Good", ("?1 x", "Plain"), "Good", "Good", "Good"],
            [None, (beside, ["Good →", "    Plain"]), None, None, None],
        )
        made = goals(farm, "p", "p/F.antt", "f : T\nf = g (a b) (c d)\n")
        expect(
            f"{title}: {verdicts(made)}",
            [
                (r["text"], r["verdict"], r["alone"], r["whole"])
                for r in made
                if r["what"] == "shape"
            ]
            == [("Good →\n        Plain", "read back", True, True)],
        )
    made, _ = displays("FACES Good", ["Good →", "    Good"])
    expect(
        "a display's row says whether the goal has faces",
        [r["faces"] for r in made if r["what"] == "shape"] == [True],
    )
    expect(
        "a goal with no lines has no display",
        by_shape({"by_shape": {"lines": [], "whole": True}}) is None,
    )

    class Filled(Shaped):
        """Hole N also shows the N-th of 'stated', if that is not None, as its stated type in lines, and a line of the context whose
        variable is in 'types' shows what stands there as its type in lines. Of a pair, the first is shown beside other holes and the
        second by a hole that is the text's only one. A type that is pasted is held to the texts on one line: if it has the words of none
        of them, it is read as another type."""

        def __init__(self, goals, stated, context=(), types=None):
            super().__init__(goals, [None] * len(goals))
            self.context, self.stated, self.types = context, stated, types or {}
            one_line = [*goals, *(printed for _, printed in context)]
            self.right = {
                t for p in one_line for t in (p if isinstance(p, tuple) else (p,))
            }

        def fault(self, text, lo, hi, first_hearing):
            found = StandIn.fault(text, lo, hi, first_hearing)
            pasted = re.compile(r"let (?:hh|c·[0-9]+) : (.*?) = ", re.S)
            for m in () if found else pasted.finditer(text, lo, hi):
                if squeezed(m.group(1)) not in self.right:
                    return "TypeMismatch", m.end()
            return found

        def report(self, text, holes=True):
            report = super().report(text, holes)
            only_one = len(re.findall(r"\?pb[0-9]+", text)) == 1

            def now(lines):
                return lines[only_one] if isinstance(lines, tuple) else lines

            for d in (report or {}).get("declarations", ()):
                for g in d["goals"]:
                    if g["name"] and now(self.stated[int(g["name"][2:])]):
                        g["stated_lines"] = now(self.stated[int(g["name"][2:])])
                    for entry in g.get("context") or ():
                        if now(self.types.get(entry["name"])):
                            entry["type_lines"] = now(self.types[entry["name"]])
            return report

    def filled(goal, lines, line=None, its_lines=None):
        """The rows of a text whose one hole shows this goal, with these lines for its stated type, and, if 'line' is given, a variable x of
        that type, with those lines for it; and the texts that antt was asked."""
        context = (("x", line),) if line else ()
        farm = Filled([goal], [lines], context, {"x": its_lines})
        return goals(farm, "p", "p/F.antt", "f : T\nf =\n      a\n"), farm.texts

    rows, pasted = [], []
    for goal, lines in (
        ("Good → Good → Good", ["Good →", "  Good → Good"]),
        ("Good → BAD.x", ["Good →", "  BAD.x"]),
        ("Good → … → Good", ["Good →", "  … → Good"]),
        ("Good → Good", ["Good → Good"]),
        ("Good → Good", None),
    ):
        made, texts = filled(goal, lines)
        rows += made
        pasted += [t for t in texts if "let hh : Good →\n" in t and "{!" in t]
    expect(
        f"a goal's stated type in lines is a print of its own, beside the goal on one line; a list of one line is none: {verdicts(rows)}",
        [
            (r["text"], r["verdict"], r["kind"], r["on_one_line"], r["tool"])
            for r in rows
            if r["what"] == "stated-lines"
        ]
        == [
            ("Good →\n        Good → Good", "read back", None, "read back", VERSION),
            ("Good →\n        BAD.x", "refused", "Scope", "not read back", VERSION),
            ("Good →\n        … → Good", "marked", "…", "not read back", VERSION),
        ]
        and len(rows) == 5 + 3,
    )
    expect(
        "it is pasted as antt check prints it, six columns in, its lines set further in than the place, in a probe of its own",
        len(pasted) == 2
        and all(
            re.search(
                r"\n      \{! let hh : Good →\n {14}(Good → Good|BAD\.x) = \?q in hh !\}\n",
                t,
            )
            for t in pasted
        ),
    )
    expect(
        "a normal form, a value and a face's value in lines are read as antt check prints them",
        unfolded_lines({"unfolded_lines": ["A →", "  B"]}) == "A →\n        B"
        and unfolded_lines({"unfolded_lines": ["A"]}) is None
        and value_of({"value": {"glued": "f x"}, "value_lines": ["f", "  x"]})
        == "f\n      x"
        and value_of({"value": {"glued": "f x"}}) == "f x"
        and type_lines({"value": {"glued": "v"}, "type_lines": ["A →", "  B"]})
        == "A →\n        B"
        and boundary_of(
            {
                "boundary": [
                    {"face": "φ", "term": {"glued": "f x"}, "lines": ["f", "  x"]},
                    {"face": "ψ", "term": {"glued": "y"}},
                ]
            }
        )
        == "φ ↦ f\n        x | ψ ↦ y",
    )

    class Unfolded(Filled):
        """Each hole shows a normal form, values and a face in lines. Of a pair, the second is shown when the hole is made again."""

        def __init__(self, normal, lines, value):
            context = (("x", "Good", "V"), ("p", "PRETYPE", "V"))
            super().__init__(["FACES"], [None], ())
            self.context, self.shows = context, (normal, lines, value)
            self.right = {"FACES", "Good", "PRETYPE", "Good → Good"}

        def report(self, text, holes=True):
            report = super().report(text, holes)
            normal, lines, value = self.shows
            for d in (report or {}).get("declarations", ()):
                for g in d["goals"]:
                    if g["name"]:
                        self.shows = (normal, lines[-1:], value[-1:])
                        g["goal"]["normal"], g["unfolded_lines"] = normal, lines[0]
                        g["boundary"][0]["lines"] = ["Fine", "  End"]
                        for entry in g["context"]:
                            entry["value_lines"] = value[0]
            return report

    def unfolded(normal, lines, value=None):
        farm = Unfolded(normal, lines, value or (["Fine", "  End"],))
        return goals(farm, "p", "p/F.antt", "f : T\nf =\n      a\n"), farm.texts

    def in_lines_row(rows):
        return [
            (r["text"], r["verdict"], r["on_one_line"])
            for r in rows
            if r["what"] == "unfolded-lines"
        ]

    made, texts = unfolded("Good → Good", (["Good →", "  BAD.x"],))
    expect(
        f"a normal form in lines is a print of its own, held beside the normal form on one line: {verdicts(made)}",
        in_lines_row(made) == [("Good →\n        BAD.x", "refused", "read back")]
        and "stated-lines 0, context-lines 0, unfolded-lines 1\n" in summary(made)
        and "  of these, unfolded-lines (a goal's normal form over lines): checks 1,"
        in summary(made)
        and in_lines_row(unfolded("BAD.y", (["Good →", "  Good"],))[0])
        == [("Good →\n        Good", "read back", "not read back")],
    )
    expect(
        "a value and a face's value are pasted in their lines, set further in than the place",
        [r["text"] for r in made if r["what"] in ("value", "boundary")]
        == ["Fine\n      End", "Fine\n      End", "φ ↦ Fine\n        End"]
        and any(re.search(r"i· = 1 ↦ Fine\n {12}End \]", t) for t in texts)
        and any(re.search(r"\(PRETYPE\) = Fine\n {12}End in", t) for t in texts)
        and any(re.search(r"\[ φ ↦ Fine\n {14}End \]", t) for t in texts),
    )
    made, _ = unfolded(
        "Good → Good",
        (["Good ?3 →", "  Good"], ["Good →", "  Good"]),
        (["Fine ?3", "  End"], ["Fine", "  Now"]),
    )
    expect(
        f"a hole that is made again by itself shows its lines anew: {verdicts(made)}",
        in_lines_row(made) == [("Good →\n        Good", "read back", "read back")]
        and [r["text"] for r in made if r["what"] == "value"]
        == 2 * ["Fine\n      Now"],
    )
    expect(
        "the summary counts the stated types in lines apart",
        "  of these, stated-lines (a goal as stated, over lines under its computed form): checks 2, read back 1, refused 1 (for a name 1; by kind: Scope 1); marked 1 (… 1)"
        in summary(rows),
    )
    rows, pasted = [], []
    for line, lines in (
        ("V → V → V", ["V →", "  V → V"]),
        ("V → BAD.x", ["V →", "  BAD.x"]),
        ("V → y@1", ["V →", "  y@1"]),
        ("V → V", ["V → V"]),
        ("V → V", None),
    ):
        made, texts = filled("Good", None, line, lines)
        rows += made
        pasted += [t for t in texts if "let c·0 : V →\n" in t and "{!" in t]
    expect(
        f"so is the type of a context's line in lines, beside the line's type on one line; a list of one line is none: {verdicts(rows)}",
        [
            (r["text"], r["entry"], r["name"], r["verdict"], r["kind"], r["on_one_line"])
            for r in rows
            if r["what"] == "context-lines"
        ]
        == [
            ("V →\n      V → V", 0, "x", "read back", None, "read back"),
            ("V →\n      BAD.x", 0, "x", "refused", "Scope", "not read back"),
            ("V →\n      y@1", 0, "x", "marked", "x@N", "not read back"),
        ]
        and len(rows) == 5 * 2 + 3,
    )  # fmt: skip
    expect(
        "it is pasted four columns in, and held to its variable, in a probe of its own",
        len(pasted) == 2
        and all(
            re.search(
                r"\n      \{! let c·0 : V →\n {12}(V → V|BAD\.x) = x in \?q !\}\n", t
            )
            for t in pasted
        ),
    )
    expect(
        "the summary counts the lines' types in lines apart",
        "  of these, context-lines (a context line's type over lines): checks 2, read back 1, refused 1 (for a name 1; by kind: Scope 1); marked 1 (x@N 1)"
        in summary(rows),
    )
    # The control: what is judged is the lines, and not the text on one line beside them.
    right = ["Good →", "  Good → Good"], ["V →", "  V → V"]
    sound, _ = filled("Good → Good → Good", right[0], "V → V → V", right[1])
    expect(
        f"a goal and a line whose lines have the words of the one line all read back: {verdicts(sound)}",
        [r["what"] for r in sound if r["verdict"] == "read back"]
        == ["goal", "stated-lines", "context", "context-lines"]
        and "(the line breaks' fault): stated-lines 0, context-lines 0, unfolded-lines 0\n"
        in summary(sound),
    )
    for what, spoiled, counted in (
        ("stated-lines", (["Good →", "  → Good"], right[1]), (1, 0)),
        ("context-lines", (right[0], ["V →", "  V →"]), (0, 1)),
    ):
        made, texts = filled("Good → Good → Good", spoiled[0], "V → V → V", spoiled[1])
        heard = [t for t in texts if " →\n" in t and ("→ → Good" in squeezed(t) or "V → V → =" in squeezed(t))]  # fmt: skip
        expect(
            f"a list with a word dropped from one line is refused at both hearings, and nothing else is, {what}: {verdicts(made)}",
            [
                (r["what"], r["verdict"], r["kind"], r["whose"], r["at"], r["on_one_line"])
                for r in made
                if r["verdict"] != "read back"
            ]
            == [(what, "refused", "TypeMismatch", "the print's", "held", "read back")]
            and len(made) == 4
            and ["{!" in t for t in heard] == [True, False],
        )  # fmt: skip
        expect(
            "the summary counts it as the line breaks' fault",
            "(the line breaks' fault): stated-lines %d, context-lines %d, unfolded-lines 0\n"
            % counted
            in summary(made),
        )
        expect(
            "and compare tells it as lost",
            f"LOST: read back then, not read back now: 1\n  goals p/F.antt:3:7 f {what}"
            in compare(sound, made),
        )
    made, _ = filled("FACES Good → Good", ["FACES Good →", "  Good"], "V → V", ["V →", "  V"])  # fmt: skip
    expect(
        "a row of a text in lines says whether the goal has faces",
        [r["faces"] for r in made if r["what"] in IN_LINES] == [True, True],
    )
    one_hole = "f : T\nf =\n      a\n"
    # Two lines of a context, the second over three lines, and a stated type over three.
    two_lines = (("x", "V → V → V"), ("y", "W → W → W"))
    farm = Filled(
        ["Good → Good → Good"],
        [["Good →", "  Good →", "  Good"]],
        two_lines,
        {"x": ["V →", "  V → V"], "y": ["W →", "  W →", "  W"]},
    )
    made = goals(farm, "p", "p/F.antt", one_hole)
    expect(
        f"each line of a context that is printed over lines has its row, under its own number and name: {verdicts(made)}",
        [
            (r["what"], r["text"], r["entry"], r.get("name"), r["verdict"])
            for r in made
            if r["what"] in IN_LINES
        ]
        == [
            ("stated-lines", "Good →\n        Good →\n        Good", None, None, "read back"),
            ("context-lines", "V →\n      V → V", 0, "x", "read back"),
            ("context-lines", "W →\n      W →\n      W", 1, "y", "read back"),
        ],
    )  # fmt: skip
    expect(
        "every line after the first is set further in, and one probe holds the lines of the whole context",
        any(
            "{! let c·0 : V →\n" + 12 * " " + "V → V = x in let c·1 : W →\n"
            + 12 * " " + "W →\n" + 12 * " " + "W = y in ?q !}" in t
            for t in farm.texts
        )
        and any(
            "{! let hh : Good →\n" + 14 * " " + "Good →\n" + 14 * " " + "Good = ?q in hh !}" in t
            for t in farm.texts
        ),
    )  # fmt: skip
    farm = Filled(
        ["Good"], [None], two_lines, {"x": ["V →", "  V → V"], "y": ["W →", "  W →"]}
    )
    made = goals(farm, "p", "p/F.antt", one_hole)
    expect(
        f"a word dropped from the second line's list refuses that row, and the first line's reads back: {verdicts(made)}",
        [
            (r["name"], r["verdict"], r["kind"], r["at"], r["on_one_line"])
            for r in made
            if r["what"] == "context-lines"
        ]
        == [
            ("x", "read back", None, None, "read back"),
            ("y", "refused", "TypeMismatch", "held", "read back"),
        ]
        and "(the line breaks' fault): stated-lines 0, context-lines 1, unfolded-lines 0\n"
        in summary(made),
    )
    farm = Filled(
        ["Good"],
        [None],
        (("x", "V → BAD.x"), ("y", "W → W")),
        {"x": ["V →", "  BAD.x"], "y": ["W →", "  W"]},
    )
    made = goals(farm, "p", "p/F.antt", one_hole)
    expect(
        f"each line's row is told how its own one line stands: {verdicts(made)}",
        [
            (r["name"], r["verdict"], r["on_one_line"])
            for r in made
            if r["what"] == "context-lines"
        ]
        == [("x", "refused", "not read back"), ("y", "read back", "read back")],
    )
    # What a context can hold beside plain hypotheses.
    farm = Filled(
        ["Good"],
        [None],
        (("hid", "H → H → H"), ("_", "J → J → J"), ("x", "V → V → V")),
        {k: [f"{t} →", f"  {t} → {t}"] for k, t in (("hid", "H"), ("_", "J"), ("x", "V"))},
    )  # fmt: skip
    made = goals(farm, "p", "p/F.antt", one_hole)
    expect(
        f"a line that is not asked, since the text does not name its variable, has no row for its lines either: {verdicts(made)}",
        [(r["what"], r["entry"], r["name"]) for r in made if r["entry"] is not None]
        == [("context", 2, "x"), ("context-lines", 2, "x")],
    )

    class ValueTooLarge(Filled):
        """Every line of the context is a definition's, whose value is too large to write out: it has a note, and no value."""

        def report(self, text, holes=True):
            told = super().report(text, holes)
            for d in (told or {}).get("declarations", ()):
                for goal in d["goals"]:
                    for entry in goal.get("context") or ():
                        entry.update(
                            kind="def",
                            note="its value begins `F a …[not reached]`: writing it out takes more than 65536 steps",
                        )
            return told

    farm = ValueTooLarge(
        ["Good"], [None], (("x", "V → V → V"),), {"x": ["V →", "  V → V"]}
    )
    made = goals(farm, "p", "p/F.antt", one_hole)
    expect(
        f"a definition's line has its row in lines as a hypothesis's has, and its note keeps its own: {verdicts(made)}",
        [(r["what"], r["verdict"]) for r in made if r["entry"] == 0]
        == [
            ("context", "read back"),
            ("context-lines", "read back"),
            ("note", "not tried"),
        ],
    )
    farm = Filled(["Good → Good"], [["Good →", "  Good"]])
    farm.shapes = [["Good →", "    Good"]]
    made = goals(farm, "p", "p/F.antt", one_hole)
    expect(
        f"a goal that has a display by shape and its stated type in lines has a row and a probe for each: {verdicts(made)}",
        [(r["what"], r["text"], r["verdict"]) for r in made]
        == [
            ("goal", "Good → Good", "read back"),
            ("shape", "Good →\n        Good", "read back"),
            ("stated-lines", "Good →\n        Good", "read back"),
        ]
        and sum("let hh : Good →\n" in t for t in farm.texts) == 2,
    )
    # What the summary's line on the line breaks' fault counts, and what it does not.
    made, _ = filled("Good → BAD.x", ["Good →", "  BAD.x"], "V → BAD.y", ["V →", "  BAD.y"])  # fmt: skip
    expect(
        f"a text that is refused in lines and on one line is not counted as the line breaks' fault: {verdicts(made)}",
        [(r["verdict"], r["on_one_line"]) for r in made if r["what"] in IN_LINES]
        == [("refused", "not read back")] * 2
        and "(the line breaks' fault): stated-lines 0, context-lines 0, unfolded-lines 0\n"
        in summary(made),
    )
    made, _ = filled("Good → Good", ["Good →", "  AFAR"], "V → V", ["V →", "  AFAR"])
    expect(
        f"a refusal of the lines that is the harness's own is counted, where the one line has read back: {verdicts(made)}",
        [
            (r["verdict"], r["whose"], r["at"], r["on_one_line"])
            for r in made
            if r["what"] in IN_LINES
        ]
        == [("refused", "the harness's", "outside", "read back")] * 2
        and "(the line breaks' fault): stated-lines 1, context-lines 1, unfolded-lines 0\n"
        in summary(made),
    )
    made, _ = filled("AFAR → Good", ["AFAR →", "  Good"], "AFAR → V", ["AFAR →", "  V"])
    expect(
        f"it is not counted where the one line was not judged: {verdicts(made)}",
        [(r["verdict"], r["on_one_line"]) for r in made if r["what"] in IN_LINES]
        == [("refused", "not judged")] * 2
        and "(the line breaks' fault): stated-lines 0, context-lines 0, unfolded-lines 0\n"
        in summary(made),
    )
    made, texts = filled("LATER → Good", ["LATER →", "  Good"], "LATER → V", ["LATER →", "  V"])  # fmt: skip
    expect(
        f"the one line's standing is taken after the second hearing, which the lines get too: {verdicts(made)}",
        [(r["verdict"], r["on_one_line"]) for r in made if r["what"] in IN_LINES]
        == [("read back", "read back")] * 2
        and all(
            ["{!" in t for t in texts if words in t] == [True, False]
            for words in ("let hh : LATER →\n", "let c·0 : LATER →\n")
        ),
    )
    made, _ = filled("LATER → Good", ["LATER →", "  → Good"], "LATER → V", ["LATER →", "  → V"])  # fmt: skip
    expect(
        f"a refusal of the lines is counted also where the one line has read back only at the second hearing: {verdicts(made)}",
        [
            (r["verdict"], r["whose"], r["on_one_line"])
            for r in made
            if r["what"] in IN_LINES
        ]
        == [("refused", "the print's", "read back")] * 2
        and "(the line breaks' fault): stated-lines 1, context-lines 1, unfolded-lines 0\n"
        in summary(made),
    )
    # The places: the whole body, (a b), b, (c d), d. The whole body is made first, as the text's only hole.
    for beside, title in (
        (["?1 x →", "  Good"], "a hole by itself renews its stated type in lines"),
        (None, "a stated type in lines that a hole shows only by itself gets its row"),
    ):
        farm = Filled(
            ["Good", ("?1 x", "Plain → Plain"), "Good", "Good", "Good"],
            [None, (beside, ["Plain →", "  Plain"]), None, None, None],
        )
        made = goals(farm, "p", "p/F.antt", "f : T\nf = g (a b) (c d)\n")
        expect(
            f"{title}: {verdicts(made)}",
            [
                (r["text"], r["verdict"], r["alone"], r["on_one_line"])
                for r in made
                if r["what"] == "stated-lines"
            ]
            == [("Plain →\n        Plain", "read back", True, "read back")],
        )
    for beside, by_itself, want, title in (
        (["W", "  ?1"], ["W →", "  W"], ("W →\n      W", "read back", None), "a hole by itself renews a line's type in lines"),
        (None, ["W →", "  W"], ("W →\n      W", "read back", None), "a line's type in lines that a hole shows only by itself gets its row"),
        (["W", "  ?1"], None, (None, "not tried", "nothing is printed"), "a line that a hole by itself shows on one line has nothing in lines to paste"),
    ):  # fmt: skip
        farm = Filled(
            ["Good"] * 5,
            [None] * 5,
            (("x", ("W ?1", "W → W")),),
            {"x": (beside, by_itself)},
        )
        made = goals(farm, "p", "p/F.antt", "f : T\nf = g (a b) (c d)\n")
        expect(
            f"{title}: {verdicts(made)}",
            [
                (r["text"], r["verdict"], r["kind"], r["on_one_line"])
                for r in made
                if r["what"] == "context-lines" and r["alone"]
            ]
            == [(*want, "read back")]
            # (a row that was not tried is no refusal, though its one line has read back)
            and "(the line breaks' fault): stated-lines 0, context-lines 0, unfolded-lines 0\n"
            in summary(made),
        )
    for beside in (None, (["W", "  ?1"], ["U", "  ?2"])):
        farm = Filled(
            ["Good"] * 5,
            [None] * 5,
            (("x", ("W ?1", "W → W")), ("y", ("U ?2", "U → U"))),
            {
                "x": (beside and beside[0], ["W →", "  W"]),
                "y": (beside and beside[1], ["U →", "  U"]),
            },
        )
        made = goals(farm, "p", "p/F.antt", "f : T\nf = g (a b) (c d)\n")
        expect(
            f"of two lines that held a blank, each has by itself the lines of its own number and name: {verdicts(made)}",
            [
                (r["text"], r["entry"], r["name"], r["verdict"])
                for r in made
                if r["what"] == "context-lines" and r["alone"]
            ]
            == [
                ("W →\n      W", 0, "x", "read back"),
                ("U →\n      U", 1, "y", "read back"),
            ],
        )
    # (a b) and (c d) are made in one turn. The first shows its stated type in lines, the second a display by shape.
    farm = Filled(
        ["Good", "Plain → Plain", "Good", "Good → Good", "Good"],
        [None, ["Plain →", "  Plain"], None, None, None],
    )
    farm.shapes[3] = ["Good →", "    Good"]
    made = goals(farm, "p", "p/F.antt", "f : T\nf = g (a b) (c d)\n")
    asked = [
        [words for words in ("Plain →\n", "Good →\n") if "let hh : " + words in t]
        for t in farm.texts
    ]
    expect(
        f"a text in lines is asked when every other print of the turn's holes has its verdict, and beside none of them: {asked}",
        [held for held in asked if held] == [["Good →\n"], ["Plain →\n"]]
        and all(r["verdict"] == "read back" for r in made),
    )
    farm = Filled(
        ["Good"] * 5,
        [None] * 5,
        ((("x", "y"), ("W ?1", "W → W")),),
        {"y": ["W →", "  W"]},
    )
    made = goals(farm, "p", "p/F.antt", "f : T\nf = g (a b) (c d)\n")
    expect(
        f"a line that a hole by itself shows under another name gets no row for that name's lines: {verdicts(made)}",
        [(r["what"], r["name"], r["text"]) for r in made if r["alone"]]
        == [("context", "x", None)],
    )
    farm = Filled(
        ["Good", "HAZY", "Good", "Good", "Good"],
        [None, (None, ["HAZY →", "  Late"]), None, None, None],
    )
    made = goals(farm, "p", "p/F.antt", "f : T\nf = g (a b) (c d)\n")
    expect(
        "a hole that is made again for a boundary alone gets no row for a text in lines that it shows then",
        [r["what"] for r in made if r["alone"]] == ["boundary"]
        and not any(r["what"] in IN_LINES for r in made),
    )
    in_lines = sound

    class Counts(StandIn):
        """'holes': how many holes ?pbN each text that it was asked about held."""

        def __init__(self, goals, alone):
            super().__init__(goals)
            self.options.alone, self.holes = alone, []

        def report(self, text, holes=True):
            self.holes.append(len(re.findall(r"\?pb[0-9]+", text)))
            return super().report(text, holes)

    two_definitions = "f : T\nf = g (a b) (c d)\n\nk : T\nk = a\n"
    for alone in (False, True):
        farm = Counts(
            ["Good", ("?1 x", "Plain"), "Good", "Good", "Good", "Good"], alone
        )
        made = goals(farm, "p", "p/F.antt", two_definitions)
        expect(
            f"with --alone no text holds two holes, and without it one does: {alone}, {farm.holes}",
            (max(farm.holes) == 1) == alone,
        )
        expect(
            f"the rows of a run with --alone say so: {alone}",
            {r.get("only_hole", False) for r in made} == {alone},
        )
        expect(
            f"a hole that is made alone shows at once what it shows by itself: {alone}, {verdicts(made)}",
            ("Plain", "read back") in [(r["text"], r["verdict"]) for r in made]
            and not any(r["text"] == "?1 x" for r in made),
        )
        expect(
            f"the summary tells a run with --alone: {alone}",
            ("each hole was made as its file's only hole (--alone)" in summary(made))
            == alone,
        )

    class Heard(Counts):
        """'heard': how many texts held the print ?1 x with no hole left."""

        heard = 0

        def report(self, text, holes=True):
            self.heard += not holes and "?1 x" in text
            return super().report(text, holes)

    farm = Heard(["Good", "?1 x", "Good", "Good", "Good", "Good"], True)
    farm.context = (("x", "Good"),)
    made = goals(farm, "p", "p/F.antt", two_definitions)
    expect(
        f"a blank that stays with --alone is pasted at once, heard a second time, and no hole is made again: {verdicts(made)}, {farm.holes}",
        ("?1 x", "read back") in [(r["text"], r["verdict"]) for r in made]
        and farm.heard == 1
        and farm.holes.count(1) == 6
        and not any(r["alone"] for r in made),
    )
    expect(
        "with --alone a context is asked once for a definition, and every kind of row says so",
        sum(r["what"] == "context" for r in made) == 2
        and all(r.get("only_hole") is True for r in made),
    )
    expect(
        "the summary of a run with --alone counts the prints that hold a blank",
        "  prints that hold a blank (?N): checks 1, read back 1" in summary(made)
        and "asked again with the hole by itself" not in summary(made),
    )
    plain = goals(Counts(["Good"] * 6, False), "p", "p/F.antt", two_definitions)
    expect(
        "without --alone a row has no field 'only_hole'",
        not any("only_hole" in r for r in plain),
    )
    for then, now, warns in (
        (plain, made, True),
        (plain, plain, False),
        (made, made, False),
    ):
        expect(
            f"compare warns if one run was made with --alone and the other without it: {warns}",
            ("ONE RUN WAS MADE WITH --alone" in compare(then, now)) == warns,
        )

    # The holes of a list, each alone, under two programs in turn.
    class Named(Counts):
        """'calls': which stand-in was asked, and about which bare hole (None: about a probe, or a text without a hole)."""

        def __init__(self, name, calls, goals):
            super().__init__(goals, True)
            self.name, self.calls = name, calls
            self.took = 1.5 if name == "one" else 2.0

        def report(self, text, holes=True):
            bare = re.findall(r"\?pb([0-9]+)", text)
            self.calls.append((self.name, int(bare[0]) if bare else None))
            told = super().report(text, holes)
            if told:
                # (as a real report has them; another declaration's are not the hole's)
                told["declarations"].insert(
                    0,
                    {
                        "name": "m.other",
                        "status": "admitted",
                        "errors": [],
                        "steps": {"elaboration": 1000, "kernel": 1},
                    },
                )
                told["declarations"][1]["steps"] = {
                    "elaboration": 7 if self.name == "one" else 9,
                    "kernel": 100,
                }
            return told

    every = goals(Counts(["Good"] * 6, True), "p", "p/F.antt", two_definitions)
    spans = sorted({tuple(r["span"]) for r in every})
    expect(
        f"a goal's rows say where the hole stands in the tree's own text: {spans}",
        [two_definitions[lo:hi] for lo, hi in spans]
        == ["g (a b) (c d)", "(a b)", "b", "(c d)", "d", "a"],
    )
    with_an_implicit = "f : {A : T} → T\nf = g (a b)\n"
    expect(
        "also where the maker has named a clause's implicit arguments, which moves the text that it works on",
        sorted(
            {
                with_an_implicit[slice(*r["span"])]
                for r in goals(
                    Counts(["Good"] * 3, True), "p", "p/F.antt", with_an_implicit
                )
            }
        )
        == ["(a b)", "b", "g (a b)"],
    )
    calls = []
    listed = {spans[1]: "f", spans[2]: "f", spans[4]: "f"}
    one, other = listed_goals(
        [Named("one", calls, ["Good"] * 6), Named("other", calls, ["Good", "Löng", "Good", "Good", "Good", "Good"])],
        "p", "p/F.antt", two_definitions, listed,
    )  # fmt: skip
    expect(
        f"only the listed holes are made, under both programs: {calls}",
        {tuple(r["span"]) for r in one}
        == set(listed)
        == {tuple(r["span"]) for r in other},
    )
    bare = [k for k, (_, n) in enumerate(calls) if n is not None]
    expect(
        f"both programs are asked about a hole one right after the other, before either is asked about what it showed: {calls}",
        [calls[k][1] for k in bare] == [1, 1, 2, 2, 4, 4]
        and [bare[k + 1] - bare[k] for k in (0, 2, 4)] == [1, 1, 1],
    )
    expect(
        f"and they go first by turns: {calls}",
        [calls[k][0] for k in bare]
        in (
            ["one", "other", "other", "one", "one", "other"],
            ["other", "one", "one", "other", "other", "one"],
        ),
    )
    expect(
        "a row of a hole that is made alone has what antt took for the hole and the steps of elaborating its definition, and no other's",
        {(r["seconds"], r["steps"]) for r in one} == {(1.5, 7)}
        and {(r["seconds"], r["steps"]) for r in other} == {(2.0, 9)},
    )
    expect(
        "every row has its print's bytes, not its characters",
        all(r["bytes"] == len(r["text"].encode("utf8")) for r in one + other)
        and 5 in {r["bytes"] for r in other},
    )
    expect(
        "beside other holes a row has no seconds",
        not any("seconds" in r for r in plain),
    )
    expect(
        "a row without a print has no bytes",
        row("goals", "p", "f", "d", Token("", 0, 0, 0, 0, True), "goal", None)["bytes"]
        is None,
    )
    again = dict(one[0])
    shows(again, "ab")
    expect("a row that is given another print is given its bytes", again["bytes"] == 2)
    told = compare(one, other)
    expect(
        f"compare tells the steps and the seconds of two runs that made each hole alone: {told}",
        "3 holes: sum 21 then, 27 now; more now in 3, fewer in 0" in told
        and "3 holes (0 left out: a run shows nothing for them): median 1.50 then, 2.00 now; a hole takes +0.5000 s against then (standard error 0.0000 s)"
        in told,
    )
    uneven = [
        dict(r, seconds=r["seconds"] + (3 if tuple(r["span"]) == spans[4] else 0))
        for r in other
    ]
    expect(
        "the mean and its standard error",
        "a hole takes +1.5000 s against then (standard error 1.0000 s)"
        in compare(one, uneven),
    )
    long_then = [
        dict(r, bytes=6000) if tuple(r["span"]) == spans[1] else r for r in one
    ]
    long_now = [
        dict(r, bytes=50)
        if tuple(r["span"]) == spans[1]
        else dict(r, bytes=9000)
        if tuple(r["span"]) == spans[2]
        else r
        for r in other
    ]
    expect(
        f"compare tells how many prints are long, and which way they went: {compare(long_then, long_now)}",
        "  goal: 3 rows with a print in both runs (0 have one then alone, 0 now alone); over 4096 bytes: 1 then, 1 now; of those: 1 shorter, 1 longer, 0 the same; "
        "median 3002 then, 4525 now" in compare(long_then, long_now),
    )
    calls = []
    gave_up = listed_goals(
        [Named("one", calls, ["Good"] * 6), Named("other", calls, ["Good", "(crashes)", "Good", "Good", "Good", "Good"])],
        "p", "p/F.antt", two_definitions, listed,
    )  # fmt: skip
    told = compare(*gave_up)
    expect(
        f"a hole that one program gives up counts neither as shorter nor as quicker: {told}",
        "goal: 2 rows with a print in both runs (1 have one then alone, 0 now alone)"
        in told
        and "2 holes (1 left out: a run shows nothing for them)" in told,
    )
    expect(
        "the two programs stay in step past it",
        [n for _, n in calls if n is not None] == [1, 1, 2, 2, 4, 4],
    )
    expect(
        "of one hole alone compare tells no steps and no seconds",
        "SECONDS" not in compare(one[:1], other[:1])
        and "BYTES" in compare(one[:1], other[:1]),
    )
    expect(
        "rows of an older version have no bytes, and compare says nothing of them",
        "BYTES"
        not in compare(
            [{k: v for k, v in r.items() if k != "bytes"} for r in one], other
        ),
    )
    for name, wrong_list in (
        ("a span that is no place's", {(1, 2): "f"}),
        ("a place of another definition", {spans[1]: "k"}),
    ):
        try:
            listed_goals(
                [Named("one", [], ["Good"] * 6)],
                "p",
                "p/F.antt",
                two_definitions,
                {**listed, **wrong_list},
            )
            expect(f"a list that was made for another text is refused: {name}", False)
        except AssertionError as e:
            expect(
                f"a list that was made for another text is refused, and it is said how many holes do not fit: {name}: {e}",
                str(e).startswith("1 of the list's"),
            )

    class TooLarge(StandIn):
        """The first line of every context is too large to write out."""

        def report(self, text, holes=True):
            told = super().report(text, holes)
            for d in told["declarations"]:
                for goal in d.get("goals") or []:
                    for entry in (goal.get("context") or [])[:1]:
                        entry.update(
                            type=None,
                            note="its type begins `F a …[not reached]`: writing it out takes more than 65536 steps",
                        )
            return told

    farm = TooLarge(["Good"])
    farm.context = (("x", "Good"), ("y", "Good"))
    made = goals(farm, "p", "p/F.antt", "f : T\nf = a\n")
    expect(
        f"a line that is too large to write out has a row for its note, which is not pasted: {verdicts(made)}",
        [
            (r["what"], r["entry"], r["verdict"], r["text"][:15])
            for r in made
            if r["what"] == "note"
        ]
        == [("note", 0, "not tried", "its type begins")],
    )

    class TooLargeWithABlank(Counts):
        """The first line of every context is too large to write out, and what its note quotes holds a blank."""

        def report(self, text, holes=True):
            told = super().report(text, holes)
            for d in told["declarations"]:
                for goal in d.get("goals") or []:
                    for entry in (goal.get("context") or [])[:1]:
                        entry.update(
                            type=None,
                            note="its type begins `F ?3 a …[not reached]`: writing it out takes more than 65536 steps",
                        )
            return told

    farm = TooLargeWithABlank(["Good"] * 6, False)
    farm.context = (("x", "Good"),)
    made = goals(farm, "p", "p/F.antt", two_definitions)
    untroubled = Counts(["Good"] * 6, False)
    untroubled.context = (("x", "Good"),)
    goals(untroubled, "p", "p/F.antt", two_definitions)
    expect(
        f"a blank in what a note quotes makes no hole again, and the note keeps its text: {farm.holes}, {untroubled.holes}",
        farm.holes.count(0) <= untroubled.holes.count(0)
        and [h for h in farm.holes if h] == [h for h in untroubled.holes if h]
        and all(
            r["text"].startswith("its type begins")
            and not r["alone"]
            and r["blanks"] == 0
            for r in made
            if r["what"] == "note"
        )
        and any(r["what"] == "note" for r in made),
    )
    expect(
        "which notes say that a line is not written out",
        [
            bool(NOT_WRITTEN_OUT.search(note))
            for note in (
                "its type begins `F",
                "its value begins `F",
                "its type is not shown: writing it out takes",
                "its value is not shown: writing",
                "not in scope; its type begins `F",
                "not in scope",
            )
        ]
        == [True, True, True, True, True, False],
    )

    # A whole run over a small tree, with a script that stands in for antt: first every hole, then two listed ones under two programs.
    script = f"""#!/usr/bin/env python3
import json, os, sys, time
sys.dont_write_bytecode = True  # importing paste_back must not alter the source tree
sys.path.insert(0, {os.path.dirname(os.path.abspath(__file__))!r})
import paste_back
name, args = os.path.basename(sys.argv[0]), sys.argv[1:]
if args[0] == "check":
    open(os.path.join(os.environ["ANTT_CACHE_DIR"], "filled-by-" + name), "w").close()
elif os.path.exists(sys.argv[0] + ".silent") or "filled-by-" + name not in os.listdir(os.environ["ANTT_CACHE_DIR"]):
    sys.exit(101)
else:
    time.sleep(0.05)
    with open([a for a in args[1:] if not a.startswith("--")][0], encoding="utf8") as f:
        print(json.dumps(paste_back.StandIn(["Good of " + name] * 6).report(f.read(), "--allow-holes" in args)))
"""
    with tempfile.TemporaryDirectory() as top:
        os.makedirs(os.path.join(top, "tree", "proj"))
        with open(
            os.path.join(top, "tree", "proj", "antt-project.json"), "w", encoding="utf8"
        ) as f:
            json.dump({"name": "m", "src": "."}, f)
        with open(
            os.path.join(top, "tree", "proj", "F.antt"), "w", encoding="utf8"
        ) as f:
            f.write(two_definitions)
        for name in ("one", "other"):
            with open(os.path.join(top, name), "w", encoding="utf8") as f:
                f.write(script)
            os.chmod(os.path.join(top, name), 0o755)
        out = os.path.join(top, "out")
        call = ["--antt", os.path.join(top, "one"), "--tree", os.path.join(top, "tree"), "--project", "proj", "--out", out, "--jobs", "2"]  # fmt: skip
        with contextlib.redirect_stdout(io.StringIO()):
            status = main([*call, "--alone", "goals"])
        first_run = read_rows(os.path.join(out, "rows.jsonl"))
        expect(
            f"a whole run with a script for antt ends well: {status}, {verdicts(first_run)}",
            status == 0 and len({tuple(r["span"]) for r in first_run}) == 6,
        )
        with open(os.path.join(top, "list.jsonl"), "w", encoding="utf8") as f:
            for r in first_run:
                if two_definitions[slice(*r["span"])] in ("(a b)", "d"):
                    f.write(json.dumps(r) + "\n")
        pair = [
            *call,
            "--places",
            os.path.join(top, "list.jsonl"),
            "--beside",
            os.path.join(top, "other"),
            "goals",
        ]
        with contextlib.redirect_stdout(io.StringIO()):
            status = main(pair)
        mine, theirs = (
            read_rows(os.path.join(out, *below, "rows.jsonl"))
            for below in ((), ("beside",))
        )
        expect(
            f"a run of listed holes under two programs: each program's rows lie in its own file: {status}",
            status == 0
            and [{r["text"] for r in rows} for rows in (mine, theirs)]
            == [{"Good of one"}, {"Good of other"}],
        )
        expect(
            "and they are of the listed holes alone",
            [
                sorted({two_definitions[slice(*r["span"])] for r in rows})
                for rows in (mine, theirs)
            ]
            == [["(a b)", "d"]] * 2,
        )
        expect(
            f"what such a run leaves: {sorted(os.listdir(out))}",
            (sorted(os.listdir(out)), sorted(os.listdir(os.path.join(out, "beside"))))
            == (["beside", "rows.jsonl", "summary.txt"], ["rows.jsonl", "summary.txt"]),
        )
        # (a file says so, not the environment: a fork server's workers keep the environment that the server started with)
        open(os.path.join(top, "other.silent"), "w").close()
        with contextlib.redirect_stdout(io.StringIO()):
            status = main(pair)
        os.remove(os.path.join(top, "other.silent"))
        expect(
            f"the second program's silence is told by the exit status: {status}",
            status == 3,
        )
        open(os.path.join(top, "one.silent"), "w").close()
        with contextlib.redirect_stdout(io.StringIO()):
            status = main(pair)
        os.remove(os.path.join(top, "one.silent"))
        expect(f"and so is the first's: {status}", status == 3)
        with contextlib.redirect_stdout(io.StringIO()):
            main([*call, "--alone", "goals"])
        expect(
            "a run of one program leaves nothing of an earlier pair",
            sorted(os.listdir(out)) == ["rows.jsonl", "summary.txt"],
        )
        # (more holes than go in a lot)
        whole_list = os.path.join(top, "whole.jsonl")
        shutil.copyfile(os.path.join(out, "rows.jsonl"), whole_list)
        global HOLES_IN_A_LOT
        lot, HOLES_IN_A_LOT = HOLES_IN_A_LOT, 2
        with contextlib.redirect_stdout(io.StringIO()):
            status = main([*call, "--places", whole_list, "goals"])
        HOLES_IN_A_LOT = lot
        in_lots = read_rows(os.path.join(out, "rows.jsonl"))
        expect(
            f"a file's listed holes are all made, however many lots they go in, each as the file's only hole: {status}",
            status == 0
            and sorted(tuple(r["span"]) for r in in_lots)
            == sorted(tuple(r["span"]) for r in first_run)
            and all(r["only_hole"] and 0.05 <= r["seconds"] < 5 for r in in_lots),
        )
        with open(
            os.path.join(top, "tree", "proj", "F.antt"), "w", encoding="utf8"
        ) as f:
            f.write("-- a line more\n" + two_definitions)
        with contextlib.redirect_stdout(io.StringIO()):
            status = main([*call, "--places", whole_list, "goals"])
        expect(
            f"a list that was made for another text: the run is not whole: {status}",
            status == 3,
        )

        def refused(arguments):
            try:
                with contextlib.redirect_stderr(io.StringIO()) as said:
                    main(arguments)
            except SystemExit as e:
                return e.code, said.getvalue()
            return None, ""

        with open(os.path.join(top, "strange.jsonl"), "w", encoding="utf8") as f:
            f.write(json.dumps({**first_run[0], "file": "proj/Gone.antt"}) + "\n")
        for what, arguments, words in (
            (
                "a list of a file that the projects do not have",
                [*call, "--places", os.path.join(top, "strange.jsonl"), "goals"],
                "proj/Gone.antt",
            ),
            (
                "a list that is not there",
                [*call, "--places", os.path.join(top, "none.jsonl"), "goals"],
                "cannot be read as rows",
            ),
            (
                "--places with another maker",
                [*call, "--places", whole_list, "signatures"],
                "works only with the maker goals",
            ),
            (
                "--beside without --places",
                [*call, "--beside", os.path.join(top, "other"), "goals"],
                "--beside needs --places",
            ),
            (
                "--beside with no program",
                [
                    *call,
                    "--places",
                    whole_list,
                    "--beside",
                    os.path.join(top, "nobody"),
                    "goals",
                ],
                "is no program that can be run",
            ),
        ):
            expect(
                f"called incorrectly: {what}: {refused(arguments)}",
                refused(arguments)[0] == 2 and words in refused(arguments)[1],
            )

    class BothForms(StandIn):
        """Every hole shows a computed form and a normal form. 'texts': what it was asked."""

        def __init__(self, goals):
            super().__init__(goals)
            self.texts = []

        def report(self, text, holes=True):
            self.texts.append(text)
            report = super().report(text, holes)
            for d in (report or {}).get("declarations", ()):
                for g in d["goals"]:
                    if g["name"]:
                        g["computed"], g["goal"]["normal"] = "Good Good", "BAD.x"
            return report

    farm = BothForms(["FACES Good", "Good", "Good"])
    made = goals(farm, "p", "p/F.antt", "f : T\nf =\n      a\n")
    expect(
        f"a goal with both second forms has a row, a probe and a verdict for each: {verdicts(made)}",
        [
            (r["what"], r["text"], r["verdict"], r["kind"])
            for r in made
            if r["what"] in SECOND_FORMS
        ]
        == [
            ("computed", "Good Good", "read back", None),
            ("unfolded", "BAD.x", "refused", "Scope"),
        ]
        and not any("Good Good" in t and "BAD.x" in t for t in farm.texts),
    )
    expect(
        "a second form's row says whether the goal has faces",
        [r["faces"] for r in made if r["what"] in SECOND_FORMS] == [True, True],
    )

    class Computes(StandIn):
        """Hole N also shows the N-th of 'forms', if that is not None, as the second form 'what'. Of a pair, the first is shown
        beside other holes and the second by a hole that is the text's only one. 'texts': what it was asked."""

        def __init__(self, goals, forms, what):
            super().__init__(goals)
            self.forms, self.what, self.texts = forms, what, []

        def report(self, text, holes=True):
            self.texts.append(text)
            report = super().report(text, holes)
            only_one = len(re.findall(r"\?pb[0-9]+", text)) == 1
            for d in (report or {}).get("declarations", ()):
                for g in d["goals"]:
                    form = g["name"] and self.forms[int(g["name"][2:])]
                    if isinstance(form, tuple):
                        form = form[only_one]
                    if form and self.what == "computed":
                        g["computed"] = form
                    elif form:
                        g["goal"]["normal"] = form
            return report

    # The places: the whole body, (a b), b, (c d), d. The second is made again for its boundary alone, and shows a computed form only then.
    farm = Computes(
        ["Good", "HAZY", "Good", "Good", "Good"],
        [None, (None, "Good Late"), None, None, None],
        "computed",
    )
    made = goals(farm, "p", "p/F.antt", "f : T\nf = g (a b) (c d)\n")
    expect(
        "a hole that is made again for a boundary alone gets no row of another kind for what it shows then",
        [(r["what"], r["text"], r["verdict"]) for r in made if r["alone"]]
        == [("boundary", "φ ↦ Clear", "read back")],
    )

    for what, title in (
        ("computed", "computed (a goal computed only where something fires)"),
        ("unfolded", "unfolded (a goal's normal form)"),
    ):
        rows, pasted = [], []
        for form in ("Good  Good", "BAD.x", "Good …", None):
            farm = Computes(["Good", "Good", "Good"], [form, None, None], what)
            rows += goals(farm, "p", "p/F.antt", "f : T\nf =\n      a\n")
            pasted += [t for t in farm.texts if "{!" in t]
        expect(
            f"a goal's {what} form is a print of its own: {verdicts(rows)}",
            [
                (r["what"], r["text"], r["verdict"], r["kind"], r["tool"])
                for r in rows
                if r["what"] in SECOND_FORMS
            ]
            == [
                (what, "Good Good", "read back", None, VERSION),
                (what, "BAD.x", "refused", "Scope", VERSION),
                (what, "Good …", "marked", "…", VERSION),
            ]
            and [r["verdict"] for r in rows if r["what"] == "goal"]
            == ["read back"] * 4,
        )
        expect(
            "it has a probe of its own",
            any("{! let hh : Good Good = ?q in hh !}" in t for t in pasted)
            and any("{! let hh : BAD.x = ?q in hh !}" in t for t in pasted)
            and not any("Good Good" in t and "let hh : Good =" in t for t in pasted),
        )
        expect(
            f"the summary counts the {what} forms apart",
            f"  of these, {title}: checks 2, read back 1, refused 1 (for a name 1; by kind: Scope 1); marked 1 (… 1)"
            in summary(rows),
        )
        for beside, case in (
            ("Good ?1", f"a hole by itself renews its {what} form"),
            (None, f"a {what} form that a hole shows only by itself gets its row"),
        ):
            farm = Computes(
                ["Good", ("?1 x", "Plain"), "Good", "Good", "Good"],
                [None, (beside, "Plain Good"), None, None, None],
                what,
            )
            made = goals(farm, "p", "p/F.antt", "f : T\nf = g (a b) (c d)\n")
            expect(
                f"{case}: {verdicts(made)}",
                [
                    (r["what"], r["text"], r["verdict"], r["alone"])
                    for r in made
                    if r["what"] in SECOND_FORMS
                ]
                == [(what, "Plain Good", "read back", True)],
            )

    class Unfolding(StandIn):
        """Its text has a second definition, k, which unfolds f: while f has a hole, k is not judged."""

        def report(self, text, holes=True):
            k_begins = max(text.find("\nk : "), text.find("\n«k» : "))
            report = super().report(text, holes)
            f, first = report["declarations"][0], len(text[:k_begins].encode("utf8"))
            k = dict(f, name="m.k", goals=[], errors=[])
            if "?" in text[:k_begins]:
                unadmitted = {
                    "kind": "DependsOnUnadmitted",
                    "message": "",
                    "span": None,
                }
                k.update(status="skipped", errors=[unadmitted])
            else:
                k["goals"] = [g for g in f["goals"] if g["span"]["bytes"][0] >= first]
            f["goals"] = [g for g in f["goals"] if g["span"]["bytes"][0] < first]
            report["declarations"].append(k)
            return report

    # The places: 0 the whole body of f, 1 (a b), 2 b, 3 (c d), 4 d, and 5 to 9 likewise in k.
    rows = goals(
        Unfolding([("T ?0", "Good")] * 10),
        "p",
        "p/F.antt",
        "f : T\nf = g (a b) (c d)\n\nk : T\nk = f (a b) (c d)\n",
    )
    expect(
        "a definition that is not judged while another has a hole waits for its turn, both times",
        len(rows) == 10
        and all((r["text"], r["verdict"]) == ("Good", "read back") for r in rows)
        and [r["alone"] for r in rows] == 2 * [False, True, True, True, True],
    )

    # The stand-ins name their definitions m.f and m.k whatever the text writes, as antt's report names «f» and «k».
    rows = goals(
        Unfolding([("T ?0", "Good")] * 10),
        "p",
        "p/F.antt",
        "f : T\nf = g (a b) (c d)\n\n«k» : T\n«k» = f (a b) (c d)\n",
    )
    expect(
        f"a definition whose name is written escaped waits for its turn like any other: {verdicts(rows)}",
        len(rows) == 10
        and all((r["text"], r["verdict"]) == ("Good", "read back") for r in rows)
        and [r["declaration"] for r in rows] == 5 * ["f"] + 5 * ["«k»"],
    )
    rows = goals(StandIn(["LATER"]), "p", "p/F.antt", "«f» : T\n«f» = a\n")
    expect(
        f"and is found in the report at the second hearing: {verdicts(rows)}",
        [(r["declaration"], r["verdict"]) for r in rows if r["what"] == "goal"]
        == [("«f»", "read back")],
    )

    rows = goals(StandIn([None]), "p", "p/F.antt", "«f» : T\n«f» = a\n")
    expect(
        f"a hole of it that is refused is known for the culprit: {verdicts(rows)}",
        [(r["verdict"], r["kind"]) for r in rows]
        == [("not tried", "a hole is refused here: CannotInfer")],
    )

    class RefusedElsewhere(StandIn):
        """With a hole in it the definition is refused, and the refusal names no place."""

        def report(self, text, holes=True):
            report = super().report(text, holes)
            nowhere = {"kind": "Unsolved", "message": "", "span": None}
            report["declarations"][0].update(
                status="rejected", goals=[], errors=[nowhere]
            )
            return report

    rows = goals(RefusedElsewhere(["Good"]), "p", "p/F.antt", "«f» : T\n«f» = a\n")
    expect(
        f"and so is a refusal of it that stands at no hole: {verdicts(rows)}",
        [(r["verdict"], r["kind"]) for r in rows]
        == [("not tried", "with the holes the definition is refused: Unsolved")],
    )

    four = "f : T\nf = a\n\ng : T\ng = b\n\nh : BAD.T\nh = c\n\nk : T\nk = d\n"
    rows = signatures(
        StandIn(("BAD.name x", "Good", "BAD.y", "UNLISTED")), "p", "p/F.antt", four
    )
    expect(
        "signatures: a refusal, a print that reads back, a control that is refused too, a check that is not listed",
        [(r["declaration"], r["verdict"], r["kind"], r["whose"]) for r in rows]
        == [
            ("f", "refused", "Scope", "the print's"),
            ("g", "read back", None, None),
            ("h", "refused", "Scope", "the harness's"),
            ("k", "refused", "NotJudged", "the harness's"),
        ],
    )
    rows = signatures(
        StandIn(("CRASH", "OPEN( a", "Good")),
        "p",
        "p/F.antt",
        "f : T\nf = a\n\ng : T\ng = b\n\nh : T\nh = c\n",
    )
    expect(
        "signatures: a crash beside a print that leaves a bracket open",
        [(r["verdict"], r["kind"], r["whose"]) for r in rows]
        == [
            ("refused", "NoReport", "the harness's"),
            ("refused", "Layout", "the print's"),
            ("read back", None, None),
        ],
    )

    text = "f : T\nf = é wrong\n"
    held_to(
        "refusals",
        verdicts(refusals(StandInForRefusals("CRASH"), "p", "p/F.antt", text)),
        (
            (("expected", "BAD.x é"), ("refused", "Scope", "the print's")),
            (("actual", "Good"), ("read back", None, None)),
        ),
    )
    rows = refusals(StandInForRefusals("wrong"), "p", "p/F.antt", text)
    expect(
        "refusals: a crash on the text leaves a row",
        [(r["what"], r["verdict"]) for r in rows] == [("file", "not tried")],
    )
    rows = refusals(StandInForRefusals("?pb"), "p", "p/F.antt", text)
    expect(
        "refusals: a crash on the bare hole is told as one",
        all("no report" in r["kind"] for r in rows) and len(rows) == 2,
    )
    rows = refusals(StandInForRefusals("{!"), "p", "p/F.antt", text)
    expect(
        "refusals: a crash on the probe is the harness's",
        {(r["kind"], r["whose"]) for r in rows} == {("NoReport", "the harness's")},
    )

    listed = (
        (("finding", "BAD.x é"), ("refused", "Scope", "the print's")),
        (("finding", "Good"), ("read back", None, None)),
        (("advice", "Long …"), ("marked", "…", None)),
        (("finding", "suc n"), ("not tried", "it mentions a variable that the text does not name", None)),
        (("finding", "f {zq = a}"), ("refused", "NoSuchLabel", "the print's")),
        (("finding", "suc m"), ("read back", None, None)),
        (("finding", "suc c"), ("not tried", "it mentions a variable that the text does not name", None)),
        (("finding", "suc d"), ("marked", "‹", None)),
        (("finding", "suc e"), ("read back", None, None)),
        (("finding", "i = 0"), ("read back", None, None)),
        (("finding", "FITS"), ("read back", None, None)),
        (("finding", "FACE"), ("read back", None, None)),
        (("finding", "LOOSE"), ("read back", None, None)),
        (("finding", "0"), ("read back", None, None)),
        (("finding", "(i. A)"), ("read back", None, None)),
        (("finding", "SIDE"), ("read back", None, None)),
    )  # fmt: skip
    held_to(
        "sentences, a text under --rejects",
        verdicts(sentences(StandInForSentences("CRASH"), "r", "r/F.antt", text)),
        listed,
    )
    with_a_line = "f : T\nunfolding é g\nf = é wrong\n\nh : T\nh = a\n"
    farm = StandInForSentences("CRASH")
    rows = sentences(farm, "p", "p/F.antt", with_a_line)
    held_to("sentences, a project's file", verdicts(rows), listed)
    on_the_face = lambda term, under="": f"{{! {under}hcom 0 0 ?q [ i = 0 ↦ _. {term} ] !}}"  # fmt: skip
    expect(
        "sentences: the refusal is made without the definition's line, and each probe stands in the file as it was, where the refused text stood; a formula as a partial type's face, a point as one side of one, a line as coe's; a term that does not fit is then asked as the tube of a composition on the face that the refusal names, beneath its binders, once a hole has been asked so",
        farm.texts[0] == "f : T\nf = é wrong\n\nh : T\nh = a\n"
        and farm.texts[1:]
        == [
            with_a_line.replace("wrong", w)
            for w in (
                "?pb", "{! BAD.x é !}", "{! Good !}", on_the_face("?zz"), on_the_face("Good"), "{! f {zq = a} !}",
                "{! λ (m : ℕ). suc m !}", on_the_face("?zz", "λ (m : ℕ). "), on_the_face("suc m", "λ (m : ℕ). "),
                "{! λ (e : F {n = ℕ}). suc e !}", on_the_face("?zz", "λ (e : F {n = ℕ}). "), on_the_face("suc e", "λ (e : F {n = ℕ}). "),
                "{! [ i = 0 ] → Type 0 !}", "{! FITS !}", "{! FACE !}", on_the_face("FACE"), "{! LOOSE !}", on_the_face("LOOSE"),
                "{! [ 0 = 0 ] → Type 0 !}", "{! coe 0 1 (i. A) _ !}", "{! SIDE !}", on_the_face("SIDE"),
            )
        ]
        and {(r["line"], r["column"], r["entry"]) for r in rows} == {(3, 7, k) for k in range(16)},
    )  # fmt: skip
    expect(
        "sentences: beside \"read back\" a term's row says whether it fits, and if not, how; a formula's, a point's, a line's and any other verdict's row does not",
        [(r["text"], r.get("fits"), r.get("misfit")) for r in rows if "fits" in r or "misfit" in r]
        == [
            ("Good", False, "TypeMismatch"), ("suc m", False, "TypeMismatch"), ("suc e", False, "TypeMismatch"),
            ("FITS", True, None), ("FACE", False, "BoundaryMismatch"), ("LOOSE", False, "unchecked"), ("SIDE", False, "TypeMismatch"),
        ]
        and "7 were asked whether they fit: 1 fit, 1 miss a face (BoundaryMismatch), 5 do not fit otherwise (by kind: TypeMismatch 4, unchecked 1)"
        in summary(rows),
    )  # fmt: skip
    expect(
        "sentences: a term that does not fit says whether it fits on a face that the refusal names, and on which, by the formula's number; not one whose blank the hole beside it is said to decide",
        [(r["text"], r["on_a_face"], r.get("face")) for r in rows if "on_a_face" in r]
        == [
            ("Good", False, None), ("suc m", False, None), ("suc e", False, None), ("FACE", True, 9), ("LOOSE", False, None), ("SIDE", True, 9),
        ]
        and "of those that do not fit, 6 were tried again on a face that their refusal names: 2 have the place's type on one, 1 of them among those that miss a "
        "face; 0 could not be tried: no face could be asked at that place" in summary(rows),
    )  # fmt: skip

    class Kept:
        """The texts that the last call of 'on_faces' gave to antt."""

        texts = []

    def on_faces(terms, crashes_on="CRASH", place="f = wrong"):
        """The rows' ('text', 'on_a_face', 'face') for a refusal that lists 'terms'; and the faces that were asked, each after what it was asked beneath."""
        farm = StandInForFaces(crashes_on, terms)
        rows = sentences(farm, "r", "r/F.antt", f"f : T\n{place}\n")
        Kept.texts = farm.texts
        asked = [
            t.split("{! ")[1].split("hcom 0 0 ?q [ ")[0] + t.split("hcom 0 0 ?q [ ")[1].split(" ↦ _.")[0]
            for t in farm.texts
            if "hcom 0 0 ?q [ " in t
        ]  # fmt: skip
        return [(r["text"], r.get("on_a_face", "-"), r.get("face")) for r in rows if "fits" in r], asked  # fmt: skip

    formula, point = (lambda t: {"text": t, "sort": "formula"}), (lambda t: {"text": t, "sort": "point"})  # fmt: skip
    expect(
        "on a face: each face that the refusal names is asked, after one whose name is out of scope and after one at which antt gives no report",
        on_faces([formula("BADi = 0"), formula("i = 1"), {"text": "SIDE"}])
        == ([("SIDE", True, 1)], ["BADi = 0", "i = 1", "i = 1"])
        and on_faces([formula("STOP = 0"), formula("i = 1"), {"text": "SIDE"}], crashes_on="STOP")[0]
        == [("SIDE", True, 1)],
    )  # fmt: skip
    expect(
        "on a face: where no face serves, a term could not be tried: a name out of scope, or a face that cannot hold, on which a hole shows no goal",
        on_faces([formula("BADi = 0"), {"text": "SIDE"}]) == ([("SIDE", None, None)], ["BADi = 0"])
        and on_faces([formula("0 = 1"), {"text": "SIDE"}]) == ([("SIDE", None, None)], ["0 = 1"]),
    )  # fmt: skip
    expect(
        "on a face: nothing is asked where the refusal names no face",
        on_faces([{"text": "SIDE"}]) == ([("SIDE", "-", None)], []),
    )
    beneath = {"beneath": "(i' : 𝕀)"}
    expect(
        "on a face: a face and a term that antt prints beneath binders are asked beneath them, and the formula is pasted beneath them too",
        on_faces([{**formula("i' = 0"), **beneath}, {"text": "SIDE", **beneath}])
        == ([("SIDE", True, 0)], ["λ (i' : 𝕀). i' = 0", "λ (i' : 𝕀). i' = 0"])
        and any("{! λ (i' : 𝕀). [ i' = 0 ] → Type 0 !}" in t for t in Kept.texts),
    )  # fmt: skip
    expect(
        "on a face: a term that a tube is said to start with is also asked at the start of the tube's binder, if the place stands right after one that has a name",
        on_faces([formula("i = 0"), {"text": "START"}, point("1")], place="f = hcom 0 1 a [ i = 0 ↦ k. wrong ]")
        == ([("START", True, 2)], ["i = 0", "(i = 0) ∧ (k = 1)", "k = 1", "i = 0", "(i = 0) ∧ (k = 1)"])
        and on_faces([formula("i = 0"), {"text": "START"}, point("1")], place="f = hcom 0 1 a [ i = 0 ↦ _. wrong ]")
        == ([("START", False, None)], ["i = 0", "i = 0"]),
    )  # fmt: skip
    expect(
        "sentences: a definition that is admitted without its line, and one that has none, leave no row",
        sentences(StandInForSentences("CRASH"), "p", "p/F.antt", "f : T\nunfolding g\nf = a\n") == []
        and sentences(StandInForSentences("CRASH"), "p", "p/F.antt", "f : T\nf = wrong\n") == [],
    )  # fmt: skip
    for span, whole in (
        ("f (g x", "f (g x)"),
        ("f (g (h x", "f (g (h x))"),
        ("f (g x", "f (g x\n  )"),
        ("f (g x) y", "f (g x) y"),
        ("f {A = (a", "f {A = (a)}"),
        ("f (g x", "f (g x"),
    ):
        expect(
            f"a span that leaves brackets open takes in those that the source closes at once: {span!r} in {whole!r}",
            with_its_brackets("k = " + whole + " z)", 4, 4 + len(span)) == (4, 4 + len(whole)),
        )  # fmt: skip
    expect(
        "and one that begins inside a bracket takes that in; a comment between stops it",
        with_its_brackets("k = (d x).f", 5, 11) == (4, 11)
        and with_its_brackets("k = ( (d x).f y).g", 7, 18) == (4, 18)
        and with_its_brackets("k = f (g x {- c -} )", 4, 10) == (4, 10),
    )
    # Every field of a row that can hold a string is either known to hold none of the consumer's text, or is taken away. A field that is new to this
    # list fails here until someone has said which it is.
    holds_no_text = {
        "maker", "project", "file", "declaration", "what", "sum", "verdict", "kind", "whose", "at", "refused_as", "place", "under", "sort", "misfit",
        "on_one_line",
    }  # fmt: skip
    left = {
        field
        for r in chosen(rows, False, False)
        for field, value in r.items()
        if isinstance(value, str) and field not in holds_no_text
    }
    expect(
        f"without texts a sentence's row keeps no print, no message, and not the binders that a term stands beneath: {sorted(left)}",
        not left and any(r.get("beneath") for r in rows),
    )
    left = {
        field
        for r in chosen(in_lines, False, False)
        for field, value in r.items()
        if isinstance(value, str) and field not in holds_no_text
    }
    expect(
        f"nor does a row of a text in lines: {sorted(left)}",
        not left and any(r["what"] in IN_LINES for r in in_lines),
    )
    rows = sentences(StandInForSentences("f : T\nf ="), "p", "p/F.antt", with_a_line)
    expect(
        "sentences: a crash on a project's file without a line leaves a row, which counts as unanswered",
        [(r["what"], r["kind"], r["whose"]) for r in rows] == [("error", "NoReport", "the harness's")]
        and unanswered(rows) == 1,
    )  # fmt: skip
    expect(
        "compare names a term of a sentence by its number",
        where_it_is(sentences(StandInForSentences("CRASH"), "r", "r/F.antt", text)[1])
        == "sentences r/F.antt:2:7 f finding, term 1",
    )
    rows = sentences(StandInForSentences("wrong"), "r", "r/F.antt", text)
    expect(
        "sentences: a crash on a text under --rejects leaves a row",
        [(r["what"], r["verdict"]) for r in rows] == [("file", "not tried")],
    )

    class Mute:
        """A program that answers nothing, as /bin/false does."""

        options = argparse.Namespace(most=0, alone=False)

        def report(self, text, holes=True):
            return None

    for maker in (signatures, goals, refusals):
        rows = maker(Mute(), "p", "p/F.antt", "f : T\nf = a b\n")
        expect(
            f"{maker.__name__}: of a program that answers nothing every row says so",
            rows
            and unanswered(rows) == len(rows)
            and "THE RUN IS NOT WHOLE" in summary(rows),
        )
    whole = [r for r in goals(StandIn(("Good",)), "p", "p/F.antt", "f : T\nf = a\n")]
    expect(
        "a run in which antt always answers is whole", whole and not unanswered(whole)
    )

    class Stops:
        """Stops every file, in words that quote the text."""

        def report(self, text, holes=True):
            return {
                "stopped": {"kind": "Parse", "message": "found SECRET", "span": None}
            }

    rows = signatures(Stops(), "p", "p/F.antt", "f : T\nf = a\n")
    rows.append(
        file_row(
            "goals", "p", "p/F.antt", "this tool failed on the file: KeyError", "SECRET"
        )
    )
    expect(
        "without texts a row keeps none of antt's words, nor an exception's",
        "SECRET" in json.dumps(rows)
        and "SECRET" not in json.dumps(chosen(rows, False, False)),
    )

    class Picky:
        """Refuses f once it binds B."""

        def report(self, text, holes=True):
            refused = "rejected" if "{B = B}" in text else "admitted"
            return {
                "stopped": None,
                "declarations": [
                    {"name": "f", "status": refused},
                    {"name": "g", "status": "admitted"},
                ],
            }

    named = with_the_implicits_named(
        Picky(), "f : {B : T} → T\nf = a\n\ng : {A : T} → T\ng = b\n"
    )
    expect(
        "a definition that is refused with the new binders keeps its clauses",
        "\nf = a\n" in named and "\ng {A = A} = b\n" in named,
    )
    named = with_the_implicits_named(
        Picky(), "«f» : {B : T} → T\n«f» = a\n\ng : {A : T} → T\ng = b\n"
    )
    expect(
        "so does one whose name is written escaped",
        "\n«f» = a\n" in named and "\ng {A = A} = b\n" in named,
    )


def cases():
    wrong = []

    def expect(what, ok):
        if not ok:
            wrong.append(what)

    text = Text(CASE)
    words = [t.text for t in text.toks]
    expect(
        "comments are no tokens",
        "comment" not in words
        and "block" not in words
        and words[:2] == ["use", "std.Nat"],
    )
    expect(
        "a λ's dot is a token, a name's dot is not",
        "x" in words and "." in words and ".0" in words,
    )
    expect("a quoted text is one token", '"a ) text"' in words)
    expect(
        "brackets pair up",
        text.pairs is not None
        and Text("f = (a }").pairs is None
        and Text("f = (a").pairs is None,
    )
    expect(
        "a probe's brackets are tokens",
        [t.text for t in tokens("{! a !}")] == ["{!", "a", "!}"],
    )
    expect(
        "!} after a name's character closes no probe",
        [t.text for t in tokens("{x = n!}")] == ["{", "x", "=", "n!", "}"],
    )
    expect(
        "a use line's brace opens no probe",
        [t.text for t in tokens("use M.{!, a}")][-5:] == ["{", "!", ",", "a", "}"]
        and Text("use M.{!}\nopen r use {!}").pairs is not None,
    )
    expect(
        "-- inside a name begins no comment",
        [t.text for t in tokens("a--b -- c")] == ["a--b"],
    )
    found = outline(text)
    expect(
        "the definitions, in order",
        [d.name for d in found] == ["const′", "rec", "two", "ev", "od"],
    )
    by_name = {d.name: d for d in found}
    expect(
        "level parameters",
        by_name["const′"].levels == ["ℓ", "κ"] and by_name["two"].levels == [],
    )
    bounded = outline(Text("f {(h ≥ l + 1) k} : T\ng {h ≥ 1} : T\n"))
    expect(
        "level parameters with bounds",
        [d.levels for d in bounded] == [["h", "k"], ["h"]]
        and [declaring(d.levels) for d in bounded]
        == [" {(h ≥ l + 1) k}", " {(h ≥ 1)}"],
    )
    expect(
        "a signature over two lines",
        squeezed(
            text.written(by_name["const′"].colon + 1, by_name["const′"].signature_end)
        )
        == "{A : Type ℓ} {B : Type κ} → A → B → A",
    )
    expect(
        "leading implicits",
        leading_implicits(text, by_name["const′"]) == [("{", "A"), ("{", "B")]
        and leading_implicits(text, by_name["two"]) == [],
    )
    named = Text(
        "f : {A : T} (x y : A) {b : A} → A → ⦃c : A⦄ {d : A} → (A → A) → R\nf x y {b = z} w = r\nf {A = B} x y w ⦃c⦄ v = r\nf x y w = λ ⦃c⦄. r\nx + y = r\n"
    )
    f = outline(named)[0]
    expect(
        "a signature's arguments",
        telescope(named, f)
        == [
            ("{", "A"),
            ("", "x"),
            ("", "y"),
            ("{", "b"),
            ("", None),
            ("⦃", "c"),
            ("{", "d"),
            ("", None),
        ],
    )
    expect(
        "the implicits that a clause passes over are named",
        lay(
            named.source,
            [e for c in f.clauses for e in naming_the_implicits(named, f, c)],
        )[0].split("\n")[1:5]
        == [
            "f {A = A} x y {b = z} w ⦃c = c⦄ {d = d} = r",
            "f {A = B} x y {b = b} w ⦃c⦄ {d = d} v = r",
            "f {A = A} x y {b = b} w = λ ⦃c⦄. r",
            "x + y = r",
        ],
    )
    one, other = brought(["use A.{x, ◌+◌}", "use B.C.{ -◌ }"]), brought(["use D.{x}"])
    expect(
        "the lines that a print supposes stand at the head, and two that clash are asked apart",
        lay("f = 1\n", at_the_head(other) + [(4, 5, [(0, "x")])])
        == ("use D.{ x }\nf = x\n", [(16, 17, 0)])
        and one == {"x": "use A.{ x }", "◌+◌": "use A.{ ◌+◌ }", "-◌": "use B.C.{ -◌ }"}
        and that_agree([1, 2, 3], {1: one, 2: other})[0] == [1, 3],
    )
    expect(
        "a line keeps the form in which antt gave it",
        brought(["from A use x, ◌+◌", "from B.C {ℓ} t use -◌", "use (D t).{y}"])
        == {
            "x": "from A use x",
            "◌+◌": "from A use ◌+◌",
            "-◌": "from B.C {ℓ} t use -◌",
            "y": "use (D t).{ y }",
        },
    )
    turned = Text(
        CASE.replace("use std.Nat.{ℕ, suc}", "pub from std.Nat {x = y} use\n    ℕ, suc")
        .replace("module _", "mod _")
        .replace("data Two", "mod F {ℓ} (A : T) where\n\ndata Two")
    )
    expect(
        "the other spellings give the same definitions and places",
        [(d.name, d.under, len(d.clauses)) for d in outline(turned)]
        == [(d.name, d.under, len(d.clauses)) for d in found]
        and [
            (p.kind, turned.written(p.lo, p.hi), p.under)
            for p in places(turned, outline(turned))
        ]
        == [(p.kind, text.written(p.lo, p.hi), p.under) for p in places(text, found)]
        and outline(Text("mod _ {ℓ} (x : A) where\n  f : T\n"))[0].outer == ("ℓ",),
    )
    named_from = outline(
        Text("from : T → T\nfrom x = from\n  where\n    open x use a, from\n")
    )
    expect(
        "from is a name where no use follows before a colon or an equals sign",
        [(d.name, len(d.clauses)) for d in named_from] == [("from", 1)],
    )
    expect(
        "a closing bracket at the block's indentation ends no item",
        text.toks[by_name["rec"].hi - 1].text == "}",
    )
    expect(
        "an unfolding line stands between a signature and its clauses",
        len(by_name["rec"].clauses) == 1,
    )
    expect(
        "a where block's definitions hang under their clause",
        [h.name for h in by_name["two"].clauses[0].helpers] == ["go", "up"],
    )
    expect(
        "what a definition stands in",
        by_name["two"].under == ("module",)
        and by_name["two"].clauses[0].helpers[0].under == ("module", "where"),
    )
    expect(
        "what follows a member of a mutual block follows the block",
        by_name["ev"].hi == by_name["od"].hi
        and by_name["ev"].column == 0
        and by_name["od"].column == 0,
    )
    expect(
        "a clause with no signature above it belongs to nothing",
        all(len(d.clauses) == 1 for d in found),
    )
    got = {(p.kind, text.written(p.lo, p.hi), p.under) for p in places(text, found)}
    for want in (
        ("clause", "x", ()),
        ("λ", "g (h x) a₀", ("module", "λ")),
        ("argument", "(h x)", ("module", "λ")),
        ("argument", "a₀", ("module", "λ")),
        ("clause", "go (suc zero)", ("module",)),
        ("let", "cons y (rep k)", ("module", "where", "let")),
        ("argument", "(rep k)", ("module", "where", "let")),
        ("elim", "a", ("elim",)),
        ("elim", "flip ih", ("elim",)),
        ("argument", "ih", ("elim",)),
        ("argument", "n", ()),
        ("argument", "(λ z. k z)", ("module", "where")),
        ("λ", "k z", ("module", "where", "λ")),
    ):
        expect(f"the place {want}", want in got)
    for never in ("n", "(m → ih)", "(ev n , b)", '"a ) text"', ".0", "(i. L i)", "L i"):
        expect(
            f"no place is {never} where no hole can stand",
            not any(w == never and k == "argument" and u != () for k, w, u in got)
            and (never == "n" or not any(w == never for _, w, _ in got)),
        )
    everywhere = spread(places(text, found), 0)
    first_turn = {text.written(p.lo, p.hi) for p in outermost(everywhere).values()}
    expect(
        "the first holes are the clauses' whole bodies",
        "go (suc zero)" in first_turn
        and "(suc zero)" not in first_turn
        and len(first_turn) == 7,
    )
    inner = {n: p for n, p in everywhere.items() if p.kind != "clause"}
    expect(
        "then come those inside them",
        {"(suc zero)", "g (h x) a₀"}
        <= {text.written(p.lo, p.hi) for p in outermost(inner).values()},
    )
    expect(
        "--most keeps that many of a definition",
        collections.Counter(
            p.definition for p in spread(places(text, found), 2).values()
        )["two"]
        == 2,
    )
    single = one_of_each_definition(inner)
    expect(
        "holes that are made by themselves: one place of each definition, and no second one",
        sorted(p.definition for p in single.values())
        == sorted({p.definition for p in inner.values()})
        and all(inner[n] == p for n, p in single.items()),
    )

    laid, ranges = lay(
        "aé(b)c",
        [(2, 5, [(None, "["), ("mine", "ü"), (None, "]")]), (6, 6, [("end", "!")])],
    )
    expect("edits are made", laid == "aé[ü]c!")
    expect(
        "pieces are found by bytes",
        ranges == [(4, 6, "mine"), (8, 9, "end")]
        and owner_at(ranges, {"bytes": [5, 6]}) == "mine"
        and owner_at(ranges, {"bytes": [0, 1]}) is None
        and owner_at(ranges, None) is None,
    )
    stop = {"kind": "Parse", "span": {"bytes": [1, 2]}}
    expect(
        "a stop is pinned by its span first, also on the piece whose owner is 0",
        pinned(stop, [(0, 5, 0)], [(1, "OPEN( a")]) == 0
        and pinned(stop, [(7, 9, 0)], [(1, "OPEN( a")]) == 1
        and pinned(stop, [(7, 9, 0)], [(1, "a")]) is None
        and pinned(NO_REPORT, [(0, 5, 0)], [(1, "OPEN( a")]) is None,
    )
    for printed, mark in (
        ("x@1 + y", "x@N"),
        ("f.@3 y", None),
        ("‹private f›", "‹"),
        ("f …[+12 bytes]", "…"),
        ("Vec ?3 n", None),
        ("what?", None),
        ("(not shown: writing it out takes too long)", "(not shown"),
        ("(this goal is not shown: writing out its type takes too long)", "(not shown"),
        ("f (not shown: x)", None),
    ):
        expect(f"the mark in {printed}", mark_in(printed) == mark)
    for written, in_the_report in (
        ("«use»", "use"),
        ("«--x»", "--x"),
        ("«max_len»", "max_len"),
        ("◌«+»◌", "◌+◌"),
        ("if◌«then»◌else◌", "if◌then◌else◌"),
        ("«a_b»◌«c»", "a_b◌c"),
        ("f", "f"),
        ("◌+◌", "◌+◌"),
    ):
        expect(f"how the report names {written}", reported(written) == in_the_report)
    for printed, blanks in (
        ("Vec (?3 n) (?4 n)", 2),
        ("Type ?ℓ0", 1),
        ("f {?ℓ0,?ℓ1};?2", 3),
        ("what? x", 0),
        (None, 0),
    ):
        expect(f"the blanks in {printed}", blanks_in(printed) == blanks)
    for printed, underscores in (
        # A term: an argument, a field's value, a component, the whole print.
        ("types.Kit.put 𝓤 _ _ 6 (f x)", 2),
        ("P (suc (len ℕ _ xs))", 1),
        ("_", 1),
        ("f {A = _} (a , _)", 2),
        ("record { a = _ ; b = f _ }", 2),
        ("record { a : F _ ; b : G _ }", 2),
        ("f _\n    _ x", 2),
        ("Vec ℕ (?0 k) _", 1),
        # A binder: of a λ, of a group, of a let, of a line, of a tube. What stands after it is a term again.
        ("λ _ x. f x", 0),
        ("λ _. f _", 1),
        ("f _ λ _. x", 1),
        ("λ (_ : A). x", 0),
        ("λ (_ : F _). x", 1),
        ("λ {_} (a , _) x. x", 0),
        ("(_ : A) → B", 0),
        ("{_ : A} → B _", 1),
        ("(_ x : A) × B", 0),
        ("let _ : A = v in b", 0),
        ("let _ : F _ = g _ in h _", 3),
        ("(let _ = v in f _)", 1),
        ("let (a , _) = p in a", 0),
        ("coe 0 1 (_. A) a", 0),
        ("coe 0 1 (_. F _) a", 1),
        ("hcom 0 1 A [ i = 0 ↦ _. f _ | i = 1 ↦ j. b ]", 1),
        # A case's pattern, and a face.
        ("elim xs as (λ _. ℕ) [ nil ↦ 0 | cons _ (xs' → _) ↦ f _ ]", 1),
        ("elim xs [ nil ↦ f _ | cons _ ys ↦ g _ _ ]", 3),
        ("i = 0 ↦ f _ | i = 1 ↦ b", 1),
        ("(i : 𝕀) → A _ [ i = 0 ↦ a | i = 1 ↦ b _ ]", 2),
        # Part of a name, a quoted text, a variable that a nearer binder hides.
        ("◌∷◌ x xs", 0),
        ("a_b ◌+◌ x_ «_»", 0),
        ('f "_"', 0),
        ("_@0", 0),
        ("f _@0 _", 1),
        # A print that was cut, or that closes what it did not open.
        ("f (g _", 1),
        ("f _ (_ …[cut: the text would exceed the display's cap]", 1),
        ("f _ x …[+12 bytes]", 1),
        ("f _ …", 0),
        ("λ (x : F _", 1),
        ("λ (a , _", 0),
        ("f _ ) _", 2),
        (None, 0),
    ):
        expect(
            f"the _ that stand as terms in {printed}: {underscores_in(printed)}",
            underscores_in(printed) == underscores,
        )
    token = Token("", 0, 0, 4, 2, True)
    one = row(
        "goals",
        "p",
        "p/F.antt",
        "f",
        token,
        "goal",
        "Vec A n",
        place="λ",
        under="module λ",
    )
    expect(
        "a print that mentions an unnamed variable is not pasted",
        not can_be_pasted(dict(one), ["A"]) and can_be_pasted(dict(one), ["B"]),
    )
    for text, labels in (
        ("f {n = n}", set()),  # (the second n is a use)
        ("record {a = n; m = a}", {"m"}),
        (
            "[ n = 0 ↦ a | m = 1 ↦ b ]",
            set(),
        ),  # (a dimension variable, in a bracket that holds no label)
        ("record {n : ℕ; m : ℕ}", set()),
        ("let n : ℕ = a in n", set()),
    ):
        expect(f"the labels of {text}", {t.text for t in tokens(text)} - names_used_in(text) == labels)  # fmt: skip
    expect(
        "a label in the print counts as the variable, as in every version; in what it is pasted beneath it does not",
        not can_be_pasted(dict(one, text="f {A = n}"), ["A"])
        and can_be_pasted(dict(one, text="n", beneath="(n : F {A = ℕ})"), ["A"]),
    )

    def made(verdict, kind=None, whose=None, **more):
        r = dict(one, **more)
        settle(r, verdict, kind, "words", whose)
        return r

    then = [
        made("refused", "Scope", "the print's"),
        made("read back", column=9),
        made("refused", "Parse", "the harness's", column=11),
        made("marked", "x@N", column=13),
    ]
    now = [
        made("read back", text="Vec B n", sum="other"),
        made("refused", "TypeMismatch", "the print's", column=9),
        made("read back", column=11),
        made("marked", "x@N", column=13),
    ]
    line = tally(then)
    expect(
        "the tally: " + line,
        line
        == "checks 2, read back 1, refused 1 (for a name 1; by kind: Scope 1); marked 1 (x@N 1); the harness's own 1; not tried 0",
    )
    expect(
        "the summary counts what stands under an inner binder",
        "under a λ, a let or a case of an elim: checks 2," in summary(then),
    )
    lost = row("goals", "p", "p/G.antt", "", token, "file", None)
    settle(lost, "not tried", "this tool failed on the file")
    expect(
        "a file that the tool failed on is counted",
        "not tried 1" in summary(then + [lost]).split("\n")[0],
    )
    expect("a print's sum is the same in every run", one["sum"] == "02b4a82d31adbaec")
    new = made("refused", "Scope", "the print's", column=15)
    then += [made("read back", column=c) for c in (17, 19, 21, 23)] + [
        made("marked", "?N", column=25)
    ]
    now += [
        made("not tried", "it mentions a variable", column=17),
        made("refused", "NoReport", "the harness's", column=19),
        made("marked", "x@N", column=23),
        made("read back", column=25),
    ]
    joined = compare(then, now + [new, dict(new)])
    for piece in (
        "rows: 9 then, 10 now, 8 in both, 1 only then, 1 only now",
        "prints that differ: 1",
        "LOST: read back then, not read back now: 2",
        "p/F.antt:5:9 f goal: read back -> refused TypeMismatch",
        "p/F.antt:5:23 f goal: read back -> marked x@N",
        "LOST FROM SIGHT: read back then, not judged now: 3",
        "p/F.antt:5:17 f goal: read back -> not tried it mentions a variable",
        "p/F.antt:5:19 f goal: read back -> refused NoReport",
        "p/F.antt:5:21 f goal: read back -> no such row",
        "cured: not read back then, read back now: 2",
        "new in sight, and not read back: not judged then: 1",
        "p/F.antt:5:15 f goal: no such row -> refused Scope",
        "new in sight, and read back: not judged then: 1",
        "out of sight: not read back then, not judged now: 0",
        "ROWS WITH ONE NAME: 1.",
    ):
        expect(f"compare says: {piece}", piece in joined)
    same = compare(then, then)
    expect(
        "a run compared with itself has moved nothing",
        not re.search(r": [1-9][0-9]*$", same.split("\n", 1)[1], re.M),
    )
    newer = [dict(r, alone=False) for r in now] + [lost]

    def without_its_version(rows, **more):
        return [{k: v for k, v in dict(r, **more).items() if k != "tool"} for r in rows]

    first, second = without_its_version(then), without_its_version(then, alone=False)
    expect(
        "compare says so if the two runs were made by different versions of this tool",
        f"VERSIONS OF THIS TOOL (1, {VERSION})" in compare(first, now)
        and f"VERSIONS OF THIS TOOL (2, {VERSION})" in compare(now, second)
        and "VERSIONS OF THIS TOOL (1, 2)" in compare(first, second)
        and "VERSIONS OF THIS TOOL"
        not in joined + compare(first, first + without_its_version([lost])),
    )
    expect(
        "the summary has no line on blanks for a run that made no hole again by itself",
        "a blank (?N)" not in summary(then + [lost])
        and "a blank (?N)" in summary(newer),
    )
    stand_in_cases(expect)
    bare = chosen(then, True, False)
    expect(
        "the refused rows without texts",
        len(bare) == 2
        and all(r["text"] is None and r["message"] is None and r["sum"] for r in bare),
    )
    expect("all the rows without texts", len(chosen(then, False, False)) == len(then))

    with tempfile.TemporaryDirectory() as d:
        tree, out = os.path.join(d, "tree"), os.path.join(d, "out")
        os.makedirs(os.path.join(tree, "p", "src"))
        os.makedirs(os.path.join(tree, "q", "src"))
        for path, content in (
            (
                "p/antt-project.json",
                '{"name": "p", "mounts": {"q": "../q"}}',
            ),
            ("q/antt-project.json", '{"name": "q"}'),
            ("p/src/Lib.antt", "f : A\nf = a\n"),
            ("p/src/Lib.antt.new", "the tree's"),
            ("q/src/Lib.antt", ""),
        ):
            with open(os.path.join(tree, path), "w", encoding="utf8") as f:
                f.write(content)
        expect(
            "a project's texts are those of its own libraries",
            texts_of(tree, "p") == ["p/src/Lib.antt"],
        )
        options = argparse.Namespace(
            tree=tree, out=out, all_projects=["p"], antt="true", flags=[], seconds=5
        )
        os.makedirs(os.path.join(out, "work", "cache"))
        farm = Farm(options, 0)
        expect(
            "the copy holds the libraries that the project names",
            os.path.exists(os.path.join(farm.root, "q", "src", "Lib.antt")),
        )
        farm.begin("p/src/Lib.antt")
        farm.put("something else")
        with open(os.path.join(tree, "p/src/Lib.antt"), encoding="utf8") as f:
            expect(
                "the tree's own file is never written into",
                f.read() == "f : A\nf = a\n",
            )
        with open(os.path.join(tree, "p/src/Lib.antt.new"), encoding="utf8") as f:
            expect(
                "nor is a file of the name that the copy writes beside it",
                f.read() == "the tree's",
            )
        farm.end()
        with open(os.path.join(farm.root, "p/src/Lib.antt"), encoding="utf8") as f:
            expect(
                "after a file's work the copy has the tree's text again",
                f.read() == "f : A\nf = a\n",
            )
    for w in wrong:
        print("paste_back.py --cases: WRONG: " + w)
    print(
        "   paste_back.py: %s"
        % ("%d case(s) wrong" % len(wrong) if wrong else "its own cases pass")
    )
    return 1 if wrong else 0


def main(argv):
    if sys.version_info < (3, 10):  # noqa: UP036 (whatever python3 a machine has runs this)
        called_incorrectly(
            "it needs Python 3.10 or later, and this is " + sys.version.split()[0]
        )
    if argv == ["--cases"]:
        return cases()
    if argv[:1] == ["compare"] and len(argv) == 3:
        print(compare(read_rows(argv[1]), read_rows(argv[2])), end="")
        return 0
    if argv[:1] == ["summary"] and len(argv) == 2:
        print(summary(read_rows(argv[1])), end="")
        return 0
    if (
        argv[:1] in (["rows"], ["refused"])
        and len(argv) >= 2
        and argv[2:] in ([], ["--no-texts"])
    ):
        for r in chosen(read_rows(argv[1]), argv[0] == "refused", len(argv) == 2):
            print(json.dumps(r, ensure_ascii=False))
        return 0
    if argv[:1] in (["compare"], ["summary"], ["rows"], ["refused"], ["--cases"]):
        called_incorrectly(
            "usage: compare A.jsonl B.jsonl | summary ROWS.jsonl | rows ROWS.jsonl [--no-texts] | "
            "refused ROWS.jsonl [--no-texts] | --cases"
        )
    parser = argparse.ArgumentParser(usage=__doc__, add_help=False)
    parser.add_argument("--antt", required=True)
    parser.add_argument("--tree", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--project", action="append", dest="projects")
    parser.add_argument("--rejects", default=REJECTS)
    parser.add_argument("--jobs", type=int, default=8)
    parser.add_argument("--most", type=int, default=24)
    parser.add_argument("--alone", action="store_true")
    parser.add_argument("--places")
    parser.add_argument("--beside")
    parser.add_argument("--as-written", action="store_true")
    parser.add_argument("--only")
    parser.add_argument("--except", action="append", dest="excepted", default=[])
    parser.add_argument("--flags", default="")
    parser.add_argument("--seconds", type=int, default=900)
    parser.add_argument("makers", nargs="+", choices=MAKERS)
    options = parser.parse_args(argv)
    if not shutil.which(options.antt):
        called_incorrectly(f"--antt {options.antt} is no program that can be run")
    if not os.path.isdir(options.tree):
        called_incorrectly(f"--tree {options.tree} is no folder")
    # (Real paths, so that a link cannot lead --out into the tree unseen.)
    options.antt, options.tree, options.out = (
        os.path.realpath(p)
        for p in (shutil.which(options.antt), options.tree, options.out)
    )
    if inside(options.tree, options.out) or inside(options.out, options.tree):
        called_incorrectly(
            "--out and --tree lie one inside the other. The tool never writes to the tree, and it clears OUT/work: "
            "choose an --out beside the tree"
        )
    options.flags = options.flags.split()
    if options.places and options.makers != ["goals"]:
        called_incorrectly("--places works only with the maker goals")
    if options.beside and not options.places:
        called_incorrectly("--beside needs --places")
    if options.beside and not shutil.which(options.beside):
        called_incorrectly(f"--beside {options.beside} is no program that can be run")
    if options.places:
        listed = collections.defaultdict(dict)
        try:
            for r in read_rows(options.places):
                if r.get("span"):
                    listed[r["file"]][tuple(r["span"])] = r["declaration"]
        except (OSError, ValueError, KeyError) as e:
            called_incorrectly(f"--places {options.places} cannot be read as rows: {e}")
        options.places, options.alone = dict(listed), True
    options.projects = [os.path.normpath(p) for p in options.projects or PROJECTS]
    options.all_projects = (
        list(options.projects) if set(options.makers) - {"refusals"} else []
    )
    options.rejects = os.path.normpath(options.rejects)
    if {"refusals", "sentences"} & set(options.makers):
        options.rejects_project = project_above(options.tree, options.rejects)
        options.all_projects += (
            [options.rejects_project]
            if options.rejects_project not in options.all_projects
            else []
        )
    for project in options.all_projects:
        if not os.path.isfile(os.path.join(options.tree, project, "antt-project.json")):
            called_incorrectly(
                f"--project {project}: {options.tree} has no {project}/antt-project.json"
            )
    options.second = options.beside and argparse.Namespace(
        **{
            **vars(options),
            "antt": os.path.realpath(shutil.which(options.beside)),
            "out": os.path.join(options.out, "beside"),
            "second": None,
        }
    )
    return run(options)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
