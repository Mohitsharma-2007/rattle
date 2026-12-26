#!/usr/bin/env python3
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

"""Writes lib/native/src/Laws.antt and Nat.antt, whole, from the SIGNATURES of lib/src/Nat.antt.

Run from the antt folder: python3 tools/carry-nat/carry_nat.py [--check] [ANTT-DIR]. See README.md beside this file.
Run `antt fmt` on what it writes. With --check it writes nothing, and exits 1 if either file has other words than it would write.
A `pub` signature is taken when it has no universe level of its own, its name is not in NOT_LEMMAS or BY_HAND, and every
word of it is a binder of its own or stands in VOCABULARY. Its text after the marks goes, unchanged, into a field of the
record CoreNatLaws, and into the export with only the binders that EXPLICIT names made explicit; no proof is read or copied.
"""

import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
sys.dont_write_bytecode = True  # nothing is written into the tree that holds this tool
try:
    from ..antt_lines import same_words, unbroken, write
except ImportError:  # run by its path
    from antt_lines import same_words, unbroken, write

args = sys.argv[1:]
# An unknown flag must not be dropped: a mistyped --check would then write the files it meant to check.
if any(a.startswith("--") and a != "--check" for a in args) or sum(
    not a.startswith("--") for a in args
) > 1:
    sys.exit(__doc__)
check = "--check" in args
args = [a for a in args if a != "--check"]
root = args[0] if args else "."
lines = unbroken(open(root + "/lib/src/Nat.antt", encoding="utf-8").read()).split("\n")

# what the structure NatStr, the section of Laws.antt and the imports give a meaning to
VOCABULARY = set(
    "ℕ zero suc pred one two three + * - / % ^ min max ≤ < ∣ ≡ ≢ ¬ ⊎ × ↔ ∨₁ IsProp IsSet → : ( ) { }".split()
)
# definitions, not statements: each has its native counterpart (README.md)
NOT_LEMMAS = set(
    "one two three ◌+◌ mul_f ◌*◌ pred ◌-◌ ◌^◌ min max ◌%◌ ◌/◌ ◌<◌ ◌∣◌ Fin".split()
)
# Bridge.antt proves it: the equivalence of the two orders needs it
BY_HAND = {"le_prop"}
# Lemmas whose std signature does not determine an argument over the native operations, with the implicit
# arguments the refusal names: each stands only under a native *, / or % (a ∣ b unfolds to a path to a * c), which is
# opaque, and antt does not infer an implicit from under a call that cannot compute. The export takes
# them explicitly, in their places; at a use `_` fills them in. One missing here makes the check of lib/native fail.
EXPLICIT = {
    "dvd_trans": "a",
    "dvd-mul_left_of_dvd": "a",
    "dvd-mul_right_of_dvd": "a",
    "dvd-add": "a",
    "dvd-add_iff_right": "k",
    "dvd-add_iff_left": "k",
    "dvd_of_mul-dvd-mul_left": "m",
    "dvd_of_mul-dvd-mul_right": "m",
    "dvd-sub": "k",
    "dvd-sub_iff_right": "m",
    "dvd-sub_iff_left": "m",
    "mul-dvd-mul": "a c",
    "mul-dvd-mul_left": "b",
    "mul-dvd-mul_right": "a",
    "dvd-mod_iff": "k",
    "mod-eq-zero_of_dvd": "m",
    "dvd_of_mod-eq-zero": "m",
    "dvd_iff_mod-eq-zero": "m",
    "emod_pos_of_not-dvd": "a",
    "mul-div_cancel'": "n",
    "div-mul_cancel": "n",
    "mod-mod_of_dvd": "c",
    "mul-div_assoc": "k",
}
# std's own clauses, which hold there by computation and so have no lemma in std.Nat (Lean's names: Nat.add_zero,
# Nat.add_succ, …). The native +, * and - recurse otherwise, so over the native numbers add-zero, add-suc, mul-zero,
# mul-suc and sub-suc do NOT hold by computation and need these lemmas. The others hold by computation on both sides
# (the native min and max have std's clauses): they are here so that each operation's clauses are all to be had by name.
CLAUSES = [
    ("add-zero", "(n : ℕ) → n + zero ≡ n", "λ n. refl"),
    ("add-suc", "(n m : ℕ) → n + suc m ≡ suc (n + m)", "λ n m. refl"),
    ("mul-zero", "(n : ℕ) → n * zero ≡ zero", "λ n. refl"),
    ("mul-suc", "(n m : ℕ) → n * suc m ≡ n * m + n", "λ n m. refl"),
    ("sub-zero", "(n : ℕ) → n - zero ≡ n", "λ n. refl"),
    ("sub-suc", "(n m : ℕ) → n - suc m ≡ pred (n - m)", "λ n m. refl"),
    ("pow-zero", "(n : ℕ) → n ^ zero ≡ one", "λ n. refl"),
    ("pow-suc", "(n m : ℕ) → n ^ suc m ≡ n ^ m * n", "λ n m. refl"),
    ("zero-min", "(m : ℕ) → min zero m ≡ zero", "λ m. refl"),
    ("zero-max", "(m : ℕ) → max zero m ≡ m", "λ m. refl"),
    ("suc-max-suc", "(n m : ℕ) → max (suc n) (suc m) ≡ suc (max n m)", "λ n m. refl"),
]

# one, two and three are definitions on all three sides. The extension's are `abbrev`. Those of Laws.antt are not, so a
# declaration of Nat.antt whose type mentions some names the greatest of them on its `unfolding` line. That is enough:
# in Laws.antt each numeral's own line names the one below it.
NUMERALS = ["one", "two", "three"]

taken, left, marks = [], [], {}
for i, line in enumerate(lines):
    m = re.match(
        r"^((?:unfoldable |abbrev )*)(pub )?([^\s-][^\s]*)( \{[^}]*\})? : ", line
    )
    if not m:
        continue
    text = [line[len(m.group(1)) + len(m.group(2) or "") :]]
    k = i + 1
    while k < len(lines) and lines[k].startswith("    "):
        text.append(lines[k])
        k += 1
    name = m.group(3)
    marks[name] = m.group(1)
    if not m.group(2) or name in NOT_LEMMAS or name in BY_HAND:
        continue
    joined = " ".join(text)
    binders = {v for b in re.findall(r"[({]([^(){}:]+) : ", joined) for v in b.split()}
    words = re.sub(r"[(){}]", r" \g<0> ", joined).split()[2:]
    foreign = [w for w in words if w not in VOCABULARY and w not in binders]
    (left if foreign or m.group(4) else taken).append((name, text))
made_explicit = [n for n, _ in taken if n in EXPLICIT]
assert len(made_explicit) == len(EXPLICIT), (
    "EXPLICIT names lemmas that are not carried: "
    + " ".join(set(EXPLICIT) - set(made_explicit))
)

LAWS = """-- What `native.Nat` carries from std's ℕ to the native numbers: STATEMENTS, read over the operations of any
-- structure N of `Str`'s kind instead of ℕ's. No proof stands here. First the clauses of std's definitions, which
-- hold there by computation and have no lemma; then the lemmas of `std.Nat` that this vocabulary can state, each
-- under its own name and in its own words. (`zero-le` and `suc-le-suc` are not among them: they are the order's constructors.)
-- WRITTEN BY A PROGRAM, all of it, from the signatures of lib/src/Nat.antt: tools/carry-nat/carry_nat.py.
from std.Path use ◌≡◌
from std.Logic use ◌≢◌, ◌⊎◌, ◌↔◌, ◌∨₁◌
from native.Str use NatStr, NatType

mod _ (N : NatType) where
  abbrev pub ℕ : Type 0
  ℕ = N.0

  abbrev pub str : NatStr ℕ
  str = N.1

  open str use zero, suc, pred, ◌+◌, ◌*◌, ◌-◌, ◌/◌, ◌%◌, ◌^◌, min, max, ◌≤◌

  unfoldable pub one : ℕ
  one = suc zero

  unfoldable pub two : ℕ
  unfolding one
  two = suc one

  unfoldable pub three : ℕ
  unfolding two
  three = suc two

  infix 50 ◌<◌ ◌∣◌
  abbrev pub ◌<◌ : ℕ → ℕ → Type 0
  n < m = suc n ≤ m

  abbrev pub ◌∣◌ : ℕ → ℕ → Type 0
  a ∣ b = ∥ ((c : ℕ) × (b ≡ a * c)) ∥₁

  pub record CoreNatLaws : Type 0 where
    -- std's clauses
@CLAUSE-FIELDS@
    -- std's lemmas
@FIELDS@
"""

NAT = """-- std's lemmas about ℕ (`std.Nat`), for the native numbers of the `nat` extension, each under
-- std's own name and with std's own statement. None is proved again. std's ℕ with its operations and its
-- order is a point of `Str`'s `NatType`, the native numbers with theirs are another, `from_ℕ` is an equivalence
-- and a homomorphism (`Bridge`, `DivMod`), so by the structure identity principle (std's `Sip`) the two
-- points are EQUAL, and ONE `subst` along that path carries the record of all the lemmas. Each lemma below is a projection
-- of what arrives.
--
-- To USE a lemma here, at numerals of any size, translates nothing: its statement speaks of the native operations
-- alone, and a proof is not run when it is applied, nor when it sits in a pair or under a constructor
-- (`Examples`). To RUN one does go through unary numbers. That happens when the value of a `subst` along it is asked
-- for by `refl`, in a family that computes on the number: for `add_comm` that took four times the steps of std's own
-- proof at std's ℕ, which grow with the square of the numbers. It also happens when conversion has to compare two
-- different proofs of one fact: at large numerals use `le_prop` there.
--
-- In @EXPLICIT-COUNT@ lemmas an argument that std makes implicit is explicit (two in `mul-dvd-mul`), because antt cannot infer it over
-- the native operations (the program's `EXPLICIT` says why). At a use write `_` for it, as in `dvd_trans _ h k`.
-- They are: @EXPLICIT-NAMES@.
--
-- Checked under `--allow-native-ext nat`. WRITTEN BY A PROGRAM, all of it, from the signatures of
-- lib/src/Nat.antt: tools/carry-nat/carry_nat.py. Change the program, not this file.
from Prim.Native.Nat use
    ℕ, zero, suc, one, two, three, pred, ◌+◌, ◌*◌, ◌-◌, ◌/◌, ◌%◌, ◌^◌, min, max, ◌≤◌, ◌<◌, ◌∣◌
from std.Path use ◌≡◌, refl, subst
from std.Logic use ◌≢◌, ◌⊎◌, ◌↔◌, ◌∨₁◌
use std.Nat as M
from std.Sip use sip
from native.Bridge use
    ℕ≃, to_ℕ-pred, to_ℕ-+, to_ℕ-*, to_ℕ--, to_ℕ-^, to_ℕ-min, to_ℕ-max, from_hom₁, from_hom₂, le≃
from native.DivMod use from_ℕ-/, from_ℕ-%
from native.Str use NatType, IsNatHom, nat_univalent
from native.Laws use CoreNatLaws
from native.Laws use one as one', two as two', three as three'
from native.Str use NatStrEquiv

-- the two points
abbrev pub Mathlibℕ : NatType
Mathlibℕ = (
  M.ℕ,
  record {
    zero = M.zero;
    suc = M.suc;
    pred = M.pred;
    ◌+◌ = M.◌+◌;
    ◌*◌ = M.◌*◌;
    ◌-◌ = M.◌-◌;
    ◌/◌ = M.◌/◌;
    ◌%◌ = M.◌%◌;
    ◌^◌ = M.◌^◌;
    min = M.min;
    max = M.max;
    ◌≤◌ = M.◌≤◌;
  },
)

abbrev pub Nativeℕ : NatType
Nativeℕ = (
  ℕ,
  record {
    zero = zero;
    suc = suc;
    pred = pred;
    ◌+◌ = ◌+◌;
    ◌*◌ = ◌*◌;
    ◌-◌ = ◌-◌;
    ◌/◌ = ◌/◌;
    ◌%◌ = ◌%◌;
    ◌^◌ = ◌^◌;
    min = min;
    max = max;
    ◌≤◌ = ◌≤◌;
  },
)

pub from_ℕ_hom : IsNatHom Mathlibℕ Nativeℕ ℕ≃
unfolding ℕ≃
from_ℕ_hom =
    record {
      zero_hom = refl;
      suc_hom = λ x. refl;
      pred_hom = from_hom₁ M.pred pred to_ℕ-pred;
      add_hom = from_hom₂ M.◌+◌ ◌+◌ to_ℕ-+;
      mul_hom = from_hom₂ M.◌*◌ ◌*◌ to_ℕ-*;
      sub_hom = from_hom₂ M.◌-◌ ◌-◌ to_ℕ--;
      div_hom = from_ℕ-/;
      mod_hom = from_ℕ-%;
      pow_hom = from_hom₂ M.◌^◌ ◌^◌ to_ℕ-^;
      min_hom = from_hom₂ M.min min to_ℕ-min;
      max_hom = from_hom₂ M.max max to_ℕ-max;
      le_hom = le≃;
    }

-- so they are equal
pub Mathlibℕ≡Nativeℕ : Mathlibℕ ≡ Nativeℕ
unfolding NatStrEquiv
Mathlibℕ≡Nativeℕ = sip nat_univalent Mathlibℕ Nativeℕ (ℕ≃, from_ℕ_hom)

-- std's lemmas, by name
pub mathlib_laws : CoreNatLaws Mathlibℕ
@LAWS-UNFOLDING@
mathlib_laws =
    record {
@CLAUSE-PROOFS@
@PROOFS@
    }

-- and the one step that carries them
pub native_laws : CoreNatLaws Nativeℕ
native_laws = subst CoreNatLaws Mathlibℕ≡Nativeℕ mathlib_laws

@CLAUSE-EXPORTS@

@EXPORTS@
"""


def fill(template, parts):
    for key, value in parts.items():
        template = template.replace("@" + key + "@", value)
    return template


def wrapped(names, width=118):
    """The names with commas, broken into comment lines; the first line continues the template's."""
    out, line = [], "-- They are:"
    for i, n in enumerate(names):
        word = " `" + n + "`" + ("," if i + 1 < len(names) else "")
        if len(line) + len(word) > width:
            out.append(line)
            line = "--"
        line += word
    out.append(line)
    return "\n".join(out)[len("-- They are: ") :]


def numerals(texts):
    """The numerals up to the greatest that one of the signatures mentions: `two` is `suc one`."""
    words = set(
        re.sub(r"[(){}]", " ", " ".join(l for text in texts for l in text)).split()
    )
    return NUMERALS[
        : max((i + 1 for i, n in enumerate(NUMERALS) if n in words), default=0)
    ]


def unfolding(names):
    return "unfolding " + " ".join(names) + "\n" if names else ""


def explicit(name, text):
    """The signature with the arguments of EXPLICIT[name] explicit, each in its place, and the clause that hands them on."""
    want = EXPLICIT[name].split()
    head, rest = text[0][: len(name) + 3], text[0][len(name) + 3 :]
    groups, left, right = [], [], []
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
            left.append(v if shown else "{" + v + "}")
            right.append(" " + v if m.group(1) == "(" else " {" + v + " = " + v + "}")
            want = [w for w in want if w != v]
        arrow = m.group(4)
    binders = " ".join(
        ("(%s : %s)" if s else "{%s : %s}") % (" ".join(vs), ty) for s, vs, ty in groups
    )
    return (
        [head + binders + (" → " if arrow else " ") + rest] + text[1:],
        " " + " ".join(left),
        "".join(right),
    )


def export(name, text):
    line = unfolding([n + "'" for n in numerals([text])[-1:]])
    left = right = ""
    if name in EXPLICIT:
        text, left, right = explicit(name, text)
    return (
        "pub "
        + "\n".join(text)
        + "\n"
        + line
        + name
        + left
        + " = native_laws."
        + name
        + right
    )


clauses = [(n, [n + " : " + t]) for n, t, _ in CLAUSES]
everywhere = numerals([t for _, t in clauses + taken])
written = {
    "Laws.antt": fill(
        LAWS,
        {
            "CLAUSE-FIELDS": "\n".join("    pub " + t[0] for _, t in clauses),
            "FIELDS": "\n".join(
                "    " + l for _, text in taken for l in ["pub " + text[0]] + text[1:]
            ),
        },
    ),
    "Nat.antt": fill(
        NAT,
        {
            "EXPLICIT-COUNT": str(len(made_explicit)),
            "EXPLICIT-NAMES": wrapped(made_explicit),
            # (std's own numerals too, where std.Nat does not mark them `abbrev`)
            "LAWS-UNFOLDING": unfolding(
                [n + "'" for n in everywhere[-1:]]
                + ["M." + n for n in everywhere if "abbrev" not in marks[n]]
            ).rstrip("\n"),
            "CLAUSE-PROOFS": "\n".join(
                "      " + n + " = " + p + ";" for n, _, p in CLAUSES
            ),
            "PROOFS": "\n".join("      " + n + " = M." + n + ";" for n, _ in taken),
            "CLAUSE-EXPORTS": "\n\n".join(export(n, t) for n, t in clauses),
            "EXPORTS": "\n\n".join(export(n, t) for n, t in taken),
        },
    ),
}
stale = []
for name, text in written.items():
    path = root + "/lib/native/src/" + name
    if not check:
        write(path, text)
    elif not same_words(open(path, encoding="utf-8").read(), text):
        stale.append(path)
if stale:
    sys.exit(
        "not what tools/carry-nat/carry_nat.py writes (run it, do not edit them by hand): "
        + " ".join(stale)
    )
print(
    "carried %d (%d with arguments made explicit) and %d clauses; left %d: %s"
    % (
        len(taken),
        len(made_explicit),
        len(CLAUSES),
        len(left),
        " ".join(n for n, _ in left),
    )
)
