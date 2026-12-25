// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Named blocks in the scope check: names, tables, lines, types beside a block, and applying (docs/elaborator/s3-scope-and-resolution.md).

use crate::session::{Cache, CheckOptions, MemoryModules, check_modules};

/// All that is said against the modules; empty if they are accepted.
fn refusals(modules: Vec<(String, String)>, dir: Option<std::path::PathBuf>) -> String {
    antt_terms::with_large_stack(move |stack| {
        let roots = Vec::from_iter(modules.iter().map(|it| it.0.clone()));
        let opts = CheckOptions {
            cache: dir.map(|dir| Cache { dir, threads: 0 }),
            ..CheckOptions::on(stack)
        };
        let mut files = MemoryModules(modules.into_iter().collect());
        let c = check_modules(&roots, &mut files, opts).expect("it opens");
        let said = c.modules.iter().flat_map(|m| {
            let errors = m.decls.iter().flat_map(|d| &d.errors);
            m.stopped.iter().chain(errors)
        });
        let said = String::from_iter(said.map(|e| format!("{}\n", e.message)));
        match c.accepted() {
            true => String::new(),
            false => format!("refused: {said}"),
        }
    })
}

#[test]
fn each_case_gets_its_verdict_with_a_cache_and_without() {
    let mut cases = CASES.split("### ");
    let shared = cases.next().expect("what all share");
    let mut wrong = String::new();
    for case in cases {
        let (head, texts) = case.split_once('\n').expect("a head");
        let (name, wanted) = head.split_once(' ').expect("a verdict");
        let all = format!("\n{shared}{texts}");
        let modules = all.split("\n== ").skip(1).map(|it| {
            let (module, text) = it.split_once('\n').expect("a text");
            (format!("L.{module}"), format!("{text}\n"))
        });
        let (modules, room) = (Vec::from_iter(modules), super::axioms::Room::new(name));
        for dir in [None, Some(room.0.clone()), Some(room.0.clone())] {
            let said = refusals(modules.clone(), dir);
            let right = match wanted.strip_prefix("no ") {
                Some(words) => said.contains(words) && !said.contains("a bug in antt"),
                None => said.is_empty(),
            };
            if !right {
                wrong.push_str(&format!("{head}: {said}\n"));
            }
        }
    }
    assert_eq!(wrong, "");
}

/// What all cases share, then each case: `### name ok` or `### name no words`, and its modules below `L`, each behind `== name`.
const CASES: &str = r"== O
pub data N : Type 0 where
  z : N
  s : N → N
unfoldable pub one : N
one = s z
pub record Box (A : Type 0) : Type 0 where
  pub it : A
### star-above-a-block no further down
== A
from L.O use N, z, Box
record Q : Type 0 where
  h : Box N
record Z : Type 0 where
  r : Q
  open r use *
  s : Id N h.it z
mod h where
  b : N
  b = z
### type-under-a-block-skips-nothing no no constructor
== K
pub mod T
== K.T
pub f : Type 1
f = Type 0
== J
pub data T : Type 0 where
  c : T
== A
use L.K.T
mod W where
  mod T where
    pub g : Type 1
    g = Type 0
  mod X where
    from L.J use T
    a : Type 1
    a = T.f
### applied-through-a-blocks-name ok
== A
from L.O use N, z
mod Vec (A : Type 0) where
  pub data Vec : Type 0 where
    nil : Vec
  pub len : Vec → N
  len v = z
mod U where
  from Vec N use Vec, nil
  from Vec N use len
  y : N
  y = len nil
mod V where
  from Vec N use len
  from Vec N use Vec, nil
  y : N
  y = len Vec.nil
### alias-since-behind-a-type no further down
== T
mod T (n : L.O.N) where
pub data T : Type 0 where
  c : T
pub f : L.O.N
f = n
== A
use L.T
mod X where
  from T use T
  a : L.O.N
  a = T.f L.O.z
use L.T L.O.z as T
### empty-group-in-place ok
== A
mod X where
  mod Y where
    pub data B : Type 0 where
      b : B
  from Y use
### shared-above-the-files-line ok
== A
from L.O use N, z, s
g : N → N
g z = z
g (s n) = n
mod Y where
  pub data F : Type 0 where
    z : F
from Y use F, z
a : F
a = z
### a-type-and-its-block-below ok
== A
pub mod X where
  pub data C : Type 0 where
    red : C
  pub mod C where
    pub blue : C
    blue = red
mod _ (T : Type 0) where
  from X use C
  use X.C
  b : C
  b = C.blue
mod _ (T : Type 0) where
  use X.C
  from X use C
  a : C
  a = C.blue
### between-a-block-and-its-type no further down
== A
pub mod X where
  pub data C : Type 0 where
    red : C
  pub mod C where
    pub blue : C
    blue = red
use X.C
a : X.C
a = C.blue
from X use C
### through-a-block-that-a-line-brought ok
== A
mod X where
  pub mod Y where
    pub data F : Type 0 where
      f : F
use X.Y
from Y use F, f
t : F
t = f
### private-type-and-its-block no even in a private block
== A
data S : Type 0 where
  s : S
mod S where
  pub flip : S → S
  flip x = x
### restated-beside-a-block no another name
== A
use L.O.{N, z, Box}
mod X where
  pub r : Box N
  r = record { it = z }
mod Y where
  pub mod r where
    pub it : N
    it = z
from X use r
mod _ (n : N) where
  from X use r
  use Y.r
### terms-left-at-a-child no not given them all
== T
use L.O.{N}
pub mod D
mod T (n : N) where
pub f : N
f = n
== T.D
use L.O.{N}
mod D (n : N) where
pub g : N
g = n
== A
use L.O.{N, z}
use L.T z as Up
a : N → N
a = Up.D.g
### terms-left-at-a-row no not given them all
== T
use L.O.{N}
mod T (n : N) where
pub mod B where
  pub g : N
  g = n
== F
use L.O.{N}
mod F (n : N) where
pub use L.T.B
== A
use L.O.{N, z}
use L.F z as Up
from Up use B.g
### terms-left-behind-a-facade no not given them all
== T
use L.O.{N}
pub mod D
mod T (n : N) where
pub f : N
f = n
== T.D
use L.O.{N}
mod D (n : N) where
pub g : N
g = n
== F
use L.O.{z}
pub use L.T z as Up
== A
a : L.O.N → L.O.N
a = L.F.Up.D.g
### terms-left-by-a-header-line no not given them all
== T
use L.O.{N}
pub mod D
mod T (n : N) where
pub f : N
f = n
== T.D
use L.O.{N}
mod D (n : N) where
pub g : N
g = n
== F
use L.O.{z}
pub use L.T z as Up
== A
from L.F.Up.D use g
### terms-of-a-row-stay no arguments already
== T
use L.O.{N}
mod T (n : N) where
pub f : N
f = n
== F
use L.O.{N}
mod F (n : N) where
pub use L.T n as Up
== A
use L.O.{z}
use L.F.Up z as X
### terms-wanted-by-a-row no not given them all
== T
use L.O.{N}
pub mod D
mod T (n : N) where
pub f : N
f = n
== T.D
use L.O.{N}
mod D (n : N) where
pub g : N
g = n
== F
use L.O.{z}
use L.T z as Up
pub use Up.D
== A
a : L.O.N → L.O.N
a = L.F.D.g
### levels-behind-what-wants-terms ok
== T
use L.O.{N}
pub mod D
mod T (u : N) where
pub t : N
t = u
== T.D
use L.O.{N}
mod D {l k} (v : N) where
pub use L.K {l, k} as Q
== K
mod K {l k} where
pub f : {A : Type l} {B : Type k} → A → B → A
f a _ = a
== A
use L.O.{N, z}
use L.T z as Up
from Up.D.Q {0, 0} use f
x : N
x = f z (Up.D.Q.f z z)
### terms-given-anew ok
== T
use L.O.{N}
pub mod D
pub mod E
mod T (n : N) where
pub f : N
f = n
== T.D
use L.O.{N}
mod D (n : N) where
pub g : N
g = n
== T.E
pub data U : Type 0 where
  u : U
== A
use L.O.{N, z}
use L.T z as Up
use Up.D z as Dn
a : N
a = Dn.g
b : Up.E.U
b = Up.E.u
### two-steps-keep-a-block-private no private
== T
from L.O use N
pub mod K
mod T (o : N) where
mod Hid (v : N) where
  abbrev pub g : N
  g = v
== T.K
from L.O use z
use L.T z as Up
use Up.Hid as H
pub use H z as W
### two-steps ok
== T
from L.O use N
mod T (o : N) where
pub mod Map {l} (V : Type l) (v : N) where
  abbrev pub f : N
  f = v
  pub mod In (w : N) where
    abbrev pub k : N
    k = o
== A
from L.O use N, z, s
use L.T (s z) as Up
use Up.Map N z as M
from M.In z use k
a : Id N M.f z
a = refl
b : Id N k (s z)
b = refl
### two-steps-show-nothing-private no is private
== T
from L.O use N
mod T (o : N) where
pub mod Map (v : N) where
  abbrev pub g : N
  g = o
== A
from L.O use N, z
pub mod K
k : N
k = z
== A.K
from L.O use N, z
use L.T L.A.k as Up
pub from Up.Map z use g
### levels-after-terms no arguments already
== T
from L.O use N
mod T (o : N) where
pub mod Map {l} where
  pub g : Type (l + 1)
  g = Type l
== A
from L.O use N, z
use L.T z as Up
from Up.Map {0} use g
### two-steps-too-many-levels no 2 given
== T
mod T {l} where
pub mod Map {k} (V : Type k) where
  abbrev pub g : Type k
  g = V
== A
use L.T {2} as Up
use Up.Map {2, 1} (Type 0) as M
### plain-line-in-a-section ok
== C
from L.O use N, z
pub record C : Type 0 where
  pub v : N
abbrev pub get : ⦃c : C⦄ → N
get ⦃c⦄ = c.v
instance abbrev pub i : C
i = record { v = z }
== A
from L.O use N, z
from L.C use get
mod _ where
  from L.C use i
  t : Id N get i.v
  t = refl
### plain-line-ends-with-its-section no not in scope
== A
from L.O use N
mod _ where
  from L.O use z
  t : N
  t = z
u : N
u = z
### plain-line-in-a-section-hides-nothing no another name
== A
from L.O use N, z
mod _ where
  from L.O use one as z
  t : N
  t = z
### fixity-in-a-where-under-a-line no not declared
== M
from L.O use N
infixl 6 ◌+◌
pub ◌+◌ : N → N → N
a + b = a
== A
from L.O use N, z
mod _ where
  from L.M use ◌+◌
  f : N
  f = g
    where
      infixr 6 ◌+◌
      g : N
      g = z + z + z
### shared-above-a-line ok
== A
from L.O use N, z
mod Y where
  pub data F : Type 0 where
    z : F
mod X where
  data E : Type 0 where
    z : E
  g : N
  g = z
  from Y use z
### constructor-to-come-under-an-applied-line no further down
== M
mod M (n : L.O.N) where
pub z : L.O.N
z = n
== A
from L.O use N, z, s
mod X where
  t : N → N
  t z = z
  t (s n) = n
from L.M L.O.z use z
mod X where
  data E : Type 0 where
    z : E
### refused-under-a-sections-line no was not admitted
== M
mod M (n : L.O.N) where
abbrev pub e : L.O.N
e = n
== A
from L.O use N, z
mod _ (k : N) where
  from L.M k use e
  e : N
  e = z
  t : Id N e k
  t = refl
### member-of-a-brought-type no member
== A
mod X where
  pub from L.O use N
  pub mod N where
    pub z : Type 1
    z = Type 0
### prelude-under-two-aliases no it is a module
== M
mod M (n : L.O.N) where
pub e : L.O.N
e = n
== A
use L.M L.O.z as N
f : L.O.N
f = N.e
use L.M f as tt
mod X where
  use L.O as tt
  y : Unit {0}
  y = tt
### shared-in-a-section-one-fixity no share a fixity
== S
infixr 5 ◌∷◌
pub data S : Type 0 where
  e : S
  ◌∷◌ : S → S → S
== A
from L.S use ◌∷◌
infixl 5 ◌∷◌
mod _ (n : L.O.N) where
  data T : Type 0 where
    ◌∷◌ : T → T → T
### shared-in-a-blocks-section-one-fixity no share a fixity
== S
infixr 5 ◌∷◌
pub data S : Type 0 where
  e : S
  ◌∷◌ : S → S → S
== A
from L.S use ◌∷◌
mod X where
  infixl 5 ◌∷◌
  mod _ (n : L.O.N) where
    data T : Type 0 where
      ◌∷◌ : T → T → T
### shared-fixity-above ok
== S
pub data S : Type 0 where
  e : S
  ◌∷◌ : S → S → S
== A
from L.S use S, e, ◌∷◌
infixl 5 ◌∷◌
a : S
a = e ∷ e ∷ e
data T : Type 0 where
  ◌∷◌ : T → T → T
### applied-fixity-hides no not a constructor
== S
pub data S : Type 0 where
  e : S
  ◌∷◌ : S → S → S
== M
mod M (X : Type 0) where
infixr 5 ◌∷◌
pub data T : Type 0 where
  ◌∷◌ : T → T → T
== A
from L.S use S, e, ◌∷◌
y : S
y = e
from L.M S use ◌∷◌
t : S
t = e ∷ e ∷ e
### shared-name-is-the-files no already
== A
from L.O use N, z, Box
r : Box N
r = record { it = z }
mod _ (n : N) where
  open r use it as z
  a : N
  a = n
data W : Type 0 where
  z : W
### fixity-kept-over-openings ok
== S
infixr 5 ◌∷◌
pub data S : Type 0 where
  ◌∷◌ : S → S → S
== M
mod M (X : Type 0) where
infixl 5 ◌∷◌
pub data T : Type 0 where
  ◌∷◌ : T → T → T
== A
from L.S use S, ◌∷◌
mod X where
  data A : Type 0 where
    a : A
    ◌∷◌ : A → A → A
from L.M S use ◌∷◌
mod X where
  u : Id A (a ∷ a ∷ a) (a ∷ (a ∷ a))
  u = refl
### constructor-under-a-later-name ok
== A
from L.O use N, z as c
mod X where
  mod Y where
    from L.O use s as c
    y : N
    y = c N.z
  c : N
  c = N.z
### operator-under-a-module no not in scope
== M
from L.O use N
mod M (m : N) where
abbrev pub op : N → N
op a = m
== A
from L.O use N, z
y : N
y = z
from L.M z use op as ⟨◌⟩
mod _ (n : N) where
  use L.M z as ⟨◌⟩
  b : N
  b = ⟨ n ⟩
### levels-alias-again ok
== V
mod V {u} where
abbrev pub T : Type (u + 1)
T = Type u
== A
use L.V {0} as Q
mod _ (m : Q.T) where
  use L.V {0} as Q
  y : Q.T
  y = m
### restated-in-two-sections ok
== S
infixr 5 ◌∷◌
pub data S : Type 0 where
  ◌∷◌ : S → S → S
== A
from L.S use ◌∷◌
mod _ (n : L.O.N) where
  infixr 5 ◌∷◌
  mod _ (m : L.O.N) where
    infixr 5 ◌∷◌
    data T : Type 0 where
      ◌∷◌ : T → T → T
### outer-line-inner-constructor no fixity
== A
infixr 5 ◌∷◌
mod _ (n : L.O.N) where
  data T : Type 0 where
    e : T
    ◌∷◌ : T → T → T
  t : T
  t = e ∷ e ∷ e
### constructor-below-an-applied-line no already
== M
mod M (X : Type 0) where
pub data D : Type 0 where
  c : D
== A
mod X where
  from L.M L.O.N use c
  data E : Type 0 where
    c : E
### fixity-of-a-refused-section no was not admitted
== A
mod _ (n : L.O.N) where
  mod _ (m : Nope) where
    data T : Type 0 where
      infixr 5 ◌∷◌
      ◌∷◌ : T → T → T
f : T → T
f t = t ∷ t ∷ t
### fixity-of-the-outer-section ok
== A
mod _ (n : L.O.N) where
  infixr 5 ◌∷◌
  data S : Type 0 where
    ◌∷◌ : S → S → S
  mod _ (m : L.O.N) where
    data T : Type 0 where
      ◌∷◌ : T → T → T
    f : T → T
    f t = t ∷ t ∷ t
### shared-under-an-applied-line ok
== M
pub from L.O use s
mod M (n : L.O.N) where
== A
from L.O use N, z as c
mod X where
  data E : Type 0 where
    c : E
  t : N
  t = c
from L.M N.z use s as c
### one-type-beside-a-pub-row no another name
== A
pub from L.O use N, z as c
mod Y where
  pub from L.O use s
from Y use s as c
### renamed-to-its-head no further down
== T
pub data T : Type 0 where
  c : T
pub f : L.O.N
f = L.O.z
== A
use L.T
mod X where
  from T use f
  from T use f as T
### hides-one-constructor ok
== K
pub data E : Type 0 where
  z : E
== A
from L.O use N, z
from L.K use E, z
mod X where
  from L.O use s as z
  u : N
  u = z N.z
  v : E
  v = z
### hides-what-its-table-shares no another name
== K
pub data E : Type 0 where
  z : E
== A
from L.O use N, z
mod X where
  from L.K use z
  from L.O use s as z
### one-type-above-a-later-line no another name
== A
from L.O use N, z
mod Y where
  pub from L.O use s as z
mod Z where
  pub data E : Type 0 where
    z : E
mod _ (n : N) where
  from Y use z
  t : N
  t = n
from Z use z
### no-fixity-since no fixity
== A
mod X where
  data B : Type 0 where
    p : B
    ◌∷◌ : B → B → B
infixr 5 ◌∷◌
data A : Type 0 where
  ◌∷◌ : A → A → A
mod X where
  v : B
  v = p ∷ p ∷ p
### a-line-parts-no-constructors no another name
== S
infixl 5 ◌∷◌
pub data S : Type 0 where
  ◌∷◌ : S → S → S
== M
mod M (X : Type 0) where
infixl 5 ◌∷◌
pub data T : Type 0 where
  ◌∷◌ : T → T → T
== A
from L.S use S, ◌∷◌
infixr 5 ◌∷◌
from L.M S use ◌∷◌
### shared-beside-an-alias ok
== M
mod M (n : L.O.N) where
pub data U : Type 0 where
  e : U
== A
from L.O use N, z as q
y : N
y = N.z
from L.M y use e as q
use L.M y as q
t : N
t = q
### shared-below-a-sections-line ok
== A
from L.O use z
mod B where
  pub data E : Type 0 where
    z : E
mod _ (n : L.O.N) where
  from B use z
  data A : Type 0 where
    z : A
### a-row-twice no another name
== A
pub from L.O use z
mod Y where
  pub from L.O use z
pub from Y use z
### own-constructor-behind-a-line no another name
== M
mod M (X : Type 0) where
pub f : Type 0
f = X
== A
mod B where
  pub data E : Type 0 where
    c : E
data A : Type 0 where
  c : A
mod _ (a : A) where
  from B use c
  mod _ (b : A) where
    from L.M A use f as c
    g : A
    g = b
### other-levels-are-not-the-same no another name
== V
mod V {u} where
abbrev pub T : Type (u + 1)
T = Type u
== A
from L.V use T
mod Y where
  pub from L.V {1} use T
from Y use T
### shared-above-an-outer-line no several data types
== K
pub data E : Type 0 where
  z : E
== A
from L.O use z
data Any : Type 1 where
  any : {A : Type 0} → A → Any
mod X where
  mod I where
    from L.K use z
    r : Any
    r = any z
  from L.K use z
### declared-later-beside-a-sections-type no another name
== M
mod M (n : L.O.N) where
pub data X : Type 0 where
  c : X
== A
mod _ (n : L.O.N) where
  mod X where
    from L.M use c
  from L.M n use X
  mod X where
    pub data E : Type 0 where
      c : E
### private-applied-leaf-is-no-row ok
== M
mod M (n : L.O.N) where
pub it : L.O.N
it = n
== A
mod Y where
  from L.M L.O.z use it
  pub y : L.O.N
  y = it
mod Z where
  pub from L.O use Box as Y
from Z use Y
### child-hidden-twice ok
== M
mod M (n : L.O.N) where
pub g : L.O.N
g = n
== A
mod T
mod X where
  from L.M L.O.z use g as T
  mod _ (n : L.O.N) where
    from L.M n use g as T
    u : L.O.N
    u = T
== A.T
pub f : Type 1
f = Type 0
### value-through-its-own-name ok
== V
pub V : L.O.N
V = L.O.z
abbrev pub n : L.O.N
n = L.O.z
== A
use L.V
mod X where
  from V use V
  t : Id L.O.N V.n L.O.z
  t = refl
### hidden-by-an-alias-first no not a constructor
== M
mod M (n : L.O.N) where
pub data U : Type 0 where
  e : U
== A
from L.O use N, z as q
y : N
y = N.z
use L.M y as q
from L.M y use e as q
t : N
t = q
### shared-below-a-section no another name
== K
pub data E : Type 0 where
  e : E
== A
from L.O use N, z as q
mod X where
  t : N
  t = q
  mod _ (n : N) where
    from L.K use e as q
    data P : Type 0 where
      q : P
  from L.O use s as q
### restated-in-a-blocks-section ok
== S
infixr 5 ◌∷◌
pub data S : Type 0 where
  ◌∷◌ : S → S → S
== A
from L.S use ◌∷◌
mod X where
  data B : Type 0 where
    ◌∷◌ : B → B → B
  mod _ (n : L.O.N) where
    data C : Type 0 where
      infixr 5 ◌∷◌
      ◌∷◌ : C → C → C
### fixity-below-an-inner-section ok
== S
infixr 5 ◌∷◌
pub data S : Type 0 where
  ◌∷◌ : S → S → S
== A
from L.S use S, ◌∷◌
mod A (n : L.O.N) where
mod _ (m : L.O.N) where
  mod _ (k : L.O.N) where
    data C : Type 0 where
      ◌∷◌ : C → C → C
  f : S → S
  f t = t ∷ t ∷ t
g : S → S
g t = t ∷ t ∷ t
### no-fixity-under-a-plain-name no fixity
== S
infixl 5 ◌∷◌
pub data S : Type 0 where
  ◌∷◌ : S → S → S
== A
from L.S use ◌∷◌ as q
mod X where
  pub data P : Type 0 where
    q : P → P → P
from X use P, q as ◌+◌
f : P → P
f p = p + p + p
### unread-fixities-do-not-clash ok
== M
mod M (n : L.O.N) where
infixl 5 ◌∷◌
pub data S : Type 0 where
  ◌∷◌ : S → S → S
pub data T : Type 0 where
  t : T
== A
mod _ (n : L.O.N) where
  from L.M n use ◌∷◌ as q
  from L.M n use T, t as q
  u : T
  u = q
### one-type-above-an-outer-line no another name
== K
pub data E : Type 0 where
  e : E
== A
from L.O use N, z as q
mod X where
  mod Y where
    mod _ (n : N) where
      from L.O use s as q
      t : N
      t = n
  from L.K use e as q
### no-fixity-beside-an-inherited-one no another name
== S
infixl 5 ◌∷◌
pub data S : Type 0 where
  ◌∷◌ : S → S → S
== T
pub data T : Type 0 where
  ◌∷◌ : T → T → T
== A
from L.S use ◌∷◌
mod X where
  data B : Type 0 where
    ◌∷◌ : B → B → B
  from L.T use ◌∷◌
### not-read-past-a-definition-to-come no `q`
== A
data R : Type 0 where
  q : R
mod X where
  mod Y where
    data P : Type 0 where
      q : P
      r : Id R q q → P
  q : R
  q = R.q
### renamed-to-the-name-it-came-through ok
== A
use L.O as Q
mod X where
  from Q use N as Q
  t : Q
  t = Q.one
### first-line-above-a-name ok
== A
mod X (a : L.O.N) where
  t : Type 1
  t = Type 0
data L : Type 0 where
  c : L
### star-above-a-line no further down
== A
from L.O use N, Box
data U : Type 0 where
  it : U
mod X where
  record Q : Type 0 where
    f : Box N
    open f use *
    g : Id N it it
  from L.O use one as it
### star-above-a-declaration no further down
== A
from L.O use N, Box, one
it : N
it = one
mod X where
  record Q : Type 0 where
    f : Box N
    open f use *
    g : Id N it one
  it : N
  it = one
### star-above-a-line-that-brings-a-new-name no further down
== A
from L.O use N, Box
mod X where
  record Q : Type 0 where
    f : Box N
    open f use *
    g : Id N it it
  from L.O use one as it
### star-above-a-line-in-the-block-around no further down
== A
from L.O use N, Box
mod X where
  mod Y where
    record Q : Type 0 where
      f : Box N
      open f use *
      g : Id N it it
  from L.O use one as it
### star-above-a-line-before-a-dot no further down
== M
from L.O use N, Box, one
abbrev pub box : Box N
box = record { it = one }
== A
from L.O use N, Box, one
mod X where
  record Two : Type 0 where
    b : Box N
  record Q : Type 0 where
    t : Two
    open t use *
    g : Id N b.it one
  from L.M use box as b
### star-above-a-line-that-brings-an-operator no `+`
== M
from L.O use N
infixl 6 ◌+◌
pub ◌+◌ : N → N → N
a + b = b
pub record Op : Type 0 where
  infixl 6 ◌+◌
  pub ◌+◌ : N → N → N
== A
from L.O use N, one
from L.M use Op
mod X where
  record Q : Type 0 where
    f : Op
    open f use *
    g : Id N (one + one) one
  from L.M use ◌+◌
### star-above-a-line-under-an-axiom no further down
== A
from L.O use N, z, s, one, Box
abbrev box : N → Box N
box n = record { it = n }
it : N
it = one
mod X where
  pub record Q : Type 0 where
    pub f : Box N
    open f use *
    pub h : Path (Box N) f (box z)
    pub g : Path N it one
  from L.O use one as it
axiom q : X.Q
r : Path N (box z).it one
r = λ i. hcom 0 1 (X.Q.g q i) [ i = 0 ↦ j. (X.Q.h q j).it | i = 1 ↦ _. one ]
code : N → Type 0
code z = N
code (s n) = ⊥
boom : ⊥
unfolding code one
boom = coe 0 1 (i. code (r i)) z
### star-above-a-line-for-another-name ok
== A
from L.O use N, Box
mod X where
  record Q : Type 0 where
    f : Box N
    open f use *
    g : Id N it it
  from L.O use one as other
### star-below-a-line ok
== A
from L.O use N, Box, s
mod X where
  from L.O use one as it
  record Q : Type 0 where
    f : Box N
    open f use *
    g : Id N it it
  q : (n : N) → Q
  q n = record { f = record { it = n } ; g = refl }
  t : Id N it it
  t = (q (s it)).g
### restated-above-a-line-that-waits ok
== M
mod M (n : L.O.N) where
infixl 5 ◌∷◌
pub data S : Type 0 where
  ◌∷◌ : S → S → S
== T
infixl 5 ◌∷◌
pub data T : Type 0 where
  ◌∷◌ : T → T → T
== A
from L.M L.O.z use ◌∷◌
from L.T use ◌∷◌
mod A (n : L.O.N) where
data P : Type 0 where
  infixl 5 ◌∷◌
  ◌∷◌ : P → P → P
data Q : Type 0 where
  infixl 5 ◌∷◌
  ◌∷◌ : Q → Q → Q
### used-above-a-line-that-shares ok
== A
from L.O use N, z
mod A (n : N) where
mod B where
  pub data E : Type 0 where
    z : E
t : N
t = z
from B use z
data P : Type 0 where
  z : P
### hidden-stays-hidden no not a constructor
== S
infixl 5 ◌∷◌
pub data S : Type 0 where
  ◌∷◌ : S → S → S
== T
pub data T : Type 0 where
  ◌∷◌ : T → T → T
== A
from L.S use S, ◌∷◌
mod X where
  from L.T use ◌∷◌
  infixl 5 ◌∷◌
mod X where
  f : S → S
  f s = s ∷ s
### plain-name-brought-back ok
== S
infixl 5 ◌∷◌
pub data S : Type 0 where
  ◌∷◌ : S → S → S
== A
from L.S use S, ◌∷◌ as q
mod X where
  pub data P : Type 0 where
    q : P
from X use P, q
t : P
t = q
f : S → S
f s = q s s
### unread-fixities-one-by-one ok
== S
infixl 5 ◌∷◌
pub data S : Type 0 where
  ◌∷◌ : S → S → S
pub data T : Type 0 where
  t : T
== M
mod M (n : L.O.N) where
pub data U : Type 0 where
  u : U
== A
from L.S use T, ◌∷◌ as q, t as q
mod _ (n : L.O.N) where
  from L.M n use u as q
  a : T
  a = q
### fixity-in-a-mutual-block ok
== S
infixr 5 ◌∷◌
pub data S : Type 0 where
  c : S
  ◌∷◌ : S → S → S
== A
from L.S use S, c, ◌∷◌
mod A (n : L.O.N) where
mutual
  data E : Type 0 where
    e : Id S (c ∷ c ∷ c) c → F → E
  data F : Type 0 where
    ◌∷◌ : F → E → F
### section-above-a-line-that-shares ok
== K
pub data E : Type 0 where
  e : E
== A
from L.O use N, z as q
mod X where
  mod _ (n : N) where
    from L.K use e as q
    t : N
    t = q
  from L.O use z as q
  u : N
  u = q
### fixity-in-its-own-type-in-a-section ok
== S
infixr 5 ◌∷◌
pub data S : Type 0 where
  e : S
  ◌∷◌ : S → S → S
== A
from L.S use S, e, ◌∷◌
mod X where
  mod _ (n : L.O.N) where
    data All : S → Type 0 where
      e : All e
      ◌∷◌ : (a l : S) → All l → All (a ∷ a ∷ l)
### a-plain-line-hides-no-constructor no another name
== S
infixl 5 ◌∷◌
pub data S : Type 0 where
  ◌∷◌ : S → S → S
== A
from L.S use ◌∷◌
mod B where
  pub data T : Type 0 where
    mk : T → T → T
mod _ (n : L.O.N) where
  infixl 5 ◌∷◌
  from B use mk as ◌∷◌
  t : L.O.N
  t = n
### shared-above-its-type-in-a-mutual-block ok
== A
use L.O.{N, z as q}
mod X where
  mutual
    data Q : Type 0 where
      r : Id N q q → P → Q
    data P : Type 0 where
      q : P
### one-type-since ok
== A
mod Y where
  pub data V : Type 0 where
    v w : V
mod X where
  from Y use v as c
from Y use w as c
mod X where
  y : Id Y.V c Y.v
  y = refl
### its-own-name-twice ok
== A
use L.O as N
mod X where
  from N use N
mod X where
  from N use N, one
  a : N
  a = one
### read-below-an-alias no further down
== A
from L.O use N, z
mod Y where
  pub one : N
  one = z
mod X where
  from Q use one
use Y as Q
### prelude-under-two no not in scope
== A
data Unit : Type 0 where
  one two : Unit
mod X where
  mod Unit where
    k : Type 1
    k = Type 0
  t : Type 0
  t = Unit {0}
### star-beside-a-block ok
== A
from L.O use N, z, Box
record Q : Type 0 where
  h : Box N
record Z : Type 0 where
  r : Q
  open r use *
  s : Id N (h).it z
mod h where
  b : N
  b = z
### read-below-a-refused-line no `nope` is not
== M
from L.O use N
mod M (n : N) where
pub f : N
f = n
== A
from L.O use N, z
d : N
d = z
use L.M nope as T
data T : Type 0 where
  f : T
mod f where
  g : L.K.U
  g = L.K.u
== K
pub data U : Type 0 where
  u : U
### globs-bring-no-block ok
== F
pub mod P
pub mod Q
pub from P use *
pub from Q use *
t : L.O.N
t = f
== F.P
from L.O use N, z
pub mod At where
  pub f : N
  f = z
pub from At use f
== F.Q
from L.O use N, z
pub mod At where
  pub g : N
  g = z
pub from At use g
### hidden-child-makes-no-ring ok
== P
pub mod Nat
pub mod X where
  use L.Nat
  pub g : L.O.N
  g = Nat.one
== P.Nat
pub mod D where
  from L.P.X use g
  pub h : L.O.N
  h = g
== Nat
pub one : L.O.N
one = L.O.z
### two-of-one-type ok
== A
from L.B use T, nil
mod X where
  from L.B use one as nil
  t : Id T nil T.one
  t = refl
data M : Type 0 where
  nil : M
== B
pub data T : Type 0 where
  nil one : T
### part-above-a-name ok
== A
from L.O use N, z
record R : Type 0 where
  infixl 6 ◌op◌
  ◌op◌ : N → N → N
  law : Id N (z op z) z
op : N
op = z
### plain ok
== A
from L.O use N, z, s
pub mod X where
  abbrev pub f : N
  f = z
  abbrev pub g : N
  g = s X.f
h : Id N X.g (s z)
h = refl
== B
from L.O use N, z, s
from L.A.X use g
use L.A.X
k : Id N g (s X.f)
k = refl
k2 : Id N L.A.X.f z
k2 = refl
### after-bare no not in scope
== A
from L.O use N, z, s
mod X where
  pub f : N
  f = z
h : N
h = f
### private no private
== A
from L.O use N, z, s
mod X where
  f : N
  f = z
h : N
h = X.f
### private-block no private
== A
from L.O use N, z, s
mod X where
  pub f : N
  f = z
== B
from L.O use N, z, s
h : N
h = L.A.X.f
### params ok
== A
from L.O use N, z, s
pub mod X (n : N) where
  abbrev pub f : N
  f = s n
  abbrev pub g : N
  g = s f
  t : Id N (L.A.X.f z) (s z)
  t = refl
  t2 : Id N X.f (s n)
  t2 = refl
h : Id N (X.g z) (s (s z))
h = refl
from X (s z) use g
h2 : Id N g (s (s (s z)))
h2 = refl
use X z as W
h3 : Id N W.f (s z)
h3 = refl
== B
from L.O use N, z, s
from L.A.X z use g
k : Id N g (s (s z))
k = refl
k2 : Id N (L.A.X.f z) (s z)
k2 = refl
### nested ok
== A
from L.O use N, z, s
pub mod Y (a : N) where
  abbrev pub p : N
  p = a
  pub mod X (b : N) where
    abbrev pub q : N
    q = s b
    abbrev pub r : N
    r = p
    u : Id N Y.X.q (s b)
    u = refl
  abbrev pub w : N
  w = X.r z
  from X a use q
  v : Id N q (s a)
  v = refl
  pub mod Z where
    pub from X use q as q2
h : Id N (Y.X.r z (s z)) z
h = refl
use Y z as W
h2 : Id N (W.X.r (s z)) z
h2 = refl
from Y.X z (s z) use r
h3 : Id N r z
h3 = refl
h4 : Id N (W.Z.q2 z) (s z)
h4 = refl
h5 : Id N (Y.Z.q2 z z) (s z)
h5 = refl
== B
from L.O use N, z, s
use L.A.Y z as W
from L.A.Y.X z (s z) use q, r
k : Id N q (s (s z))
k = refl
k1 : Id N r z
k1 = refl
k2 : Id N (W.X.r (s z)) z
k2 = refl
k3 : Id N (W.Z.q2 z) (s z)
k3 = refl
### first no does not take
== A
from L.O use N, z, s
mod Y where
  pub p : N
  p = z
mod X (b : N) where
  pub from Y use p
### first-field no does not take
== A
mod Y where
  pub record R (A : Type 0) : Type 0 where
    pub x : A
mod X (B : Type 0) where
  pub from Y.R use x
### first-none ok
== A
from L.O use N, z, s
mod A (a : N) where
pub mod Y where
  abbrev pub p : N
  p = a
pub mod X where
  pub from Y use p
h1 : Id N X.p a
h1 = refl
== B
from L.O use N, z, s
from L.A.X z use p
use L.A z as F
k : Id N p z
k = refl
k2 : Id N F.X.p z
k2 = refl
k4 : Id N (L.A.X.p z) z
k4 = refl
### staged ok
== A
from L.O use N, z, s
mod Y (a : N) where
  pub mod X (b : N) where
    pub p : N
    p = a
use Y z as W
from W.X z use p
### below-inside ok
== A
from L.O use N, z, s
mod K where
  pub mod R where
    pub p : N
    p = z
  q : N
  q = R.p
use K.R
h : N
h = R.p
### field-on ok
== A
mod Y where
  pub record R : Type 1 where
    pub x : Type 0
pub from Y use R, R.x
== B
from L.A use R, x
h : R → Type 0
h = x
### data ok
== A
from L.O use N, z, s
pub mod X (A : Type 0) where
  pub data T : Type 0 where
    c : A → T
    z : T
  abbrev pub f : T → N
  f (c _) = s z
  f z = z
  pub record R : Type 0 where
    pub x : A
  abbrev pub g : R → A
  g r = r.x
h : Id N (X.f N (X.c z)) (s z)
h = refl
h2 : X.T N
h2 = X.T.c z
h3 : X.T N → N
h3 (X.c n) = n
h3 X.z = z
h4 : X.R N → N
h4 = X.R.x
from X use T, c
h5 : T N
h5 = c z
from X.T use z as tz
h6 : T N
h6 = tz
== B
from L.O use N, z, s
from L.A.X use T, c, R
k : T N → N
k (c n) = n
k T.z = z
k2 : R N
k2 = record { x = z }
k3 : R N → N
k3 = R.x
### hides ok
== A
from L.O use N, z, s
abbrev f : N
f = z
mod X where
  abbrev pub f : N
  f = s L.A.f
  t : Id N f (s z)
  t = refl
h : Id N f z
h = refl
h2 : Id N X.f (s z)
h2 = refl
### above-hide no further down
== A
from L.O use N, z, s
f : N
f = z
mod X where
  g : N
  g = f
  f : N
  f = z
### above-block no further down
== A
from L.O use N, z, s
g : N
g = X.f
mod X where
  pub f : N
  f = z
### twice no again
== A
from L.O use N, z, s
mod X where
  pub f : N
  f = z
pub mod X where
  pub g : N
  g = z
### refused-parts no built-in
== A
from L.O use N, z, s
mod Prim where
  pub f : N
  f = z
mod Prim where
  pub g : N
  g = z
### refused-head-parts no `Nope` is not
== A
from L.O use N, z, s
mod X (a : Nope) where
  pub f : N
  f = z
mod X a where
  pub g : N
  g = z
### twice-apart no where it was first opened
== A
from L.O use N, z, s
mod X where
  pub f : N
  f = z
mod _ (a : N) where
  mod X where
    pub f : N
    f = z
### beside-def ok
== A
from L.O use N, z, s
abbrev pub X : N
X = z
pub mod X where
  abbrev pub f : N
  f = s X
pub mod Y where
  abbrev pub f : N
  f = z
abbrev pub Y : N
Y = s Y.f
h : Id N X.f Y
h = refl
== B
from L.O use N
from L.A use X, Y
use L.A.X
h : Id N X.f Y
h = refl
h2 : Id N L.A.Y.f X
h2 = refl
### beside-con no block
== A
from L.O use N, z
mod X where
  pub f : N
  f = z
data D : Type 0 where
  X : D
### beside-type ok
== A
from L.O use N, z, s
pub data T : Type 0 where
  a b : T
u : T
u = T.a
pub mod T where
  abbrev pub flip : T → T
  flip a = b
  flip T.b = a
  abbrev pub t : T
  t = T.flip T.a
h : Id T (T.flip T.a) T.b
h = refl
== B
from L.A use T
use L.A.T
k : Id T (T.flip T.a) T.b
k = refl
k2 : Id T L.A.T.t L.A.T.b
k2 = refl
### beside-type2 ok
== A
from L.O use N, z, s
pub mod T where
  abbrev pub I : Type 0
  I = N
pub data T : Type 0 where
  a : T.I → T
h : T
h = T.a z
### member no member
== A
from L.O use N, z, s
data T : Type 0 where
  a b : T
mod T where
  pub a : N
  a = z
### member2 no member
== A
from L.O use N, z, s
mod T where
  pub diag : N
  diag = z
data T : Type 0 where
  a b : T
### brought-type ok
== A
from L.O use N, z, s
u : N
u = N.z
pub mod N where
  abbrev pub two : N
  two = s (s N.z)
h : Id N N.two (N.s (s z))
h = refl
### levels ok
== A
from L.O use N, z, s
pub mod X {u} (A : Type u) where
  abbrev pub T : Type u
  T = A
  abbrev pub idf : A → A
  idf x = x
pub mod V {u} where
  abbrev pub U : Type (u + 1)
  U = Type u
from X {0} N use T
h : T
h = z
from V {0} use U
h2 : U
h2 = N
== B
from L.O use N, z, s
from L.A.X N use T, idf
from L.A.V {0} use U
k : T
k = idf z
k2 : U
k2 = N
### inside no open here
== A
from L.O use N, z, s
mod X (n : N) where
  pub f : N
  f = n
  from X z use f as g
  h : N
  h = g
### ops ok
== A
from L.O use N, z, s
pub mod X where
  infixl 6 ◌+◌
  abbrev pub ◌+◌ : N → N → N
  z + m = m
  s n + m = s (n + m)
  t : Id N (z + z + z) z
  t = refl
h : Id N (z X.+ z) z
h = refl
from X use ◌+◌
h2 : Id N (z + z + s z) (s z)
h2 = refl
### ops-gone no not in scope
== A
from L.O use N, z, s
mod X where
  infixl 6 ◌+◌
  pub ◌+◌ : N → N → N
  z + m = m
  s n + m = s (n + m)
h : N
h = z + z
### inst ok
== A
from L.O use N, z, s
record C : Type 0 where
  v : N
get : ⦃c : C⦄ → N
get ⦃c⦄ = c.v
mod X where
  instance i1 : C
  i1 = record { v = z }
  t : N
  t = get
mod Y where
  instance i2 : C
  i2 = record { v = s z }
  t : N
  t = get
### inst-gone no instance
== A
from L.O use N, z, s
pub record C : Type 0 where
  pub v : N
get : ⦃c : C⦄ → N
get ⦃c⦄ = c.v
mod X where
  instance pub i1 : C
  i1 = record { v = z }
t : N
t = get
### inst-back ok
== A
from L.O use N, z, s
pub record C : Type 0 where
  pub v : N
get : ⦃c : C⦄ → N
get ⦃c⦄ = c.v
mod X where
  instance pub i1 : C
  i1 = record { v = z }
from X use i1
t : N
t = get
### veil ok
== A
from L.O use N, z, s
abbrev one : N
one = z
mod X where
  from L.O use one
  t : Id N one (s z)
  unfolding one
  t = refl
h : Id N one z
h = refl
### pass-on ok
== A
from L.O use N, z, s
mod X where
  abbrev pub f : N
  f = z
pub from X use f
h : Id N f z
h = refl
== B
from L.O use N, z, s
from L.A use f
k : Id N f z
k = refl
### header ok
== A
pub mod X where
  use L.O as Q
  unfoldable pub from Q use one as uno
  pub from L.O use N
pub mod Y where
  pub from X use uno
from X use uno
h : X.N
h = uno
h2 : X.N
h2 = Y.uno
== B
from L.A.X use uno
use L.A.X
k : X.N
k = uno
### header-mod no header alone
== A
mod X where
  pub use L.O as M
q : Type 1
q = Type 0
### header-hides ok
== A
from L.O use N, z as one
mod K
pub mod X where
  pub from K use k
  pub from L.O use one
h : Id N one N.z
h = refl
h2 : N
h2 = X.k
== A.K
from L.O use N, z
pub k : N
k = z
### ring no further down
== A
mod X where
  pub from Y use a
mod Y where
  pub from X use a
q : Type 1
q = Type 0
### where ok
== A
from L.O use N, z, s
pub mod X (k : N) where
  abbrev pub f : N → N
  f n = g n where
    g : N → N
    g m = s k
  mutual
    pub ev : N → N
    ev z = k
    ev (s n) = od n
    pub od : N → N
    od z = z
    od (s n) = ev n
f : N
f = X.f z z
ev : N
ev = X.ev z z
### anon-in ok
== A
from L.O use N, z, s
pub mod X (a : N) where
  mod _ (b : N) where
    abbrev pub f : N
    f = b
  abbrev pub g : N
  g = f a
mod _ (c : N) where
  pub mod Y where
    abbrev pub y : N
    y = c
  t : Id N Y.y c
  t = refl
h : Id N (Y.y z) (X.f z z)
h = refl
from Y z use y
h2 : Id N y (X.g z)
h2 = refl
### child ok
== A
from L.O use N, z, s
mod K
mod X where
  pub f : N
  f = z
== A.K
from L.O use N, z, s
use L.A.X
k : Id N X.f z
unfolding X.f
k = refl
### pub-terms no cannot pass it on
== A
from L.O use N, z, s
mod Y (a : N) where
  pub y : N
  y = a
mod X where
  pub from Y z use y
### pub-through no cannot pass it on
== A
from L.O use N, z, s
mod Y (a : N) where
  pub y : N
  y = a
mod X where
  use Y z as W
  pub from W use y
### set no where no parameters stand
== A
from L.O use N, z, s
mod A (a : N) where
pub data P : N → Type 0 where
  p : (n : N) → P n
pub l0 : P a
l0 = p a
pub mod X (b : N) where
  pub l1 : P b
  l1 = p b
  pub ruleset rs = (l0, l1)
from X z use rs
h : P z
h = search rs
h1 : P a
h1 = search rs
### lines-in ok
== A
pub mod X where
  from L use O.N, O.z, O.s
  use L.O as Q
  from L.O.N use s as su
  abbrev pub f : Q.N
  f = su (s z)
  pub from L.O use one
== B
from L.O use N, z, s
h : Id N L.A.X.f (s (s z))
h = refl
h2 : N
h2 = L.A.X.one
### lines-gone no not in scope
== A
mod X where
  from L.O use N, z
  pub f : N
  f = z
h : N
h = X.f
### skip no `Nope` is not
== A
from L.O use N, z, s
mod _ (a : Nope) where
  mod X where
    pub f : N
    f = z
f : N
f = z
g : N
g = X.f z
### bad-head no `Nope` is not
== A
from L.O use N, z, s
mod X (a : Nope) where
  pub f : N
  f = z
g : N
g = X.f z
### con-share ok
== A
from L.O use N, z, s
data B : Type 0 where
  t f : B
mod X where
  a : B
  a = t
  pub data C : Type 0 where
    t z : C
  b : B
  b = t
  c : C
  c = t
  d : N
  d = z
e : X.C
e = X.t
e2 : B
e2 = t
### con-leak no not a constructor
== A
from L.O use N, z, s
data B : Type 0 where
  t f : B
mod X where
  pub data C : Type 0 where
    t : C
e : B
e = X.t
### own-path ok
== A
from L.O use N, z, s
mod A (a : N) where
mod X (b : N) where
  abbrev pub f : N
  f = b
  mod Y where
    t : Id N (L.A.X.f a z) z
    t = refl
u : Id N (L.A.X.f z a) (X.f a)
u = refl
### own-use ok
== A
from L.O use N, z
mod X where
  pub f : N
  f = z
mod Y where
  from L.A.X use f
  g : N
  g = f
### own-use2 no the file itself
== A
from L.O use N, z
mod A (a : N) where
mod X where
  pub f : N
  f = a
mod Y where
  from L.A.X use f
### own-use3 no the file itself
== A
from L.O use N, z
f : N
f = z
mod Y where
  from L.A use f
### glob-covered ok
== A
from L.O use N, z, s
mod K
pub from K use *
mod X where
  abbrev pub k : N
  k = s z
pub from X use k
h : Id N k (s z)
h = refl
== A.K
from L.O use N, z
pub k : N
k = z
### line-below no not in scope
== A
from L.O use N, z
mod X where
  mod L where
    pub k : N
    k = z
from L.O use s
### unfold-below no further down
== A
from L.O use N, z
q : N
q = z
mod X where
  unfolding q
  q : N
  q = z
### partial-lev ok
== A
from L.O use N, z, s
mod A {u} where
pub mod X {v} where
  abbrev pub T : Type ((u ⊔ v) + 1)
  T = Type (u ⊔ v)
from X {0} use T
h : Type u → T
h A = A
== B
from L.O use N, z, s
from L.A.X {0, 0} use T as T0
k0 : T0
k0 = N
### twice-applied no takes 0 explicit
== A
from L.O use N, z, s
mod X (a : N) where
  pub f : N
  f = a
use X z as W
from W z use f
h : N
h = f
### rec-open ok
== A
from L.O use N, z, s
pub mod X (A : Type 0) where
  pub record R : Type 0 where
    pub x : A
    pub y : N
  mod _ (r : R) where
    open r use x, y
    abbrev pub g : N
    g = y
h : Id N (X.g N (record { x = z; y = s z })) (s z)
h = refl
### derived ok
== A
from L.O use N, z, s
pub mod X where
  pub data T : Type 0 where
    a : T
    b : T → T
  u : Type 0
  u = T.NoConfusion N a a refl
v : Type 0
v = X.T.NoConfusion N X.a X.a refl
### same-inner ok
== A
from L.O use N, z, s
mod X where
  pub mod X where
    abbrev pub f : N
    f = z
  abbrev pub g : N
  g = X.f
h : Id N X.X.f X.g
h = refl
### two-dots ok
== A
from L.O use N, z, s
mod A (a : N) where
pub mod X (b : N) where
  abbrev pub f : N
  f = b
  abbrev pub g : N
  g = a
== B
pub from L.A .. use X.g
pub use L.A .. as AA
== C
from L.O use N, z, s
use L.B z as W
k : Id N (W.g (s z)) z
k = refl
k2 : Id N (W.AA.X.f (s z)) (s z)
k2 = refl
### two-dots2 ok
== A
from L.O use N, z, s
pub mod X (b : N) where
  abbrev pub f : N
  f = b
== B
pub from L.A.X .. use f
== C
from L.O use N, z, s
from L.B z use f
k : Id N f z
k = refl
### lone-alias ok
== A
from L.O use N, z, s
mod X where
  abbrev pub f : N
  f = z
use X as W
h : Id N W.f X.f
h = refl
### alias-inside ok
== A
from L.O use N, z, s
mod X (a : N) where
  abbrev f : N
  f = a
  mod Y where
    from X use f as g
    h : Id N g a
    h = refl
### line-over-block no another name
== A
from L.O use N, z, s
mod X where
  pub f : N
  f = z
mod Y where
  pub g : N
  g = z
use Y as X
### line-then-block no another name
== A
from L.O use N, z, s
mod Y where
  pub g : N
  g = z
use Y as X
mod X where
  pub f : N
  f = z
### inner-line-over-block ok
== A
from L.O use N, z, s
mod X where
  pub f : N
  f = z
mod Y where
  abbrev pub f : N
  f = s z
mod Z where
  use Y as X
  h : Id N X.f (s z)
  h = refl
### child-name no child
== A
from L.O use N, z, s
mod K
mod K where
  pub f : N
  f = z
== A.K
from L.O use N, z, s
pub k : N
k = z
### child-name-inner ok
== A
from L.O use N, z, s
mod K
mod X where
  mod K where
    abbrev pub k : N
    k = s z
  h : Id N K.k (s z)
  h = refl
h : N
h = K.k
== A.K
from L.O use N, z, s
pub k : N
k = z
### pub-in-anon no takes no
== A
from L.O use N, z, s
mod Y where
  pub g : N
  g = z
mod X where
  mod _ (a : N) where
    pub from Y use g
    h : N
    h = a
### pub-row-twice no another name
== A
from L.O use N, z, s
mod Y where
  pub s : N
  s = z
pub from Y use s
### pub-then-decl no already
== A
from L.O use N, z, s
mod Y where
  pub g : N
  g = z
mod X where
  pub from Y use g
  g : N
  g = z
### priv-param ok
== A
from L.O use N, z, s
data P : Type 0 where
  p : P
mod X (a : P) where
  f : N
  f = z
  g : N
  g = f
### unfold-line ok
== A
from L.O use N, z, s
q : N
q = z
mod X where
  unfolding q
  t : Id N q z
  t = refl
  pub w : N
  w = q
u : Id N X.w z
unfolding X.w q
u = refl
### unfold-the-files-of-that-name ok
== A
from L.O use N, z, s
q : N
q = z
mod X where
  q : Id N L.A.q z
  unfolding L.A.q
  q = refl
mod Y where
  mod _ (n : N) where
    mutual
      unfolding L.A.q
      q : N → Id N L.A.q z
      q z = refl
      q (s m) = q m
mod Z where
  unfolding q = (L.A.q)
  t : Id N L.A.q z
  unfolding q
  t = refl
### unfold-itself-bare no to unfold the file's `q`, write `package.L.A.q`
== A
from L.O use N, z, s
q : N
q = z
mod X where
  q : Id N L.A.q z
  unfolding q
  q = refl
### unfold-itself-by-its-block no cannot unfold itself
== A
from L.O use N, z, s
mod X where
  q : N
  unfolding L.A.X.q
  q = z
### unfold-by-an-outer-block no is not a definition that can be named
== A
from L.O use N, z, s
mod X where
  mod Y where
    q : N
    unfolding X.q
    q = z
### own-path-of-a-brought-name no write the path of the module that declares it
== A
from L.O use N, z, s, one
mod X where
  one : N
  one = L.A.one
### pattern ok
== A
from L.O use N, z, s
pub mod X where
  pattern abbrev pub two : N
  two = s (s z)
  f : N → N
  f two = z
  f _ = z
g : N → N
g X.two = z
g _ = z
from X use two
h : N → N
h two = z
h _ = z
### local-hides ok
== A
from L.O use N, z, s
record R : Type 0 where
  f : N
mod X where
  pub f : N
  f = z
h : R → N
h X = X.f
### open-in ok
== A
from L.O use N, z, s
record R : Type 0 where
  f : N
abbrev f : N
f = z
abbrev r : R
r = record { f = s z }
mod X where
  open r use f
  h : Id N f (s z)
  h = refl
h : Id N f z
h = refl
### applied-foreign-line no cannot pass it on
== M
from L.O use N, z, s
mod M (a : N) where
abbrev pub m : N
m = a
== A
from L.O use N, z, s
mod A (b : N) where
use L.M b as W
pub mod X where
  pub from W use m
### applied-abroad no cannot pass it on
== M
from L.O use N, z, s
mod M (a : N) where
abbrev pub m : N
m = a
== P
from L.O use N, z, s
pub from L.M z use m
== A
from L.O use N, z, s
mod A (b : N) where
pub mod X where
  pub from L.P use m
h : Id N X.m z
h = refl
== B
from L.O use N, z, s
from L.A.X (s z) use m
k : Id N m z
k = refl
k2 : Id N L.A.X.m z
k2 = refl
### own-levels no cannot pass it on
== A
from L.O use N, z, s
mod A (n : N) where
mod Y {u} where
  pub T : Type (u + 1)
  T = Type u
use Y {0} as W
mod X where
  pub from W use T
### own-con-kept ok
== A
pub data D : Type 0 where
  c : D
mod X where
  pub data E : Type 0 where
    c : E
from X use c
mod Y where
  data F : Type 0 where
    c : F
== B
k : L.A.D
k = L.A.c
### empty-levels ok
== A
from L.O use N, z, s
mod A {u} where
pub mod X where
  abbrev pub T : Type (u + 1)
  T = Type u
h : Type u → X.T
h A = A
== B
from L.O use N, z, s
from L.A.X {0} use T
k : T
k = N
### unfold-through ok
== A
from L.O use N, z
pub mod K where
  pub k : N
  k = z
mod I where
  pub from K use k as v
h : Id N I.v z
unfolding I.v
h = refl
### brought-con no brings it
== A
from L.O use N, z, s as P
mod P where
  pub k : N
  k = z
### prim no built-in
== A
from L.O use N, z
mod Prim where
  pub k : N
  k = z
### con-line ok
== A
from L.O use N, z, s
mod A (a : N) where
pub data Li : Type 0 where
  nil : Li
mod X where
  pub data V : Type 0 where
    nil one : V
from X use V, nil, one
u : V
u = nil
w : Li
w = nil
pub data K : Type 0 where
  one : K
x : K
x = one
y : V
y = one
== B
from L.O use N, z, s
from L.A z use Li, K, nil, one
k : Li
k = nil
k2 : K
k2 = one
### con-line-leak no not a constructor
== A
from L.O use N, z, s
pub data Li : Type 0 where
  nil : Li
pub mod X where
  pub data V : Type 0 where
    nil : V
from X use nil
== B
k : L.A.X.V
k = L.A.nil
### con-line-ends no not a constructor
== A
from L.O use N, z, s
data Li : Type 0 where
  nil : Li
mod X where
  pub data V : Type 0 where
    nil : V
mod _ (a : N) where
  from X use nil
  u : X.V
  u = nil
w : X.V
w = nil
### params-dropped no too many arguments
== A
from L.O use N, z, s
mod X (q : z z) where
  from L.O use one
### use-covered no member of the type
== A
from L.O use N, s
mod N where
  pub z : N
  z = s N.z
from N use z as y
### pub-member no member
== A
from L.O use N, z, s
mod T where
  pub from L.O use one as a
u : N
u = T.a
data T : Type 0 where
  a : T
### inst-leak no instance
== A
from L.O use N, z, s
pub record C : Type 0 where
  pub v : N
get : ⦃c : C⦄ → N
get ⦃c⦄ = c.v
mod X where
  instance pub i1 : C
  i1 = record { v = z }
  instance i2 : Nope
  i2 = z
t : N
t = get
### inst-refused-then-made no not in scope
== A
from L.O use N, z, s
pub record C : Type 0 where
  pub v : N
get : ⦃c : C⦄ → N
get ⦃c⦄ = c.v
mod X (n : N) where
  instance pub i1 : C
  i1 = nope
mod Y (A : Type 0) where
  from X use i1
  t : N
  t = get
### own-passes no cannot pass it on
== A
from L.O use N, z, s
mod A (n : N) where
mod Y (a : N) where
  abbrev pub f : N
  f = a
use Y n as W
mod X where
  pub from W use f
h : Id N (L.A.X.f z z) z
h = refl
### use-far-member ok
== A
pub data T : Type 0 where
  a : T
pub mod T where
  pub t : T
  t = a
== B
mod Y where
  from L.A.T use a, t
  u : L.A.T
  u = a
  v : L.A.T
  v = t
### nested-beside no it is a block
== A
from L.O use N, z
pub data T : Type 0 where
  a : T
mod Y where
  mod T where
    abbrev pub f : T
    f = T.a
  h : Id T T.f T.a
  h = refl
### nested-member ok
== A
from L.O use N, z
data T : Type 0 where
  a : T
mod Y where
  mod T where
    pub a : N
    a = z
### inst-hidden ok
== A
from L.O use N, z
record C : Type 0 where
  v : N
get : ⦃c : C⦄ → N
get ⦃c⦄ = c.v
instance i : C
i = record { v = z }
mod X where
  i : N
  i = z
  t : N
  t = get
### from-a-childs-block ok
== A
mod K
pub mod T where
  unfoldable pub from L.A.K.T use k
== A.K
from L.O use N, z
pub mod T where
  unfoldable pub k : N
  k = z
== B
from L.O use N, z
h : Id N L.A.T.k z
unfolding L.A.T.k
h = refl
### use-itself ok
== A
from L.O use N, z
mod X where
  pub f : N
  f = z
use X
h : N
h = X.f
### two-fixities no fixity
== A
data Li : Type 0 where
  infixr 5 ◌∷◌
  e : Li
  ◌∷◌ : Li → Li → Li
mod X where
  data V : Type 0 where
    infixl 5 ◌∷◌
    ◌∷◌ : Li → Li → V
### by-prefix no not a constructor
== A
mod XY where
  pub data D : Type 0 where
    d : D
from XY use d as cc
mod X where
  pub data C : Type 0 where
    cc : C
h : XY.D
h = X.cc
### own-clauses ok
== A
from L.O use N, z, s
mod X (k : N) where
  abbrev pub f : N → N
  f z = k
  f (s n) = s (X.f n)
  pub data T : Type 0 where
    a : T
    b : X.T → X.T
  mutual
    e : N → N
    e z = z
    e (s n) = X.o n
    o : N → N
    o z = z
    o (s n) = X.e n
h : Id N (X.f z (s z)) (s z)
h = refl
### own-where no has no `f`
== A
from L.O use N, z, s
mod X where
  f : N → N
  f z = z
  f (s n) = g where
    g : N
    g = X.f n
### pub-dropped no another name
== A
from L.O use N, z
pub from L.O use one as f
mod X where
  pub f : N
  f = z
from X use f
pub from X use f
### glob-top no only in the header
== A
from L.O use N, z, s
mod X where
  pub f : N
  f = z
from X use *
### def-private-block no `pub` too
== A
from L.O use N, z, s
pub record R : Type 0 where
  pub v : N
pub X : R
X = record { v = z }
mod X where
  pub v : N
  v = s z
== B
from L.O use N, z, s
h : N
h = L.A.X.v
### def-own-above no no member
== A
from L.O use N, z, s
record R : Type 0 where
  v : N
X : R
X = record { v = z }
h : N
h = L.A.X.v
mod X where
  pub v : N
  v = s z
### prelude-name ok
== A
from L.O use N, z, s
mod V where
  pub x : N
  x = z
  y : N
  y = V.x
mod T where
  b : N
  b = V.x
### applied-con no another name
== M
mod M (A : Type 0) where
pub data D : Type 0 where
  mk : D
== A
from L.O use N, z, s
data E : Type 0 where
  mk : E
from L.M N use mk
### inst-other-name ok
== M
from L.O use N, z
pub record C : Type 0 where
  pub v : N
instance pub i : C
i = record { v = z }
== A
from L.O use N, z, s
from L.M use C, i, i as k
get : ⦃c : C⦄ → N
get ⦃c⦄ = c.v
mod X where
  i : N
  i = z
  t : N
  t = get
### inst-hidden-above ok
== A
from L.O use N, z
record C : Type 0 where
  v : N
get : ⦃c : C⦄ → N
get ⦃c⦄ = c.v
instance i : C
i = record { v = z }
mod X where
  t : N
  t = get
  i : N
  i = z
### unfold-row ok
== A
from L.O use N, z, s
pub mod Y where
  pub from L.O use one as u
h : Id N Y.u (s z)
unfolding Y.u
h = refl
### alias-outlives ok
== A
from L.O use N, z, s
mod T where
  pub T : N
  T = z
mod Z where
  use T as Z
### field-as-con no another name
== A
from L.O use N, z, s
data D : Type 0 where
  f : D
mod X where
  pub record R : Type 0 where
    pub f : N
  pub data E : Type 0 where
    f : E
from X.R use f
### type-in-its-block ok
== A
from L.O use N, z, s
mod Y where
  pub record X : Type 0 where
    pub a : N
mod X where
  from Y use X
  pub a : N
  a = z
### ports-form ok
== A
from L.O use N, z, s
pub mod T where
  pub record T : Type 0 where
    pub a : N
  abbrev pub f : T → N
  f t = t.a
pub from T use T
h : T → N
h t = T.f t
h2 : T → N
h2 = T.a
== B
from L.O use N, z, s
from L.A use T
use L.A.T
k : T → N
k = T.f
### ports-form-covered no another name
== A
from L.O use N, z, s
mod T where
  pub record T : Type 0 where
    pub a : N
  pub a : N
  a = z
from T use T
### con-behind-type ok
== A
from L.O use N, z, s
data D : Type 0 where
  c : D
mod X where
  pub data E : Type 0 where
    c : E
from X.E use c
h : X.E
h = c
k : D
k = c
### inst-both no instance
== A
from L.O use N, z, s
record C : Type 0 where
  v : N
get : ⦃c : C⦄ → N
get ⦃c⦄ = c.v
instance i : C
i = record { v = z }
mod X where
  instance i : C
  i = record { v = s z }
  t : N
  t = get
### open-beside no already
== A
from L.O use N, z, s
record R : Type 0 where
  x : N
r : R
r = record { x = z }
mod x where
  pub n : N
  n = z
open r use x
### share-in-block ok
== K
pub mod T
== K.T
from L.O use N, z, s
pub lt : N
lt = z
== J
from L.O use N, z, s
pub record T : Type 0 where
  pub f : N
== A
from L.O use N, z, s
mod X where
  use L.K.T
  from L.J use T
  a : T → N
  a = T.f
  b : N
  b = T.lt
mod Y where
  from L.J use T
  use L.K.T
  a : T → N
  a = T.f
  b : N
  b = T.lt
### share-ends no `T
== K
pub mod T
== K.T
from L.O use N, z, s
pub lt : N
lt = z
== A
from L.O use N, z, s
mod X where
  use L.K.T
  b : N
  b = T.lt
c : N
c = T.lt
### blank-param ok
== A
from L.O use N, z, s
mod X (x : _) where
  f : Id N x x
  f = refl
### alias-then-type ok
== A
from L.O use N, z, s
mod Z where
  pub c : N
  c = z
mod Y where
  pub data T : Type 0 where
    c : T
use Z as T
from Y use T
h : T
h = T.c
### glob-in-a-block no only in the header
== A
mod K
mod W where
  pub from K use *
== A.K
from L.O use N, z, s
pub k : N
k = z
### refused-instance no `nope` is not
== A
from L.O use N, z, s
pub record C : Type 0 where
  pub v : N
get : ⦃i : C⦄ → N
get ⦃i⦄ = i.v
mod W (p : N) where
  instance pub i : C
  i = nope
mod Y {u} (A : Type u) where
  from W use i
  pub t : N
  t = get
### prim-stays no not a constructor
== A
from L.O use N, z, s
mod Prim where
  abbrev pub ⊥ : Type 0
  ⊥ = N
h : package.Prim.⊥
h = z
### shared-stays ok
== K
pub mod T
== K.T
from L.O use N, z, s
pub f : N
f = z
== J
from L.O use N, z, s
pub record T : Type 0 where
  pub f : N
== A
from L.O use N, z, s
use L.K.T
from L.J use T
mod X where
  mod Y where
    from L.J use T
    a : T → N
    a = T.f
b : T → N
b = T.f
### ports-form-line ok
== A
from L.O use N, z, s
mod A {w} where
pub mod Q where
  pub record Q : Type 0 where
    pub a : N
  pub k : N
  k = z
h : N
h = Q.k
pub from Q use Q
### bare-beside-block no further down
== A
from L.O use N, z, s
f : N
f = z
mod W where
  mod f where
    pub x : N
    x = z
  g : N
  g = f
  f : N
  f = s z
### def-above-nested no no member
== A
from L.O use N, z, s
record R : Type 0 where
  a : N
mod W where
  X : R
  X = record { a = z }
  t : N
  t = W.X.a
  mod X where
    pub a : N
    a = z
### def-private-nested no `pub` too
== A
from L.O use N, z, s
pub record R : Type 0 where
  pub a : N
pub mod W where
  pub X : R
  X = record { a = z }
  mod X where
    pub a : N
    a = z
== B
from L.O use N, z, s
h : N
h = L.A.W.X.a
### module-then-type no further down
== K
pub mod T
== K.T
from L.O use N, z, s
pub f : N
f = z
== J
from L.O use N, z, s
pub record T : Type 0 where
  pub f : N
== A
from L.O use N, z, s
mod X where
  use L.K.T
  a : N
  a = T.f
  from L.J use T
### use-covered-module no member of the type
== K
pub mod T
== K.T
from L.O use N, z, s
pub f : N
f = z
== J
from L.O use N, z, s
pub record T : Type 0 where
  pub f : N
== A
from L.O use N, z, s
use L.K.T
from L.J use T
mod X where
  from T use f
### pub-own-con no another name
== A
mod X where
  pub data D : Type 0 where
    c : D
  pub from X use c
### child-covered no further down
== A
from L.O use N, z, s
mod K
mod X where
  a : N
  a = K.k
  record K : Type 0 where
    k : N
== A.K
from L.O use N, z, s
pub k : N
k = z
### open-covered no further down
== A
from L.O use N, z, s
mod W where
  b : N
  b = z
  mod X where
    a : N
    a = W.b
    record W : Type 0 where
      b : N
### prelude-name-leading ok
== A
mod Discrete where
  pub from L.O use one
pub mod M where
  pub x : L.O.N
  x = Discrete.one
mod Id where
  pub g : L.O.N
  g = L.O.z
  h : L.O.N
  h = Id.g
### face-of-a-block ok
== B
from L.O use N, z, s
pub record M : Type 0 where
  pub f : N
pub mod M where
  pub record N2 : Type 0 where
    pub g : N
  pub mod N2 where
    pub one : N
    one = z
== A
from L.B use M
mod M where
  pub from L.B.M use N2
  pub mod N2 where
    pub from L.B.M.N2 use one
h : L.O.N
h = M.N2.one
k : M.N2 → L.O.N
k = M.N2.g
### face-of-a-block-def ok
== B
from L.O use N, z, s
pub M : N
M = z
pub mod M where
  pub N2 : N
  N2 = z
  pub mod N2 where
    pub one : N
    one = z
== A
from L.B use M
mod M where
  pub from L.B.M use N2
  pub mod N2 where
    pub from L.B.M.N2 use one
h : L.O.N
h = M.N2.one
### line-hides-later ok
== A
from L.O use N, z, s
mod T where
  pub from L.O use one as x
x : N
x = z
mod T where
  pub y : Id N x (s z)
  unfolding x
  y = refl
w : Id N x z
unfolding x
w = refl
mod T where
  v : Id N x T.x
  v = refl
### item-over-block ok
== B
from L.O use N, z, s
pub record M : Type 0 where
  pub f : N
== A
from L.O use N, z, s
mod M where
  abbrev pub f : N
  f = z
mod S where
  pub from L.B use M
  a : M → N
  a = M.f
h : Id N M.f z
h = refl
### type-beside-outer-block no no field
== B
from L.O use N, z, s
pub record M : Type 0 where
  pub f : N
== A
from L.O use N, z, s
mod M where
  pub g : N
  g = z
mod S where
  from L.B use M
  a : N
  a = M.g
### def-in-its-block no projects
== A
from L.O use N, z, s
mod Y where
  pub X : N
  X = z
mod X where
  from Y use X
  a : N
  a = X
  b : N
  b = X.a
### passed-fixity no fixity
== B
from L.O use N, z, s
infixl 6 ◌+◌
pub ◌+◌ : N → N → N
a + b = a
== A
mod X where
  infixr 6 ◌+◌
  pub from L.B use ◌+◌
### bundle-alone no too many arguments
== A
from L.O use N, z, s
f : N
f = z
mod X (a : z z) where
  unfolding K = f
### applied-over-block ok
== A
from L.O use N, z, s
pub record R : Type 0 where
  pub a : N
mod Q where
  abbrev pub a : N
  a = s z
mod Y where
  abbrev pub Q : R
  Q = record { a = z }
mod Z (n : N) where
  abbrev pub Q : R
  Q = record { a = n }
mod X where
  from Z z use Q
  t : Id N Q.a z
  t = refl
### line-above-hiding no further down
== A
from L.O use N, z, s
pub record R : Type 0 where
  pub a : N
mod Q where
  abbrev pub a : N
  a = s z
mod Y where
  abbrev pub Q : R
  Q = record { a = z }
mod Z (n : N) where
  abbrev pub Q : R
  Q = record { a = n }
mod X where
  from Q use a
  from Y use Q
### fin-in-a-block ok
== A
from L.O use N, z, s
mod X where
  data Fin : N → Type 0 where
    z : {n : N} → Fin (s n)
    s : {n : N} → Fin n → Fin (s n)
  one : Fin (s (s z))
  one = s z
mod Y where
  from L.O use z as a, s as b
  data Fin : N → Type 0 where
    a : {n : N} → Fin (b n)
    b : {n : N} → Fin n → Fin (b n)
### twice-bare no not in scope
== A
from L.O use N, z, s
mod A where
  pub f : N
  f = z
mod B where
  pub f : N
  f = z
from A use f
mod X where
  use B as f
  t : N
  t = f
  from B use f
### twice-by-a-line no further down
== K
pub mod T
== K.T
from L.O use N, z, s
pub f : N
f = z
== J
from L.O use N, z, s
pub record T : Type 0 where
  pub f : N
== A
mod X where
  use L.K.T
  from T use f as g
  from L.J use T
### refused-open-then-declared no not in scope
== A
from L.O use N, z, s
g : N
g = z
mod Y where
  open r use g
  g : N
  g = L.M.x
### module-between ok
== K
from L.O use N, z, s
pub record R : Type 0 where
  pub c : N
abbrev pub T : R
T = record { c = s z }
== A
from L.O use N, z, s
mod X where
  from L.K use T
  a : Id N T.c (s z)
  a = refl
mod Y where
  pub c : N
  c = z
use Y as T
mod X where
  t : Id N T.c (s z)
  t = refl
### kept-by-a-line no `pub`
== A
mod X where
  from L.O use one
h : L.O.N
h = X.one
### nested-beside-a-line ok
== B
from L.O use N, z, s
pub record M : Type 0 where
  pub f : N
pub record O : Type 0 where
  pub f : N
== A
from L.O use N, z, s
use L.O
mod M where
  pub g : N
  g = z
mod S where
  pub from L.B use M, O
  pub mod M where
    abbrev pub h : N
    h = z
  pub mod O where
    abbrev pub h : N
    h = M.h
  a : M → N
  a = M.f
t : Id N S.O.h S.M.h
t = refl
u : N
u = O.one
v : N
v = M.g
### type-inside no no constructor
== K
pub data Q : Type 0 where
  q : Q
== A
pub mod Q where
  pub from L.K use Q, q
  abbrev pub r : Q
  r = Q.q
  t : Id Q Q.r q
  t = refl
u : Id Q.Q Q.r Q.q
u = refl
### pub-con-order ok
== A
from L.O use N, z, s
mod B where
  pub data U : Type 0 where
    z : U
mod X where
  pub from B use z
  pub from L.O use z
a : N
a = X.z
b : B.U
b = X.z
### def-between-parts no no member
== A
from L.O use N, z, s
pub record R : Type 0 where
  pub a : N
mod W where
  pub X : R
  X = record { a = z }
t : N
t = W.X.a
mod W where
  pub mod X where
    pub a : N
    a = z
### own-instance-stays no instance
== A
from L.O use N, z, s
pub record C : Type 0 where
  pub v : N
get : ⦃c : C⦄ → N
get ⦃c⦄ = c.v
instance pub i : C
i = record { v = z }
mod Q where
  instance pub j : C
  j = record { v = s z }
  pub instances S = (j)
mod P where
  pub instances S = (i)
from P use S
mod R where
  from Q use S
  t : N
  t = get
### unfold-block-below no further down
== A
from L.O use N, z, s
mod Y where
  pub f : N
  f = z
mod X where
  unfolding Y.f
  t : N
  t = z
  mod Y where
    pub f : N
    f = z
### own-path-beside-brought no L.A.T.c
== K
from L.O use N, z, s
pub record T : Type 0 where
  pub c : N
== A
from L.O use N, z, s
pub from L.K use T
pub mod T where
  pub c : N
  c = z
h : N
h = L.A.T.c
### member-above-own-type no has no
== A
from L.O use N, z, s
record T : Type 0 where
  c : N
mod W where
  mod T where
    pub x : N
    x = z
  a : L.A.T → N
  a = T.c
  data T : Type 0 where
    c : T
### member-above-own-type-prelude no further down
== A
mod Dec where
  pub x : Type 1
  x = Type 0
a : ⊥ → Dec ⊥
a = Dec.yes
data Dec : Type 0 where
  yes : Dec
### fixity-by-a-line no ◌∷◌
== A
data Li : Type 0 where
  infixr 5 ◌∷◌
  e : Li
  ◌∷◌ : Li → Li → Li
mod B where
  pub data V : Type 0 where
    ◌∷◌ : Li → Li → V
mod X where
  infixl 5 ◌∷◌
  from B use ◌∷◌
### fixity-of-a-line-around no fixity
== A
mod B where
  infixl 5 ◌+◌
  pub ◌+◌ : Type 0 → Type 0 → Type 0
  a + b = a
from B use ◌+◌
mod X where
  infixr 5 ◌+◌
  q : Type 1
  q = Type 0
### type-over-block-hides no has no
== B
from L.O use N, z, s
pub record M : Type 0 where
  pub f : N
== A
from L.O use N, z, s
mod M where
  pub f : N
  f = z
  pub g : N
  g = z
mod S where
  from L.B use M
  a : N
  a = M.g
### member-in-own-type no has no
== A
from L.O use N, z, s
mod W where
  mod N where
    pub x : L.O.N
    x = z
  data N : L.O.N → Type 0 where
    c : N N.z
### known-ends ok
== A
from L.O use N, z, s
mod K
mod X where
  mod K where
    pub k : N
    k = z
  a : N
  a = K.k
b : N
b = K.k
== A.K
from L.O use N, z, s
pub k : N
k = z
### leaf-hides-its-head ok
== A
from L.O use N, z, s
mod T where
  pub record T : Type 0 where
    pub a : N
  pub f : N
  f = z
mod X where
  from T use T, f
  g : T → N
  g t = f
### head-above-its-item ok
== K
pub mod T
== K.T
from L.O use N, z, s
pub record T : Type 0 where
  pub a : N
pub f : N
f = z
== A
from L.O use N, z, s
use L.K.T
mod X where
  from T use f
  from T use T
  g : T → N
  g t = f
### same-twice ok
== A
mod X where
  from L.O use N, z
  a : N
  a = z
  from L.O use z
### item-then-block-later ok
== B
from L.O use N, z, s
pub record U : Type 0 where
  pub a : N
== A
from L.O use N, z, s
mod T where
  from L.B use U
  f : U → N
  f u = U.a u
mod T where
  mod U where
    pub g : U → N
    g = f
  h : U → N
  h = U.g
### section-new ok
== A
from L.O use N, z, s
mod W (a : N) where
  pub s : N
  s = a
mod _ (n : N) where
  from W n use s
  t : N
  t = s
### two-sections ok
== A
from L.O use N, z, s
mod W (a : N) where
  pub w : N
  w = a
mod _ (n : N) where
  from W n use w
  t : N
  t = w
mod _ (n : N) where
  from W z use w
  u : N
  u = w
### file-name-below no further down
== A
from L.O use N, z, s
mod X where
  a : L.O.N
  a = L.O.z
data L : Type 0 where
  c : L
### line-hides-own-instance ok
== A
from L.O use N, z, s
record C : Type 0 where
  v : N
get : ⦃c : C⦄ → N
get ⦃c⦄ = c.v
instance i : C
i = record { v = z }
mod X where
  from L.O use one as i
  t : N
  t = get
### instance-hidden-ahead ok
== M
from L.O use N, z, s
pub record C : Type 0 where
  pub v : N
instance pub i : C
i = record { v = z }
== A
from L.O use N, z, s
from L.M use C, i
get : ⦃c : C⦄ → N
get ⦃c⦄ = c.v
mod X where
  t : N
  t = get
  from L.O use one as i
### pattern-ahead no further down
== A
data B : Type 0 where
  t f : B
mod Y where
  pub data D : Type 0 where
    t : D
mod X where
  g : B → B
  g t = f
  g f = f
  from Y use t
### item-over-child ok
== B
from L.O use N, z, s
pub record K : Type 0 where
  pub k : N
== A
from L.O use N, z, s
mod K
mod X where
  from L.B use K
  a : K → N
  a = K.k
b : N
b = K.k
== A.K
from L.O use N, z, s
pub k : N
k = z
### item-over-child-above no further down
== B
from L.O use N, z, s
pub record K : Type 0 where
  pub k : N
== A
from L.O use N, z, s
mod K
mod X where
  a : N
  a = K.k
  from L.B use K
== A.K
from L.O use N, z, s
pub k : N
k = z
### ports-form-field-like-a-line ok
== A
from L.O use N
pub mod T where
  from L.O use one
  pub record T : Type 0 where
    pub one : N
pub from T use T
h : T → N
h = T.one
### kept-name-covered no another name
== A
mod Y where
  pub data X : Type 0 where
    c : X
mod X where
  c : Y.X
  c = Y.X.c
from Y use X
### alias-of-own-instance no instance
== A
from L.O use N, z, s
pub record C : Type 0 where
  pub v : N
get : ⦃c : C⦄ → N
get ⦃c⦄ = c.v
mod Y where
  instance pub j : C
  j = record { v = z }
mod X where
  instance i : C
  i = record { v = s z }
  from X use i as j
  mod W where
    from Y use j
    t : N
    t = get
### fixity-below-a-line no fixity
== A
mod B where
  pub data M : Type 0 where
    infixr 5 ◌∷◌
    ◌∷◌ : M → M → M
from B use ◌∷◌
data D : Type 0 where
  infixl 5 ◌∷◌
  ◌∷◌ : D → D → D
### alias-of-an-open-block no open here
== A
from L.O use N, z, s
mod X where
  k : N
  k = z
  use X as T
### block-like-a-prelude-constructor ok
== A
from L.O use N, z
mod Y where
  mod refl where
    f : N
    f = z
  t : Id N z z
  t = refl
### block-then-its-type ok
== A
from L.O use N, z, s
mod R where
  pub record R : Type 0 where
    pub a : N
  pub ext : N
  ext = z
mod U where
  use L.A.R
  from L.A.R use R
  f : R → N
  f r = R.ext
  g : R → N
  g = R.a
### type-above-its-blocks-alias no further down
== A
mod R where
  pub record R : Type 0 where
    pub a : L.O.N
mod V where
  from R use R
  use L.A.R
### ports-form-data ok
== A
pub mod T where
  pub data T : Type 0 where
    c : T
pub from T use T
h : T
h = T.c
### section-plain-new no another name
== A
from L.O use N, z, s
mod W where
  pub s : N
  s = z
mod _ (n : N) where
  from W use s
  t : N
  t = s
### section-alias-over-block no another name
== M
from L.O use N, z, s
mod M (a : N) where
pub m : N
m = a
== A
from L.O use N, z, s
mod B where
  pub m : N
  m = z
mod X where
  mod _ (n : N) where
    use L.M n as B
    t : N
    t = B.m
### section-two-kinds no further down
== M
from L.O use N, z, s
mod M (a : N) where
pub c : N
c = a
pub record T : Type 0 where
  pub c : N
== A
from L.O use N, z, s
mod X where
  mod _ (n : N) where
    use L.M n as T
    t : N
    t = T.c
    from L.M z use T
### child-before-a-definition ok
== A
from L.O use N, z, s
mod K
from K z use k
mod _ (n : N) where
  from K n use k as j
  a : N
  a = j
b : N
b = K.k z
K : N
K = k
== A.K
from L.O use N, z, s
mod K (a : N) where
pub k : N
k = a
### constructor-since-under-a-block no not in scope
== A
from L.O use N, z, s
mod X where
  mod a where
    k : N
    k = z
data U : Type 0 where
  a b : U
mod X where
  f : U → N
  f a = z
### constructor-since-shared no a
== A
from L.O use N, z, s
mod X where
  k : N
  k = z
data U : Type 0 where
  a b : U
mod X where
  f : U → N
  f b = z
  data V : Type 0 where
    b : V

### type-of-a-child ok
== A
mod Bag
pub mod X where
  pub from Bag use Bag
  t : Bag
  t = Bag.e
== A.Bag
pub data Bag : Type 0 where
  e : Bag
### type-of-an-open-block ok
== A
mod Q where
  data Q2 : Type 0 where
    e : Q2
  mod Y where
    from Q use Q2 as Q
    t : Q
    t = Q.e
### same-operator-other-fixity no another name
== A
mod B where
  infixl 5 ◌+◌
  pub ◌+◌ : Type 0 → Type 0 → Type 0
  a + b = a
infixr 5 ◌+◌
from B use ◌+◌
mod _ (n : Type 0) where
  from B use ◌+◌
  t : Type 0
  t = n + n + n
### section-between-openings no another name
== A
from L.O use N, z, s
mod B where
  pub record Y : Type 0 where
    pub c : N
mod Y where
  pub k : N
  k = z
mod _ (n : N) where
  from B use Y
  a : Y → N
  a = Y.c
mod Y where
  pub from L.O use one as c
### own-head-under-a-cover no further down
== A
from L.O use N, z, s
mod Q where
  pub a : N
  a = z
mod X where
  use Q as Q
  record Q : Type 0 where
    a : N
### own-head-then-another-module no further down
== A
from L.O use N, z, s
mod Q where
  pub a : N
  a = z
  pub v : N
  v = z
mod X where
  from Q use a as u, v as Q
  use L.O as Q
### through-its-own-name ok
== K
pub mod T
== K.T
from L.O use N, z, s
pub data T : Type 0 where
  c : T
pub f : N
f = z
pub g : N
g = z
== A
from L.O use N, z, s
use L.K.T
mod X where
  from T use T, f
  from T use g
  a : T → N
  a t = T.g
mod X where
  from T use T, f
  b : T
  b = T.c
### through-a-childs-name ok
== A
from L.O use N, z, s
mod T
mod X where
  from T use T
  from T use g
  a : T → N
  a t = T.f
== A.T
from L.O use N, z, s
pub data T : Type 0 where
  c : T
pub f : N
f = z
pub g : N
g = z
### plain-then-pub ok
== A
pub mod X where
  from L.O use N, z
  a : N
  a = z
  pub from L.O use z
  b : N
  b = z
== B
h : L.O.N
h = L.A.X.z
### line-hides-no-late-instance no instance
== A
from L.O use N, z, s
pub record C : Type 0 where
  pub v : N
get : ⦃c : C⦄ → N
get ⦃c⦄ = c.v
mod Y where
  instance pub i : C
  i = record { v = z }
mod Z where
  instance pub i : C
  i = record { v = s z }
from Y use i
mod X where
  from Z use i
  t : N
  t = get
### same-instance-again ok
== A
from L.O use N, z, s
pub record C : Type 0 where
  pub v : N
get : ⦃c : C⦄ → N
get ⦃c⦄ = c.v
mod Y where
  instance pub i : C
  i = record { v = z }
mod Z where
  instance pub i : C
  i = record { v = s z }
from Y use i
mod X where
  t : N
  t = get
  from Y use i
  u : N
  u = get
### hidden-constructor-stays-hidden no not a constructor
== A
data D : Type 0 where
  c : D
mod Y where
  pub c : Type 1
  c = Type 0
mod W where
  from Y use c
  mod X where
    data E : Type 0 where
      c : E
    t : D
    t = c
### brought-since-under-a-block no not in scope
== A
from L.O use N, z, s
mod B where
  pub data U : Type 0 where
    a b : U
mod X where
  mod a where
    k : N
    k = z
from B use a
mod X where
  f : B.U → N
  f a = z
### head-above-a-value no further down
== A
from L.O use N, z, s
pub record R : Type 0 where
  pub a : N
mod V where
  pub V : R
  V = record { a = z }
  pub a : N
  a = z
mod X where
  from V use a
  from V use V
### head-above-a-module no further down
== A
from L.O use N, z, s
mod V where
  pub c : N
  c = z
  pub mod V where
    pub c : N
    c = z
mod X where
  from V use c as a
  use V.V
### derived-since no another name
== A
mod B where
  pub data Y : Type 0 where
    y : Y → Y
mod Y where
  Below : Type 1
  Below = Type 0
from B use Y
### open-in-a-where-over-a-block no further down
== A
from L.O use N, z, s
record S : Type 0 where
  a : N
record R : Type 0 where
  h : S
mod h where
  pub a : N
  a = z
f : R → N
f r = g where
  g : N
  g = h.a
  open r use h
### derived-by-a-row no another name
== A
mod B where
  pub data Y : Type 0 where
    y : Y → Y
mod Y where
  pub from L.O use one as diag
from B use Y
### section-above-a-block no another name
== A
from L.O use N, z, s
mod Y where
  pub record T : Type 0 where
    pub v : N
mod _ (n : N) where
  from Y use T
  a : T → N
  a = T.v
mod T where
  pub v : N
  v = z
### file-name-below-outside ok
== A
mod X where
  a : Type 1
  a = Type 0
b : L.O.N
b = L.O.z
data L : Type 0 where
  c : L
### a-line-reads-the-nearer ok
== A
from L.O use N, z as f, s
mod M (n : N) where
  abbrev pub v : N
  v = n
mod W where
  abbrev f : N
  f = s N.z
  mod X where
    from M f use v as f
    q : Id N f (s N.z)
    q = refl
### same-type-constructor no another name
== A
mod X where
  pub data T : Type 0 where
    c d : T
from X use T, d as c
mod _ (n : T) where
  from X use c
  h : T
  h = c
### refused-alias-again no `nope` is not
== A
from L.O use N, z, s
mod P (n : N) where
  pub y : N
  y = n
use P nope as Q
mod T where
  use Q as Q
### prelude-stays-hidden no it is a block
== A
data Dec : Type 0 where
  a b : Dec
mod X where
  mod Dec where
    k : Type 1
    k = Type 0
  t : Type 0
  t = Dec ⊥
### prelude-hidden-since no it is a block
== A
mod X where
  mod Dec where
    k : Type 1
    k = Type 0
data Dec : Type 0 where
  a b : Dec
mod X where
  t : Type 0
  t = Dec ⊥
### prelude-hidden-by-a-line no not in scope
== A
from L.O use N as Dec
mod X where
  use L.O as Dec
  t : Type 0
  t = Dec ⊥
### prelude-until-the-second-line no not in scope
== A
mod Y where
  pub Dec : Type 1
  Dec = Type 0
mod X where
  use Y as Dec
  t : Type 0
  t = Dec ⊥
  from Y use Dec
### shared-again ok
== K
pub mod T
== K.T
from L.O use N, z, s
pub f : N
f = z
== J
from L.O use N, z, s
pub record T : Type 0 where
  pub f : N
== A
from L.O use N, z, s
mod X where
  use L.K.T
  from L.J use T
  a : T → N
  a = T.f
mod X where
  b : T → N
  b = T.f
### own-declaration-over-a-child no `K
== A
from L.O use N, z, s
mod K
mod X where
  record K : Type 0 where
    v : Id N K.v z
== A.K
from L.O use N, z, s
pub v : N
v = z
### open-over-a-blocks-line ok
== A
from L.O use N, z, s
record M : Type 0 where
  one : N
mod X where
  from L.O use one
  a : N
  a = one
  mod _ (m : M) where
    open m use one
    b : Id N one m.one
    b = refl
  c : Id N one a
  unfolding a
  c = refl
### applied-head-above-its-type ok
== Vec
from L.O use N, z, s
mod Vec (n : N) where
pub data Vec : Type 0 where
  v : Vec
pub len : N
len = n
== A
from L.O use N, z, s
use L.Vec
mod X (n : N) where
  from Vec n use len
  from Vec n use Vec
  a : Vec → N
  a _ = len
### plain-then-applied-alias no further down
== A
from L.O use N, z, s
pub record R : Type 0 where
  pub a : N
mod Q where
  pub Y : R
  Y = record { a = z }
mod P (n : N) where
  pub a : N
  a = n
from Q use Y
t : N
t = Y.a
use P z as Y
### child-head-above-its-type ok
== A
from L.O use N, z, s
mod Bag
mod X where
  from Bag use size, nil
  from Bag use Bag
  t : Bag → N
  t _ = size nil
== A.Bag
from L.O use N, z, s
pub data Bag : Type 0 where
  nil : Bag
pub size : Bag → N
size _ = z
### an-open-reads-the-nearer ok
== K
from L.O use N, z
pub record R : Type 0 where
  pub f : N
abbrev pub f : R
f = record { f = z }
== A
from L.O use N, z, s
from L.K use R, f
mod W where
  abbrev f : R
  f = record { f = s z }
  mod X where
    open f use f
    q : Id N f (s z)
    q = refl
### prelude-beside-a-module-in-each-opening ok
== K
pub mod Dec
== K.Dec
pub k : Type 1
k = Type 0
== A
mod X where
  use L.K.Dec
  a : Type 0
  a = Dec ⊥
mod X where
  use L.K.Dec
  b : Dec.k → Type 0
  b _ = Dec ⊥
### pub-constructors-beside-the-headers ok
== A
from L.O use N, z, s
mod F where
  pub data Fin : N → Type 0 where
    z : {n : N} → Fin (s n)
    s : {n : N} → Fin n → Fin (s n)
pub from F use Fin, z, s
a : Fin (s z)
a = z
== B
from L.O use N
from L.A use Fin, z
b : Fin (N.s N.z)
b = z
### applied-through-its-own-name ok
== Vec
from L.O use N, z, s
mod Vec (n : N) where
pub data Vec : Type 0 where
  nil : Vec
pub len : Vec → N
len _ = n
== A
from L.O use N, z, s
use L.Vec
mod X where
  from Vec z use Vec, nil
  from Vec z use len
  a : Vec
  a = nil
  b : N
  b = len a
### line-at-a-brought-type ok
== A
from L.O use N as M, Box
mod Q where
  from M use z, s as up
  from Box use it
  u : M
  u = up (it (record { it = z }))
mod Q where
  from L.B use T
  from T use c
  v : T
  v = c
== B
pub data T : Type 0 where
  c : T
### line-at-an-applied-type ok
== A
from L.O use N, z
mod Q (n : N) where
  from L.B n use R
  from R use f
  u : R → Id N n n
  u = f
== B
from L.O use N
mod B (n : N) where
pub record R : Type 0 where
  pub f : Id N n n
### line-at-an-own-type no is a type here
== A
data T : Type 0 where
  c : T
mod Q where
  from T use c as d
### line-at-a-parameter-like-a-type no leads to no module
== A
from L.O use N
mod Q (N : Type 0) where
  from N use z
### line-at-a-type-to-come no further down
== A
from L.O use N
mod Q where
  from N use z
  from L.B use N
== B
pub data N : Type 0 where
  z : N
### beside-a-type-no-derived-name ok
== A
from L.O use N, z
mod T where
  pub ap_map : N
  ap_map = z
data T : Type 0 where
  cons : T → T
mod T where
  pub tail_cons : N
  tail_cons = z
  pub tail_nil_0 : N
  tail_nil_0 = z
### beside-a-type-ap-of-its-own no spelled like a member
== A
from L.O use N, z
mod T where
  pub ap_cons : N
  ap_cons = z
data T : Type 0 where
  cons : T → T
### beside-a-type-tail-of-its-own no spelled like a member
== A
from L.O use N, z
data T : Type 0 where
  a_b : T → T
mod T where
  pub tail_a_b_0 : N
  tail_a_b_0 = z
### section-line-above-a-line-of-the-file ok
== A
from L.O use N, z, s
mod Y where
  abbrev pub k : N
  k = z
mod Z where
  abbrev pub k : N
  k = s z
mod _ (a : N) where
  from Y use k
  t : Id N k z
  t = refl
from Z use k
u : Id N k (s z)
u = refl
### section-line-above-a-line-of-its-block no is taken
== A
from L.O use N, z, s
mod Y where
  abbrev pub k : N
  k = z
mod Z where
  abbrev pub k : N
  k = s z
mod X where
  mod _ (a : N) where
    from Y use k
    t : N
    t = a
  from Z use k
### a-leaf-named-like-its-applied-module ok
== P
mod P (A : Type 0) where
abbrev pub D : Type 0
D = A
== A
use L.P L.O.N as D
from D use D
t : D
t = L.O.z
### section-line-above-a-declaration no is taken
== A
from L.O use N, z, s
mod Y where
  abbrev pub k : N
  k = z
mod Z where
  abbrev pub k : N
  k = s z
mod _ (a : N) where
  from Y use k
  t : N
  t = a
k : N
k = z
### section-line-in-a-block-above-a-line-of-the-file no is taken
== A
from L.O use N, z, s
mod X where
  pub f : N
  f = z
mod Y where
  pub f : N
  f = s z
mod Z where
  mod _ where
    from X use f
from Y use f
### line-at-a-type-takes-members-alone no is a type here
== A
mod K where
  pub data N : Type 0 where
    z : N
mod B where
  pub from K use N
  pub mod N where
    pub w : N
    w = N.z
mod Y where
  from B use N
  from N use w
### line-at-a-type-by-a-members-own-name no is a type here
== A
mod K where
  pub data N : Type 0 where
    a : N
    b : N
mod B where
  pub from K use N, a as b, b as a
mod Y where
  from B use N
  from N use a
### line-at-a-type-of-two-lines ok
== A
mod K where
  pub data N : Type 0 where
    z : N
mod B where
  pub from K use N
mod Y where
  from B use N
  from K use N
  from N use z
mod Z where
  from K use N
  from B use N
  from N use z
### set-under-terms no `from X t use f`
== A
from L.O use N, z, s
pub data Bx : Type 0 where
  bx : N → Bx
pub mod Y ⦃p : N⦄ where
  abbrev pub c : Bx
  c = bx p
instance abbrev pub i : N
i = z
mod W (m : N) where
  from Y ⦃p = m⦄ use c
  pub ruleset ws = (c)
### applied-over-a-refused-first-line no the block `X` was refused
== A
from L.O use N, z
mod X (k : Nope) where
  pub f : N
  f = z
from X z use f
### path-through-a-refused-block no the block `O` was refused
== A
use L.O
from L.O use N
mod O where
  pub k : N
  k = N.z
t : N
t = O.k
### line-through-a-refused-block no the block `O` was refused
== A
use L.O
mod O where
  pub from L.O use z
mod Q where
  from O use z
### unfolding-by-a-row-of-a-private-block no `unfolding L.B.G.v`
== A
from L.O use N, z
from L.B use vv
a : Id N vv z
a = refl
== B
from L.O use N, z
mod P where
  unfoldable pub v : N
  v = z
pub mod G where
  unfoldable pub from P use v
pub from P use v as vv
### unfolding-by-the-name-of-a-blocks-line no `unfolding fu`
== A
from L.O use N, z
mod Z where
  from L.B use fu
  a : Id N fu z
  a = refl
== B
from L.O use N, z
mod X where
  unfoldable pub f : N
  f = z
pub from X use f
unfoldable pub from X use f as fu
### unfolding-by-its-own-path no `unfolding L.B.O.I.f`
== A
from L.O use N, z
mod W where
  use L.B
  a : Id N B.O.I.f z
  a = refl
== B
from L.O use N, z
pub mod O where
  pub mod I where
    unfoldable pub f : N
    f = z
  pub from I use f
### pub-set-in-a-section-of-a-block no take `pub` off
== A
from L.O use N
mod X (n : N) where
  mod _ (m : N) where
    pub l : Id N n n
    l = refl
    pub ruleset r = l
### advice-below-a-line-at-a-type no `from L.O use one`
== A
from L.O use N
mod X where
  from N use z
  a : N
  a = one
### set-in-a-plain-inner-block no where no parameters stand
== A
from L.O use N, z, s
pub data Bx : Type 0 where
  bx : N → Bx
pub mod Y ⦃p : N⦄ where
  abbrev pub c : Bx
  c = bx p
instance abbrev pub i : N
i = z
mod X (q : N) where
  mod Z where
    from Y ⦃p = q⦄ use c
    pub ruleset zs = (c)
  d : N
  d = q
### set-of-a-block-in-a-section no where no parameters stand
== A
from L.O use N, z, s
pub data Bx : Type 0 where
  bx : N → Bx
pub mod Y ⦃p : N⦄ where
  abbrev pub c : Bx
  c = bx p
instance abbrev pub i : N
i = z
mod _ (q : N) where
  from Y ⦃p = q⦄ use c
  mod Z where
    pub ruleset zs = (c)
  d : N
  d = q
### set-in-a-section-of-a-block no into the block
== A
from L.O use N, z, s
mod X where
  mod _ (q : N) where
    instance d : N
    d = q
    instances ds = (d)
### set-under-levels no where no parameters stand
== A
from L.O use N, z, s
pub data Bx : Type 0 where
  bx : N → Bx
pub mod Y ⦃p : N⦄ where
  abbrev pub c : Bx
  c = bx p
instance abbrev pub i : N
i = z
mod W {v} where
  pub ruleset ws = (i)
### set-under-the-files-line no where no parameters stand
== A
from L.O use N, z, s
mod A (q : N) where
pub data Bx : Type 0 where
  bx : N → Bx
pub mod Y ⦃p : N⦄ where
  abbrev pub c : Bx
  c = bx p
instance abbrev pub i : N
i = z
mod Z where
  from Y ⦃p = q⦄ use c
  pub ruleset zs = (c)
### set-under-nothing ok
== A
from L.O use N, z, s
pub data Bx : Type 0 where
  bx : N → Bx
pub mod Y ⦃p : N⦄ where
  abbrev pub c : Bx
  c = bx p
instance abbrev pub i : N
i = z
pub mod W where
  from Y ⦃p = s z⦄ use c
  pub ruleset ws = (c)
pub mod X where
  pub ruleset xs = (W.ws)
abbrev a : Bx
a = search only X.xs
t : Id Bx a (bx (s z))
t = refl
== B
from L.O use N, z, s
from L.A use Bx, bx, i
abbrev a : Bx
a = search only L.A.X.xs
t : Id Bx a (bx (s z))
t = refl
### set-below-its-block ok
== A
from L.O use N, z, s
mod A (q : N) where
pub data P : N → Type 0 where
  p : (n : N) → P n
pub mod X (k : N) where
  pub lem : P k
  lem = p k
pub ruleset rs = (X.lem)
t : P q
t = search rs
== B
from L.O use N, z, s
use L.A z as F
t : F.P (s z)
t = search F.rs
### private-set-under-terms ok
== A
from L.O use N, z, s
pub data Bx : Type 0 where
  bx : N → Bx
mod Y ⦃p : N⦄ where
  abbrev pub c : Bx
  c = bx p
instance abbrev i : N
i = z
mod X (q : N) where
  from Y ⦃p = q⦄ use c
  ruleset xs = (c)
  mod Z (n : N) where
    ruleset zs = (xs)
    abbrev a : Bx
    a = search only zs
    t : Id Bx a (bx q)
    t = refl
mod X q where
  abbrev b : Bx
  b = search only xs
  u : Id Bx b (bx q)
  u = refl
### private-set-by-paths ok
== A
from L.O use N, z, s
pub data Bx : Type 0 where
  bx : N → Bx
mod Y ⦃p : N⦄ where
  abbrev pub c : Bx
  c = bx p
instance abbrev i : N
i = z
mod X (q : N) where
  from Y ⦃p = q⦄ use c
  ruleset xs = (c)
  abbrev a : Bx
  a = search only X.xs
  t : Id Bx a (bx q)
  t = refl
  abbrev b : Bx
  b = search only L.A.X.xs
  u : Id Bx b (bx q)
  u = refl
### private-set-stays no private
== A
from L.O use N, z, s
pub data Bx : Type 0 where
  bx : N → Bx
mod Y ⦃p : N⦄ where
  abbrev pub c : Bx
  c = bx p
instance abbrev i : N
i = z
mod X (q : N) where
  from Y ⦃p = q⦄ use c
  ruleset xs = (c)
  mod Z where
    pub from X use xs
  pub d : N
  d = q
### private-set-outside no private
== A
from L.O use N, z, s
pub data Bx : Type 0 where
  bx : N → Bx
mod Y ⦃p : N⦄ where
  abbrev pub c : Bx
  c = bx p
instance abbrev i : N
i = z
mod X (q : N) where
  from Y ⦃p = q⦄ use c
  ruleset xs = (c)
  pub d : N
  d = q
use X z as Q
a : Bx
a = search only Q.xs
### set-in-a-bare-section-under-terms no into the block
== A
from L.O use N, z, s
mod X (q : N) where
  d : N
  d = q
  mod _ where
    ruleset ds = (d)
### members-of-a-block-by-name ok
== A
from L.O use N, Box
abbrev get : (A : Type 0) ⦃d : Box A⦄ → A
get A ⦃d⦄ = d.it
pub mod X (n : N) where
  instance abbrev pub d : Box N
  d = record { it = n }
mod U where
  from X N.z use d
  t : Id N (get N) N.z
  t = refl
";
