#!/usr/bin/env python3
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

"""Writes lib/native-text/src/TextLaws.antt and TextLemmas.antt, whole, from the SIGNATURES of lib/src/List.antt
and of lib/src/List/Basic.antt, whose lemmas that file passes on.

Run from the antt folder: python3 tools/carry-text/carry_text.py [--check] [--names] [ANTT-DIR]. See README.md beside this file.
Run `antt fmt` on what it writes. With --check it writes nothing, and exits 1 if either file has other words than it would write. With --names it also prints
the names of what it carries.
A pub signature is taken when it stands in a block "mod _ {ℓ} {A : Type ℓ} where", has no universe level of its own, its
name is not in NOT_LEMMAS, every word of it is a binder of its own or stands in VOCABULARY, and it states something (one of
the vocabulary's relations occurs in it). Its text goes into a field of
the record CoreListLaws with "List A" read as the structure's texts and "A" as Char, and into the export with "List A" as
String, "A" as Char and "length" as count. No proof is read or copied. It is tools/carry-nat/carry_nat.py's method.
"""

import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
sys.dont_write_bytecode = True  # nothing is written into the tree that holds this tool
try:
    from ..antt_lines import chained, same_words, turned, unbroken, write
except ImportError:  # run by its path
    from antt_lines import chained, same_words, turned, unbroken, write

args = sys.argv[1:]
# An unknown flag must not be dropped: a mistyped --check would then write the files it meant to check.
if any(a.startswith("--") and a not in ("--check", "--names") for a in args) or sum(
    not a.startswith("--") for a in args
) > 1:
    sys.exit(__doc__)
check = "--check" in args
args = [a for a in args if not a.startswith("--")]
root = args[0] if args else "."
lines = [
    chained(line)
    for f in ("List/Basic", "List")
    for line in unbroken(
        turned(open(root + "/lib/src/" + f + ".antt", encoding="utf-8").read())
    ).split("\n")
]

BLOCK = "mod _ {ℓ} {A : Type ℓ} where"
# what the structure TextStr, the numbers' NatStr, the section of TextLaws.antt and the imports give a meaning to
VOCABULARY = set(
    "List A [] ∷ ++ length IsPrefix IsSuffix IsInfix ℕ zero suc one + - ≤ < ≡ ≢ ¬ ⊥ ⊎ × ↔ Path → : ( ) { }".split()
)
# definitions, not statements. (The three relations have their counterparts in TextLaws.antt and in TextBridge.antt. A
# function into Char, carried, would run through the list.)
NOT_LEMMAS = set("length ◌++◌ IsPrefix IsSuffix IsInfix get_last head get_elem".split())
# Lemmas whose std signature does not determine an argument over the native operations, with the implicit arguments
# that the refusal names: each stands only under a native ++, count or +, which is sealed, and antt does not infer an implicit
# from under a call that cannot compute. The export takes them explicitly, in their places; at a use
# "_" fills them in. One missing here makes the check of lib/native-text fail.
EXPLICIT = {
    "ne-nil_of_length-eq-add-one": "n",
    "IsSuffix-trans": "l₁",
    "IsSuffix-length-le": "l₁",
    "infix-cons": "l₁",
}
# std's defining clauses: they hold there by computation and have no lemma
CLAUSES = [
    ("nil-append", "(l : List A) → [] ++ l ≡ l", "λ l. refl"),
    (
        "cons-append",
        "(a : A) (l₁ l₂ : List A) → (a ∷ l₁) ++ l₂ ≡ a ∷ (l₁ ++ l₂)",
        "λ a l₁ l₂. refl",
    ),
    ("length-nil", "length [] ≡ zero", "refl"),
    (
        "length-cons",
        "(a : A) (l : List A) → length (a ∷ l) ≡ suc (length l)",
        "λ a l. refl",
    ),
]

taken, left, inside = [], [], False
for i, line in enumerate(lines):
    if line and not line.startswith(" ") and not line.startswith("--"):
        inside = line == BLOCK
    m = re.match(
        r"^  ((?:unfoldable |abbrev )*)(pub )?([^\s-][^\s]*)( \{[^}]*\})? : ", line
    )
    if not m or not inside:
        continue
    text = [line[2 + len(m.group(1)) + len(m.group(2) or "") :]]
    k = i + 1
    while k < len(lines) and lines[k].startswith("      "):
        text.append(lines[k][2:])
        k += 1
    name = m.group(3)
    if not m.group(2) or name in NOT_LEMMAS:
        continue
    joined = " ".join(text)
    binders = {v for b in re.findall(r"[({]([^(){}:]+) : ", joined) for v in b.split()}
    words = re.sub(r"[(){}]", r" \g<0> ", joined).split()[2:]
    foreign = [w for w in words if w not in VOCABULARY and w not in binders]
    # (a definition into List A or ℕ is no statement: a statement ends in a type that the vocabulary's relations make)
    stated = any(
        w in words for w in "≡ ≢ ≤ < ⊥ ¬ ↔ Path IsPrefix IsSuffix IsInfix".split()
    )
    (left if foreign or m.group(4) or not stated else taken).append((name, text))
names = [n for n, _ in taken]
assert len(names) == len(set(names)), "a name is taken twice"
assert not set(names) & {n for n, _, _ in CLAUSES}, (
    "a clause has a lemma's name: " + " ".join(set(names) & {n for n, _, _ in CLAUSES})
)
made_explicit = [n for n in names if n in EXPLICIT]
assert len(made_explicit) == len(EXPLICIT), (
    "EXPLICIT names lemmas that are not carried: "
    + " ".join(set(EXPLICIT) - set(made_explicit))
)


def read_as(text, texts, length):
    """The signature with "List A" as texts, "A" as Char and "length" as length: whole words only."""
    out = []
    for l in text:
        l = re.sub(r"\(List A\)", texts, l)
        l = re.sub(r"(?<![^\s(){}])List A(?![^\s(){}])", texts, l)
        l = re.sub(r"(?<![^\s(){}])A(?![^\s(){}])", "Char", l)
        l = re.sub(r"(?<![^\s(){}])length(?![^\s(){}])", length, l)
        out.append(l)
    return out


LAWS = """-- What `TextLemmas` carries from std's `List Char` to the texts of the `string` extension: STATEMENTS, read
-- over the operations of any structure T of `TextStr`'s kind. No proof stands here. First the clauses of std's
-- definitions, which hold there by computation and have no lemma; then the lemmas of `std.List` that this vocabulary
-- can state, each under its own name and in its own words, with `List A` read as `Text` and `A` as `Char`.
-- WRITTEN BY A PROGRAM, all of it, from the signatures of lib/src/List.antt: tools/carry-text/carry_text.py.
from Prim.Native.Char use Char
from std.Path use ◌≡◌, Path
from std.Logic use ◌≢◌, ◌↔◌
from text.TextStr use TextType

mod _ (T : TextType) where
  abbrev pub ℕ : Type 0
  ℕ = T.0.0

  abbrev pub Text : Type 0
  Text = T.1

  open T.0.1 use zero, suc, ◌+◌, ◌-◌, ◌≤◌

  infix 50 ◌<◌
  abbrev pub ◌<◌ : ℕ → ℕ → Type 0
  n < m = suc n ≤ m

  abbrev pub [] : Text
  [] = T.2.nil

  infixr 67 ◌∷◌
  abbrev pub ◌∷◌ : Char → Text → Text
  c ∷ s = T.2.cons c s

  infixl 65 ◌++◌
  abbrev pub ◌++◌ : Text → Text → Text
  s ++ t = T.2.append s t

  abbrev pub length : Text → ℕ
  length s = T.2.length s

  abbrev pub one : ℕ
  one = suc zero

  -- std's three relations, in its words
  abbrev pub IsPrefix : Text → Text → Type 0
  IsPrefix l₁ l₂ = (t : Text) × Path Text (l₁ ++ t) l₂

  abbrev pub IsSuffix : Text → Text → Type 0
  IsSuffix l₁ l₂ = (t : Text) × Path Text (t ++ l₁) l₂

  abbrev pub IsInfix : Text → Text → Type 0
  IsInfix l₁ l₂ = ∥ ((s : Text) × (t : Text) × Path Text (s ++ l₁ ++ t) l₂) ∥₁

  pub record CoreListLaws : Type 0 where
    -- std's clauses
@CLAUSE-FIELDS@
    -- std's lemmas
@FIELDS@
"""

LEMMAS = """-- std's lemmas about lists (`std.List`), at `List Char`, for the texts of the `string` extension, each
-- under std's own name and with std's own statement, in which `List A` is `String`, `A` is `Char`, `length` is `count`
-- and the numbers are the native ones. None is proved again. std's lists of characters over std's ℕ are a point of
-- `TextStr`'s `TextType`, the extension's texts over the native numbers are another, `of_list` and `from_ℕ` are
-- equivalences that respect the operations (`TextBridge`, `native.Nat`), so the two points are EQUAL (`text_path`),
-- and ONE `subst` along that path carries the record of all the lemmas. Each lemma below is a projection of what arrives.
--
-- Two things differ from std's text. std's `++` associates to the left and the extension's to the right, so a
-- statement with two of them in a row has its brackets written here. And in @EXPLICIT-COUNT@ lemmas an argument that std makes implicit is
-- explicit, because antt cannot infer it over the native operations (the program's `EXPLICIT` says why): at a use write
-- `_` for it, or the text itself. They are: @EXPLICIT-NAMES@.
--
-- To USE a lemma here translates nothing: its statement speaks of the native operations alone, and a proof is not run when it
-- is applied. To RUN one goes through the list of characters and the unary numbers (`native.Nat`'s head says when that happens).
--
-- Checked with the extensions `nat`, `char` and `string` on, which this library's project file names.
-- WRITTEN BY A PROGRAM, all of it, from the signatures of lib/src/List.antt: tools/carry-text/carry_text.py.
-- Change the program, not this file.
from Prim.Native.Nat use ℕ, zero, suc, one, ◌+◌, ◌-◌, ◌≤◌, ◌<◌
from Prim.Native.Char use Char
from Prim.Native.String use String, [], ◌∷◌, ◌++◌, count
from std.Path use ◌≡◌, Path, refl, subst
from std.Logic use ◌≢◌, ◌↔◌
use std.List as L
from native.Bridge use ℕ≃
from native.Nat use Mathlibℕ, Nativeℕ, from_ℕ_hom
from text.TextStr use TextType, IsTextHom, text_path
from text.TextBridge use Text≃, of_list-++, of_list-length, IsPrefix, IsSuffix, IsInfix
from text.TextLaws use CoreListLaws

-- the two points
abbrev pub MathlibText : TextType
MathlibText = (Mathlibℕ, L.List Char, record { nil = L.[]; cons = L.◌∷◌; append = L.◌++◌; length = L.length })

abbrev pub NativeText : TextType
NativeText = (Nativeℕ, String, record { nil = []; cons = ◌∷◌; append = ◌++◌; length = count })

pub of_list_hom : IsTextHom MathlibText NativeText ℕ≃ Text≃
unfolding ℕ≃ Text≃
of_list_hom = record { nil_hom = refl; cons_hom = λ c x. refl; append_hom = of_list-++; length_hom = of_list-length }

-- so they are equal
pub MathlibText≡NativeText : MathlibText ≡ NativeText
MathlibText≡NativeText = text_path MathlibText NativeText ℕ≃ Text≃ from_ℕ_hom of_list_hom

-- std's lemmas, by name
pub mathlib_laws : CoreListLaws MathlibText
mathlib_laws =
    record {
@CLAUSE-PROOFS@
@PROOFS@
    }

-- and the one step that carries them
pub native_laws : CoreListLaws NativeText
native_laws = subst CoreListLaws MathlibText≡NativeText mathlib_laws

@CLAUSE-EXPORTS@

@EXPORTS@
"""


def fill(template, parts):
    for key, value in parts.items():
        template = template.replace("@" + key + "@", value)
    return template


def explicit(name, text):
    """The signature with the arguments of EXPLICIT[name] explicit, each in its place, and the clause that hands them on."""
    want = EXPLICIT[name].split()
    head, rest = text[0][: len(name) + 3], text[0][len(name) + 3 :]
    groups, left_, right = [], [], []
    while want:
        m = re.match(r"([({])([^(){}:]+) : ([^(){}]+)[)}] (→ )?", rest)
        assert m, (
            "%s: EXPLICIT names %s, but no binder group for it stands at the start of the signature's first line"
            % (name, " ".join(want))
        )
        rest = rest[m.end() :]
        for v in m.group(2).split():
            shown = m.group(1) == "(" or v in want
            if groups and groups[-1][0] == shown and groups[-1][2] == m.group(3):
                groups[-1][1].append(v)
            else:
                groups.append([shown, [v], m.group(3)])
            left_.append(v if shown else "{" + v + "}")
            right.append(" " + v if m.group(1) == "(" else " {" + v + " = " + v + "}")
            want = [w for w in want if w != v]
        arrow = m.group(4)
    binders = " ".join(
        ("(%s : %s)" if s else "{%s : %s}") % (" ".join(vs), ty) for s, vs, ty in groups
    )
    return (
        [head + binders + (" → " if arrow else " ") + rest] + text[1:],
        " " + " ".join(left_),
        "".join(right),
    )


def export(name, text):
    text = read_as(text, "String", "count")
    left_ = right = ""
    if name in EXPLICIT:
        text, left_, right = explicit(name, text)
    return (
        "pub "
        + "\n".join(text)
        + "\n"
        + name
        + left_
        + " = native_laws."
        + name
        + right
    )


clauses = [(n, [n + " : " + t]) for n, t, _ in CLAUSES]
written = {
    "TextLaws.antt": fill(
        LAWS,
        {
            "CLAUSE-FIELDS": "\n".join(
                "    pub " + read_as(t, "Text", "length")[0] for _, t in clauses
            ),
            "FIELDS": "\n".join(
                "    " + l
                for _, text in taken
                for l in (lambda t: ["pub " + t[0]] + t[1:])(
                    read_as(text, "Text", "length")
                )
            ),
        },
    ),
    "TextLemmas.antt": fill(
        LEMMAS,
        {
            "EXPLICIT-COUNT": str(len(made_explicit)),
            "EXPLICIT-NAMES": ", ".join("`" + n + "`" for n in made_explicit),
            "CLAUSE-PROOFS": "\n".join(
                "      " + n + " = " + p + ";" for n, _, p in CLAUSES
            ),
            "PROOFS": "\n".join("      " + n + " = L." + n + ";" for n, _ in taken),
            "CLAUSE-EXPORTS": "\n\n".join(export(n, t) for n, t in clauses),
            "EXPORTS": "\n\n".join(export(n, t) for n, t in taken),
        },
    ),
}
stale = []
for name, text in written.items():
    path = root + "/lib/native-text/src/" + name
    if not check:
        write(path, text)
    elif not same_words(open(path, encoding="utf-8").read(), text):
        stale.append(path)
if stale:
    sys.exit(
        "not what tools/carry-text/carry_text.py writes (run it, do not edit them by hand): "
        + " ".join(stale)
    )
print(
    "carried %d (%d with arguments made explicit) and %d clauses; left %d in the blocks that were read"
    % (len(taken), len(made_explicit), len(CLAUSES), len(left))
)
if "--names" in sys.argv:
    print(" ".join(names))
