#!/bin/bash
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

# Runs the proving steps in ways that Bazel never would, and checks that each is refused. Then it
# checks what an author is told to write.
source "$(dirname "$0")/steps.sh"
hash_library=$(dirname "$0")/../../bazel/hash_library.sh
hashes=$LOGIC_HASHES
tracking=(--untracked)
logic=("${libraries[@]}")

run() {
  "$RATTLE" "$1" --crate-name app --library-crates app --threads 8 --output "$work/$1" "${logic[@]}" --logic-hashes "$hashes" "${tracking[@]}" "${@:2}"
}

step() {
  run "$@" "$work/main.rt"
}

# Takes the words that the error has, and then the theorem step's options.
refused() {
  if ! fails step theorem --contracts "$work/contracts" "${@:2}" || ! grep -q "$1" "$work/errors"; then
    echo "expected an error with: $1"
    cat "$work/errors"
    exit 1
  fi
}

echo 'fn main() -> u8 ensures { result ≡ result } { 7 }' > "$work/main.rt"
step contracts
refused "no function's name starts with" --only nothing

echo 'fn main() -> u8 ensures { result ≡ 3 } { 7 }' > "$work/main.rt"
refused "out of date"

echo 'fn main() -> u8 requires { ⊥ } { 7 } fn other() {}' > "$work/main.rt"
step contracts
refused "may have only" --only other

# However a crate imports its own variant from its types, a clause spells the fields in order. A comment imports nothing.
for spelling in 'Rattle.app.types use '{'Oblong }; Oblong','Shape }; Shape.Oblong','Other, Shape as S }; S.Oblong'} \
  'std.List use map {- lists, types, more -} }; types.Oblong'; do
  echo "ghost { from ${spelling% *} enum Shape { Oblong { width: u8, height: u8 } } enum Other { Dot }
    fn f(width: u8, height: u8) -> Shape ensures { result ≡ ${spelling##* } height width } { Shape::Oblong { width, height } }
    fn main() {}" > "$work/main.rt"
  step contracts
  refused 'named fields in order, as in `Oblong width height`'
done
# That message also says how to name a function of the specs that is called like a variant.
refused "named like a variant has to be imported"

# A path through a module of the specs leads to that module's function, unless the module is the type's.
printf 'from Prim.Native.Nat use ℕ\nfrom std.Path use ◌≡◌\nabbrev pub Oblong : ℕ → ℕ → Type 0\nOblong a b = a ≡ a\n' > "$work/Sizes.antt"
printf 'pub mod Sizes\npub use Rattle.app.specs.Sizes as sizes\npub from Rattle.app.types use Shape as shape\n' > "$work/Specs.antt"
specs=(--antt "Lib.antt=$work/Specs.antt" --antt "Sizes.antt=$work/Sizes.antt")
shape='enum Shape { Oblong { width: u8, height: u8 } } fn main() {}'
echo "fn f(a: u8, b: u8) requires { specs.sizes.Oblong a b } {} $shape" > "$work/main.rt"
step contracts "${specs[@]}"
step theorem --contracts "$work/contracts"
echo "fn f(it: &Shape, width: u8, height: u8) requires { it.now ≡ specs.shape.Oblong height width } {} $shape" > "$work/main.rt"
step contracts "${specs[@]}"
refused "named fields in order"

# Takes a clause, and the advice that its error has.
advised() {
  echo "struct Dot; enum Shape { Dot, Line } fn f() requires { $1 } {} fn main() {}" > "$work/main.rt"
  step theorem 2> "$work/errors" || true
  grep -qF -- "$2" "$work/errors" || { cat "$work/errors"; exit 1; }
}
advised '(it : types.Dot) → ⊤' 'the type is `Dot-Type`'
advised 'List types.Dot' 'the type is `Dot-Type`'
advised 'get_elem? [ 1 ] 0 ≡ None' 'from native.List use get_elem?'

# Takes a crate's source, and the words of its error.
not_imported() {
  echo "$1 fn main() {}" > "$work/main.rt"
  if step contracts 2> "$work/errors" || ! grep -qF "$2" "$work/errors"; then
    echo "expected an error with: $2"
    cat "$work/errors"
    exit 1
  fi
}

# An import names no crate's proofs, by any spelling, and only the generics that are bound where it stands.
not_imported 'ghost { use Rattle.app.crate.proofs };' 'an import can name only `Rattle'
not_imported 'ghost { use «Rattle».app.contracts };' 'an import can name only `Rattle'
not_imported 'ghost { use Rattle-app-contracts as it };' 'expected one import'
not_imported 'trait T { ghost size: { ℕ }; ghost { use M size as it }; }' 'no member or field'
not_imported 'trait T<const N: i8> { ghost { use M N as it }; }' 'a signed or'
not_imported 'ghost { use M {m} as it }; fn f<level m>() {}' 'only the levels of the trait or impl'
not_imported 'trait T<A> { ghost { use M {A + 1} as it }; fn f() { fn g<level A>() {} } }' 'only the levels of the trait or impl'
not_imported 'struct S<const N: u8>; impl<const r#move: u8> S<r#move> { ghost { use M move as it }; }' 'a name with `r#`'
not_imported 'trait T { const r#true: u8; ghost { use M true as it }; }' 'a name with `r#`'
not_imported 'trait T<level m> { ghost { use M {m} as it }; fn f() { fn g<level m>() {} } }' 'hides one that an import'

# An import's terms see nothing of a function or an inner scope, and they get a clause's checks.
printf 'mod specs (A : Type 0) (given : A) where\nabbrev pub it : A\nit = given\n' > "$work/Specs.antt"
not_given() {
  echo "ghost { from Rattle.app.specs $1 use it }; $2 fn main() {}" > "$work/main.rt"
  step theorem --spec "Lib.antt=$work/Specs.antt" 2> "$work/errors" || true
  grep -qF "$3" "$work/errors" || { cat "$work/errors"; exit 1; }
}
not_given 'ℕ n' 'fn f(n: u8) requires { it ≡ 1 } {}' '`n` is not in scope'
not_given 'ℕ N' 'fn f<const N: u8>() requires { it ≡ 1 } {}' '`N` is not in scope'
not_given 'ℕ (suc 0)' 'mod m { ghost { from Prim.Native.Nat use suc }; fn f() requires { it ≡ 1 } {} }' '`suc` is not in scope'
not_given 'ℕ 1 + 1' 'fn f() requires { it ≡ 2 } {}' 'in parentheses'
not_given 'types.E (types.V 1 2)' 'enum E { V { a: u8, b: u8 } } fn f() requires { it ≡ it } {}' 'named fields in order'
not_given '(types.S → ℕ) (λ s. s.t.0)' 'struct S { t: ((u8, u8),) } fn f(s: S) -> S requires { it s ≡ 1 } { s }' 'tuple of one'

# A raw name hides an import of its bare form.
printf 'from Prim.Native.Nat use ℕ\nabbrev pub move : ℕ\nmove = 7\n' > "$work/Specs.antt"
for header in 'f(r#move: u8)' 'f<const r#move: u8>()'; do
  echo "ghost { from Rattle.app.specs use move }; fn $header -> u8 ensures { result ≡ move } { 7 } fn main() {}" > "$work/main.rt"
  fails step theorem --spec "Lib.antt=$work/Specs.antt"
  grep -qF '`move` is not in scope' "$work/errors"
done

# A crate's own `>` neither replaces the prelude's nor gives way to it.
printf 'from Prim.Native.Nat use ℕ\ninfix 50 ◌>◌\nabbrev pub ◌>◌ : ℕ → ℕ → Type 0\n_ > _ = ⊥\n' > "$work/Specs.antt"
echo 'ghost { from Rattle.app.specs use ◌>◌ }; fn main() ensures { 1 > 0 } {}' > "$work/main.rt"
fails step theorem --spec "Lib.antt=$work/Specs.antt"
grep -qF "already has a meaning here" "$work/errors"

# The dialect makes a method of a trait's constant.
echo 'mod m { #![dialect(Rust)] pub trait Wide { const BYTES: u8; } }
  fn f<T: m::Wide>() -> u8 ensures { result ≡ T-Wide.BYTES } { T::BYTES } fn main() {}' > "$work/main.rt"
fails step theorem
grep -qF '`BYTES` is a method' "$work/errors"

# A macro's argument is part of the contract that it writes, and a pattern would ignore it.
rules='macro_rules! m { ($n:literal) => { fn main() -> u8 ensures { result ≡ $n } { 7 } }; }'
echo "$rules m!(7);" > "$work/main.rt"
step contracts
step expand
grep -qF '{ result ≡ $n } /* $n = 7 */' "$work/expand"

echo "$rules m!(3);" > "$work/main.rt"
refused "out of date"

echo "${rules/'result ≡ $n'/'elim (Some result) [ Some $n ↦ ⊤ | _ ↦ ⊥ ]'} m!(3);" > "$work/main.rt"
fails step contracts
grep -q "match anything" "$work/errors"

# Erasing a doc comment leaves each argument with its contract.
echo "${rules/'$n:literal) => {'/'#[$doc:meta] $n:literal) => { #[$doc]'} m!(/** Seven. */ 7);" > "$work/main.rt"
step expand
grep -qF '{ result ≡ $n } /* $n = 7 */' "$work/expand"

# A rename changes the program, so the last run's files and caches don't prove it. Only a .rs root is unconfined.
echo 'mod io; fn main() -> u8 { io::anything() }' > "$work/main.rs"
echo '#[unconfined] pub fn anything() -> u8 { 7 }' > "$work/io.rt"
run contracts "$work/main.rs"
run theorem --contracts "$work/contracts" "$work/main.rs"

mv "$work/main.rs" "$work/main.rt"
refused "out of date"
step contracts
refused "may do any IO"

# A theorem step that checks the contracts itself has to repeat the last errors. Takes its options.
same_in_one_step() {
  if step theorem "$@" 2> "$work/again" || ! diff "$work/errors" "$work/again"; then
    echo "expected the same errors with no contracts step"
    exit 1
  fi
}

# Takes a crate's source, and then words that its theorem's errors have.
told() {
  echo "$1" > "$work/main.rt"
  step contracts
  refused "$2" "${proofs[@]}"
  same_in_one_step "${proofs[@]}"
  for words in "${@:3}"; do
    if ! grep -qF -- "$words" "$work/errors"; then
      echo "expected an error with: $words"
      cat "$work/errors"
      exit 1
    fi
  done
}

proofs=()
told 'trait T { fn go(&self, f: fn(u8) -> u8); }
  fn new<X: T>(x: &X, f: &fn(u8) -> u8) {}' \
  "with the default contract" "main.rt:2"

told 'fn f(a: u8) -> u8 ensures { a < result } { if a == 0 { return 1; }
  a + 1
}' \
  "has goals that proofs/ doesn't answer" \
  "no longer known: if-a-eq0" \
  "goal returns-then-a-eq0, line 1" \
  "goal returns, line 2 : ⟦a < result⟧ where a = args.a, result = args.a + 1"

told 'fn f(a: u8) -> u8 { a / 2 + 1 }' "has goals that proofs/" "found 1 error"

echo 'mod Hidden' > "$work/Root.antt"
printf 'pub f : Unit {0}\nf = tt\n' > "$work/Below.antt"
refused 'pub f. in proofs.* export it' --antt "Lib.antt=$work/Root.antt" --antt "Hidden.antt=$work/Below.antt"

echo 'pub mod Invariants' > "$work/Root.antt"
echo > "$work/Below.antt"
refused 'take no .mod. line' --antt "Lib.antt=$work/Root.antt" --antt "Invariants.antt=$work/Below.antt"

told 'pub const HALF: f64 = 0.5; fn f() ensures { types.HALF ≡ types.HALF } {}' 'lacks .HALF., since'

told '#[total] fn f(a: u8) { if a > 0 { f(a - 1) } }
  mod f { fn size() {} }' 'use the name .f-size. for both' "main.rt:1" "main.rt:2"

# Each use builds this constant anew, and no proof shows that it gets the value that was computed.
told 'static N: u8 = 1; const A: [u8; 1] = [unsafe { *(&N as *const u8) }];
  fn f() ensures { types.A ≡ [ 1 ] } {}' "lacks .A., since"

# An inherited method is unconfined if its impl is, so it hides nothing from a confined caller.
told 'trait T { fn a(&self); fn b(&self) { self.a() } } impl T for u8 { #[unconfined] fn a(&self) {} }
  fn f(x: u8) { x.b() }' "may do any IO" "main.rt:2" "found 1 error"

# An unconfined impl can't meet a bound under clauses about IO.
told 'trait T { fn a(&self); } impl T for u8 { #[unconfined] fn a(&self) {} } fn keep<X: T>(_: &X) {}
  #[unconfined] fn f(x: u8) always io { io.log ≡ io.log } { keep(&x) }' "under clauses about IO" "found 1 error"

# A clause can't call a tactic that chooses a value, even under a name that specs/ gives it.
for passed in 'search as wanted' 'assumption as wanted' 'search as ◌!◌' 'simp as wanted'; do
  echo "pub from Prim use $passed" > "$work/Specs.antt"
  for path in specs Rattle.app.specs; do
    echo "fn f() -> u8 ensures { result ≡ $path.${passed##* } } { 9 }" > "$work/main.rt"
    fails step theorem --spec "Lib.antt=$work/Specs.antt"
    grep -qF "may not be called here" "$work/errors"
  done
done

# Rewriting chooses one too, for a lemma's side condition.
echo 'fn f() -> u8 ensures { let e : ℕ → (ℕ ↔ ⊤) = λ p. ((λ _. tt), (λ _. p)) in result ≡ simp e tt } { 9 }' > "$work/main.rt"
fails step theorem
grep -qF "not in scope" "$work/errors"

# A derived method that has no generated proof is reported at its type.
printf 'pub from RattleOwnership.Formula use ftrue\n' > "$work/Specs.antt"
echo '#[lang = "prelude"] mod prelude {} #[lang = "copy"] trait Copy {} #[lang = "owns"] unsafe trait Owns {}
#[lang = "drop"] trait Drop { fn drop(&mut self); }
struct Inner(u8); impl Drop for Inner { fn drop(&mut self) {} }
#[derive(Drop)] struct Outer(Inner);
unsafe impl Owns for Outer {
  ghost Value = { ℕ };
  ghost decode = { λ _ _. 0 };
  ghost definition = { record { owned = λ _ _. specs.ftrue; lent = λ _ _ _. specs.ftrue; pinned = None } };
}' > "$work/main.rt"
fails step theorem --spec "Lib.antt=$work/Specs.antt"
grep -A1 "defines its own ownership" "$work/errors" | grep "main.rt:4"

# Such a type has one law for `Copy`.
echo '#[lang = "prelude"] mod prelude {} #[lang = "copy"] trait Copy {} #[lang = "owns"] unsafe trait Owns {}
struct Own<T>(T); impl Copy for Own<u8> {} impl Copy for Own<u16> {}
unsafe impl<T> Owns for Own<T> {
  ghost Value = { ℕ };
  ghost decode = { λ _ _. 0 };
  ghost definition = { record { owned = λ _ _. specs.ftrue; lent = λ _ _ _. specs.ftrue; pinned = None } };
}' > "$work/main.rt"
step theorem --spec "Lib.antt=$work/Specs.antt" 2> "$work/errors" || true
grep -q "only one impl" "$work/errors"

told 'trait T<level m> { fn f(&self); } fn low<X: T<0>>(x: &X) {}
fn g<level k, X: T<k>>(x: &X) { low(x) }' "main.rt:2:33" '`app::low` needs `T` at level `0`, and gets it at `k`'

told 'fn h<level l, level m>() where l >= { m + 1 }, logic l {} fn g() { h() }' \
  "needs the logic's level to be at least .𝓁 + 1."

told 'fn h<level m, level n>() where n >= { m + 1 } {} fn g<level k>() { h::<k, 0>() }' \
  'needs a level of at least .k + 1., and is given .0.'

# A function pointer's type has no variance.
varies="a lifetime that varies inside a function's type"
told "fn f<'a>(get: fn() -> &'static u8) -> fn() -> &'a u8 { get }" "$varies"
told "fn g<'a>(_: fn() -> &'a u8, _: &'a u8) {} fn f(get: fn() -> &'static u8) { let a = 1; g(get, &a) }" "$varies"

# A path ends at a `pin` field.
told 'struct S<T>(pin T); fn g<T>(_: &pin mut T) {} fn f<T>(s: &pin mut S<S<T>>) { g(&pin mut s.0.0) }' \
  "to the field first"

# The arithmetic of a macro from the Rust dialect needs a proof where plain Rattle calls it.
told 'mod m { #![dialect(Rust)] #[macro_export] macro_rules! next { ($a:expr) => { $a + 1 } } }
fn f(a: u8) -> u8 { crate::next!(a) }' "has goals that proofs/" "goal next!overflow_add-result"

proofs=(--antt "Lib.antt=$work/Lib.antt")
echo 'pub from native.List use lengths as default_tactic' > "$work/Lib.antt"
told 'fn f(a: u8) -> u8 { let half = a / 2 + 1; half + a }' \
  "has goals that its tactic doesn't prove" "goal overflow_add-result, line 1" "found 1 error" \
  "if a goal is false, fix the code"

echo 'pub from native.List use lengths as m-default_tactic' > "$work/Lib.antt"
told 'mod m { fn f(a: u8) -> u8 { a / 2 + 1 } } fn g(a: u8) -> u8 { a / 2 + 1 }' \
  '`g` has goals that proofs/' "found 1 error"

# proofs/ may answer a function that `--only` skips. That answer is checked, but no other is asked for.
answer_g() {
  printf 'from RattleGenerated.Prelude use ThisTarget\nmod proofs ⦃this_target : ThisTarget⦄ where\nuse Rattle.app.crate.needs as needs\n%s\n' \
    "pub g-$1 {𝓁} : needs.g-$1-goal {𝓁}"$'\n'"g-$1 = λ known. omega" > "$work/Lib.antt"
}

answer_g overflow_add-half
told 'fn f() {} fn g(a: u8) -> u8 { let half = a / 2 + 1; half + a }' "goal overflow_add-result"
step theorem --contracts "$work/contracts" "${proofs[@]}" --only f

answer_g overflow_add-result
refused "omega" "${proofs[@]}" --only f
proofs=()

# It may also answer the goal of a type that only skipped functions use.
echo 'struct Pair<T> { item: T, n: u8, ghost small: { n < 10 } }
fn f() {} fn g<T>(pair: &Pair<T>) -> u8 { pair.n }' > "$work/main.rt"
cat > "$work/Invariants.antt" << 'END'
from RattleGenerated.Prelude use ThisTarget
mod invariants ⦃this_target : ThisTarget⦄ where
from Rattle.app.crate.given use Pair-is_parametric-goal

pub Pair-is_parametric {𝓁} : Pair-is_parametric-goal {𝓁}
Pair-is_parametric _ _ _ _ _ = (λ it. it, λ it. it)
END
step contracts
step theorem --contracts "$work/contracts" --antt "Invariants.antt=$work/Invariants.antt" --only f

told 'struct Twins<T> { one: T, other: T, n: u8, ghost same: { one ≡ other } }
fn g<T>(twins: &Twins<T>) -> u8 { twins.n }' "Twins-is_parametric"

told 'macro_rules! twice { ($x:expr) => {{ let a = $x; a + a }} }
fn f(a: u8) -> u8 {
  let b = twice!(a);
  b + 1
}' \
  "main.rt:2:1" \
  "goal twice!overflow_add-b, line 3" \
  "goal overflow_add-result, line 4"

told 'macro_rules! hidden { () => { a } }
fn f(hidden!(): u8, hidden!(): u8, a: u8) { prove! { a ≡ 1 }; }' \
  "args : { a! : ℕ; a!2 : ℕ; a : ℕ; }"

told 'macro_rules! hidden { () => { let b = 1u8; } }
fn f() { hidden!();
  prove! { b ≡ 1 }; }' \
  "main.rt:3:12"

told 'fn f(a: u8) -> (u8, u8) { (a, a) }' "its proof needs .core."

# The same, for an error in the contracts step. It also takes the crate's specs.
told_early() {
  echo "$1" > "$work/main.rt"
  printf '%b' "${3:-}" > "$work/Specs.antt"
  if ! fails step contracts --antt "Lib.antt=$work/Specs.antt" || ! grep -q "$2" "$work/errors"; then
    echo "expected an error with: $2"
    cat "$work/errors"
    exit 1
  fi
  same_in_one_step --spec "Lib.antt=$work/Specs.antt"
}

told_early 'pub fn f(a: u8) requires { a ≡ true } {} fn g() { f(1) }' "is not a constructor"
told_early 'pub fn f() ensures { specs.P } {}' "the numeral" 'pub P : Type 0\nP = 3\n'
told_early 'fn f() {}' "this hole needs" 'P : Type 0\nP = ?\n'
told_early 'pub unsafe trait Pool { ghost id: { ℕ }; }' "each ghost member of an .unsafe trait."

# An operator from the specs can't rewrite `main`'s triple.
echo 'from RattleGenerated.Logic.OneTriple use MainRule
infix 4 ◌⋀◌
abbrev pub ◌⋀◌ {𝓁} : MainRule {𝓁} → Type 0 → MainRule {𝓁}
◌⋀◌ it _ = record it { ensures = λ _ _. Unit {0} }' > "$work/Specs.antt"
echo 'ghost { from Rattle.app.specs use ◌⋀◌ };
fn main() -> u8 spec { λ run. total (λ _. panics_only_if ⊥) (λ _. ⊤) run (λ _ result. result ≡ 1) ⋀ ⊤ } { 0 }' > "$work/main.rt"
fails step theorem --spec "Lib.antt=$work/Specs.antt"
grep -q "no operator around it" "$work/errors"

# Two of a returned type's traits have one name, counting supertraits.
shapes='pub mod flat { pub trait Shape { ghost sides: { ℕ } = { 3 }; } }
pub mod deep { pub trait Shape { ghost faces: { ℕ } = { 4 }; } }
pub trait Solid: deep::Shape {}
impl flat::Shape for u8 {} impl deep::Shape for u8 {} impl Solid for u8 {}'
sides='ensures { result-Shape.sides ≡ 3 } { 0u8 }'
told "$shapes pub fn f() -> impl flat::Shape + Solid $sides" "could mean several bounds"
told "$shapes pub fn f() -> impl flat::Shape + deep::Shape + Solid $sides" "could mean several bounds"
told "$shapes use deep::Shape; use flat::Shape as Plane; pub fn f() -> impl Plane + Solid + Shape $sides" "could mean several bounds"

# A variant can't pass for a number of its name in `types`, even one that a macro declares in a body.
hiding='macro_rules! trace { () => { { enum Hidden { OLD, NEW } } }; }' same='types.OLD ≡ types.NEW'
told "$hiding const OLD: u8 = 2; const NEW: u8 = 2; fn f() ensures { $same → ⊥ } { trace!(); }" "both a variant and a constant"
told "$hiding mod m { pub static OLD: u8 = 2; pub static NEW: u8 = 2; } use m::*; fn f() ensures { $same → ⊥ } { trace!(); }" "both a variant and a constant"
hiding='macro_rules! trace { () => { { enum Hidden { VERSION } } }; }'
told "$hiding const VERSION: u8 = 2; fn f() -> u8 ensures { types.VERSION ≡ 2 → result ≡ 1 } { trace!(); 0 }" "both a variant and a constant"
told_early "$hiding static VERSION: u8 = 2; struct S { n: u8, ghost one: { types.VERSION ≡ 2 → n ≡ 1 } } fn f() { trace!(); }" "both a variant and a constant"

# Two impls share each of these names, so it could mean either's constant.
unnamed() {
  told_early "$2 fn main() -> u8 ensures { result ≡ types.$1 } { 2 }" "has no .$1. that can be named"
}
unnamed impl-T-for-S-K 'trait T { const K: u8 = 1; } struct S; impl T for &S { const K: u8 = 2; } impl T for S {}'
unnamed impl-W-1-K 'struct W<const N: i8>; impl W<-1> { const K: u8 = 2; } impl W<1> { const K: u8 = 1; }'
unnamed impl-T-for-S-f-block-1-K 'trait T { fn f() -> u8; } struct S;
  impl T for &S { fn f() -> u8 { const K: u8 = 2; K } } impl T for S { fn f() -> u8 { const K: u8 = 1; K } }'

digit='struct Digit { n: u8, ghost small: { n < 10 } } const fn digit(n: u8) -> Digit requires { n < 10 } { Digit { n } }'
told "pub $digit pub const BIG: Digit = digit(30);" "invariants of its values" "pub BIG-constant-value-invariants"

# A static that breaks its invariant is reported once, where it is written. The other error is `digit`'s goal.
told "$digit
static BIG: Digit = digit(30);
fn f() -> &'static Digit { &BIG } fn g() -> &'static Digit { &BIG }" "invariants of its values" "main.rt:2:1" "found 2 errors"

echo 'pub const TABLE: [u8; 1] = [1];' > "$work/main.rt"
step contracts
echo 'pub const TABLE: [u8; 1] = [2];' > "$work/main.rt"
refused "out of date"

told_early 'fn main() -> u8 ensures { (P : ℕ → Type 0) → P 7 → P result } { 7 }' "where l >= 1, logic l"

# An open level is reported once, at the text that leaves it open.
told_early 'fn main() -> u8
  always io { Unit } { 7 }' "level open, so write it"
grep -q "main.rt:2:" "$work/errors"
grep -q "found 1 error" "$work/errors"
told 'fn f() {
  prove! { Unit }; }' "level open, so write it" "main.rt:2:"

told_early 'const A: u8 = { prove! { ⊥ }; 1 };' "can't have a .prove!"
told_early 'const A: u8 = 255 + 1;' "computing this constant faulted"
told 'macro_rules! hidden { () => { b } } pub fn f(hidden!(): u8) requires { b ≡ 1 } {}' "each parameter must be a name"

closures='#[lang = "prelude"] mod prelude {}
  #[lang = "copy"] trait Copy {}
  #[lang = "drop"] trait Drop { fn drop(&mut self); }
  #[lang = "fn"] trait Fn<A> { type Output; ghost pre: { Self → A → Type 0 }; fn call(&self, arguments: A) -> Self::Output; }
  #[lang = "fn_mut"] trait FnMut<A> { type Output; fn call_mut(&mut self, arguments: A) -> Self::Output; }
  #[lang = "fn_once"] trait FnOnce<A> { type Output; fn call_once(self, arguments: A) -> Self::Output; }'
told "$closures"'
  const A: u8 = { let one = || -> u8 ensures { result ≡ 2 } { 1 }; 1 };' \
  "nothing would check its clauses" "main.rt:7"
told "$closures"'
  const A: (u8, u8) = { let max = 1u8; let one = || -> u8 requires { max ≡ min } { 1 }; (max, 2) };' \
  "is not in scope" "main.rt:7"

told 'fn f(mut n: u8) -> u8 ensures { result < 9 } { while n > 9 { n = n / 2; } n }' \
  "each loop's invariant is ⊤ until Invariants.antt gives these" \
  "given loop-n" "goal returns"

told '#[total] fn f(again: bool) { if again { g() } } #[total] fn g() { f(false) }' \
  "so it needs a size" 'may call `g`, which leads back' "abbrev pub f-size" "abbrev pub g-size"

told 'fn f(n: usize) -> *const u16 { n as *const u16 }' \
  "no proof can be generated yet for a cast from a number to a pointer" \
  "main.rt:1:32" "f-by_hand"

for used in 'self.1 = *self.0' 'self.clear()'; do
  told "$closures
struct D<'a>(&'a u8, u8); impl D<'_> { fn clear(&mut self) { self.1 = 0; } }
unsafe impl<#[may_dangle] 'a> Drop for D<'a> { fn drop(&mut self) { $used; } }" \
    "a drop that uses a lifetime which it marks"
done

told 'struct S(fn(u8)); fn f(p: fn(u8)) -> S { S(p) }' \
  "when a parameter of the same type may have any" "Unconditional"

told 'fn f(p: *const u8) -> u8 { unsafe { *p } }' \
  "no rule proves this statement: this makes or follows a raw pointer" \
  "main.rt:1:38" "f-read-p {𝓁} : f-read-p-given {𝓁, _}"

told '#[thread_local] static N: u8; fn f() -> u8 { unsafe { N } }' \
  "no proof can be generated yet for a use of a thread local" "f-by_hand" "N {𝓁} : ThreadLocalItem {𝓁}"

told '#[thread_local] static N: u8;' "a thread local needs a description" "main.rt:1:1"

told "trait Pick { fn pick(a: &u8, b: &u8); }
impl Pick for u8 { fn pick<'a>(a: &'a u8, b: &'a u8) {} }
fn any<T: Pick>() {}
fn f() { any::<u8>() }" \
  "a method whose lifetimes differ from its trait's" "main.rt:4:10"

told 'fn f(x: u8) spec { λ run. terminates run } {}' "this spec has more than triples" "f-spec-by_hand"

# Declaring its clauses makes a labeled block one that is proved by hand.
cat > "$work/Invariants.antt" << 'END'
from RattleGenerated.Prelude use ThisTarget
mod invariants ⦃this_target : ThisTarget⦄ where
from Rattle.app.crate.given use f-step-given
abbrev pub f-step {𝓁} : f-step-given {𝓁, _}
f-step = record { requires = λ _. Unit {0}; ensures = λ _ _. Unit {0} }
END
proofs=(--antt "Invariants.antt=$work/Invariants.antt")
told "fn f(n: u8) -> u8 { let mut m = 0; 'step: { m = n; } m }" \
  "by hand f-step :"
told "fn f(n: u8) -> u8 { let mut m = 0; 'step: { match n { 1 => m = 2, 2 => m = 1, _ => {} } } m }" \
  "by hand f-step :"
told "fn f(n: u8) -> u8 { 'step: { if n == 0 { return 1; } } n }" \
  "it can't be proved by hand on its own, since it returns"

# An invariant above the logic's level is the author's to mend.
cat > "$work/Invariants.antt" << 'END'
from RattleGenerated.Prelude use ThisTarget
mod invariants ⦃this_target : ThisTarget⦄ where
from Rattle.app.crate.given use f-given
abbrev pub f {𝓁} : f-given {𝓁, _}
f = record { loop-n = λ _. (A : Type 0) → A → A }
END
told 'fn f(mut n: u8) -> u8 { while n > 9 { n = n / 2; } n }' "in a universe above the logic's level"

# No proof may rest on an axiom of its own.
cat > "$work/Lib.antt" << 'END'
from RattleGenerated.Prelude use ThisTarget
mod proofs ⦃this_target : ThisTarget⦄ where
from Rattle.app.crate.needs use main-needs
axiom anything : ⊥
pub main {𝓁} : main-needs {𝓁}
main = record { returns = λ _. absurd anything }
END
proofs=(--antt "Lib.antt=$work/Lib.antt")
told 'fn main() -> u8 ensures { result ≡ 3 } { 7 }' "rests on the axiom"

# Takes a step, the words that its error has, and then its arguments.
refuses() {
  if ! fails run "$1" "${@:3}" || ! grep -q "$2" "$work/errors"; then
    echo "expected $1 to fail with: $2"
    cat "$work/errors"
    exit 1
  fi
}

# Takes a step of a dependency, its source, and any options.
dependency() {
  echo "$2" > "$work/lib.rt"
  "$RATTLE" "$1" --crate-name lib --output "$work/lib.$1" "${logic[@]}" --logic-hashes "$hashes" \
    --checked-logic "$work/logic" "${tracking[@]}" "${@:3}" "$work/lib.rt"
}

run logic
dependency contracts 'pub fn old() {}'
dependency interface 'pub fn new() {}'
for name in contracts theorem; do
  refuses $name 'no contracts have `lib::new`' \
    --interface "$work/lib.interface" --contracts "$work/lib.contracts" "$work/main.rt"
done

real=("${logic[@]}")

use_real_logic() {
  logic=("${real[@]}") hashes=$LOGIC_HASHES
}

# Uses a copy of a library that differs by one comment.
edit_library() {
  use_real_logic
  for i in "${!logic[@]}"; do
    [[ ${logic[i]} == "$1="* ]] || continue
    rm -rf "${work:?}/$1"
    cp -rL "${logic[i]#*=}" "$work/$1"
    chmod -R u+w "$work/$1"
    echo "-- edited" >> "$(find "$work/$1" -name '*.antt' -print -quit)"
    logic[i]=$1=$work/$1
  done
}

# Uses a list that has that copy's hash.
declare_edit() {
  hashes=$work/hashes
  while read -r name hash paths; do
    if [[ $name == "$1" ]]; then
      bash "$hash_library" "$1" "$work/$1" $paths
    else
      echo "$name $hash $paths"
    fi
  done < "$LOGIC_HASHES" > "$hashes"
}

# Each step refuses a library that isn't as declared. Declaring it doesn't help if it is the compiler's.
is_the_compilers=true
for library in $(cut -d ' ' -f 1 "$LOGIC_HASHES"); do
  edit_library "$library"
  for name in logic contracts theorem typing verdict; do
    refuses $name "declares another logic.*$library"
  done

  if $is_the_compilers; then
    declare_edit "$library"
    refuses verdict "built with another logic.*$library"
  fi
  [[ $library != RattleSwapping ]] || is_the_compilers=false
done

# A step needs every library that is declared, and every one that is the compiler's.
use_real_logic
unset 'logic[-1]' && unset 'logic[-1]'
refuses verdict "needs more of the logic"

logic=("${real[@]:0:2}") hashes=$work/hashes
head -n 1 "$LOGIC_HASHES" > "$hashes"
refuses logic "needs more of the logic"

logic=("${real[@]}" "${real[@]: -2}")
{ cat "$LOGIC_HASHES"; tail -n 1 "$LOGIC_HASHES"; } > "$hashes"
refuses logic "is given twice"

# A file from a longer list is refused, and so is a folder with a file that the list leaves out.
echo 'fn main() -> u8 { 7 }' > "$work/main.rt"
mkdir -p "$work/extra/Sub"
touch "$work/extra/Lib.antt" "$work/extra/Sub/Lib.antt"
logic=("${real[@]}" --logic "Extra=$work/extra")
{ cat "$LOGIC_HASHES"; bash "$hash_library" Extra "$work/extra" Lib.antt Sub/Lib.antt; } > "$hashes"
step contracts

for unlisted in Sub.antt Sub/Other.antt Sub/Other.iantt Sub/antt-project.json; do
  touch "$work/extra/$unlisted"
  refuses verdict "doesn't cover .*extra/$unlisted"
  rm "$work/extra/$unlisted"
done
touch "$work/extra/Other.iantt"
{ cat "$LOGIC_HASHES"; bash "$hash_library" Extra "$work/extra" Lib.antt Other.iantt Sub/Lib.antt; } > "$hashes"
refuses verdict "doesn't cover .*extra/Other.iantt"
rm "$work/extra/Other.iantt"

# A zero byte in a file would let text move to its neighbor under the same hash.
printf '\0' > "$work/extra/zero"
{ cat "$LOGIC_HASHES"; bash "$hash_library" Extra "$work/extra" Lib.antt zero Sub/Lib.antt; } > "$hashes"
refuses verdict "declares another logic.*Extra"

use_real_logic
refuses theorem "wasn't made in this logic" --contracts "$work/contracts" "$work/main.rt"

# Two libraries in another order are another logic.
declare_order() {
  logic=("${real[@]}") hashes=$work/hashes
  cat "$LOGIC_HASHES" > "$hashes"
  for it; do
    mkdir -p "$work/$it"
    echo 'pub T : Type 0
T = Unit {0}' > "$work/$it/Lib.antt"
    logic+=(--logic "$it=$work/$it")
    bash "$hash_library" "$it" "$work/$it" Lib.antt >> "$hashes"
  done
}
rm -rf "$work/logic"
declare_order First Second
run logic
step contracts --checked-logic "$work/logic"
declare_order Second First
refuses theorem "wasn't made in this logic" --contracts "$work/contracts" "$work/main.rt"
refuses contracts "logic is out of date" --checked-logic "$work/logic" "$work/main.rt"
refuses logic "was made from other files"
declare_order First Second
step contracts --checked-logic "$work/logic"
declare_order First Between Second
refuses logic "was made from other files"
step theorem --contracts "$work/contracts"
declare_order Second
refuses contracts "logic is out of date" --checked-logic "$work/logic" "$work/main.rt"
declare_order First
step contracts --checked-logic "$work/logic"
rm -rf "$work/logic"

# A checked logic serves only the files that it was made from. Here a name moves from a module to a field.
declare_moved() {
  printf "$1" > "$work/moved/Lib.antt"
  logic=("${real[@]}" --logic "Moved=$work/moved") hashes=$work/hashes
  { cat "$LOGIC_HASHES"; bash "$hash_library" Moved "$work/moved" Lib.antt X.antt; } > "$hashes"
}
is_out_of_date() {
  refuses contracts "logic is out of date" --checked-logic "$work/logic" "$work/main.rt"
}
mkdir -p "$work/moved"
printf 'abbrev pub T : Type 0\nT = Unit {0}\n' > "$work/moved/X.antt"
declare_moved 'pub mod X\n'
is_out_of_date
run logic
step contracts --checked-logic "$work/logic"
refuses logic "doesn't take" --checked-logic "$work/logic"

declare_moved 'pub record X : Type 1 where\n  pub T : Type 0\n'
is_out_of_date
refuses logic "made from other files"
rm -r "$work/logic"
refuses logic 'no .mod. line'
is_out_of_date

use_real_logic
rm -r "$work/logic"
run logic

# Takes a name for the library in $work/added.
add_library() {
  logic=("${real[@]}" --logic "$1=$work/added") hashes=$work/hashes
  { cat "$LOGIC_HASHES"; bash "$hash_library" "$1" "$work/added" Lib.antt; } > "$hashes"
}

# An added library can't stand in for any other, nor give an unlisted axiom.
mkdir -p "$work/added"
touch "$work/added/Lib.antt"
add_library RattleLinux
refuses verdict "is given twice"
for name in Prim Rattle Rattle-app-contracts RattleLinux.SystemCalls; do
  add_library $name
  refuses contracts "can't be named" "$work/main.rt"
done

echo 'axiom pub anything : ⊥' > "$work/added/Lib.antt"
add_library Added
echo 'pub from Added use anything' > "$work/Specs.antt"
refuses contracts "axiom.*anything" --antt "Lib.antt=$work/Specs.antt" "$work/main.rt"

# A build may declare an edit to any other library, but the real logic then refuses that build's files.
edit_library RattleReordering
declare_edit RattleReordering
step contracts
step theorem --contracts "$work/contracts"
run typing "$work/theorem"

use_real_logic
refuses verdict "wasn't made in this logic" "$work/typing"
refuses typing "wasn't made in this logic" "$work/theorem"
refuses theorem "wasn't made in this logic" --contracts "$work/contracts" "$work/main.rt"

# All the steps for one program need the same limits, and a theorem says how much depth it needs.
compile() {
  "$RATTLE" "$1" --crate-name app --output "$work/$1" "${@:2}"
}
step contracts
step theorem --contracts "$work/contracts" --max-type-depth 9
run typing "$work/theorem"
compile object --baseline "$work/main.rt"
run verdict "$work/typing" --max-type-depth 9
refuses verdict "at least 9" "$work/typing" --max-type-depth 8
refuses link "object was built with" --unproved "$work/object" --max-type-depth 9

echo 'struct In(u8); struct Out(In); fn main() -> u8 { let Out(In(it)) = Out(In(7)); it }' > "$work/main.rt"
step contracts
step theorem --contracts "$work/contracts" --max-type-depth 1
refuses typing "type check with .*depth 1" "$work/theorem" --max-type-depth 1
refuses verdict "type check with .*depth 1" "$work/theorem" --max-type-depth 1

# Each thread gets room for the proved thread locals alone.
echo 'mod rest { #[thread_local] static COUNT: u8; pub fn count() -> u8 { unsafe { *&COUNT } } }
fn main() -> u8 { 7 }' > "$work/main.rt"
step contracts
step theorem --contracts "$work/contracts" --unproved-module rest
run verdict "$work/theorem"

# Only what main reaches is compiled.
link_pruned() {
  echo "$1 fn main() -> u8 { used() }" > "$work/main.rt"
  step theorem
  run verdict "$work/theorem"
}
link_pruned 'fn used() -> u8 { 7 }'
cp "$work/verdict" "$work/small"
link_pruned 'fn used() -> u8 { 7 } pub struct S(u8); pub fn unused() -> S { S(used()) }'
cmp "$work/verdict" "$work/small"

# Leaving a module unproved leaves out nothing else.
echo 'fn used() -> u8 { 8 } fn main() -> u8 { used() }' > "$work/main.rt"
cp "$work/main.rt" "$work/program.rt"
echo 'mod rest { pub fn other() {} }
pub fn rest() { fn inner() -> u8 ensures { result ≡ 3 } { 7 } }' > "$work/main.rt"
step contracts
refused "isn't a module" --unproved-module rest
refused "isn't a module" --unproved-module rest::inner

echo 'pub struct S; impl S { pub fn f() -> u8 ensures { result ≡ 3 } { 7 } }' > "$work/main.rt"
step contracts
refused "no function's name starts with" --unproved-module impl

# A library's theorem assumes what its author says of a thread local, so its type check tests that.
cat > "$work/Invariants.antt" << 'END'
from RattleDescriptions.ThreadLocal use ThreadLocalItem
from RattleIntegers.Integer use pos
from RattleLanguage.Syntax use Ty, u8
from RattleLanguage.Value use Value
from RattleOwnership.Builtin use Scalar
from RattleOwnership.Model use number
abbrev pub COUNT {𝓁} : ThreadLocalItem {𝓁}
COUNT = record { type = λ _. Scalar (Ty.int u8); model = number 0; value = λ _. Value.int u8 (pos 0) }
END
echo '#[thread_local] static COUNT: u8;' > "$work/main.rt"
step contracts
step theorem --contracts "$work/contracts" --antt "Invariants.antt=$work/Invariants.antt"
run typing "$work/theorem"

sed -i 's/pos 0/pos 1/' "$work/Invariants.antt"
step theorem --contracts "$work/contracts" --antt "Invariants.antt=$work/Invariants.antt"
refuses typing "COUNT.*type and first value" "$work/theorem"

# At another type it could freeze what the source shares, even if that has the same bytes.
sed -i 's/pos 1/pos 0/' "$work/Invariants.antt"
echo 'pub struct Count(u8); #[thread_local] static COUNT: Count;' > "$work/main.rt"
step contracts
refused "at the type that is written here" --antt "Invariants.antt=$work/Invariants.antt"
cp "$work/program.rt" "$work/main.rt"

# An unproved executable gets no verdict, and the last run's doesn't stay.
echo 'fn main() -> u8 { 7 }' > "$work/main.rt"
step contracts
step theorem --contracts "$work/contracts"
run verdict "$work/theorem"

compile object --baseline "$work/main.rt"
compile link --unproved "$work/object"
refuses verdict "wrong kind of file" "$work/link"
[[ ! -e $work/verdict ]]

# A foreign function has no proof, so a program that calls one gets no verdict.
echo 'unsafe extern "C" { safe fn getpid(); } fn main() -> u8 { getpid(); 7 }' > "$work/main.rt"
step contracts
step theorem --contracts "$work/contracts"
refuses verdict "getpid.*which is foreign" "$work/theorem"

# Nothing is assumed of an unsafe one until it says when it may be called, so only unproved code can call it.
calls='mod calls { fn close_any(it: u32) { unsafe { crate::close(it) } } }'
echo "unsafe extern \"C\" { fn close(it: u32); } $calls" > "$work/main.rt"
step contracts
refused "app::close.*foreign and unsafe"
grep -qF "main.rt:1:21" "$work/errors"
step theorem --contracts "$work/contracts" --unproved-module calls

echo "unsafe extern \"C\" { fn close(it: u32) requires { 2 < it }; } $calls" > "$work/main.rt"
step contracts
refused "2 < it"

# Only layouts show that this type contains itself, and no step of a proof makes them.
echo 'trait Family { type Member; } struct Holder<T: Family>(T::Member);
struct Grows<T>(Holder<Next<T>>); struct Next<T>(T);
impl<T> Family for Next<T> { type Member = Grows<Next<T>>; }
struct Start(Grows<u8>); fn main() -> u8 { 7 }' > "$work/main.rt"
step contracts
refused "support this recursive type"

# With no depth at all, the error may blame the generator.
blamed() {
  local status=0
  step theorem --contracts "$work/contracts" --max-type-depth 0 2> "$work/errors" || status=$?
  [ $status = 1 ] && grep -q "$1" "$work/errors"
}

# Finding a supertrait's impl takes one step of depth.
echo 'trait A { fn a(&self) -> u8; } trait B: A { fn b(&self) -> u8 { self.a() } }
impl A for u8 { fn a(&self) -> u8 { 7 } } impl B for u8 {}' > "$work/main.rt"
step contracts
blamed "larger .--max-type-depth"
step theorem --contracts "$work/contracts" --max-type-depth 1

# Tests and their helpers are proved like any function, though not by the crate's ordinary theorem.
refused_with_tests() {
  echo "fn main() {} $2" > "$work/main.rt"
  step theorem
  fails step theorem --tests
  grep -q "$1" "$work/errors"
}

refused_with_tests "goal returns" '#[test] fn claims() ensures { ⊥ } {}'
refused_with_tests "goal overflow_add" '#[cfg(test)] fn next(n: u8) -> u8 { n + 1 }'
refused_with_tests "raw pointer" '#[test] fn dangles() { let p = { let x = 1u8; &raw const x }; let _y = unsafe { *p }; }'
refused_with_tests "a test is a plain function" '#[test] fn assumes() requires { ⊥ } {}'

# A test of a function with `io` clauses needs its own, and owes that function's `requires io`.
first='#[cfg(test)] fn first() requires io { [] ≡ io.old } always io { ⊤ } {}'
refused_with_tests "always io { ⊤ }. to allow" "$first #[test] fn plain() { first() }"
refused_with_tests "goal first-requires" "$first #[test] fn late() always io { ⊤ } { first() }"

# A trait's method can't have them, so it isn't told to add one.
refused_with_tests "from an ordinary function" "$first trait Run { fn run(); } #[cfg(test)] impl Run for u8 { fn run() { first() } }"

# An ordinary build's contracts can't cite what is for tests.
echo 'fn main() -> u8 ensures { result ≡ ForTests.status } { 7 }' > "$work/main.rt"
printf 'from Prim.Native.Nat use ℕ\nabbrev pub status : ℕ\nstatus = 7\n' > "$work/ForTests.antt"
step contracts --antt "ForTests.antt=$work/ForTests.antt" --tests
fails step contracts --antt "ForTests.antt=$work/ForTests.antt"
grep -q "^error.*ForTests" "$work/errors"

# By hand, a step refuses a file whose sources have changed, even if the MIR hasn't.
tracking=()
echo 'before' > "$work/note.txt"
echo 'macro_rules! include_str { ($path:literal) => { builtin # include_str }; }
macro_rules! note { () => { include_str!("note.txt") }; }
fn main() {}' > "$work/main.rt"
step contracts
echo 'after' > "$work/note.txt"
refused "note.txt has changed"

echo 'mod outer; fn main() {}' > "$work/main.rt"
echo '#[path = "named.in"] mod inner;' > "$work/outer.rs"
echo '// before' > "$work/named.in"
step contracts
echo '// after' > "$work/named.in"
refused "named.in has changed"

# A byte order mark is no part of the source, but it is a part of the file. Takes a root, a file of the crate, its text, and
# then other texts of that file. The steps accept the first text, and refuse each other one until it is back.
mark=$'\xef\xbb\xbf'
current_until() {
  local root=$work/$1 file=$2 text=$3 other said
  printf '%s' "$text" > "$work/$file"
  run contracts "$root"
  run theorem --contracts "$work/contracts" "$root"
  run typing "$work/theorem"
  # A step removes its last output before it reads anything.
  cp "$work/theorem" "$work/kept.theorem"
  cp "$work/typing" "$work/kept.typing"
  run verdict "$work/kept.typing"
  for other in "${@:4}"; do
    printf '%s' "$other" > "$work/$file"
    said="contracts is out of date, since .*$file"
    # This step reads the source first, and only one mark is removed.
    [[ $other != "$mark$mark"* ]] || said="no token starts with this character"
    refuses theorem "$said" --contracts "$work/contracts" "$root"
    refuses typing "theorem is out of date, since .*$file" "$work/kept.theorem"
    refuses verdict "typing is out of date, since .*$file" "$work/kept.typing"
    printf '%s' "$text" > "$work/$file"
    run verdict "$work/kept.typing"
  done
}

plain='fn main() -> u8 { 7 }'
for root in main.rt main.rs; do
  current_until $root $root "$mark$plain" "$mark$plain " "$plain" "$mark$mark$plain" "$mark${plain/7/8}"
  current_until $root $root "$plain" "$mark$plain"
done
shebang=$'#!/usr/bin/env run\n'
current_until main.rs main.rs "$mark$shebang$plain" "$shebang$plain" "$mark$plain" "$mark$mark$shebang$plain"
rm "$work/main.rs"

# A module's file is read in the same way, even if a condition leaves out all of it.
printf 'mod marked; %s' "$plain" > "$work/main.rt"
current_until main.rt marked.rt "$mark#[test] fn is_erased() {}" '#[test] fn is_erased() {}' "$mark" "$mark$mark"
rm "$work/marked.rt"

cat > "$work/main.rt" << 'END'
mod other;
fn main() -> u8 ensures { result ≡ specs.status } { 7 }
END
echo '#[test] fn is_erased() {}' > "$work/other.rt"
cat > "$work/Specs.antt" << 'END'
from Prim.Native.Nat use ℕ
abbrev pub status : ℕ
status = 7
END
cat > "$work/Proofs.antt" << 'END'
from RattleGenerated.Prelude use ThisTarget
mod proofs ⦃this_target : ThisTarget⦄ where
from Rattle.app.crate.needs use main-needs
from std.Path use refl
pub main {𝓁} : main-needs {𝓁}
main = record { returns = λ _. refl }
END

step contracts --antt "Lib.antt=$work/Specs.antt"
step theorem --contracts "$work/contracts" --antt "Lib.antt=$work/Proofs.antt"
run typing "$work/theorem"

for file in main.rt other.rt Specs.antt Proofs.antt; do
  mv "$work/$file" "$work/original"
  refuses verdict "out of date, since .*$file" "$work/typing"
  { cat "$work/original"; echo; } > "$work/$file"
  refuses verdict "out of date, since .*$file" "$work/typing"
  mv "$work/original" "$work/$file"
done
run verdict "$work/typing"

files=(--spec "Lib.antt=$work/Specs.antt" --antt "Lib.antt=$work/Proofs.antt")
refused "and not both" "${files[@]}"
step theorem "${files[@]}"
run verdict "$work/theorem"
echo >> "$work/Specs.antt"
refuses verdict "out of date, since .*Specs.antt" "$work/theorem"

# A proof also rests on its dependencies' specs, even once their contracts are made again.
echo 'fn main() -> u8 { 7 }' > "$work/main.rt"
dependency interface ''
dependency contracts '' --antt "Lib.antt=$work/Specs.antt"

below=(--interface "$work/lib.interface" --contracts "$work/lib.contracts")
step contracts "${below[@]}"
step theorem "${below[@]}" --contracts "$work/contracts"
echo >> "$work/Specs.antt"
dependency contracts '' --antt "Lib.antt=$work/Specs.antt"
refuses typing "theorem is out of date, since .*Specs.antt" --contracts "$work/lib.contracts" "$work/theorem"

# No depth helps a proof that cites what the logic lacks, so that error still blames the generator.
echo 'fn main() -> u8 { 7 }' > "$work/main.rt"
edit_library RattleChecker
sed -i 's/by_entry,//' "$work/RattleChecker/Terms.antt"
declare_edit RattleChecker
step contracts
blamed "^error: compiler bug"
