// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! `grind` (spec §4.13, "`grind L`"), through the built binary, over the real libraries: what it proves, what it refutes, and what it says where it does neither.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

const HEAD: &str = r#"from Prim.Native.Nat use ℕ, zero, suc, ◌+◌, ◌*◌, ◌-◌, ◌/◌, ◌%◌, ◌^◌, ◌≤◌, ◌<◌, compare, Ordering, shift_left
from std.Path use ◌≡◌, refl, ap
from std.Logic use ◌⊎◌, inl, inr
from std.Bool use Bool, true, false, not, ◌&&◌
from std.Option use Option, none, some
from std.List use List, [], ◌∷◌, ◌++◌
from Prim.Native.Nat.Arith use arith

data Color : Type 0 where
  red : Color
  green : Color
  blue : Color

abbrev code : Color → ℕ
code red = 0
code green = 1
code blue = 2

record Pt : Type 0 where
  x : ℕ
  y : ℕ

record Below : Type 0 where
  n : ℕ
  bound : ℕ
  holds : n < bound

data Wr : Type 0 where
  wr : ℕ → Wr

data Em (A : Type 0) : Type 0 where
  e1 : Em A → Em A
  e2 : Em A → A → Em A

abbrev pick : Bool → ℕ → ℕ → ℕ
pick true a _ = a
pick false _ b = b

abbrev expN : ℕ → ℕ
expN zero = 1
expN (suc n) = expN n + expN n

abbrev evenb : ℕ → Bool
evenb zero = true
evenb (suc n) = not (evenb n)

abbrev ex : ℕ → Type 0
ex zero = ℕ
ex (suc n) = ex n × ex n

abbrev len {ℓ} : {A : Type ℓ} → List A → ℕ
len [] = 0
len (_ ∷ l) = suc (len l)

abbrev get : List ℕ → ℕ → ℕ
get [] _ = 0
get (a ∷ _) zero = a
get (_ ∷ l) (suc i) = get l i

abbrev All : (ℕ → Type 0) → List ℕ → Type 0
All P [] = Unit {0}
All P (a ∷ l) = P a × All P l

abbrev most : List ℕ → ℕ
most [] = 0
most (a ∷ l) = a + most l

all-below : (k : ℕ) (l : List ℕ) → most l < k → All (λ a. a < k) l
all-below k [] h = tt
all-below k (a ∷ l) h = (omega arith, all-below k l (omega arith))

record Inv (U : ℕ → ℕ → Type 0) (m : ℕ) : Type 0 where
  live : ((k : ℕ) × U m k) → ⊥
  also : ((k : ℕ) × (k < m) × U m k) → ⊥
  back : (k : ℕ) → U m k → U (suc m) k
  tip : (k : ℕ) → U (suc m) k → U m k

record Both (U : ℕ → ℕ → Type 0) (m : ℕ) : Type 0 where
  inv : Inv U m
  more : Inv U (suc m) × (m ≤ 9)

record Least (g : ℕ → ℕ) (x : ℕ) : Type 0 where
  at : g x ≡ 0
  below : (k : ℕ) → g x ≤ k

abbrev Tower : (ℕ → ℕ) → ℕ → Type 0
Tower h zero = h 0 ≡ 0
Tower h (suc n) = Tower h n × Tower h n

record Grows (h : ℕ → ℕ) : Type 0 where
  step : (n : ℕ) → h (suc n) ≡ h n + 2
  first : h 0 ≤ h 1

abbrev either : {A : Type 0} → Bool → A → A → A
either true a _ = a
either false _ b = b

abbrev isLeft : {A B : Type 0} → A ⊎ B → Bool
isLeft (inl _) = true
isLeft (inr _) = false

abbrev isLe : Ordering → Bool
isLe Ordering.lt = true
isLe Ordering.eq = true
isLe Ordering.gt = false

abbrev leb : ℕ → ℕ → Bool
leb a b = isLe (compare a b)

data Fin : ℕ → Type 0 where
  fz : {n : ℕ} → Fin (suc n)
  fs : {n : ℕ} → Fin n → Fin (suc n)

data Row (A : Type 0) : ℕ → Type 0 where
  end : Row A 0
  more : {n : ℕ} → A → Row A n → Row A (suc n)

abbrev Far : Type 0
Far = Option (Option (Option (Option (Option ℕ))))

abbrev far : ℕ → Bool ⊎ Far
far e = inr (some (some (some (some (some e)))))

abbrev flags : List Bool
flags = []

abbrev each : (ℕ → ℕ) → List ℕ → List ℕ
each f [] = []
each f (a ∷ l) = f a ∷ each f l

abbrev put {ℓ} : {A : Type ℓ} → List A → ℕ → A → List A
put [] _ _ = []
put (_ ∷ l) zero a = a ∷ l
put (b ∷ l) (suc i) a = b ∷ put l i a

len-put {ℓ} : (A : Type ℓ) (l : List A) (i : ℕ) (a : A) → len (put l i a) ≡ len l
len-put A [] i a = refl
len-put A (b ∷ l) zero a = refl
len-put A (b ∷ l) (suc i) a = ap suc (len-put A l i a)

get-same : (l : List ℕ) (i j a : ℕ) → j ≡ i → i < len l → get (put l i a) j ≡ a
get-same [] i j a e p = absurd (omega arith)
get-same (b ∷ l) zero zero a e p = refl
get-same (b ∷ l) zero (suc j) a e p = absurd (omega arith)
get-same (b ∷ l) (suc i) zero a e p = absurd (omega arith)
get-same (b ∷ l) (suc i) (suc j) a e p = get-same l i j a (omega arith) (omega arith)

get-other : (l : List ℕ) (i j a : ℕ) → (j ≡ i → ⊥) → get (put l i a) j ≡ get l j
get-other [] i j a n = refl
get-other (b ∷ l) zero zero a n = absurd (n refl)
get-other (b ∷ l) zero (suc j) a n = refl
get-other (b ∷ l) (suc i) zero a n = refl
get-other (b ∷ l) (suc i) (suc j) a n = get-other l i j a (λ e. n (ap suc e))

size {ℓ} : {A : Type ℓ} → List A → ℕ
size l = len l

size-cons {ℓ} : {A : Type ℓ} (a : A) (l : List A) → size (a ∷ l) ≡ size l + 1
unfolding size
size-cons a l = omega arith

ruleset lists = (arith, len-put, get-same, get-other, size-cons)

sealed : ℕ → ℕ
sealed n = n

"#;

/// What `antt report` says of each declaration of a file with `HEAD` and `text`: its status, and its first error's code and words.
fn report(tag: &str, text: &str) -> BTreeMap<String, (String, String, String)> {
    let out = run(tag, &[("Lib.antt", &format!("{HEAD}{text}"))]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let text = |v: &serde_json::Value| {
        let words = v.as_str().unwrap_or("").split_whitespace();
        words.collect::<Vec<_>>().join(" ")
    };
    let declarations = doc["declarations"].as_array().expect("declarations");
    let of = |d: &serde_json::Value| {
        let first = &d["errors"][0];
        let said = (
            text(&d["status"]),
            text(&first["matter"]["code"]),
            text(&first["message"]),
        );
        (text(&d["name"]), said)
    };
    declarations.iter().map(of).collect()
}

/// The kernel's steps for each declaration that is admitted.
fn kernel_steps(tag: &str, text: &str) -> BTreeMap<String, u64> {
    steps_of("kernel", tag, text)
}

fn steps_of(whose: &str, tag: &str, text: &str) -> BTreeMap<String, u64> {
    let out = run(tag, &[("Lib.antt", &format!("{HEAD}{text}"))]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let declarations = doc["declarations"].as_array().expect("declarations");
    let admitted = declarations.iter().filter(|d| d["status"] == "admitted");
    let of = |d: &serde_json::Value| {
        let name = d["name"].as_str().expect("a name").to_string();
        (name, d["steps"][whose].as_u64().expect("steps"))
    };
    admitted.map(of).collect()
}

/// `antt report Lib.antt` in a project of these files, with the cache's notes on stderr.
fn run(tag: &str, files: &[(&str, &str)]) -> std::process::Output {
    run_as("report", tag, files)
}

fn run_as(command: &str, tag: &str, files: &[(&str, &str)]) -> std::process::Output {
    run_with(&[command], tag, files)
}

fn run_with(words: &[&str], tag: &str, files: &[(&str, &str)]) -> std::process::Output {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let dir = tmp.join(format!("grind-{tag}-{}", common::unique()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // (slashes: a backslash is no letter of a JSON string)
    let at = |p: &str| root.join(p).display().to_string().replace('\\', "/");
    let project = format!(
        r#"{{ "name": "scratch", "src": ".", "native-extensions": ["nat"],
  "mounts": {{ "native": "{}", "std": "{}" }} }}"#,
        at("lib/native"),
        at("lib"),
    );
    std::fs::write(dir.join("antt-project.json"), project).unwrap();
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    // (one cache for the whole test program: the libraries are elaborated once)
    let out = Command::new(common::antt_program())
        .env(
            "ANTT_CACHE_DIR",
            tmp.join(format!("grind-cache-{}", std::process::id())),
        )
        .env("ANTT_CACHE_DEBUG", "1")
        .args(words)
        .arg(dir.join("Lib.antt"))
        .output()
        .expect("antt runs");
    let _ = std::fs::remove_dir_all(&dir);
    out
}

/// Each goal as a declaration `g0`, `g1`, … that `grind list` is to prove: the goal, with its status, code and words.
fn each<'a>(tag: &str, list: &str, goals: &[&'a str]) -> Vec<(&'a str, (String, String, String))> {
    let text: String = (goals.iter().enumerate())
        .map(|(i, goal)| format!("g{i} : {goal}\ng{i} = grind {list}\n\n"))
        .collect();
    let said = report(tag, &text);
    let of = |(i, goal): (usize, &&'a str)| match said.get(&format!("g{i}")) {
        Some(said) => (*goal, said.clone()),
        None => panic!("no report for {goal}: {said:?}"),
    };
    goals.iter().enumerate().map(of).collect()
}

fn proves(tag: &str, list: &str, goals: &[&str]) {
    for (goal, (status, _, words)) in each(tag, list, goals) {
        assert_eq!(status, "admitted", "{goal}: {words}");
    }
}

#[test]
fn goals_of_numbers_are_proved() {
    proves(
        "numbers",
        "arith",
        &[
            "(a b : ℕ) → a < b → a + 1 ≤ b",
            "(a b c : ℕ) → a ≤ b → b < c → a - c ≡ 0",
            "(a : ℕ) → 2 * (a / 2) + a % 2 ≡ a",
            "(a b : ℕ) → 3 * a ≡ 3 * b + 1 → ⊥",
            "(a b : ℕ) → (a ≡ b → ⊥) → a ≤ b → a < b",
            "(a : ℕ) → a < 18446744073709551616 → a + 1 ≤ 18446744073709551616",
        ],
    );
}

/// A power or a shift with a long result is left as it is.
#[test]
fn long_powers_do_not_use_up_the_steps() {
    proves(
        "long-powers",
        "arith",
        &[
            "(a k : ℕ) → k ≡ 10000000 → a < 2 ^ k → a ≤ 2 ^ k",
            "(a k : ℕ) → k ≡ 8388608 → a < shift_left 1 k → a ≤ shift_left 1 k",
        ],
    );
}

/// A closed power inside an open term is paid once, wherever it stands.
#[test]
fn a_closed_power_in_an_open_term_is_paid_once() {
    proves(
        "closed-powers",
        "arith",
        &[
            "(a b : ℕ) → 3 ^ 80000 % 7 + a ≤ b → a ≤ b",
            "(a b : ℕ) → a + 3 ^ 80000 % 7 ≤ b → a ≤ b",
            "(a b c : ℕ) → 3 ^ 100000 % 7 + a + c ≤ b → a ≤ b",
        ],
    );
}

/// A refusal shows a stuck call as the call, also where the function takes a tuple apart, or applies one of its arguments to fields of what it matched.
#[test]
fn a_call_whose_argument_is_applied_to_fields_is_shown_as_the_call() {
    let text = "abbrev find : {K : Type 0} → (K → Bool) → List (K × ℕ) → ℕ
find t [] = 0
find t (e ∷ es) = pick (t e.0) e.1 (find t es)

abbrev both : {K : Type 0} → (K → ℕ → Bool) → List (K × ℕ) → ℕ
both t [] = 0
both t ((k, v) ∷ es) = pick (t k v) v (both t es)

same : ℕ → ℕ → Bool
same a b = true

named : (a : ℕ) (l : List (ℕ × ℕ)) → find (same a) l + 1 ≡ 1
named a l = grind arith

variable : (f : ℕ → ℕ → Bool) (a : ℕ) (l : List (ℕ × ℕ)) → find (f a) l + 1 ≡ 1
variable f a l = grind arith

inside : (a : ℕ) (l : List (Pt × ℕ)) → find (λ k. same k.y a) l + 1 ≡ 1
inside a l = grind arith

two : (l : List (ℕ × ℕ)) → both (λ k v. same v k) l + 1 ≡ 1
two l = grind arith

abbrev total : List (ℕ × ℕ) → ℕ
total [] = 0
total ((k, v) ∷ es) = v + total es

tuple : (l : List (ℕ × ℕ)) → total l + 1 ≡ sealed 1
tuple l = grind arith

whole : (xs ys : List ℕ) (n : ℕ) → len xs ≤ n → len (xs ++ ys) ≤ n + len ys
whole xs ys n = grind arith

hole : (a : ℕ) (l : List (ℕ × ℕ)) → find (λ k. same k a) l ≡ 1
hole a l = refl
";
    let said = report("fields", text);
    for name in ["named", "variable", "inside", "two", "tuple"] {
        let (status, _, words) = &said[name];
        assert!(
            status != "admitted" && words.contains("did not look into"),
            "{words}"
        );
        assert!(!words.contains("elim "), "{name}: {words}");
    }
    let words = &said["whole"].2;
    assert!(words.contains("`xs ++ ys`"), "{words}");
    // (a call that stands written keeps its own words)
    let words = &said["hole"].2;
    assert!(!words.contains("λ x. same"), "{words}");
}

/// Two functions that are compared in vain take no more than their share of the steps, so some are left for the next case.
#[test]
fn functions_that_are_compared_in_vain_leave_steps_for_the_next_case() {
    let said = report(
        "compared-in-vain",
        "data Two : Type 0 where
  first second : Two

abbrev choose : Two → ℕ → ℕ → ℕ
choose first a b = a
choose second a b = b

abbrev over : {A B : Type 0} → (A → B) → List A → List B
over f [] = []
over f (x ∷ xs) = f x ∷ over f xs

over-over : {A B C : Type 0} (f : B → C) (g : A → B) (l : List A) → over f (over g l) ≡ over (λ x. f (g x)) l
over-over f g [] = refl
over-over f g (a ∷ l) = ap (◌∷◌ (f (g a))) (over-over f g l)

named : (c : Two) (l : List ℕ) (g : ℕ → ℕ) (a b : ℕ) (P : List ℕ → Type 0) (e : a ≡ b) → P (over (λ x. choose c (g x) b) (b ∷ l)) → P (over (λ z. choose c z a) (over g (a ∷ l)))
named c l g a b P e h = grind over-over

bound : (c : Two) (l : List ℕ) (g : ℕ → ℕ) (a b : ℕ) (P : List ℕ → Type 0) (e : a ≡ b) → P (over (λ x. choose c (g x) b) (b ∷ l)) → P (over (λ z. choose c z a) (over g (a ∷ l)))
bound = grind over-over
",
    );
    for name in ["named", "bound"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// A part that wants further means and a part that wants a truncation opened are proved in either order.
#[test]
fn a_look_for_further_means_leaves_the_look_with_proofs() {
    proves(
        "look-and-truncation",
        "arith",
        &[
            "(a k b c : ℕ) → ∥ b < c ∥₁ → (a ^ suc k ≡ a * a ^ k) × (b ≤ c)",
            "(a k b c : ℕ) → ∥ b < c ∥₁ → (b ≤ c) × (a ^ suc k ≡ a * a ^ k)",
        ],
    );
}

#[test]
fn equations_and_numbers_share_what_they_find() {
    proves(
        "equations",
        "arith",
        &[
            "(f : ℕ → ℕ) (a b : ℕ) → a ≤ b → b ≤ a → f a ≡ f b",
            "(f : ℕ → ℕ) (a b : ℕ) → f a < f b → a ≡ b → ⊥",
            "(f : ℕ → ℕ → ℕ) (a b : ℕ) → a + 1 ≡ b → f (a + 1) a ≡ f b (b - 1)",
            "(P : ℕ → Type 0) (a b : ℕ) → a ≤ b → b ≤ a → P a → P b",
            "(F : ℕ → ℕ → ℕ) (f g h : ℕ → ℕ) (b d : ℕ) → ((y z : ℕ) → F (suc (f y)) (g z) ≤ 7) → ((x : ℕ) → h x ≡ f x) → h b ≡ 2 → F 3 (g d) ≤ 9",
            "(A B : Type 0) (h : (X : Type 0) → X) → A ≡ B → len (h (List A)) ≡ len (h (List B))",
            "(X : Type 0) (f : X → X) (a : X) → f (f (f a)) ≡ a → f (f a) ≡ a → f a ≡ a",
        ],
    );
}

/// More steps do not help a search in which a computation nests too deep, so the refusal does not speak of them. It names the function, and its advice serves.
#[test]
fn a_search_that_nests_too_deep_says_so() {
    let said = report(
        "nests-too-deep",
        "abbrev tri : ℕ → ℕ
tri zero = 0
tri (suc n) = suc n + tri n

with_lemmas : (m : ℕ) → tri 900000 ≡ m → 5 ≤ m
with_lemmas m h = grind steps 10000000

facts_alone : (m : ℕ) → tri 900000 ≡ m → 5 ≤ m
facts_alone m h = grind_qf

beside : (m l : ℕ) → tri 900000 ≡ m → m < l → 2 < l
beside m l e h = grind arith

idle : (m l : ℕ) → tri 900000 ≡ m → 3 < l → 2 < l
idle m l e h = grind arith

shut : ℕ → ℕ
shut zero = 0
shut (suc n) = suc n + shut n

advised : (m l : ℕ) → shut 900000 ≡ m → 3 < l → 2 < l
advised m l e h = grind arith

abbrev outer : ℕ → ℕ
outer n = go n
  where
    go : ℕ → ℕ
    go zero = 0
    go (suc k) = suc k + go k

helper : (m l : ℕ) → outer 900000 ≡ m → m < l → 2 < l
helper m l e h = grind arith

sec : ℕ → ℕ → ℕ
sec a zero = a
sec a (suc n) = suc n + sec a n

opened : (z m : ℕ) → sec z 900000 ≡ m → 5 ≤ m
unfolding sec
opened z m h = grind_qf
",
    );
    for name in ["with_lemmas", "facts_alone", "beside"] {
        let (_, code, words) = &said[name];
        assert_eq!(code, "grind-count-met", "{name}: {words}");
        assert!(
            words.contains("depth in what it computes, in `tri`"),
            "{words}"
        );
        assert!(words.contains("take `abbrev` off `tri`"), "{words}");
        assert!(!words.contains("steps n"), "{name}: {words}");
    }
    assert_eq!(said["advised"].0, "admitted", "{:?}", said["advised"]);
    assert_eq!(said["idle"].0, "admitted", "{:?}", said["idle"]);
    assert!(
        !said["opened"].2.contains("`abbrev` off"),
        "{:?}",
        said["opened"]
    );
    assert!(
        said["helper"].2.contains("computes (no option"),
        "{:?}",
        said["helper"]
    );
}

#[test]
fn a_lemmas_levels_are_those_that_its_arguments_types_show() {
    let said = report(
        "levels-shown",
        "data F {ℓ} : Type (ℓ + 1) where
  emp : F
  pure : Type ℓ → F

axiom weight {ℓ} : F {ℓ} → ℕ

axiom weight-le {ℓ} : (P : F {ℓ}) → weight P ≤ 1

by_a_data_type {κ μ} : (P : F {κ}) (Q : F {μ + 1}) → weight P + weight Q ≤ 2
by_a_data_type P Q = grind (arith, weight-le)

axiom weight-at {ℓ} : (n : ℕ) (P : F {ℓ}) → weight P ≤ n + 1

left_open {κ} : (P : F {κ}) → weight P ≤ 2
left_open P = grind (arith, weight-at 1)

advised {κ} : weight {κ} emp ≤ 0
advised = grind (arith, weight-at 1)

data Fm {ℓ} : Type (ℓ + 1) where
  top : Fm
  and : Fm → Fm → Fm
  some-of : (A : Type ℓ) → (A → Fm) → Fm

abbrev big : ℕ → Fm {0}
big zero = top
big (suc n) = and (big n) (some-of ℕ (λ m. big n))

axiom sz {ℓ} : Fm {ℓ} → ℕ

axiom sz-le {ℓ} : (P : Fm {ℓ}) → sz P ≤ 7

a_value_is_not_read : sz (big 40) ≤ 7
a_value_is_not_read = grind (arith, sz-le)

abbrev Every {α π} : {X : Type α} → (X → Type π) → List X → Type π
Every P [] = Unit {π}
Every P (x ∷ l) = P x × Every P l

axiom every-++ {α π} : {X : Type α} (P : X → Type π) (l m : List X) → Every P l → Every P m → Every P (l ++ m)

by_a_family : (P : ℕ → Type 1) (l m : List ℕ) → Every P l → Every P m → Every P (l ++ (m ++ l))
by_a_family P l m p q = grind (arith, every-++)

by_a_lambda {κ} : (R : ℕ → ℕ → Type κ) (l m : List ℕ) → Every (λ x. R x 3) l → Every (λ x. R x 3) m → Every (λ x. R x 3) (l ++ m)
by_a_lambda R l m p q = grind (arith, every-++)

by_a_name : (P : ℕ → Type 1) (s t : List (List ℕ)) → Every (Every P) s → Every (Every P) t → Every (Every P) (s ++ t)
by_a_name P s t p q = grind (arith, every-++)

axiom count {α π} : {X : Type α} → (X → Type π) → List X → ℕ

axiom count-le {α π} : {X : Type α} (P : X → Type π) (l : List X) → count P l ≤ 1

one_lambda : (l : List (Type 0)) (m : List (Type 1)) → count (λ T. T) m + count (λ T. T) l ≤ 2
one_lambda l m = grind (arith, count-le)

abbrev Fam : ℕ → Type 1
Fam zero = Type 0
Fam (suc _) = Type 0

axiom K {π} : {X : Type 1} → (X → Type π) → ℕ

axiom size-K {π} : {X : Type 1} (l : List X) (P : X → Type π) → size l ≤ K P

over_another_type : (l : List ((n : ℕ) → Fam n)) → ((n : ℕ) → Fam n) ≡ (Bool → Type 0) → size l ≤ K {X = Bool → Type 0} (λ f. f true)
over_another_type l e = grind (arith, size-K)

axiom tag {ℓ} : List (Type ℓ) → ℕ

axiom light {ℓ} : (P : F {ℓ}) (l : List (Type ℓ)) → len l ≡ 1 → weight P + tag l ≤ tag l

at_one_level {κ} : (P : F {κ}) (R : F {0}) → tag ((ℕ → ℕ) ∷ []) ≡ 5 → weight P ≤ weight R → weight P ≤ 0
at_one_level P R e h = grind (arith, light)

abbrev Steps {p s} : Type 0 → Type ((p ⊔ s) + 1)
Steps A = record { pre : A → Type p; step : A → A → Type s }

axiom Good {p s} : {A : Type 0} → Steps {p, s} A → A → Type 0

axiom next {p s} : {A : Type 0} (g : Steps {p, s} A) (a b : A) → g.step a b → Good g a → Good g b

by_fields {κ} : {A : Type 0} (g : Steps {κ, 1} A) (a b : A) → g.step a b → Good g a → Good g b
by_fields g a b s h = grind (arith, next)

axiom cost {p s} : {A : Type 0} → Steps {p, s} A → ℕ

axiom cost-le {p s} : {A : Type 0} (g : Steps {p, s} A) → cost g ≤ 1

by_a_record {κ} : (P : ℕ → Type κ) → cost (record { pre = P; step = λ x y. P x × Type 0 }) ≤ 2
by_a_record P = grind (arith, cost-le)

axiom Held {ℓ} : Type ℓ → Type 0

axiom held {ℓ} : (M : Type (ℓ + 1)) → Held M

one_below {κ} : Held (F {κ})
one_below = grind (arith, held)

too_low : Held ℕ
too_low = grind (arith, held)

axiom at {ℓ} : {A : Type ℓ} → List A → ℕ → A

axiom at-++ {ℓ} : {A : Type ℓ} (l m : List A) (n i : ℕ) → size l ≡ n → n ≤ i → at (l ++ m) i ≡ at m (i - n)

by_an_equation : (A : Type 1) (l m : List A) (i : ℕ) → size l ≤ i → at (l ++ m) i ≡ at m (i - size l)
by_an_equation A l m i h = grind (arith, at-++)

record Sized {ℓ} (A : Type ℓ) : Type ℓ where
  unit : A

axiom measure {ℓ} : {A : Type ℓ} → A → ℕ

axiom measure-le {ℓ} : {A : Type ℓ} ⦃s : Sized A⦄ (a : A) → measure a ≤ measure s.unit

looked_up : (A : Type 1) ⦃s : Sized A⦄ (a : A) → ((t : Sized A) → measure t.unit ≤ 3) → measure a ≤ 3
looked_up A a h = grind (arith, measure-le)

abbrev slow : ℕ → ℕ → ℕ
slow zero a = a
slow (suc n) a = slow n (a * a % 1000003 + n)

axiom Q : ℕ → ℕ → Type 0

axiom slowly {ℓ} : (P : F {ℓ}) → ((k : ℕ) → Q (slow 3000000 7) k) → weight P ≤ 1

bounded {κ} : (P : F {κ}) → ((k : ℕ) → Q (slow 3000000 7) k) → weight P ≤ 2
bounded P h = grind (arith, slowly)
",
    );
    let proved = "by_a_data_type left_open a_value_is_not_read by_a_family by_a_lambda by_a_name one_lambda at_one_level by_fields by_a_record one_below by_an_equation looked_up bounded";
    for name in proved.split(' ') {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert!(
        said["too_low"].1.starts_with("grind-"),
        "{}",
        said["too_low"].2
    );
    let words =
        "`weight-at 1` leaves a level open, which is 0 unless a matching term shows the level";
    assert!(said["advised"].2.contains(words), "{}", said["advised"].2);
    // (either answer passes: the λ is over another type than the list's, and must only not be run on the list's terms)
    let other = &said["over_another_type"];
    assert!(
        other.0 == "admitted" || other.1.starts_with("grind-"),
        "{}",
        other.2
    );
}

#[test]
fn a_lemmas_levels_are_those_of_the_call_that_it_fits() {
    let said = report(
        "levels-called",
        "data F {ℓ} : Type (ℓ + 1) where
  emp : F
  pure : Type ℓ → F
  and : F → F → F

axiom weight {ℓ} : F {ℓ} → ℕ

axiom weight-le {ℓ} : (P : F {ℓ}) → weight P ≤ 1

a_value {κ} : (A : Type κ) → weight (pure A) ≤ 2
a_value A = grind (arith, weight-le)

two_levels {κ} : weight {κ} emp + weight {0} emp ≤ 2
two_levels = grind (arith, weight-le)

by_search {κ} : (A : Type κ) → weight (pure A) ≤ 2
by_search A = search (arith, weight-le)

axiom both {a b} : (P : F {a}) (Q : F {b}) → weight P + weight Q ≤ 1

each_its_own {κ} : weight {κ + 1} emp + weight {κ} emp ≤ 1
each_its_own = grind (arith, both)

axiom Ok {ℓ} : F {ℓ} → Type ℓ

axiom ok-emp {ℓ} : Ok {ℓ} emp

axiom ok-and {ℓ} : (P Q : F {ℓ}) → Ok P → Ok Q → Ok (and P Q)

no_variable {κ} : Ok {κ} (and emp emp)
no_variable = grind (arith, ok-emp, ok-and)

axiom cap {ℓ} : ℕ

axiom small {ℓ} : Ok {ℓ} emp → cap {ℓ} ≤ 7

a_premise {κ} : Ok {κ} emp → cap {κ} ≤ 8
a_premise h = grind (arith, small)

axiom up {ℓ} : cap {ℓ} ≤ cap {ℓ + 1}

two_up {κ} : cap {κ} ≤ cap {κ + 2}
two_up = grind (arith, up)

axiom up-by {ℓ} : (n : ℕ) × (cap {ℓ} + n ≤ cap {ℓ + 1})

ends {κ} : cap {κ} ≤ 3
ends = grind (arith, up, up-by)

axiom at {ℓ} : ℕ → ℕ

axiom at-both {ℓ} : (n : ℕ) → at {ℓ + 1} n + at {ℓ} n ≤ 5

no_level_fits : (n : ℕ) → at {0} n ≤ 5
no_level_fits n = grind (arith, at-both)

axiom at-up {ℓ} : ⦃p : Pt⦄ (n : ℕ) → at {ℓ} n ≤ at {ℓ + 1} n + p.x

read_anew : ⦃p : Pt⦄ (a : ℕ) → ((n : ℕ) → at {0} n ≤ n) → at {0} a ≤ a
read_anew a h = grind (arith, at-up)

axiom R {ℓ} : ℕ → ℕ → Type ℓ

axiom trans {ℓ} : (a b c : ℕ) → R {ℓ} a b → R {ℓ} b c → R {ℓ} a c

one_level {κ} : (a b c d e f g h i : ℕ) → R {κ} a b → R {0} a b → R {0} b c → R {0} c d → R {0} d e → R {0} e f → R {0} f g → R {0} g h → R {0} h i → R {0} a i
one_level a b c d e f g h i p q r s t u v w x = grind (arith, trans)

data G {ℓ} : Type (ℓ + 1) where
  yes : G
  under : ℕ → ℕ → G
  any : Type ℓ → G
  two : G → G → G

abbrev holds {ℓ} : G {ℓ} → Type 0
holds yes = Unit {0}
holds (under a b) = a < b
holds (any _) = Unit {0}
holds (two P Q) = holds P × holds Q

abbrev every {ℓ} : Bool → List ℕ → G {ℓ}
every b [] = yes
every b (a ∷ l) = two (under a (pick b 5 9)) (every b l)

axiom got {ℓ} : (b : Bool) (l : List ℕ) (i : ℕ) → holds {ℓ} (every b l) → get l i ≤ 9

a_stuck_match {κ} : (b : Bool) (l : List ℕ) (i : ℕ) → holds {κ} (every b l) → get l i < 10
a_stuck_match b l i h = grind got

axiom turned : List ℕ → List ℕ

at_a_call {κ} : (b : Bool) (l : List ℕ) (i : ℕ) → holds {κ + 1} (every b (turned l)) → get (turned l) i < 10
at_a_call b l i h = search (arith, got)

axiom got-turned {ℓ} : (b : Bool) (l : List ℕ) → holds {ℓ} (every b (turned l)) → get l 0 ≤ 9

over_a_call {κ} : (b : Bool) (l : List ℕ) → holds {κ} (every b (turned l)) → get l 0 < 10
over_a_call b l h = grind got-turned

axiom got-true {ℓ} : (l : List ℕ) (i : ℕ) → holds {ℓ} (every true l) → get l i ≤ 5

no_key {κ} : (l : List ℕ) (i : ℕ) → holds {κ} (every true l) → get l i < 6
no_key l i h = grind got-true

axiom got-ok {ℓ} : (l : List ℕ) → Ok {ℓ} emp → get (turned l) 0 ≤ 5

no_variable_in_it {κ} : (l : List ℕ) → Ok {κ} emp → get (turned l) 0 < 6
no_variable_in_it l h = grind got-ok

abbrev T {ℓ} : ℕ → Type 0
T n = holds {ℓ} (every true (turned (n ∷ [])))

axiom down {ℓ} : (n : ℕ) → T {ℓ + 1} n → T {ℓ} n

axiom low : (n : ℕ) → T {0} n → n ≤ 3

also_at_0 : (a : ℕ) → T {1} a → a ≤ 3
also_at_0 a h = grind (down, low)
",
    );
    for name in "a_value two_levels by_search each_its_own no_variable a_premise two_up no_level_fits read_anew one_level a_stuck_match at_a_call over_a_call no_key no_variable_in_it also_at_0"
        .split(' ')
    {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(
        said["ends"].1, "grind-not-looked-into",
        "{}",
        said["ends"].2
    );
}

#[test]
fn two_heads_at_two_levels_each_fit_by_themselves() {
    let said = report(
        "heads-kept",
        "axiom f {ℓ} : ℕ → ℕ

axiom k {ℓ} : ℕ → ℕ

axiom g : ℕ → ℕ

axiom lem {ℓ} : (x y : ℕ) → f {ℓ} x ≡ k {ℓ} (g y)

t : (a b : ℕ) → f {2} ≡ f {1} → f {1} a ≡ 7 → f {2} a ≡ 7 → k {1} (g b) ≡ 7
t a b q e r = grind lem
",
    );
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

/// A nest of 70 sums is too deep to be read, and that is told, though it was met in a try.
#[test]
fn a_statement_that_is_too_deep_is_told() {
    let nest = (0..70).rfold("n ≡ 70".to_string(), |rest, k| {
        format!("(n ≡ {k}) ⊎ ({rest})")
    });
    let text = format!(
        "t : (n : ℕ) → {nest} → ((a : ℕ) → a ≡ n → a ≤ 70) × (n ≤ 70)\nt n h = grind arith\n"
    );
    let said = report("deep", &text);
    assert!(
        said["t"].2.contains("nests over 64 deep"),
        "{}",
        said["t"].2
    );
}

/// Each link of the chain is an instance at what the one before has brought.
#[test]
fn a_law_that_regroups_is_followed_along_a_chain() {
    let each = |it: &dyn Fn(u32) -> String| Vec::from_iter((0..40).map(it)).join(" ");
    let whole = (0..39).rfold("c39".to_string(), |rest, k| format!("op c{k} ({rest})"));
    let said = report(
        "regroup",
        &format!(
            "axiom op : ℕ → ℕ → ℕ\n\naxiom assoc : (a b c : ℕ) → op (op a b) c ≡ op a (op b c)\n
t : ({} {} o40 : ℕ) {} → o40 ≡ op o0 ({whole})\nt = grind assoc\n",
            each(&|k| format!("c{k}")),
            each(&|k| format!("o{k}")),
            each(&|k| format!("→ o{} ≡ op o{k} c{k}", k + 1)),
        ),
    );
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

#[test]
fn a_level_that_is_named_in_joins_alone_is_tried() {
    let said = report(
        "levels-joined",
        "record As {a b} (M : Type a) : Type (a ⊔ (b + 1)) where
  holds : M → Type b

axiom weight {ℓ h} : {M : Type ℓ} → As {ℓ, ℓ ⊔ h} M → ℕ

axiom weight-le {ℓ h} : {M : Type ℓ} (P : As {ℓ, ℓ ⊔ h} M) → weight {ℓ, ℓ ⊔ h} P ≤ 3

axiom Ent {ℓ h k} : {M : Type ℓ} → As {ℓ, h} M → As {ℓ, k} M → Type (ℓ ⊔ h ⊔ k)

axiom via {ℓ h k j} : {M : Type ℓ} (P : As {ℓ, ℓ ⊔ h} M) (Q : As {ℓ, ℓ ⊔ k} M) (R : As {ℓ, ℓ ⊔ j} M) → Ent P Q → Ent Q R → Ent P R

axiom ent-prop {ℓ h k} : {M : Type ℓ} (P : As {ℓ, ℓ ⊔ h} M) (Q : As {ℓ, ℓ ⊔ k} M) → IsProp (Ent P Q)

axiom F {ℓ h} : {M : Type ℓ} → As {ℓ, h} M → As {ℓ, h} M

axiom F-id {ℓ h} : {M : Type ℓ} (P : As {ℓ, ℓ ⊔ h} M) → F P ≡ P

mod _ {κ} {M : Type κ} (P R : As {κ, κ} M) (Q S T : As {κ, κ + 1} M) where
  by_omega : weight {κ, κ} P + weight {κ, κ + 1} Q ≤ 6
  by_omega = omega (arith, weight-le)

  by_grind : weight {κ, κ} P + weight {κ, κ + 1} Q ≤ 6
  by_grind = grind (arith, weight-le)

  by_search : Ent P Q → Ent Q R → Ent P R
  by_search p q = search via

  by_grw : Ent Q S → Ent S T → Ent Q T
  by_grw p q = grw (p, via) q

  by_hlevel : IsProp (Ent P Q)
  by_hlevel = hlevel ent-prop

  by_simp : F (F Q) ≡ Q
  by_simp = simp F-id

axiom size' {h} : ℕ

axiom named-alone {ℓ h} : {M : Type ℓ} (P : As {ℓ, ℓ ⊔ h} M) → weight {ℓ, h} P ≤ size' {h}

stays_at_0 {κ} : {M : Type κ} (P : As {κ, κ} M) → weight {κ, 0} P ≤ size' {0}
stays_at_0 P = grind (arith, named-alone)

axiom two {ℓ m h} : {M : Type ℓ} {N : Type m} (P : As {ℓ, ℓ ⊔ h} M) (Q : As {m, m ⊔ h} N) → Ent P P → Ent Q Q

in_two_joins {κ} : {M : Type κ} {N : Type 0} (P : As {κ, κ} M) (Q : As {0, 0} N) → Ent P P → Ent Q Q
in_two_joins P Q p = grind (arith, two)

axiom both {ℓ m h} : {M : Type ℓ} {N : Type m} (P : As {ℓ, ℓ ⊔ h} M) (Q : As {m, m ⊔ h} N) → weight {ℓ, ℓ ⊔ h} P + weight {m, m ⊔ h} Q ≡ 0

by_the_second : (M : Type 3) (N : Type 0) (P : As {3, 3} M) (Q : As {0, 2} N) → weight {3, 3} P + weight {0, 2} Q ≡ 0
by_the_second M N P Q = simp both

axiom F-up {ℓ h} : {M : Type ℓ} (P : As {ℓ, ℓ ⊔ (h + 1)} M) → F P ≡ P

one_up {κ μ} : (M : Type κ) (P : As {κ, κ ⊔ (μ + 1)} M) → F (F P) ≡ P
one_up M P = simp F-up

axiom W {a b} : Type a → ℕ

axiom to-b {a b} : (A : Type a) → W {a, a ⊔ b} A ≡ size' {b}

axiom to-0 {a} : (A : Type a) → W {a, a} A ≡ size' {0}

stays_idle {κ} : (A : Type κ) → W {κ, κ} A ≡ size' {0}
stays_idle A = simp (to-b, to-0)

axiom Over {a b} : Type a → (ℕ → ℕ) → Type 0

axiom At {b} : Type 0

axiom over {a b} : (A : Type a) (g : ℕ → ℕ) → At {b} → Over {a, a ⊔ b} A (λ y. g y + 1)

under_binders {κ} : (A : Type κ) (g : ℕ → ℕ) → At {κ} → Over {κ, κ} A (λ y. g y + 1)
under_binders A g r = search over

too_low : (M : Type 1) (P : As {1, 0} M) → F P ≡ P
too_low M P = search F-id
",
    );
    for name in
        "by_omega by_grind by_search by_grw by_hlevel by_simp stays_at_0 in_two_joins by_the_second one_up stays_idle under_binders".split(' ')
    {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(
        said["too_low"].1, "search-no-proof",
        "{}",
        said["too_low"].2
    );
}

#[test]
fn goals_of_data_and_records_are_proved() {
    proves(
        "data",
        "arith",
        &[
            "(c : Color) → code c < 3",
            "(c d : Color) → code c ≡ code d → c ≡ d",
            "(p : Bool) (a b : ℕ) → a ≤ 5 → b ≤ 5 → pick p a b ≤ 5",
            "(p q : Bool) → (p && q) ≡ true → q ≡ true",
            "(a b : ℕ) → ◌≡◌ {A = Option ℕ} (some a) (some b) → a ≡ b",
            "(a : ℕ) → ◌≡◌ {A = Option ℕ} (some a) none → ⊥",
            "(r s : Pt) → r.x ≡ s.x → r.y ≡ s.y → r ≡ s",
            "(c : Below) → c.bound ≤ 4 → c.n ≤ 3",
            "(p q : ℕ × ℕ) → p.0 ≡ q.0 → p.1 ≡ q.1 → ◌≡◌ {A = Option (ℕ × ℕ)} (some p) (some q)",
        ],
    );
}

#[test]
fn connectives_are_taken_apart() {
    proves(
        "connectives",
        "arith",
        &[
            "(a b : ℕ) → (a ≤ b) ⊎ (b < a)",
            "(a b : ℕ) → (a < b) ⊎ (a ≡ b) → a ≤ b",
            "(a b : ℕ) → (a ≤ b) × (b ≤ a) → (a ≡ b) × (b ≡ a)",
            "(a : ℕ) → (a < 3 → ⊥) → (5 < a → ⊥) → (a ≡ 3) ⊎ ((a ≡ 4) ⊎ (a ≡ 5))",
            "(a : ℕ) → ((a ≤ 3 → a ≤ 3) → a ≤ 3) → a ≤ 3",
            "(a : ℕ) → (b : ℕ) × (b ≡ a + 1)",
        ],
    );
}

const TRUNCATED: &str = "abbrev Ex : (ℕ → Type 0) → Type 0
Ex P = ∥ ((k : ℕ) × P k) ∥₁

abbrev Or : Type 0 → Type 0 → Type 0
Or A B = ∥ A ⊎ B ∥₁

abbrev When : Bool → Type 0 → Type 0
When true A = ∥ A ∥₁
When false A = Unit {0}

record Has (n : ℕ) : Type 0 where
  one : Ex (λ k. n ≡ k + 1)

axiom Fine : ℕ → Type 0

axiom fine_prop : (n : ℕ) → IsProp (Fine n)

";

/// Of each line `call ⊢ goal`, after `head`: the line, with its status, code and words.
fn called<'a>(tag: &str, head: &str, rows: &'a str) -> Vec<(&'a str, (String, String, String))> {
    let row = |(i, row): (usize, &str)| {
        let (call, goal) = row.split_once(" ⊢ ").expect("a call and a goal");
        format!("g{i} : {goal}\ng{i} = {call}\n\n")
    };
    let text: String = rows.lines().enumerate().map(row).collect();
    let said = report(tag, &format!("{head}{text}"));
    let of = |(i, row)| (row, said[&format!("g{i}")].clone());
    rows.lines().enumerate().map(of).collect()
}

#[test]
fn a_truncation_is_opened_where_a_proposition_is_proved() {
    let rows = "grind ⊢ (n : ℕ) → Ex (λ k. n ≡ k + 1) → 0 < n
λ n h. grind ⊢ (n : ℕ) → Ex (λ k. n ≡ k + 1) → 0 < n
grind_qf ⊢ (n : ℕ) → Ex (λ k. n ≡ k + 1) → 0 < n
first_of (grind, omega) ⊢ (n : ℕ) → Ex (λ k. n ≡ k + 1) → 0 < n
λ n h. grind only h ⊢ (n : ℕ) → Ex (λ k. n ≡ k + 1) → 0 < n
grind ⊢ (n : ℕ) → Or (n ≡ 1) (n ≡ 2) → 0 < n
grind ⊢ (P : Type 0) → (((n : ℕ) → Ex (λ k. n ≡ k + 1) → 0 < n) → P) → P
grind ⊢ (n : ℕ) → Has n → 0 < n
grind ⊢ (n : ℕ) (b : Bool) → b ≡ true → When b (3 < n) → 2 < n
grind ⊢ (l m : List ℕ) → ∥ ((k : List ℕ) × (l ≡ k) × (m ≡ k)) ∥₁ → l ≡ m
grind ⊢ (A P : Type 0) → IsProp P → (A → P) → ∥ A ∥₁ → P
grind fine_prop ⊢ (A : Type 0) (n : ℕ) → (A → Fine n) → ∥ A ∥₁ → Fine n
grind ⊢ (n : ℕ) (A : Type 0) → Ex (λ k. n ≡ k + 1) → (0 < n) ⊎ A
grind ⊢ (f : ℕ → ℕ) → ((n : ℕ) → Or (f n ≡ 1) (f n ≡ 2)) → 0 < f 3
grind ⊢ (f : ℕ → ℕ) → ((n : ℕ) → Ex (λ k. f n ≡ k + 1)) → 0 < f 3
grind ⊢ (n m : ℕ) → n ≡ m + 1 → Ex (λ k. n ≡ k + 1)
grind ⊢ (n : ℕ) → Ex (λ k. n ≡ k + 2) → Ex (λ k. n ≡ k + 1)
grind ⊢ (a b c : ℕ) → Ex (λ k. b ≡ a * k) → Ex (λ k. c ≡ b * k) → Ex (λ k. c ≡ a * k)
grind ⊢ (n : ℕ) → (Ex (λ k. n ≡ 2 * k) → n ≡ 4) → n ≡ 2 → ⊥
grind ⊢ (a b : ℕ) → Or (a ≤ b) (b ≤ a)
grind_qf ⊢ (A B : Type 0) → Or A B → Or B A
grind ⊢ (A : Type 1) (B : Type 0) → ∥ A × B ∥₁ → ∥ B ∥₁ × ∥ A ∥₁
grind ⊢ (P : Type 0) (n m : ℕ) → (Ex (λ k. n ≡ k + 1) → P) → n ≡ m + 1 → P";
    for (row, said) in called("truncated", TRUNCATED, rows) {
        assert_eq!(said.0, "admitted", "{row}: {}", said.2);
    }
}

#[test]
fn a_truncation_gives_no_data_and_its_values_are_checked() {
    let data = "grind ⊢ (A : Type 0) → ∥ A ∥₁ → A
grind ⊢ (A B : Type 0) → Or A B → A ⊎ B
grind ⊢ (P : ℕ → Type 0) → Ex P → (k : ℕ) × P k
grind ⊢ (A : Type 0) (a b : A) → ∥ a ≡ b ∥₁ → a ≡ b
grind ⊢ (A : Type 0) (n : ℕ) → (A → Fine n) → ∥ A ∥₁ → Fine n
λ A P p f x. grind only (f, x) ⊢ (A P : Type 0) → IsProp P → (A → P) → ∥ A ∥₁ → P";
    let false_ones = "grind ⊢ (n : ℕ) → Ex (λ k. n ≡ k + 1) → 1 < n
grind ⊢ (n : ℕ) → Or (n ≡ 1) (n ≡ 2) → n ≡ 1
grind ⊢ (n : ℕ) → Or (n ≡ 1) (n ≡ 2) → n ≡ 2
grind ⊢ (n : ℕ) → Ex (λ k. n ≡ k + 1)";
    for (rows, fail) in [(data, false), (false_ones, true)] {
        for (row, (status, code, words)) in called("not-truncated", TRUNCATED, rows) {
            assert_ne!(status, "admitted", "{row}");
            assert_eq!(code == "grind-goal-fails", fail, "{row}: {words}");
            assert_eq!(
                words.contains("`∥∥₁_rec (hlevel L) grind h`"),
                !fail,
                "{row}: {words}"
            );
        }
    }
}

#[test]
fn a_private_proof_is_not_joined() {
    let shut = "from Prim.Native.Nat use ℕ, ◌<◌\n\npub record Low : Type 0 where\n  pub v : ℕ\n  lt : v < 8\n";
    let text = format!(
        "mod Shut\nfrom scratch.Shut use Low\n{HEAD}{PROOFS}t : (a b : Low) → a.v ≡ b.v → a ≡ b\nt = grind le_prop\n"
    );
    let out = run("shut-proof", &[("Lib.antt", &text), ("Shut.antt", shut)]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let mut all = doc["declarations"].as_array().expect("declarations").iter();
    let t = all.find(|d| d["name"] == "t").expect("it is told");
    assert_eq!(t["errors"][0]["matter"]["code"], "grind-not-looked-into");
}

#[test]
fn no_record_with_a_private_field_is_made_for_a_lemmas_variable() {
    let shut = "from Prim.Native.Nat use ℕ\n\npub record Box : Type 0 where\n  n : ℕ\n\nabbrev pub peek : Box → ℕ\npeek b = b.n\n";
    let text = format!(
        "mod Shut\nfrom scratch.Shut use Box, peek\n{HEAD}t : (P : ℕ → Type 0) → ((b : Box) → P (peek b)) → (a : ℕ) → P a\nt P h a = grind\n"
    );
    let out = run("shut-box", &[("Lib.antt", &text), ("Shut.antt", shut)]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let mut all = doc["declarations"].as_array().expect("declarations").iter();
    let t = all.find(|d| d["name"] == "t").expect("it is told");
    assert_eq!(t["errors"][0]["matter"]["code"], "grind-not-looked-into");
}

#[test]
fn what_a_blank_or_a_dropped_argument_stands_for_is_not_made_up() {
    let said = report(
        "blanks",
        "abbrev c : ℕ → ℕ
c n = 0

data Q : ℕ → Type 0 where
  q : (n k : ℕ) → Q n

l : (n : ℕ) → Q (c n)
l n = q (c n) n

axiom u : (n : ℕ) → Type 0 → sealed n ≡ 0

a_datum : (a : ℕ) → Q (c a)
a_datum a = grind (l _)

a_type : (A : Type 0) (a : ℕ) → sealed a ≡ 0
a_type A a = grind (u a _)

bare : (a : ℕ) → Q (c a)
bare a = grind_qf l
",
    );
    for (name, code) in [
        ("a_datum", "grind-not-looked-into"),
        ("a_type", "grind-not-looked-into"),
        ("bare", "grind-qf-lemma-in-the-list"),
    ] {
        assert_eq!(said[name].1, code, "{name}: {}", said[name].2);
    }
}

#[test]
fn an_entry_stands_at_the_instance_that_is_looked_up() {
    let said = report(
        "made-up",
        "record C : Type 0 where
  v : ℕ

Q : ℕ → Type 0
Q n = ℕ

abbrev after : (n : ℕ) ⦃c : C⦄ → Q n
unfolding Q
after n ⦃c⦄ = c.v

abbrev at_hand : C → Q 3
at_hand h = grind_qf (after 3)

takes_it : (h : C) → at_hand h ≡ after 3 ⦃c = h⦄
unfolding Q
takes_it h = refl

instance abbrev c1 : C
c1 = record { v = 1 }

abbrev at_it : ⦃c : C⦄ → Q c.v
unfolding Q
at_it ⦃c⦄ = c.v + 10

made_up : Q 5
made_up = grind at_it

abbrev l : (n : ℕ) ⦃c : C⦄ → n ≤ c.v → Q n
unfolding Q
l n ⦃c⦄ _ = c.v

beside_a_binder : C → Q 1
beside_a_binder = grind (l 1)
",
    );
    for (name, status) in [
        ("takes_it", "admitted"),
        ("made_up", "rejected"),
        ("beside_a_binder", "admitted"),
    ] {
        assert_eq!(said[name].0, status, "{name}: {}", said[name].2);
    }
}

/// In a row, and in the lists of a row's call, a call gives by it the value that it gives alone.
#[test]
fn a_truncation_gives_one_value_wherever_the_call_stands() {
    let text = "axiom wit : (n : ℕ) → Ex (λ k. n ≡ k + 1) → (k : ℕ) × k < n

abbrev alone : (n : ℕ) → Ex (λ k. n ≡ k + 1) → (k : ℕ) × k < n
alone n h = grind

abbrev read : (n : ℕ) → Ex (λ k. n ≡ k + 1) → (k : ℕ) × k < n
read n h = first_of (grind, search wit)

kept : (n : ℕ) (h : Ex (λ k. n ≡ k + 1)) → read n h ≡ alone n h
kept n h = refl

field : (n : ℕ) (h : Ex (λ k. n ≡ k + 1)) → (p : (k : ℕ) × k < n) × (p ≡ alone n h)
field n h = (first_of (grind, search wit), refl)

axiom again : (n : ℕ) → ((k : ℕ) × k < n) → (k : ℕ) × k < n

listed : (n : ℕ) (h : Ex (λ k. n ≡ k + 1)) → (p : (k : ℕ) × k < n) × (p ≡ again n (alone n h))
listed n h = (first_of (search (again n grind), search wit), refl)

shut : Type 0
shut = ℕ

made : shut
unfolding shut
made = 0

in_a_case : (A : Type 0) → IsProp A ⊎ A → ∥ A ∥₁ → (shut → A) → A
in_a_case A d h c = first_of (grind, search only (c, made))

by_itself : (A : Type 0) → IsProp A ⊎ A → ∥ A ∥₁ → (shut → A) → A
by_itself A d h c = grind

later : in_a_case ≡ by_itself
unfolding in_a_case by_itself
later = refl

abbrev at_a_path : {A : Type 0} {a b : A} {G : Type 0} → (a ≡ b → G) → a ≡ b → G
at_a_path g p = g p

mod _ (s : ∥ Bool ∥₁ → ∥ Bool ∥₁) (c d : ∥ Bool ∥₁) (e : c ≡ d) where
  by_simp : s c ≡ s d
  by_simp = at_a_path (λ h. simp h) e

  waits : s c ≡ s d
  waits = at_a_path (λ h. first_of (simp h, grind only c)) e

  waited : waits ≡ by_simp
  unfolding waits by_simp
  waited = refl

no_value : (P : Type 0) → IsProp P → ∥ P ∥₁ → P
no_value P c h = first_of (omega, grind)

no_path : (a b : ∥ Bool ∥₁) → a ≡ b
no_path a b = first_of (omega, grind)
";
    let said = report("truncated-read", &format!("{TRUNCATED}{text}"));
    for name in [
        "kept", "field", "listed", "later", "waited", "no_value", "no_path",
    ] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

const PROOFS: &str = "axiom le_prop : {n m : ℕ} → IsProp (n ≤ m)

abbrev Upto : ℕ → Type 0
Upto n = (i : ℕ) × i < n

data Sub (n : ℕ) : Type 0 where
  sub : (v : ℕ) → v < n → Sub n

data At (a : Upto 8) : ℕ → Type 0 where
  here : At a 0

axiom at : (i : ℕ) → i < 8 → ℕ

axiom two : (i : ℕ) → i < 8 → ℕ → i < 9 → ℕ

axiom V : ℕ → Type 0

axiom lemma : (a b : ℕ) → V a → a ≡ b

axiom of : (n : ℕ) → Upto n → ℕ

abbrev by_cases : (i : ℕ) → i < 8 → ℕ
by_cases zero p = 1
by_cases (suc n) p = at (suc n) p

";

#[test]
fn proofs_of_a_proposition_keep_no_terms_apart() {
    let two = "(i j : ℕ) (p : i < 8) (q : j < 8) →";
    let family = "(A : Type 0) (Q : ℕ → Type 0) (G : (i : ℕ) → Q i → A) (i : ℕ) (p q : Q i) →";
    let rows = format!(
        "grind le_prop ⊢ (i : ℕ) (p q : i < 8) → at i p ≡ at i q
grind le_prop ⊢ (i : ℕ) (p q : i < 8) → p ≡ q
first_of (grind le_prop, omega) ⊢ (i : ℕ) (p q : i < 8) → at i p ≡ at i q
grind le_prop ⊢ (i a : ℕ) (p q : i < 8) → a ≤ at i p → at i q ≤ 3 → a ≤ 3
grind le_prop ⊢ (i : ℕ) (p q : i < 8) → by_cases i p ≡ by_cases i q
grind le_prop ⊢ (i a b : ℕ) (p q : i < 8) (r t : i < 9) → a ≤ b → b ≤ a → two i p a r ≡ two i q b t
grind le_prop ⊢ {two} i ≡ j → of 8 (i, p) ≡ of 8 (j, q)
grind le_prop ⊢ {two} i ≡ j → ◌≡◌ {{A = Option (Sub 8)}} (some (sub i p)) (some (sub j q))
grind le_prop ⊢ {two} (n : ℕ) → i ≡ j → At (i, p) n → At (j, q) n
grind le_prop ⊢ (p q : (i : ℕ) → i < 8) (g : (ℕ → ℕ) → ℕ) → g (λ i. at i (p i)) ≡ g (λ i. at i (q i))
grind le_prop ⊢ (a b : Upto 8) → a.0 ≡ b.0 → a ≡ b
grind le_prop ⊢ (a b : Below) → a.n ≡ b.n → a.bound ≡ b.bound → a ≡ b
grind le_prop ⊢ (a : Upto 8) (q : 3 < 8) → a.0 ≡ 3 → of 8 a ≡ of 8 (3, q)
grind ⊢ (f : ℕ → ℕ) (a b : ℕ) (o : Option (a ≡ b)) (v : V a) → o ≡ some (lemma a b v) → f a ≡ f b
grind ⊢ (f : (i : ℕ) → (i ≡ 3 → ⊥) → ℕ) (i : ℕ) (p q : i ≡ 3 → ⊥) → f i p ≡ f i q
grind ⊢ {family} ((n : ℕ) → IsProp (Q n)) → G i p ≡ G i q
λ A Q G i p q h. grind_qf ⊢ {family} ((n : ℕ) → IsProp (Q n)) → G i p ≡ G i q"
    );
    for (row, said) in called("proofs", PROOFS, &rows) {
        assert_eq!(said.0, "admitted", "{row}: {}", said.2);
    }
    let rows = format!(
        "grind ⊢ (i : ℕ) (p q : i < 8) → at i p ≡ at i q
grind le_prop ⊢ {two} at i p ≡ at j q
grind le_prop ⊢ {family} G i p ≡ G i q
grind le_prop ⊢ (a b : Upto 8) → a.0 ≤ b.0 → a ≡ b"
    );
    let (apart, fails) = ("grind-not-looked-into", "grind-goal-fails");
    let codes = [apart, apart, fails, fails];
    for ((row, said), code) in called("no-proofs", PROOFS, &rows).into_iter().zip(codes) {
        assert_eq!(said.1, code, "{row}: {}", said.2);
        let told = said.2.contains("differ in what may be proofs");
        assert_eq!(
            told,
            row.contains("p q :") && code == apart,
            "{row}: {}",
            said.2
        );
    }
}

#[test]
fn listed_lemmas_are_taken_at_their_instances() {
    proves(
        "lemmas",
        "lists",
        &[
            "(l : List ℕ) (i a : ℕ) → i < len l → i < len (put l i a)",
            "(l : List ℕ) (i a : ℕ) → i < len l → get (put l i a) i ≡ a",
            "(l : List ℕ) (i a b : ℕ) → i + 1 < len l → get (put (put l i a) (i + 1) b) i ≡ a",
            "(l : List ℕ) (i j a : ℕ) → i < len l → get l j ≤ 7 → a ≤ 7 → get (put l i a) j ≤ 7",
            // (lemmas with a level of their own, at another level and at two)
            "(l : List (Type 0)) → len (put l 0 ℕ) ≡ len l",
            "(A : Type 1) (a : A) (l : List A) (m : List ℕ) → 1 < size (a ∷ l) + size (0 ∷ m)",
        ],
    );
}

#[test]
fn a_listed_lemmas_instance_argument_is_looked_up() {
    let said = report(
        "instances",
        "record Sized (A : Type 0) : Type 0 where
  of : A → ℕ

axiom Lawful : (A : Type 0) → Sized A → Type 0
axiom f : {A : Type 0} → A → A
axiom w : {A : Type 0} → A → ℕ
axiom weight : List ℕ → ℕ

instance abbrev of_lists : Sized (List ℕ)
of_lists = record { of = weight }

instance numbers : Sized ℕ
numbers = record { of = λ n. n }

instance axiom of_lists_lawful : Lawful (List ℕ) of_lists
instance axiom numbers_lawful : Lawful ℕ numbers

axiom w_of : {A : Type 0} ⦃s : Sized A⦄ (x : A) → w x ≤ s.of x
axiom of_f : {A : Type 0} ⦃s : Sized A⦄ ⦃l : Lawful A s⦄ (x : A) → s.of (f x) ≤ s.of x

a_premise : (a : ℕ) → numbers.of (f a) ≤ numbers.of a + 1
a_premise a = grind (arith, of_f)

not_shown : (l : List ℕ) → w l ≤ weight l + 1
not_shown l = grind (arith, w_of)

unfolded : (l : List ℕ) → weight (f l) ≤ weight l + 1
unfolded l = search (arith, of_f)

axiom of_le : {A : Type 0} ⦃s : Sized A⦄ ⦃l : Lawful A s⦄ (x : A) → s.of x ≤ 3
axiom of_two : {A : Type 0} ⦃s : Sized A⦄ {B : Type 0} ⦃t : Sized B⦄ (x : A) (y : B) → s.of x ≤ t.of y

no_key : (l : List ℕ) → weight l ≤ 4
no_key l = grind (arith, of_le)

no_key_typed : (l : List ℕ) → weight l ≤ 4
no_key_typed l = grind (arith, of_le {A = List ℕ})

no_key_of_two : (l : List ℕ) (a : ℕ) → weight l ≤ numbers.of a + 1
no_key_of_two l a = grind (arith, of_two)

shown : (s : Sized ℕ) → Lawful ℕ s → (a : ℕ) → s.of (f (f a)) ≤ s.of a
shown s l a = grind (arith, of_f)

under_a_binder : (A : Type 0) (s : Sized A) → Lawful A s → (x : A) → s.of (f x) ≤ s.of x + 1
under_a_binder = grind (arith, of_f)

axiom Shut : Type 0
axiom extent : Shut → ℕ → ℕ
axiom made : ℕ → Shut
instance axiom shut : Shut

axiom last : (x : ℕ) ⦃s : Shut⦄ → w x ≤ 3
axiom last_of : (x : ℕ) ⦃s : Shut⦄ → w x ≤ extent s x
axiom keyed : (x : ℕ) ⦃s : Shut⦄ (y : ℕ) → w y ≤ x + extent s 0
axiom equated : (x : ℕ) ⦃s : Shut⦄ → s ≡ made x → w x ≤ 3

applied : (a : ℕ) → w a ≤ 4
applied a = grind (arith, last a)

applied_named : (a : ℕ) → extent shut a ≤ 2 → w a ≤ 3
applied_named a h = grind_qf (arith, last_of a)

applied_shown : (s : Shut) (a : ℕ) → w a ≤ extent s a + 1
applied_shown s a = grind (arith, last_of a)

applied_keyed : (a b : ℕ) → ((s : Shut) → extent s 0 ≤ 2) → w b ≤ a + 2
applied_keyed a b h = grind (arith, keyed a)

applied_equated : (a : ℕ) → w a ≤ 4
applied_equated a = grind (arith, equated a)

applied_search : (a : ℕ) → (w a ≤ 4) ⊎ (a ≡ 1)
applied_search a = search (arith, last a)

applied_alone : (a : ℕ) → ((s : Shut) → extent s a ≤ 2) → w a ≤ 3
applied_alone a h = grind (arith, last_of a)

applied_bound : (a : ℕ) → (s : Shut) → w a ≤ extent s a + 1
applied_bound a = grind_qf (arith, last_of a)

applied_grind_qf : (a : ℕ) → w a ≤ 4
applied_grind_qf a = grind_qf (arith, last a)

abbrev branches : ℕ → ℕ → ℕ
branches zero x = x
branches (suc n) x = branches n (x + x + 1) + branches n (x * 3 + 1)

axiom long : ⦃s : Sized ℕ⦄ (x : ℕ) → w x ≡ branches x 1

broken_off : w {A = ℕ} 26 ≤ 3
broken_off = grind (arith, long) steps 2000

none : (b : Bool) → w b ≤ 3
none b = grind (arith, w_of)
",
    );
    for name in [
        "a_premise",
        "not_shown",
        "unfolded",
        "no_key",
        "no_key_typed",
        "no_key_of_two",
        "shown",
        "under_a_binder",
        "applied",
        "applied_named",
        "applied_shown",
        "applied_keyed",
        "applied_equated",
        "applied_search",
        "applied_alone",
        "applied_bound",
        "applied_grind_qf",
    ] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["none"].0, "rejected");
    let told = &said["broken_off"].2;
    assert!(told.contains("its own limit of 2000 steps"), "{told}");
}

/// `steps n` is the ceiling of each tactic's call, below the default and above it.
#[test]
fn each_tactic_takes_steps() {
    let mut text =
        "abbrev spin : ℕ → ℕ → ℕ\nspin zero a = a\nspin (suc n) a = spin n a\n\n".to_string();
    let calls = [
        "rw e refl",
        "rw e",
        "rw⁻¹ (← e)",
        "simp e",
        "simp e refl",
        "cc",
        "cc e",
        "omega",
        "omega e",
        "search e",
    ];
    for (k, call) in calls.iter().enumerate() {
        for (name, steps) in [("few", 20), ("many", 30_000_000)] {
            text += &format!(
                "{name}{k} : (a b : ℕ) → a ≡ b → spin 300 a + 1 ≡ b + 1\n{name}{k} a b e = {call} steps {steps}\n\n"
            );
        }
    }
    let said = report("each-steps", &text);
    for (k, call) in calls.iter().enumerate() {
        assert!(
            said[&format!("few{k}")].2.contains("more than 20 steps"),
            "{call}: {}",
            said[&format!("few{k}")].2
        );
        assert_eq!(
            said[&format!("many{k}")].0,
            "admitted",
            "{call}: {}",
            said[&format!("many{k}")].2
        );
    }
}

/// Steps past the default buy larger counts, in a second course.
#[test]
fn more_steps_buy_larger_counts() {
    let arrows = "ℕ → ".repeat(70);
    let goal = |name: &str, steps: &str| {
        format!("{name} : (b : Bool) → {arrows}not (not b) ≡ b\n{name} = grind{steps}\n\n")
    };
    let text = [goal("plain", ""), goal("bought", " steps 8000000")].concat();
    let said = report("more-steps", &text);
    assert!(
        said["plain"].2.contains("limit of depth"),
        "{}",
        said["plain"].2
    );
    assert_eq!(said["bought"].0, "admitted", "{}", said["bought"].2);
}

/// A lower ceiling refuses the call; it does not let another equation take the place of one whose try it cuts.
#[test]
fn fewer_steps_choose_nothing() {
    let text = "abbrev fib : ℕ → Bool → Bool\nfib zero b = b\nfib (suc zero) b = b\nfib (suc (suc n)) b = fib n (fib (suc n) b)\n\n\
        abbrev go : ℕ → ℕ → ℕ\ngo zero a = a\ngo (suc r) a = go r (suc a)\n\n\
        fewer : (S : ℕ → Type 0) (P : ℕ → ℕ → Type 0) (c : Bool) (g : ℕ → ℕ → Bool → ℕ) (f : ℕ → ℕ → ℕ) (j : ℕ → ℕ) (m k x : ℕ) \
        → ((r a : ℕ) → S r → go r a ≡ g r a (fib 22 c)) → f k ≡ j → S m → P (go (suc m) zero) (f k x) → P (go (suc m) zero) (j x)\n\
        fewer S P c g f j m k x l e w h = simp (l, e) at h steps 50000\n";
    let said = report("fewer-steps", text);
    assert!(
        said["fewer"].2.contains("more than 50000 steps"),
        "{}",
        said["fewer"].2
    );
}

/// The second course has room for the later searches, though the first search of the first course took all steps.
#[test]
fn more_steps_leave_room_for_the_later_searches() {
    let names = Vec::from_iter((0..14).map(|k| format!("b{k}")));
    let chain = |all: Vec<&String>| {
        let (last, before) = all.split_last().expect("names");
        (before.iter().rev()).fold(last.to_string(), |rest, b| format!("xor {b} ({rest})"))
    };
    let (there, back) = (
        chain(names.iter().collect()),
        chain(names.iter().rev().collect()),
    );
    let text = format!(
        "abbrev xor : Bool → Bool → Bool\nxor true b = not b\nxor false b = b\n\n\
         kept : (F G : (ℕ → ℕ) → ℕ) (f g : ℕ → ℕ) (H : Bool → ℕ → ℕ) → F (λ x. f (x + 1)) ≤ 3 → 5 ≤ F (λ x. f (1 + x)) \
         → ({} : Bool) → H ({there}) (G (λ x. g (x + 1))) ≡ H ({back}) (G (λ x. g (1 + x)))\n\
         kept F G f g H p q = grind_qf arith steps 12000000\n",
        names.join(" ")
    );
    let said = report("lose-none", &text);
    assert_eq!(said["kept"].0, "admitted", "{}", said["kept"].2);
}

/// More steps lose nothing, alone or in a row. (The goal is a sum, so that no last course is made.)
#[test]
fn more_steps_lose_no_key_over_code() {
    let goal = |name: &str, steps: &str| {
        format!(
            "{name} : (a : ℕ) (b : Bool) (hi : (ℕ → ℕ) → ℕ → ℕ) (g : Bool → ℕ → ℕ) → ((u k : ℕ) → hi (λ x. x + u) k ≤ g b u) \
             → g true (a + 1) ≤ 3 → g false (a + 1) ≤ 3 → (hi (λ x. x + (a + 1)) 0 ≤ 3) ⊎ ⊥\n\
             {name} a b hi g h p q = grind arith{steps}\n\n"
        )
    };
    let tried = goal("tried", " steps 5000000, cc)").replace("= grind", "= first_of (grind");
    let text = [goal("plain", ""), goal("bought", " steps 5000000"), tried].concat();
    let said = report("later-searches", &text);
    assert_eq!(
        [&said["plain"].0, &said["bought"].0, &said["tried"].0],
        ["admitted"; 3]
    );
}

/// The first course has the steps that the call asks for each search.
#[test]
fn steps_pay_for_a_power() {
    let text =
        "power : (x : ℕ) → x ≡ 150000 → 3 ^ x % 2 ≡ 1\npower = grind_qf arith steps 10000000\n";
    let said = report("a-power", text);
    assert_eq!(said["power"].0, "admitted", "{}", said["power"].2);
}

/// A refused call follows a power's step and an equation into products, and joins sums of the same terms.
#[test]
fn products_and_sums_are_read_further_in_the_second_attempt() {
    proves(
        "further",
        "arith",
        &[
            "(k x : ℕ) → 10 ^ suc k * (x / 2) ≡ 10 * (10 ^ k * (x / 2))",
            "(a k : ℕ) → a ^ suc k ≡ a ^ k * a",
            "(j k : ℕ) → 2 ^ suc j * 3 ^ suc k ≡ 6 * (2 ^ j * 3 ^ k)",
            "(a b x : ℕ) → a ≡ 2 * b → a * (x / 2) ≡ 2 * (b * (x / 2))",
            "(a m n : ℕ) → a ^ (m + n) ≡ a ^ m * a ^ n → a ^ suc (m + n) ≡ a ^ m * a ^ suc n",
            "(k : ℕ) → 2 ^ (k + 1) + 2 ^ (3 + k) ≡ 10 * 2 ^ k",
            "(a b : ℕ) → (a + b) ^ 2 ≡ a ^ 2 + 2 * (a * b) + b ^ 2",
            "(k : ℕ) → 0 ^ (k + 1000000000000) ≤ 1 → k ≤ k + 1",
            "(p q x m a k : ℕ) → (p + q) ^ 2 ≤ 5 → x ≤ m → x * a ^ suc k ≤ m * (a * a ^ k)",
            "(p q r x m a k : ℕ) → ((p + q + r) ^ 3) ^ 3 ≤ 5 → x ≤ m → x * a ^ suc k ≤ m * (a * a ^ k)",
        ],
    );
    let said = report(
        "sums",
        "round : (h k c : ℕ) → ((h + 1) % c + k) % c ≡ (h + (k + 1)) % c
round h k c = grind (arith, native.Nat.mod-add-mod) steps 100000

no : (k q : ℕ) → 2 ^ suc k * q ≡ 2 ^ k * q
no k q = grind arith
",
    );
    assert_eq!(said["round"].0, "admitted", "{}", said["round"].2);
    assert_eq!(said["no"].0, "rejected");
}

/// The attempt on exponents ends soon after its share.
#[test]
fn the_attempt_on_exponents_ends_soon_after_its_share() {
    let text = "abbrev above : ℕ → ℕ → ℕ
above zero m = m
above (suc n) m = suc (above n m)

long : (n : ℕ) → sealed n ≤ sealed (above 100000 n)
unfolding sealed
long n = omega arith

power : (a k : ℕ) → a ≤ 2 ^ k → sealed a ≤ k
power a k h = grind (arith, long) steps 160000

plain : (a k : ℕ) → a ≤ 2 * k → sealed a ≤ k
plain a k h = grind (arith, long) steps 160000

axiom P : ℕ → Type 0

abbrev read_power : (a k : ℕ) → a < 2 ^ k → (f : ℕ → ℕ) → ((m : ℕ) → f m ≤ f (suc m)) → f 0 ≡ 1 → (b : ℕ) → (n : ℕ) × (sealed b ≤ f n) × P n
read_power = grind arith steps 1600000

abbrev read_plain : (a k : ℕ) → a < 2 * k → (f : ℕ → ℕ) → ((m : ℕ) → f m ≤ f (suc m)) → f 0 ≡ 1 → (b : ℕ) → (n : ℕ) × (sealed b ≤ f n) × P n
read_plain = grind arith steps 1600000

abbrev slow : ℕ → ℕ → ℕ
slow zero m = m
slow (suc n) m = slow n m

spent_power : (a b k : ℕ) → a < 2 ^ k → slow 4000000 a ≤ b → slow 4000001 b ≤ a + 7 → sealed b ≤ a
spent_power a b k h p q = omega arith

spent_plain : (a b k : ℕ) → a < 2 * k → slow 4000000 a ≤ b → slow 4000001 b ≤ a + 7 → sealed b ≤ a
spent_plain a b k h p q = omega arith
";
    let out = run("power-share", &[("Lib.antt", &format!("{HEAD}{text}"))]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let steps = |name: &str| {
        let all = doc["declarations"].as_array().expect("declarations");
        let it = all.iter().find(|d| d["name"] == name).expect(name);
        assert_eq!(it["status"], "rejected");
        (it["steps"]["spent"]["tactic_calls"][0]["steps"].as_u64()).expect("the call's own steps")
    };
    let (power, plain) = (steps("power"), steps("plain"));
    assert!(
        plain > 200_000 && power < plain + 100_000,
        "{power}, {plain}"
    );
    for pair in ["read", "spent"] {
        let [power, plain] = ["power", "plain"].map(|it| steps(&format!("{pair}_{it}")));
        assert!(power < plain + 600_000, "{pair}: {power}, {plain}");
    }
}

/// The first goal needs the means of the further attempt, which would lose the second.
#[test]
fn the_attempt_on_exponents_has_the_further_means_only_if_they_were_asked_for() {
    let said = report(
        "both-attempts",
        "asked : (k : ℕ) (f : ℕ → ℕ) → ((n : ℕ) → f n ≤ f (suc n)) → f 0 ≡ 1 → (c : Color) → (code c < 3) × (0 < 2 ^ k)
asked k f h e c = grind arith

not_asked : (k : ℕ) (f : ℕ → ℕ) → ((n : ℕ) → n < 256 → f (n + 8) ≡ f n + 1) → f 0 ≡ 0 → (a b c d e g : Bool) → (f 256 + pick a 1 0 + pick b 1 0 + pick c 1 0 + pick d 1 0 + pick e 1 0 + pick g 1 0 ≤ 38) × (0 < 2 ^ k)
not_asked k f h z a b c d e g = grind arith
",
    );
    for name in ["asked", "not_asked"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// `grind_qf` reads powers in the attempt on exponents, wherever it stands, and on a share.
#[test]
fn grind_qf_reads_powers_in_the_attempt_on_exponents() {
    let goals = [
        "(x k : ℕ) → x % 2 ^ k < 2 ^ k",
        "(a b : ℕ) → (a + b) ^ 2 ≡ a ^ 2 + 2 * (a * b) + b ^ 2",
        "(a k : ℕ) → a ^ suc k ≡ a ^ k * a",
        "(k x y : ℕ) → x ≡ 2 ^ k → 2 ^ (k + 1) * y ≡ 2 * (y * x)",
    ];
    let mut text: String = (goals.iter().enumerate())
        .map(|(i, goal)| format!("g{i} : {goal}\ng{i} = first_of (grind_qf arith, assumption)\n\n"))
        .collect();
    text += "probed : (k : ℕ) → 0 < 2 ^ k
probed k = {! grind arith !}

fails : (k : ℕ) → 1 < 2 ^ k
fails k = grind_qf arith

abbrev go : List ℕ → ℕ → ℕ
go [] a = a
go (x ∷ xs) a = go xs (a + x)

abbrev slow : ℕ → ℕ → ℕ
slow zero m = m
slow (suc n) m = slow n m

axiom Q : List ℕ → ℕ → ℕ
axiom l : (r : List ℕ) (a : ℕ) → Q r a ≡ 1 → go r a ≡ 7

long : (x k y : ℕ) (xs : List ℕ) → y < 2 ^ k → Q xs (0 + x) ≡ slow 100000 1 → go (x ∷ xs) 0 ≡ 7
long x k y xs h q = rw (l xs _ (grind_qf arith)) refl

crowded : (x a : ℕ) (xs : List ℕ) (t : Bool) → (((a + 1) ^ 3 + 1) ^ 3 + 1) ^ 3 ≤ x → Q xs (0 + x) ≡ pick t 1 1 → go (x ∷ xs) 0 ≡ 7
crowded x a xs t h q = rw (l xs _ (grind_qf arith)) refl

in_a_list : (x k : ℕ) (xs : List ℕ) → (0 < 2 ^ k → Q xs (0 + x) ≡ 1) → go (x ∷ xs) 0 ≡ 7
in_a_list x k xs q = rw (l xs _ {! grind arith !}) refl

as_offered : (x k : ℕ) (xs : List ℕ) → (0 < 2 ^ k → Q xs (0 + x) ≡ 1) → go (x ∷ xs) 0 ≡ 7
as_offered x k xs q = rw (l xs _ grind_qf) refl

stray : (w k y b z : ℕ) → w < 2 ^ k → y ≡ 2 * b → y * z ≡ 2 * (b * z)
stray w k y b z h e = grind_qf arith

no_stray : (y b z : ℕ) → y ≡ 2 * b → y * z ≡ 2 * (b * z)
no_stray y b z e = grind_qf arith

towers : (x : ℕ) → sealed x ≤ ((((x + 1) ^ 3 + 1) ^ 3 + 1) ^ 3 + 1) ^ 3
towers x = grind_qf arith steps 160000
";
    let out = run("grind_qf-powers", &[("Lib.antt", &format!("{HEAD}{text}"))]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let of = |name: &str| {
        let all = doc["declarations"].as_array().expect("declarations");
        all.iter().find(|d| d["name"] == name).expect(name)
    };
    for (i, goal) in goals.iter().enumerate() {
        assert_eq!(of(&format!("g{i}"))["status"], "admitted", "{goal}");
    }
    for name in ["long", "crowded", "as_offered"] {
        assert_eq!(of(name)["status"], "admitted", "{name}");
    }
    assert_eq!(of("stray")["status"], of("no_stray")["status"]);
    for name in ["probed", "in_a_list"] {
        let offered = of(name)["notes"].to_string();
        assert!(offered.contains("`grind_qf` in place"), "{offered}");
    }
    for (name, most) in [("fails", 5_000), ("towers", 80_000)] {
        assert_eq!(of(name)["status"], "rejected");
        let steps = of(name)["steps"]["elaboration"].as_u64().expect("steps");
        assert!(steps < most, "{name}: {steps}");
    }
}

/// A large record type among the binders is not opened without end.
#[test]
fn a_large_record_is_left_shut() {
    proves("large", "arith", &["ex 40 → 1 ≤ 2"]);
}

#[test]
fn a_record_above_type_0_waits_unless_it_is_only_lifted_there() {
    let said = report(
        "lifted",
        "record Up {ℓ} (A : Type 0) : Type (ℓ + 1) where
  down : A

record P (a b : ℕ) : Type 0 where
  at : (i : ℕ) → i < a → i < b

axiom step : (a b c : ℕ) → P a b → P b c → P a c

record Call (a : ℕ) : Type 1 where
  new : ℕ
  fits : Up {0} (new < 9)
  ensures : P a new
  end : Unit {1}

record Model : Type 1 where
  carrier : Type 0
  never : ℕ → carrier → ⊥

record Calls (a : ℕ) : Type 1 where
  one : Call a
  two : Call one.new

through : (a : ℕ) (c : Calls a) → P a c.two.new
through a c = grind step

at_last : (a : ℕ) (m : Calls a × Model) → m.1.carrier → a ≤ 2
at_last a m x = grind

record Wide : Type 1 where
  carrier : Type 0
  much : ex 40

waits : (a : ℕ) (u : Wide) (h : (a < 3) ⊎ (a < 2)) → a ≤ 2
waits a u h = grind

record Laws : Type 1 where
  one : ℕ
  much : ex 40

laws_wait : (a : ℕ) (u : Laws) (h : (a < 3) ⊎ (a < 2)) → a ≤ 2
laws_wait a u h = grind

record Lifted (f : ℕ → ℕ) : Type 1 where
  step : (n : ℕ) → f (suc n) ≡ f n + n
  total : (n m : ℕ) → (f n ≤ f m) ⊎ (f m ≤ f n)
  end : Unit {1}

waits_later : (f g : ℕ → ℕ) (l : Lifted f) (mono : (u v : ℕ) → u ≤ v → g u ≤ g v) (a b d : ℕ) → f a ≤ b → b ≤ f d → g (f a) ≤ g (f d)
waits_later f g l mono a b d p q = grind
",
    );
    for name in ["through", "at_last", "waits", "laws_wait", "waits_later"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn the_course_for_functions_of_no_type_has_its_later_searches_and_counts() {
    let sum = |of: &str| Vec::from_iter((0..45).map(|k| format!("{of}x{k}"))).join(" + ");
    let text = format!(
        "abbrev Each : (ℕ → Type 0) → List ℕ → Type 0
Each p [] = Unit {{0}}
Each p (a ∷ l) = p a × Each p l

t : (a : ℕ) (m : List ℕ) → Each (λ x. x + a ≤ 9) m → Each (λ x. a + x ≤ 9) m ⊎ (a ≤ 3)
t a m h = grind_qf arith

abbrev Rises : (ℕ → ℕ → Bool) → List ℕ → Type 0
Rises _ [] = ℕ
Rises lt (a ∷ []) = ℕ
Rises lt (a ∷ b ∷ rest) = (lt a b ≡ true) × Rises lt (b ∷ rest)

abbrev Bit : ℕ → Type 0
Bit x = (x ≡ 0) ⊎ (x ≡ 1)

counts : (a b c d e : ℕ) (l : List ℕ) → Bit a → Bit b → Bit c → Bit d → Bit e → Rises (λ x y. not (leb y x)) l
  → Rises (λ x y. leb (x + 1) y) l × (a ≤ 1) × (b ≤ 1) × (c ≤ 1) × (d ≤ 1) × (e ≤ 1)
counts = grind arith

same : ℕ → ℕ
same n = n

same-is : (n : ℕ) → same n ≡ n
unfolding same
same-is n = refl

listed : ({} : ℕ) (l : List ℕ) → Rises (λ x y. not (leb y x)) l → ({} ≡ {}) × Rises (λ x y. leb (x + 1) y) l
listed = grind (arith, same-is)
",
        sum("").replace(" +", ""),
        sum("same "),
        sum(""),
    );
    let said = report("later-in-a-course", &text);
    for name in ["t", "counts", "listed"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn it_proves_under_levels_and_dimensions() {
    let said = report(
        "under",
        "levels {ℓ} : (X : Type ℓ) (f : X → ℕ) (a b : X) → a ≡ b → f a ≤ f b
levels = grind arith

dimension : (f : ℕ → ℕ) (a b : ℕ) (p : a ≡ b) (i : 𝕀) → f (p i) < 3 → f (p i) ≤ 2
dimension f a b p i = grind arith

not-at-a-dimension : (a : ℕ) (i : 𝕀) → a ≤ 2
not-at-a-dimension a i = grind arith

not-past-a-face : (a : ℕ) (h : ([ 0 = 1 ] → [ ]) → a < a) → a < a
not-past-a-face a h = grind_qf arith

no-value-past-a-face : (a : ℕ) (v : [ 0 = 1 ] → ℕ) → a < a
no-value-past-a-face a v = grind arith

abbrev OnALine : (ℕ → Type 0) → ((i : 𝕀) → ℕ) → ([ 0 = 1 ] → ℕ) → ℕ → Type 0
OnALine P h u n = P n

matched : (P : ℕ → Type 0) (a : ℕ) (p : (n : ℕ) → n ≡ n) (l : (n : ℕ) → n ≤ n → OnALine P (λ i. p n i) ([ ]) n)
  → OnALine P (λ i. p a i) ([ ]) a
matched P a p l = grind (arith, l)

sized : (k : 𝕀) (X A C D G B0 B1 B2 : Type 0) (R S : X → Type 0) (w : (x : X) → R x → S x) (h3 : A → B0 → D)
  (h2 : (B0 → B1 → B2 → D) → C) (h1 : (([ k = 0 ] → X → X → X → X → X → X) → A → C) → G) → G
sized k X A C D G B0 B1 B2 R S w h3 h2 h1 = grind_qf arith
",
    );
    for name in ["levels", "dimension", "sized", "matched"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    // (no value is chosen for a dimension, so this no is not checked)
    assert_eq!(said["not-at-a-dimension"].1, "grind-not-looked-into");
    // (what stands past the proof of a false face is not evaluated)
    assert_eq!(said["not-past-a-face"].1, "grind-qf-beyond-the-fragment");
    assert_eq!(said["no-value-past-a-face"].1, "grind-not-looked-into");
}

#[test]
fn codes_that_differ_in_their_levels_are_kept_apart() {
    let text = "abbrev Holds : Bool → Type 0
Holds true = Unit {0}
Holds false = ⊥

abbrev Large : Bool → Type 1
Large true = Type 0
Large false = Type 0

abbrev Larger : Bool → Type 2
Larger true = Unit {2}
Larger false = Unit {2}

t : (way : Bool) → Large way → (g : ℕ → Bool) (x : ℕ) → g x ≡ true → ((k : ℕ) → Holds (g k) → k < 7) → x < 7
t = grind arith

u : (way : Bool) → Larger way → (g : ℕ → Bool) (x : ℕ) → g x ≡ true → ((k : ℕ) → Holds (g k) → k < 7) → x < 7
u = grind arith

abbrev Any {ℓ} : Bool → Type ℓ
Any true = Unit {ℓ}
Any false = Unit {ℓ}

v : (way : Bool) (g : ℕ → Bool) (x : ℕ) → g x ≡ true → ((k : ℕ) → Any {0} (g k) → k < 7) → Any {1} way → x < 7
v = grind arith
";
    let said = report("levels-apart", text);
    for name in ["t", "u", "v"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn a_false_goal_is_refuted_at_values_that_the_kernel_has_checked() {
    let goals = [
        (
            "(a : ℕ) → a ≤ 4 → a ≤ 3",
            "fails, where it asks for `a ≤ 3`, at `a` = `4`",
        ),
        ("(c : Color) → code c < 2", "`c` = `blue`"),
        ("(c : Below) → c.n ≤ 3", "`c.n` = `4`"),
        (
            "(f : ℕ → ℕ) (a b : ℕ) → f a ≡ f b → a ≡ b",
            "a b`, at `a` = ",
        ),
        (
            "(x y : ℕ) → evenb x ≡ evenb y",
            "asks for `evenb x ≡ evenb y`",
        ),
        ("(l : List ℕ) → len l ≤ 2", "`l` = `0 ∷ 0 ∷ 0 ∷ []`"),
        // (the search's values take the call or the product for an unknown, so others are tried)
        ("(l : List ℕ) → put l 0 (get l 1) ≡ l", "`l` = `1 ∷ []`"),
        ("(a b : ℕ) → a < 256 → b < 256 → a * b ≤ a + b", "`b` = `3`"),
        ("(a b : ℕ) → a < 10 → b ≤ 999 → a * b ≤ 8990", "`b` = `999`"),
        // (the list is read off the equation in a later field)
        (
            "(a : ℕ) (h : (a ≤ 9) × ((v : List ℕ × Bool) × (7 ∷ [] ≡ put v.0 5 0))) → a ≤ 3",
            "`a` = `4`",
        ),
        // (its hypothesis holds where its own premise does not)
        ("(a : ℕ) → (((a ≤ 3 → ⊥) → ⊥) → a ≤ 3) → a ≤ 3", "`a` = `4`"),
    ];
    let said = each("false", "arith", &goals.map(|g| g.0));
    for ((goal, (_, code, words)), (_, at)) in said.iter().zip(goals) {
        assert_eq!(code, "grind-goal-fails", "{goal}: {words}");
        assert!(
            words.contains("`grind`: the goal does not follow. The hypotheses hold, and "),
            "{words}"
        );
        assert!(words.contains(at), "{goal}: {words}");
    }
}

/// The proof comes of a search that follows `grind`'s turn, and larger factors would make the check of values run on.
#[test]
fn other_values_take_nothing_from_a_later_search() {
    let text = "data W : Type 0 where
  nil : W
  p : ℕ → W → W

data Good : (W → W) → Type 0 where
  base : Good (λ w. w)
  step : (n : ℕ) (f : W → W) → Good f → Good (λ w. p n (f w))

lift : (f : W → W) → Good f → ∥ Good f ∥₁
lift f g = ∣ g ∣₁

t : (x y a b : ℕ) → a < 18446744073709551616 → b < 18446744073709551616 → 1 ≤ 2 ^ (a * b) → ∥ Good (λ w. p x (p y w)) ∥₁
t x y a b h k u = search (arith, base, step, lift)

abbrev iter : (ℕ → ℕ) → ℕ → ℕ
iter f zero = f 1
iter f (suc n) = f (iter f n)

abbrev ackl : List ℕ → ℕ → ℕ
ackl [] = suc
ackl (_ ∷ l) = iter (ackl l)

u : (x y a b : ℕ) (l : List ℕ) → a < 6 → b < 6 → len l ≡ a → 1 ≤ ackl l 0 + a * b → ∥ Good (λ w. p x (p y w)) ∥₁
u x y a b l h k e q = first_of (grind arith, grind arith, grind arith, search (arith, base, step, lift))

v : (x y a b : ℕ) → a < 6 → b < 6 → 1 ≤ a * b + 1 → ∥ Good (λ w. p x (p y w)) ∥₁
v x y a b h k q = search (arith, base, step, lift) steps 4700
";
    let said = report("other-values", text);
    for name in ["t", "u", "v"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// The guard is the only difference between the two functions. Keep its value
/// in both the text and the structured refusal even when the list is cut.
#[test]
fn a_refusal_keeps_the_fields_before_their_combinations() {
    let source = r#"from std.Bool use Bool, false, not, ◌&&◌, ◌||◌
from std.Path use ◌≡◌

record Flags : Type 0 where
  a : Bool
  b : Bool
  c : Bool
  d : Bool
  e : Bool
  f : Bool
  enabled : Bool

active : Flags → Bool
active s = (s.a && not s.b) || (s.c && not s.d) || (s.e && not s.f)

guarded : Flags → Bool
guarded s = active s && s.enabled

same : (s : Flags) → guarded s ≡ false → active s ≡ false
unfolding active guarded
same s h = grind_qf
"#;
    let out = run("guard", &[("Lib.antt", source)]);
    assert_eq!(out.status.code(), Some(1));
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("a report");
    let last = doc["declarations"].as_array().unwrap().last().unwrap();
    let err = &last["errors"][0];
    assert_eq!(err["matter"]["code"], "grind-goal-fails");
    let at = &err["matter"]["found"]["at"];
    let rows = at["values"].as_array().unwrap();
    // (the report has every value, and the words below name the first twelve)
    assert_eq!(rows.len(), 16);
    let text = |part: &serde_json::Value| {
        let i = part["term"].as_u64().unwrap() as usize;
        err["terms"][i]["text"].as_str().unwrap()
    };
    let values: BTreeMap<_, _> = rows
        .iter()
        .map(|pair| (text(&pair["term"]), text(&pair["value"])))
        .collect();
    assert_eq!(values.get("s.enabled"), Some(&"false"), "{values:?}");
    for name in ["s.a", "s.b", "s.c", "s.d", "s.e", "s.f"] {
        assert!(values.contains_key(name), "{values:?}");
    }
    let message = err["message"].as_str().unwrap();
    assert!(message.contains("`s.enabled` = `false`"), "{message}");
    assert_eq!(message.matches("` = `").count(), 12, "{message}");
    let left = rows.len() - 12 + at["more"].as_u64().unwrap() as usize;
    assert!(
        message.contains(&format!("and {left} more terms")),
        "{message}"
    );
}

#[test]
fn a_refusal_gives_the_goals_own_terms_first_and_counts_long_ones() {
    let far: String = (0..14).map(|i| format!("f {i} ≤ 3 → ")).collect();
    let long = vec!["sealed a"; 30].join(" + ");
    let vars: Vec<String> = (0..14).map(|i| format!("x{i}")).collect();
    let (names, sum) = (vars.join(" "), vars.join(" + "));
    let text = format!(
        "t : (f : ℕ → ℕ) (a b : ℕ) → {far}f ({long}) ≤ 3 → sealed b ≤ 3\nt f a b = grind arith\n
u : (f : ℕ → ℕ) ({names} : ℕ) → 5 ≤ x13 → f ({sum}) + x0 ≡ {sum}\nu f = grind arith\n"
    );
    let said = report("short", &text);
    let words = &said["t"].2;
    assert!(words.contains("more terms") && words.len() < 700, "{words}");
    let words = &said["u"].2;
    assert!(
        words.contains(" at `f (") && words.contains("`x13` = `"),
        "{words}"
    );
}

/// A refusal's words name twelve of the values at which the goal fails; the report has every one that the tactic handed over, so the one that decides is not lost with the rest.
#[test]
fn the_report_has_every_value_that_the_words_leave_out() {
    let text = "record Request : Type 0 where
  force : Bool
  dry : Bool
  mirror : Bool
  hard : Bool
  unread : Bool
  skip : Bool
  amend : Bool
  pushed : Bool

abbrev one_of : Bool → Bool → Bool
one_of a b = not (not a && not b)

abbrev old : Request → Bool
old r = one_of (one_of (one_of (one_of (r.force && not r.dry) (r.mirror && not r.dry)) r.unread) r.skip) (r.amend && r.pushed)

abbrev new : Request → Bool
new r = one_of (one_of (one_of (one_of (r.force && not r.dry && r.hard) (r.mirror && not r.dry)) r.unread) r.skip) (r.amend && r.pushed)

same : (r : Request) → new r ≡ false → old r ≡ false
same r h = grind_qf
";
    let out = run("every-value", &[("Lib.antt", &format!("{HEAD}{text}"))]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let declarations = doc["declarations"].as_array().expect("declarations");
    let same = (declarations.iter())
        .find(|d| d["name"] == "same")
        .expect("same");
    let (first, words) = (&same["errors"][0], same["errors"][0]["message"].to_string());
    let at = &first["matter"]["found"]["at"];
    let values = at["values"].as_array().expect("values").len();
    let more = at["more"].as_u64().expect("more") as usize;
    assert!(values > 13, "{values}: {words}");
    let named = words.matches("` = `").count();
    let left = common::num_before(&words, " more terms").expect("more terms");
    assert_eq!((named, named + left), (12, values + more), "{words}");
}

/// A shut definition in the goal or in a hypothesis is tried on an `unfolding` line; in a signature, where no line serves, it is named.
#[test]
fn a_shut_definition_gets_a_trial_run() {
    let said = report(
        "shut-trial",
        "goal : (n : ℕ) → sealed n ≡ n\ngoal n = grind\n
listed : (n : ℕ) → sealed n ≡ n\nlisted n = grind sealed\n
fact : (n : ℕ) → sealed n < 3 → n < 3\nfact n h = grind_qf\n
abbrev at : (n : ℕ) → n < sealed 2 → ℕ\nat n _ = n\n
by-grind : at 1 grind ≡ 1\nby-grind = refl\n
by-omega : at 1 omega ≡ 1\nby-omega = refl\n",
    );
    for name in ["goal", "listed", "fact"] {
        assert!(said[name].2.contains("`unfolding sealed`"), "{said:?}");
    }
    for name in ["by-grind", "by-omega"] {
        assert!(said[name].2.contains("`unfold … in`"), "{said:?}");
    }
}

/// No lemma is in sight: what is cut is the comparison of thirteen functions.
#[test]
fn a_refusal_names_the_count_that_cut_the_search() {
    let facts: String = (0..12)
        .map(|i| format!("F (λ x. x + {i}) ≤ 3 → "))
        .collect();
    let text = format!("t : (F : (ℕ → ℕ) → ℕ) → {facts}F (λ x. x + 20) ≤ 3\nt = grind arith\n");
    let words = &report("count-named", &text)["t"].2;
    assert!(words.contains("limit of comparisons"), "{words}");
}

/// Thirty lists wait to be split on, and a goal has seventy binders. No limit is met by two literals of 150 elements, by a hypothesis
/// with 300 arguments, or by twelve subtractions under a low `steps`.
#[test]
fn a_refusal_names_the_limit_that_cut_its_reading() {
    let list = |last: &str| format!("({}{last} ∷ [])", "0 ∷ ".repeat(150));
    let text = format!(
        "pairs : (x y : ℕ) → ◌≡◌ {{A = List ℕ}} {} {}
pairs = grind arith

abbrev drop1 : List ℕ → List ℕ
drop1 [] = []
drop1 (_ ∷ l) = l

unrolled : (f : ℕ → List ℕ) → {}⊥
unrolled = grind arith

arguments : (f : ℕ → ℕ) → ({}f 0 ≤ 1) → f 0 ≤ 1
arguments = grind arith

deep : (b : Bool) → {}not (not b) ≡ b
deep = grind arith steps 1000000

cases : ({} : ℕ) → {}0 ≤ {}0
cases = grind arith steps 400000
",
        list("x"),
        list("y"),
        (0..30)
            .map(|i| format!("1 ≤ len (drop1 (f {i})) → "))
            .collect::<String>(),
        (0..300)
            .map(|i| format!("(x{i} : ℕ) → "))
            .collect::<String>(),
        "ℕ → ".repeat(70),
        (0..12).map(|i| format!("x{i} y{i} ")).collect::<String>(),
        (0..12).map(|i| format!("x{i} + ")).collect::<String>(),
        (0..12)
            .map(|i| format!("(x{i} - y{i}) + y{i} + "))
            .collect::<String>(),
    );
    let said = report("named-limits", &text);
    for (name, words) in [
        ("pairs", "does not follow"),
        ("unrolled", "limit of splits in one case"),
        ("deep", "limit of depth for a case split"),
    ] {
        assert!(said[name].2.contains(words), "{name}: {}", said[name].2);
    }
    assert!(!said["deep"].2.contains("lowered"), "{}", said["deep"].2);
    for name in ["arguments", "cases"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// No case is full of instances: one lemma fits 400 pairs, and another brings its own next term.
#[test]
fn a_refusal_tells_why_lemmas_were_left_out() {
    let facts: String = (0..20).map(|i| format!("f {i} ≤ g {i} → ")).collect();
    let text = format!(
        "axiom f : ℕ → ℕ
axiom g : ℕ → ℕ
axiom A : Type 0
axiom s : A → A
axiom w : A → ℕ

pairs : (h : ℕ → ℕ) → ((x y : ℕ) → f x ≤ g y + 100) → {facts}h 0 ≤ 3
pairs = grind arith

chain : (a : A) → ((x : A) → w x ≤ w (s x)) → w a ≤ 3
chain = grind arith

short : (a : A) → ((x : A) → w x ≤ w (s x)) → w a ≤ 3
short = grind arith steps 400000
"
    );
    let said = report("left-out", &text);
    for (name, words) in [("pairs", "limit of ways"), ("chain", "limit of distance")] {
        assert!(said[name].2.contains(words), "{name}: {}", said[name].2);
    }
    // (fewer steps do not lower that limit)
    assert_eq!(said["short"].2, said["chain"].2);
}

/// Goals that hold, or that nothing refutes. Whether `grind` proves them or not, it does not say that they fail, and it ends in words of its own.
#[test]
fn no_goal_that_holds_is_said_to_fail() {
    let goals = [
        "ℕ ⊎ ⊥",
        "Wr",
        "Bool ⊎ Bool",
        "(x : Wr) → Wr",
        "(a : ℕ) → ((1 ≤ 1) × Wr → a ≤ 3) → a ≤ 3",
        "(a : ℕ) → ((Wr → Wr) → a ≤ 3) → a ≤ 3",
        "(x : Em ℕ) → ⊥",
        "(a : ℕ) → ◌≡◌ {A = ℕ → ℕ} (λ x. 1) (λ x. 2) → a ≤ 3",
        "(a b : Unit {0}) → ◌≡◌ {A = Option (Unit {0})} (some a) (some b)",
        "(x y z : Unit {0} ⊎ Unit {0}) → (x ≡ y) ⊎ ((y ≡ z) ⊎ (x ≡ z))",
        "(x y : ℕ) → 1 ≤ expN y",
        "(x : ℕ) → evenb (x + x) ≡ true",
        "(b : ℕ) → b ≤ b * b",
        "(a : ℕ) → sealed a ≤ a",
        "(l : List ℕ) (a : ℕ) → len (put l 0 a) ≡ len l",
        "(X : Type 0) (x y : X) → ((x ≡ y → ⊥) → ⊥) → x ≡ y",
    ];
    for (goal, (status, code, words)) in each("holds", "arith", &goals) {
        assert!(
            status == "admitted" || (code.starts_with("grind-") && code != "grind-goal-fails"),
            "{goal}: {words}"
        );
    }
    // (a hypothesis that the text cannot name is not read, and holds all the same)
    let said = report(
        "unnamed",
        "unnamed : (a : ℕ) → a ≤ 3 → a < 4\nunnamed a _ = grind arith\n",
    );
    assert_eq!(said["unnamed"].1, "grind-not-looked-into");
}

#[test]
fn what_it_says_where_it_does_not_prove() {
    let said = report(
        "words",
        "keep : (a b : ℕ) → a < b → ℕ
keep a b h = 0

not-looked-into : (y : ℕ) → 1 ≤ expN y
not-looked-into = grind arith

marked : (a b : ℕ) → a ≡ b → b ≤ a
marked a b e = grind (arith, ← e)

few-steps : (c d : Color) → code c ≡ code d → c ≡ d
few-steps = grind arith steps 10

recursion : ℕ → ℕ
recursion zero = 0
recursion (suc n) = keep (recursion n) 1 (grind arith)

no-values : (X : Type 0) → X
no-values = grind arith

data Ev : ℕ → Type 0 where
  start : Ev 0
  next : (n : ℕ) → Ev n → Ev (suc (suc n))

none-to-check : Ev 4
none-to-check = grind arith

value : (o : Option ℕ) (a : ℕ) → o ≡ some a → (u : ℕ) × (o ≡ some u) × (u ≤ 3)
value = grind arith

value-written : (n : ℕ) → (m : ℕ) × (n < m) × (m < n + 40)
value-written n = (n + 1, grind arith, grind arith)

over-the-interval : (a : ℕ) → (i : 𝕀) → a ≤ a
over-the-interval = grind arith

any : {n : ℕ} → n ≤ n → ℕ
any p = 0

not-determined : ℕ
not-determined = any (grind arith)

data Box (n : ℕ) : Type 0 where
  box : Box n

ill-typed : (t : (f : ℕ → ℕ) → ex (f 0)) (g : ℕ → ℕ) → ◌≡◌ {A = ℕ → ℕ} (λ x. 0) (λ x. x) → g (t (λ x. 0)) ≡ g (t (λ x. x))
ill-typed = grind arith
",
    );
    for (name, code, words) in [
        (
            "not-looked-into",
            "grind-not-looked-into",
            "`grind` found no proof. It did not look into `expN y`, so these may not break the goal",
        ),
        ("marked", "grind-mark-on-an-entry", "take the mark off"),
        (
            "over-the-interval",
            "grind-outside-the-fragment",
            "it met a function of a dimension or of a face",
        ),
        (
            "not-determined",
            "grind-goal-is-not-determined",
            "`grind`: ",
        ),
        (
            "ill-typed",
            "grind-not-looked-into",
            "so these may not break the goal",
        ),
        (
            "no-values",
            "grind-goal-fails",
            "change the statement, or bring in a hypothesis that makes it hold",
        ),
        (
            "none-to-check",
            "grind-not-looked-into",
            "`grind` found no proof of `Ev 4`; list a lemma or a constructor that proves it",
        ),
        (
            "value",
            "grind-outside-the-fragment",
            "found no value for it at which it proves the later fields; write each value",
        ),
        (
            "few-steps",
            "grind-count-met",
            "`grind` stopped at its own limit of 10 steps (`steps n` at the end of a call of `grind` sets it, up to 12800000)",
        ),
        (
            "recursion",
            "grind-goal-fails",
            "does not follow as it is posed here, where nothing but the type is known of `recursion n`",
        ),
    ] {
        assert_eq!(said[name].1, code, "{name}: {}", said[name].2);
        assert!(said[name].2.contains(words), "{name}: {}", said[name].2);
    }
    assert_eq!(said["value-written"].0, "admitted");
}

/// What does not unfold is named in a row and at a count, also behind an abbreviation and in a field.
#[test]
fn what_does_not_unfold_is_named_where_it_was_read() {
    let said = report(
        "named",
        "twice : ℕ → ℕ
twice n = n + n

thrice : ℕ → ℕ
thrice n = n + n + n

record Given : Type 0 where
  x : ℕ
  y : ℕ
  told : y ≡ thrice x

abbrev Goal : Given → Type 0
Goal c = c.y + c.x + c.x ≡ twice c.x + 3 * c.x

row : (c : Given) → Goal c
row c = first_of (grind_qf arith, grind arith)

count : (c : Given) → ((k : ℕ) → twice k ≤ twice (k + 1)) → Goal c
count c h = grind arith

atoms : (c : Given) → c.y ≡ 3 * c.x
atoms c = omega

ceiling : (c : Given) → Goal c
ceiling c = omega steps 5

total : (a b : ℕ) → (a ≤ b) ⊎ (b ≤ a)
total a b = grind arith

a-lemma : (a b : ℕ) → ((n : ℕ) → n ≤ a → n ≤ b) → a + b ≤ b
a-lemma a b h = omega (total (twice a) b)
",
    );
    let argument = "an `unfolding` line may name them: `twice`";
    let told = &said["a-lemma"].2;
    assert!(told.trim_end().ends_with(argument), "{told}");
    let first = "an `unfolding` line may name them: `twice`";
    assert!(said["ceiling"].2.contains(first), "{}", said["ceiling"].2);
    let atom = "an `unfolding` line may name them: `thrice`";
    assert!(said["atoms"].2.contains(atom), "{}", said["atoms"].2);
    for name in ["row", "count"] {
        let told = &said[name].2;
        let line = told.split("an `unfolding` line may name them: ").nth(1);
        let both = |it: &str| it.contains("`twice`") && it.contains("`thrice`");
        assert!(line.is_some_and(both), "{name}: {told}");
    }
}

/// A `let` or a `where` bars no guess of `search` at a proposition that shows.
#[test]
fn a_named_proposition_bars_no_guess() {
    let said = report(
        "named-guess",
        "record Mono (f : ℕ → ℕ) : Type 0 where
  mono : (a b : ℕ) → a ≤ b → f a ≤ f b

comp : (g f : ℕ → ℕ) → Mono g → Mono f → Mono (λ x. g (f x))
comp g f p q = record { mono = λ a b h. p.mono (f a) (f b) (q.mono a b h) }

in-a-let : (f g : ℕ → ℕ) → Mono g → Mono f → Mono (λ x. g (f x))
in-a-let f g p q = let r : Mono (λ x. g (f x)) = search comp in r

in-where : (f g : ℕ → ℕ) → Mono g → Mono f → Mono (λ x. g (f x))
in-where f g p q = r
  where
    r : Mono (λ x. g (f x))
    r = search comp
",
    );
    for name in ["in-a-let", "in-where"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// `first_of (x, y)` is `x` wherever `x` passes, at its default, at few steps and at more: a call's last tries go by its own text.
#[test]
fn a_call_in_a_row_does_what_it_does_alone() {
    let mut text = String::from(
        "record Mono (f : ℕ → ℕ) : Type 0 where
  mono : (a b : ℕ) → a ≤ b → f a ≤ f b

comp : (g f : ℕ → ℕ) → Mono g → Mono f → Mono (λ x. g (f x))
comp g f p q = record { mono = λ a b h. p.mono (f a) (f b) (q.mono a b h) }

abbrev add : ℕ → ℕ → ℕ
add a zero = a
add a (suc b) = suc (add a b)

axiom add-is : (a b : ℕ) → add a b ≡ b + a

",
    );
    // (the goal, its variables, the call, one that finds nothing there, and whether the call needs its last tries)
    let all = [
        (
            "(c : Bool) (g : Bool → Bool) → c ≡ true → either c (λ x. elim x [ true ↦ false | false ↦ true ]) g true ≡ false",
            "c g e",
            ["grind", "omega"],
            false,
        ),
        (
            "(Q : ℕ → ℕ → Type 0) (k : ℕ) → ((m : ℕ) → m < k → (x : ℕ) × Q m x) → ((m : ℕ) → k ≤ m → (x : ℕ) × Q m x) → (n : ℕ) → (x : ℕ) × Q n x",
            "Q k low high",
            ["grind", "assumption"],
            true,
        ),
        (
            "(f g : ℕ → ℕ) → Mono g → Mono f → Mono (λ x. g (f x))",
            "f g p q",
            ["search comp", "assumption"],
            true,
        ),
        (
            "(f : ℕ → ℕ) (x : ℕ) (l : List ℕ) → each f (x ∷ l) ≡ f x ∷ each f l",
            "f x l",
            ["simp add-is", "omega"],
            true,
        ),
        (
            "(a b : ℕ) → add (add a b) 0 ≡ b + a",
            "a b",
            ["omega add-is", "assumption"],
            true,
        ),
        (
            "(a b : ℕ) → add (add a b) 0 ≡ b + a",
            "a b",
            ["omega (add-is, add)", "assumption"],
            true,
        ),
        (
            "(f g : ℕ → ℕ) (y : ℕ) → f ≡ g → (w : f y ≡ y) → w ≡ (λ i. w i)",
            "f g y c w",
            ["simp c", "omega"],
            true,
        ),
        (
            "(a b : ℕ) → a ≤ b → a < b + 1",
            "a b h",
            ["grind", "assumption"],
            false,
        ),
    ];
    for (k, (goal, xs, [x, y], _)) in all.iter().enumerate() {
        for (how, x) in [
            ("usual", x.to_string()),
            ("few", format!("{x} steps 100000")),
            ("more", format!("{x} steps 20000000")),
        ] {
            let alone = format!("alone-{how}-{k}");
            text += &format!("{alone} : {goal}\n{alone} {xs} = {x}\n\n");
            for (at, row) in [
                ("first", format!("{x}, {y}")),
                ("between", format!("{y}, {x}, {y}")),
                ("inside", format!("first_of ({x}, {y}), {y}")),
                ("last", format!("{y}, {x}")),
            ] {
                let it = format!("{at}-{how}-{k}");
                text += &format!("{it} : {goal}\n{it} {xs} = first_of ({row})\n\n");
                text += &format!("same-{it} : {it} ≡ {alone}\nunfolding {it} {alone}\n");
                text += &format!("same-{it} = refl\n\n");
            }
        }
    }
    text += "vain : (f : ℕ → ℕ) (a : ℕ) → sealed a ≡ f a\nvain f a = grind steps 100000\n";
    let said = report("as-alone", &text);
    assert!(!said["vain"].2.contains("last tries"), "{}", said["vain"].2);
    for (k, it) in all.iter().enumerate() {
        for (how, passes) in [("usual", true), ("few", !it.3), ("more", true)] {
            for at in ["alone", "first", "between", "inside", "last"] {
                let (name, same) = (format!("{at}-{how}-{k}"), format!("same-{at}-{how}-{k}"));
                assert_eq!(
                    said[&name].0 == "admitted",
                    passes,
                    "{name}: {}",
                    said[&name].2
                );
                let told = said[&name].2.contains("left out its last tries");
                assert!(told == !passes || at != "alone" && !passes, "{name}");
                let same = said.get(&same).filter(|_| passes);
                assert!(same.is_none_or(|it| it.0 == "admitted"), "{name}: {same:?}");
            }
        }
    }
}

/// A row's refusal does not hide that a later call gave up; where values end the row, nothing is said of an earlier one.
#[test]
fn a_row_tells_which_call_gave_up() {
    let said = report(
        "gave-up",
        "later : (f : ℕ → ℕ) → ((n : ℕ) → f n ≤ f (n + 1)) → f 0 ≤ f 2
later = first_of (grind_qf arith, grind arith steps 10)

fails : (a b : ℕ) → a ≤ b
fails = first_of (grind arith steps 10, grind arith)

abbrev OneOf : ℕ → ℕ → Type 0
OneOf n zero = n ≡ 0
OneOf n (suc k) = OneOf n k ⊎ (n ≡ suc k)

deep : (n : ℕ) → OneOf n 62 → n ≤ 62
deep n h = first_of (omega, grind arith)
",
    );
    let line = "also tried: `grind` stopped at its own limit of depth for a case split";
    assert!(said["deep"].2.contains(line), "{}", said["deep"].2);
    let (_, code, told) = &said["later"];
    assert!(code.starts_with("grind-qf-"), "{code}");
    let line = "also tried: `grind` stopped at its own limit of 10 steps";
    assert!(told.contains(line), "{told}");
    let (_, code, told) = &said["fails"];
    assert_eq!(code, "grind-goal-fails");
    assert!(!told.contains("also tried"), "{told}");
}

/// At a field that is a value `grind` names `grind_qf`, which serves where a hypothesis is wanted at a variable of the goal's; but not if
/// it has made that call itself.
#[test]
fn at_a_value_it_names_the_call_on_facts_alone() {
    let text = |call: &str| {
        format!(
            "abbrev Filled : (ℕ → Option ℕ) → ℕ → (lo hi : ℕ) → Type 0
Filled f k lo hi = (n : ℕ) → lo ≤ n → n < hi → (x : ℕ) × (f n ≡ some x) × x < k

whole : (f : ℕ → Option ℕ) (k a b c : ℕ) → Filled f k a b → Filled f k b c → Filled f k a c
whole f k a b c p q = {call} arith

bound : (f : ℕ → Option ℕ) (k a b c : ℕ) → Filled f k a b → Filled f k b c → Filled f a a c
bound f k a b c p q n lo hi = {call} arith

tried : (f : ℕ → Option ℕ) (k a b c : ℕ) → Filled f k a b → Filled f k b c → Filled f k a c
tried f k a b c p q = first_of ({call} arith, assumption)

brief : (f : ℕ → Option ℕ) (k a b c : ℕ) → Filled f k a b → Filled f k b c → Filled f a a c
brief f k a b c p q = {call} arith steps 100000
"
        )
    };
    let said = report("a-value", &text("grind"));
    let names = ["bound", "brief"].map(|it| said[it].2.contains("try `grind_qf`"));
    assert_eq!(
        ([&*said["whole"].0, &*said["tried"].0], names),
        (["admitted"; 2], [false, true]),
        "{said:?}"
    );
    let facts = report("a-value-facts", &text("grind_qf"));
    assert_eq!(facts["whole"].0, "admitted");
    assert!(
        !facts["bound"].2.contains("try `grind_qf`"),
        "{:?}",
        facts["bound"]
    );
}

/// Texts on which it has panicked, or written a term that the kernel refused. Each is proved, or refused in `grind`'s own words.
#[test]
fn it_ends_in_a_proof_or_in_words_of_its_own() {
    let said = report(
        "odd",
        "abbrev F : ℕ → Type 0
F k = Bool

data E {ℓ} : Type ℓ where
  one : E
  two : E

abbrev choose {ℓ} : Bool → E {ℓ}
choose true = one
choose false = two

data V : ℕ → Type 0 where
  v1 : V 0
  v2 : V 0

some-bool : (n : ℕ) → 0 ≤ sealed n → (m : Bool) × (m ≡ m)
some-bool n h = (true, refl)

abbrev K : ℕ → Bool → Type 0
K n m = sealed n ≤ 4

-- a type that names a variable of another branch
t1 : (a b c : Option Bool) → ((k : ℕ) → ◌≡◌ {A = Option (F k)} a b → ◌≡◌ {A = Option (F k)} b a) × ((a ≡ c) → (c ≡ b) → a ≡ b)
t1 a b c = grind arith

t2 : (a b c : Option Bool) (g : Option Bool → ℕ) → ((k : ℕ) → ◌≡◌ {A = Option (F k)} a b → g a ≤ g b) × ((n : ℕ) → (a ≡ c) → (c ≡ b) → g a ≤ g b)
t2 a b c g = grind arith

-- one name at two levels
t3 : (b c : Bool) → b ≡ c → (choose {0} b ≡ choose {0} c) × (choose {1} b ≡ choose {1} c)
t3 b c h = grind arith

t4 : (f : Type 0 → ℕ) (g : Type 1 → ℕ) (A : Type 0) (B : Type 1) → A ≡ E {0} → B ≡ E {1} → (f A ≤ f (E {0})) × (g B ≤ g (E {1}))
t4 f g A B p q = grind arith

-- two constructors of an indexed family
t5 : (n : ℕ) → ◌≡◌ {A = V 0} v1 v2 → n ≤ n + 1
t5 n h = grind arith

t6 : (n : ℕ) → sealed n ≤ 3 → (m : Bool) × K n m
t6 n h = grind (arith, some-bool)

-- an equation that holds its own side
t7 : (a : ℕ) (xs ys : List ℕ) → xs ≡ a ∷ xs → ys ≡ a ∷ ys → xs ≡ ys
t7 a xs ys p q = grind arith
",
    );
    for name in ["t1", "t2", "t3", "t4", "t5", "t6", "t7"] {
        let (status, code, words) = &said[name];
        assert!(
            status == "admitted" || (code.starts_with("grind-") && code != "grind-goal-fails"),
            "{name}: {words}"
        );
    }
}

/// A lemma that ends in `x ≡ y` is asked where two terms are wanted equal, but not where these have another type than `x`.
#[test]
fn a_lemma_is_not_taken_at_terms_of_another_type() {
    let said = report(
        "other-type",
        "abbrev same : List ℕ → List ℕ → Bool
same [] [] = true
same [] (_ ∷ _) = false
same (_ ∷ _) _ = false

same-sound : (l m : List ℕ) → same l m ≡ true → l ≡ m
same-sound [] [] e = refl
same-sound [] (_ ∷ _) e = absurd (grind arith)
same-sound (_ ∷ _) m e = absurd (grind arith)

k1 : (n : Type 0 → ℕ) → n (ℕ × ℕ) ≤ 3 → n (ℕ × Bool) ≤ 3
k1 n h = grind (arith, same-sound)

k2 : (n : Type 0 → ℕ) → n ℕ ≤ 3 → n Bool ≤ 3
k2 n h = grind (arith, same-sound)

k3 : (n : Path (Type 0) ℕ ℕ → ℕ) (p : Path (Type 0) ℕ ℕ) → n (λ i. ℕ) ≤ 3 → n (λ i. p i) ≤ 3
k3 n p h = grind (arith, same-sound)

abbrev two : Bool → ℕ
two true = 0
two false = 1

k4 : (fe : (f g : ℕ → ℕ) → f 1 ≡ g 1 → f ≡ g) (n : (Bool → ℕ) → ℕ) → n (λ b. suc (two b)) ≤ 3 → n (λ b. suc (suc (two b))) ≤ 3
k4 fe n h = grind (arith, fe)

record One : Type 0 where
  c : ℕ

record Other : Type 0 where
  d : ℕ

k5 : (re : (r s : One) → r.c ≡ s.c → r ≡ s) (n : Other → ℕ) → n (record { d = 1 }) ≤ 3 → n (record { d = 2 }) ≤ 3
k5 re n h = grind (arith, re)

data Vec (A : Type 0) : ℕ → Type 0 where
  vnil : Vec A 0
  vcons : {n : ℕ} → A → Vec A n → Vec A (suc n)

abbrev hd : Vec ℕ 1 → ℕ
hd (vcons a _) = a

k6 : (re : (v w : Vec ℕ 1) → evenb (hd v) ≡ evenb (hd w) → v ≡ w) (n : Vec Bool 1 → ℕ) → n (vcons true vnil) ≤ 3 → n (vcons false vnil) ≤ 3
k6 re n h = grind (arith, re)

k8 : (te : (A B : Type 0) (x : A) (y : B) → A ≡ B) (n : (Type 0 → Type 0) → ℕ) → n List ≤ 3 → n Option ≤ 3
k8 te n h = grind (arith, te)

abbrev hh : (Bool ⊎ ℕ) → ℕ
hh (inl b) = two b
hh (inr m) = m

k9 : (re : (r s : (ℕ ⊎ ℕ) × (Bool ⊎ ℕ)) → hh r.1 ≡ hh s.1 → r ≡ s) (n : ((ℕ ⊎ ℕ) × (ℕ ⊎ ℕ)) → ℕ) → n (inl 1, inl 1) ≤ 3 → n (inl 2, inl 2) ≤ 3
k9 re n e = grind (arith, re)

-- one function at two types joins their classes
k7 : (u : ℕ → ℕ) (v : Bool → Bool) → u ≡ (λ x. x) → v ≡ (λ x. x) → v ≡ (λ b. not b) → u 1 ≡ 2
k7 u v a b c = grind arith
",
    );
    for name in ["k1", "k2", "k3", "k4", "k5", "k6", "k7", "k9"] {
        let (_, code, words) = &said[name];
        assert!(code.starts_with("grind-"), "{name}: {words}");
    }
    // (not at `List` and `Option` themselves, but at what they give for a new variable)
    assert_eq!(said["k8"].0, "admitted", "{}", said["k8"].2);
}

/// An equation between types, or one constructor at two types, may bring terms of two types together. Nothing is computed at the wrong one.
#[test]
fn terms_of_two_types_are_not_taken_for_each_other() {
    let said = report(
        "two-types",
        "record One : Type 0 where
  c : ℕ

abbrev less : ℕ → ℕ
less zero = 0
less (suc n) = n

abbrev hd : List ℕ → ℕ
hd [] = 0
hd (a ∷ _) = less a

data I (A : Type 0) : ℕ → Type 0 where
  i0 : I A 0
  i1 : A → I A 0

abbrev iz : I ℕ 0 → ℕ
iz i0 = 0
iz (i1 a) = less a

shut : Option ℕ → ℕ
shut none = 0
shut (some x) = less x

shut-some : (x : ℕ) → shut (some x) ≡ less x
unfolding shut
shut-some x = refl

q1 : (e : ℕ ≡ Bool) (h : (X : Type 0) → X) → h (List Bool) ≡ true ∷ [] → hd (h (List ℕ)) ≤ 3
q1 e h k = grind arith

q2 : (r : One) (h : (X : Type 0) → X) (e : One ≡ Pt) → r ≡ h One → h Pt ≡ record { x = 1; y = 2 } → 1 ≤ 0
q2 r h e a b = grind arith

q3 : (x : I ℕ 0) (y : I Bool 0) → x ≡ i0 → y ≡ i0 → y ≡ i1 true → iz x ≤ 3
q3 x y a b c = grind arith

q4 : (c : Color) (h : (X : Type 0) → X) (e : Color ≡ List ℕ) → c ≡ h Color → h (List ℕ) ≡ 1 ∷ [] → 1 ≤ 0
q4 c h e a b = grind arith

q5 : (x : ℕ) (y : ℕ → ℕ) (v : I ℕ (y 1)) (h : (X : Type 0) → X) (e : ℕ ≡ (ℕ → ℕ)) → x ≡ h ℕ → y ≡ h (ℕ → ℕ) → 1 ≤ 0
q5 x y v h e a b = grind arith

q6 : (e : ℕ ≡ (ℕ → ℕ)) (h : (X : Type 0) → X) → h (ℕ → ℕ) ≡ (λ x. x) → h ℕ + 1 ≤ 5 → h (Option (ℕ → ℕ)) ≡ some (λ x. x) → shut (h (Option ℕ)) ≤ 3
q6 e h a b c = grind (arith, shut-some)
",
    );
    for name in ["q1", "q2", "q4", "q5", "q6"] {
        let (_, code, words) = &said[name];
        assert!(code.starts_with("grind-"), "{name}: {words}");
    }
    // (its hypotheses on `y` clash)
    assert_eq!(said["q3"].0, "admitted", "{}", said["q3"].2);
}

#[test]
fn grind_qf_decides_from_facts_alone_past_the_counts_of_grind() {
    let said = report(
        "grind_qf",
        "abbrev hd : List ℕ → ℕ
hd [] = 0
hd (x ∷ _) = x

abbrev tl : List ℕ → List ℕ
tl [] = []
tl (_ ∷ l) = l

abbrev pairs : List ℕ → Bool
pairs [] = true
pairs (x ∷ []) = true
pairs (x ∷ y ∷ l) = pairs (y ∷ l)

abbrev Many : (ℕ → ℕ) → ℕ → Type 0
Many f zero = Unit {0}
Many f (suc k) = ((f k ≤ 1) ⊎ (3 ≤ f k)) × Many f k

abbrev nest : ℕ → ℕ → List ℕ
nest zero x = x ∷ []
nest (suc n) x = n ∷ nest n x

a_little : (n : ℕ) → n ≤ n + 1
a_little n = omega arith

both : (f : ℕ → ℕ) (x y : ℕ) → x ≡ y → f y ≤ 3 → f x ≤ 4
both f x y e h = grind_qf arith

deep : (g : List ℕ → ℕ) (x y : ℕ) → x ≤ y → y ≤ x → g (nest 30 x) ≡ g (nest 30 y)
deep g x y p q = grind_qf arith

sums : (f : ℕ → ℕ) → Many f 80 → f 0 ≡ 2 → ⊥
sums f m = grind_qf arith

cases : (l : List ℕ) → 1 ≤ hd (tl (tl l)) → 3 ≤ len l
cases l h = grind_qf arith

peeled : (k : ℕ) → evenb (k + 20) ≡ evenb k
peeled k = grind_qf arith

by_instances : (f : ℕ → ℕ) (c i : ℕ) → ((n : ℕ) → n < c → f n ≤ 3) → i + 1 < c → f i + f (i + 1) ≤ 6
by_instances f c i h p = grind_qf (arith, h i, h (i + 1))

-- instances of `x ≡ y → P y → P x`, `(P → Q) → P → Q` and the first goal above, at types and terms that bind
i1 : (f : ℕ → ℕ) (x y : ℕ) → x ≡ y → ((n : ℕ) → f n ≤ y) → (n : ℕ) → f n ≤ x
i1 f x y e h = grind_qf arith

i2 : (x y : ℕ) → x ≡ y → ((n : ℕ) × (n ≤ y)) → (n : ℕ) × (n ≤ x)
i2 x y e h = grind_qf arith

i3 : (f : ℕ → ℕ) (Q : Type 0) → (((n : ℕ) → f n ≤ 3) → Q) → ((n : ℕ) → f n ≤ 3) → Q
i3 f Q h p = grind_qf arith

i4 : (f : ℕ → ℕ) (P : Type 0) → (P → (n : ℕ) → f n ≤ 3) → P → (n : ℕ) → f n ≤ 3
i4 f P h p = grind_qf arith

i5 : (P Q R : ℕ → Type 0) (x y : ℕ) → x ≡ y → ((P x → Q x) → R x) → (P y → Q y) → R y
i5 P Q R x y e h p = grind_qf arith

i6 : (P : Type 0) → (P → Wr) → P → Wr
i6 P h p = grind_qf arith

i7 : (g : (ℕ → ℕ) → ℕ) (y : ℕ) → 0 ≡ y → g (λ a. g (λ b. g (λ c. pick (evenb y) (a + b + c) 1))) ≡ g (λ a. g (λ b. g (λ c. c + b + a)))
i7 g y e = grind_qf arith

i8 : (f : ℕ → ℕ) (x y : ℕ) (G : Type 0) → x ≤ y → y ≤ x → ((m : ℕ) → f m ≤ x) → (((m : ℕ) → f m ≤ y) → G) → G
i8 f x y G p q h g = grind_qf arith

i9 : (P Q R G : Type 0) → (P → Q → R) → ((Q → R) → G) → P → G
i9 P Q R G a b c = grind_qf arith

i10 : (y : ℕ) (G P : Type 0) → 0 ≡ y → (P → (m : ℕ) × (m ≤ 0)) → P → (((m : ℕ) × (m ≤ y)) → G) → G
i10 y G P e h p g = grind_qf arith

i11 : (x y : ℕ) → suc x ≤ y → y ≤ suc x → evenb (suc x) ≡ evenb y
i11 x y p q = grind_qf arith

i12 : (j : (ℕ → ℕ) → ℕ) (k : (ℕ → ℕ) → ℕ → ℕ) (x : ℕ) → j (λ b. k (λ a. a + x) b + 0) ≡ j (λ b. k (λ a. x + a) b)
i12 j k x = grind_qf arith

abbrev dbl : ℕ → ℕ
dbl zero = 0
dbl (suc n) = suc (suc (dbl n))

abbrev First : Type 0 → (B : Type 0) → B → Type 0
First A B b = A

away : (P Q : Type 0) → ((p : P) → First Q P p) → P → Q
away P Q h p = grind_qf arith

eta : (f : Below → ℕ) (a : Below) → f a ≤ 3 → f (record { n = a.n; bound = a.bound; holds = a.holds }) ≤ 3
eta f a h = grind_qf arith

cyclic : (x : ℕ) (b : Bool) (G : Type 0) → x ≡ suc (dbl x) → (b ≡ true → G) → (b ≡ false → G) → G
cyclic x b G e p q = grind_qf arith

twice : (k : ℕ) → dbl (dbl (k + 3)) ≡ dbl (dbl k) + 12
twice k = grind_qf arith

after : (f g : ℕ → ℕ) (G : Type 0) → (((n : ℕ) → g n ≤ 2) → (n : ℕ) → f n ≤ 1) → (((n : ℕ) → f n ≤ 2) → G) → ((n : ℕ) → g n ≤ 1) → G
after f g G p q r = grind_qf arith

idle : (f : ℕ → ℕ) (b : Bool) → ((a c : ℕ) → f a ≡ f c → a ≡ c) → (x0 x1 x2 x3 x4 x5 x6 x7 x8 x9 : ℕ) → pick b x0 x1 ≤ x0 + x1 + x9
idle f b h = grind_qf arith

turned : (R : ℕ → ℕ → Type 0) → ((a b : ℕ) → R a b) → (y x : ℕ) → R x y
turned R h = grind_qf arith

ring : (l : List ℕ) → l ≡ 1 ∷ l → get l 40 ≡ 1
ring l e = grind_qf arith

record Above (h : ℕ → ℕ) : Type 0 where
  tower : Tower h 30
  ok : h 1 ≡ 0

shared : (h : ℕ → ℕ) → Above h → h 1 ≤ 0
shared h r = grind_qf arith

tower : (h : ℕ → ℕ) → Tower h 30 → (b : Bool) → pick b (h 0) 1 ≤ 1
tower h t b = grind_qf arith steps 100000

wide : (h : ℕ → ℕ) (G : Type 0) → Tower h 30 → G
wide h G t = grind_qf arith steps 100000

half : (f g : ℕ → ℕ) (G : Type 0) → ((n : ℕ) → f n ≤ 1) → ((f 0 ≤ 1 → (n : ℕ) → f n ≤ 2) → ((n : ℕ) → g n ≤ 2) → G) → G
half f g G p q = grind_qf arith

settled : (x y : ℕ) (G H : Type 0) → x ≤ y → ((x ≤ y → H → H) → G) → G
settled x y G H = grind_qf arith steps 20000

itself : (l : List ℕ) (x : ℕ) (G : Type 0) → ((l ≡ x ∷ l → l ≡ x ∷ l) → G) → G
itself l x G = grind_qf arith steps 20000

chase : (l m : List ℕ) → l ≡ 1 ∷ l → (m ≡ l) ⊎ (m ≡ l → ⊥)
chase l m = grind_qf arith

second : (b : Bool) (G H : Type 0) → (G → H) ⊎ (b ≡ true → b ≡ true)
second = grind_qf arith

trivial : (x y : ℕ) → (x ≤ y → Unit {0}) ⊎ ⊥
trivial = grind_qf arith

valued : (Q G : Type 0) → ℕ ⊎ Q → (ℕ → G) → (Q → G) → Pt → G × (Pt ⊎ Q)
valued Q G = grind_qf arith

inside : (A B C D G : Type 0) → (((A → B) → C) → G) → ((D → D → D → D) → C) → G
inside A B C D G = grind_qf arith

product : (a b c d e f g h i : ℕ) → (a + b + c + d + e + f + g + h + i) * (a + b + c + d + e + f + g + h + 1) ≡ (h + g + f + e + d + c + b + a + 1) * (i + h + g + f + e + d + c + b + a)
product a b c d e f g h i = grind_qf arith

sided : (f : ℕ ⊎ ℕ → ℕ) (s : ℕ ⊎ ℕ) (x : ℕ) → s ≡ inr x → 3 ≤ x → x ≤ 2
sided f s x e h = grind_qf arith

abbrev power : ℕ → ℕ → ℕ
power x zero = x
power x (suc n) = x * power x n

unopened : (a b c : ℕ) → c ≡ power (a + b) 20 → c ≤ power (a + b) 20
unopened a b c e = grind_qf arith steps 100000

proofs : (x y : ℕ) (p q : x ≤ y) → p ≡ q
proofs x y p q = grind_qf arith

types : ℕ ≡ Bool → ⊥
types e = grind_qf arith

too_far : (k : ℕ) → evenb (k + 1002) ≡ evenb k
too_far k = grind_qf arith

general : (f : ℕ → ℕ) → ((n : ℕ) → f n ≤ 3) → f 0 ≤ 3
general f h = grind_qf arith

unrolls : (l : List ℕ) → 1 ≤ hd l → pairs l ≡ true
unrolls l h = grind_qf arith

fails : (x y : ℕ) → x ≤ y → y ≤ x
fails x y h = grind_qf arith

lemma : (x : ℕ) → x ≤ x + 1
lemma x = grind_qf (arith, a_little)

short : (f : ℕ → ℕ) → Many f 80 → f 0 ≡ 2 → ⊥
short f m = grind_qf arith steps 500
",
    );
    for name in [
        "both",
        "deep",
        "sums",
        "cases",
        "peeled",
        "by_instances",
        "i1",
        "i2",
        "i3",
        "i4",
        "i5",
        "i6",
        "i7",
        "i8",
        "i9",
        "i10",
        "i11",
        "i12",
        "away",
        "eta",
        "cyclic",
        "twice",
        "after",
        "idle",
        "ring",
        "unopened",
        "too_far",
        "valued",
        "inside",
        "product",
        "second",
        "trivial",
        "itself",
        "settled",
        "shared",
        "tower",
    ] {
        let (status, _, words) = &said[name];
        assert_eq!(status, "admitted", "{name}: {words}");
    }
    for (name, code) in [
        ("general", "grind-qf-beyond-the-fragment"),
        ("proofs", "grind-qf-beyond-the-fragment"),
        ("types", "grind-qf-beyond-the-fragment"),
        ("unrolls", "grind-qf-not-from-the-facts"),
        ("turned", "grind-qf-beyond-the-fragment"),
        ("half", "grind-qf-beyond-the-fragment"),
        ("fails", "grind-goal-fails"),
        ("sided", "grind-goal-fails"),
        ("lemma", "grind-qf-lemma-in-the-list"),
        ("short", "grind-count-met"),
        ("wide", "grind-qf-not-from-the-facts"),
        ("chase", "grind-qf-not-from-the-facts"),
    ] {
        let (_, its, words) = &said[name];
        assert_eq!(its, code, "{name}: {words}");
        assert!(words.contains("`grind_qf`"), "{name}: {words}");
    }
}

#[test]
fn a_probe_of_grind_offers_the_call_of_grind_qf() {
    let text = "bound : (f : ℕ → ℕ) (c : ℕ) → ((n : ℕ) → n < c → f n ≤ 3) → (i : ℕ) → i + 1 < c → f i + f (i + 1) ≤ 6
bound f c h = {! grind arith !}

facts : (f : ℕ → ℕ) (x y : ℕ) → x ≡ y → f y ≤ 3 → f x ≤ 4
facts f x y e h = {! grind !}

value : (n : ℕ) → (m : ℕ) × (n < m)
value n = {! grind arith !}

hidden : (f : ℕ → ℕ) (grind_qf y : ℕ) → grind_qf ≡ y → f y ≤ 3 → f grind_qf ≤ 4
hidden f grind_qf y e h = {! grind arith !}

unbound : {n : ℕ} (f : ℕ → ℕ) → ((m : ℕ) → f m ≤ 3) → f n ≤ 3
unbound f h = {! grind arith !}

helper : (x : ℕ) → sealed x ≤ x + 1
helper x = {! grind go !}
  where
    go : (k : ℕ) → sealed k ≤ k
    go k = unfold sealed in omega arith

two : (x y : ℕ) → sealed x + size (y ∷ []) ≤ x + 1
two x y = {! grind (arith, one, other) !}
  where
    one : (k : ℕ) → sealed k ≤ k
    one k = unfold sealed in omega arith
    other : (k : ℕ) → size (k ∷ []) ≤ 1
    other k = unfold size in omega arith

before : (f : ℕ → ℕ) (k : ℕ) → ((j : ℕ) → 0 < j → (n : ℕ) → f n ≤ j) → 0 < k → (x : ℕ) → f x ≤ k
before f k h p x = {! grind arith !}

behind : (x : ℕ) → sealed x ≤ x + 1
behind x = {! grind (arith, go) !}
  where
    go : (j : ℕ) → 0 < j → (k : ℕ) → sealed k ≤ k + j
    go j p k = unfold sealed in omega arith

made : (f : ℕ → ℕ) → ((n : ℕ) → f n ≤ 3) → (x : ℕ) → ℕ
made f h x = let p : f (unfold sealed in sealed x) ≤ 3 = {! grind arith !} in 0

bound-by-let : (x : ℕ) → sealed x ≤ x + 1
bound-by-let x = let go : (j : ℕ) → 0 < j → (k : ℕ) → sealed k ≤ k + j = λ j p k. unfold sealed in omega arith in {! grind (arith, go) !}

implicit : (m : ℕ) {n : ℕ} → n ≤ n + m
implicit = {! grind arith !}

at-last : (g : ℕ → ℕ) (c : Bool) (a : ℕ) → ((n : ℕ) → g (elim c [ true ↦ n + 1 | false ↦ n + 2 ]) ≤ 3)
    → g (elim c [ true ↦ a + 5 + 1 | false ↦ a + 5 + 2 ]) ≤ 3
at-last g c a h = {! grind arith !}

covers : (f : Color → ℕ) → ((c : Color) → f c ≤ 3) → (c : Color) → f c ≤ 4
covers f h red = omega (arith, h red)
covers f h c = {! grind arith !}

abbrev past : List ℕ → ℕ → ℕ
past [] k = k
past (_ ∷ l) k = suc (past l k)

recurs : (xs : List ℕ) (k : ℕ) → past xs k ≡ len xs + k
recurs [] k = omega arith
recurs (x ∷ xs) k = {! grind (arith, recurs xs) !}

blank : (xs : List ℕ) (k : ℕ) → past xs k ≡ len xs + k
blank [] k = omega arith
blank (x ∷ xs) k = {! grind (arith, blank xs _) !}

abbrev iter : (ℕ → ℕ) → ℕ → ℕ → ℕ
iter f zero x = x
iter f (suc n) x = f (iter f n x)

abbrev ack : ℕ → ℕ → ℕ
ack zero = λ n. suc n
ack (suc m) = λ n. iter (ack m) (suc n) 1

grows : (n x : ℕ) → x ≤ iter suc n x
grows zero x = omega arith
grows (suc n) x = omega (arith, grows n x)

-- without the instance, which names `x`, `grind_qf` comes to compute `ack 7 7`
runs : {x : ℕ} (y : ℕ) → y ≤ 7 → 7 ≤ y → x ≤ iter suc (ack y y) x
runs y p q = {! grind (arith, grows) !}

record C (A : Type 0) : Type 0 where
  tag : ℕ

abbrev tag_of : (A : Type 0) ⦃c : C A⦄ → ℕ
tag_of A ⦃c⦄ = c.tag

mod _ (g : ℕ → ℕ) (small : (n : ℕ) → g n ≤ 3) where
  G : (A : Type 0) ⦃c : C A⦄ → ℕ
  G A = g (tag_of A)

  lemma : (A : Type 0) ⦃c : C A⦄ → G A ≤ 3
  unfolding G
  lemma A = small (tag_of A)

  unnamed : (A : Type 0) ⦃c : C A⦄ → G A ≤ 4
  unnamed A = {! grind (arith, lemma) !}

  named : (A : Type 0) ⦃c : C A⦄ → G A ≤ 4
  named A ⦃c⦄ = {! grind (arith, lemma) !}

plain : (f : ℕ → ℕ) → ((n : ℕ) → f n ≤ 3) → f 0 ≤ 3
plain f h = grind arith

long : (H : (ℕ → ℕ) → ℕ) (b : ℕ) → ((a : ℕ) → H (λ x. elim x [ zero ↦ a | suc m ↦ m ]) ≡ a) → H (λ x. elim x [ zero ↦ b | suc m ↦ m ]) ≡ b
long H b h = {! grind !}

coerced : (B : Type 0) (e : B ≡ (ℕ → ℕ)) (u : B) (a b : ℕ) → ((n : ℕ) → coe 0 1 (i. e i) u n ≡ n) → a ≡ b → coe 0 1 (i. e i) u a ≡ b
coerced B e u a b h p = {! grind !}
";
    let out = run("probed", &[("Lib.antt", &format!("{HEAD}{text}"))]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let notes = |name: &str| {
        let all = doc["declarations"].as_array().expect("declarations");
        let its = all.iter().find(|d| d["name"] == name).expect("it is there");
        its["notes"].to_string()
    };
    for (name, says) in [
        (
            "bound",
            "`λ i. grind_qf (h i, h (i + 1))` in place of this call",
        ),
        ("facts", "`grind_qf` in place of this call"),
        ("long", "`grind_qf (h b)` in place of this call"),
        ("coerced", "`grind_qf (h a)` in place of this call"),
        (
            "value",
            "it does not prove the goal from what can be written here",
        ),
        ("at-last", "antt has not tried one, because"),
        ("hidden", "`Prim.grind_qf` in place of this call"),
        ("unbound", "not shown: 1"),
        ("unnamed", "not shown: 1"),
        ("named", "`grind_qf (lemma A ⦃c = c⦄)` in place"),
        ("helper", "`grind_qf (go, go x)` in place"),
        ("two", "`grind_qf (one, other, "),
        ("two", "other y"),
        ("before", "`grind_qf (let x' : 0 < "),
        ("behind", " = λ h. go 1 h x in "),
        ("made", "no call of `grind_qf` to offer"),
        ("bound-by-let", " = λ h. go 1 h x in "),
        ("implicit", "`grind_qf` in place"),
        ("covers", "each note on it holds for one case"),
        ("recurs", "recurs xs k)` in place of this call"),
        ("blank", ". blank xs "),
        ("runs", "it stops at a limit"),
    ] {
        assert!(notes(name).contains(says), "{name}: {}", notes(name));
    }
    assert!(!notes("plain").contains("grind_qf"), "{}", notes("plain"));
}

/// The run without what no text can write keeps the entries that the list writes, and has a share of steps.
#[test]
fn a_probe_does_not_search_long_without_what_the_proof_used() {
    let text = "abbrev half : ℕ → ℕ
half zero = 0
half (suc zero) = 0
half (suc (suc n)) = suc (half n)

abbrev idle : ℕ → ℕ → ℕ
idle k zero = k
idle k (suc n) = idle k n

idle-is : (k n : ℕ) → idle k n ≡ k
idle-is k zero = refl
idle-is k (suc n) = idle-is k n

listed : (n : ℕ) → half n ≡ n / 2
listed zero = grind
listed (suc zero) = grind
listed (suc (suc n)) = {! grind (listed n) !}

applied : (n : ℕ) (g : ℕ → ℕ) (m : ℕ) → g m ≡ 0 → half n ≡ n / 2
applied zero g m e = grind
applied (suc zero) g m e = grind
applied (suc (suc n)) g m e = {! grind (applied n g) !}

unnamed : {n : ℕ} → ((m : ℕ) → half m ≡ m / 2) → suc (half n) ≡ suc (suc n) / 2
unnamed h = {! grind !}

beside : (n : ℕ) {x : ℕ} (y : ℕ) → y ≤ 5 → 5 ≤ y → (half n ≡ n / 2) × (idle x y ≡ x)
beside zero y p q = grind idle-is
beside (suc zero) y p q = grind idle-is
beside (suc (suc n)) y p q = {! grind (idle-is, beside n {x = 0} y p q) !}

computed : {x : ℕ} (y : ℕ) → y ≤ 30000 → 30000 ≤ y → idle x y ≡ x
computed y p q = {! grind idle-is !}

dear : {x : ℕ} (y : ℕ) → y ≤ 1000000 → 1000000 ≤ y → idle x y ≡ x
dear y p q = {! grind idle-is !}
";
    let out = run("probed-short", &[("Lib.antt", &format!("{HEAD}{text}"))]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    for (name, most, says) in [
        ("listed", 20_000, "`grind_qf (listed n)` in place"),
        ("applied", 200_000, "(applied n g, applied n g m)` in place"),
        ("unnamed", 200_000, "it does not prove the goal"),
        ("beside", 30_000, "`grind_qf (beside n "),
        ("computed", 200_000, "`grind_qf` in place"),
        ("dear", 200_000, "it stops at a limit"),
    ] {
        let all = doc["declarations"].as_array().expect("declarations");
        let its = all.iter().find(|d| d["name"] == name).expect("it is there");
        let (notes, steps) = (its["notes"].to_string(), &its["steps"]["elaboration"]);
        assert!(notes.contains(says), "{name}: {notes}");
        assert!(steps.as_u64().expect("steps") < most, "{name}: {steps}");
    }
}

#[test]
fn generic_goals_are_proved_from_what_is_at_hand() {
    let said = report(
        "generic",
        "record Ref (F : Type 0) : Type 0 where
  now : F

record Gh (S O : Type 0) : Type 1 where
  requires : S → Type 0
  ensures : S → O → Type 0

abbrev ready : {F A : Type 0} → Gh (Ref F × A) F → F → List A → Type 0
ready g f [] = Unit {0}
ready {F} g f (a ∷ xs) = (s : Ref F) → s.now ≡ f → g.requires (s, a) × ((o : F) → g.ensures (s, a) o → ready g o xs)

record Always {F A : Type 0} (g : Gh (Ref F × A) F) (f : F) : Type 0 where
  at : (xs : List A) → ready g f xs

asks : {F A : Type 0} (g : Gh (Ref F × A) F) (a : Ref F × A) → Always g a.0.now → g.requires a
asks g a h = (h.at (a.1 ∷ []) a.0 refl).0

-- laws that bring new terms without end
record World : Type 1 where
  P : Type 0
  up : P → P
  both : P → P → P
  ent : P → P → Type 0
  size : ℕ → ℕ
  some-size : (n : ℕ) → 1 ≤ size n
  next : (x y : P) → ent x y → ent (up x) (up y)
  twice : (x : P) → ent (up (up x)) (up x)
  more : (x : P) → ent x (up x)
  pair : (x y z : P) → ent x y → ent y z → ent (both x y) (both (up y) z)
  p : P
  q : P
  first : ent p (up q)
  second : ent (up q) (both p q)

record Called (D : List ℕ → Type 0) : Type 0 where
  result : ℕ
  ensures : (xs : List ℕ) × D xs × (result ≡ len xs)

abbrev Many : (ℕ → ℕ) → ℕ → Type 0
Many f zero = Unit {0}
Many f (suc k) = ((f k ≤ 1) ⊎ (3 ≤ f k)) × Many f k

scaled : (i n k : ℕ) → i < n → n * k < 100 → i * k < 100
scaled i n k p q = omega (arith, native.Nat.mul-le-mul_right k (native.Nat.le_of_lt p))

-- a lemma's type variables, inside a pair's type that is written elsewhere
g1 : (F : Type 0) (g : Gh (Ref F × (ℕ × Bool)) F) (f : F) → Always g f → g.requires (record { now = f }, (1, true))
g1 F g f h = grind (arith, asks)

-- beside a record above the goal's universe
g2 : (w : World) (D : List ℕ → Type 0) (c : Called D) (r : ℕ) → r ≡ c.result → (xs : List ℕ) × (r ≡ len xs) × D xs
g2 w D c r e = grind arith

-- by a law of that record, at a term that is not joined to the goal
g3 : (w : World) (b c : ℕ) → w.size b ≤ c → c ≤ 1 → c ≡ 1
g3 w b c h k = grind arith

-- a number that a premise bounds, and another premise's call shows
g4 : (i n k : ℕ) → i < n → n * k < 100 → i * k < 100
g4 i n k p q = grind (arith, scaled)

-- a value in sight, beside many sums
g5 : (D : List ℕ → Type 0) (c : Called D) (f : ℕ → ℕ) → Many f 70 → (xs : List ℕ) × (c.result ≡ len xs) × D xs
g5 D c f m = grind arith

-- a value that is one of a few constants
g6 : (Q : Bool → Type 0) → (Q true → ⊥) ⊎ Q true → Q false → (b : Bool) × Q (not b)
g6 Q h k = grind arith

abbrev When : Bool → Type 0 → Type 0
When true A = A
When false _ = ⊥

-- a value of a type that is a variable
g7 : (A : Type 0) (Q : A → Type 0) (n : ℕ) → (x : A) × Q x × (n ≤ 2) → (x : A) × (n ≤ 3) × Q x
g7 A Q n c = grind arith

-- a value at which the rest computes, once it is written as the constructor that it is known to be
g8 : (b : Bool) (Q : Bool → Type 0) (D : List ℕ → Type 0) (c : Called D) → b ≡ true → Q b → (x : Bool) × Q x × When x ((xs : List ℕ) × D xs × (c.result ≡ len xs))
g8 b Q D c e q = grind arith
",
    );
    for name in ["g1", "g2", "g3", "g4", "g5", "g6", "g7", "g8"] {
        let (status, _, words) = &said[name];
        assert_eq!(status, "admitted", "{name}: {words}");
    }
}

#[test]
fn a_pair_that_asks_for_a_value_is_a_premise_like_another() {
    proves(
        "pairs",
        "arith",
        &[
            "(P : ℕ → Type 0) (n : ℕ) → ((c : ℕ) × P c → n < 5) → (c : ℕ) × P c → n < 6",
            "(P : ℕ → Type 0) (n : ℕ) → ((c : ℕ) × P c → ⊥) → P 3 → n < 6",
            "(P : ℕ → Type 0) (n : ℕ) → P n → ((c : ℕ) × P c) ⊎ (n < 3)",
            "(P : ℕ → Type 0) (Q R : Type 0) → ((c : ℕ) × P c → Q) → (((c : ℕ) × P c → Q) → R) → R",
            "(Q R : Type 0) → (Below → Q) → ((Below → Q) → R) → R",
            // (two instances ask for the same pair)
            "(P : ℕ → Type 0) (f : ℕ → ℕ) → ((i : ℕ) → (c : ℕ) × P c → f i < 9 → f (i + 1) < 5) → (i : ℕ) → (c : ℕ) × P c → f i < 3 → f (i + 1) < 6",
        ],
    );
}

#[test]
fn functions_are_compared_at_a_variable() {
    proves(
        "functions",
        "arith",
        &[
            "(f g : ℕ → ℕ → ℕ → ℕ) → ((x y z : ℕ) → f x y z ≡ g x y z) → f ≡ g",
            "(T : ℕ → Type 0) (f g : (n : ℕ) → T n) → ((n : ℕ) → f n ≡ g n) → f ≡ g",
            "(K : (ℕ → ℕ → ℕ) → ℕ → ℕ) (m : ℕ → ℕ → ℕ) (a b c : ℕ) → a ≡ b → K (λ x y. m x y) a ≡ c → K m b ≡ c",
            "(K : (ℕ → ℕ) → ℕ) (f : ℕ → ℕ) (a c : ℕ) → a ≡ f c → K (λ x. x + a) ≡ K (λ x. pick true (x + f c) a)",
            "(P : (ℕ → ℕ) → Type 0) (a : ℕ) → P (λ x. x + a) → P (λ x. a + x)",
            "(f : ℕ → ℕ) (l : List ℕ) → each (λ x. f x + 1) l ≡ each (λ x. 1 + f x) l",
            "(f g : ℕ → ℕ) → ((x : ℕ) → f x ≡ g x) → some f ≡ some g",
        ],
    );
    let untrue = [
        "(f g : ℕ → ℕ) (K : (ℕ → ℕ) → ℕ) → f 0 ≡ g 0 → K f ≡ K g",
        "(K : (ℕ → ℕ) → ℕ) → K (λ x. x) ≡ K (λ x. x + 1)",
    ];
    for (goal, (_, code, words)) in each("functions-apart", "arith", &untrue) {
        assert_eq!(code, "grind-not-looked-into", "{goal}: {words}");
    }
}

#[test]
fn what_a_calls_result_holds_is_taken_beside_an_equation() {
    let text = "record Holder : Type 0 where
  it : Below

out : ℕ → Holder
out k = record { it = record { n = 0; bound = 1; holds = omega arith } }

same : (k : ℕ) → out k ≡ out k
same k = refl

t : (k : ℕ) → (out k).it.n < (out k).it.bound
t k = grind (arith, same)
";
    let said = report("result-beside", text);
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

#[test]
fn a_value_is_read_off_what_an_equation_joins() {
    proves(
        "read-off",
        "arith",
        &[
            "(w : Option (List ℕ)) (b a : List ℕ) → w ≡ some a → (e : List ℕ) × (w ≡ some e)",
            "(l : List ℕ) × (len l ≡ 0)",
            "(w v b : List ℕ) (k j : ℕ) → w ≡ v → v ≡ k ∷ b → (e : List ℕ) × (n : ℕ) × (w ≡ n ∷ e)",
        ],
    );
}

/// The arguments of an `abbrev` for a record type, and earlier fields around a nested record, tell a value; text under its binder does not.
#[test]
fn what_a_record_type_holds_tells_a_value() {
    let said = report(
        "type-holds",
        "abbrev Dvd : ℕ → ℕ → Type 0
Dvd a b = (k : ℕ) × (b ≡ a * k)

abbrev Im : (ℕ → ℕ) → ℕ → Type 0
Im f y = (x : ℕ) × (f x ≡ y)

product : (a b : ℕ) → Dvd a (a * b)
product = grind arith

is_b : (a b : ℕ) → (product a b).0 ≡ b
unfolding product
is_b a b = refl

call : (f : ℕ → ℕ) (a : ℕ) → (a ≤ a) × Im f (f a)
call = grind arith

premise : (f : ℕ → ℕ) (a : ℕ) (S : Type 0) → (Im f (f a) → S) → S
premise = grind arith

nested : (f : ℕ → ℕ) (a : ℕ) → (y : ℕ) × ((y ≡ f a) × ((x : ℕ) × (f x ≡ y)))
nested = grind arith

chain : (a b c : ℕ) → Dvd a b → Dvd b c → (Dvd a c → a ≡ c) → a ≡ c
chain = grind arith

abbrev Pre : List ℕ → List ℕ → Type 0
Pre l m = (k : List ℕ) × (m ≡ l ++ k)

prefix : (a : ℕ) (l m : List ℕ) → Pre (a ∷ l) (a ∷ (l ++ m))
prefix = grind arith

prefix_alone : (a : ℕ) (l m : List ℕ) → Pre (a ∷ l) (a ∷ (l ++ m))
prefix_alone = grind_qf arith

record Times (a b : ℕ) : Type 0 where
  k : ℕ
  is : b ≡ a * k

turned : (a b : ℕ) → Times a (b * a)
turned = grind arith

record Found : Type 0 where
  it : Option (ℕ × ℕ) × ℕ
  s : ℕ
  y : ℕ
  is : it ≡ (some (s, y), 0)

abbrev forced : (c : Found) → (x : ℕ) × (c.it.0 ≡ some (c.s, x))
forced c = search arith

flat : (f : ℕ → ℕ) (a : ℕ) → (x : ℕ) × (f x ≡ f a)
flat = grind arith

facts_alone : (f : ℕ → ℕ) (a : ℕ) → Im f (f a)
facts_alone = grind_qf arith
",
    );
    let proved = ["product", "is_b", "call", "premise", "nested", "chain"];
    for name in proved
        .into_iter()
        .chain(["prefix", "prefix_alone", "turned", "forced"])
    {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    for name in ["flat", "facts_alone"] {
        assert_eq!(said[name].1, "grind-outside-the-fragment", "{name}");
    }
}

#[test]
fn late_numbers_are_tried_in_the_order_met() {
    let pins = [
        ("(k : ℕ) × (k < 3) × (0 < k)", ".0", 1),
        ("(k : ℕ) × (k ≤ 5) × (3 ≤ k)", ".0", 5),
        ("(k : ℕ) × (j : ℕ) × (k ≤ 5) × (j ≤ k)", ".0", 5),
        ("(1 ≤ 3) × (k : ℕ) × (j : ℕ) × (k ≤ 5) × (j ≤ k)", ".1", 0),
    ];
    let each = |(i, (goal, field, is))| {
        format!(
            "abbrev t{i} : {goal}\nt{i} = grind arith\n\npin{i} : t{i}{field} ≡ {is}\npin{i} = refl\n\n"
        )
    };
    let text: String = pins.into_iter().enumerate().map(each).collect();
    let said = report("order-met", &text);
    for i in 0..pins.len() {
        let it = &said[&format!("pin{i}")];
        assert_eq!(it.0, "admitted", "{i}: {}", it.2);
    }
}

#[test]
fn long_values_are_compared_to_their_ends() {
    let list = |x: &str, n: usize| format!("{}[]", format!("{x} ∷ ").repeat(n));
    let (a, b) = (list("a", 25), list("b", 25));
    let goals = [
        format!("(a b : ℕ) (l : List ℕ) → a ≤ b → b ≤ a → l ≡ {a} → l ≡ {b}"),
        format!("(a b : ℕ) (f : List ℕ → ℕ) → a ≤ b → b ≤ a → f ({a}) ≤ 3 → f ({b}) ≤ 3"),
        format!("(a b : ℕ) (P : List ℕ → Type 0) → a ≡ b → P ({a}) → P ({b})"),
        // (the end of the list is also the value of `flags`, at another type)
        format!(
            "(a : ℕ) (l m : List ℕ) (b : List Bool) (f : List ℕ → ℕ) → l ≡ {0} → b ≡ flags → m ≡ l → f ({0}) ≤ 3 → f m ≤ 3 + len b",
            list("a", 11)
        ),
    ];
    let mut goals: Vec<&str> = goals.iter().map(|g| &**g).collect();
    let two_types = format!(
        "(a : List ℕ) (l k : List (List ℕ)) (o : List (List Bool)) → l ≡ {0}[] ∷ [] → o ≡ flags ∷ [] → l ≡ {0}[] ∷ k → k ≡ []",
        "a ∷ ".repeat(11)
    );
    goals.push(&two_types);
    let far = "(e : ℕ) (x : Bool ⊎ Far) (y : ℕ ⊎ Far) (f : ℕ ⊎ Far → ℕ) → x ≡ far e → y ≡ inr (some (some (some (some (some e))))) → f y ≡ f (inr (some (some (some (some (some e))))))";
    let closed = far.replace("far e", "far 0").replace("some e", "some 0");
    let by_a_law = "(x : Bool ⊎ Far) (f : ℕ ⊎ Far → ℕ) → x ≡ far 0 → ((a : ℕ ⊎ Far) → f a ≡ 0) → f (inr (some (some (some (some (some 0)))))) ≡ 0";
    goals.extend([far, &closed, by_a_law]);
    proves("long", "arith", &goals);
}

#[test]
fn many_terms_get_their_instances_and_a_key_waits_for_its_equation() {
    let laws = (1..=4).map(|k| format!("((i : ℕ) → f i ≤ i + {k}00) → "));
    let sum: Vec<String> = (0..90).map(|i| format!("f {i}")).collect();
    let goal = format!(
        "(f : ℕ → ℕ) → ((i : ℕ) → f i ≤ 1) → {}{} ≤ 90",
        laws.collect::<String>(),
        sum.join(" + ")
    );
    let law = "(g : ℕ → ℕ → ℕ) (a b : ℕ) → ((i x d : ℕ) → x ≡ g i x → x ≡ g i d)";
    let by_numbers = format!("{law} → b ≤ g a b → g a b ≤ b → g a 0 ≡ b");
    let after_a_split = format!("{law} → (t : Bool) → g a b ≡ pick t b b → g a 0 ≡ b");
    proves("many", "arith", &[&goal, &by_numbers, &after_a_split]);
}

#[test]
fn a_comparison_of_functions_that_was_passed_over_is_made_in_the_last_steps() {
    let chain = |i: usize| {
        let tests = (0..10).rev().map(|j| format!("(p {} x)", (j + i) % 10));
        tests.reduce(|rest, test| format!("(xor {test} {rest})"))
    };
    let dear = (0..3).map(|i| format!("G (λ x. {}) ≡ {i} → ", chain(i).expect("ten tests")));
    let text = format!(
        "abbrev xor : Bool → Bool → Bool
xor true b = not b
xor false b = b

late : (F : (ℕ → ℕ) → ℕ) (G : (ℕ → Bool) → ℕ) (p : ℕ → ℕ → Bool) (a : ℕ) → {}F (λ x. x + a) ≡ 0 → F (λ x. a + x) ≡ 1 → ⊥
late = grind arith
",
        dear.collect::<String>()
    );
    let said = report("late-comparison", &text);
    assert_eq!(said["late"].0, "admitted", "{}", said["late"].2);
}

/// The way from `p.1` to `c.val` passes two records, so only the lemma among the hypotheses carries the fact over.
#[test]
fn a_fact_is_carried_between_two_dependent_records() {
    let said = report(
        "carried",
        "abbrev Table : Type 1
Table = ℕ → (S : Type 0) × (S → ℕ → Type 0)

abbrev Held : Table → Type 0
Held E = (k : ℕ) × (E k).0

record Bx (E : Table) : Type 0 where
  vt : ℕ
  val : (E vt).0

t : (E : Table) → ((i : ℕ) (x : (E i).0) (j : ℕ) (y : (E j).0) (a : ℕ) → ◌≡◌ {A = Held E} (i, x) (j, y) → (E j).1 y a → (E i).1 x a) → (b c : Bx E) (p : Held E) → b ≡ c → ◌≡◌ {A = Held E} (p.0, p.1) (b.vt, b.val) → (E c.vt).1 c.val 9 → (E p.0).1 p.1 9
t = grind arith

u : (E : Table) → ((i : ℕ) (x : (E i).0) (j : ℕ) (y : (E j).0) (a : ℕ) → ◌≡◌ {A = Held E} (i, x) (j, y) → (E j).1 y a → (E i).1 x a) → (b c : Bx E) (p : Held E) → b ≡ c → ◌≡◌ {A = Held E} (p.0, p.1) (b.vt, b.val) → (E c.vt).1 c.val 9 → (E p.0).1 p.1 9
u E h b c p = grind_qf (arith, h p.0 p.1 c.vt c.val 9)

v : (E : Table) (b c : Bx E) (p : Held E) → ◌≡◌ {A = Held E} (c.vt, c.val) (p.0, p.1) → c ≡ b → ◌≡◌ {A = Held E} (b.vt, b.val) (p.0, p.1)
v = grind_qf arith
",
    );
    for name in ["t", "u", "v"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn fields_move_with_their_record() {
    let over = "(T : ℕ → Type 0) (f : (k : ℕ) → T k → ℕ) (i j m : ℕ) (v : T i) (w : T j) (u : T m)";
    let (pair, same) = ("(k : ℕ) × T k", "◌≡◌ {A = (k : ℕ) × T k}");
    let goals = [
        format!("{over} (p : {pair}) → p.0 ≡ j → p ≡ (j, w) → f p.0 p.1 ≡ f j w"),
        format!("{over} (p : {pair}) → p ≡ (i, v) → p ≡ (j, w) → f p.0 p.1 ≡ f j w"),
        format!("{over} → {same} (i, v) (j, w) → i ≡ j"),
        format!("{over} → i ≡ j → {same} (i, v) (j, w) → f i v ≡ f j w"),
        format!("{over} → {same} (i, v) (j, w) → {same} (j, w) (m, u) → f i v ≡ f m u"),
        format!(
            "{over} (r : (g : ℕ → ℕ) × ((x : ℕ) → T (g x))) (h : (x : ℕ) → T (sealed x)) → r.0 i ≡ sealed i → r ≡ (λ x. sealed x, h) → f (r.0 i) (r.1 i) ≡ f (sealed i) (h i)"
        ),
    ];
    let text = |(i, goal): (usize, &String)| {
        format!("g{i} : {goal}\ng{i} = grind arith\n\nh{i} : {goal}\nh{i} = grind_qf arith\n\n")
    };
    let said = report(
        "fields-move",
        &goals.iter().enumerate().map(text).collect::<String>(),
    );
    for name in (0..goals.len()).flat_map(|i| [format!("g{i}"), format!("h{i}")]) {
        assert_eq!(said[&name].0, "admitted", "{name}: {}", said[&name].2);
    }
}

/// Thirty lower terms wait in each of sixteen cases, and the goal needs none of them.
#[test]
fn a_search_that_ran_out_of_splits_is_made_again_with_the_needed_ones_first() {
    let idle: Vec<String> = (0..30).map(|i| format!("(g (not (f {i})) ≤ 9)")).collect();
    let text = format!(
        "abbrev xor : Bool → Bool → Bool
xor true b = not b
xor false b = b

first : (f : ℕ → Bool) (g : Bool → ℕ) (a b c d : Bool) → {} → xor a (xor b (xor c (xor d (not (not (f (g true))))))) ≡ xor d (xor c (xor b (xor a (f (g true)))))
first = grind arith STEPS
",
        idle.join(" × ")
    );
    for steps in ["", "steps 8000"] {
        let said = report("needed-first", &text.replace("STEPS", steps));
        assert_eq!(said["first"].0, "admitted", "{}", said["first"].2);
    }
}

#[test]
fn a_key_that_holds_suc_stays_within_the_matches() {
    let rounds: String = (0..100)
        .map(|i| format!("((a : ℕ) → r a ≤ {i}) → "))
        .collect();
    let terms = (0..100).map(|i| format!("g (x {i}) (suc (x {})) ≤ 5 → ", i + 1000));
    let keys = (0..30).map(|i| format!("((a : ℕ) → g {i} (suc a) ≤ a) → "));
    let text = format!(
        "many : (g : ℕ → ℕ → ℕ) (f r x : ℕ → ℕ) → ((a : ℕ) → f a ≤ 3) → {rounds}{}{}f 0 ≤ 4
many = grind arith steps 400000

two : ℕ → ℕ → ℕ
two a b = 0

two-zero : (a b : ℕ) → two b (suc (sealed a)) ≡ 0
unfolding two
two-zero a b = refl

below : (y k : ℕ) → ((b : ℕ) → sealed b ≡ 4) → sealed y ≤ 9 → two k 5 ≡ 0
below = grind (arith, two-zero)

two-two : (a b : ℕ) → two b (suc (suc a)) ≡ 0
unfolding two
two-two a b = refl

abbrev sel : Bool → ℕ
sel true = 4
sel false = 7

a-case : (q : ℕ → ℕ) (t : Bool) → ((x : ℕ) → q x ≡ sel t) → q 1 ≤ 9 → 8 ≤ two 0 5 → ⊥
a-case = grind (arith, two-two)
",
        terms.collect::<String>(),
        keys.collect::<String>()
    );
    let said = report("suc-keys", &text);
    for name in ["many", "below", "a-case"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn fewer_steps_bring_the_other_counts_down() {
    let binders: String = (0..8).map(|i| format!("(b{i} : Bool) ")).collect();
    let odd = |rest: String, i| format!("either b{i} (not ({rest})) ({rest})");
    let (up, down) = (
        (0..8).fold("true".into(), odd),
        (0..8).rfold("true".into(), odd),
    );
    let goal = format!("{binders}→ {up} ≡ {down}");
    proves("share", "arith steps 3000000", &[&goal]);
    let (_, (_, _, words)) = &each("share-less", "arith steps 500000", &[&goal])[0];
    assert!(
        words.contains("limit of case splits (lowered by this call's"),
        "{words}"
    );
}

/// A hundred and two hundred functions of forty cases each, under the least limit of terms, 3,000.
#[test]
fn the_cases_of_a_function_are_not_counted_as_terms() {
    let mut text = String::from("data Wide : Type 0 where\n");
    (0..40).for_each(|j| text += &format!("  w{j} : ℕ → Wide\n"));
    for i in 0..200 {
        text += &format!("\nabbrev by{i} : Wide → ℕ\n");
        (0..40).for_each(|j| text += &format!("by{i} (w{j} n) = n + {}\n", 100 * i + j));
    }
    for (name, many) in [("wide", 100), ("wider", 200)] {
        let facts: String = (0..many).map(|i| format!("by{i} w ≤ k → ")).collect();
        text += &format!("\n{name} : (w : Wide) (k : ℕ) → {facts}by7 w + by70 w ≤ 2 * k\n");
        text += &format!("{name} = grind arith steps 400000\n");
    }
    let said = report("wide-cases", &text);
    for name in ["wide", "wider"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// Each goal turns on the eleventh element of a literal.
#[test]
fn a_number_or_a_stuck_term_far_down_in_a_literal_is_read() {
    let (zeros, trues) = ("0 ∷ ".repeat(10), "true ∷ ".repeat(10));
    let goals = [
        format!("(x : ℕ) (l : List ℕ) → l ≡ {zeros}(x + x) ∷ [] → get l 10 ≤ 2 * x"),
        format!(
            "(x y k : ℕ) → k ≤ 3 → ◌≡◌ {{A = List ℕ}} ({zeros}(x + y) ∷ []) ({zeros}k ∷ []) → x ≤ 3"
        ),
        format!("(x : ℕ) → ◌≡◌ {{A = List ℕ}} ({zeros}(x + 1) ∷ []) ({zeros}x ∷ []) → ⊥"),
        format!("(x y : ℕ) → ◌≡◌ {{A = List ℕ}} ({zeros}(x + y) ∷ []) ({zeros}(y + x) ∷ [])"),
        format!("(f : List ℕ → ℕ) (x y : ℕ) → f ({zeros}(x + y) ∷ []) ≡ f ({zeros}(y + x) ∷ [])"),
        format!(
            "(b : Bool) (x : ℕ) → (◌≡◌ {{A = List ℕ}} ({zeros}pick b x (x + 0) ∷ []) ({zeros}(0 + x) ∷ []) → ⊥) → ⊥"
        ),
        format!("(x y : ℕ) (l : List ℕ) → l ≡ {zeros}(x + y) ∷ [] → x + y + 1 ≡ y + x + 1"),
        format!(
            "(x y : ℕ) → (x ≡ y) ⊎ (◌≡◌ {{A = List ℕ}} ({zeros}(x + 0) ∷ []) ({zeros}y ∷ []) → ⊥)"
        ),
        format!(
            "(b : Bool) → ◌≡◌ {{A = List Bool}} ({trues}either b false true ∷ []) ({trues}b ∷ []) → ⊥"
        ),
        format!(
            "(g : ℕ → List ℕ) (x a : ℕ) → g x ≡ a ∷ [] → ◌≡◌ {{A = List ℕ}} ({zeros}g x) ({zeros}(a + 0) ∷ [])"
        ),
    ];
    let text = |(i, goal): (usize, &String)| {
        format!("g{i} : {goal}\ng{i} = grind arith\n\nh{i} : {goal}\nh{i} = grind_qf arith\n\n")
    };
    let long = format!(
        "abbrev spin : ℕ → ℕ → ℕ\nspin zero x = x\nspin (suc n) x = spin n x\n
long : (x y k : ℕ) → k ≤ 3 → ◌≡◌ {{A = List ℕ}} ({zeros}spin 400000 (x + y) ∷ []) ({zeros}k ∷ []) → x ≤ 3
long = grind_qf arith\n"
    );
    let said = report(
        "eleventh",
        &(goals.iter().enumerate().map(text).collect::<String>() + &long),
    );
    for name in (0..goals.len()).flat_map(|i| [format!("g{i}"), format!("h{i}")]) {
        assert_eq!(said[&name].0, "admitted", "{name}: {}", said[&name].2);
    }
    // (a value that takes too long stays unread, and the refusal names it)
    assert_eq!(said["long"].1, "grind-qf-beyond-the-fragment");
    assert!(said["long"].2.contains("spin 400000"), "{}", said["long"].2);
}

/// If each of the ten calls is split on before their arguments are compared, the cases double with each call.
#[test]
fn grind_qf_joins_numbers_before_it_splits_for_the_goal() {
    let list = |each: &dyn Fn(usize) -> String| (0..10).map(each).collect::<String>();
    let text = format!(
        "t : (p : ℕ → Bool) (a : ℕ) → ◌≡◌ {{A = List Bool}} ({}[]) ({}[])\nt = grind_qf arith steps 100000\n",
        list(&|i| format!("either (p (a + {i})) false true ∷ ")),
        list(&|i| format!("either (p ({i} + a)) false true ∷ ")),
    );
    let said = report("joined-first", &text);
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

/// Where other text may compute with the value, the last search waits for the second attempt, which comes before the next entry of `first_of`.
#[test]
fn the_last_search_is_made_under_a_name_too() {
    let text = "data Even : ℕ → Type 0 where
  start : Even 0
  next : {n : ℕ} → Even n → Even (suc (suc n))

bound : Even 4
bound = let p : Even 4 = grind (arith, start, next) in p

abbrev unfolded : Even 4
unfolded = grind (arith, start, next)

below : Even 4
below = w
  where
    w : Even 4
    w = grind (arith, start, next)

other : Even 2 ⊎ Even 4
other = inr (next (next start))

abbrev listed : Even 2 ⊎ Even 4
listed = first_of (grind (arith, start, next), search other)

kept : listed ≡ inl (next start)
kept = refl
";
    let said = report("under-a-name", text);
    for name in ["bound", "unfolded", "below", "listed", "kept"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn the_part_that_is_left_is_told_computed() {
    let name = "g".repeat(120);
    let text = format!(
        "{HEAD}abbrev fst_of : Pt → ℕ × ℕ
fst_of p = (p.x, p.y)

alone : (p : Pt) (g : ℕ → ℕ) → (k : ℕ) → (fst_of p).0 ≤ g k
alone p g = grind_qf arith

tried : (p : Pt) (g : ℕ → ℕ) → (k : ℕ) → (fst_of p).0 ≤ g k
tried p g = first_of (grind arith, cc)

asked : (p : Pt) (g : ℕ → ℕ) → (k : ℕ) → (fst_of p).0 ≤ g k
asked p g = search arith

long : ({name} : ℕ → ℕ) (k : ℕ) → (fst_of (record {{ x = k; y = {sum}0 }})).0 ≤ {name} k
long {name} k = grind_qf arith
",
        sum = format!("{name} 1 + ").repeat(40)
    );
    let out = run("part-left", &[("Lib.antt", &text)]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let left = |name: &str| {
        let all = doc["declarations"].as_array().expect("declarations");
        let it = all.iter().find(|d| d["name"] == name).expect("a report");
        let mut related = it["errors"][0]["related"].as_array().into_iter().flatten();
        related.find(|it| it["kind"] == "part-left").cloned()
    };
    let alone = left("alone").expect("the part is told");
    assert_eq!(alone["computed"], "p.x ≤ g k");
    assert_eq!(alone["binders"][0]["name"], "k");
    assert_eq!((left("tried"), left("asked")), (None, None));
    // (a print that is cut is still shown computed in the message)
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains(&format!("asks for `k ≤ {name} k`")), "{said}");
}

/// To compare the 24 functions takes 100,000 steps. `needed` rests on a pair that is far from the goal.
#[test]
fn grind_qf_compares_the_calls_far_from_the_goal_last() {
    let far: String = (1..25)
        .map(|k| format!("Q (λ x. g (x + {k})) → "))
        .collect();
    let text = format!(
        "near : (Q : (ℕ → ℕ) → Type 0) (g : ℕ → ℕ) (P : ℕ → Type 0) → {far}((x : ℕ) → x ≤ 5 → P x) → (y : ℕ) → y ≤ 4 → P y
near = grind_qf arith steps 20000

listed : (Q : (ℕ → ℕ) → Type 0) (g : ℕ → ℕ) (P : ℕ → Type 0) → {far}((x : ℕ) → x ≤ 5 → P x) → (y : ℕ) → y ≤ 4 → P y
listed = first_of (grind_qf arith steps 20000, omega arith)

step : (Q : (ℕ → ℕ) → Type 0) (g : ℕ → ℕ) (P : ℕ → Type 0) (n : ℕ) → ({far}((x : ℕ) → x ≤ 5 → P x) → (y : ℕ) → y ≤ 4 → P y) × (n ≡ n + 0)
step Q g P zero = (grind_qf arith steps 20000, refl)
step Q g P (suc n) = let r = step Q g P n in grind_qf (arith, r.1) steps 20000

needed : (F : (ℕ → ℕ) → ℕ) (g : ℕ → ℕ) (a b : ℕ) → F (λ x. g (x + 1)) ≤ 3 → 5 ≤ F (λ x. g (1 + x)) → a ≤ b
needed = grind_qf arith

untrue : (Q : (ℕ → ℕ) → Type 0) (g : ℕ → ℕ) (P : ℕ → Type 0) → {far}(y : ℕ) → P y
untrue = grind_qf arith steps 20000
"
    );
    let said = report("far-from-the-goal", &text);
    for name in ["near", "listed", "step", "needed"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["untrue"].1, "grind-goal-fails");
    assert!(steps_of("elaboration", "far-steps", &text)["near"] < 20_000);
}

#[test]
fn grind_qf_splits_once_on_a_sum_that_is_stated_several_times() {
    let (row, ranges) = ([2, 3, 7, 10, 20, 30, 40, 50, 60, 70, 80], [10, 60, 80]);
    let of = |lo: &u32, range: &str, point: &str| {
        let text = if ranges.contains(lo) { range } else { point };
        (text.replace("LO", &lo.to_string())).replace("HI", &(lo + 3).to_string())
    };
    let yes = |lo| of(lo, "(LO ≤ m) × (m < HI)", "(m ≡ LO)");
    let above = |lo| of(lo, "(LO ≤ m) × (HI ≤ m)", "(m ≡ LO → ⊥)");
    let no = |lo| of(lo, "(((LO ≤ m) × (HI ≤ m)) ⊎ (m < LO))", "(m ≡ LO → ⊥)");
    let test = |lo| of(lo, "(leb LO m && not (leb HI m))", "(same m LO)");
    let each = String::from_iter(
        row.iter()
            .map(|lo| format!("({}) ⊎ {} → ", yes(lo), no(lo))),
    );
    let part = |j: usize| {
        let failed = row[..j].iter().map(|lo| above(lo) + " × ");
        format!("({}{})", String::from_iter(failed), yes(&row[j]))
    };
    let parts = Vec::from_iter((0..row.len()).map(part)).join(" ⊎ ");
    let tests = (row.iter().map(test)).reduce(|all, it| format!("(either {all} true {it})"));
    let (each, tests) = (each.repeat(4), tests.expect("the row has tests"));
    // (a bound for each sum follows only in the order in which they are stated the second time)
    let link = |j: u32| format!("(x{j} ≤ 5) ⊎ (x{j} ≡ x{}) → ", j - 1);
    let links = String::from_iter((1..17).rev().chain(1..17).map(link));
    let vars = Vec::from_iter((0..17).map(|j| format!("x{j}")));
    let (names, sum) = (vars.join(" "), vars[1..].join(" + "));
    // (the second case is closed by `ok`, and the next sum needs the first case's bound)
    let dead = |j: u32| {
        let (y, x) = (format!("x{}", 2 * j - 1), format!("x{}", 2 * j));
        format!("{y} < 99 → ({y} ≤ 9) ⊎ ((9 < {y}) × (ok ≡ false)) → ({x} ≤ 9) ⊎ ({x} ≡ {y}) → ")
    };
    let dead = String::from_iter((1..9).map(dead));
    let said = report(
        "grind_qf-twins",
        &format!(
            "abbrev isEq : Ordering → Bool
isEq Ordering.eq = true
isEq _ = false

abbrev same : ℕ → ℕ → Bool
same a b = isEq (compare a b)

long : (m : ℕ) → {each}{parts} → {tests} ≡ true
long = grind_qf steps 130000

chain : ({names} : ℕ) → x0 ≤ 5 → {links}{sum} ≤ 80
chain = grind_qf steps 100000

dead : (ok : Bool) ({names} : ℕ) → ok ≡ true → {dead}x2 + x4 + x6 + x8 + x10 + x12 + x14 + x16 ≤ 72
dead = grind_qf steps 30000

values : (A B : Type 0) (x y z w : A ⊎ B) → isLeft x ≡ isLeft y → isLeft y ≡ not (isLeft z) → isLeft x ≡ not (isLeft z)
values = grind_qf

apart : (A B : Type 0) (x y z w : A ⊎ B) → isLeft x ≡ isLeft y
apart = grind_qf
"
        ),
    );
    for name in ["long", "chain", "dead", "values"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["apart"].0, "rejected");
}

#[test]
fn one_more_search_takes_an_instance_that_a_cut_off_try_refused() {
    let long = vec!["Q t"; 4_000].join(" × ");
    let said = report(
        "cut-off",
        &format!(
            "abbrev Two : Type 0 → Type 1
Two F = record {{ post : F → Type 0; pre : F → Type 0 }}

record Given {{F : Type 0}} (g : Two F) (f : F) : Type 0 where
  at : (a : ℕ) → g.pre f

axiom Reaches : {{F : Type 0}} → Two F → F → F → Type 0

record Always {{F : Type 0}} (g : Two F) (f : F) : Type 0 where
  at : (s : F) → Reaches g f s → g.pre s

axiom always : {{F : Type 0}} (g : Two F) (f : F) → (ℕ → g.pre f) → Always g f

mod _ {{F : Type 0}} (G : Two F) (Q : F → Type 0) where
  abbrev g : Two F
  g = record {{ post = λ f. (t : F) × {long}; pre = λ f. Given G f }}

  long : (f : F) → Given G f → Always g f
  long f h = grind always
"
        ),
    );
    assert_eq!(said["long"].0, "admitted", "{}", said["long"].2);
}

#[test]
fn one_more_search_reads_cases_that_were_met_too_deep() {
    let list = "p, deep, padded_is, nil_after, step_step, step_more";
    let said = report(
        "higher-up",
        &format!(
            "axiom nil_after : {{A : Type 0}} (l : List A) → l ++ [] ≡ l
axiom padded : List ℕ → List ℕ
axiom padded_is : (l : List ℕ) → padded l ≡ l ++ []
axiom step : ℕ → List ℕ → List ℕ
axiom step_step : (n m : ℕ) (l : List ℕ) → step n (step m l) ≡ step (n + m) l
axiom step_more : (n : ℕ) (l : List ℕ) → step n l ≡ step 1 (step n l)

abbrev twice : (ℕ → ℕ) → ℕ → ℕ
twice f = λ n. f (f n)

abbrev reading : (List ℕ → ℕ → ℕ) → List ℕ → ℕ → ℕ
reading at l = λ n. at l n

axiom P : List ℕ → Type 0
axiom Q : (ℕ → ℕ) → Type 0
axiom at : List ℕ → ℕ → ℕ
axiom k : List ℕ
axiom xs : List ℕ
axiom p : P (step 0 k)
axiom deep : Q (twice (twice (reading at ((k ++ k) ++ (k ++ k)))))

alone : padded xs ≡ xs
alone = grind ({list})

followed : padded xs ≡ xs
followed = first_of (grind ({list}), assumption)

-- that search writes a proof that is not well typed, and a later run proves the goal
abbrev map : (ℕ → ℕ) → List ℕ → List ℕ
map f [] = []
map f (x ∷ l) = f x ∷ map f l

axiom t : (f : ℕ → ℕ) → ex (f 0)
axiom g : ℕ → ℕ
axiom e : padded xs ≡ xs → ◌≡◌ {{A = ℕ → ℕ}} (λ x. 0) (λ x. x)
axiom grows : (c : ℕ) (l : List ℕ) → most l ≤ most (map (λ a. a + c) l)
axiom w : most k ≤ most (map (λ a. a + 2) k) → g (t (λ x. 0)) ≡ g (t (λ x. x))
late : g (t (λ x. 0)) ≡ g (t (λ x. x))
late = grind ({list}, e, grows, w)
"
        ),
    );
    for name in ["alone", "followed", "late"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn many_lifted_records_of_functions_cost_grind_qf_little_each() {
    let field = |j: u32| format!("  p{j} : Up ((k : ℕ) → k < s + {j} → (k < t) ⊎ (t ≡ s))\n");
    let call = |j: u32| format!("(c{} : Call c{j}.t) ", j + 1);
    let (fields, calls) = (
        String::from_iter((0..12).map(field)),
        String::from_iter((0..40).map(call)),
    );
    let names = String::from_iter((0..41).map(|j| format!("c{j} ")));
    let said = report(
        "lifted-calls",
        &format!(
            "record Up (A : Type 0) : Type 1 where
  down : A

record Post (s t : ℕ) : Type 1 where
{fields}
record Call (s : ℕ) : Type 1 where
  t : ℕ
  post : Post s t

splits : (d s : ℕ) (x y : Bool) (c0 : Call s) {calls}→ d ≡ pick x 1 2 + pick y 3 4 → (d ≡ 4) ⊎ ((d ≡ 5) ⊎ (d ≡ 6))
splits d s x y {names}e = grind_qf steps 400000

bound_first : (a d s : ℕ) (h : Up ((suc a ≤ d) ⊎ (2 ≤ d))) (c0 : Call s) {calls}→ 1 ≤ d
bound_first a d s h {names}= grind_qf steps 400000

abbrev same : ℕ → ℕ
same k = k

-- the types of h and i stand in no term, but are equal to types that do
bridge : (H : ℕ → Type 0 → Type 0) (Q : Type 0 → Type 0) (P : ℕ → Type 0) (a b c : ℕ) (h : H a ((k : ℕ) → P (same k))) (i : H a ((k : ℕ) → P k))
    → a ≡ b → a ≡ c → Q (H b ((k : ℕ) → P (same k))) → Q (H c ((k : ℕ) → P k))
bridge H Q P a b c h i = grind_qf
"
        ),
    );
    for name in ["splits", "bound_first", "bridge"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn grind_qf_finds_a_value_under_a_constructor() {
    let said = report(
        "grind_qf-witness",
        "split : (c : Option ℕ) → (c ≡ none) ⊎ ((n : ℕ) × (c ≡ some n))
split = grind_qf arith

denied : (c : Option ℕ) → (((n : ℕ) × (c ≡ some n)) → ⊥) → c ≡ some 3 → ⊥
denied = grind_qf arith

deeper : (c : Option (Option ℕ)) → c ≡ some (some 4) → (n : ℕ) × (c ≡ some (some n)) × (n ≤ 5)
deeper = grind_qf arith
",
    );
    for name in ["split", "denied", "deeper"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn a_goal_of_many_arrows_takes_little_memory() {
    let mut text = format!("{HEAD}data Wide : Type 0 where\n");
    (0..60).for_each(|j| text += &format!("  w{j} : ℕ → Wide\n"));
    text += "\nabbrev by : ℕ → Wide → ℕ\n";
    (0..60).for_each(|j| text += &format!("by z (w{j} n) = n + z + {j}\n"));
    let facts: String = (0..400).map(|i| format!("by (g {i}) w ≤ k → ")).collect();
    text +=
        &format!("\nt : (g : ℕ → ℕ) (w : Wide) (k : ℕ) → {facts}by (g 0) w ≤ k\nt = grind arith\n");
    let words = ["check", "--process-memory", "640MiB"];
    let out = run_with(&words, "arrows", &[("Lib.antt", &text)]);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
}

#[test]
fn a_search_full_of_cases_is_made_again_with_all_its_steps() {
    let mut text = String::from("data Wide : Type 0 where\n");
    (0..40).for_each(|j| text += &format!("  w{j} : ℕ → Wide\n"));
    text += "\nabbrev by : ℕ → Wide → ℕ\n";
    (0..40).for_each(|j| text += &format!("by z (w{j} n) = n + z + {j}\n"));
    text += "\nabbrev idle : ℕ → ℕ\nidle zero = 1\nidle (suc n) = idle n\n";
    text += "\nrecord Old (f g s : ℕ → ℕ) (w : Wide) : Type 0 where\n  on : (n : ℕ) → g n ≤ by (g (s n)) w\n";
    (0..70).for_each(|j| text += &format!("  e{j} : g {j} ≤ 9\n"));
    text += "
record New (f g s : ℕ → ℕ) (w : Wide) : Type 0 where
  before : Old f g s w
  open before use *
  one : (n : ℕ) → f n ≡ f (s (s n)) + idle (n + 20000)
  two : (n : ℕ) → 3 ≤ f (s n)

newest : (f g s : ℕ → ℕ) (w : Wide) (c : New f g s w) → 4 ≤ f 0
newest = grind arith steps 400000
";
    let said = report("again-after-cases", &text);
    assert_eq!(said["newest"].0, "admitted", "{}", said["newest"].2);
}

/// The first premise fails when it is first asked, and follows once its fact has come.
#[test]
fn a_premise_that_failed_follows_once_its_fact_comes() {
    let goal = "(h : ℕ → Bool) (a b c d e : ℕ) → (c ≤ d → a ≤ b) → (e ≡ 3 → c ≤ d) → e ≡ 3 → h (a - b) ≡ h 0";
    let text = format!("t : {goal}\nt = grind arith\n\nu : {goal}\nu = grind_qf arith\n");
    let said = report("kept-values-stale", &text);
    for name in ["t", "u"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn many_premises_over_few_facts_are_cheap() {
    let said = report(
        "cheap-asks",
        "t : (g e : ℕ → ℕ) → (((y : ℕ) × (y ≡ 3) × (((x : ℕ) → 1 ≤ g x → g (suc x) ≤ x) → g 3 ≤ 2 ⊎ g 2 ≤ 0)) → e 9 ≡ 5) → e 9 ≡ 5
t = grind arith
",
    );
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

#[test]
fn a_premise_tried_in_vain_leaves_terms_for_the_goal() {
    let row = |i: usize| format!("({j} + p {j} ≤ n + q {i} + q {j} + p {i})", j = i + 1);
    let asked = |i: usize| format!("(r {i} + t {i} ≤ n + 9) × (q {i} < n → r {i} ≡ t {i})");
    let facts: Vec<String> = ((0..80).map(row)).chain((0..4).map(asked)).collect();
    let list = |n: usize, with: &str, each: &dyn Fn(usize) -> String| {
        (0..n).map(each).collect::<Vec<_>>().join(with)
    };
    let text = format!(
        "abbrev v : (ℕ → ℕ) → Option ℕ → ℕ
v h none = 1
v h (some x) = {} + 1

t : ({} w : ℕ → Option ℕ) (p q h g s r t : ℕ → ℕ) (a n : ℕ) → (1 ≤ n) × {} → ((x : ℕ) → ((y : ℕ) → {} < 10 → ⊥) → g x ≡ 0) → 1 ≤ v h (w (s (s (s (s (s a)))))) + g a
t = grind arith steps 2250000
",
        list(14, " + ", &|i| format!("h (x + {i})")),
        list(10, " ", &|i| format!("f{i}")),
        facts.join(" × "),
        list(10, " + ", &|i| format!("v h (f{i} (x + y))")),
    );
    let said = report("spared", &text);
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

#[test]
fn a_dear_premise_does_not_make_later_ones_dear() {
    let sum = "1009 * x0 + 1013 * x1 + 1019 * x2 + 1021 * x3 + 1031 * x4 + 1033 * x5";
    let each = |n: usize, line: &dyn Fn(usize) -> String| (0..n).map(line).collect::<String>();
    let goal = |name: &str, more: String, dear: usize, steps: u32| {
        let dear = each(dear, &|i| {
            format!("({sum} + {} ≤ {} → g {i} ≡ 1) → ", i + 1, 999_983 + i)
        });
        format!(
            "{name} : (g p q : ℕ → ℕ) (x0 x1 x2 x3 x4 x5 : ℕ) → {sum} ≤ 999983 → (x0 ≤ x0 + 0 → g 999999 ≡ 1) → {more}{dear}g 999999 ≡ 1
{name} = grind arith steps {steps}\n\n"
        )
    };
    let cheap = each(12, &|i| {
        format!(
            "(x0 + x1 + x2 + x3 + x4 + x5 ≤ {} → g {} ≡ 1) → ",
            i % 5,
            i + 9
        )
    });
    let rows = each(10, &|k| {
        let rows = each(10, &|i| {
            format!(" × (p {j} ≤ q {j} + 100000)", j = 10 * k + i)
        });
        format!("(x1 ≤ x1 + {k} → (g {} ≡ 1){rows}) → ", 777 + k)
    });
    let fixed = each(10, &|k| {
        format!("(x1 ≤ x1 + {} → g {} ≡ 1) → ", k + 1, 777 + k)
    }) + "(x1 ≤ x1 + 0 → (g 776 ≡ 1) × (x0 ≡ 891) × (x1 ≡ 6) × (x2 ≡ 4) × (x3 ≡ 1)) → ";
    let text = goal("cheap", cheap, 1, 30_000)
        + &goal("rows", rows, 1, 100_000)
        + &goal("fixed", fixed, 4, 20_000);
    let said = report("dear-claim", &text);
    for name in ["cheap", "rows", "fixed"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// One value stands at `List P`, where its element is a call of type `P`, and at `List Q`.
#[test]
fn a_value_is_put_in_at_the_type_where_it_is_used() {
    let said = report(
        "put-in-at-its-type",
        "data Z : Type 0 where
  pos neg : ℕ → Z

record P : Type 0 where
  b : Z

record Q : Type 0 where
  b : Z

abbrev view : P → Q
view x = record { b = x.b }

abbrev views : List P → List Q
views [] = []
views (x ∷ l) = view x ∷ views l

join : (a b c : List Q) → (a ++ b) ++ c ≡ a ++ (b ++ c)
join [] b c = refl
join (x ∷ a) b c = ap (x ∷◌) (join a b c)

unfoldable args : (ℕ → ℕ) → ℕ × P
args k = (0, record { b = pos (k (k (k (k (k 0))))) })

lemma : (k : ℕ → ℕ) (f : List Q → ℕ) (new old : List P) (l : List Q) → new ≡ old ++ (args k).1 ∷ [] → ((xs ys : List P) → views (xs ++ ys) ≡ views xs ++ views ys) → ((r : List Q) → f (views old ++ r) ≡ 0) → f (views new ++ l) ≡ 0
unfolding args
lemma k f new old l h m e = grind (arith, join)

field : (k : ℕ → ℕ) (new old : List P) → new ≡ old ++ (args k).1 ∷ [] → views (old ++ (args k).1 ∷ []) ≡ views old ++ views ((args k).1 ∷ []) → (r : List Q) × (views new ≡ views old ++ r)
unfolding args
field k new old h m = grind arith
",
    );
    for name in ["lemma", "field"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// In the key, the sum and the list under it name one type variable.
#[test]
fn a_key_fits_two_writings_of_one_type() {
    let said = report(
        "two-writings",
        "abbrev Pair : Type 0 → Type 0 → Type 0
Pair A B = A × B

abbrev sum_by : (X : Type 0) → (X → ℕ) → List X → ℕ
sum_by X f [] = 0
sum_by X f (x ∷ l) = f x + sum_by X f l

abbrev front : (X : Type 0) → ℕ → List X → List X
front X zero _ = []
front X (suc _) [] = []
front X (suc n) (x ∷ l) = x ∷ front X n l

abbrev at_or : (X : Type 0) → List X → ℕ → X → X
at_or X [] _ d = d
at_or X (x ∷ _) zero _ = x
at_or X (_ ∷ l) (suc i) d = at_or X l i d

sum_more : (X : Type 0) (f : X → ℕ) (l : List X) (i : ℕ) (d : X) → i < len l → sum_by X f (front X (suc i) l) ≡ sum_by X f (front X i l) + f (at_or X l i d)
sum_more X f [] i d h = let e : i < 0 = h in omega (arith, e)
sum_more X f (x ∷ l) zero d h = let e : f x + 0 ≡ 0 + f x = omega arith in e
sum_more X f (x ∷ l) (suc i) d h =
  let below : suc i < suc (len l) = h in
  let e : sum_by X f (front X (suc i) l) ≡ sum_by X f (front X i l) + f (at_or X l i d) = sum_more X f l i d (omega (arith, below)) in
  let up : f x + sum_by X f (front X (suc i) l) ≡ f x + sum_by X f (front X i l) + f (at_or X l i d) = omega (arith, e) in
  up

abbrev total : List (ℕ × ℕ) → ℕ
total l = sum_by (ℕ × ℕ) (λ p. p.1) l

one_way : (l : List (ℕ × ℕ)) (i : ℕ) (d x : ℕ × ℕ) → x ≡ at_or (ℕ × ℕ) l i d → i < len l → total (front (ℕ × ℕ) (suc i) l) ≡ total (front (ℕ × ℕ) i l) + x.1
one_way = grind (arith, sum_more) steps 20000

two_ways : (l : List (Pair ℕ ℕ)) (i : ℕ) (d x : Pair ℕ ℕ) → x ≡ at_or (Pair ℕ ℕ) l i d → i < len l → total (front (Pair ℕ ℕ) (suc i) l) ≡ total (front (Pair ℕ ℕ) i l) + x.1
two_ways = grind (arith, sum_more) steps 20000

other_part : (l : List (Pair ℕ ℕ)) (i : ℕ) (d x : Pair ℕ ℕ) → x ≡ at_or (Pair ℕ ℕ) l i d → i < len l → total (front (Pair ℕ ℕ) (suc i) l) ≡ total (front (Pair ℕ ℕ) i l) + x.0
other_part = grind (arith, sum_more) steps 20000
",
    );
    for name in ["one_way", "two_ways"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["other_part"].0, "rejected");
}

/// Two writings of one tuple type are joined before any split, and a type that computes long is left alone.
#[test]
fn two_writings_of_a_tuple_type_are_joined_at_once() {
    let fields: String = (0..30)
        .map(|j| format!("  a{j} : Num\n  g{j} : shape a{j} ≤ 5\n"))
        .collect();
    let lists = Vec::from_iter((0..15).map(|j| format!("l{j}"))).join(" ");
    let counts =
        Vec::from_iter((0..15).map(|j| format!("count (With (nat_at {j})) l{j}"))).join(" + ");
    let text = format!(
        "record Ty : Type 1 where
  Denot : Type 0

abbrev nat : Ty
nat = record {{ Denot = ℕ }}

abbrev bool : Ty
bool = record {{ Denot = Bool }}

abbrev Two : Ty → Ty → Type 0
Two T U = T.Denot × U.Denot

abbrev pair : Ty → Ty → Ty
pair T U = record {{ Denot = Two T U }}

abbrev Late : ℕ → Type 0
Late zero = ℕ
Late (suc n) = Late n

abbrev idle : ℕ → ℕ
idle zero = 1
idle (suc n) = idle n

axiom Sized : ℕ → Type 0

axiom count : (A : Type 0) → List A → ℕ

axiom drop : (A : Type 0) → ℕ → List A → List A

axiom few : (T U : Ty) (l : List (Two T U)) → count (Two T U) l ≤ 50

data Num : Type 0 where
  whole : Bool → Bool → Num
  other : Num

abbrev shape : Num → ℕ
shape (whole true _) = 0
shape (whole false _) = 1
shape other = 2

record Splits : Type 0 where
{fields}
abbrev Same : (A B : Type 0) → List A → List B → Type 0
Same A B l m =
    Splits → (i j : ℕ) → i ≡ j + 0 → count A (drop A j l) ≤ 3 → count B (drop B i m) ≤ 3

by_grind : (l : List (ℕ × Bool)) → Same (Two nat bool) (ℕ × Bool) l l
by_grind l = grind arith

by_search : (l : List (ℕ × Bool)) → Same (Two nat bool) (ℕ × Bool) l l
by_search l = search arith

inside_a_pair : (l : List ((ℕ × Bool) × ℕ)) → Same (Two (pair nat bool) nat) ((ℕ × Bool) × ℕ) l l
inside_a_pair l = grind arith

at_a_variable : (T : Ty) (l : List (T.Denot × ℕ)) → Same (Two T nat) (T.Denot × ℕ) l l
at_a_variable T l = grind arith

both_still_fit : (l : List (ℕ × Bool)) → count (ℕ × Bool) l ≤ 60 → count (Two nat bool) l ≤ 50
both_still_fit l h = grind (arith, few) steps 1000

the_other_tells : (l m : List (ℕ × Bool)) → count (Two nat bool) m ≤ 60 → count (ℕ × Bool) l ≤ 50
the_other_tells l m h = search (arith, few)

a_long_type : (l : List (Late 3000000 × ℕ)) (m : List (ℕ × ℕ)) → count _ m ≤ 3 → count _ l ≤ count _ l + 1
a_long_type l m h = grind arith steps 1000

a_long_index :
    (l : List ((Sized (idle 3000000) × ℕ) × ℕ)) (m : List ((Sized 1 × ℕ) × ℕ))
    → count _ m ≤ 3 → count _ l ≤ count _ l + 1
a_long_index l m h = grind arith steps 1000

abbrev Slow : Type 0
Slow = (Sized (idle 20000) × ℕ) × ℕ

abbrev Quick : Type 0
Quick = (Sized 1 × ℕ) × ℕ

slow_but_equal :
    (l : List Quick) (i j : ℕ)
    → i ≡ j + 0 → count Slow (drop Slow j l) ≤ 3 → count Quick (drop Quick i l) ≤ 3
slow_but_equal l i j e h = grind arith

abbrev Ignores : ℕ → Type 0 → Type 0
Ignores n A = A

axiom width : Type 0 → ℕ

abbrev Part : Type 0
Part = (y : ℕ) → width (Ignores y ℕ × Bool) ≤ 4 → width (ℕ × Bool) ≤ 9 → width (Ignores y ℕ × Bool) ≤ 5

in_two_parts : Part × Part
in_two_parts = grind arith

record Marked : Type 1 where
  Denot : Type 0
  mark : ℕ

abbrev nat_at : ℕ → Marked
nat_at k = record {{ Denot = ℕ; mark = k }}

abbrev With : Marked → Type 0
With T = T.Denot × Bool

axiom few_with : (T : Marked) (l : List (With T)) → count (With T) l ≤ 50

axiom weight : Marked → ℕ

axiom light : (T : Marked) (l : List (With T)) → count (With T) l ≤ weight T

another_fits_at_the_end :
    (l : List (ℕ × Bool))
    → weight (nat_at 1) ≤ 2 → width (With (nat_at 1)) ≤ 9 → width (With (nat_at 2)) ≤ 9
    → count (ℕ × Bool) l ≤ 2
another_fits_at_the_end l h k m = search (arith, light)

one_writing_fits : width (ℕ × Bool) ≤ 9 → ({lists} : List (ℕ × Bool)) → {counts} ≤ 750
one_writing_fits = grind (arith, few_with)

another_type : (l : List (ℕ × Bool)) (m : List (Bool × ℕ)) → Same (ℕ × Bool) (Bool × ℕ) l m
another_type l m = grind arith
"
    );
    let all = report("tuple-types", &text);
    assert!(all.contains_key("another_type"));
    for (name, said) in all {
        let passes = ["admitted", "axiom"].contains(&&*said.0);
        assert_eq!(passes, name != "another_type", "{name}: {}", said.2);
    }
}

/// The first five statements name a value twice, first far down in code. The next five hold code that doubles at each level. The last reads it inside a pair.
#[test]
fn code_far_down_is_read() {
    let said = report(
        "far-down",
        "first : List ℕ → ℕ
first l = get l 0

first_le : (k : ℕ) (l : List ℕ) → All (λ a. a < k) l → first l ≤ k
unfolding first
first_le k [] h = omega arith
first_le k (a ∷ l) h = let e : a < k = h.0 in omega (arith, e)

weight : (A : Type 0) → List A → ℕ
weight A l = 0

weight_pair : (A B : Type 0) (l : List (A × B)) → weight (A × B) l ≤ 0
unfolding weight
weight_pair A B l = omega arith

weight_fun : (A B : Type 0) (l : List (A → B)) → weight (A → B) l ≤ 0
unfolding weight
weight_fun A B l = omega arith

abbrev Under : (ℕ → Type 0) → List ℕ → Type 0
Under R m = let S : ℕ → Type 0 = λ b. R (b + 1) in let T : ℕ → Type 0 = λ c. S (c + 2) in All T m

abbrev Fun : (ℕ → Type 0) → List ℕ → List ℕ → Type 0
Fun R m l = Under R m × All R l

abbrev Ty : (X : Type 0) → List ℕ → List X → ℕ → Type 0
Ty X m l k = (let S : ℕ → Type 0 = λ b. List X in let T : ℕ → Type 0 = λ c. S (c + 2) in All T m) × (weight X l ≡ k)

abbrev step : (ℕ → ℕ) → ℕ → ℕ
step f = λ x. f (x + 1)

abbrev steps : (ℕ → ℕ) → ℕ → ℕ
steps f = step (step (step (step f)))

abbrev Moves : ((ℕ → ℕ) → ℕ) → ((ℕ → ℕ) → ℕ → ℕ) → (ℕ → ℕ) → (ℕ → ℕ) → Type 0
Moves F K V W = (F (λ a. K V (a + 1)) ≡ 3) → V ≡ W → F (λ a. K W (a + 1)) ≤ 5

function : (k j : ℕ) (m l : List ℕ) → Fun (λ a. a < k) m l → k ≤ j → first l ≤ j
function = grind (arith, first_le)

pair : (A B : Type 0) (m : List ℕ) (k : ℕ) (l : List (A × B)) → Ty (A × B) m l k → k ≤ 0
pair = grind (arith, weight_pair)

arrow : (A B : Type 0) (m : List ℕ) (k : ℕ) (l : List (A → B)) → Ty (A → B) m l k → k ≤ 0
arrow = grind (arith, weight_fun)

joined : (F : (ℕ → ℕ) → ℕ) (K : (ℕ → ℕ) → ℕ → ℕ) (g h : ℕ → ℕ) → Moves F K (step (step (step g))) (step (step (step h)))
joined = grind arith

inside : (F : (ℕ → ℕ) → ℕ) (g h : ℕ → ℕ) (u v : ℕ) → (F (step (steps g)) ≡ u) → (steps g ≡ steps h) → (F (step (steps h)) ≡ v) → u ≡ v
inside = grind arith

abbrev tree : ℕ → ℕ → ℕ → ℕ
tree zero c = λ x. x + c
tree (suc n) c = let a : ℕ → ℕ = tree n (c + 1) in let b : ℕ → ℕ = tree n (c + 2) in λ x. a (b x)

wide : (P : (ℕ → ℕ) → Type 0) (k : ℕ) (l : List ℕ) → P (tree 40 k) → All (λ a. a < k) l → first l ≤ k
wide = grind (arith, first_le)

of_type : Type 0 → ℕ → ℕ
of_type T x = x

abbrev paths : ℕ → ℕ → ℕ → ℕ
paths zero c = λ x. x + c
paths (suc n) c = let a : ℕ → ℕ = paths n (c + 1) in let b : ℕ → ℕ = paths n (c + 2) in let T : Type 0 = a ≡ b in step (step (step (λ x. of_type T x)))

ends : (P : (ℕ → ℕ) → Type 0) (k : ℕ) (l : List ℕ) → P (paths 12 k) → All (λ a. a < k) l → first l ≤ k
ends = grind (arith, first_le)

positive : (P : (ℕ → ℕ) → Type 0) (k n : ℕ) → P (tree 40 k) → (n ≡ 0 → ⊥) → evenb n ≡ not (evenb (n - 1))
positive = grind arith

abbrev at_or : List Color → ℕ → Color → Color
at_or [] _ d = d
at_or (x ∷ _) zero _ = x
at_or (_ ∷ l) (suc i) d = at_or l i d

abbrev Among : List Color → Option Color → Type 0
Among l none = Unit {0}
Among l (some x) = ((k : ℕ) × (k < len l) × (at_or l k x ≡ x)) × (code x ≤ 2)

listed : (P : (ℕ → ℕ) → Type 0) (low k : ℕ) (y : Color) (r : Option Color) → P (tree 40 k) → at_or (red ∷ green ∷ []) low y ≡ red → r ≡ some y → y ≡ green → Among (red ∷ green ∷ []) r
listed = grind arith

beside : (P : (ℕ → ℕ) → Type 0) (k : ℕ) → P (tree 40 k) → (n : ℕ) × (k ≤ n)
beside = grind arith

within : (A B : Type 0) (m : List ℕ) (k : ℕ) (l : List (A × B)) → (n : ℕ) × (Ty (A × B) m l k → k ≤ n)
within = grind (arith, weight_pair)
",
    );
    for name in [
        "function", "pair", "arrow", "joined", "inside", "wide", "ends", "positive", "listed",
        "beside", "within",
    ] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn a_bound_that_only_the_goal_tells_is_taken_from_it() {
    proves(
        "orders",
        "arith",
        &[
            "(f : ℕ → ℕ) (r : ℕ) → ((k n : ℕ) → n < expN k → f n ≤ k) → r < 256 → f r ≤ 8",
            "(f : ℕ → ℕ) (r : ℕ) → ((k n : ℕ) → n < expN k → f n ≤ k) → r < 256 → f r < 9",
            "(f : ℕ → ℕ) (r c : ℕ) → ((k n : ℕ) → n < expN k → f n ≤ k) → r < 256 → c ≡ 9 → f r + 1 ≤ c",
            "(f : ℕ → ℕ) (r : ℕ) → ((k n : ℕ) → expN k ≤ n → k ≤ f n) → 16 ≤ r → 4 ≤ f r",
        ],
    );
}

#[test]
fn a_power_that_is_too_dear_is_not_computed() {
    let said = report(
        "powers",
        "ones : ℕ → ℕ
ones n = zero

ones-le : (k n : ℕ) → n < 2 ^ k → ones n ≤ k
unfolding ones
ones-le k n h = grind arith

tens-le : (k n : ℕ) → n < 10 ^ k → ones n ≤ k
unfolding ones
tens-le k n h = grind arith

tower-le : (k n : ℕ) → n < 2 ^ (2 ^ k) → ones n ≤ k
unfolding ones
tower-le k n h = grind arith

goes-on : (x : ℕ) → x < 2 ^ 64 → ones x < 2 ^ 64
goes-on x h = first_of (grind (arith, ones-le), grind (arith, ones-le 64 x))

tower : (x : ℕ) → x < 2 ^ 64 → ones x ≤ 64
tower x h = first_of (grind (arith, tower-le), grind (arith, tower-le 6 x))

beside : (k n : ℕ) → k ≡ 4294967295 → 2 ^ k ≤ n → n ≤ 5 → n ≤ 6
beside = grind arith

beside-a-shift : (k n : ℕ) → k ≡ 4294967295 → shift_left 1 k ≤ n → n ≤ 5 → n ≤ 6
beside-a-shift = grind arith

shifted-at : (f : ℕ → ℕ) → ((k : ℕ) → f k ≤ shift_left 1 k) → f 4294967296 ≤ f 2 → f 4294967296 ≤ 4
shifted-at = grind arith

still-small : (x : ℕ) → x < 2 ^ 64 → ones x < 2 ^ 16
still-small x h = grind (arith, ones-le)

still-cut : (f : ℕ → ℕ) → ((k : ℕ) → f k ≤ 2 ^ (k % 64)) → f 4294967296 ≤ 1
still-cut = grind arith

still-zero : (f : ℕ → ℕ → ℕ) → ((b k : ℕ) → f b k ≤ 2 ^ (b ^ k)) → f 0 1099511627776 ≤ 1
still-zero = grind arith

still-dropped : (f : ℕ → Bool → ℕ) → ((k : ℕ) (b : Bool) → f k b ≤ pick b (2 ^ k) 1) → f 4294967296 false ≤ 1
still-dropped = grind arith

still-shifted : (k : ℕ) → k ≡ 2000000 → 2 ^ k ≡ 2 ^ 2000000
still-shifted = grind arith

still-checked : (k : ℕ) → k ≡ 4294967296 → 1 ^ k ≡ 2
still-checked = grind arith

tens : (x : ℕ) → x < 99 → ones x ≤ 200000
tens x h = grind (arith, tens-le)

fixed : (k n : ℕ) → k < 2 ^ 32 → 2 ^ k ≤ n → k + 1 < 2 ^ 32
fixed = grind arith

below : (f : ℕ → ℕ) → ((j : ℕ) → f (suc j) ≡ 2 ^ j) → (k : ℕ) → k < 2 ^ 32 → f k ≤ 2 ^ k → k + 1 < 2 ^ 32
below = grind arith

at-a-bound : (f : ℕ → ℕ) → ((a m : ℕ) → a ≤ m → f a ≤ 3 ^ m) → (a : ℕ) → a < 2 ^ 32 → f a ≤ 7
at-a-bound = grind arith

at-the-values : (k n x : ℕ) → k < 2 ^ 32 → x / 2 ^ k ≤ n → k + 2 < 2 ^ 32
at-the-values k n x p q = first_of (grind arith, omega (← p))
",
    );
    for name in [
        "goes-on",
        "tower",
        "beside",
        "beside-a-shift",
        "shifted-at",
        "still-small",
        "still-cut",
        "still-zero",
        "still-dropped",
        "still-shifted",
    ] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    for (name, words) in [
        ("still-checked", "the goal does not follow"),
        ("tens", "found no proof"),
        ("fixed", "found no proof"),
        ("below", "found no proof"),
        ("at-a-bound", "found no proof"),
        ("at-the-values", "has no use for the mark"),
    ] {
        assert!(said[name].2.contains(words), "{name}: {}", said[name].2);
    }
}

#[test]
fn a_lemma_of_many_variables_is_taken() {
    proves(
        "many-variables",
        "arith",
        &[
            "(f : ℕ → ℕ → ℕ → ℕ → ℕ → ℕ → ℕ → ℕ → ℕ → ℕ) → ((a b c d e g h i j : ℕ) → f a b c d e g h i j ≤ a + j) → (x : ℕ) → f 1 2 3 4 5 6 7 x 9 ≤ 10",
        ],
    );
}

#[test]
fn a_long_list_beside_the_goal_leaves_it_its_splits() {
    let cells = (0..30).map(|j| format!("{j} ∷ ")).collect::<String>();
    let said = report(
        "splits-left",
        &format!(
            "abbrev starts : List ℕ → List ℕ → Bool
starts [] _ = true
starts (_ ∷ _) [] = false
starts (_ ∷ l) (_ ∷ r) = starts l r

index : (p : List ℕ) (q : Pt) → starts ({cells}[]) p ≡ true → q.x < 3 → 0 < get (4 ∷ 5 ∷ 6 ∷ []) q.x
index = grind arith
"
        ),
    );
    assert_eq!(said["index"].0, "admitted", "{}", said["index"].2);
}

#[test]
fn a_computed_type_is_written_at_its_own_level() {
    let said = report(
        "own-level",
        "record Small {ℓ} (n : ℕ) : Type ℓ where
  lo : Unit {ℓ}
  hi : n ≤ 5

mod _ (k : ℕ → ℕ) where
  abbrev C {ℓ} : ℕ → Type ℓ
  C n = Small {ℓ} (k n)

  abbrev D {ℓ} : Option ℕ → Type ℓ
  D none = Unit {ℓ}
  D (some y) = C {ℓ} 5

  above : (g : ℕ → Type 0 → ℕ) (o : Option ℕ) → ((n : ℕ) → g n (C {0} 5) ≡ n) → (o ≡ none → ⊥) → D {1} o → k 5 ≤ 6
  above = grind arith
",
    );
    assert_eq!(said["above"].0, "admitted", "{}", said["above"].2);
}

#[test]
fn an_older_term_has_its_turn_to_be_split() {
    let cells = (0..23).map(|j| format!("{j} ∷ ")).collect::<String>();
    let said = report(
        "turns",
        &format!(
            "data Branch (A : Type 0) : Type 0 where
  have : A → Branch A
  gone : Branch A

mod _ (X : Type 0) (left right : X → Branch X) (g : X → X) (f : X → ℕ) where
  abbrev weight : Branch X → ℕ
  weight (have y) = f y
  weight gone = 0

  abbrev tally : Branch X → ℕ
  tally (have y) = f y + 0
  tally gone = 0 + 0

  unrolls : ((x : X) → f x ≡ weight (left x) + weight (right x)) → (c : X) (j m k : ℕ) → weight (left c) ≡ j → weight (left (g (g c))) ≡ m → tally (right (g (g c))) ≡ k → f (g (g c)) ≡ m + k
  unrolls = grind arith

abbrev starts : List ℕ → List ℕ → Bool
starts [] _ = true
starts (_ ∷ _) [] = false
starts (_ ∷ l) (_ ∷ r) = starts l r

abbrev first : List ℕ → (ℕ → ℕ) → ℕ
first [] t = 1
first (y ∷ _) t = t y

walks : (far : ℕ → ℕ → List ℕ) (l : List ℕ) (k : ℕ) (t0 t1 t2 t3 : ℕ → ℕ) (kid : ℕ → List ℕ) → ((v : ℕ) → t0 v ≡ first (kid v) t1) → ((v : ℕ) → t1 v ≡ first (kid v) t2) → ((v : ℕ) → t2 v ≡ first (kid v) t3) → ((v : ℕ) → t3 v ≡ 1) → starts ({cells}[]) (far k k) ≡ true → first l t0 ≡ 1
walks = grind arith
"
        ),
    );
    for name in ["unrolls", "walks"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn what_one_instance_brings_fits_a_key_though_it_is_empty() {
    proves(
        "empty-and-brought",
        "arith",
        &[
            "(f g : List ℕ → List ℕ) (k : List ℕ → ℕ) (x : List ℕ) → ((a : List ℕ) → f a ≡ g a) → ((a : List ℕ) → g a ≡ k a ∷ []) → f x ≡ [] → ⊥",
            "(rev : List ℕ → List ℕ) (app : List ℕ → List ℕ → List ℕ) (x y : List ℕ) → ((a b : List ℕ) → rev (app a b) ≡ app (rev b) (rev a)) → ((a b : List ℕ) → app a b ≡ [] → a ≡ []) → rev (app x y) ≡ [] → rev y ≡ []",
        ],
    );
}

#[test]
fn a_key_is_computed_at_a_variable_of_its_own_type() {
    let said = report(
        "own-type",
        "abbrev less : ℕ → ℕ
less zero = zero
less (suc n) = n

abbrev U : ℕ → Type 0
U zero = Path (ℕ → ℕ) (λ x. x) (λ x. x)
U (suc n) = Path ℕ 1 1

mod _ (f : Type 0 → ℕ) (Q : ℕ → ℕ → Type 0) (R : Bool → ℕ → Type 0) where
  a_path : ((m k : ℕ) → f ((s : U (suc m)) → Q (less (s 0)) k) ≤ 3) → f (U 0 → Q 0 7) ≡ 3
  a_path lem = grind (arith, lem)

  a_square : ((n : ℕ) → f ((s : (i j : 𝕀) → Bool [ i = 0 ↦ true ]) → R (not (s 0 0)) n) ≡ 3) → f ((s : (i j : 𝕀) → (ℕ → ℕ) [ i = 0 ↦ λ x. x ]) → R false 7) ≡ 3
  a_square lem = grind (arith, lem)
",
    );
    for name in ["a_path", "a_square"] {
        assert!(
            said[name].1.starts_with("grind-"),
            "{name}: {}",
            said[name].2
        );
    }
}

#[test]
fn a_function_in_a_lemmas_call_is_matched_at_a_variable() {
    proves(
        "called",
        "(arith, all-below)",
        &["(l : List ℕ) → most l < 32 → All (λ a. suc a ≤ 31 + 1) l"],
    );
}

#[test]
fn an_invariant_is_carried_along_calls_by_its_name() {
    proves(
        "invariant",
        "arith steps 100000",
        &[
            "(U : ℕ → ℕ → Type 0) (a b c d e : ℕ) → (Inv U a → Inv U b × (b ≤ a)) → (Inv U b → Inv U c × (c ≤ b)) → (Inv U c → Inv U d × (d ≤ c)) → (Inv U d → Inv U e × (e ≤ d)) → Inv U a → Inv U e",
            "(U : ℕ → ℕ → Type 0) (a b c d e : ℕ) → (Both U a → Both U b × (b ≤ a)) → (Both U b → Both U c × (c ≤ b)) → (Both U c → Both U d × (d ≤ c)) → (Both U d → Both U e × (e ≤ d)) → Both U a → Both U e",
            "(U : ℕ → ℕ → Type 0) (a b c : ℕ) → ((Both U a → Both U b) ⊎ (b ≡ a)) → (Both U b → Both U c) → Both U a → Both U c",
            // (a lemma's key may stand in a field)
            "(U : ℕ → ℕ → Type 0) (f : ℕ → ℕ) → ((x : ℕ) → Both U (f x)) → f 3 ≤ 9",
            "(P : ℕ → Type 0) (h : ℕ → ℕ) → Grows h → (((x : ℕ) × P x) → ⊥) → (n : ℕ) → P n → h n ≡ 77",
            "(g h : ℕ → ℕ) → Grows h → ((b : ℕ) → ((x : ℕ) × (x ≡ h (b + 1))) → g b ≡ 0) → (b : ℕ) → g b ≡ 0",
        ],
    );
}

#[test]
fn a_search_by_name_that_fails_leaves_the_first_attempt_its_steps() {
    let cases: String = (0..9)
        .map(|i| format!("((a{i} ≡ 0) ⊎ (a{i} ≡ 1)) → "))
        .collect();
    let dear = format!(
        "(a0 a1 a2 a3 a4 a5 a6 a7 a8 : ℕ) → {cases}(k : ℕ) → a0 + a1 + a2 + a3 + a4 + a5 + a6 + a7 + a8 ≤ 8 + k"
    );
    let text = format!(
        "t : (h g : ℕ → ℕ) → Tower h 15 → (A B : Type 0) → A ⊎ B → ((x : ℕ) → A → ({dear}) → Least g x) → (x : ℕ) → g x ≡ 0 → Least g x\nt h g w = grind arith\n"
    );
    assert_eq!(report("own-share", &text)["t"].0, "admitted");
}

#[test]
fn a_value_that_stands_at_two_types_joins_no_terms_of_them() {
    proves(
        "one-value",
        "arith",
        &[
            "(b : Bool) (x : ℕ) (y : Bool) (f : Option ℕ → Option Bool → ℕ) → b ≡ false → f (either b (some x) none) (either b (some y) none) ≡ f none none",
            "(X Y : Type 0) (b : Bool) (x : X) (y : Y) (f : Option X → Option Y → ℕ) → b ≡ true → f (either b none (some x)) (either b none (some y)) ≡ f none none",
            "(p : Option ℕ × ℕ) (q : Option Bool × ℕ) → p ≡ (none, 1) → q ≡ (none, 1) → p.1 ≡ q.1",
            "(a c : ℕ) (u : ℕ ⊎ Bool) (v : ℕ ⊎ ℕ) → u ≡ inl a → u ≡ inl c → v ≡ inl a → v ≡ inl c",
            "(b : Bool) (x : ℕ) (e : Bool) (f : ℕ) (u : ℕ ⊎ Bool) (v : ℕ ⊎ ℕ) → u ≡ either b (inl x) (inr e) → v ≡ either b (inl x) (inr f) → isLeft u ≡ isLeft v",
            "(A B : Type 0) (b : B) (x : Option A) (y : Option B) → A ≡ B → x ≡ none → y ≡ none → y ≡ some b → ⊥",
            "(l : List ℕ) (x : Option ℕ) (y z : ℕ) (g : Option ℕ → ℕ → ℕ) → x ≡ some z → y ≡ z → each (λ a. g (some y) a) l ≡ each (λ a. g x a) l",
            "(a : ℕ) (x y : Option (a ≡ a)) → x ≡ some (λ i. a) → y ≡ some refl → x ≡ y",
            "(b c d : ℕ) (w : Option (ℕ × Option ℕ)) (x : Option (ℕ × Option Bool)) → x ≡ some (c, none) → w ≡ some (b, none) → some (b, none) ≡ x → ◌≡◌ {A = Option (ℕ × Option ℕ)} (some (c, none)) (some (d, none)) → b ≡ d",
            "(f : Option ℕ → ℕ) (g : Option Bool → ℕ) (P : ℕ → Type 0) → f ≡ (λ _. 0) → g ≡ (λ _. 0) → P (f none) → P (g none)",
            "(b : Bool) (p : Option ℕ × ℕ) (q : Option Bool × ℕ) (c : ℕ) → p ≡ (none, c) → q ≡ (none, c) → pick b p.1 0 ≡ pick b q.1 0",
            "(a c : ℕ) (s t : ℕ ⊎ ℕ) (w : ℕ ⊎ Bool) (f : ℕ ⊎ ℕ → ℕ) → s ≡ inl a → t ≡ inl c → f s ≡ a → w ≡ inl a → w ≡ inl c → f s ≡ f t",
            "(a c : ℕ) (w : ℕ ⊎ Bool) (f : ℕ ⊎ ℕ → ℕ) → w ≡ inl a → w ≡ inl c → f (inl a) ≡ f (inl c)",
        ],
    );
}

#[test]
fn a_value_at_two_types_moves_at_each_by_its_own_way() {
    proves(
        "each-type",
        "arith",
        &[
            "(a b : ℕ) (s : ℕ ⊎ Bool) (f : ℕ ⊎ Bool → ℕ ⊎ ℕ → ℕ) → s ≡ inl a → s ≡ inl b → f (inl a) (inl a) ≡ f (inl b) (inl b)",
            "(a b : ℕ) (s : ℕ ⊎ ℕ) (f : ℕ ⊎ Bool → ℕ ⊎ ℕ → ℕ) → s ≡ inl a → s ≡ inl b → f (inl a) (inl a) ≡ f (inl b) (inl b)",
            "(a b : ℕ) (s : ℕ ⊎ Bool) → s ≡ inl a → s ≡ inl b → Path ((ℕ ⊎ Bool) × (ℕ ⊎ ℕ)) (inl a, inl a) (inl b, inl b)",
            "(A B : Type 0) (a b : ℕ) (s : ℕ × List A) (f : ℕ × List A → ℕ × List B → ℕ) → s ≡ (a, []) → s ≡ (b, []) → f (a, []) (a, []) ≡ f (b, []) (b, [])",
        ],
    );
}

#[test]
fn a_test_says_what_the_order_is() {
    proves(
        "compare",
        "arith",
        &[
            "(a b : ℕ) → leb a b ≡ true → a ≤ b",
            "(a b : ℕ) → a ≤ b → leb a b ≡ true",
            "(a b : ℕ) → leb a b ≡ false → b < a",
            "(a b c : ℕ) → leb a b ≡ true → leb b c ≡ true → leb a c ≡ true",
            "(n : ℕ) → leb (suc n) 0 ≡ true → ⊥",
            "(a b : ℕ) → pick (leb a b) a b ≤ b",
        ],
    );
}

#[test]
fn search_proves_a_goal_with_a_value_at_two_types_within_few_fits() {
    let text = "t : (b : Bool) (x : ℕ) (y : Bool) (f : Option ℕ → Option Bool → ℕ) (m0 m1 m2 m3 m4 m5 m6 m7 m8 : ℕ) → b ≡ false → m0 ≤ m1 → m1 ≤ m2 → m2 ≤ m3 → m3 ≤ m4 → m4 ≤ m5 → m5 ≤ m6 → m6 ≤ m7 → m7 ≤ m8 → m8 ≤ f none none → m0 ≤ f (either b (some x) none) (either b (some y) none) + 1
t b x y f m0 m1 m2 m3 m4 m5 m6 m7 m8 h h0 h1 h2 h3 h4 h5 h6 h7 h8 = search arith fits 1
";
    let said = report("two-types-fits", text);
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

#[test]
fn a_chain_of_calls_is_checked_call_by_call() {
    let each = |f: &dyn Fn(u32) -> String| (1..=16).map(f).collect::<String>();
    let nested = (1..=16).fold("s0".to_string(), |s, j| format!("(step {s} k{j})"));
    let goal = format!(
        "(s0{} : Pt) ({}: ℕ) → {}s16 ≡ {nested}",
        each(&|j| format!(" s{j}")),
        each(&|j| format!("k{j} ")),
        each(&|j| format!("s{j} ≡ step s{} k{j} → ", j - 1))
    );
    for step in [
        "record { x = pick (leb s.x s.y) (s.x + k) s.x; y = s.y + 1 }",
        "either (leb s.x s.y) (record { x = s.x + k; y = s.y }) (record { x = s.x; y = s.y + 1 })",
    ] {
        let text = format!(
            "abbrev step : Pt → ℕ → Pt\nstep s k = {step}\n\nt : {goal}\nt = grind arith steps 100000\n\nu : {goal}\nu = search arith steps 200000\n"
        );
        let said = report("chain", &text);
        assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
        assert_eq!(said["u"].0, "admitted", "{}", said["u"].2);
    }
    let text = "abbrev wide : {A : Type 0} → (A → A → A) → A → A
wide h a = let b = h a a in let c = h b b in let d = h c c in let e = h d d in let f = h e e in let g = h f f in let i = h g g in let j = h i i in let k = h j j in let l = h k k in h l l

abbrev twice : {A : Type 0} → (A → A → A) → ℕ → A → A
twice h zero a = wide h a
twice h (suc n) a = either (evenb n) (twice h n a) (twice h n a)

t : (h : ℕ → ℕ → ℕ) (x y : ℕ) → x ≡ y → twice h 40 x ≡ twice h 40 y
t = grind arith

u : (A : Type 0) (h : A → A → A) (x y : A) → x ≡ y → twice h 300 x ≡ twice h 300 y
u = grind arith
";
    let said = report("chain-twice", text);
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
    assert_eq!(said["u"].0, "admitted", "{}", said["u"].2);
}

#[test]
fn a_computation_brings_no_fact_into_a_proof() {
    let text = "abbrev keep : Bool → List ℕ → List ℕ
keep true t = t
keep false t = []

t : (x a b c d y : Bool) (u : List ℕ) → x ≡ a → a ≡ b → b ≡ c → c ≡ d → d ≡ y → keep y u ≡ u → (keep x (keep y u) ≡ keep y u → x ≡ true) → x ≡ true
t = grind arith

abbrev both : (ℕ → ℕ → ℕ) → ℕ → ℕ
both h t = h t t

abbrev tower : (ℕ → ℕ → ℕ) → ℕ → ℕ → ℕ
tower h zero x = x
tower h (suc k) x = both h (tower h k x)

u : (x a b c d y : Bool) (u r : List ℕ) (h : ℕ → ℕ → ℕ) (p q : ℕ) → (tower h 40 p ≡ tower h 40 q → x ≡ true) → (keep y u ≡ r) ⊎ (keep y u ≡ r) → x ≡ a → a ≡ b → b ≡ c → c ≡ d → d ≡ y → keep y u ≡ u → p ≡ q → keep x (keep y u) ≡ r
u = grind arith

v : (x a y : Bool) (u r : List ℕ) (h : ℕ → ℕ → ℕ) (b : ℕ → Bool) (p q : ℕ) → (x ≡ b (tower h 20 p)) ⊎ (x ≡ b (tower h 20 p)) → (keep y u ≡ r) ⊎ (keep y u ≡ r) → (p ≡ q → x ≡ a) → a ≡ y → keep y u ≡ u → p ≡ q → b (tower h 20 q) ≡ true → keep x (keep y u) ≡ r
v = grind arith
";
    let said = report("not-on-itself", text);
    for name in ["t", "u", "v"] {
        assert_eq!(said[name].0, "admitted", "{}", said[name].2);
    }
}

#[test]
fn a_name_for_a_fields_type_is_not_written_with_its_long_arguments() {
    let long = "v.p ∷ ".repeat(40);
    let steps = |tag: &str, of_items: &str| {
        let links: String = (1..=20)
            .map(|j| {
                let before = j - 1;
                format!(
                    "record C{j} : Type 0 where\n  before : C{before}\n  v : V\n  ok : Bool\n  is : ok ≡ true\n  so : (at ({long}[]) v).items ≡ either ok (0 ∷ before.v.items) before.v.items\n\n"
                )
            })
            .collect();
        let text = format!(
            "abbrev Items : ℕ → ℕ → ℕ → Type 0
Items _ _ _ = List ℕ

record V : Type 0 where
  p : ℕ
  q : ℕ
  r : ℕ
  items : {of_items}

abbrev at : List ℕ → V → V
at _ v = v

record C0 : Type 0 where
  v : V

{links}t : (c : C20) → len c.v.items ≡ len c{}.v.items + 20
t c = grind arith
",
            ".before".repeat(20)
        );
        kernel_steps(tag, &text)["t"]
    };
    let (named, plain) = (steps("named", "Items p q r"), steps("plain", "List ℕ"));
    assert!(
        named < 2 * plain,
        "kernel steps: {named} under the name, {plain} with the type written out"
    );
}

#[test]
fn a_short_name_for_a_long_type_is_written_as_the_name() {
    let each = |f: &dyn Fn(u32) -> String| (1..=40).map(f).collect::<String>();
    let text = format!(
        "abbrev Deep : Type 0
Deep = {}ℕ{}

t : (x0 {}: Deep) → {}x0 ≡ x40
t = grind arith
",
        "List (".repeat(300),
        ")".repeat(300),
        each(&|j| format!("x{j} ")),
        each(&|j| format!("x{} ≡ x{j} → ", j - 1))
    );
    let steps = kernel_steps("deep", &text)["t"];
    assert!(steps < 20_000, "kernel steps: {steps}");
}

/// A goal, or the part that is left, is a record that only another module can build.
#[test]
fn a_private_field_is_told() {
    let shut = "from Prim.Native.Nat use ℕ, ◌≤◌\n\npub record Good (a : ℕ) : Type 0 where\n  pub low : a ≤ 4\n  small : a ≤ 3\n";
    let calls = [
        "search arith",
        "grind arith",
        "grind_qf arith",
        "assumption",
    ];
    let text: String = (calls.iter().enumerate())
        .map(|(n, call)| {
            format!("whole{n} : (a : ℕ) → a ≤ 3 → Good a\nwhole{n} a h = {call}\n\npart{n} : (a : ℕ) → a ≤ 3 → (a ≤ 3) × Good a\npart{n} a h = {call}\n\n")
        })
        .collect();
    let text = format!("mod Shut\nfrom scratch.Shut use Good\n{HEAD}{text}");
    let out = run("shut", &[("Lib.antt", &text), ("Shut.antt", shut)]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let all = doc["declarations"].as_array().expect("declarations").iter();
    let told = "The field `small` of the record `Good` is private to another module";
    let once = |d: &&serde_json::Value| {
        let said = d["errors"][0]["message"].as_str().unwrap_or_default();
        said.matches(told).count() == 1
    };
    let said = all.filter(once);
    assert_eq!(said.count(), 2 * calls.len());
}

/// A hypothesis of a record that only another module can open fits a lemma's premise whole.
#[test]
fn a_record_with_a_private_field_is_a_key() {
    let shut = "from Prim.Native.Nat use ℕ, ◌≤◌\n\npub record Good (a : ℕ) : Type 0 where\n  small : a ≤ 3\n";
    let text = "record In (a : ℕ) : Type 0 where
  out : Good a

bare : (s : ℕ → ℕ) → ((x : ℕ) → Good (s x) → x < 3) → (x : ℕ) → Good (s x) → x < 4
bare = grind

inside : (s : ℕ → ℕ) → ((x : ℕ) → In (s x) → x < 3) → (x : ℕ) → In (s x) → x < 4
inside = grind
";
    let text = format!("mod Shut\nfrom scratch.Shut use Good\n{HEAD}{text}");
    let out = run("key", &[("Lib.antt", &text), ("Shut.antt", shut)]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let mut all = doc["declarations"].as_array().expect("declarations").iter();
    assert_eq!(all.find(|d| d["status"] != "admitted"), None);
}

/// What the text's terms compute to may show such a field, but nothing is made up or taken apart by it.
#[test]
fn a_private_field_is_neither_written_nor_opened() {
    let shut = "from Prim.Native.Nat use ℕ, ◌<◌

pub record Box : Type 0 where
  n : ℕ

abbrev pub peek : Box → ℕ
peek b = b.n

abbrev pub mk : ℕ → Box
mk a = record { n = a }

pub record Low : Type 0 where
  pub v : ℕ
  lt : v < 8

abbrev pub low : (a : ℕ) → a < 8 → Low
low a p = record { v = a; lt = p }
";
    let refused = [
        "(P : ℕ → Type 0) → ((b : Box) → P (peek b)) → (a : ℕ) → P a",
        "(a b : ℕ) (p : a < 8) (q : b < 8) → a ≡ b → low a p ≡ low b q",
        "(l m : Low) → l.v ≡ m.v → l ≡ m",
        "(p q : Box) → peek p ≡ peek q → p ≡ q",
        "(g : Box → ℕ) (p q : Box) → peek p ≡ peek q → g p ≡ g q",
        "(a : ℕ) → (b : Box) × (peek b ≡ a)",
        "(a : ℕ) → a < 8 → Low",
        "(l : Low) → l.v < 8",
    ];
    let proved = [
        "(p q : Box) → p ≡ q → peek p ≡ peek q",
        "(a b : ℕ) → a ≡ b → mk a ≡ mk b",
        "(p : Box) (a : ℕ) → p ≡ mk a → peek p ≡ a",
        "(a : ℕ) (p q : a < 8) (g : Low → ℕ) → g (low a p) ≡ g (low a q)",
    ];
    let each = |(i, goal)| format!("g{i} : {goal}\ng{i} = grind le_prop\n\n");
    let goals = String::from_iter(refused.iter().chain(&proved).enumerate().map(each));
    let uses =
        "mod Shut\nfrom scratch.Shut use Box, peek, mk, Low, low\nfrom native.Bridge use le_prop\n";
    let text = format!("{uses}{HEAD}{goals}");
    let out = run("private", &[("Lib.antt", &text), ("Shut.antt", shut)]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let all = doc["declarations"].as_array().expect("declarations");
    for (i, goal) in refused.iter().chain(&proved).enumerate() {
        let it = all
            .iter()
            .find(|d| d["name"] == format!("g{i}"))
            .expect(goal);
        assert_eq!(it["status"] == "admitted", i >= refused.len(), "{goal}");
    }
}

/// The proof would name a level that no term may write. The call checks its proof, so the next call of a row has its turn.
#[test]
fn a_proof_that_does_not_check_is_refused_in_grinds_words() {
    let said = report(
        "unwritable-level",
        "data D {a} : Type 0 where
  c : D
  d : D → D

abbrev D1 {a} : Type 0
D1 = D {a + 16777216}

abbrev g {a} : D {a} → ℕ
g c = zero
g (d x) = suc (g x)

abbrev g1 {a} : D1 {a} → ℕ
g1 x = g {a + 16777216} x

axiom step : (x y : D1 {1}) → x ≡ d y → g1 {1} x ≡ suc (g1 {1} y)

alone : (x y : D1 {1}) → x ≡ d y → g1 {1} x ≡ suc (g1 {1} y)
alone = grind arith

ground : (x y : D1 {1}) → x ≡ d y → g1 {1} x ≡ suc (g1 {1} y)
ground = grind_qf arith

row : (x y : D1 {1}) → x ≡ d y → g1 {1} x ≡ suc (g1 {1} y)
row = first_of (grind arith, assumption step)
",
    );
    for name in ["alone", "ground"] {
        assert_eq!(said[name].1, "grind-proof-is-ill-typed", "{}", said[name].2);
    }
    assert_eq!(said["row"].0, "admitted", "{}", said["row"].2);
}

#[test]
fn a_record_moves_under_a_type_that_names_its_fields() {
    let said = report(
        "moves",
        "axiom Cmd : ℕ → ℕ → Type 0
axiom cmd : (a b : ℕ) → Cmd a b
axiom run : (s : Pt) → Cmd s.x s.y → ℕ

mod _ (s u : Pt) (p : s.x ≡ u.x) (q : s.y ≡ u.y) where
  searched : run s (cmd s.x s.y) ≡ run u (cmd u.x u.y)
  searched = grind

  decided : run s (cmd s.x s.y) ≡ run u (cmd u.x u.y)
  decided = grind_qf
",
    );
    for name in ["searched", "decided"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// The call gives no ill-typed proof, so the next call of the list has its turn.
#[test]
fn a_goal_with_no_well_typed_line_is_refused_in_grinds_words() {
    let goal = "(t : (f : ℕ → ℕ) → ex (f 0)) (g : ℕ → ℕ) → ◌≡◌ {A = ℕ → ℕ} (λ x. 0) (λ x. x) → g (t (λ x. 0)) ≡ g (t (λ x. x))";
    let said = report(
        "ill-typed-left",
        &format!(
            "next : {goal}
next = first_of (grind arith, cc)

out : ◌≡◌ {{A = ℕ → ℕ}} (λ x. 0) (λ x. x) → (a b : ℕ) → a ≡ b
out e a b = let n : 0 ≡ 1 = ap (λ (f : ℕ → ℕ). f 1) e in omega (arith, n)

passed : {goal}
passed t g e = first_of (grind arith, search out)

beside : ({goal}) × (1 ≤ 2)
beside = (grind arith, omega arith)

searched : {goal}
searched = search arith
"
        ),
    );
    assert_eq!(said["next"].1, "grind-not-looked-into");
    assert_eq!(said["passed"].0, "admitted", "{}", said["passed"].2);
    assert_eq!(said["beside"].1, "grind-not-looked-into");
    assert_eq!(said["searched"].1, "search-no-proof");
}

/// The check of `grind_qf`'s proof fails for what `late` computes to, and `search` gives the term. After an edit of `late` the first proof holds, so a check over the cache must not keep
/// the second.
#[test]
fn what_a_call_read_for_a_refusal_holds_the_cached_term() {
    let late = |body: &str| {
        format!(
            "from Prim.Native.Nat use ℕ, zero, suc, ◌+◌\nfrom std.Bool use Bool, true, false, ◌&&◌\n\nabbrev is0 : ℕ → Bool\nis0 zero = true\nis0 (suc n) = false\n\nabbrev pub dear : ℕ → ℕ → Bool\ndear zero n = true\ndear (suc k) n = dear k (n + n) && dear k (suc (n + n))\n\nabbrev pub late : ℕ → Bool\nlate n = {body}\n"
        )
    };
    let goal = "g (t (λ x. 0)) ≡ g (t (λ x. x))";
    let same = "◌≡◌ {A = ℕ → ℕ} (λ x. 0) (λ x. x)";
    let verdict = |body: &str| {
        let door = format!(
            "from Prim.Native.Nat use ℕ
from std.Path use ◌≡◌
from std.Bool use Bool, ◌&&◌
from Prim.Native.Nat.Arith use arith
from scratch.ReadLate use dear, late

abbrev both : ℕ → Bool
both n = dear 3 n && late n

pub H : Bool → Type 0
H b = ℕ

t : (f : ℕ → ℕ) → H (both (f 0))
unfolding H
t f = 0

g : H (both 0) → ℕ
g x = 0

out : {goal}
unfolding g
out = λ i. 0

door : {same} → {goal}
door e = first_of (grind_qf arith steps 400000, search (out))

chk : (e : {same}) → Id ({goal}) (door e) out
unfolding door
chk e = refl
"
        );
        let top = "mod ReadLate\nmod LeftDoor\npub from scratch.LeftDoor use H\n";
        let (late, door) = (("ReadLate.antt", &*late(body)), ("LeftDoor.antt", &*door));
        let out = run("read-late", &[("Lib.antt", top), late, door]);
        let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
        doc["verdict"].as_str().expect("a verdict").to_string()
    };
    for before in ["is0 n", "is0 (n + n)"] {
        assert_eq!(verdict(before), "accepted");
        assert_eq!(verdict("true"), "rejected:user", "{before}");
    }
}

#[test]
fn a_table_of_tests_is_checked_row_by_row() {
    let each = |n: u32, f: &dyn Fn(u32) -> String| (1..=n).map(f).collect::<String>();
    let word = |j: u32| format!("(same w ({j} ∷ {j} ∷ []))");
    let text = format!(
        "same : List ℕ → List ℕ → Bool
same a b = true

abbrev first : List (Bool × ℕ) → Option ℕ
first [] = none
first ((true, v) ∷ r) = some v
first ((false, v) ∷ r) = first r

record R0 (w : List ℕ) : Type 0 where
  start : ℕ

{}t : (w : List ℕ) → R30 w → same w [] ≡ true → first ({}(same w [], 0) ∷ []) ≡ some 0
t = grind arith
",
        each(30, &|j| format!(
            "record R{j} (w : List ℕ) : Type 0 where\n  before : R{} w\n  r : Bool\n  is : r ≡ {}\n  no : r ≡ false\n\n",
            j - 1,
            word(j)
        )),
        each(30, &|j| format!("({}, {j}) ∷ ", word(j)))
    );
    let steps = kernel_steps("table", &text)["t"];
    assert!(steps < 100_000, "{steps}");
}

#[test]
fn far_records_are_not_opened_if_the_near_ones_prove_the_goal() {
    let level = |j: u32| {
        format!(
            "record R{j} : Type 0 where\n  before : R{}\n  a : ℕ\n  b : Bool\n  is : pick b a 1 ≡ idle {}\n\n",
            j - 1,
            10_000 + j
        )
    };
    let text = format!(
        "abbrev idle : ℕ → ℕ
idle zero = 1
idle (suc n) = idle n

record R0 : Type 0 where
  start : ℕ

{}near : (c : R40) → c.a ≤ 1 → pick c.b c.a 0 ≤ 1
near = grind arith steps 400000

farther : (c : R10) → pick (c{far}).b (c{far}).a 1 ≤ 1
farther = grind arith

abbrev big : ℕ
big = idle 70001

abbrev bigger : ℕ
bigger = idle 70002

record S0 (x : ℕ) : Type 0 where
  mid : x ≤ 9

record S1 (x : ℕ) : Type 0 where
  before : S0 x
  is : big ≡ 1

record S2 (x : ℕ) : Type 0 where
  before : S1 x
  is : bigger ≡ 1
  either : x ≤ 3 ⊎ x ≤ 5

twice : (x : ℕ) (c : S2 x) → ℕ → x ≤ 9
twice x c zero = grind arith
twice x c (suc n) = grind arith

beside : (x : ℕ) (c : S2 x) → (x ≤ 9) × (ℕ → ℕ)
beside = λ x c. (grind arith, λ n. elim n [ zero ↦ 0 | suc zero ↦ 1 | suc (suc m) ↦ m ])
",
        (1..=40).map(level).collect::<String>(),
        far = ".before".repeat(9)
    );
    let said = report("near", &text);
    for name in ["near", "farther", "twice", "beside"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn opening_many_terms_counts_even_where_it_takes_few_steps() {
    let level = |j: u32| {
        let fields = (0..4).map(|k| format!("  p{k} : Pt\n  e{k} : g (p{k}).x ≡ (p{k}).y\n"));
        let fields: String = fields.collect();
        format!(
            "record R{j} (g : ℕ → ℕ) : Type 0 where\n  before : R{} g\n  b : Bool\n{fields}\n",
            j - 1
        )
    };
    let text = format!(
        "record R0 (g : ℕ → ℕ) : Type 0 where
  start : ℕ

{}t : (g : ℕ → ℕ) (c : R200 g) → pick c.b 1 0 ≤ 1
t g c = grind arith steps 400000
",
        (1..=200).map(level).collect::<String>()
    );
    let said = report("many-records", &text);
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

#[test]
fn a_failed_early_try_leaves_nothing_behind() {
    let goal = |k: usize| {
        let far = format!("f {}a{}", "(s ".repeat(k), ")".repeat(k));
        format!(
            "record Far{k} (f s : ℕ → ℕ) (a w : ℕ) : Type 0 where
  e : {far} ≡ 7
  q : (n : ℕ) → f n ≤ w + 1

record Mid{k} (f s : ℕ → ℕ) (a w : ℕ) : Type 0 where
  before : Far{k} f s a w

record Near{k} (f s p : ℕ → ℕ) (a w : ℕ) : Type 0 where
  before : Mid{k} f s a w
  is : idle 3100{k} ≡ 1
  step : (n : ℕ) → f n + p n ≤ f (s n)
  start : f a ≤ 9
  low : (n : ℕ) → f n ≡ 7 → 5 ≤ p n

t{k} : (f s p : ℕ → ℕ) (a w : ℕ) (c : Near{k} f s p a w) → 11 ≤ w
t{k} f s p a w c = grind arith

"
        )
    };
    let idle = "abbrev idle : ℕ → ℕ\nidle zero = 1\nidle (suc n) = idle n\n\n";
    let tree = (1..=14).map(|i| {
        let j = i - 1;
        format!("record A{i} (n : ℕ) : Type 0 where\n  l : A{j} n\n  r : A{j} (suc n)\n\n")
    });
    let wide = format!(
        "record A0 (n : ℕ) : Type 0 where
  x : ℕ
  y : ℕ

{}record Wide (h : ℕ → ℕ) (n : ℕ) : Type 0 where
  tree : A14 n
  last : h n ≤ h n

record L0 (f : ℕ → ℕ) (a w : ℕ) : Type 0 where
  e : f a ≡ 7
  q : (n : ℕ) → f n ≡ 7 → f n ≡ w

record L1 (f : ℕ → ℕ) (a w : ℕ) : Type 0 where
  before : L0 f a w

record L2 (f h : ℕ → ℕ) (a w : ℕ) : Type 0 where
  before : L1 f a w
  is : idle 30000 ≡ 1
  long-to-read : (n : ℕ) → h n ≤ 1000 → Wide h n

wide : (f h : ℕ → ℕ) (a w : ℕ) (c : L2 f h a w) → w ≡ 7
wide f h a w c = grind arith
",
        tree.collect::<String>()
    );
    let said = report("left-over", &format!("{idle}{}{}{wide}", goal(4), goal(5)));
    for name in ["t4", "t5", "wide"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn a_chain_of_opened_records_is_tried_in_other_ways() {
    let many = |line: &dyn Fn(u32) -> String| (0..70).map(line).collect::<String>();
    let link = |name: &str, j: u32, fields: &str| {
        let before = format!("  before : {name}{} f g s\n  open before use *\n", j - 1);
        format!("record {name}{j} (f g s : ℕ → ℕ) : Type 0 where\n{before}{fields}\n")
    };
    let text = [
        format!(
            "record A0 (f g s : ℕ → ℕ) : Type 0 where\n  on : (n : ℕ) → g n ≤ g (s n)\n{}\n",
            many(&|i| format!("  e{i} : g {i} ≤ 9\n"))
        ),
        link(
            "A",
            1,
            "  one : (n : ℕ) → f n ≡ f (s (s n)) + 1\n  two : (n : ℕ) → 3 ≤ f (s n)\n",
        ),
        "newest : (f g s : ℕ → ℕ) (c : A1 f g s) → 4 ≤ f 0\nnewest f g s c = grind arith\n\n"
            .into(),
        "split : (f g s : ℕ → ℕ) (c : A1 f g s) (p : Bool) → 4 ≤ pick p (f 0) (f 0)\nsplit f g s c p = grind arith\n\n"
            .into(),
        "record B0 (f g s : ℕ → ℕ) : Type 0 where\n  low : f 0 ≤ 2\n\n".into(),
        link(
            "B",
            1,
            &many(&|i| format!("  b{i} : Bool\n  e{i} : pick b{i} 1 2 ≤ g {i}\n")),
        ),
        (2..5).map(|j| link("B", j, "")).collect(),
        link(
            "B",
            5,
            "  u : ℕ → Bool\n  y : ℕ\n  is : pick (u (s (s (s (s (s (s (s (s 0))))))))) (f 0) 1 ≡ y\n",
        ),
        "nearest : (f g s : ℕ → ℕ) (c : B5 f g s) → c.y ≤ 2\nnearest f g s c = grind arith\n"
            .into(),
        "
abbrev idle : ℕ → ℕ
idle zero = 1
idle (suc n) = idle n

record C0 (x : ℕ) : Type 0 where
  low : x ≤ 2

record C1 (x : ℕ) : Type 0 where
  before : C0 x
  open before use *
  slow : idle 12000 ≡ 1

record C2 (x : ℕ) : Type 0 where
  c1 : C1 x
  open c1 use *

record C3 (x : ℕ) : Type 0 where
  c2 : C2 x
  open c2 use *

record C4 (x : ℕ) : Type 0 where
  c3 : C3 x
  open c3 use *

record C5 (x : ℕ) : Type 0 where
  c4 : C4 x
  open c4 use *

spent : (x : ℕ) → C5 x → x ≤ 3
spent x c = grind arith steps 40000

H : ℕ → Type 0
H n = n ≡ n

other : (f : ℕ → ℕ) → H (f 0)
unfolding H
other f = refl

from-4 : (n : ℕ) → 4 ≤ n → H n
unfolding H
from-4 n _ = refl

twice : (f g s : ℕ → ℕ) (c : A1 f g s) → idle 3000 ≡ 1 → Bool → H (f 0)
twice f g s c u true = first_of (grind (arith, from-4) steps 10000, search (arith, other))
twice f g s c u false = first_of (grind (arith, from-4) steps 10000, search (arith, other))
"
        .into(),
    ];
    let said = report("chains", &text.concat());
    for name in ["newest", "split", "nearest", "spent", "twice"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn products_follow_the_order_of_their_factors() {
    let said = report(
        "products",
        "share : (a p : ℕ) → p ≤ 100 → a * p / 100 ≤ a
share = grind arith

cell : (x y w h n : ℕ) → x < w → y < h → n ≡ w * h → y * w + x < n
cell = grind arith

cube : (x y z w h d : ℕ) → x < w → y < h → z < d → (z * h + y) * w + x < d * h * w
cube = grind arith

fits : (a b : ℕ) → a < 65536 → b < 65536 → a * b < 4294967296
fits = grind arith

above : (x y : ℕ) → 0 < x → y ≤ x * y
above = grind arith

cancel : (a b c : ℕ) → 0 < c → a * c ≤ b * c → a ≤ b
cancel = grind arith

back : (a b : ℕ) → 0 < b → a * b / b ≡ a
back = grind arith

both : (a b c d : ℕ) → a ≤ b → c ≤ d → a * c ≤ b * d
both = grind arith

root : (r lo hi : ℕ) → lo * lo ≤ r → r < hi * hi → lo < hi
root = grind arith

over : (a b : ℕ) → a ≤ 10 → a * b ≤ 9 * b
over = grind arith

asked : (x y w h : ℕ) → x < w → y < h → y * w + x < w * h
asked = search arith

data R : ℕ → ℕ → Type 0 where
  r0 : (n : ℕ) → R n n
  r1 : (n m : ℕ) → R n m → R n (suc m)

later : (f g : ℕ → ℕ) (a b c d e : ℕ) → ((n m : ℕ) → R n m → f n ≤ g m) → a < b → a * c < b * d → c * d ≤ a * e → 0 < c → 0 < d → b * e / c ≡ a * d + c % d → (c ≤ d) ⊎ (d < c) → (f a ≤ g (suc (suc a))) × (f a ≤ g (suc a))
later f g a b c d e l p q r s t u v = search (arith, l, r0, r1) steps 40000

abbrev idle : ℕ → ℕ
idle zero = 1
idle (suc n) = idle n

H : ℕ → Type 0
H n = n ≡ n

cheap : (x y m : ℕ) → x ≤ m → H (m * y)
unfolding H
cheap x y m p = refl

slow : (p q y : ℕ) → idle 96000 ≡ 1 → idle 9000 ≡ 1 → H ((p + q) * y)
unfolding H
slow p q y _ _ = refl

twice : (x y m : ℕ) → x ≤ m → 1 ≤ x * y → Bool → H (m * y)
twice x y m p o true = first_of (grind (arith, slow), search (arith, cheap))
twice x y m p o false = first_of (grind (arith, slow), search (arith, cheap))

slower : (p q y : ℕ) → idle 20000 ≡ 1 → H ((p + q) * y)
unfolding H
slower p q y _ = refl

late : (x y m : ℕ) → x ≤ m → 1 ≤ x * y → idle 990000 ≡ 1 → Bool → H (m * y)
late x y m p o u true = first_of (grind (arith, slower), search (arith, cheap))
late x y m p o u false = cheap x y m p
",
    );
    let proved = [
        "share", "cell", "cube", "fits", "above", "cancel", "back", "both", "root", "asked",
        "later", "twice", "late",
    ];
    for name in proved {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["over"].0, "rejected");
}

#[test]
fn a_quotient_by_an_unknown_follows_its_order() {
    let said = report(
        "quotients",
        "small : (x n : ℕ) → x < n → x % n ≡ x
small = grind arith

once_more : (x n : ℕ) → 0 < n → (x + n) % n ≡ x % n
once_more = grind arith

column : (i b j : ℕ) → j < b → (i * b + j) % b ≡ j
column = grind arith

wrapped : (h i c : ℕ) → h < c → i < c → c ≤ h + i → (h + i) % c ≡ h + i - c
wrapped = grind arith

twice : (x n : ℕ) → 0 < n → (x % n) % n ≡ x % n
twice = grind arith

ring : (h i j c : ℕ) → h < c → i < c → j < c → (h + i) % c ≡ (h + j) % c → i ≡ j
ring = grind arith

any : (x n : ℕ) → x % n ≡ x
any = grind arith

wide_ring : (h i j c : ℕ) → h < c → i ≤ c → j < c → (h + i) % c ≡ (h + j) % c → i ≡ j
wide_ring = grind arith
",
    );
    for name in ["small", "once_more", "column", "wrapped", "twice", "ring"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    for name in ["any", "wide_ring"] {
        assert_eq!(said[name].0, "rejected", "{name}");
    }
}

#[test]
fn a_hypothesis_is_taken_where_no_term_shows_its_variables() {
    let said = report(
        "at-last",
        "abbrev Tag : List ℕ → ℕ → Type 0
Tag text n = (n < 128) × (text ≡ n ∷ [])

abbrev read : List ℕ → ℕ → ℕ → ℕ
read [] _ d = d
read (a ∷ _) zero d = a
read (_ ∷ l) (suc i) d = read l i d

abbrev Within : List ℕ → ℕ → ℕ → Type 0
Within l i k = (d : ℕ) → (read l i d ≤ k) × (k ≤ read l i d + 9)

abbrev Divides : ℕ → ℕ → Type 0
Divides d x = (k : ℕ) × (x ≡ k * d)

one_point : (t : ℕ) → ((n : ℕ) → n ≡ t → n < 128) → t < 200
one_point = grind arith

under_a_constructor : (s t : List ℕ) (x : ℕ) → s ≡ t → ((n : ℕ) → Tag s n → ⊥) → Tag t x → ⊥
under_a_constructor = grind arith

equal_numbers : (l : List ℕ) (n k i : ℕ) → (Within l n k → ⊥) → i ≤ n → n ≤ i → Within l i k → ⊥
equal_numbers = grind arith

lower_bound : (a c lo hi : ℕ) → ((k : ℕ) → a ≤ k → k < 10 → c ≤ k → (lo ≤ k) × (k < hi)) → a ≡ 0 → c ≡ 5 → lo < hi
lower_bound = grind arith

upper_bound : (n : ℕ) → ((k : ℕ) → k < n → k + 1 < n) → n ≡ 0
upper_bound = grind arith

each : (l : List ℕ) (r : ℕ) → l ≡ 3 ∷ 1 ∷ 8 ∷ 5 ∷ [] → r < len l → ((k : ℕ) → k < len l → get l k ≤ get l r) → r ≡ 2
each = grind arith

any_default : (l : List ℕ) (n : ℕ) → ((k : ℕ) (c : Color) → k < len l → (j : ℕ) × (j < n)) → 0 < len l → 0 < n
any_default = grind arith

witness : (a b : ℕ) → a < b → (k : ℕ) × (a ≤ k) × (k < b)
witness = grind arith

in_a_premise : (x y : ℕ) (P : ℕ → Type 0) → y ≡ 0 → ((d : ℕ) → Divides d x → Divides d y → P d) → P x
in_a_premise = grind arith

other_point : (t : ℕ) → ((n : ℕ) → n ≡ t + 1 → n < 128) → t < 126
other_point = grind arith

empty_range : (n : ℕ) → ((k : ℕ) → k < n → 3 ≤ k) → n ≡ 1
empty_range = grind arith

no_witness : (a b : ℕ) → a ≤ b → (k : ℕ) × (a ≤ k) × (k < b)
no_witness = grind arith
",
    );
    let refused = ["other_point", "empty_range", "no_witness"];
    for (name, (status, _, words)) in said.iter().filter(|d| !HEAD.contains(d.0.as_str())) {
        let expected = match refused.contains(&name.as_str()) {
            true => "rejected",
            false => "admitted",
        };
        assert_eq!(status, expected, "{name}: {words}");
    }
}

/// At a bound of the hypothesis the first call computes `ack 7 7`; in `found` it finds 2. The last call of `beside` needs its last search, after three such calls.
#[test]
fn the_last_search_takes_nothing_from_a_later_call() {
    let text = "abbrev iter : (ℕ → ℕ) → ℕ → ℕ → ℕ
iter f zero x = x
iter f (suc n) x = f (iter f n x)

abbrev ack : ℕ → ℕ → ℕ
ack zero = λ n. suc n
ack (suc m) = λ n. iter (ack m) (suc n) 1

hidden : ℕ → ℕ
hidden x = x

hidden_is : (x : ℕ) → hidden x ≡ x
unfolding hidden
hidden_is x = refl

second : (x : ℕ) (g : ℕ → ℕ) → ((n : ℕ) → g n ≡ ack n n) → ((k : ℕ) → k < 8 → k ≤ g k) → x ≤ hidden x
second = first_of (grind arith, grind (arith, hidden_is))

alone : (x : ℕ) (g : ℕ → ℕ) → ((n : ℕ) → g n ≡ ack n n) → ((k : ℕ) → k < 8 → k ≤ g k) → x ≤ hidden x
alone = grind arith

abbrev Heavy : ℕ → Type 0
Heavy x = (g : ℕ → ℕ) → ((n : ℕ) → g n ≡ ack n n) → ((k : ℕ) → k < 8 → k ≤ g k) → x ≤ hidden x

beside : (x t : ℕ) → Heavy x × Heavy x × Heavy x × (((n : ℕ) → n ≡ t → n < 128) → t ≤ 200)
beside x t =
  ( first_of (grind arith, grind (arith, hidden_is))
  , first_of (grind arith, grind (arith, hidden_is))
  , first_of (grind arith, grind (arith, hidden_is))
  , grind arith )

other : ℕ
other = 0

in_place : (x : ℕ) → Heavy x
in_place x = unfold other in first_of (grind arith, grind (arith, hidden_is))

checked_after : (x n : ℕ) → Heavy x × Heavy x × Heavy x × (n + 1 ≤ n)
checked_after x n = unfold other in
  ( first_of (grind arith, grind (arith, hidden_is))
  , first_of (grind arith, grind (arith, hidden_is))
  , first_of (grind arith, grind (arith, hidden_is))
  , grind arith )

abbrev five : (n : ℕ) × (2 ≤ n) × (n < 9)
five = (5, omega arith, omega arith)

abbrev found : (n : ℕ) × (2 ≤ n) × (n < 9)
found = first_of (grind arith, grind (arith, five))

found_two : found.0 ≡ 2
found_two = refl
";
    let said = report("last-search", text);
    for name in ["found_two", "second", "beside", "in_place"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(
        said["alone"].1, "grind-not-looked-into",
        "{}",
        said["alone"].2
    );
    assert_eq!(said["checked_after"].1, "grind-goal-fails");
    let files = [("Lib.antt", &*format!("{HEAD}{text}"))];
    let for_the_editor = run_as("tokens", "last-search-tokens", &files).stdout;
    let for_the_editor = String::from_utf8_lossy(&for_the_editor);
    assert!(for_the_editor.contains("found_two") && !for_the_editor.contains("shows no types"));
}

/// The first call comes to the value 7 for `x`, and its check of that value computes `ack 7 7`.
#[test]
fn the_check_of_values_takes_nothing_from_a_later_call() {
    let goal = "(x : ℕ) → 7 ≤ x → x ≤ iter suc (ack x x) x";
    let text = format!(
        "abbrev iter : (ℕ → ℕ) → ℕ → ℕ → ℕ
iter f zero x = x
iter f (suc n) x = f (iter f n x)

abbrev ack : ℕ → ℕ → ℕ
ack zero = λ n. suc n
ack (suc m) = λ n. iter (ack m) (suc n) 1

grows : (n x : ℕ) → x ≤ iter suc n x
grows zero x = omega arith
grows (suc n) x = omega (arith, grows n x)

second : {goal}
second = first_of (grind arith, grind (arith, grows))

other : ℕ
other = 0

in_place : {goal}
in_place = unfold other in first_of (grind arith, grind (arith, grows))

by_search : {goal}
by_search = first_of (search arith, grind (arith, grows))

alone : {goal}
alone = grind arith

later : (x k y : ℕ) → 7 ≤ x → y ≡ ack x x → 0 < 2 ^ k
later = grind arith

looked : (x y : ℕ) → 7 ≤ x → y ≡ ack x x → (g : ℕ → ℕ) → ((x : ℕ) → (n : ℕ) × (n ≡ g x) × (x < n)) → (a : ℕ) → a < g a
looked = grind arith
"
    );
    let said = report("long-check", &text);
    for name in ["second", "in_place", "by_search", "later", "looked"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["alone"].1, "grind-count-met", "{}", said["alone"].2);
}

/// The hypothesis computes `ack 7 7`; `ack 3 6` takes 330,000 steps.
#[test]
fn one_computation_does_not_run_far_past_the_steps() {
    let goal = "(x : ℕ) (f : ℕ → ℕ) → f (ack 7 7) ≤ x → x ≤ x + 1";
    let text = format!(
        "abbrev iter : (ℕ → ℕ) → ℕ → ℕ → ℕ
iter f zero x = x
iter f (suc n) x = f (iter f n x)

abbrev ack : ℕ → ℕ → ℕ
ack zero = λ n. suc n
ack (suc m) = λ n. iter (ack m) (suc n) 1

by_grind_qf : {goal}
by_grind_qf = grind_qf arith steps 1000

by_grind : {goal}
by_grind = grind arith steps 1000

later : {goal}
later = first_of (grind_qf arith steps 1000, grind arith steps 1000, omega arith)

needed : (x : ℕ) → x + ack 3 6 ≡ 509 + x
needed = grind_qf arith steps 400000

record First (f : ℕ → ℕ) : Type 0 where
  low : f 0 ≤ 9

record Next (f g : ℕ → ℕ) : Type 0 where
  before : First f
  open before use *
  long : g (ack 7 7) ≤ 9

-- the searches over the chain meet it again
chained : (f g : ℕ → ℕ) → Next f g → f 0 ≤ 9
chained = first_of (grind arith steps 100000, omega arith)
"
    );
    let said = report("runs-on", &text);
    for name in ["by_grind_qf", "by_grind"] {
        assert_eq!(said[name].1, "grind-count-met", "{}", said[name].2);
    }
    assert_eq!(said["needed"].0, "admitted", "{}", said["needed"].2);
    let steps = steps_of("elaboration", "runs-on-steps", &text);
    for name in ["later", "chained"] {
        let took = steps.get(name).expect("it is admitted");
        assert!(*took < 2_300_000, "{name}: {took}");
    }
}

#[test]
fn a_relation_is_used_by_its_constructors() {
    let said = report(
        "relations",
        "data Steps (R : ℕ → ℕ → Type 0) : ℕ → ℕ → Type 0 where
  done : (a : ℕ) → Steps R a a
  more : (a b c : ℕ) → Steps R a b → R b c → Steps R a c

data Even : ℕ → Type 0 where
  start : Even 0
  next : (n : ℕ) → Even n → Even (n + 2)

data Fits : List ℕ → List ℕ → Type 0 where
  empty : Fits [] []
  same : (c : ℕ) (p s : List ℕ) → 0 < c → Fits p s → Fits (c ∷ p) (c ∷ s)
  any : (c : ℕ) (p s : List ℕ) → Fits p s → Fits (0 ∷ p) (c ∷ s)

data Cells : ℕ → Type 0 where
  no_cell : Cells 0
  cell : (n : ℕ) → Cells n → Cells (suc n)

data Bare : (n : ℕ) → Cells n → Type 0 where
  bare : Bare 0 no_cell

Near : ℕ → ℕ → Type 0
Near a b = a < b

Near-trans : (a b c : ℕ) → Near a b → Near b c → Near a c
unfolding Near
Near-trans a b c p q = omega arith

abbrev sum_to : ℕ → ℕ
sum_to zero = 0
sum_to (suc n) = sum_to n + suc n

built : (R : ℕ → ℕ → Type 0) (a b c d : ℕ) → Steps R a b → R b c → c ≡ d → Steps R a d
built = grind (arith, done, more)

searched : (R : ℕ → ℕ → Type 0) (a b c : ℕ) → a ≤ b → b ≤ c → c ≤ a → Steps R a (b + c - a)
searched = search (arith, done)

stuck : (R : ℕ → ℕ → Type 0) (a b : ℕ) → ((x y : ℕ) → R x y → ⊥) → Steps R a b → a ≡ b
stuck = grind arith

odd : Even 3 → ⊥
odd = grind arith

before : (n : ℕ) → Even (n + 2) → Even n
before = grind arith

tails : (p s : List ℕ) (a b : ℕ) → Fits (a ∷ p) (b ∷ s) → Fits p s
tails = grind arith

unlike : (p s t : List ℕ) (a b : ℕ) → t ≡ b ∷ s → 0 < a → (a ≡ b → ⊥) → Fits (a ∷ p) t → ⊥
unlike = grind arith

forward : (a b c : ℕ) → Near a b → Near b c → (d : ℕ) × Near a d × (c ≤ d)
forward = grind (arith, Near-trans)

unrolled : (h : ℕ) → 0 < h → sum_to h ≡ sum_to (h - 1) + h
unrolled = grind arith

either : (h : ℕ) → h ≤ sum_to h
either = grind arith

heads : (p s : List ℕ) (a b : ℕ) → Fits (a ∷ p) (b ∷ s) → a ≡ b
heads = grind arith

successor : (n : ℕ) → Even n → Even (n + 1)
successor = grind (arith, start, next)

dependent : (n : ℕ) (r : Cells n) → Bare n r → n ≡ 1
dependent = grind arith
",
    );
    let refused = ["heads", "successor", "dependent"];
    for (name, (status, _, words)) in said.iter().filter(|d| !HEAD.contains(d.0.as_str())) {
        let expected = match refused.contains(&name.as_str()) {
            true => "rejected",
            false => "admitted",
        };
        assert_eq!(status, expected, "{name}: {words}");
    }
}

#[test]
fn a_long_row_of_shared_tests_stays_cheap_for_the_kernel() {
    let lets: String = (0..40)
        .map(|k| {
            format!(
                "let b{} : Bool = either (b{k} && y) true (b{k} && x) in ",
                k + 1
            )
        })
        .collect();
    let text = format!(
        "abbrev run : Bool → Bool → Bool
run x y = let b0 : Bool = x in {lets}b40

t : (x y : Bool) → run x y ≡ true → x ≡ true
t x y h = grind_qf arith
"
    );
    let steps = kernel_steps("shared-tests", &text);
    assert!(steps.get("t").is_some_and(|n| *n < 300_000), "{steps:?}");
}

#[test]
fn the_cases_of_a_match_are_looked_at_only_at_plain_data() {
    let text = "data T : Bool → Type 0 where
  at_true : T true
  at_false : T false

abbrev R : Bool → Type 0
R true = Bool
R false = Bool → Bool

abbrev k : (b : Bool) → T b → R b
k _ at_true = true
k _ at_false = λ z. z

in_a_family : (x : T false) (y : Bool) → k false x y ≡ true
in_a_family x y = grind_qf arith

data Round : Type 0 where
  base : Round
  loop : (i : 𝕀) → Round [ i = 0 ↦ base | i = 1 ↦ base ]

abbrev cst : Round → ℕ → ℕ
cst base n = n
cst (loop _) n = n

with_a_path : (x : Round) (a : ℕ) → cst x a ≡ suc a
with_a_path x a = grind_qf arith
";
    let all = report("plain-data-alone", text);
    for name in ["in_a_family", "with_a_path"] {
        let (status, _, words) = &all[name];
        assert!(
            status == "rejected" && words.contains("`grind_qf`"),
            "{name}: {words}"
        );
    }
}

#[test]
fn grind_qf_pays_once_for_what_it_asks_of_each_pair() {
    let facts: String = (0..20).map(|k| format!("h (a + {k}) ≤ {k} → ")).collect();
    let same = |l: &str, r: &str| format!("◌≡◌ {{A = ℕ → ℕ}} (λ x. {l}) (λ x. {r})");
    let pairs: String = (1..31)
        .map(|k| {
            format!(
                "({} → P {k}) → ",
                same(&format!("g x {k}"), &format!("g {k} x"))
            )
        })
        .collect();
    let text = format!(
        "t : (g : ℕ → ℕ → ℕ) (h : ℕ → ℕ) (P : ℕ → Type 0) (a b : ℕ) → {facts}a ≡ b → ({} → P 0) → {pairs}P 0
t = grind_qf arith
",
        same("g x (x + a)", "g x (b + x)")
    );
    let steps = steps_of("elaboration", "pairs-of-functions", &text);
    assert!(steps.get("t").is_some_and(|n| *n < 45_000), "{steps:?}");
}

#[test]
fn what_a_signature_states_does_not_turn_on_the_body() {
    let said = report(
        "states",
        "data At (A : Type 0) : A → Type 0 where
  at : (q : A) → At A q

shut : ℕ
shut = 3

abbrev Says : ℕ → ℕ → Type 0
Says a b = At (Dec (a ≡ b)) (grind arith) → ℕ

unfolds : (a b : ℕ) → At (Dec (a ≡ b)) (grind arith) → ℕ
unfolds a b _ = unfold shut in 0

same : (a b : ℕ) → Says a b
same = unfolds

again : (a b : ℕ) → At (Dec (a ≡ b)) (grind arith) → ℕ
again = λ a b (p : At (Dec (a ≡ b)) (grind arith)). unfold shut in 0
",
    );
    for name in ["same", "again"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn under_only_a_call_goes_by_its_list_alone() {
    let said = report(
        "only",
        "record Dear (x a : ℕ) : Type 0 where
  below : x < a
  far : evenb 9000000 ≡ true

mod _ (x a b : ℕ) (s : Dear x a) (far : evenb 9000000 ≡ true) (e : a ≡ b) where
  by_grind_qf : x < b
  by_grind_qf = grind_qf only (s.below, e)

  by_grind : x < b
  by_grind = grind only (s.below, e)

  by_omega : x < b
  by_omega = omega only (s.below, e)

  by_search : x < b
  by_search = search only (arith, s.below, e)

  tried : x < b
  tried = first_of (cc only e, grind_qf only (s.below, e) steps 100000)

  alone : x + a ≡ a + x
  alone = omega only

  unlisted : x < b
  unlisted = grind_qf only s.below

  without : suc x < b
  without = grind_qf (s.below, e) steps 100000

bound : (x a b : ℕ) (s : Dear x a) → a ≡ b → x < b
bound x a b s = grind_qf only s.below

named : (x a : ℕ) (only : x < a) → x < a
named x a only = search only «only»

the_word : (x a : ℕ) (only : x < a) → x < a
the_word x a only = search only depth 3
",
    );
    for name in [
        "by_grind_qf",
        "by_grind",
        "by_omega",
        "by_search",
        "tried",
        "alone",
        "bound",
        "named",
    ] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["the_word"].0, "rejected");
    assert_eq!(said["unlisted"].1, "grind-qf-not-from-the-facts");
    assert!(
        said["unlisted"].2.starts_with("under `only`"),
        "{}",
        said["unlisted"].2
    );
    let without = &said["without"].2;
    assert!(without.contains("`grind_qf only (…)`"), "{without}");
}

#[test]
fn a_recursion_on_data_is_unrolled_once_before_a_refusal() {
    let said = report(
        "unrolled",
        "data Ex : Type 0 where
  num : ℕ → Ex
  neg : Ex → Ex

abbrev Small : Ex → Type 0
Small (num n) = Unit {0}
Small (neg a) = Small a × (0 ≤ 1)

tag : Ex → ℕ
tag (num n) = 0
tag (neg a) = 1

tag-neg : (a : Ex) → tag (neg a) ≡ 1
unfolding tag
tag-neg a = refl

empty : (l : List ℕ) → len l ≡ 0 → l ≡ []
empty = grind arith

long : (l : List ℕ) → 0 < most l → 0 < len l
long = grind arith

first : (l : List ℕ) (k : ℕ) → All (λ a. a < k) l → 0 < len l → get l 0 < k
first = grind arith

goal : (x : Ex) → tag x ≡ 0 → Small x
goal = grind (arith, tag-neg)

written : (l : List ℕ) → len l ≡ 2 → get l 0 ≡ 1 → get l 1 ≡ 2 → l ≡ 1 ∷ 2 ∷ []
written = grind arith

sides : (l : List ℕ) → (l ≡ []) ⊎ ((x : ℕ) × (r : List ℕ) × (l ≡ x ∷ r))
sides = grind arith

flat : (c : Option ℕ) → (c ≡ none) ⊎ ((n : ℕ) × (c ≡ some n))
flat = grind arith

numbers : (f : ℕ → ℕ) (n : ℕ) → ((i : ℕ) → 0 < n → f i ≡ 1) → (n ≡ 0) ⊎ ((i : ℕ) → f i ≡ 1)
numbers = grind arith

abbrev iter : (ℕ → ℕ) → ℕ → ℕ → ℕ
iter f zero x = x
iter f (suc n) x = f (iter f n x)

abbrev ack : ℕ → ℕ → ℕ
ack zero = λ n. suc n
ack (suc m) = λ n. iter (ack m) (suc n) 1

abbrev filled : List ℕ → ℕ
filled [] = 0
filled (a ∷ l) = 1 + 0 * filled l

runs_on : (x : ℕ) (l : List ℕ) → ack (filled l + 3) 9 ≤ x → (e : Ex) → 1 ≤ tag (neg e)
runs_on = first_of (grind arith, grind (arith, tag-neg))

given_back : (b : Bool) (x y m : ℕ) (l0 l1 l2 l3 l4 l5 l6 l7 l8 l9 l10 l11 : List ℕ) → x ≤ m → 0 < len l0 → 0 < len l1 → 0 < len l2 → 0 < len l3 → 0 < len l4 → 0 < len l5 → 0 < len l6 → 0 < len l7 → 0 < len l8 → 0 < len l9 → 0 < len l10 → 0 < len l11 → pick b 0 0 ≡ 0 → x * y ≤ m * y
given_back = grind arith steps 3000

by_induction : (l : List ℕ) → len (l ++ []) ≡ len l
by_induction = grind arith

round : (l m : List ℕ) → l ≡ 1 ∷ l → m ≡ l
round = grind arith
",
    );
    let refused = ["by_induction", "round"];
    for (name, (status, _, words)) in said.iter().filter(|d| !HEAD.contains(d.0.as_str())) {
        let expected = match refused.contains(&name.as_str()) {
            true => "rejected",
            false => "admitted",
        };
        assert_eq!(status, expected, "{name}: {words}");
    }
}

#[test]
fn a_number_is_taken_at_a_successor_or_solved_for() {
    let goals = [
        "(l : List ℕ) (a k : ℕ) → ((i : ℕ) → i < len (a ∷ l) → get (a ∷ l) i ≤ k) → (i : ℕ) → i < len l → get l i ≤ k",
        "(l : List ℕ) (a i : ℕ) → i < len l → get l i ≡ 3 → (k : ℕ) × (k < len (a ∷ l)) × (get (a ∷ l) k ≡ 3)",
        "(l : List ℕ) (a : ℕ) → ((i : ℕ) → i < len (a ∷ l) → (y : ℕ) × (get (a ∷ l) i ≡ expN y)) → (i : ℕ) → i < len l → (y : ℕ) × (get l i ≡ expN y)",
        "(a b : ℕ) → a ≤ b → (k : ℕ) × (a + k ≡ b)",
        "(n : ℕ) → n % 2 ≡ 0 → (k : ℕ) × (n ≡ 2 * k)",
        "(n : ℕ) → (k : ℕ) × ((n ≡ 2 * k) ⊎ (n ≡ 2 * k + 1))",
        "(n : ℕ) → (n ≡ 0) ⊎ ((k : ℕ) × (n ≡ suc k))",
    ];
    proves("successor", "arith", &goals);
}

#[test]
fn numbers_are_split_on_under_a_goal_above_type_0() {
    let said = report(
        "above-type-0",
        "order {ℓ} : {A : Type ℓ} (f : ℕ → A) (x : A) (k : ℕ) → f 0 ≡ x → (0 < k → f k ≡ x) → f k ≡ x
order f x k p q = grind arith

equal {ℓ} : (P : Type ℓ) (k j : ℕ) → (k ≡ j → P) → ((k ≡ j → ⊥) → P) → P
equal = grind_qf arith

many : (P : ℕ → Type 1) (k : ℕ) → k ≤ 3 → P 0 → P 1 → P 2 → P 3 → P k
many = grind arith

premise {ℓ} : (P : ℕ → Type ℓ) (n : ℕ) → P 0 → ((k : ℕ) → 0 < k → P k) → (((j : ℕ) → P j) → n ≤ 3) → n ≤ 4
premise P n p q r = grind arith
",
    );
    for name in ["order", "equal", "many", "premise"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn a_refusal_names_the_listed_lemmas_that_it_did_not_use() {
    let said = report(
        "not-used",
        "ruleset puts = (arith, len-put)

unfit : (l : List ℕ) → size l ≤ 3
unfit = grind (arith, len-put)

unproved : (l : List ℕ) (i j : ℕ) → get (put l i 7) j ≡ sealed 7
unproved = grind (arith, get-same, len-put)

brought : (l : List ℕ) → size l ≤ 3
brought = grind puts

taken : (l : List ℕ) → size (1 ∷ l) ≤ 3
taken = grind (arith, size-cons)
",
    );
    let unfit = "no term at which to take `len-put`; `len-put` was not used so far: list it with";
    assert!(said["unfit"].2.contains(unfit), "{}", said["unfit"].2);
    let unproved = "it did not apply `get-same`: a premise was not proved";
    assert!(
        said["unproved"].2.contains(unproved),
        "{}",
        said["unproved"].2
    );
    for name in ["brought", "taken"] {
        assert!(!said[name].2.contains("Up to there"), "{}", said[name].2);
    }
}

#[test]
fn a_refusal_names_the_hypotheses_that_had_no_instance() {
    let said = report(
        "not-taken",
        "record Laws (P : ℕ → Type 0) (a : ℕ) : Type 0 where
  one : (n : ℕ) → P n → sealed a ≡ 0

idle : (P : ℕ → Type 0) (a : ℕ) → ((n : ℕ) → P n → sealed a ≡ 0) → sealed a ≡ 0
idle P a h = grind

field : (P : ℕ → Type 0) (a : ℕ) → Laws P a → sealed a ≡ 0
field P a w = grind

at-a-count : (P : ℕ → Type 0) (g : ℕ → ℕ) (a : ℕ) → ((n : ℕ) → g n ≡ g (n + 1) + 1) → ((n : ℕ) → P n → g a ≡ 7) → g a ≡ 7
at-a-count P g a up h = grind

four : (P Q R S : ℕ → Type 0) (a : ℕ) → ((n : ℕ) → P n → sealed a ≡ 0) → ((n : ℕ) → Q n → sealed a ≡ 0) → ((n : ℕ) → R n → sealed a ≡ 0) → ((n : ℕ) → S n → sealed a ≡ 0) → sealed a ≡ 0
four P Q R S a h i j k = grind

twice : (g : ℕ → ℕ) (a : ℕ) → ((n : ℕ) → g n ≡ 1) → ((n : ℕ) → g n ≡ 1) → g a ≡ sealed a
twice g a h k = grind

unwritten : (P : ℕ → Type 0) (a : ℕ) {h : (n : ℕ) → P n → sealed a ≡ 0} → sealed a ≡ 0
unwritten P a = grind

listed : (a : ℕ) → ((n : ℕ) → n * 2 ≤ a) → sealed a ≤ 3
listed a h = grind (h 7)

listed-field : (P : ℕ → Type 0) (a : ℕ) → Laws P a → sealed a ≡ 0
listed-field P a w = grind (w.one 7)

listed-bare : (P : ℕ → Type 0) (a : ℕ) → ((n : ℕ) → P n → sealed a ≡ 0) → sealed a ≡ 0
listed-bare P a h = grind (h)

facts-alone : (P : ℕ → Type 0) (a : ℕ) → ((n : ℕ) → P n → sealed a ≡ 0) → sealed a ≡ 0
facts-alone P a h = grind_qf steps 10

pasted : (P : ℕ → Type 0) (a : ℕ) → Laws P a → ((n : ℕ) → P n) → sealed a ≡ 0
pasted P a w h = grind (w.one 3, h 3)
",
    );
    let says = |name: &str, what: &str| {
        assert!(said[name].2.contains(what), "{name}: {}", said[name].2);
    };
    says("idle", "no instance of `h` (if the goal needs one");
    says("field", "no instance of `w.one` (");
    assert_eq!(said["at-a-count"].1, "grind-count-met");
    says("at-a-count", "no instance of `h` (");
    says("four", "no instance of `h`, `i`, `j` (");
    says("listed-bare", "no instance of `h` (");
    for name in [
        "twice",
        "unwritten",
        "facts-alone",
        "listed",
        "listed-field",
    ] {
        assert_ne!(said[name].0, "admitted");
        assert!(!said[name].2.contains("no instance"), "{}", said[name].2);
    }
    assert_eq!(said["pasted"].0, "admitted", "{}", said["pasted"].2);
}

#[test]
fn a_refusal_tells_of_hypotheses_that_are_bound_as_blanks() {
    let said = report(
        "blanks",
        "by-omega : (a b : ℕ) → a < b → a + 1 ≤ b
by-omega a b _ = omega

by-grind : (a b : ℕ) → a < b → a + 1 ≤ b
by-grind = λ a b _. grind arith

by-cc : (g : ℕ → ℕ) (a b : ℕ) → a ≡ b → g a ≡ g b
by-cc g a b _ = cc

in-a-pattern : (a b c : ℕ) → a < c × c < b × c < 3 → a + 1 ≤ b
in-a-pattern a b c (_, _, _) = omega

implicit : (a b : ℕ) {h : a < b} → a + 1 ≤ b
implicit a b {h = _} = omega

unwritten : (a b : ℕ) {_ : a < b} → a + 2 ≤ b
unwritten a b = omega

under-only : (a b : ℕ) → a < b → a + 1 ≤ b
under-only a b _ = omega only arith

named : (a b : ℕ) → a < b → a + 1 ≤ b
named a b h = omega

record AllBelow (g : ℕ → ℕ) (a : ℕ) : Type 0 where
  all : {n : ℕ} → g n < a

at-a-label : (g : ℕ → ℕ) (a : ℕ) → AllBelow g a → g 0 < a
at-a-label g a (record { all = _ }) = grind

in-a-case : (n : ℕ) → n < 1 → n ≡ 0
in-a-case zero _ = refl
in-a-case (suc n) _ = omega
",
    );
    let told = |name: &str| {
        said[name]
            .2
            .contains("see an argument bound as `_`. If it's")
    };
    for name in ["by-omega", "by-grind", "by-cc", "in-a-case", "in-a-pattern"] {
        assert!(told(name), "{name}: {}", said[name].2);
    }
    for name in ["implicit", "unwritten", "under-only", "at-a-label"] {
        assert_ne!(said[name].0, "admitted");
        assert!(!told(name), "{}", said[name].2);
    }
    assert_eq!(said["named"].0, "admitted", "{}", said["named"].2);
}

#[test]
fn under_a_probe_the_remarks_stand_in_the_goals_block() {
    let text = "x : (f : ℕ → ℕ) (a : ℕ) → a < 3 → ((n : ℕ) → n * 2 ≤ a) → f a ≤ a\nx f a _ h = {! grind !}\n";
    let out = run_as("check", "probe", &[("Lib.antt", &format!("{HEAD}{text}"))]);
    let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    for line in ["the first search took no", "this tactic doesn't see"] {
        assert!(said.contains(&format!("\n  {line}")), "{said}");
    }
}

#[test]
fn a_lemma_has_more_keys_before_a_refusal() {
    let said = report(
        "more-keys",
        "word : ℕ → ℕ → ℕ
word k zero = 0
word k (suc d) = k + d

symbol : ℕ → ℕ → ℕ
symbol k d = k + d

word-suc : (k d : ℕ) → word k (suc d) ≡ symbol k d
unfolding word symbol
word-suc k d = refl

run : ℕ → List ℕ → ℕ
run d [] = 0
run d (b ∷ bs) = pick (evenb (symbol d 0)) b (run d bs)

run-cons : (u : Bool) (d b : ℕ) (bs : List ℕ) → evenb (symbol d 0) ≡ u → run d (b ∷ bs) ≡ pick u b (run d bs)
unfolding run
run-cons u d b bs e = ap (λ v. pick v b (run d bs)) e

first_call : (d b : ℕ) (bs : List ℕ) → evenb (symbol d 0) ≡ true → run d (b ∷ bs) ≡ b
first_call = grind (arith, run-cons)

other_side : (n a b : ℕ) → ((j : ℕ) → j < n → word a j ≡ word b j) → (d : ℕ) → d + 1 < n → symbol a d ≡ symbol b d
other_side = grind (arith, word-suc)

successor : (k j d : ℕ) → j ≡ d + 1 → word k j ≡ symbol k d
successor = grind (arith, word-suc)

constructor : (P : List ℕ → Type 0) → P [] → ((a : ℕ) (l : List ℕ) → P (a ∷ l)) → (l : List ℕ) → P l
constructor = grind arith

power : ((k h : ℕ) → k < h → 1 * 2 ^ k % 2 ^ h ≡ 2 ^ k) → (k : ℕ) → k < 8 → 1 * 2 ^ k % 2 ^ 32 ≡ 2 ^ k
power = grind arith

numeral : ((x a b : ℕ) → x < 2 ^ (a + b) → x / 2 ^ b < 2 ^ a) → (x n : ℕ) → 8 ≤ n → x < 2 ^ n → x / 2 ^ (n - 8) < 256
numeral = grind arith

inside : (f : ℕ → ℕ → ℕ) (x : ℕ) → ((k n : ℕ) → f n (2 ^ k) ≤ k + n) → f x 256 ≤ 8 + x
inside = grind arith

long : (f : ℕ → ℕ) → ((k : ℕ) → f (2 ^ k) ≡ k) → f (2 ^ 2000000 + 1) ≡ 3
long = grind arith
",
    );
    for (name, (status, _, words)) in said.iter().filter(|d| !HEAD.contains(d.0.as_str())) {
        let expected = if name == "long" {
            "rejected"
        } else {
            "admitted"
        };
        assert_eq!(status, expected, "{name}: {words}");
    }
}

/// `escapes` and `round` do not follow.
#[test]
fn keys_fit_more_terms_in_a_later_attempt() {
    let (sum, deep, close) = ("ℕ ⊎ (".repeat(24), "inr (".repeat(24), ")".repeat(24));
    let cells = "1 ∷ 2 ∷ 3 ∷ 4 ∷ 5 ∷ 6 ∷ 7 ∷ 8 ∷ 9";
    let said = report(
        "wider-fits",
        &format!(
            "eqb : ℕ → ℕ → Bool
eqb a b = true

count : (ℕ → ℕ → Bool) → List ℕ → ℕ
count e l = 0

count-eqb : (l : List ℕ) → count eqb l ≤ 3
unfolding count
count-eqb l = omega arith

count-long : (t : ℕ → ℕ → ℕ → Bool) (m : ℕ) (l : List ℕ) → count (λ a b. t m a b) l ≤ m
unfolding count
count-long t m l = omega arith

abbrev first : (ℕ → ℕ → Bool) → List ℕ → Bool
first e [] = true
first e (x ∷ l) = e x x

record Above (x : ℕ) : Type 0 where
  next : ℕ
  is : next ≡ sealed x
  up : x ≤ next

above : (x : ℕ) → Above x
unfolding sealed
above x = record {{ next = x; is = refl; up = omega arith }}

long : (k : List ℕ) (n : ℕ) → n ≤ count (λ a b. eqb a b) k → n ≤ 3
long = grind (arith, count-eqb)

short : (t : ℕ → ℕ → ℕ → Bool) (k : List ℕ) (n : ℕ) → count (t (n + 1)) k ≤ n + 1
short = grind (arith, count-long)

computes : (k : List ℕ) → count (λ a b. either true (eqb a b) false) k ≤ 3
computes = grind (arith, count-eqb)

by_an_equation : (k : List ℕ) (e : ℕ → ℕ → Bool) → e ≡ eqb → count (λ a b. e a b) k ≤ 3
by_an_equation = grind (arith, count-eqb)

captured : (k : List ℕ) (b : Bool) → ((l : List ℕ) → first eqb l ≡ true) → b ≡ first (λ x y. eqb x y) k → b ≡ true
captured = grind arith

twice : (two : (ℕ → ℕ) → (ℕ → ℕ) → ℕ) (a : ℕ) → ((f : ℕ → ℕ) → two f f ≤ 1) → two (λ x. x + a) (λ y. pick true (y + a) 0) ≤ 2
twice = grind arith

nested : (hi : ((ℕ → ℕ) → ℕ) → ℕ → ℕ) (at : (ℕ → ℕ) → ℕ) (n : ℕ) → ((m k : ℕ) → hi (λ f. at (λ x. f (x + m))) k ≤ m) → hi (λ f. at (λ x. f (x + (n + 1)))) 0 ≤ n + 1
nested = grind arith

escapes : (sum : (ℕ → ℕ) → ℕ → ℕ) (n : ℕ) → ((c k : ℕ) → sum (λ i. c) k ≤ c) → sum (λ i. i + 1) n ≤ n + 1
escapes = grind arith

round : (f : ℕ → ℕ) (g : ℕ → ℕ → ℕ) (P : (ℕ → ℕ) → ℕ → ℕ) → f ≡ (λ x. f x) → ((y z : ℕ) → P (g y) z ≤ y) → P f 1 ≤ 1
round = grind arith

variant : (f : {sum}ℕ{close} → ℕ) → ((n : ℕ) → f ({deep}n{close}) ≡ n) → (e : {sum}ℕ{close}) (a : ℕ) → e ≡ {deep}a{close} → f e ≤ a
variant = grind arith

cell : (f : List ℕ → ℕ) (a : ℕ) (l : List ℕ) → ((x : ℕ) → f ({cells} ∷ 10 ∷ 11 ∷ 12 ∷ x ∷ []) ≡ x) → l ≡ 12 ∷ a ∷ [] → f ({cells} ∷ 10 ∷ 11 ∷ l) ≤ a
cell = grind arith

tail : (f : List ℕ → ℕ) (a : ℕ) (r : List ℕ) → ((x y z : ℕ) → f (x ∷ y ∷ z ∷ []) ≤ z) → {cells} ∷ r ≡ {cells} ∷ 10 ∷ 11 ∷ a ∷ [] → f r ≤ a
tail = grind arith

field : (a : ℕ) → a ≤ sealed a
field = grind (arith, above)

pair : (g : ℕ → ℕ) → ((x : ℕ) → (n : ℕ) × (n ≡ g x) × (x < n)) → (a : ℕ) → a < g a
pair = grind arith

abbrev set : Pt → ℕ → Pt
set p v = record p {{ x = v }}

cons : (f : List ℕ → ℕ) → ((xs ys : List ℕ) → f (xs ++ ys) ≡ f xs + f ys) → (x : ℕ) (xs ys : List ℕ) → f ((x ∷ xs) ++ ys) ≡ f (x ∷ xs) + f ys
cons = grind arith

inside : (f : List ℕ → ℕ → ℕ) → ((xs ys : List ℕ) (k : ℕ) → f (xs ++ ys) k ≤ len xs) → (x : ℕ) (xs ys : List ℕ) → f ((x ∷ xs) ++ ys) 0 ≤ len xs + 1
inside = grind arith

over : (f : Pt → ℕ) → ((p : Pt) (v : ℕ) → f (set p v) ≤ f p + 1) → (p : Pt) → f (set (set p 3) 4) ≤ f (set p 3) + 1
over = grind arith

wanted : (k : List ℕ) (e : ℕ → ℕ → Bool) (n : ℕ) → e ≡ eqb → n ≤ count (λ a b. eqb a b) k → (n ≤ 3) × ((λ a b. eqb a b) ≡ e)
wanted = grind (arith, count-eqb)

listed : (g : ℕ → ℕ) → ((x : ℕ) → (n : ℕ) × (n ≡ g x) × (x < n)) → (a : ℕ) → a < g a
listed g h a = first_of (search arith, grind arith)

abbrev zip : (ℕ → ℕ → ℕ) → List ℕ → List ℕ → List ℕ
zip g [] ys = []
zip g (x ∷ xs) [] = []
zip g (x ∷ xs) (y ∷ ys) = g x y ∷ zip g xs ys

lanes : (P : List ℕ → Type 0) (f g : ℕ → ℕ → ℕ) (x : ℕ) (ys zs : List ℕ) → ((y : ℕ) (xs ys : List ℕ) → P (zip f (y ∷ xs) ys)) → ((xs ys : List ℕ) → P xs → P (zip g xs ys)) → P (zip g (zip f (x ∷ x ∷ x ∷ x ∷ []) ys) zs)
lanes = grind arith

abbrev fill : ℕ → List ℕ
fill zero = []
fill (suc n) = 0 ∷ fill n

counted : (i : ℕ) → i < 256 → get (put (fill 512) i 7) 300 ≡ 0
counted = grind (arith, get-other)
"
        ),
    );
    for (name, (status, _, words)) in said.iter().filter(|d| !HEAD.contains(d.0.as_str())) {
        let expected = match name.as_str() {
            "escapes" | "round" => "rejected",
            _ => "admitted",
        };
        assert_eq!(status, expected, "{name}: {words}");
    }
}

/// A λ has the type of its place in a call that has computed, or in a type former, in a late run, which moves no proof of the runs before. `escapes` and `turned` do not follow.
#[test]
fn a_lambda_in_a_key_has_the_type_of_its_place() {
    let said = report(
        "lambda-in-a-call",
        "abbrev map : {A B : Type 0} → (A → B) → List A → List B
map f [] = []
map f (x ∷ l) = f x ∷ map f l

abbrev sum : List ℕ → ℕ
sum [] = 0
sum (x ∷ l) = x + sum l

abbrev Each : (ℕ → ℕ → Type 0) → List ℕ → List ℕ → Type 0
Each P [] ys = Unit {0}
Each P (x ∷ xs) [] = Unit {0}
Each P (x ∷ xs) (y ∷ ys) = P x y × Each P xs ys

abbrev both : ((ℕ → ℕ) × (ℕ → ℕ)) → List ℕ → ℕ
both fg [] = 0
both fg (x ∷ l) = fg.0 x + fg.1 (both fg l)

data Every (P : ℕ → Type 0) : List ℕ → Type 0 where
  done : Every P []
  next : (x : ℕ) (l : List ℕ) → P x → Every P l → Every P (x ∷ l)

record Pair (P : ℕ → Type 0) (a b : ℕ) : Type 0 where
  left : P a
  right : P b

numeral : ((k : ℕ) (l : List ℕ) → sum l ≤ sum (map (λ a. a + k) l)) → (m : List ℕ) → sum m ≤ sum (map (λ a. a + 2) m)
numeral = grind arith

variable : ((k : ℕ) (l : List ℕ) → sum l ≤ sum (map (λ a. a + k) l)) → (j : ℕ) (m : List ℕ) → sum m ≤ sum (map (λ a. a + j) m)
variable = grind arith

fired : (P Q : ℕ → Type 0) (op : ℕ → ℕ → ℕ → ℕ) → ((f : ℕ) (xs ys : List ℕ) → Each (λ a b. P (op f a b)) xs ys ⊎ (Q (len ys) → ⊥)) → (c : ℕ) (m : List ℕ) → Q (len m) → Each (λ a b. P (op 3 a b)) (c ∷ c ∷ []) m
fired = grind arith

paired : (P : ℕ → Type 0) → ((k : ℕ) (l : List ℕ) → P (both ((λ a. a * k), (λ a. a)) l)) → (m : List ℕ) → P (both ((λ a. a * 3), (λ a. a)) m)
paired = grind arith

two_types : ((A : Type 0) (l : List A) → map (λ x. x) l ≡ l) → (m : List ℕ) (b : List Bool) → (map (λ x. either true x x) b ≡ b) × (map (λ x. either true x x) m ≡ m)
two_types = grind arith

family : (Q : List ℕ → Type 0) → ((k : ℕ) (l : List ℕ) → Every (λ a. a ≤ k) l → Q l) → (m : List ℕ) → Every (λ a. a ≤ 3) m → Q m
family = grind arith

declared : (F : Type 0 → Type 0) → ((k a : ℕ) → F (Pair (λ x. x ≤ k) a a)) → (a : ℕ) → F (Pair (λ x. x ≤ 9) a a)
declared = grind arith

sixteen : (P Q : ℕ → Type 0) (op : ℕ → ℕ → ℕ → ℕ) → ((f : ℕ) (xs ys : List ℕ) → Each (λ a b. P (op f a b)) xs ys ⊎ (Q (len ys) → ⊥)) → (c : ℕ) (m : List ℕ) → Q (len m) → Each (λ a b. P (op 3 a b)) (c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ []) m
sixteen = grind arith

appended : (f : List ℕ → ℕ) → ((xs ys : List ℕ) → f ys ≤ f (xs ++ ys)) → (c : ℕ) (m : List ℕ) → f m ≤ f ((c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ c ∷ []) ++ m)
appended = grind arith

second_look : ((k : ℕ) (l : List ℕ) → sum l ≤ sum (map (λ a. a + k) l)) → (f : ℕ × ℕ → ℕ) (p : ℕ × ℕ) (m : List ℕ) → ((a b : ℕ) → f (a, b) ≡ a + b) → sum (map (λ a. a + 2) m) ≤ p.0 → sum m ≤ f p → (sum m ≤ p.0 + p.1) × (f p ≤ p.0 + p.1)
second_look = grind arith

idle_row : (S : (ℕ → ℕ) → List ℕ → ℕ) (u : ℕ → ℕ) (h : ℕ → ℕ → ℕ) (m : List ℕ) → ((k : ℕ) (l : List ℕ) → Every (λ a. a ≤ k) l → Every (λ a. a ≤ k + 1) l) → Every (λ a. a ≤ 2) m → ((k : ℕ) (l : List ℕ) → S (λ a. h a k) l ≤ u k) → ((x : ℕ) → u x ≤ x) → S (λ x. h x 3) m ≤ 4
idle_row = grind arith

in_either_order : (S : (ℕ → ℕ) → List ℕ → ℕ) (h : ℕ → ℕ → ℕ) → ((k : ℕ) (l : List ℕ) → S (λ a. h a k) l ≤ k) → ((k : ℕ) (l : List ℕ) → sum l ≤ sum (map (λ a. a + k) l)) → (m : List ℕ) → (S (λ x. h x 3) m ≤ 4) × (sum m ≤ sum (map (λ a. a + 2) m))
in_either_order = grind arith

unwr : Wr → ℕ
unwr (wr n) = n

abbrev Equal : Wr → Wr → Type 0
Equal p q = (unwr p ≤ unwr q) × (unwr q ≤ unwr p)

keeps_its_term : (m : List ℕ) (Q : Type 0) (a b : Wr) → ((p q : Wr) → Equal p q → Equal p q → p ≡ q) → unwr a ≡ unwr b → ((k : ℕ) (l : List ℕ) → Every (λ t. t ≤ k) l → Q) → Every (λ t. t ≤ 2) m → (w : (a ≡ b) ⊎ Q) × (isLeft w ≡ true)
keeps_its_term m Q a b good e lam ev = (grind arith, refl)

escapes : ((c : ℕ) (l : List ℕ) → sum (map (λ a. c) l) ≤ c * len l) → (P : ℕ → Type 0) (m : List ℕ) → P (sum (map (λ a. a + 1) m)) → P (len m)
escapes = grind arith

turned : (Q : ℕ → List ℕ → Type 0) → ((k : ℕ) (l : List ℕ) → Every (λ a. a ≤ k) l → Q k l) → (m : List ℕ) → Every (λ a. 3 ≤ a) m → Q 3 m
turned = grind arith
",
    );
    for (name, (status, _, words)) in said.iter().filter(|d| !HEAD.contains(d.0.as_str())) {
        let expected = match name.as_str() {
            "escapes" | "turned" => "rejected",
            _ => "admitted",
        };
        assert_eq!(status, expected, "{name}: {words}");
    }
}

/// A third look that meets a long computation is broken off, and the entries before it are not made again.
#[test]
fn a_third_look_that_is_broken_off_costs_its_own_steps_alone() {
    let steps = steps_of(
        "elaboration",
        "third-look-broken-off",
        "data Every (P : ℕ → Type 0) : List ℕ → Type 0 where
  done : Every P []
  next : (x : ℕ) (l : List ℕ) → P x → Every P l → Every P (x ∷ l)

unwr : Wr → ℕ
unwr (wr n) = n

abbrev Equal : Wr → Wr → Type 0
Equal p q = (unwr p ≤ unwr q) × (unwr q ≤ unwr p)

abbrev big : ℕ → ℕ
big k = either (evenb (k * 3000000)) 1 1

even : (n : ℕ) → evenb n ≡ true → evenb n ≡ true
even n p = p

plain : (a b : Wr) → ((p q : Wr) → Equal p q → Equal p q → p ≡ q) → unwr a ≡ unwr b → a ≡ b
plain a b u v = first_of (cc (even 10000 refl), grind arith)

beside : (m : List ℕ) (Q P : ℕ → Type 0) (g : ℕ → ℕ → ℕ) (a b : Wr) → ((p q : Wr) → Equal p q → Equal p q → p ≡ q) → unwr a ≡ unwr b → ((k : ℕ) (l : List ℕ) → Every (λ t. P (g k t)) l → Q (big k)) → Every (λ t. P (g 3 t)) m → a ≡ b
beside m Q P g a b u v w x = first_of (cc (even 10000 refl), grind arith)
",
    );
    assert!(steps["beside"] < steps["plain"] + 200_000, "{steps:?}");
}

/// The first call's term stands, a goal of many cases is not split first, and no look computes far.
#[test]
fn keys_that_fit_more_terms_leave_a_later_call_its_turn() {
    let steps = steps_of(
        "elaboration",
        "wider-fits-tried",
        "eqb : ℕ → ℕ → Bool
eqb a b = true

count : (ℕ → ℕ → Bool) → List ℕ → ℕ
count e l = 0

count-eqb : (l : List ℕ) → count eqb l ≤ 3
unfolding count
count-eqb l = omega arith

Good : Type 0
Good = ℕ

good : Good
unfolding Good
good = 0

abbrev Either : List ℕ → Type 0
Either k = (b : Bool) × ((pick b (count (λ x y. eqb x y) k) 9 ≤ 3) ⊎ Good)

abbrev second : (k : List ℕ) → Either k
second k = (false, inr good)

value : (k : List ℕ) (Q : ℕ → Type 0) → Q (count (λ x y. eqb x y) k) → (w : Either k) × (w.0 ≡ true)
value k Q q = (first_of (grind (arith, count-eqb), search (second k)), refl)

cases : (k : List ℕ) (a b c d e f g h : Bool) → count (λ x y. eqb x y) k ≤ 3 + (pick a 1 0 + pick b 1 0 + pick c 1 0 + pick d 1 0 + pick e 1 0 + pick f 1 0 + pick g 1 0 + pick h 1 0)
cases = grind (arith, count-eqb)

mod _ (Q : ℕ → Type 0) (k : List ℕ) (r : ℕ → Wr → Q 7) where
  result : Q (count (λ a b. either (evenb 9000000) (eqb a b) false) k) → Q 7
  result h = first_of (grind (arith, count-eqb), search (r 0 (wr 0)))

  field : (g : ℕ → ℕ) → ((x : ℕ) → (n : ℕ) × (n ≡ g x) × (pick (evenb 9000000) x 0 ≤ n)) → Q 7
  field g h = first_of (grind arith, search (r 0 (wr 0)))

  cell : (f : List ℕ → ℕ) → ((x : ℕ) → f (1 ∷ 2 ∷ 3 ∷ 4 ∷ 5 ∷ 6 ∷ 7 ∷ 8 ∷ 9 ∷ 10 ∷ 11 ∷ pick (evenb 9000000) 1 2 ∷ x ∷ []) ≡ x) → Q (f k) → Q 7
  cell f h q = first_of (grind arith, search (r 0 (wr 0)))
",
    );
    for name in ["value", "cases", "result", "field", "cell"] {
        let few = steps.get(name).is_some_and(|steps| *steps < 100_000);
        assert!(few, "{name}: {steps:?}");
    }
}

#[test]
fn the_closed_parts_of_a_key_do_not_keep_a_hypothesis_out() {
    let said = report(
        "defaults",
        "abbrev getD : List Pt → ℕ → Pt → Pt
getD [] i d = d
getD (p ∷ _) zero d = p
getD (_ ∷ l) (suc i) d = getD l i d

any : (l : List Pt) (i : ℕ) (d e : Pt) → i < len l → getD l i d ≡ getD l i e
any [] i d e h = grind arith
any (p ∷ l) zero d e h = refl
any (p ∷ l) (suc i) d e h = any l i d e (omega arith)

abbrev o : Pt
o = record { x = 0; y = 0 }

one : (l : List Pt) (i n : ℕ) (p : Pt) → i < n → n ≤ len l → p ≡ getD l i p → ((k : ℕ) → k < len l → (getD l k o).x < 10) → p.x < 10
one = grind (arith, any)

two : (l : List Pt) (i j : ℕ) (p q : Pt) → i < j → j < len l → p ≡ getD l i p → q ≡ getD l j q → ((k m : ℕ) → k < m → m < len l → (getD l k o).x ≤ (getD l m o).x) → p.x ≤ q.x
two = grind (arith, any)

inside : (cut : ℕ → List ℕ → List ℕ) → ((i : ℕ) (l : List ℕ) → len l ≤ i → cut i l ≡ l) → (l : List ℕ) (i : ℕ) → len l ≤ i → ((k : ℕ) → get (cut i l) k < 10) → (k : ℕ) → get l k < 10
inside = grind arith
",
    );
    for name in ["one", "two", "inside"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn the_ends_of_slow_fields_are_computed_once() {
    let at = |f: &str| format!("(g h.{f} (t h.{f} (s h.{f})))");
    let text = format!(
        "abbrev wait : {{A : Type 0}} → ℕ → A → A
wait zero b = b
wait (suc n) b = wait n b

record Slow (A : Type 0) : Type 0 where
  l : List A
  m : List A
  n : List A
  o : List A
  p : l ≡ wait 300 m
  q : m ≡ wait 300 n
  r : n ≡ wait 300 o

t : (A : Type 0) (h : Slow A) (G : List A → Type 0) (s : (l : List A) → G l) (t : (l : List A) → G l → G l) (g : (l : List A) → G l → ℕ) (k : ℕ → ℕ → ℕ → ℕ) → k {} {} {} ≡ k {} {} {}
t = grind arith
",
        at("l"),
        at("m"),
        at("n"),
        at("m"),
        at("n"),
        at("o")
    );
    let steps = kernel_steps("slow-fields", &text)["t"];
    assert!(steps < 10_000, "{steps}");
}

#[test]
fn a_later_argument_moves_along_the_path_of_an_earlier_one() {
    proves(
        "along",
        "arith",
        &[
            "(P : ℕ → Type 0) (s : ℕ → ℕ) (v : (k : ℕ) → P k) (g : (n : ℕ) → P (s n) → ℕ) (a b : ℕ) → s a ≡ s b → a ≡ b → g a (v (s a)) ≡ g b (v (s b))",
            "(W : ℕ → Type 0) (h : (n : ℕ) → W n → ℕ) (u v : (n : ℕ) → W n) (a b : ℕ) → a ≡ b → v a ≡ u a → h a (v a) ≡ h b (u b)",
            "(a b : ℕ) (f : (n : ℕ) → Row ℕ n → ℕ) (r : (n : ℕ) → Row ℕ n) (x : Row ℕ a) (y : Row ℕ b) → a ≡ b → x ≡ r a → y ≡ r b → f a x ≡ f b y",
            "(len : (X : Type 0) → Option X → ℕ) (A B : Type 0) (ys : Option A) → B ≡ A → none ≡ ys → len B none ≡ len A ys",
            "(h : (n : ℕ) → List (Fin n × ℕ) → ℕ) (a b : ℕ) → a ≡ b → h a [] ≡ h b []",
            "(z : (X : Type 0) → X) → Path (Type 0) (Bool × ℕ) (ℕ × ℕ) → Path ℕ 2 1 → z (Bool × ℕ) ≡ (true, 1) → (z (ℕ × ℕ)).1 ≤ 3",
            "(z : (X : Type 0) → X) → Path (Type 0) (Bool × (ℕ × Bool)) (ℕ × (ℕ × Bool)) → Path ℕ 2 1 → (z (Bool × (ℕ × Bool))).1 ≡ (1, true) → (z (ℕ × (ℕ × Bool))).1.0 ≤ 3",
            "(p : (m : ℕ) × (ℕ × Option (Fin m))) (q : (m : ℕ) × (ℕ × Option (Fin (suc m)))) (b : ℕ) → p ≡ (3, (b, none)) → q ≡ (3, (b, none)) → p.1.0 ≡ q.1.0",
            "(Q : ℕ → Type 0) (q : (n : ℕ) → Q n) (f : (n : ℕ) → ℕ → Q n) (g : (n : ℕ) → Q n → ℕ) (a b c : ℕ) → a ≡ b → f c ≡ (λ _. q c) → f a ≡ (λ _. q a) → b ≡ c → g b (f b 0) ≡ g c (f c 0)",
            "(Q : ℕ → Type 0) (q : (n : ℕ) → Q n) (f : (n : ℕ) → Q n → ℕ) (a b c d : ℕ) → f a ≡ (λ _. c) → f b ≡ (λ _. d) → a ≡ b → f a (q a) ≡ f b (q b)",
            "(p q : (m : ℕ) × (ℕ × Option (Fin m))) (b : ℕ) → p ≡ (3, (b, none)) → q ≡ (4, (b, none)) → p.1.0 ≡ q.1.0",
            "(p : (n : ℕ) × (ℕ × Option (Fin n))) (a : ℕ) → p ≡ (3, (a, none)) → p.1.0 ≡ a",
            "(p : (n : ℕ) × (ℕ → ℕ × Option (Fin n))) (a : ℕ) → p ≡ (3, λ x. (x, none)) → (p.1 a).0 ≡ a",
            "(a b : ℕ) (W : ℕ → Type 0) (r : (n : ℕ) → W n) (h : (n : ℕ) → (ℕ → W n) → ℕ) → a ≡ b → h a (λ _. r a) ≡ h b (λ _. r b)",
            "(s t : (n : ℕ) × Row ℕ n) (a : ℕ) (x : Row ℕ a) (h : (n : ℕ) → Row ℕ n → ℕ) → s ≡ (a, x) → t ≡ (a, x) → h s.0 s.1 ≡ h t.0 t.1",
        ],
    );
}

#[test]
fn a_number_meets_an_element_that_was_not_opened() {
    let said = report(
        "not-opened",
        "abbrev each-picked : List ℕ → List ℕ
each-picked [] = []
each-picked (a ∷ r) = pick true a 0 ∷ each-picked r

abbrev label : Bool → List ℕ
label true = each-picked (100 ∷ 101 ∷ 102 ∷ 103 ∷ 104 ∷ 105 ∷ 106 ∷ 107 ∷ 108 ∷ 109 ∷ 110 ∷ [])
label false = []

t : (w : Bool) → w ≡ true → 100 ∷ 101 ∷ 102 ∷ 103 ∷ 104 ∷ 105 ∷ 106 ∷ 107 ∷ 108 ∷ 109 ∷ 110 ∷ [] ≡ label w
t = grind arith

abbrev of : Bool → List ℕ → List ℕ
of true l = each-picked l
of false l = []

u : (x : ℕ) (w : Bool) → w ≡ true → 100 ∷ 101 ∷ 102 ∷ 103 ∷ 104 ∷ 105 ∷ 106 ∷ 107 ∷ 108 ∷ 109 ∷ x ∷ [] ≡ of w (100 ∷ 101 ∷ 102 ∷ 103 ∷ 104 ∷ 105 ∷ 106 ∷ 107 ∷ 108 ∷ 109 ∷ x ∷ [])
u = grind arith

v : (x : ℕ) (w : Bool) → w ≡ true → x ≤ 7 → 7 ≤ x → 100 ∷ 101 ∷ 102 ∷ 103 ∷ 104 ∷ 105 ∷ 106 ∷ 107 ∷ 108 ∷ 109 ∷ x ∷ [] ≡ of w (100 ∷ 101 ∷ 102 ∷ 103 ∷ 104 ∷ 105 ∷ 106 ∷ 107 ∷ 108 ∷ 109 ∷ 7 ∷ [])
v = grind arith
",
    );
    for name in ["t", "u", "v"] {
        assert_eq!(said[name].0, "admitted", "{}", said[name].2);
    }
}

#[test]
fn a_hypothesis_is_taken_where_a_call_has_the_value_that_it_asks_for() {
    proves(
        "built-as",
        "arith",
        &[
            "(m : ℕ → Option ℕ) (a t used : ℕ) → used ≤ 2 → ((i u : ℕ) → m i ≡ some u → u < used) → m (a / 4) ≡ some t → 4 * t < 100",
            "(m : ℕ → Option ℕ) (a t : ℕ) → ((i u : ℕ) → some u ≡ m i → u < 3) → m a ≡ some t → t < 4",
            "(K V : Type 0) (R : K → Type 0) (m : ℕ → Option (K × V)) (i n : ℕ) → n ≤ i → ((a : ℕ) (j : K) (w : V) → a < i → m a ≡ some (j, w) → R j) → (a : ℕ) (j : K) (w : V) → a < n → m a ≡ some (j, w) → R j",
            "(S : Type 0) (at : S → ℕ → Option ℕ) (f : ℕ → ℕ) (s t : S) → ((k v : ℕ) → at s k ≡ some v → v ≡ f k) → ((k v : ℕ) → at t k ≡ some v → at s k ≡ some v) → (k v : ℕ) → at t k ≡ some v → v ≡ f k",
            "(m n : ℕ → Option ℕ) (i l from to : ℕ) → l ≤ i → ((j x old : ℕ) → j < i → m (from + j) ≡ some x → n (to + j) ≡ some old → m (to + j) ≡ some x) → (j x old : ℕ) → j < l → m (from + j) ≡ some x → n (to + j) ≡ some old → m (to + j) ≡ some x",
        ],
    );
}

#[test]
fn more_is_tried_where_it_would_refuse() {
    let said = report(
        "three-last",
        "abbrev sigma : {X : Type 0} → X → (X → X → X) → (ℕ → X) → ℕ → X
sigma z op f zero = z
sigma z op f (suc n) = op (sigma z op f n) (f n)

plus-one : (X : Type 0) (z : X) (op : X → X → X) (f : ℕ → X) (k : ℕ) (a x : X) → a ≡ sigma z op f k → x ≡ f k → op a x ≡ sigma z op f (k + 1)
plus-one = grind arith

plus-two : (X : Type 0) (z : X) (op : X → X → X) (f : ℕ → X) (k : ℕ) → op (op (sigma z op f k) (f k)) (f (k + 1)) ≡ sigma z op f (2 + k)
plus-two = grind arith

for-all : (X : Type 0) (f : X → ℕ) (at : ℕ → X → X) (n i k : ℕ) → n ≤ i → ((j : ℕ) → j < i → ((d : X) → f (at j d) ≤ k) → ⊥) → (j : ℕ) → j < n → ((d : X) → f (at j d) ≤ k) → ⊥
for-all = grind arith

same : (l : List ℕ) (i a : ℕ) → i < len l → get (put l i a) i ≡ a
same = grind lists

twice : (p : List ℕ) (i k : ℕ) → i < len p → k < i + 1 → i ≤ k → get (put p i 7) k ≡ 7
twice = grind (arith, same)

abbrev slowly : ℕ → ℕ
slowly zero = 1
slowly (suc n) = slowly n

passed-over : (f : ℕ → ℕ) (x y : ℕ) → (((n : ℕ) → n ≤ n) → y ≤ 5) → (((n : ℕ) → f (slowly 70001) ≤ n) → x ≤ 0) → (((n : ℕ) → f (slowly 70002) ≤ n) → x ≤ 1) → (((n : ℕ) → f (slowly 70003) ≤ n) → x ≤ 2) → y ≤ 5
passed-over = grind arith

values-first : (X : Type 0) (z : X) (op : X → X → X) (f : ℕ → X) (k : ℕ) (a x : X) (q : X → ℕ) (P Q : Type 0) → a ≡ sigma z op f k → x ≡ f k → (op a x ≡ sigma z op f (k + 1) → P ⊎ Q) → (P → q a ≡ 1) → (Q → q a ≡ 1) → (g : ℕ → ℕ) (u : ℕ) → (((n : ℕ) → g (slowly 300001) ≤ n) → u ≤ 2) → (((n : ℕ) → g (slowly 140002) ≤ n) → u ≤ 1) → (y : X) × (q y ≡ 1)
values-first = grind arith

abbrev total : {X : Type 0} → (X → ℕ) → List X → ℕ
total μ [] = 0
total μ (x ∷ xs) = μ x + total μ xs

abbrev nth : {X : Type 0} → List X → ℕ → X → X
nth [] i d = d
nth (x ∷ xs) zero d = x
nth (x ∷ xs) (suc i) d = nth xs i d

below-total : {X : Type 0} (μ : X → ℕ) (xs : List X) (i : ℕ) (d : X) → i < len xs → μ (nth xs i d) ≤ total μ xs
below-total μ [] i d p = absurd (omega arith)
below-total μ (x ∷ xs) zero d p = omega arith
below-total μ (x ∷ xs) (suc i) d p = let h : μ (nth xs i d) ≤ total μ xs = below-total μ xs i d (omega arith) in omega arith

abbrev Number : Type 0
Number = ℕ

same-fields : (X : Type 0) (μ : X → ℕ) (xs : List (ℕ × X)) (i : ℕ) (x : ℕ × X) → x ≡ nth xs i x → i < len xs → μ x.1 ≤ total {X = Number × X} (λ p. μ p.1) xs
same-fields = grind (arith, below-total)

abbrev Tuple : List (Type 0) → Type 0
Tuple [] = Unit {0}
Tuple (A ∷ r) = A × Tuple r

good : (A : Type 0) → List A → Bool
good A l = true

two-writings : (K V : Type 0) (x y : List (K × (V × Unit {0}))) → x ≡ y → good (Tuple (K ∷ V ∷ [])) y ≡ true → good (K × (V × Unit {0})) x ≡ true
two-writings = grind arith
",
    );
    for name in [
        "plus-one",
        "plus-two",
        "for-all",
        "twice",
        "two-writings",
        "passed-over",
        "values-first",
        "same-fields",
    ] {
        assert_eq!(said[name].0, "admitted", "{}", said[name].2);
    }
}

const NESTED: &str = "data One (T : Type 0) : Type 0 where
  one : One T

abbrev holds : {T : Type 0} → Option T → List (One T) → List (One T)
holds none n = n
holds (some _) n = one ∷ n

abbrev sigs : (T : Type 0) → One T → std.Sorted.Sig {0} (One T)
sigs T one = record { Shape = Option T; count = holds }

abbrev L : Type 0 → Type 0
L T = std.Sorted.Mu (One T) (sigs T) one

pattern abbrev Stop : {T : Type 0} → L T
Stop = std.Sorted.sup none std.Sorted.nil

pattern abbrev More : {T : Type 0} → T → L T → L T
More = λ x r. std.Sorted.sup (some x) (std.Sorted.cons r std.Sorted.nil)

abbrev nodes : {T : Type 0} → L T → ℕ
nodes Stop = 0
nodes (More x r) = suc (nodes r)

";

#[test]
fn a_function_over_a_nested_type_is_written_as_its_call() {
    let text = "abbrev Small : L ℕ → Type 0
Small Stop = Unit {0}
Small (More x r) = x ≤ 5

equal : (l m : L ℕ) → l ≡ m → nodes l ≡ nodes m
equal = grind arith

computed : (l : L ℕ) → l ≡ Stop → nodes l ≡ 0
computed = grind arith

stated : (l r : L ℕ) (x : ℕ) → l ≡ More x r → Small l → x ≤ 5
stated = grind arith

wanted : (l : L ℕ) → l ≡ Stop → Small l
wanted = grind arith

abbrev first : List ℕ → L ℕ → ℕ
first t Stop = len t
first t (More x r) = x

abbrev dropping : ℕ → L ℕ → ℕ
dropping c l = first [] l

dropped : (c : ℕ) (l m : L ℕ) → l ≡ m → dropping c l ≡ dropping c m
dropped = grind arith

abbrev applying : (ℕ → L ℕ) → ℕ
applying f = first [] (f 0)

applied : (f g : ℕ → L ℕ) → f 0 ≡ g 0 → applying f ≡ applying g
applied = grind arith
";
    let steps = kernel_steps("nested-calls", &format!("{NESTED}{text}"));
    for name in [
        "equal", "computed", "stated", "wanted", "dropped", "applied",
    ] {
        assert!(steps[name] < 5_000, "{name}: {}", steps[name]);
    }
}

#[test]
fn a_witness_is_found_in_a_nested_type() {
    let text = "witness : (a b : ℕ) → (t : L ℕ) × (nodes t ≡ b) → a ≡ b → (u : L ℕ) × (nodes u ≡ a)
witness = grind arith
";
    let said = report("nested", &format!("{NESTED}{text}"));
    assert_eq!(said["witness"].0, "admitted", "{}", said["witness"].2);
}

/// A function on one sort that matches two deep leaves a match on another sort, which is no call of it.
#[test]
fn a_match_on_another_sort_is_not_written_as_the_call() {
    let said = report(
        "other-sort",
        "mutual
  data Step : Type 0 where
    assign : ℕ → Step
    block : Steps → Step

  data Steps : Type 0 where
    stop : Steps
    then : Step → Steps → Steps

abbrev leads : Steps → Bool
leads (then (assign _) rest) = leads rest
leads (then (block _) _) = true
leads stop = false

t : (f : ℕ → Step) (b c : Steps) (x n : ℕ) → b ≡ then (f x) c → leads b ≡ true → leads c ≡ false → f x ≡ assign n → ⊥
t f b c x n p q r e = grind_qf
",
    );
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

/// A term that the case puts at another type is not projected from when values are sought.
#[test]
fn a_path_between_types_lends_no_record_to_the_check_of_values() {
    let said = report(
        "record-by-a-path",
        "abbrev T : Bool → Type 0
T true = ℕ
T false = ℕ × ℕ

data D : Type 0 where
  mk : (n : ℕ) → ex n → D

t : (G : (A : Type 0) → A → ℕ) (B : Type 0) (d : Bool) (y : T d) (e : D)
  → ◌≡◌ {A = Type 0} (List B) (ℕ × ℕ) → G (T d) y ≡ G (List B) []
t G B d y e h = grind arith
",
    );
    assert_eq!(said["t"].1, "grind-not-looked-into", "{}", said["t"].2);
}

#[test]
fn a_sort_of_a_mutual_declaration_is_split_on() {
    let said = report(
        "mutual",
        "mutual
  data Rose : Type 0 where
    leaf : ℕ → Rose
    rose : (n : ℕ) → Roses n → Rose

  data Roses : ℕ → Type 0 where
    none-more : Roses zero
    more : {n : ℕ} → Rose → Roses n → Roses (suc n)

abbrev top : Rose → ℕ
top (leaf x) = x
top (rose n k) = 0

abbrev Small : Rose → Type 0
Small (leaf x) = x ≤ 5
Small (rose n k) = Unit {0}

split : (t : Rose) → Small t → top t ≤ 5
split = grind arith

computed : (t : Rose) (x : ℕ) → t ≡ leaf x → top t ≡ x
computed = grind arith

large : (F : ℕ → Type 1) (t : Rose) → Small t → ((n : ℕ) → n ≤ 5 → F n) → F (top t)
large = grind arith

mutual
  data Void : Type 0 where

  data Holds : Type 0 where
    holds-none : Holds
    holds-one : Void → Holds

abbrev of-void : Void → ℕ
of-void v = elim v [ ]

empty : (v : Void) → of-void v ≤ 0
empty = grind arith

false-goal : (t : Rose) → Small t → top t ≤ 4
false-goal = grind arith
",
    );
    for name in ["split", "computed", "large", "empty"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["false-goal"].0, "rejected");
}

#[test]
fn a_function_that_matches_two_deep_computes_under_equations() {
    let text = "data Twig : Type 0 where
  stop : Twig
  stem : ℕ → Twig → Twig
  fork : ℕ → Twig → Twig → Twig

abbrev weight : Twig → ℕ
weight stop = 0
weight (stem p t) = 0
weight (fork v stop r) = 1
weight (fork v (stem p t) r) = weight t + 1
weight (fork v (fork a b c) r) = 0

t : (d l r t : Twig) (v p : ℕ) → fork v l r ≡ d → stem p t ≡ l → weight d ≡ weight t + 1
t = grind arith
";
    let said = report("two-deep", text);
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

#[test]
fn a_field_moves_along_a_function_by_cases() {
    let said = report(
        "along-cases",
        "abbrev both : (n : ℕ) → ℕ × Fin (suc n)
both zero = (0, fz)
both (suc n) = (1, fz)

t : (x y : ℕ) → x ≡ y → (both x).0 ≡ (both y).0
t = grind arith
",
    );
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

#[test]
fn a_refusal_names_the_call_and_not_its_eliminator() {
    let said = report(
        "the-call",
        "data Chain : ℕ → Type 0 where
  stop : Chain 0
  link : {n : ℕ} → ℕ → Chain n → Chain (suc n)

abbrev first-two : {n : ℕ} → Chain (suc n) → ℕ
first-two (link a stop) = a
first-two (link a (link b r)) = a + first-two (link b r)

t : (n : ℕ) (v : Chain (suc n)) → first-two v ≡ 0
t = grind arith

abbrev itself : ℕ → ℕ
itself x = x

u : (x : ℕ) → itself x ≡ 3 → x ≡ 7
u = grind arith

abbrev beside : {n : ℕ} → Chain (suc n) → ℕ → ℕ
beside v _ = first-two v

w : (n a : ℕ) (v : Chain (suc n)) → beside v (a + a + a + a + a + a + a + a + a + a + a + a + a + a + a + a + a + a + a + a + n) ≡ 3 → n ≡ 4
w = grind arith
",
    );
    assert!(!said["w"].2.contains("`beside"), "{}", said["w"].2);
    assert!(
        said["t"].2.contains("look into `first-two"),
        "{}",
        said["t"].2
    );
    assert!(!said["t"].2.contains("elim "), "{}", said["t"].2);
    assert!(said["u"].2.contains("`x` = `3`"), "{}", said["u"].2);
}

#[test]
fn constructors_of_an_indexed_type_are_injective_and_apart() {
    proves(
        "indexed",
        "arith",
        &[
            "(A : Type 0) (n : ℕ) (a b : A) (v w : Row A n) → more a v ≡ more b w → a ≡ b",
            "(n : ℕ) (i : Fin n) (x y : ℕ) → fz ≡ fs i → x ≡ y",
        ],
    );
}

#[test]
fn a_statement_is_read_as_it_computes() {
    proves(
        "computes",
        "arith",
        &[
            "(f : Bool → ℕ) → ((x y : Bool) (p : x ≡ y) → f (p 0) ≤ 3) → (a b : Bool) → a ≡ b → f a ≤ 4",
            "(f : ℕ → ℕ) (K : (n : ℕ) → n < 3 → ℕ) → ((x : ℕ) (p : x < 3) → pick true (f x) (K x p) ≤ 3) → f 2 ≤ 4",
            "(n : ℕ) (K : n < 3 → ℕ) → ((p : n < 3) → pick true n (K p) ≤ 1) → n < 3 → n ≤ 1",
        ],
    );
    let said = report(
        "found-level",
        "found {ℓ} : {A : Type ℓ} (a : A) (l : List A) → size (a ∷ l) ≡ size l + 1
found a l = grind (arith, size-cons a l)
",
    );
    assert_eq!(said["found"].0, "admitted", "{}", said["found"].2);
}

#[test]
fn the_library_that_the_oracle_edits_is_admitted() {
    let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let out = Command::new(common::antt_program())
        .env(
            "ANTT_CACHE_DIR",
            tmp.join(format!("grind-tree-cache-{}", std::process::id())),
        )
        .arg("check")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/trees/grind/src/Proofs.antt"))
        .output()
        .expect("antt runs");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{said}");
}

/// Where its list holds `arith`, `search` asks `grind` when all else has failed.
#[test]
fn search_asks_grind_last() {
    let said = report(
        "search",
        "proved : (l : List ℕ) (i j a : ℕ) → i < len l → get l j ≤ 7 → a ≤ 7 → get (put l i a) j ≤ 7
proved l i j a h p q = search lists

fails : (a : ℕ) → a ≤ 4 → a ≤ 3
fails a h = search lists

left : (y : ℕ) → 1 ≤ expN y
left y = search lists

-- what the searches find stays
value : (X Y : Type 0) (x : X) (q : X ⊎ Y) → (p : X ⊎ Y) × (p ≡ q)
value X Y x q = (search lists, refl)

no-kit : (c d : Color) → code c ≡ code d → c ≡ d
no-kit c d e = search len-put
",
    );
    for name in ["proved", "value"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["fails"].1, "search-no-proof", "{}", said["fails"].2);
    let fails = "`search`: no proof of `a ≤ 3` was found. `grind`: the goal does not follow. The hypotheses hold, and the goal fails, where it asks for `a ≤ 3`, at `a` = `4`";
    assert!(said["fails"].2.contains(fails), "{}", said["fails"].2);
    let asked = "`grind` was asked too, since the list holds `arith`. In its own words: `grind` found no proof";
    assert!(said["left"].2.contains(asked), "{}", said["left"].2);
    assert!(!said["no-kit"].2.contains("grind"), "{}", said["no-kit"].2);
}

/// What the last try may spend goes by `search`'s own bounds, and a computation that runs on leaves the refusal as it was, also if little is left.
#[test]
fn a_last_try_is_bounded() {
    let said = report(
        "last-try",
        "no-fit : (c d : Color) → code c ≡ code d → c ≡ d
no-fit c d e = search arith fits 0

no-lemma : (l : List ℕ) (i j a : ℕ) → i < len l → get l j ≤ 7 → a ≤ 7 → get (put l i a) j ≤ 7
no-lemma l i j a h p q = search lists depth 0

abbrev idle : ℕ → ℕ
idle zero = zero
idle (suc n) = idle n

runs-on : (f : ℕ → ℕ) (a : ℕ) → f (idle 90000000) ≤ 3 → a ≤ 3
runs-on f a h = search arith

abbrev Late : ℕ → ℕ → Type 0
Late a zero = a ≤ 3
Late a (suc n) = Late a n

little-is-left : (f : ℕ → ℕ) (a : ℕ) → f (idle 90000000) ≤ 3 → Late a 300000
little-is-left f a h = search arith steps 3000000

the-check-runs-on : (f : ℕ → ℕ) (a : ℕ) → 40 ≤ a → 2 ^ (2 ^ a) ≤ f a → a ≤ 3
the-check-runs-on f a h k = grind arith

abbrev twice : ℕ → ℕ → ℕ
twice zero a = a
twice (suc n) a = twice n (a + 1) + twice n (a + a)

written-out : (a : ℕ) → a ≤ twice 60 a
written-out a = grind arith steps 9000000

at-its-limit : (a : ℕ) → a ≤ twice 60 a
at-its-limit a = search arith
",
    );
    for (name, code) in [
        ("no-fit", "search-no-proof-within-its-bounds"),
        ("no-lemma", "search-no-proof-within-its-bounds"),
        ("runs-on", "search-no-proof-within-its-bounds"),
        ("the-check-runs-on", "grind-count-met"),
        ("little-is-left", "search-no-proof-within-its-bounds"),
        ("written-out", "grind-count-met"),
        ("at-its-limit", "search-no-proof-within-its-bounds"),
    ] {
        assert_eq!(said[name].1, code, "{name}: {}", said[name].2);
    }
    assert!(!said["no-fit"].2.contains("grind"), "{}", said["no-fit"].2);
    assert!(
        said["no-fit"].2.contains("`fits n`"),
        "{}",
        said["no-fit"].2
    );
}

/// No option moves that ceiling, so a module with such a refusal has its checked file.
#[test]
fn a_refusal_at_a_last_trys_ceiling_leaves_a_file() {
    let text = "abbrev idle : ℕ → ℕ\nidle zero = zero\nidle (suc n) = idle n\n
runs-on : (f : ℕ → ℕ) (a : ℕ) → f (idle 90000000) ≤ 3 → a ≤ 3\nruns-on f a h = search arith\n";
    let files = [
        ("Lib.antt", "mod On\nuse scratch.On\n"),
        ("On.antt", &format!("{HEAD}{text}")),
    ];
    let said = String::from_utf8_lossy(&run("kept", &files).stderr).into_owned();
    assert!(said.contains("scratch.On: artifact encoded"), "{said}");
}

/// Where the goal is plainly a proposition `grind` is asked sooner, after the search with the fields. Each goal stands twice: in an `abbrev` `grind` comes last, after searches that fail. (Under a `let`, so that `grind` checks its proof in both.)
#[test]
fn search_asks_grind_early_where_the_goal_is_plainly_a_proposition() {
    let facts = "(A : Type 0) (x : A) (l : List ℕ) (i j a : ℕ) (c : Color) (u : Ring Held red) (v : Ring (λ _. A) red) (w : Spot ℕ) (f : Flags 0) → i < len l → get l j ≤ 7 → a ≤ 7 → ∥ Color ∥₁ → Below";
    let families = "abbrev Held : Color → Type 0
Held red = ℕ
Held green = List Bool
Held blue = Bool

data Ring (S : Color → Type 0) : Color → Type 0 where
  ring-end : {c : Color} → Ring S c
  ring-link : {c d : Color} → S c → Ring S d → Ring S c

data Spot : Type 0 → Type 1 where
  spot : Spot ℕ

data Flags : ℕ → Type 0 where
  flagged : (a b c d e f g h i j k l m n o p q r s t u v w x y z : Bool) → Ring Held red → Flags 0

";
    let order = "get (put l i a) j ≤ 7";
    let goals = [
        (true, order.to_string()),
        (true, format!("({order}) × (c ≡ c) × ∥ Color ∥₁")),
        (true, format!("(7 < get (put l i a) j → ⊥) × ({order})")),
        (true, format!("({order}) × (l ≡ l)")),
        (true, format!("({order}) × (u ≡ u)")),
        (false, format!("({order}) × (v ≡ v)")),
        (false, format!("({order}) × (w ≡ w)")),
        (true, format!("({order}) × (f ≡ f)")),
        (false, format!("({order}) × (x ≡ x)")),
        (false, format!("({order}) × (x ∷ [] ≡ x ∷ [])")),
        (false, format!("({order}) × (A ≡ A)")),
        (false, format!("({order}) × Color")),
        (false, format!("({order}) × Below")),
    ];
    let text: String = (goals.iter().enumerate())
        .flat_map(|(n, (_, goal))| {
            [("", "plain"), ("abbrev ", "read")].map(|(how, name)| {
                format!("{how}{name}{n} : {facts} → {goal}\n{name}{n} A x l i j a c u v w f h p q t below = let it : {goal} = search lists parts 0 in it\n\n")
            })
        })
        .collect();
    let out = run("early", &[("Lib.antt", &format!("{HEAD}{families}{text}"))]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let of = |name: String| {
        let mut all = doc["declarations"].as_array().expect("declarations").iter();
        let d = all
            .find(|d| d["name"] == name.as_str())
            .expect("it is told");
        (
            d["status"].clone(),
            d["steps"]["elaboration"].as_u64().expect("steps"),
        )
    };
    for (n, (early, goal)) in goals.iter().enumerate() {
        let (plain, read) = (of(format!("plain{n}")), of(format!("read{n}")));
        assert_eq!([&plain.0, &read.0], ["admitted"; 2], "{goal}");
        assert_eq!(
            10 * plain.1 < 9 * read.1,
            *early,
            "{goal}: {plain:?}, {read:?}"
        );
    }
}

/// If `grind` runs on there in one computation, the later searches get their turn, and a refusal names the cure.
#[test]
fn an_early_try_that_runs_on_is_broken_off() {
    let said = report(
        "early-runs-on",
        "abbrev idle : ℕ → ℕ
idle zero = 0
idle (suc n) = idle n

built : (f : ℕ → ℕ) (a : ℕ) (c d : Color) → f (idle 90000000) ≤ 3 → c ≡ d → a ≤ 3 → (c ≡ d) × (a ≤ 3)
built f a c d h p q = search arith

told : (f : ℕ → ℕ) (a : ℕ) (c d : Color) → f (idle 90000000) ≤ 3 → a ≤ 3 → (c ≡ d) × (a ≤ 3)
told f a c d h q = search arith

-- the first reading of a clause runs out of steps and goes on to the closure, and so must the second
twice : (f : ℕ → Color) (a c : Color) → a ≡ f (idle 2500) → f (idle 2500) ≡ c → Bool → a ≡ c
twice f a c p q true = search arith fits 5
twice f a c p q false = search arith fits 5
",
    );
    let told = "ran on in one computation and was broken off";
    assert!(said["told"].2.contains(told), "{}", said["told"].2);
    for name in ["built", "twice"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// `search` asks `grind` before it searches for the parts of its goal one by one, and goes on to them if `grind` finds nothing.
#[test]
fn search_asks_grind_before_the_parts() {
    let said = report(
        "before-the-parts",
        "mod _ (P : ℕ → Type 0) (f : ℕ → ℕ) (a b : ℕ) where
  by-grind : P a → a ≡ b → f a ≤ 3 → P b × (f b ≤ 4)
  by-grind p e h = search arith

  by-parts : ((n : ℕ) → (P n → P n) → P (f n)) → a ≤ 3 → P (f a) × (a ≤ 4)
  by-parts s h = search arith

  neither : P a × (a ≤ 4)
  neither = search arith

  named : (g : ℕ → P a) → a ≤ 3 → a ≡ a
  named g h = let r : P a × (a ≤ 4) = search arith in let same : r.0 ≡ g b = λ _. g b in λ _. a

  data-too : a ≤ 3 → a ≡ a
  data-too h = let r : ℕ × (a ≤ 4) = search arith in let same : r.0 ≡ b = λ _. b in λ _. a
",
    );
    for name in ["by-grind", "by-parts", "named", "data-too"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    let told = &said["neither"].2;
    assert!(told.contains("Searched for by itself"), "{told}");
}

/// `omega` holds a function at hand against each atom. One such match stops at `omega`'s share, and so leaves `grind` its turn. So does a rule's match.
#[test]
fn a_long_match_at_an_atom_leaves_grind_its_turn() {
    let nest = |n: usize, list: &str| format!("get ({}{list}{})", "w (".repeat(n), ")".repeat(n));
    let (of_x, of_y) = (nest(400, "x"), nest(401, "y"));
    let text = format!(
        "abbrev w : List ℕ → List ℕ\nw l = put l 0 (len l)\n
t : (x y : List ℕ) → ((d : ℕ) → {of_x} d ≤ 7) → {of_y} 0 ≤ 3 → (a : ℕ) (b : Bool) → a ≤ 3 → pick b a 2 + {of_y} 0 ≤ 6
t x y f h a b p = search arith\n
ruled : (x y : List ℕ) (Q : ℕ → Type 0) (c : ℕ) → (Q ({of_x} 0) → c ≤ 1) → Q ({of_y} 0) → (a : ℕ) (b : Bool) → a ≤ 3 → pick b a 2 ≤ 3
ruled x y Q c r q a b p = search (arith, r)\n
told : (x y : List ℕ) → ((d : ℕ) → {of_x} d ≤ 7) → {of_y} 0 ≤ 9
told x y f = omega arith\n"
    );
    let steps = steps_of("elaboration", "long-match-steps", &text);
    for (name, most) in [("t", 1_000_000), ("ruled", 3_000_000)] {
        assert!(
            steps.get(name).is_some_and(|&it| it < most),
            "{name}: {steps:?}"
        );
    }
    let told = &report("long-match", &text)["told"].2;
    assert!(told.contains("does not follow from what it read"), "{told}");
}

/// A term that is too long to quote whole, and much shorter when computed, is shown computed, and so is a short one beside it. Two that begin alike are told apart.
#[test]
fn a_long_term_is_shown_computed() {
    let (table, ty) = (["a, b"; 80].join(", "), ["ℕ"; 160].join(" × "));
    let goal = format!(
        "(f : ℕ → ℕ) (a b c d : ℕ) → f (first (a, b)) + f (last ({table}, c)) < f (last ({table}, d)) + f (second ({table}))"
    );
    let said = report(
        "long-term",
        &format!(
            "abbrev second : {ty} → ℕ\nsecond t = t.1\n
abbrev last : {ty} × ℕ → ℕ\nlast t = t.160\n
abbrev first : ℕ × ℕ → ℕ\nfirst t = t.0\n
alone : {goal}\nalone f a b c d = grind arith\n
asked : {goal}\nasked f a b c d = search arith\n"
        ),
    );
    for name in ["alone", "asked"] {
        let said = &said[name].2;
        let part = "`f a + f c < f d + f b`";
        let terms = ["`f a` =", "`f b` =", "`f c` =", "`f d` =", part];
        assert!(
            terms.iter().all(|term| said.contains(term)) && !said.contains("a, b, a, b"),
            "{name}: {said}"
        );
    }
}

#[test]
fn a_number_that_it_gives_is_told() {
    let text = "abbrev Chosen : ℕ → Type 0\nChosen i = i < grind arith\n";
    let out = run("chose", &[("Lib.antt", &format!("{HEAD}{text}"))]);
    let report = String::from_utf8_lossy(&out.stdout);
    for kind in ["tactic-chose-data", "tactic-read-by-others"] {
        assert_eq!(report.matches(kind).count(), 1, "{kind}");
    }
}

#[test]
fn a_call_that_nests_too_deep_says_the_way_round() {
    let said = report(
        "slow",
        "abbrev count : ℕ → ℕ
count zero = zero
count (suc n) = count n + 1

shut : ℕ → ℕ
shut zero = zero
shut (suc n) = shut n + 1

in-a-call : (big l : ℕ) → big ≡ count 50000000 → 3 < l → 2 < l
in-a-call big l h p = first_of (grind_qf steps 1000, search, omega)

the-way-round : (big l : ℕ) → big ≡ shut 50000000 → 3 < l → 2 < l
the-way-round big l h p = first_of (grind_qf arith, search arith)

goes-on : (big l : ℕ) → big ≡ count 50000000 → 2 < l → 2 < l
goes-on big l h p = first_of (omega, assumption)

in-place : (big l : ℕ) → big ≡ count 50000000 → 2 < l → 2 < l
in-place big l h p = unfold sealed in first_of (grind, assumption)

abbrev half : ℕ → ℕ
half zero = 0
half (suc zero) = 0
half (suc (suc n)) = half n + 1

by-two : (l : ℕ) → 3 ≡ half 50000000 → 3 ≡ l
by-two l h = assumption

abbrev step : ℕ → ℕ
step zero = 1
step (suc k) = 2

abbrev sums : ℕ → ℕ
sums zero = 0
sums (suc n) = step n + sums n

past-a-helper : (l : ℕ) → 3 ≡ sums 50000000 → 3 ≡ l
past-a-helper l h = assumption

abbrev above : ℕ → ℕ → ℕ
above zero x = x
above (suc n) x = above n x + 1

abbrev copies : ℕ → ℕ → List ℕ
copies zero a = []
copies (suc n) a = a ∷ copies n a

a-long-list : (s : ℕ) → s ≤ 9 → s ≤ len (copies (2 ^ 24) 0)
a-long-list s h = omega

kept-out : (big l : ℕ) → big ≡ count 50000000 → 3 < l → 2 < l
kept-out big l h p = omega only p

with-an-argument : (big l : ℕ) → big ≡ above 50000000 0 → 2 < l → 2 < l
with-an-argument big l h p = first_of (omega, assumption)

opened : (big l : ℕ) → big ≡ shut 50000000 → 3 < l → 2 < l
unfolding shut
opened big l h p = omega

within : count 300000 ≤ 300000
within = omega
",
    );
    for name in [
        "the-way-round",
        "goes-on",
        "in-place",
        "with-an-argument",
        "within",
    ] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    let (_, code, words) = &said["in-a-call"];
    assert_eq!(code, "tactic-nested-too-deep");
    assert!(words.contains("in `count`"), "{words}");
    assert!(words.contains("take `abbrev` off `count`"), "{words}");
    assert!(
        said["by-two"].2.contains("in `half`"),
        "{}",
        said["by-two"].2
    );
    let words = &said["past-a-helper"].2;
    assert!(words.contains("in `sums`"), "{words}");
    assert_eq!(said["a-long-list"].1, "tactic-nested-too-deep");
    let words = &said["opened"].2;
    assert!(
        words.contains("in `shut`") && words.contains("do not unfold"),
        "{words}"
    );
    // (what the call lists is the user's text: its limit is the run's, and no call is gone past for it)
    let listed = "abbrev count : ℕ → ℕ\ncount zero = zero\ncount (suc n) = count n + 1\n
it : (l : ℕ) → ((n : ℕ) → count n ≡ n → 2 < l) → 2 < l\nit l h = first_of (omega (arith, h 50000000 refl), assumption)\n";
    let text = format!("{HEAD}{listed}");
    let out = run_with(
        &["report", "--memory-limit", "512MiB"],
        "listed",
        &[("Lib.antt", &text)],
    );
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    assert_eq!(doc["verdict"], "memory-limit");
    assert_eq!(said["kept-out"].0, "admitted");
}

/// The terms differ only in what stands too deep to be read.
#[test]
fn a_term_is_not_compared_if_a_part_differs() {
    let up = |k: &str| format!("up (up (up (up (up ({k}) e) d) c) b) a");
    let fact = |k: u32| format!("get l (get l (get l ({}))) ≤ x → ", up(&k.to_string()));
    let lists = "(a b c d e l : List ℕ) (x : ℕ)";
    let text = format!(
        "abbrev up : ℕ → List ℕ → ℕ
up n l = most (each (λ y. y + n) l)

apart : {lists} → {}x ≤ x + 1
apart = grind_qf arith steps 150000

joined : {lists} → get l ({}) ≤ x → get l ({}) ≤ x → get l ({}) ≤ x + 1
joined = grind arith
",
        (0..12).map(fact).collect::<String>(),
        up("0"),
        up("1"),
        up("pick true 1 2")
    );
    let said = report("a-part-differs", &text);
    for name in ["apart", "joined"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn code_at_other_levels_is_not_joined() {
    let said = report(
        "other-levels",
        "Same {ℓ} : ℕ → ℕ → Type ℓ → Type 0
Same n i A = n ≡ i

Sure {ℓ} : ℕ → Type 0
Sure n = n ≡ n

abbrev Each {ℓ} : ℕ → Type (ℓ + 1)
Each n = (i : ℕ) → (A : Type ℓ) → Same {ℓ} n i A

types : (z t : ℕ) → z ≡ t → Each {1} t → Each {0} t → Each {0} z
types = grind_qf arith

parts : (z t : ℕ) → z ≡ t → Each {1} t → Each {0} t → Each {0} z
parts = grind arith

functions : (F : (ℕ → Type 0) → Type 0) (z t : ℕ) → z ≡ t → F (λ n. Sure {0} (t + n)) → F (λ n. Sure {1} (t + n)) → F (λ n. Sure {0} (z + n))
functions = grind arith

turned : (F : (ℕ → Type 0) → Type 0) (z t : ℕ) → z ≡ t → F (λ n. Sure {1} (t + n)) → F (λ n. Sure {0} (t + n)) → F (λ n. Sure {0} (z + n))
turned = grind arith

abbrev when {ℓ κ} : {P : Type ℓ} {C : Type κ} → Dec P → (P → C) → C → C
when (yes p) x y = x p
when (no n) x y = y

mod _ {ℓ κ} {K : Type ℓ} {V : Type κ} (eq : (x y : K) → Dec (x ≡ y)) where
  abbrev find : K → List (K × V) → Option V
  find k [] = none
  find k ((j, v) ∷ m) = when (eq k j) (λ _. some v) (find k m)

  calls : (k j : K) (v : V) (m : List (K × V)) → find k m ≡ none → find k (when (eq k j) (λ _. m) ((j, v) ∷ m)) ≡ none
  calls k j v m h = grind_qf arith

abbrev over {ℓ κ} : {P : Type ℓ} (C : ℕ → Type κ) → Dec P → (P → C 0) → C 0 → C 0
over C (yes p) x y = x p
over C (no n) x y = y

families : (P : Type 1) (e f : Dec P) (A : ℕ → Type 0) (B : ℕ → Type 1) (a b : A 0) (c d : B 0) → e ≡ f → (over A e (λ _. a) b ≡ over A f (λ _. a) b) × (over B e (λ _. c) d ≡ over B f (λ _. c) d)
families = grind arith

record Lifted {ℓ} : Type ℓ where
  it : ℕ

abbrev lowered {ℓ} : Lifted {ℓ} → Bool → ℕ
lowered l true = l.it
lowered l false = 0

values : (a : Lifted {0}) (b : Lifted {1}) (e f : Bool) → e ≡ f → (lowered a e ≡ lowered a f) × (lowered b e ≡ lowered b f)
values = grind arith

outer : (a b : Lifted {0}) (g e : Bool) → a ≡ b → e ≡ g → lowered {2} (record { it = lowered a e }) true ≡ lowered b g
outer = grind arith
",
    );
    for name in [
        "types",
        "parts",
        "functions",
        "turned",
        "calls",
        "families",
        "values",
        "outer",
    ] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn a_term_is_not_written_as_a_call_at_other_types() {
    let said = report(
        "other-types",
        "abbrev bind : (ℕ → Option ℕ) → (ℕ → Option ℕ) → ℕ → Option ℕ
bind m k = λ s. elim (m s) [ none ↦ none | some a ↦ k a ]

abbrev choose : {A : Type 0} → Bool → A → A → A
choose true = λ x y. x
choose false = λ x y. y

abbrev guard : Bool → ℕ → Option ℕ
guard c = λ s. choose c (some s) none

t : (g : Bool) (s : ℕ) → bind (guard g) some s ≡ bind (guard g) some s
t g s = grind_qf arith

tried : (g : Bool) (s : ℕ) → bind (guard g) some s ≡ bind (guard g) some s
tried g s = first_of (grind_qf arith, assumption)

last : (g : Bool) (s : ℕ) → bind (guard g) some s ≡ bind (guard g) some s
last g s = first_of (grind arith, grind_qf arith)
",
    );
    for name in ["t", "tried", "last"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn a_lemma_on_a_long_table_is_taken_by_its_call() {
    let table: String = (0..300).map(|k| format!("{} ∷ ", k * 7 % 300)).collect();
    let said = report(
        "long-table",
        &format!(
            "abbrev table : List ℕ
table = {table}[]

t : ((k : ℕ) → k < 300 → get table k < 300) → (i : ℕ) → i < 300 → get table i + 1 < 301
t h i l = grind arith
"
        ),
    );
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

/// `outside` is `inside` with the binders written, which the first attempt proves.
#[test]
fn a_later_attempt_follows_a_stated_type_and_enters_binders_first() {
    let nest = (0..50).fold("a".to_string(), |l, j| {
        format!("(each (then (plus c) (plus {j})) {l})")
    });
    let goal = format!(
        "(a : List ℕ) (c : ℕ) (p q r s t u v w : Bool) → ((m n : ℕ) (xs : List ℕ) (k : ℕ) → get (each (then (plus m) (plus n)) xs) k ≤ get xs k + 1) → ((k : ℕ) → get a k ≤ 3) → Under {nest} (53 + pick p 1 0 + pick q 1 0 + pick r 1 0 + pick s 1 0 + pick t 1 0 + pick u 1 0 + pick v 1 0 + pick w 1 0)"
    );
    let said = report(
        "stated-and-entered",
        &format!(
            "abbrev Each : (ℕ → ℕ → Type 0) → List ℕ → List ℕ → Type 0
Each P [] ys = Unit {{0}}
Each P (x ∷ xs) [] = Unit {{0}}
Each P (x ∷ xs) (y ∷ ys) = P x y × Each P xs ys

abbrev Asks : (ℕ → ℕ → Type 0) → ℕ → List ℕ → Type 0
Asks P x ys = Each P (x ∷ x ∷ x ∷ x ∷ []) ys

stated : (P : ℕ → ℕ → Type 0) (bad : List ℕ → ℕ) → ((xs ys : List ℕ) → Each P xs ys ⊎ (1 ≤ bad ys)) → (x : ℕ) (ys : List ℕ) → bad ys ≡ 0 → Asks P x ys
stated = grind arith

abbrev plus : ℕ → ℕ → ℕ
plus c = λ x. sealed (x + c)

abbrev then : (ℕ → ℕ) → (ℕ → ℕ) → ℕ → ℕ
then f g = λ x. f (g x)

abbrev Under : List ℕ → ℕ → Type 0
Under l n = (k : ℕ) → get l k ≤ n

inside : {goal}
inside = grind arith

outside : {goal}
outside a c p q r s t u v w h g k = grind arith

opened : (b : Below) (h : ex 40) (k : ℕ) → b.n ≤ b.bound + k
opened = grind arith
"
        ),
    );
    for name in ["stated", "inside", "outside", "opened"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn a_later_attempt_takes_values_of_premises_and_equal_functions() {
    let said = report(
        "built-and-equal",
        "abbrev first : List ℕ → Option (ℕ × List ℕ)
first [] = none
first (zero ∷ r) = elim (first r) [ none ↦ none | some (g, t) ↦ some (g, 0 ∷ t) ]
first (suc k ∷ r) = some (suc k, r)

by-the-value : (l : List ℕ) (g : ℕ) (t : List ℕ) → first l ≡ some (g, t) → (0 < g) × (g + most t ≡ most l)
by-the-value [] g t h = cc
by-the-value (zero ∷ r) g t h = grind (arith, by-the-value r)
by-the-value (suc k ∷ r) g t h = grind_qf arith

abbrev walk : List ℕ → ℕ → Option ℕ
walk [] d = some d
walk (a ∷ l) d = either (leb a d) (walk l (d - a + 1)) none

walk-both : (a b : List ℕ) (d e : ℕ) → walk a d ≡ some e → walk (a ++ b) d ≡ walk b e
walk-both [] b d e h = cc
walk-both (x ∷ a) b d e h = grind_qf (arith, walk-both a b (d - x + 1) e)

by-a-premise : (a b : List ℕ) (d : ℕ) → walk a (d + 1) ≡ some (d + 2) → walk b (d + 3) ≡ some d → walk (0 ∷ (a ++ 0 ∷ (b ++ 0 ∷ []))) d ≡ some (d + 1)
by-a-premise a b d p q = grind (arith, walk-both)

abbrev skip : ℕ → List ℕ → List ℕ
skip zero l = l
skip (suc n) [] = []
skip (suc n) (_ ∷ l) = skip n l

above-zero : (m n x : ℕ) (l : List ℕ) → skip m (skip n l) ≡ skip (n + m) l → skip m (skip n l) ≡ skip (suc n + m) (x ∷ l)
above-zero m n x l h = grind arith

above-zero' : (m n x : ℕ) (l : List ℕ) → skip m (skip n l) ≡ skip (n + m) l → skip m (skip n l) ≡ skip (suc n + m) (x ∷ l)
above-zero' m n x l h = grind_qf arith

abbrev sum : List ℕ → ℕ → ℕ
sum [] s = s
sum (a ∷ l) s = sum l (s + a)

functions : (c d e : List ℕ) (x : ℕ) → (λ s. sum c (s + 1)) ≡ sum d → sum d ≡ sum e → sum c (x + 1) ≡ sum e x
functions c d e x p q = grind arith

functions' : (c d e : List ℕ) (x : ℕ) → (λ s. sum c (s + 1)) ≡ sum d → sum d ≡ sum e → sum c (x + 1) ≡ sum e x
functions' c d e x p q = grind_qf arith

two : (f : ℕ → ℕ) (a b : ℕ) → f ≡ (λ x. a) → f ≡ (λ x. b) → f 0 ≡ 3 → a ≡ b
two f a b p q r = grind_qf arith

fields : (f : ℕ × ℕ → ℕ) (p : ℕ × ℕ) → ((a b : ℕ) → f (a, b) ≡ a + b) → f p ≡ p.0 + p.1
fields f p h = grind arith

not-so : (c d : List ℕ) (x : ℕ) → sum c ≡ sum d → sum c x ≡ sum d (x + 1)
not-so c d x p = grind_qf arith
",
    );
    let proved = "by-the-value by-a-premise above-zero above-zero' functions functions' two fields";
    for name in proved.split(' ') {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["not-so"].1, "grind-goal-fails");
}

#[test]
fn a_later_attempt_sees_a_recursion_through_its_table() {
    let said = report(
        "through-the-table",
        "mutual
  data Stmt : Type 0 where
    skip : Stmt
    set : ℕ → Stmt
    both : Block → Block → Stmt
  data Block : Type 0 where
    done : Block
    next : Stmt → Block → Block

abbrev or : Bool → Bool → Bool
or true _ = true
or false b = b

mod _ (same : ℕ → Bool) where
  unfoldable mutual
    writes : Stmt → Bool
    writes (set y) = same y
    writes (both t e) = or (any t) (any e)
    writes _ = false

    any : Block → Bool
    any done = false
    any (next s b) = or (writes s) (any b)

flags-alone : (f : ℕ → Bool) (t e : Block) (ok : ℕ → ℕ → Bool) (a b : ℕ) → or (any f t) (any f e) ≡ false → (any f t ≡ false → a ≡ 0) → (any f e ≡ false → b ≡ 0) → pick (ok a b) a b ≡ 0
unfolding any
flags-alone f t e ok a b w h k = grind_qf arith steps 100000

followed : (f : ℕ → Bool) (t e : Block) (ok : ℕ → ℕ → Bool) (a b : ℕ) → or (any f t) (any f e) ≡ false → (any f t ≡ false → a ≡ 0) → (any f e ≡ false → b ≡ 0) → pick (ok a b) a b ≡ 0
unfolding any
followed f t e ok a b w h k = first_of (grind_qf arith steps 100000, omega arith)

mod _ (val : ℕ → Option ℕ) (small : (c n : ℕ) → val c ≡ some n → n < 16) where
  abbrev bind : {A B : Type 0} → Option A → (A → Option B) → Option B
  bind none f = none
  bind (some a) f = f a

  pairs : List ℕ → Option (List ℕ)
  pairs (c ∷ d ∷ r) = bind (val c) λ hi. bind (val d) λ lo. bind (pairs r) λ t. some ((hi * 16 + lo) ∷ t)
  pairs _ = some []

  bytes : (cs bs : List ℕ) → pairs cs ≡ some bs → All (λ a. a < 256) bs
  unfolding pairs
  bytes (c ∷ d ∷ r) bs h = grind (arith, small, bytes r) steps 200000
  bytes _ bs h = grind arith
",
    );
    for name in ["flags-alone", "followed", "bytes"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn the_last_look_computes_calls_and_steps_powers_and_levels_are_told() {
    let said = report(
        "computed-and-stepped",
        "data Spot : Type 0 where
  idle : Spot
  holding : ℕ → Spot

abbrev ticket : Spot → Option ℕ
ticket idle = none
ticket (holding t) = some t

unseen : (p q : Spot) (t u : ℕ) → ((a b : ℕ) → ticket p ≡ some a → ticket q ≡ some b → a < b) → p ≡ holding t → q ≡ holding u → t < u
unseen p q t u h e f = grind arith

abbrev at : List ℕ → ℕ → Option ℕ
at [] _ = none
at (a ∷ _) zero = some a
at (_ ∷ l) (suc i) = at l i

moved : (l : List ℕ) (i j a b : ℕ) → ((m : List ℕ) (k v old : ℕ) → at m k ≡ some old → most (put m k v) + old ≡ most m + v) → ((m : List ℕ) (k n v : ℕ) → (n ≡ k → ⊥) → at (put m k v) n ≡ at m n) → (j ≡ i → ⊥) → at l i ≡ some (a + 1) → at l j ≡ some b → most (put (put l i a) j (b + 1)) ≡ most l
moved l i j a b h g n p q = grind arith

pow-add : (a m n : ℕ) → a ^ (m + n) ≡ a ^ m * a ^ n → a ^ (m + suc n) ≡ a ^ m * a ^ suc n
pow-add a m n h = grind arith

power : (a b : ℕ) → a ≡ suc b → 3 ^ a ≡ 3 * 3 ^ b
power a b h = grind_qf arith

data Up {ℓ} {A : Type ℓ} (f : A → ℕ) : List A → Type ℓ where
  up1 : (x : A) → Up f (x ∷ [])
  up2 : {x y : A} {r : List A} → f x ≤ f y → Up f (y ∷ r) → Up f (x ∷ y ∷ r)

level {ℓ} : (A : Type ℓ) (f : A → ℕ) (x y : A) → f x < f y → Up f (x ∷ y ∷ [])
level A f x y h = grind (arith, up1, up2)
",
    );
    for name in ["unseen", "moved", "pow-add", "power", "level"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// `own` never reads `size`, whose remainders and differences are split on in the first attempt. `beside` needs the means of both later ones.
#[test]
fn a_record_that_code_names_counts_last_in_a_later_attempt() {
    let said = report(
        "held-record",
        "data Ty : Type 0 where
  int : ℕ → Ty
  both : Ty → Ty → Ty

abbrev round : ℕ → ℕ → ℕ
round k e = e + (k - e % k) % k

abbrev align : Ty → ℕ
align (int n) = n
align (both a b) = align a + (align b - align a)

abbrev bytes : Ty → ℕ
bytes (int n) = n
bytes (both a b) = round (align (both a b)) (round (align b) (bytes a) + bytes b)

record Sem : Type 0 where
  size : ℕ
  tag : ℕ

abbrev mem : Ty → Sem
mem t = record { size = bytes t; tag = 0 }

abbrev tag_of : Sem → ℕ
tag_of T = T.tag

abbrev own : Sem → ℕ → ℕ → ℕ
own T x y = tag_of T + x + y

abbrev large : Ty → Ty → Ty → Ty → Ty
large a b c d = both (both (both a b) (both c (int 8))) (both (both d a) (both (both b c) (both d (int 4))))

held : (A : Type 0) (f : A → ℕ → ℕ) (u v : A) (a b c d : Ty) (P : (ℕ → ℕ → ℕ) → Type 0) → u ≡ v → P (own (mem (large a b c d))) → (λ x. f u x) ≡ f v
held = grind arith steps 100000

applied : (F : ℕ → ℕ → ℕ) (k n : ℕ) → F ≡ own (record { size = k; tag = n + 1 }) → 1 ≤ F 0 0
applied = grind arith

joined : (P : (ℕ → ℕ → ℕ) → Type 0) (p : Pt) (k : ℕ) → p ≡ record { x = 3; y = k } → P (own (record { size = p.x; tag = p.y })) → P (own (record { size = 3; tag = k }))
joined = grind arith

unread : (P : (ℕ → ℕ → ℕ) → Type 0) (g : ℕ → ℕ) (V : Type 0) (a : ℕ) → ((m : ℕ) → g m ≡ g m → V) → P (own (record { size = g a; tag = 0 })) → V
unread = grind arith

beside : (a b c d : Ty) (P : (ℕ → ℕ → ℕ) → Type 0) → P (own (mem (large a b c d))) → (A : Type 0) (f : A → ℕ → ℕ) (u v : A) (m n k z w : ℕ) → u ≡ v → m ≡ n → (k < 9 → z + w ≤ 3) → k < 5 → (((λ x. f u x) ≡ f v) × (w ≤ 4)) × (m ≡ n)
beside a b c d P h A f u v m n k z w p e q l = rw e ((grind arith steps 100000, omega arith), refl)
",
    );
    for name in ["held", "applied", "joined", "unread", "beside"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// The second search may take 4,500,000 steps, which is more than the run's limit, and takes 2,000.
#[test]
fn a_try_is_not_left_out_for_the_limit_of_the_run() {
    let text = format!(
        "{HEAD}abbrev bind : (ℕ → Option ℕ) → (ℕ → Option ℕ) → ℕ → Option ℕ
bind m k = λ s. elim (m s) [ none ↦ none | some a ↦ k a ]

abbrev choose : {{A : Type 0}} → Bool → A → A → A
choose true = λ x y. x
choose false = λ x y. y

t : (g : Bool) (s : ℕ) → bind (λ n. choose g (some n) none) some s ≡ bind (λ n. choose g (some n) none) some s
t g s = grind_qf arith
"
    );
    let words = ["check", "--step-limit", "1000000"];
    let out = run_with(&words, "under-a-limit", &[("Lib.antt", &text)]);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
}

/// The power costs more than the run's limit and less than the search may take. If it were left out, the call would give the other side.
#[test]
fn a_power_is_not_left_out_for_the_limit_of_the_run() {
    let text = format!(
        "{HEAD}t : (b e : ℕ) → b ≡ 3 → e ≡ 50000 → (10 ≤ b ^ e) ⊎ Unit {{0}}
t b e p q = grind arith
"
    );
    let words = ["report", "--step-limit", "500000"];
    let out = run_with(&words, "power-under-a-limit", &[("Lib.antt", &text)]);
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("ResourceLimit"), "{said}");
    // (one that costs more than the search may take is left out under any limit)
    let text = format!(
        "{HEAD}t : (b e : ℕ) → b ≡ 3 → e ≡ 170000 → (x y : ℕ) → x ≤ b ^ e → y ≤ x → y ≤ b ^ e + 1
t b e p q x y h k = grind arith
"
    );
    let words = ["check", "--step-limit", "500000"];
    let out = run_with(&words, "dear-under-a-limit", &[("Lib.antt", &text)]);
    assert!(out.status.success());
    // (a try does not pay for it from its own share, and a lower limit that suffices changes nothing)
    for (by, limit, passes) in [("grind", "1000000", true), ("search", "2600000", true)] {
        let text = format!(
            "{HEAD}t : (b e : ℕ) → b ≡ 3 → e ≡ 50000 → (k : ℕ) × (k ≤ b ^ e) × (3 ≤ k)
t b e p q = {by} arith
"
        );
        for words in [&["check"][..], &["check", "--step-limit", limit]] {
            let out = run_with(words, "last-under-a-limit", &[("Lib.antt", &text)]);
            assert_eq!(out.status.success(), passes, "{by} {words:?}");
        }
    }
}

#[test]
fn work_that_is_charged_afterward_stays_within_the_steps() {
    let said = report(
        "long-product",
        "abbrev rep : ℕ → ℕ → ℕ
rep zero x = x
rep (suc n) x = x + rep n x

abbrev sq : ℕ → ℕ
sq a = a * a

t : (x y : ℕ) → sq (sq (rep 255 x)) ≤ y
t x y = grind_qf arith steps 100000

u : (h : ℕ → ℕ) (c : ℕ) → (Tower h 40 → c ≤ 3) → c ≤ 4
u = grind_qf arith steps 1000000000
",
    );
    assert_eq!(said["t"].1, "grind-goal-fails", "{:?}", said["t"]);
    assert_eq!(said["u"].1, "grind-goal-fails", "{:?}", said["u"]);
}

#[test]
fn statements_of_other_forms_over_the_same_parts_are_two_hypotheses() {
    let both = "(h : (n : ℕ) → And (f n ≤ 3) (g n ≤ 3))";
    let one = "(k : (n : ℕ) → (f n ≤ 3) ⊎ (g n ≤ 3))";
    let text = format!(
        "data And (X Y : Type 0) : Type 0 where
  both : X → Y → And X Y

t1 : (f g : ℕ → ℕ) {both} {one} (a : ℕ) → f a + g a ≤ 6
t1 f g h k a = grind arith

t2 : (f g : ℕ → ℕ) {one} {both} (a : ℕ) → f a + g a ≤ 6
t2 f g k h a = grind arith

record Three (X Y Z : Type 0) : Type 0 where
  x : X
  y : Y
  z : Z

t3 : (f g : ℕ → ℕ) (h : (n : ℕ) → Three (f n ≤ 3) (g n ≤ 3) (f n + g n ≤ 5)) (k : (n : ℕ) → f n + g n ≤ 5 → (f n ≤ 3) × (g n ≤ 3)) (a : ℕ) → f a ≤ 3
t3 = grind arith
"
    );
    for (name, said) in report("sum-and-pair", &text) {
        assert_eq!(said.0, "admitted", "{name}: {}", said.2);
    }
}

/// Facts about a value that is a hole.
#[test]
fn facts_about_a_hole_serve_a_call() {
    let said = report(
        "about-a-hole",
        "apart : ⊥
apart = let x : Color = ? in let a : x ≡ red = ? in let b : x ≡ green = ? in grind arith

bounds : (f : ℕ → ℕ) → ((x : ℕ) → f x ≤ 1) → ((x : ℕ) → 3 ≤ f x) → ⊥
bounds f up down = let x : ℕ = ? in let a = up x in let b = down x in grind_qf arith

under : (P : ℕ → ℕ → Type 0) → ℕ
under P = let x : ℕ = ? in let a : (n : ℕ) → P n x = ? in let b : P 0 x = search in 0

a-blank : (f : ℕ → ℕ) → ((x : ℕ) → f x ≤ 1) → ((x : ℕ) → 3 ≤ f x) → (ℕ → ℕ → ℕ) → ℕ
a-blank f up down g = let x : ℕ = ? in let y = g x _ in let r : ⊥ = omega (arith, up x, down x) in ?

unnamed : (p q r : ℕ) → (p ≤ 1 → q + r ≤ 3) → p ≤ 1 → ((k : ℕ) → k ≤ k) → ℕ
unnamed p q r h k l = let x : ℕ = ? in let f : x ≡ 0 → r ≤ 3 = λ _. omega (arith, l x) in 0

two : ⊥
two = let x : Color = ? in let y : Color = ? in let a : x ≡ red = ? in let b : y ≡ green = ? in grind arith
",
    );
    assert_eq!(said["two"].0, "rejected");
    for name in ["apart", "bounds", "under", "a-blank", "unnamed"] {
        assert_eq!(said[name].0, "has-holes", "{name}: {}", said[name].2);
    }
}

/// What holds a hole may come to say anything, and a proof that names a hole does not end a row.
#[test]
fn no_goal_is_said_to_fail_beside_a_hole() {
    let said = report(
        "beside-a-hole",
        "inside : (a b : ℕ) → a ≤ b
inside a b = let y : List (a ≤ b) = ? ∷ [] in grind

under : {T : Type 0} (a b : ℕ) → (T → a ≤ b) → ℕ
under a b f = 0

in-a-type : (a b : ℕ) → ℕ
in-a-type a b = under {T = List ?} a b (λ x. grind)

between : {m : ℕ} (a b : ℕ) → (a ≤ m → m ≤ b → a ≤ b) → ℕ
between a b f = 0

a-row : (a b : ℕ) (P : Type 0) → P → (P → a ≤ b) → ℕ
a-row a b P p g = between {m = ?} a b (λ h k. first_of (grind_qf only (h, k), grind only (p, g)))

a-family : (a b : ℕ) (P : (n : ℕ) → Fin n → Type 0) (f : ℕ → ℕ) → f a ^ 2 ≤ b
a-family a b P f = grind only P
",
    );
    for name in ["inside", "in-a-type", "a-family"] {
        assert_eq!(said[name].1, "grind-not-looked-into", "{name}");
        assert!(!said[name].2.contains("every instance"), "{name}");
    }
    assert_eq!(said["a-row"].0, "has-holes", "{}", said["a-row"].2);
}

/// Two clauses go down the literal, and nothing reads its end.
#[test]
fn reify_reads_a_literal_once() {
    let text = "data N : Type 0 where
  one_more two_more : N → N

abbrev rn : N → ℕ
rn (one_more a) = suc (rn a)
rn (two_more a) = suc (suc (rn a))

data U : Type 0 where
  uv : ℕ → U
  ua : U → N → U

abbrev ru : List ℕ → U → ℕ
ru env (uv i) = get env i
ru env (ua a b) = ru env a + rn b

t : (x : ℕ) → (vs : List ℕ) × (e : U) × ru vs e ≡ x + 40
t x = reify uv
";
    assert!(steps_of("elaboration", "reify", text)["t"] < 20_000);
}

#[test]
fn first_of_makes_the_next_call_where_one_is_refused() {
    let said = report(
        "first_of",
        "Shut : ℕ → Type 0
Shut n = n ≤ n + 1

mod _ (f : ℕ → ℕ) (n : ℕ) where
  no-path : ((m : ℕ) → f m ≤ m) → f n ≤ n + 1
  no-path le = first_of (cc, grind arith)

  unread : (P : ℕ → Type 0) → P n → P n
  unread P p = first_of (omega arith, search)

  third : ((m : ℕ) → f m ≤ m) → f n ≤ n + 1
  third le = first_of (search, omega arith, grind (arith, le))

  nested : ((m : ℕ) → f m ≤ m) → f n ≤ n + 1
  nested le = first_of (first_of (search, omega arith), first_of (grind (arith, le)))

  unused : (h : f n ≡ n) → f n ≡ n
  unused h = first_of (search, cc, first_of (cc, grind (arith, f h)))

  neither : f n ≡ n
  neither = first_of (search, cc)

  broke-off : ((m : ℕ) → f m ≤ m) → f n ≤ n + 1
  broke-off le = first_of (search arith steps 50, grind (arith, le))

  left-open : ((m : ℕ) → f m ≡ m) → n ≤ n + 1
  left-open e = first_of (rw e, omega arith)

  blank : ((m : ℕ) → f m ≡ m) → f n ≡ n
  blank e = first_of (search e, rw (e _))

  a-value : (P : ℕ → Type 0) → ((m : ℕ) → P (f m)) → (i : ℕ) × P i
  a-value P _ = grind arith

  a-value-told : (P : ℕ → Type 0) → (p : Wr → (m : ℕ) → P (f m)) → (i : ℕ) × P i
  a-value-told P p = first_of (grind arith, grind (arith, p (wr 0) 7))

  fails : n + 1 ≤ n
  fails = first_of (search, grind arith, search arith steps 50)

  fails-with-a-term : ((m : ℕ) → f m ≤ m) → n + 1 ≤ n
  fails-with-a-term le = first_of (first_of (grind (arith, le n), cc), search arith steps 50)

  cut-short : ((a : ℕ) → a + 1 ≤ a → ℕ → ℕ) → n ≤ n + 1
  cut-short two = first_of (search (two n (grind arith) n), omega arith)

  no-call : n ≡ n
  no-call = first_of (search, refl)

  a-set : n ≡ n
  a-set = first_of (search, arith)

  an-instance : ((m : ℕ) → m ≡ m) → n ≤ n + 1
  an-instance e = first_of (rw e, omega arith)

  a-loop : ((m : ℕ) → f m ≡ f (f m)) → f n ≤ f n + 1
  a-loop e = first_of (simp e, omega arith)

  an-entry : (P : Type 0) → P → ((m : ℕ) → f m ≤ m) → f n ≤ n + 1
  an-entry P p le = first_of (omega (arith, p), grind arith)

  read-to-the-end : n ≤ n → n ≤ n + 1
  read-to-the-end h = first_of (omega (arith, ← h, f h), omega arith)

  to-mend : f n ≡ n
  to-mend = first_of (search, grind_qf len-put, cc)

  shut : Shut n
  shut = first_of (assumption, omega arith)

  who-looked : (P : ℕ → Type 0) → P n
  who-looked P = first_of (omega arith, hlevel, search)
",
    );
    assert_eq!(said["a-value"].1, "grind-outside-the-fragment");
    for name in [
        "no-path",
        "unread",
        "an-instance",
        "a-loop",
        "an-entry",
        "third",
        "nested",
        "broke-off",
        "left-open",
        "blank",
        "a-value-told",
        "cut-short",
    ] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    for (name, words) in [
        ("read-to-the-end", "expected type `ℕ`"),
        ("to-mend", "takes facts alone"),
        ("shut", "name it on an `unfolding` line"),
        ("who-looked", "`search`: no proof"),
        ("unused", "expected type `ℕ`"),
        ("neither", "`search`: no proof"),
        ("fails", "the goal does not follow"),
        ("fails-with-a-term", "the goal does not follow"),
        ("no-call", "`first_of` takes a list of calls"),
        ("a-set", "`first_of` takes a list of calls"),
    ] {
        assert!(said[name].2.contains(words), "{name}: {}", said[name].2);
    }
}

#[test]
fn a_call_that_first_of_cannot_make_is_noted() {
    for (call, notes) in [("grind_qf len-put", 1), ("omega", 0), ("cc", 0)] {
        let text = format!("t : (P : Type 0) → P → P\nt P p = first_of ({call}, assumption)\n");
        let out = run("noted", &[("Lib.antt", &format!("{HEAD}{text}"))]);
        let report = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            report.matches("passed over this call").count(),
            notes,
            "{call}"
        );
    }
}

/// `omega` proves the goal only in its last steps.
#[test]
fn a_call_that_first_of_cannot_make_leaves_the_others_their_turn() {
    for row in [
        "grind_qf len-put, omega arith",
        "omega arith, grind_qf len-put",
        "cc (g _), omega arith",
        "omega arith, cc (g _)",
        "first_of (cc (g _), cc), omega arith",
    ] {
        let text = format!(
            "t : (f : ℕ → ℕ) → ((m : ℕ) → f m ≡ m) → (p q r : ℕ) → (p ≤ 1 → q + r ≤ 0) → p ≤ 1 → r ≡ 0
t f g p q r h k = first_of ({row})
"
        );
        let said = report("cannot-make", &text);
        assert_eq!(said["t"].0, "admitted", "{row}: {}", said["t"].2);
    }
}

/// Each call passes only in a later attempt.
#[test]
fn a_call_passes_alike_wherever_it_stands() {
    let mut text = "abbrev go : List ℕ → ℕ → ℕ
go [] a = a
go (y ∷ r) a = go r (a + y)

abbrev less : ℕ → ℕ → ℕ
less zero n = zero
less (suc m) zero = suc m
less (suc m) (suc n) = less m n

mod _ (P : ℕ → Type 0) (F : (ℕ → ℕ) → ℕ) (g : List ℕ → ℕ → ℕ) (f : ℕ → ℕ) (a k u v : ℕ) (xs : List ℕ) (e : u ≡ v) where
"
    .to_string();
    let fired = "((r : List ℕ) (b : ℕ) → go r b ≡ g r b) → go (a ∷ xs) 0 ≡ g xs (0 + a)";
    let towers = fired.replace("→ go (a", "→ (((a + 1) ^ 3 + 1) ^ 3 + 1) ^ 3 ≤ k → go (a");
    let towers = towers.as_str();
    let both = fired.replace("0 ≡ g xs (0 + a)", "0 < g xs (0 + a) + 2 ^ k");
    let far = "F (λ x. f (x + 1)) ≤ 3 → 5 ≤ F (λ x. f (1 + x)) → a ≤ k";
    let calls = [
        (fired, "simp h"),
        ("((n : ℕ) → P (less n 0)) → P (less (suc k) 1)", "search h"),
        ("ℕ → 0 < 2 ^ k", "omega arith"),
        (towers, "omega (arith, h)"),
        (&both, "omega (arith, h)"),
        ("ℕ → a ^ suc k ≡ a ^ k * a", "grind arith"),
        (far, "grind_qf arith"),
    ];
    let places = [
        ("GOAL", "λ h. CALL"),
        ("GOAL", "λ h. first_of (CALL, cc)"),
        ("GOAL", "λ h. first_of (cc, CALL, cc)"),
        ("(GOAL) × (GOAL)", "(λ h. CALL, λ h. CALL)"),
        ("GOAL", "unfold sealed in λ h. CALL"),
        (
            "(GOAL) × ℕ × (u ≡ v)",
            "rw e (λ h. CALL, elim u [ zero ↦ zero | suc j ↦ j ], refl)",
        ),
    ];
    for (i, (goal, call)) in calls.iter().enumerate() {
        for (j, (around, proof)) in places.iter().enumerate() {
            let (goal, proof) = (around.replace("GOAL", goal), proof.replace("CALL", call));
            text += &format!("  t{i}_{j} : {goal}\n  t{i}_{j} = {proof}\n");
        }
    }
    let said = report("alike", &text);
    assert!(said.contains_key("t6_5"));
    for (name, (status, _, words)) in said {
        assert_eq!(status, "admitted", "{name}: {words}");
    }
}

/// Each link rewrites in what a call computes to, and reads its last argument once.
#[test]
fn a_chain_of_rw_costs_by_its_links() {
    let chain = |name: &str, links: usize, right: &str| {
        let each = |of: &dyn Fn(usize) -> String| (0..links).map(of).collect::<String>();
        format!(
            "{name} : (G : List ℕ → ℕ) {}→ G ({}[]) ≡ {right} (G ({}[]))\n{name} G {}= {}refl{}\n\n",
            each(&|i| format!(
                "(m{i} : ℕ × (ℕ → ℕ)) (y{i} k{i} : ℕ) (at{i} : iter m{i} k{i} ≡ y{i}) "
            )),
            each(&|i| format!("iter m{i} k{i} ∷ iter m{i} (suc k{i}) ∷ ")),
            each(&|i| format!("y{i} ∷ m{i}.1 y{i} ∷ ")),
            each(&|i| format!("m{i} y{i} k{i} at{i} ")),
            each(&|i| format!("rw at{i} (")),
            ")".repeat(links)
        )
    };
    let text = format!(
        "{HEAD}abbrev iter : ℕ × (ℕ → ℕ) → ℕ → ℕ\niter m zero = m.0\niter m (suc k) = m.1 (iter m k)\n\n{}{}",
        chain("right", 16, ""),
        chain("wrong", 16, "suc")
    );
    let out = run("chain", &[("Lib.antt", &text)]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let all = doc["declarations"].as_array().expect("declarations");
    let [right, wrong] = [2, 1].map(|back| &all[all.len() - back]);
    assert_eq!(right["status"], "admitted", "{right}");
    let steps = wrong["steps"]["elaboration"].as_u64().expect("steps");
    assert!(wrong["status"] == "rejected" && steps < 300_000, "{steps}");
}

/// The `search` in the entry waits in vain for the type of `x`, and that refusal is no call's of the row.
#[test]
fn a_nested_row_keeps_the_refusal_of_a_call_in_a_listed_term() {
    let said = report(
        "nested-row",
        "g : {A : Type 0} → (A → ℕ) → ℕ
g f = 0

abbrev unread : ℕ → ℕ
unread n = first_of (first_of (omega (g (λ x. search)), cc), assumption)

abbrev last : ℕ → ℕ
last n = first_of (first_of (cc, assumption, cc (g (λ x. search))), assumption)
",
    );
    for name in ["unread", "last"] {
        assert!(said[name].2.contains("the type of `x`"), "{said:?}");
    }
}

#[test]
fn first_of_goes_on_after_a_call_inside_a_listed_term() {
    let rows = [
        ("rw (l a (omega arith) le), cc", "admitted"),
        ("rw (l _ (omega arith) le), cc", "admitted"),
        ("simp (l _ (omega arith)), cc", "admitted"),
        ("simp (l a (omega arith)), cc", "admitted"),
        ("rw (l a (grind arith) le), assumption", "admitted"),
        ("cc, grind (arith, l a (omega arith) le)", "admitted"),
        ("omega (arith, l a (rw h p) le), cc", "admitted"),
        ("cc, omega (arith, rw h at p)", "admitted"),
        ("omega (arith, l a (search l steps 50) le), cc", "admitted"),
        ("cc (l a (omega arith) le, l a true), cc", "`true` is not"),
        (
            "cc, omega (l a (omega arith) le, l a true)",
            "`true` is not",
        ),
        ("omega (l a (omega arith) ?), cc", "`omega`: the goal"),
        ("cc, omega (l a (omega arith) ?)", "`omega`: the goal"),
        ("omega (arith, l a (search l steps 50) ?), cc", "broke off"),
        ("rw p, cc (l a (omega arith) le), rw p", "`omega`: the goal"),
    ];
    for (row, told) in rows {
        let text = format!(
            "mod _ (f g : ℕ → ℕ) (l : (n : ℕ) → 0 < n → n ≤ 5 → f n ≡ n) (a : ℕ) (le : a ≤ 5) (p : 0 < g a) where
  t : f a ≡ a → f a ≡ a
  t h = first_of ({row})
"
        );
        let said = report("in-a-listed-term", &text);
        let (status, _, words) = &said["t"];
        assert!(status == told || words.contains(told), "{row}: {words}");
    }
}

#[test]
fn a_listed_pair_is_read_past_a_refused_call() {
    let text = "t : (f : ℕ → ℕ) (g : ℕ × ℕ → ℕ) (p q : ℕ × ℕ) → ((x y : ℕ) → g (x, y) ≡ x) → ((g p ≡ p.0) × (g q ≡ q.0) → f 0 ≡ 0) → f 0 ≡ 0
t f g p q l u = first_of (rw (u (rw l, rw l)))
";
    assert_eq!(report("listed-pair", text)["t"].0, "admitted");
}

/// `rw` opens `by_test`, which moves the goal of the row.
#[test]
fn a_row_is_made_at_the_computed_goal() {
    for row in [
        "omega arith, assumption",
        "first_of (omega arith, assumption), assumption",
        "assumption, first_of (assumption, omega arith)",
        "hlevel, search",
    ] {
        let text = format!(
            "abbrev Cond : ℕ → ℕ → Type 0
Cond zero m = m ≤ 5
Cond (suc n) m = ⊥

abbrev by_test : (ℕ → ℕ) → ℕ → ℕ → ℕ
by_test h a b = elim (h a) [ zero ↦ b | suc _ ↦ a ]

t : (h : ℕ → ℕ) (x : ℕ) → h x ≡ zero → (ℕ → 3 ≤ 5) → (h x ≡ zero) × Cond (by_test h x zero) 3
t h x e l = rw e (refl, first_of ({row}))
"
        );
        let said = report("made-again", &text);
        assert_eq!(said["t"].0, "admitted", "{row}: {}", said["t"].2);
    }
}

/// A check that has waited for `rw`'s match is not read again once it is made.
#[test]
fn a_check_that_waited_keeps_no_row_from_going_on() {
    let text = "abbrev turned : (ℕ → Bool) → ℕ → Bool
turned f n = elim (f n) [ true ↦ false | false ↦ true ]

abbrev Post : Bool → ℕ → ℕ → Type 0
Post false a b = a % b ≡ a
Post true a b = a ≡ b

mod _ (small : (a b : ℕ) → a < b → a % b ≡ a) (a b : ℕ) (h : a < b) where
  made : (g : ℕ → ℕ) (P : ℕ → Type 0) → ((x : ℕ) → P x → g x ≡ x) → g a ≡ a → g a + a % b ≡ a + a
  made g P l e = first_of (rw (small _ _ (omega arith), l), omega (arith, small a b h))
  unmade : (f : ℕ → Bool) (n : ℕ) → f n ≡ true → (f n ≡ true) × Post (turned f n) a b
  unmade f n e = rw e (refl, first_of (omega arith, rw (small _ _ (omega arith))))
  ill_typed : a % b ≡ a → a % b ≡ a
  ill_typed e = first_of (rw (small _ _ (omega (arith, h h))), assumption)
";
    let said = report("waited", text);
    let status = |name: &str| said[name].0.as_str();
    assert_eq!(
        ["made", "unmade", "ill_typed"].map(status),
        ["admitted", "admitted", "rejected"]
    );
}

/// The first call proves the goal, and a term that the second lists leaves a blank of its own open.
#[test]
fn a_blank_of_a_later_list_bars_no_proof() {
    let text = "abbrev turned : (ℕ → Bool) → ℕ → Bool
turned f n = elim (f n) [ true ↦ false | false ↦ true ]

abbrev Post : Bool → ℕ → ℕ → Type 0
Post false a b = a ≤ b
Post true a b = a ≡ b

mod _ (f : ℕ → Bool) (n a b : ℕ) (e : f n ≡ true) (h : a < b) (small : (x y : ℕ) → x < y → x % y ≡ x) where
  a_call : (f n ≡ true) × Post (turned f n) a b
  a_call = rw e (refl, first_of (omega arith, simp (small _ _ (assumption))))
  ill_typed : (f n ≡ true) × Post (turned f n) a b
  ill_typed = rw e (refl, first_of (omega arith, simp (small _ _ (assumption (h h)))))

under_a_binder : (g : ℕ × ℕ → ℕ) → ((x y : ℕ) → g (x, y) ≡ x) → (p : ℕ × ℕ) → g p ≡ p.0
under_a_binder g l p = first_of (rw l, simp (λ (x : ℕ). l x _))

in_a_pair : (g : ℕ × ℕ → ℕ) → ((x y : ℕ) → g (x, y) ≡ x) → (p q : ℕ × ℕ) → p ≡ p → (g p ≡ p.0) × (g q ≡ q.0)
in_a_pair g l p q e = rw e (first_of (rw l, simp (λ (x : ℕ). l x _)), rw l)
";
    let said = report("later-list", text);
    let status = |name: &str| said[name].0.as_str();
    assert_eq!(
        ["a_call", "under_a_binder", "in_a_pair", "ill_typed"].map(status),
        ["admitted", "admitted", "admitted", "rejected"]
    );
}

/// The check around the row still goes by what is known, and still waits for a blank that a list names.
#[test]
fn a_blank_of_a_list_keeps_the_later_tries_of_the_check_around_it() {
    let text = "beside : (P : Type 0) {A : Type 0} → P → A → P
beside P p a = p

at : {B G : Type 0} → (B → G) → B → G
at f x = f x

mod _ (f : ℕ → ℕ) (F : Type 0 → ℕ) (n a b d : ℕ) (e : a ≡ d) (h : d < b) where
  known : ((x : ℕ) → (x ≡ x → d ≤ b) → f x ≡ x) → f n ≡ n
  known l = beside (f n ≡ n) (first_of (omega, rw (l _ (λ q. omega arith)))) n
  waits : ((A : Type 0) → A → (x y : ℕ) → x < y → F A + x % y ≡ x) → F ℕ + a % b ≡ a
  waits l = at (λ x. first_of (rw (l _ x _ _ (rw e h)), cc)) n
";
    let said = report("check-around", text);
    for name in ["known", "waits"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// `rw` lacks only the level of `L`, which the text decides later.
#[test]
fn first_of_waits_for_a_level() {
    let text = "data L {ℓ} : Type ℓ where
  l : L

t : (n : ℕ) → L {0} → ℕ
t n w = let g : (v : L) → v ≡ l → n ≤ n = λ v e. first_of (rw e, omega arith) in let u : w ≡ l → n ≤ n = g w in n
";
    let out = run("level", &[("Lib.antt", &format!("{HEAD}{text}"))]);
    let report = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && !report.contains("passed over this call"));
}

/// This call meets a count of steps and takes the second entry; one that found `Tc 3000000` computed would take the first.
#[test]
fn a_binder_group_that_calls_a_tactic_has_one_type() {
    let call = "Fm n (first_of (search fits 50, search a-one))";
    let said = report(
        "one-type",
        &format!(
            "data A : ℕ → Type 0 where
  a1 : (n : ℕ) → A n

a-one : (n : ℕ) → A n
a-one n = a1 n

abbrev Tc : ℕ → Type 0
Tc zero = ℕ
Tc (suc n) = Tc n

data Fm (n : ℕ) : A n → Type 0 where
  fm : (a : A n) → Fm n a

record R (t : Type 0) (n : ℕ) : Type 0 where
  dear : t
  good : A n

arrows : (n : ℕ) (c : R (Tc 3000000) n) (x y z : {call}) → x ≡ y → y ≡ z → ℕ
arrows n c x y z p q = 0

inner : (n : ℕ) (c : R (Tc 3000001) n) (f g : (x y : {call}) → x ≡ y → ℕ) → f ≡ g → ℕ
inner n c f g p = 0

record Fields (n : ℕ) (c : R (Tc 3000002) n) (x y : {call}) : Type 0 where
  same : x ≡ y

mod _ (n : ℕ) (c : R (Tc 3000003) n) (x y : {call}) where
  shared : x ≡ y → ℕ
  shared p = 0

data D (n : ℕ) (c : R (Tc 3000004) n) : Type 0 where
  d : (f g : (x : {call}) → D n c) → D n c

one-domain : (n : ℕ) (c : R (Tc 3000004) n) (h : Fm n (a-one n) → D n c) → D n c
one-domain n c h = d h h

beside : (n : ℕ) (c : R (Tc 3000005) n) (P : ℕ → Type 0 → Type 0) (x y : P _ ({call})) (f : (T : Type 0) → P 0 T → P 1 T → ℕ) → f _ x y ≡ 0 → ℕ
beside n c P x y f p = 0

blanks : (P : Type 0 → (n : ℕ) → n ≡ n → Type 0) (f : P ℕ 0 refl → P Bool 0 refl → ℕ) (x y : P _ 0 search) → f x y ≡ 0 → ℕ
blanks P f x y p = 0

blanks-apart : (P : Type 0 → (n : ℕ) → n ≡ n → Type 0) (f : P ℕ 0 refl → P Bool 0 refl → ℕ) (x : P _ 0 search) (y : P _ 0 search) → f x y ≡ 0 → ℕ
blanks-apart P f x y p = 0
"
        ),
    );
    for (name, (status, _, message)) in &said {
        // (a type with a call in it is read once, so it cannot leave a blank to each name)
        let open = ["beside", "blanks"].contains(&name.as_str());
        assert_eq!(
            status,
            if open { "rejected" } else { "admitted" },
            "{name}: {message}"
        );
        assert_eq!(
            message.contains("give each name a binder of its own"),
            open,
            "{name}: {message}"
        );
    }
}

/// Each reading of the call is a task of its own: it meets a count of steps, and none finds `Tc 3000000` computed.
#[test]
fn a_call_in_a_type_that_is_read_twice_gives_one_term() {
    let call = "first_of (search fits 50, search (same (elim red [ red ↦ blue | _ ↦ blue ])))";
    let over = |n: u32| format!("(F : Color → Type 0) (c : R (Tc {n}))");
    let (dear, cheap) = (over(3000000), over(3));
    let said = report(
        "one-term",
        &format!(
            "abbrev Tc : ℕ → Type 0
Tc zero = ℕ
Tc (suc n) = Tc n

record R (t : Type 0) : Type 0 where
  dear : t
  good : Color

same : Color → Color
same c = c

faces : {dear} (i : 𝕀) → [ i = 0 ∨ i = 1 ] → F ({call}) → ℕ
faces F c i = λ _. 0

subtype : {dear} (i : 𝕀) → Color [ i = 0 ∨ i = 1 ↦ {call} ] → ℕ
subtype F c i x = 0

data Constructors {dear} : Type 0 where
  d e : F ({call}) → Constructors F c

abbrev Leaves : {dear} → ℕ → ℕ → Type 0
Leaves F c zero zero = ℕ
Leaves F c m n = F ({call})

line : {dear} (x : F (same blue)) (i : 𝕀) → F (same blue)
line F c x i = com 0 1 (j. F ({call})) x [ i = 0 ↦ j. x ]

ok_faces : {cheap} (i : 𝕀) → [ i = 0 ∨ i = 1 ] → F ({call}) → ℕ
ok_faces F c i = λ _. 0

ok_group : {dear} (x y : F ({call})) → x ≡ y → ℕ
ok_group F c x y p = 0

ok_stated : (P : ℕ → Type 0) (W : (T : Type 0) → T → Type 0) (a b : ℕ) (p : a ≡ b) (h : P a) (x y : W _ (rw p at h)) → x ≡ y → ℕ
ok_stated P W a b p h x y q = 0

ok_line : {cheap} (x : F c.good) (i : 𝕀) → F c.good
ok_line F c x i = com 0 1 (j. F ({call})) x [ i = 0 ↦ j. x ]

data E : Type 0 where
  e0 : E
  e1 : ℕ → E
  e2 : ℕ → ℕ → E

abbrev OkLeaves : (F : Color → Type 0) (x : E) (c : Color) → Type 0
OkLeaves F e0 c = ℕ
OkLeaves F x c = F (search (same c))

abbrev ok_term : (G : 𝕀 → Type 0) (a : G 0) (b : G 1) (i : 𝕀) → [ i = 0 ∨ i = 1 ] → G i
ok_term G a b i = first_of (assumption, search (let x : G 0 = elim red [ red ↦ a | _ ↦ a ] in x))
"
        ),
    );
    let fine = "faces subtype Constructors Leaves line ok_faces ok_group ok_stated ok_line OkLeaves ok_term";
    for name in fine.split(' ') {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// Each side of a face reads the call. The later one would find `Tc 3000000` computed, and take the first entry.
#[test]
fn a_call_under_a_face_ends_alike_on_each_side() {
    let call = "first_of (search fits 50, search red)";
    let under = |face: &str| {
        format!(
            "(F : Color → Type 0) (c : R (Tc 3000000)) (φ : 𝔽) (i j : 𝕀) → [ {face} ] → F ({call}) → ℕ"
        )
    };
    let (open, two, turned, met) = (
        under("φ"),
        under("i = 0 ∨ i = 1"),
        under("i = 1 ∨ i = 0"),
        under("j = i ∨ φ"),
    );
    let said = report(
        "under-a-face",
        &format!(
            "abbrev Tc : ℕ → Type 0
Tc zero = ℕ
Tc (suc n) = Tc n

record R (t : Type 0) : Type 0 where
  dear : t
  good : Color

open-face : {open}
open-face F c φ i j = λ x. 0

two : {two}
two F c φ i j = open-face F c (i = 0 ∨ i = 1) i j

turned : {turned}
turned F c φ i j = two F c φ i j

met : {met}
met F c φ i j = open-face F c (j = i ∨ φ) i j

abbrev term : R (Tc 3000000) → (i : 𝕀) → [ i = 0 ∨ i = 1 ] → Color
term c i = {call}

ends : (c : R (Tc 3000000)) → term c 0 ≡ term c 1
ends c = refl

uses-the-face : (x y : ℕ) (p : x ≡ y) (i j : 𝕀) (h : p j ≡ 3) → [ j = i ] → [ i = 0 ] → x ≤ 3
uses-the-face x y p i j h = let w = p i in grind arith

same : Color → Color
same c = c

in-its-text : R (Tc 3000000) → (i : 𝕀) → Color
in-its-text c i = search (same (hcom 0 1 red [ i = 1 ↦ k. {call} | i = 0 ↦ k. {call} ]))
"
        ),
    );
    for (name, (status, _, message)) in &said {
        assert_eq!(status, "admitted", "{name}: {message}");
    }
}

#[test]
fn a_call_under_a_face_is_refused_in_the_words_it_has_under_none() {
    let said = report(
        "refused-under-a-face",
        "under : (X : Type 0) (x y : X) (i : 𝕀) → [ i = 0 ] → x ≡ y
under X x y i = search

plain : (X : Type 0) (x y : X) (i : 𝕀) → x ≡ y
plain X x y i = search
",
    );
    assert_eq!(said["under"].0, "rejected");
    assert_eq!(said["under"].2, said["plain"].2);
}

/// A call in a clause or in a case of an `elim` tries all that it tries in a lemma.
#[test]
fn a_call_in_a_match_proves_what_it_proves_in_a_lemma() {
    let goal = "(x y w : ℕ) → y ≤ w → x * y ≤ x * w";
    let text = format!(
        "data U : Type 0 where
  z : U
  s : U → U

data V : U → Type 0 where
  vn : V z
  vc : {{n : U}} → ℕ → V n → V (s n)

clauses : Bool → {goal}
clauses true x y w h = grind arith
clauses false x y w h = grind arith

binders : Bool → {goal}
binders true = grind arith
binders false = λ x y w h. let k : ℕ = x + y in grind arith

flat : Bool → {goal}
flat b x y w h = elim b [ true ↦ grind arith | false ↦ grind arith ]

nested : List ℕ → List ℕ → {goal}
nested [] l x y w h = grind arith
nested (u ∷ v) l x y w h = elim l [ [] ↦ grind arith | a ∷ [] ↦ elim v [ c ∷ (d ∷ e) ↦ grind arith | _ ↦ grind arith ] | a ∷ (b ∷ r) ↦ grind arith ]

motive : List ℕ → {goal}
motive l x y w h = elim l as (λ _. x * y ≤ x * w) [ [] ↦ grind arith | a ∷ [] ↦ grind arith | a ∷ (b ∷ r) ↦ grind arith ]

tail : List ℕ → {goal}
tail = elim [ [] ↦ grind arith | a ∷ (r → hr) ↦ λ x y w h. grind arith ]

solved : {{n : U}} → V n → V n → {goal}
solved vn vn x y w h = grind arith
solved (vc a r) (vc b q) x y w h = grind arith

copies : List ℕ → List ℕ → {goal}
copies [] [] x y w h = grind arith
copies _ _ x y w h = grind arith

tuple : ℕ × ℕ → {goal}
tuple (a, b) x y w h = grind arith

unnamed : (p : ℕ × ℕ) (l : List ℕ) (y w : ℕ) → y ≤ w → p.0 * y ≤ p.0 * w
unnamed (_, _) [] y w h = grind arith
unnamed (_, _) (_ ∷ _) y w h = grind arith

helper : List ℕ → {goal}
helper [] x y w h = grind arith
helper (a ∷ r) x y w h = grind (arith, same)
  where
    same : a ≤ a
    same = grind arith

helper_in_copies : (l : List ℕ) (c : Color) → {goal}
helper_in_copies [] red x y w h = grind arith
helper_in_copies l c x y w h = by_cases true
  where
    by_cases : Bool → x * y ≤ x * w
    by_cases true = grind arith
    by_cases false = grind arith

recursive : List ℕ → {goal}
recursive [] x y w h = grind arith
recursive (a ∷ r) x y w h = let ih : x * y ≤ x * w = recursive r x y w h in grind arith

shut : ℕ
shut = 0

beside_a_form : Bool → {goal}
beside_a_form true x y w h = unfold shut in grind arith
beside_a_form false x y w h = grind arith

an_elim_listed : List ℕ → {goal}
an_elim_listed [] x y w h = grind arith
an_elim_listed (a ∷ r) x y w h = grind (arith, (let k : ℕ = elim r [ [] ↦ 0 | b ∷ q ↦ b ] in k))

under_a_binder : List ℕ → {goal}
under_a_binder [] x y w h = grind arith
under_a_binder (a ∷ r) x y w h = grind (arith, λ (k : ℕ). under_a_binder r 0 0 0 (omega arith))

under_a_face : Bool → (x y w : ℕ) → y ≤ w → ℕ
under_a_face true x y w h = let k : (i : 𝕀) → [ i = 0 ] → x * y ≤ x * w = λ i. grind arith in 0
under_a_face false x y w h = 0
"
    );
    for (name, said) in report("in-a-match", &text) {
        assert_eq!(said.0, "admitted", "{name}: {}", said.2);
    }
}

/// A call that lists a recursive call, or sees one through a `let` or a name, is made once too. No recursive call here gives the goal. One that only its place determines is read there.
#[test]
fn the_step_of_an_induction_proves_what_a_lemma_proves() {
    let goal = "(x y w : ℕ) → y ≤ w → x * y ≤ x * w";
    let at_0 = "0 0 0 (omega arith)";
    let text = format!(
        "data U : Type 0 where
  z : U
  s : U → U

data V : U → Type 0 where
  vn : V z
  vc : {{n : U}} → ℕ → V n → V (s n)

listed : List ℕ → {goal}
listed [] x y w h = grind arith
listed (a ∷ r) x y w h = grind (arith, listed r {at_0})

bound : List ℕ → {goal}
bound [] x y w h = grind arith
bound (a ∷ r) x y w h = let ih = bound r {at_0} in grind arith

short : List ℕ → ℕ → ℕ → {goal}
short [] k m x y w h = grind arith
short (a ∷ r) k m x y w h = grind (arith, short r k m 0 0)

indexed : {{n : U}} → V n → {goal}
indexed vn x y w h = grind arith
indexed (vc a r) x y w h = grind (arith, indexed r {at_0})

named : {{n : U}} → V n → (k : ℕ) × ({goal})
named = elim [ vn ↦ (0, grind arith) | vc a (r → hr) ↦ (hr.0, let k = hr.0 in grind arith) ]

named_and_listed : {{n : U}} → V n → {goal}
named_and_listed = elim [ vn ↦ grind arith | vc a (r → hr) ↦ λ x y w h. grind (arith, hr {at_0}) ]

two_down : List ℕ → {goal}
two_down [] x y w h = grind arith
two_down (a ∷ []) x y w h = grind arith
two_down (a ∷ (b ∷ r)) x y w h = grind (arith, two_down r {at_0}, two_down (b ∷ r) {at_0})

in_a_case : List ℕ → {goal}
in_a_case [] x y w h = grind arith
in_a_case (a ∷ r) x y w h = elim (a + 1) [ zero ↦ grind (arith, in_a_case r {at_0}) | suc zero ↦ grind arith | suc (suc k) ↦ first_of (assumption (in_a_case r {at_0}), grind arith) ]

in_the_goal : List ℕ → (x w : ℕ) → (y : ℕ) × (y ≤ w) × (x * y ≤ x * w)
in_the_goal [] x w = (0, omega arith, grind arith)
in_the_goal (a ∷ r) x w = ((in_the_goal r 0 w).0, (in_the_goal r 0 w).1, grind (arith, (in_the_goal r 0 w).1))

data Tg : ℕ → Type 0 where
  tg : (k : ℕ) → Tg k

abbrev same : (A : Type 0) → (i : 𝕀) → Type 0 [ i = 0 ↦ A | i = 1 ↦ A ]
same A i = A

told_by_its_place : (k : ℕ) → Tg (k + 1) → List ℕ → Tg k
told_by_its_place k t [] = tg k
told_by_its_place k t (a ∷ r) = let w : Tg 3 = rw (same (Tg 3)) (told_by_its_place _ (tg 4) r) in tg k

mutual
  one : List ℕ → {goal}
  one [] x y w h = grind arith
  one (a ∷ r) x y w h = grind (arith, other r {at_0})
  other : List ℕ → {goal}
  other [] x y w h = grind arith
  other (a ∷ r) x y w h = grind (arith, one r {at_0})
"
    );
    for (name, said) in report("induction", &text) {
        assert_eq!(said.0, "admitted", "{name}: {}", said.2);
    }
}

/// A proof may name a blank from outside the call: it holds whatever that comes to.
#[test]
fn a_proof_names_no_unknown() {
    let hide = ["between", "and", "has", "from", "more", "split", "cases"];
    let hide = hide.map(|h| format!("let {h} = 0 + 0 in ")).concat();
    let calls = ["grind", "grind_qf"].map(|t| {
        format!(
            "  {t}_left : a ≤ suc b
  {t}_left = let z = between _ in {hide}{t} arith

  {t}_idle : a ≤ b → f a ≤ f a + b
  {t}_idle h = let z = cases _ in {hide}{t} arith

  {t}_record_idle : a ≤ b → f a ≤ f a + b
  {t}_record_idle h = let z = split _ refl in {hide}{t} arith

  {t}_two_that_fit : a ≤ suc b
  {t}_two_that_fit = let n : ℕ = _ in let z = has n in let k = from n in let y : a ≤ suc b = ({hide}{t} arith) in at_3 n refl y

  {t}_wanted : a ≤ suc b
  {t}_wanted = let z = more _ in {hide}{t} arith

  {t}_solved_later : a ≤ suc b
  {t}_solved_later = let n : ℕ = _ in let z = and n in let y : (m : ℕ) × (m ≤ b) × (a ≤ m) = ({hide}{t} arith) in at_3 n refl (omega (arith, y.1, y.2))
"
        )
    });
    let text = format!(
        "mod _ (f : ℕ → ℕ) (g : Pt → ℕ) (a b : ℕ) (between : ℕ → (m : ℕ) × (a ≤ m) × (m ≤ b)) (and : (n : ℕ) → (f n ≤ n) × ((m : ℕ) × (a ≤ m) × (m ≤ b)))
    (P : ℕ → Type 0) (has : (n : ℕ) → P (f n)) (from : (n : ℕ) → P (f n) → a ≤ b)
    (more : (n : ℕ) → a + n ≤ b)
    (split : (p : Pt) → p.x ≡ a → pick (evenb p.y) (f p.y) (g p) ≡ b) (cases : (n : ℕ) → pick (evenb n) (f n) a ≡ b) (at_3 : (n : ℕ) → n ≡ 3 → a ≤ suc b → a ≤ suc b) where
{}",
        calls.join("\n")
    );
    for (name, said) in report("unknowns", &text) {
        let status = match name.rsplit('_').next() {
            Some("left" | "idle" | "wanted") => "rejected",
            _ => "admitted",
        };
        assert_eq!(said.0, status, "{name}: {}", said.2);
        let named = said.2.contains("replace the `_` at");
        assert_eq!(named, status == "rejected", "{name}: {}", said.2);
    }
}

/// Terms that are alike may differ in type: none is put for an argument or projected from unchecked. And a premise's call is computed only if it comes soon.
#[test]
fn what_is_computed_is_well_typed_and_short() {
    let said = report(
        "crossed-call",
        "data Two : Type 0 where
  one two : Two

abbrev n2 : Two → Option ℕ
n2 one = some 1
n2 two = some 2

q : (J : (A : Type 0) → Option A) (K : ℕ → ℕ) (W : Option Two → Type 0) → ◌≡◌ {A = Type 0} Bool Two → J Bool ≡ some true → W (J Two) → ((y : Two) (z : ℕ) → J Two ≡ some y → n2 y ≡ some z → z ≡ 2) → K 0 ≡ 2
q = grind arith

abbrev heavy : ℕ → Option ℕ
heavy m = either (evenb (m + 9000000)) (some 1) none

abbrev sum : List ℕ → ℕ → ℕ
sum [] s = s
sum (a ∷ l) s = sum l (s + a)

long : (K : ℕ → ℕ) (W : ℕ → Type 0) → ((m y : ℕ) → heavy m ≡ some y → K m ≤ y) → W (K 1) → (c d : List ℕ) (x z a b : ℕ) → (λ s. sum c (s + 1)) ≡ sum d → a ≡ suc b → (sum c (x + 1) ≡ sum d x) × (z ^ a ≡ z ^ b * z)
long = grind arith

abbrev PP : Type 0
PP = ◌≡◌ {A = ℕ} 1 1

projected : (C : (A : Type 0) → A) (F : (A : Type 0) → A → ℕ) (W : PP × PP → Type 0) → ◌≡◌ {A = Type 0} PP (PP × PP) → C PP ≡ refl → W (C (PP × PP)) → ((x y : PP) → F (PP × PP) (x, y) ≡ 2) → F PP refl ≡ 3
projected = grind arith

abbrev Fam : Two → Type 0
Fam one = ℕ
Fam two = Bool

record Cls (A : Type 0) : Type 0 where
  val : A → ℕ

axiom K : (A : Type 0) → A → ℕ
axiom mk : (y : Two) → Fam y
axiom law : (y : Two) ⦃d : Cls (Fam y)⦄ → K Two y ≤ d.val (mk y)

looked_up : ◌≡◌ {A = Type 0} Bool Two → K Bool true ≤ 3
looked_up = grind (arith, law)
",
    );
    assert_eq!(said["long"].0, "admitted", "{}", said["long"].2);
    for name in ["q", "looked_up", "projected"] {
        assert_eq!(said[name].1, "grind-not-looked-into", "{}", said[name].2);
    }
}

#[test]
fn what_is_matched_or_multiplied_is_checked_first() {
    let said = report(
        "held",
        "g {ℓ} : Type ℓ → ℕ
g A = 0

universe : (n : ℕ) → ((A : Type 1) → n + g A ≤ g A) → g {0} (ℕ → ℕ) ≤ 0 → g {1} (Type 0) ≤ 0 → n ≤ 3
universe = grind arith

abbrev W : ℕ → Type 0
W zero = ℕ → ℕ
W (suc _) = ℕ

abbrev app : (n : ℕ) → W n → ℕ
app zero f = f 0
app (suc _) m = m

abbrev V : ℕ → Type 0
V zero = ℕ
V (suc n) = W n

abbrev at : ((A : Type 0) → ℕ → A → ℕ → ℕ → ℕ) → (k : ℕ) → V k → ℕ → ℕ
at G zero x y = 0
at G (suc n) x y = G (W n) n x y (app n x)

mod _ (G : (A : Type 0) → ℕ → A → ℕ → ℕ → ℕ) (h : (k : ℕ) (x : V k) (y : ℕ) → at G k x y ≤ 3) where
  successor : G ℕ 1 2 7 2 ≤ 3
  successor = grind arith

  no_function : G ℕ 0 2 7 5 ≤ 3
  no_function = grind arith

abbrev less : ℕ → ℕ
less zero = 0
less (suc n) = n

no_number : (G : (X : Type 0) → X → Type 0) → (ℕ × ℕ) ≡ ℕ → G (ℕ × ℕ) (1, 2) → (m : ℕ) × G ℕ (less m) × (less (less m) ≤ 3)
no_number = grind arith

nor_here : (n : ℕ) (k : (X : Type 0) → X → ℕ) → (ℕ × ℕ) ≡ ℕ → k (ℕ × ℕ) (1, 2) ≡ 2 → ((m : ℕ) → k ℕ (less m) ≡ 2 → less (less m) ≤ n) → n ≤ 3
nor_here = grind arith

data Line : Type 0 where
  a b : Line
  ab : (i : 𝕀) → Line [ i = 0 ↦ a | i = 1 ↦ b ]

joined : (n : ℕ) (x y : Line) → x ≡ a → y ≡ b → n ≤ 3 → (x ≡ y → ⊥) ⊎ (n ≤ 3)
joined = grind arith

long : (x y : ℕ) → 2 ^ 8000000 * (2 ^ 8000000 * (2 ^ 8000000 * x)) ≤ y
long x y = grind arith steps 400000
",
    );
    for name in ["universe", "successor", "joined"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["long"].1, "grind-count-met");
    for name in ["no_function", "no_number", "nor_here"] {
        assert!(
            said[name].1.starts_with("grind-"),
            "{name}: {}",
            said[name].2
        );
    }
}

#[test]
fn an_idle_bound_on_a_factor_does_not_lose_a_remainder() {
    let said = report(
        "idle-bound",
        "t : (h w i j : ℕ) → i < h → j < w → (i * w + j) % w ≡ j\nt h w i j p q = grind arith\n",
    );
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

#[test]
fn a_listed_hypothesis_is_taken_apart_once() {
    let said = report(
        "listed-twin",
        "data Mem (x : ℕ) : List ℕ → Type 0 where
  here : {y : ℕ} {l : List ℕ} → x ≡ y → Mem x (y ∷ l)
  there : {y : ℕ} {l : List ℕ} → Mem x l → Mem x (y ∷ l)

t : (x y : ℕ) → Mem x (y ∷ []) → x ≡ y
t x y h = grind (arith, h)
",
    );
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

#[test]
fn values_are_tried_as_lists_only_at_a_type_of_lists() {
    let said = report(
        "like-lists",
        "data Tree : Type 0 where
  leaf : Tree
  node : ℕ → (Bool → Tree) → Tree

abbrev nodes : Tree → ℕ
nodes leaf = 0
nodes (node _ k) = suc (nodes (k true) + nodes (k false))

branching : (t : Tree) → nodes t ≡ 0
branching t = grind arith

mutual
  data One : Type 0 where
    one : One
  data More : Type 0 where
    more : ℕ → More → More

abbrev added : More → ℕ → ℕ
added (more n r) k = added r (n + k)

of_a_block : (m : More) (a : ℕ) → added m 1 ≡ a
of_a_block m a = grind_qf arith
",
    );
    assert_eq!(said["branching"].1, "grind-goal-fails");
    assert_eq!(said["of_a_block"].1, "grind-qf-not-from-the-facts");
}

/// Beside long tests on the goal's numbers, the further attempt finds first what a hypothesis tells.
#[test]
fn a_split_that_does_not_branch_goes_first() {
    let any = |of: &[u32]| Vec::from_iter(of.iter().map(|k| format!("same c {k}"))).join(" || ");
    let text = format!(
        "infixr 2 ◌||◌
abbrev ◌||◌ : Bool → Bool → Bool
true || _ = true
false || b = b

abbrev is_eq : Ordering → Bool
is_eq Ordering.eq = true
is_eq _ = false

abbrev same : ℕ → ℕ → Bool
same a b = is_eq (compare a b)

abbrev odd : ℕ → Bool
odd c = {}

abbrev mild : ℕ → Bool
mild c = not (odd c) || {}

by_grind_qf : (x c : ℕ) → mild c ≡ false → mild x ≡ true → same x c ≡ true → x ≡ c
by_grind_qf = grind_qf arith steps 500000

by_grind : (x c : ℕ) → mild c ≡ false → mild x ≡ true → same x c ≡ false
by_grind = grind arith

settled : (x c : ℕ) → mild c ≡ false → mild x ≡ true → x < 5 → c < x → isLe (compare x c) ≡ mild c
settled = grind_qf arith steps 500000
",
        any(&[
            0, 9, 10, 13, 32, 33, 34, 35, 37, 38, 39, 42, 44, 45, 46, 58, 62, 63, 64, 91, 92, 93,
            96
        ]),
        any(&[37, 64, 96, 38, 42, 33, 124, 62, 63, 45, 46, 34, 39])
    );
    for (name, said) in report("forced", &text) {
        assert_eq!(said.0, "admitted", "{name}: {}", said.2);
    }
}

/// A sum counts as a factor of a product that is written so.
#[test]
fn a_sum_counts_as_a_factor() {
    let at = |x: &str| format!("(a o j r c : ℕ) → {x} < r → j < c → {x} * c + j < r * c");
    let goals = ["a", "(a + o)", "(a + a)", "(2 * a)", "suc a", "(a * o)"].map(at);
    let text: String = (goals.iter().enumerate())
        .map(|(n, goal)| {
            let call = ["grind arith", "first_of (grind arith, omega arith)"][n % 2];
            format!("t{n} : {goal}\nt{n} a o j r c h k = {call}\n\n")
        })
        .collect();
    for (name, said) in report("factor", &text) {
        assert_eq!(said.0, "admitted", "{name}: {}", said.2);
    }
}

/// The kernel checks a wide record once, not at each place.
#[test]
fn a_wide_record_is_bound_once() {
    let fields = |each: &dyn Fn(usize) -> String| (0..12).map(each).collect::<String>();
    let text = format!(
        "record Wide (A : Type 0) : Type 0 where
{}
record Out (A : Type 0) : Type 0 where
  w : Wide A
  said : ℕ

abbrev out : {{A : Type 0}} → Wide A → ℕ → Out A
out w n = record {{ w = w; said = n }}

mod _ {{A : Type 0}} (t : A → Bool) (put : (ℕ → A) → ℕ → ℕ → A) where
  abbrev lower : Wide A → ℕ → Out A
  lower w r = either (t (w.f0 r) && t (w.f1 r)) (out w 0) (let h : Wide A = record w {{ f2 = put w.f2 r }} in either (t (w.f3 r) && t (w.f2 r)) (out h 1) (out h 0))

  abbrev tell : Wide A → ℕ → Out A
  tell w m = either (t (w.f4 m)) (lower (record w {{ f4 = put w.f4 m }}) m) (out w 0)

  moved : (w : Wide A) (m : ℕ) (u : ℕ → A) → (tell (record w {{ f9 = u }}) m).w ≡ record (tell w m).w {{ f9 = u }}
  moved w m u = grind_qf arith

  under_binders : (w : Wide A) (m : ℕ) (u : ℕ → A) → (tell (record w {{ f9 = u }}) m).said ≡ (tell w m).said
  under_binders = grind arith
",
        fields(&|j| format!("  f{j} : ℕ → A\n"))
    );
    let steps = kernel_steps("wide", &text);
    for (name, most) in [("moved", 120_000), ("under_binders", 50_000)] {
        assert!(steps[name] < most, "{name}: {}", steps[name]);
    }
}

/// What `simp` leaves takes `grind` most of its steps.
#[test]
fn a_call_in_the_last_argument_has_all_its_steps() {
    let names = |x: &str, n: usize| Vec::from_iter((0..n).map(|j| format!("{x}{j}")));
    let row = |of: &[String]| {
        let (last, rest) = of.split_last().expect("one at least");
        (rest.iter().rev()).fold(last.clone(), |row, x| format!("xor {x} ({row})"))
    };
    let turned = |of: &[String]| row(&Vec::from_iter(of.iter().rev().cloned()));
    let (b, c) = (names("b", 5), names("c", 11));
    let long = [c.clone(), vec!["(isLe (compare m n))".to_string()]].concat();
    let text = format!(
        "abbrev xor : Bool → Bool → Bool
xor true b = not b
xor false b = b

abbrev eqb : Bool → Bool → Bool
eqb true b = b
eqb false b = not b

g : Bool × Bool → Bool
g p = p.0

at : (x y : Bool) → g (x, y) ≡ x
unfolding g
at x y = refl

t : (p : Bool × Bool) (u v : Bool) (m n : ℕ) ({b} {c} : Bool) → (either (eqb (g p) p.0) true (eqb ({}) ({})) ≡ true) × ({} ≡ {}) × (g (u, v) ≡ g (u, v))
t p u v m n {b} {c} = simp at (grind arith steps 400000)
",
        row(&long),
        turned(&long),
        row(&b),
        turned(&b),
        b = b.join(" "),
        c = c.join(" ")
    );
    let said = report("another-goal", &text);
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

#[test]
fn a_premise_that_was_proved_serves_again() {
    let said = report(
        "premise-again",
        "unwr : Wr → ℕ
unwr (wr n) = n

abbrev S : Wr → Wr → Type 0
S x y = (unwr x ≤ unwr y) × (unwr y ≤ unwr x)

record N (x y : Wr) : Type 0 where
  l : unwr x < unwr y

two_lemmas : (bad : (x y : Wr) → S x y → N x y → x ≡ y) (good : (x y : Wr) → S x y → x ≡ y) (a b : Wr) → unwr a ≡ unwr b → a ≡ b
two_lemmas bad good a b e = grind arith

twice : (good : (x y : Wr) → S x y → S x y → x ≡ y) (a b : Wr) → unwr a ≡ unwr b → a ≡ b
twice good a b e = grind arith
",
    );
    for name in ["two_lemmas", "twice"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// A constructor's field names an earlier one, or the line of a path moves, so the type is not read into parts.
#[test]
fn a_fact_that_is_not_read_into_parts_serves_whole() {
    let text: String = (["grind", "grind_qf"].iter())
        .map(|by| {
            format!(
                "passed_on_{by} : (P : ℕ → Type 0) → Ex P → Ex P
passed_on_{by} = {by} arith

a_premise_{by} : (a c : ℕ) → (1 ≤ a → Above a) → (Above a → c ≤ 3) → 2 ≤ a → c ≤ 3
a_premise_{by} = {by} arith

carried_{by} : (a b : ℕ) → a ≡ b → Above a → Above b
carried_{by} = {by} arith

over_a_line_{by} : (p : ℕ ≡ ℕ) (a b : ℕ) → PathP (λ i. p i) a b → PathP (λ i. p i) a b
over_a_line_{by} = {by} arith

"
            )
        })
        .collect();
    let head = "from std.Path use PathP

data Ex (P : ℕ → Type 0) : Type 0 where
  ex : (n : ℕ) → P n → Ex P

data Above (a : ℕ) : Type 0 where
  above : (k : ℕ) → a ≡ suc k → Above a

";
    for (name, said) in report("whole", &format!("{head}{text}")) {
        assert_eq!(said.0, "admitted", "{name}: {}", said.2);
    }
}

#[test]
fn products_of_equal_factors_are_equal_in_any_order() {
    let said = report(
        "equal-factors",
        "by_grind : (f : ℕ → ℕ) (x y z : ℕ) → f x ≡ y → f x * z ≡ z * y
by_grind = grind arith

by_grind_qf : (x y z : ℕ) → x ≡ y → x * z ≡ z * y
by_grind_qf = grind_qf arith
",
    );
    for (name, said) in said {
        assert_eq!(said.0, "admitted", "{name}: {}", said.2);
    }
}

/// `f 0` brings `f 1`, which brings `f 2`, and so on.
#[test]
fn a_row_of_new_numerals_waits_for_the_splits() {
    let said = report(
        "climbs",
        "idle : (f : ℕ → ℕ) → ((k : ℕ) → f k ≤ f (suc k)) → f 0 ≡ 1 → (c : Color) → code c < 3
idle f h e c = grind arith

in_turn : (f g : ℕ → ℕ) → ((k : ℕ) → f k ≤ g (suc k)) → ((k : ℕ) → g k ≤ f (suc k)) → f 0 ≡ 1 → (c : Color) → code c < 3
in_turn f g h i e c = grind arith
",
    );
    for name in ["idle", "in_turn"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn a_lemma_gives_a_pair_however_the_two_are_written() {
    let said = report(
        "pair-written",
        "in_a_task : (Q : ℕ → ℕ → Type 0) (h : (x : ℕ) → (n : ℕ) × Q x n) (a : ℕ) → (n : ℕ) × Q a n
in_a_task Q h a = grind arith

axiom P : ℕ → Type 0

axiom up : (x : ℕ) → (n : ℕ) × (x < n) × P n

unfolded : (a : ℕ) → (n : ℕ) × (suc a ≤ n) × P n
unfolded a = grind (arith, up)
",
    );
    for name in ["in_a_task", "unfolded"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// `grind` gives its term in the further attempt, before the next entry is tried.
#[test]
fn an_entry_makes_all_its_attempts_before_the_next() {
    let text = "axiom R : ℕ → ℕ → Type 0

abbrev R2 : ℕ → ℕ → Type 0
R2 a b = R a b

axiom some_r : (x : ℕ) → (n : ℕ) × R2 x n

axiom five : (a : ℕ) → R a 5

abbrev up : ℕ → ℕ
up = λ x. suc x

abbrev at_five : (a : ℕ) (g : ℕ → ℕ) → g a ≡ suc a → (n : ℕ) × R a n
at_five a g e = (5, five a)

abbrev value : (a : ℕ) (g : ℕ → ℕ) → g ≡ up → (n : ℕ) × R a n
value a g e = first_of (grind (arith, some_r), assumption (at_five a g (first_of (cc, assumption))))

reads : (a : ℕ) (g : ℕ → ℕ) (e : g ≡ up) → (value a g e).0 ≡ (some_r a).0
reads a g e = refl
";
    let said = report("entry-whole", text);
    assert_eq!(said["reads"].0, "admitted", "{}", said["reads"].2);
}

const ONLY_NAMED: &str = "abbrev K : {A : Type 0} → A → Type 0 → Type 0
K a B = B

abbrev Sig : (A : Type 0) → (A → Type 0) → Type 0
Sig A B = (x : A) × B x

axiom P : ℕ → Type 0

axiom S : ℕ → Type 0

axiom Q : ℕ → ℕ → Type 0

record Named (a b : ℕ) : Type 0 where
  p : P a
  q : K p (Q a b)

";

/// Nested pairs: `count` fields `Q j x`, each named by the next, and then `last`.
fn named_fields(count: u32, last: &str) -> String {
    (0..count).rev().fold(last.to_string(), |rest, j| {
        format!("(f{j} : Q {j} x) × K f{j} ({rest})")
    })
}

/// Each needs a search after a step that ran on or ran out, or two later means at once.
#[test]
fn a_search_that_is_cut_short_is_followed_by_the_one_that_proves() {
    let named = named_fields(60, "S x");
    let text = format!(
        "{ONLY_NAMED}abbrev iter : (ℕ → ℕ) → ℕ → ℕ → ℕ
iter f zero x = x
iter f (suc n) x = f (iter f n x)

abbrev ack : ℕ → ℕ → ℕ
ack zero = λ n. suc n
ack (suc m) = λ n. iter (ack m) (suc n) 1

data T : Type 0 where
  leaf : T
  node : T → T → T

abbrev mk : ℕ → T → ℕ → T
mk zero t = λ x. t
mk (suc n) t = mk n (node t t)

abbrev less : ℕ → ℕ → ℕ
less zero n = zero
less (suc m) zero = suc m
less (suc m) (suc n) = less m n

abbrev slow : ℕ → ℕ
slow zero = 0
slow (suc n) = slow n

mod _ (g : ℕ → ℕ) (long : (n : ℕ) → g n ≡ ack n n) (low : (k : ℕ) → k < 8 → k ≤ g k) where
  by_grind : (x y z w h d : ℕ) → x < w → y < h → z < d → (z * h + y) * w + x < d * h * w
  by_grind = grind arith

  after_a_long_one : (k x y z w h d : ℕ) → slow 200000 ≤ k → x < w → y < h → z < d → (z * h + y) * w + x < d * h * w
  after_a_long_one = grind arith

  by_search : (x y z w h d : ℕ) → x < w → y < h → z < d → (z * h + y) * w + x < d * h * w
  by_search = search arith

mod _ (F : (ℕ → ℕ) → ℕ) (f : ℕ → ℕ) (p : F (λ x. f (x + 1)) ≤ 3) (q : 5 ≤ F (λ x. f (1 + x))) where
  past_the_near : (h : (ℕ → T) → ℕ) (v : ℕ → T) → h (mk 20 leaf) ≤ 9 → h v ≤ 3
  past_the_near = grind_qf arith steps 80000

  whole_and_far : (x : ℕ) → {named}
  whole_and_far x = grind_qf arith steps 20000

mod _ (g : ℕ × ℕ → ℕ) (p : ℕ × ℕ) (a : ℕ) (at : (x y : ℕ) → g (x, y) ≡ x) (l : (n : ℕ) → less n 0 ≡ n) (q : P (p.0 + a))
    (r : (n : ℕ) → S (slow 300000 + n) → P n) (s : (n : ℕ) → S (slow 300001 + n) → S n) where
  late_and_by_eta : P (g p + less (suc a) 1)
  late_and_by_eta = search (at, l, q, r, s)
"
    );
    for (name, (status, _, words)) in report("cut-short", &text) {
        assert!(["admitted", "axiom"].contains(&&*status), "{name}: {words}");
    }
}

/// A later type that names a field and computes without it does not make the field a value.
#[test]
fn a_field_that_is_only_named_is_proved() {
    let text = format!(
        "{ONLY_NAMED}axiom both : (k : ℕ) → P k × Q k k

a_pair : (n : ℕ) → (p : P n) × K p (Q n n)
a_pair n = grind (arith, both)

a_declared_record : (n : ℕ) → Named n n
a_declared_record n = grind (arith, both)

after_a_value : (n : ℕ) → (k : ℕ) × (k ≡ n) × (p : P k) × K p (Q k k)
after_a_value n = grind (arith, both)

data Even : ℕ → Type 0 where
  start : Even 0
  next : (n : ℕ) → Even n → Even (suc (suc n))

axiom even : (k : ℕ) → Even k × Q k k

a_family : (n : ℕ) → (p : Even n) × K p (Q n n)
a_family n = grind (arith, even)

as_a_premise : (x : ℕ) → ((j : ℕ) → Q j x) → (({}) → S x) → S x
as_a_premise x h k = grind arith

the_last_is_left : (x : ℕ) → ((j : ℕ) → Q j x) → {}
the_last_is_left x h = grind arith steps 100000

{records}axiom f : ℕ → ℕ

halved_once : (x : ℕ) → N4 (f x)
halved_once x = grind (arith, both) steps 20000

still_a_value : (B : P 0 → Type 0) (p q : P 0) → B p → (x : P 0) × B x
still_a_value B p q h = grind arith

abbrev Tw : ℕ → Type 0
Tw zero = P 0
Tw (suc n) = Tw n → Tw n

shared_parts : (B : P 0 → Type 0) (p : P 0) → B p → (x : P 0) × (Tw 30 → B x)
shared_parts B p h = grind arith
",
        named_fields(12, "Q 12 x"),
        named_fields(12, "S x"),
        records = (0..5)
            .map(|k| {
                let inner = match k {
                    0 => "Q x x".to_string(),
                    _ => format!("N{} x", k - 1),
                };
                format!("record N{k} (x : ℕ) : Type 0 where\n  p : P x\n  q : K p ({inner})\n\n")
            })
            .collect::<String>(),
    );
    let all = report("only-named", &text);
    assert!(all.contains_key("the_last_is_left"));
    for (name, said) in all {
        match name.as_str() {
            "the_last_is_left" => assert_eq!(said.1, "grind-not-looked-into", "{}", said.2),
            _ => assert!(
                ["admitted", "axiom"].contains(&&*said.0),
                "{name}: {}",
                said.2
            ),
        }
    }
}

/// The attempt after all others seeks records whole and tries no premise inside itself.
#[test]
fn a_last_attempt_goes_other_ways() {
    let parts = |count: u32, x: &str| {
        let each = (0..count).map(|j| format!("Q {j} {x}"));
        each.collect::<Vec<_>>().join(" × ")
    };
    let text = format!(
        "{ONLY_NAMED}axiom Box : Type 0 → Type 0

axiom merely : {{A : Type 0}} → A → Box A

axiom f : ℕ → ℕ

of_a_lemma : ((j x : ℕ) → P x → Q j x) → Box ((x : ℕ) → P x → {wide})
of_a_lemma h = grind (arith, merely)

in_a_named_field : ((x : ℕ) → x < 4 → f x ≡ 0) → P 0 → (p : P 0) × K p ((q : Box ((x : ℕ) → x < 4 → f x ≡ 1 → {wide})) × K q (Unit {{0}}))
in_a_named_field h p = grind (arith, merely)

with_no_variable : (x : ℕ) → (((P x ⊎ S x) → {some}) → S 0) → ((j : ℕ) → P x → Q j x) → ((j : ℕ) → S x → Q j x) → S 0
with_no_variable x k h g = grind arith

not_needed : (((x : ℕ) → P x → {some}) → S 0) → ((j x : ℕ) → P x → Q j x) → (y : ℕ) → P y → {} × P y
not_needed k h y p = grind arith steps 100000

closed_once : (x a b : ℕ) → a < b → b < a → {named}
closed_once x a b p q = grind arith steps 20000

closed_once_by_grind_qf : (x a b : ℕ) → a < b → b < a → {named}
closed_once_by_grind_qf x a b p q = grind_qf arith steps 20000

after_the_row : ((j x : ℕ) → P x → Q j x) → Box ((x : ℕ) → P x → {wide})
after_the_row h = first_of (grind (arith, merely), omega arith)

axiom top : ℕ → ℕ

axiom below : (i : ℕ) → i < 9 → top i ≤ f 3

axiom covered : ((i : ℕ) → i < 9 → (j : ℕ) × top i ≤ f j) → top 9 ≤ 9

the_value_shows_inside : top 9 ≤ 9
the_value_shows_inside = grind (arith, below, covered)

the_value_stays : (k : ℕ) → (0 < 2 ^ k → S 4) → ((x : ℕ) → P x → S 5) → P 1 → (r : (w : ℕ) × w ≤ 5 × S w) × r.0 ≡ 5
the_value_stays k late cheap p = (grind arith, refl)

abbrev slow : ℕ → ℕ → ℕ
slow zero a = a
slow (suc n) a = slow n (a * a % 1000003 + n)

axiom at_3 : (k : ℕ) → f (k + 3) ≡ slow 3000 3

axiom at_4 : (k : ℕ) → f (k + 4) ≡ slow 3000 4

axiom at_5 : (k : ℕ) → f (k + 5) ≡ slow 3000 5

dear_to_read : (x a b : ℕ) → a < b → b < a → Named x x
dear_to_read x a b p q = grind (arith, at_3, at_4, at_5) steps 100000

not_so : ((x : ℕ) → x < 4 → f x ≡ 0) → Box ((x : ℕ) → x < 5 → f x ≡ 1 → {some})
not_so h = grind (arith, merely)
",
        parts(32, "y"),
        some = parts(32, "x"),
        wide = parts(72, "x"),
        named = named_fields(60, "S x"),
    );
    let all = report("other-ways", &text);
    assert!(all.contains_key("not_so"));
    for (name, said) in all {
        match name.as_str() {
            "not_so" => assert_eq!(said.1, "grind-not-looked-into", "{}", said.2),
            _ => assert!(
                ["admitted", "axiom"].contains(&&*said.0),
                "{name}: {}",
                said.2
            ),
        }
    }
}

/// A named field's last search solves for the value that a premise asks for, so no later entry or attempt is paid.
#[test]
fn a_value_that_a_premise_asks_for_is_solved_for() {
    let text = format!(
        "{ONLY_NAMED}axiom fives : (n : ℕ) → ((k : ℕ) × n ≡ 5 * k) → P n

not_so : (p : P 35) × K p (P 36)
not_so = grind (arith, fives)

named : (p : P 35) × K p (P 40)
named = grind (arith, fives)

in_a_row : (p : P 35) × K p (P 40)
in_a_row = first_of (grind (arith, fives), grind arith, omega arith)

abbrev iter : (ℕ → ℕ) → ℕ → ℕ → ℕ
iter f zero x = x
iter f (suc n) x = f (iter f n x)

abbrev ack : ℕ → ℕ → ℕ
ack zero = λ n. suc n
ack (suc m) = λ n. iter (ack m) (suc n) 1

past_a_ceiling : (g : ℕ → ℕ) → (p : P 35) × K p (((n : ℕ) → g n ≡ ack n n) → ((k : ℕ) → k < 8 → k ≤ g k) → P 40)
past_a_ceiling g = grind (arith, fives)
"
    );
    let steps = steps_of("elaboration", "last-search", &text);
    assert!(!steps.contains_key("not_so") && steps.contains_key("past_a_ceiling"));
    assert!(steps["in_a_row"] < steps["named"] + 100, "{steps:?}");
}

#[test]
fn a_last_field_with_a_long_type_stands_in_place() {
    let goal = |count: u32| {
        let each: String = (0..count).map(|j| format!(", h {j}")).collect();
        let named = named_fields(count, "S x");
        format!(
            "at_{count} : (x : ℕ) → ((j : ℕ) → Q j x) → S x → {named}
at_{count} x h s = grind_qf (arith{each})

"
        )
    };
    let repeats = |count: u32| {
        let each = |form: &dyn Fn(u32) -> String, count| (0..count).map(form).collect::<String>();
        format!(
            "repeats_{count} : (x a0 a1 a2 a3 a4 a5 a6 a7 a8 : ℕ) → P x → ((j y : ℕ) → Q j y) → {}{}P x
repeats_{count} = λ x a0 a1 a2 a3 a4 a5 a6 a7 a8 p q. grind_qf (arith{})

",
            each(&|j| format!("a{j} + 1 < a{} + f a{j} - f a{j} → ", j + 1), 8),
            each(&|j| format!("Apart {j} x a0 a8 × "), count),
            each(&|j| format!(", q {j} x"), count),
        )
    };
    let long = (0..1_500).map(|j| format!("{j} ∷ ")).collect::<String>();
    let text = format!(
        "{ONLY_NAMED}axiom f : ℕ → ℕ

record Apart (j x a b : ℕ) : Type 0 where
  p : P x
  r : K p (Q j x)
  d : (a < b) × (a + 3 ≤ b)

axiom V : List ℕ → Type 0

sought_whole : (k : ℕ) → V ({long}[]) → (u : ℕ) × (u ≡ 3) × ((k ≡ 0) ⊎ ((j : ℕ) × (k ≡ suc j) × V ({long}[])))
sought_whole k v = grind arith

{}{}{}{}",
        goal(20),
        goal(40),
        repeats(5),
        repeats(20)
    );
    let steps = kernel_steps("in-place", &text);
    assert!(2 * steps["at_40"] < 5 * steps["at_20"], "{steps:?}");
    assert!(steps["repeats_20"] < 2 * steps["repeats_5"], "{steps:?}");
    assert!(steps.contains_key("sought_whole"));
}

#[test]
fn a_long_type_is_not_written_for_an_unused_name() {
    let goal = |name: &str, list: &str| {
        let named = (0..10).rev().fold("S x".to_string(), |rest, j| {
            format!("(f{j} : Bound {j} x {list}) × K f{j} ({rest})")
        });
        let given: String = (0..10).map(|j| format!("Q {j} x × ")).collect();
        format!("{name} : (x : ℕ) → {given}S x → {named}\n{name} x h = grind_qf arith\n\n")
    };
    let long = format!("({}[])", "x ∷ ".repeat(200));
    let text = format!(
        "{ONLY_NAMED}abbrev Bound : ℕ → ℕ → List ℕ → Type 0
Bound j x l = Q j x

used : (x : ℕ) → ((j : ℕ) → Q j x) → (f : (j : ℕ) → Bound j x {long}) × f 0 ≡ f 0
used x h = grind arith

{}{}{}",
        goal("short", "[]"),
        goal("long", &long),
        goal("stated", &long).replace("grind_qf arith", "long x h")
    );
    let steps = kernel_steps("unused-name", &text);
    assert!(
        // (the question about the proof states the goal once more)
        steps["long"] < 3 * steps["stated"],
        "{steps:?}"
    );
    assert!(steps.contains_key("used"));
}

/// What is left of nested pairs is not tried again with no field of a hypothesis.
#[test]
fn nested_pairs_have_one_try_with_no_fields() {
    let goal = |count: u32| {
        let given: String = (0..count).map(|j| format!("Q {j} x × ")).collect();
        let named = named_fields(count, "S x");
        format!("at_{count} : (x : ℕ) → {given}S x → {named}\nat_{count} x h = grind arith\n\n")
    };
    let text = format!("{ONLY_NAMED}{}{}", goal(20), goal(60));
    let steps = steps_of("elaboration", "one-bare-try", &text);
    assert!(steps["at_60"] < 8 * steps["at_20"], "{steps:?}");
}

/// What gives such a record whole still does, and data in it is still what a pair at hand holds.
#[test]
fn a_record_of_named_fields_still_comes_whole() {
    let text = format!(
        "{ONLY_NAMED}axiom whole : (a b : ℕ) → S a → (p : P a) × K p (Q a b)

axiom otherwise : (a b : ℕ) → Sig (P a) (λ _. Q a b)

axiom inside : (a b : ℕ) → Named a b × (a ≤ a + b)

axiom call : (a : ℕ) → S a → (r : ℕ) × Named a r

record Env : Type 0 where
  size : ℕ
  law : (a b : ℕ) → a ≤ size → Named a b

by_a_lemma : (n m : ℕ) → S n → (p : P n) × K p (Q n m)
by_a_lemma n m s = grind (arith, whole)

in_one_case : (n m : ℕ) → ((P n × Q n m) ⊎ S n) → (p : P n) × K p (Q n m)
in_one_case n m h = grind (arith, whole)

written_otherwise : (n m : ℕ) → (p : P n) × K p (Q n m)
written_otherwise n m = grind (arith, otherwise)

by_its_name : (n m : ℕ) → Named n m
by_its_name n m = grind (arith, inside)

by_a_law : (e : Env) (n m : ℕ) → n ≤ e.size → Named n m
by_a_law e n m h = grind arith

by_a_call : (n : ℕ) (s : S n) → Named n (call n s).0
by_a_call n s = grind_qf arith

steps_are_kept : (n : ℕ) (s : S n) → {idle} → Named n (call n s).0
steps_are_kept n s = grind_qf arith steps 400000

axiom R : ℕ → Type 0

terms_are_given_back : (e : Env) (n m : ℕ) → n ≤ e.size → {pairs} → Named n m
terms_are_given_back e n m h = grind arith steps 400000

a_let_is_read : (A : Type 0) (n : ℕ) (h : S n → (a : A) × K a (P n)) (s : S n) → A → P n → (r : A) × (r ≡ (h s).0)
a_let_is_read A n h s other p = let w : (a : A) × K a (P n) = grind_qf arith in (w.0, refl)

abbrev nth : {{A : Type 0}} → List ℕ → ℕ → A → ℕ
nth l i _ = get l i

record Under (l : List ℕ) (n : ℕ) : Type 0 where
  p : P n
  q : All (λ i. nth l i p ≤ n) l

carried : (l : List ℕ) (n m : ℕ) → n ≤ m → m ≤ n → Under l n → Under l m
carried l n m p q h = grind arith

abbrev width : {{n : ℕ}} → Row ℕ n → ℕ
width {{n}} _ = n

weaker : (n : ℕ) → ((r : Row ℕ n) × (width r ≡ n)) → Row ℕ n → (r : Row ℕ n) × (width r ≤ n)
weaker n h other = grind arith

the_pairs_row : (n : ℕ) (h : (r : Row ℕ n) × (width r ≡ n)) (other : Row ℕ n) → (weaker n h other).0 ≡ h.0
unfolding weaker
the_pairs_row n h other = refl

a_value_inside : (x : ℕ) → {} → {}
a_value_inside x = grind_qf arith steps 200000

abbrev AtEach : Bool → Type 0 → Type 0
AtEach true A = A
AtEach false A = A

in_each_case : (x : ℕ) (b : Bool) → AtEach b ({all}) → {all}
in_each_case x b h = grind_qf arith steps 30000
",
        (0..12)
            .map(|j| format!("Q {j} x"))
            .collect::<Vec<_>>()
            .join(" → "),
        named_fields(12, "S 0 → (k : ℕ) × P k"),
        all = named_fields(16, "Q 16 x"),
        idle = (0..8)
            .map(|j| format!("((S {j} → Q {j} 0) → Q {j} 1)"))
            .collect::<Vec<_>>()
            .join(" → "),
        pairs = (0..4)
            .map(|j| format!("(((k : ℕ) × Q k {j}) → R {j})"))
            .collect::<Vec<_>>()
            .join(" → "),
    );
    let all = report("comes-whole", &text);
    assert!(all.contains_key("a_value_inside"));
    for (name, said) in all {
        match name.as_str() {
            "a_value_inside" => assert_eq!(said.1, "grind-outside-the-fragment", "{}", said.2),
            _ => assert!(
                ["admitted", "axiom"].contains(&&*said.0),
                "{name}: {}",
                said.2
            ),
        }
    }
}

/// Where lemmas fire at many facts of which the goal needs few, those tied to the goal get their instances.
#[test]
fn a_crowded_case_is_tried_from_the_goal_outward() {
    let fields = |one: &dyn Fn(u32) -> String| (0..40).map(one).collect::<String>();
    let wide = fields(&|j| format!("  a{j} : Num\n  g{j} : (mark a{j} ≤ 9) × (shape a{j} ≤ 5)\n"));
    let topped =
        fields(&|j| format!("  b{j} : Num\n  h{j} : (gap b{j} top ≤ 1) × (shape b{j} ≤ 5)\n"));
    let tested = fields(&|j| {
        format!(
            "  c{j} : Num\n  d{j} : Num\n  k{j} : (under c{j} d{j} ≡ true) × (shape c{j} ≤ 5)\n"
        )
    });
    let text = format!(
        "data Num : Type 0 where
  whole : Bool → Bool → Num
  other : Num

abbrev shape : Num → ℕ
shape (whole true _) = 0
shape (whole false _) = 1
shape other = 2

axiom bulk : Num → ℕ

axiom mark : Num → ℕ

axiom late : Num → ℕ

axiom gap : Num → Num → ℕ

axiom under : Num → Num → Bool

axiom one : Num

axiom at_mark : (x : Num) → (mark x ≤ mark x) × (bulk x ≤ mark x)

axiom at_late : (x : Num) → (late x ≤ late x) × (bulk x ≤ late x)

axiom at_gap : (x y : Num) → (gap x y ≤ gap x y) × (bulk x ≤ bulk y + gap x y)

axiom at_under : (x y : Num) → (under x y ≡ under x y) × (under x y ≡ true → bulk x ≤ bulk y)

axiom R : ℕ → ℕ → Type 0

axiom step : (x y z : ℕ) → R x y → R y z → R x z

record Wide : Type 0 where
{wide}
record Topped : Type 0 where
  top : Num
{topped}  bound : mark top ≤ 9

record Tested : Type 0 where
{tested}
a_field : (w : Wide) → bulk w.a39 ≤ 9
a_field w = grind (arith, at_mark) steps 400000

of_a_call : (f : ℕ → Wide) → bulk (f 0).a39 ≤ 9
of_a_call f = grind (arith, at_mark) steps 400000

beside_the_whole : (w : Wide) (f : Wide → ℕ) → bulk w.a39 ≤ 9 + f w
beside_the_whole w f = grind (arith, at_mark) steps 400000

two_away : (w : Wide) (x : Num) → gap x w.a39 ≤ 1 → bulk x ≤ 10
two_away w x h = grind (arith, at_mark, at_gap) steps 400000

by_an_order : (w : Wide) (x : Num) → bulk x ≤ bulk w.a39 → bulk x ≤ 10
by_an_order w x h = grind (arith, at_mark) steps 400000

by_an_equation : (w : Wide) (x : Num) → x ≡ w.a39 → bulk x ≤ 10
by_an_equation w x h = grind (arith, at_mark) steps 400000

no_variable : (w : Wide) (x : Num) → bulk x ≤ bulk one → late one ≤ 3 → bulk x ≤ 3
no_variable w x h k = grind (arith, at_mark, at_late) steps 400000

from_a_constant : (w : Wide) → bulk one ≤ bulk w.a39 → bulk one ≤ 9
from_a_constant w h = grind (arith, at_mark) steps 400000

equal_to_a_constant : (w : Wide) → one ≡ w.a39 → bulk one ≤ 9
equal_to_a_constant w h = grind (arith, at_mark) steps 400000

two_parts : (w : Wide) → (bulk w.a39 ≤ 9) × (bulk w.a38 ≤ 9)
two_parts w = grind (arith, at_mark) steps 400000

after_a_part_that_passes : (w : Wide) (n : ℕ) → (bulk w.a0 ≤ 9 → n ≤ 3) → (n ≤ 3) × (bulk w.a39 ≤ 9)
after_a_part_that_passes w n h = grind (arith, at_mark) steps 400000

in_a_let : (w : Wide) → bulk w.a39 ≤ 9
in_a_let w = let h : bulk w.a39 ≤ 9 = grind (arith, at_mark) steps 400000 in h

a_shared_bound : (w : Topped) → bulk w.b39 ≤ 10
a_shared_bound w = grind (arith, at_gap, at_mark) steps 400000

past_tests :
    (w : Tested) (x y z : Num)
    → under w.d39 z ≡ true → under y w.c39 ≡ true → under x y ≡ true → mark z ≤ 3 → bulk x ≤ 3
past_tests w x y z h k l m = grind (arith, at_under, at_mark) steps 400000

a_chain :
    (a b c d e f g h i : ℕ)
    → R a b → R b c → R c d → R d e → R e f → R f g → R g h → R h i → R a i
a_chain a b c d e f g h i p q r s t u v w = grind (arith, step)

axiom small_one : bulk one ≤ 9

abbrev the_one : (y : Num) × (bulk y ≤ 9)
the_one = (one, small_one)

a_value_is_kept : (w : Wide) → 0 ≤ bulk w.a39 → (p : (y : Num) × (bulk y ≤ 9)) × (p.0 ≡ one)
a_value_is_kept w h = (first_of (grind (arith, at_mark) steps 400000, search the_one), refl)

axiom Fine : ℕ → Type 0

axiom by_bulk : (x : Num) → bulk x ≤ 9 → Fine (late x)

axiom anyhow : (n : ℕ) → Fine n

abbrev read : (w : Wide) → Fine (late w.a39)
read w = first_of (grind (arith, by_bulk, at_mark) steps 400000, search anyhow)

a_read_term_is_kept : (w : Wide) → read w ≡ anyhow (late w.a39)
a_read_term_is_kept w = refl

too_low : (w : Wide) → bulk w.a39 ≤ 8
too_low w = grind (arith, at_mark) steps 400000
"
    );
    let all = report("crowded", &text);
    assert!(all.contains_key("too_low"));
    for (name, said) in all {
        let passes = ["admitted", "axiom"].contains(&&*said.0);
        assert_eq!(passes, name != "too_low", "{name}: {}", said.2);
    }
}

/// The search from the goal outward ends at its steps, and takes nothing from what follows it.
#[test]
fn the_search_from_the_goal_outward_is_bounded() {
    let fields: String = (0..40)
        .map(|j| format!("  a{j} : Thing\n  g{j} : tag a{j} ≤ 9\n"))
        .collect();
    let text = format!(
        "abbrev idle : ℕ → ℕ
idle zero = 1
idle (suc n) = idle n

abbrev Late : ℕ → ℕ → Type 0
Late a zero = a ≤ a
Late a (suc n) = Late a n

record Slow (a : ℕ) : Type 0 where
  f : Late a 3000000
  g : a ≤ a

axiom Thing : Type 0

axiom tag : Thing → ℕ

axiom bulk : Thing → ℕ

axiom at_tag : (x : Thing) → (tag x ≤ tag x) × (bulk x ≤ tag x)

record Wide : Type 0 where
{fields}
eqb : ℕ → ℕ → Bool
eqb a b = true

count : (ℕ → ℕ → Bool) → List ℕ → ℕ
count e l = 0

count-eqb : (l : List ℕ) → count eqb l ≤ 3
unfolding count
count-eqb l = omega arith

axiom tie : List ℕ → ℕ

axiom q : ℕ → ℕ

axiom bring : (l : List ℕ) → (tie l ≤ tie l) × (q 9000000 ≤ tie l)

axiom slow : (n : ℕ) → (q n ≤ q n) × (idle n ≤ q n + 1)

axiom whole : (w : Wide) → (bulk w.a39 ≤ 8) × ((x : ℕ) → Slow x)

a_look_follows : (w : Wide) (k : List ℕ) → tie k ≤ 5 → count (λ a b. eqb a b) k ≤ 3
a_look_follows w k h = grind (arith, at_tag, bring, slow, count-eqb) steps 400000

the_goal_is_read_briefly : (w : Wide) → (bulk w.a39 ≤ 8) × ((x : ℕ) → Slow x)
the_goal_is_read_briefly w = first_of (grind (arith, at_tag) steps 400000, assumption (whole w))
"
    );
    let steps = steps_of("elaboration", "crowded-bounded", &text);
    for name in ["a_look_follows", "the_goal_is_read_briefly"] {
        assert!(steps[name] < 300_000, "{steps:?}");
    }
}

#[test]
fn many_data_types_do_no_harm() {
    let one = |k: usize| {
        format!(
            "data T{k} : Type 0 where\n  l{k} : T{k}\n  n{k} : (ℕ → T{k}) → T{k}\n\n\
             abbrev d{k} : T{k} → ℕ\nd{k} l{k} = 0\nd{k} (n{k} f) = suc (d{k} (f 0))\n\n\
             t{k} : (f : ℕ → T{k}) → 1 ≤ d{k} (n{k} f)\nt{k} f = grind arith\n\n"
        )
    };
    let head = "from Prim.Native.Nat use ℕ, suc, ◌≤◌\nfrom Prim.Native.Nat.Arith use arith\n\n";
    let text = head.to_string() + &String::from_iter((0..200).map(one));
    let words = ["check", "--no-cache", "-j", "1"];
    let out = run_with(&words, "numbers-of-types", &[("Lib.antt", &text)]);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("600 declaration(s) admitted"), "{said}");
}

#[test]
fn a_literal_is_not_taken_apart() {
    let one = |(j, (ty, it)): (usize, (&str, &str))| {
        let half = |y| format!("(({y} : ℕ) → Path (V (k{j} {y})) a b → Path (V (k{j} {y})) b a)");
        let (left, right) = (half("y"), half("w"));
        format!(
            "abbrev k{j} : ℕ → {ty}\nk{j} x = {it}\n\n\
             f{j} : (V : {ty} → Type 0) (a b : V {it}) → {left} × {right}\nf{j} V a b = grind\n\n"
        )
    };
    let all = [
        ("ℕ", "18446744073709551648"),
        ("ℕ", "16045690984503098046"),
        ("String", "\"hello\""),
    ];
    let head = "from Prim.Native.Nat use ℕ\nfrom Prim.Native.String use String\n\n";
    let text = head.to_string() + &String::from_iter(all.into_iter().enumerate().map(one));
    let project =
        r#"{ "name": "scratch", "src": ".", "native-extensions": ["nat", "char", "string"] }"#;
    let files = [("antt-project.json", project), ("Lib.antt", &text)];
    let out = run_as("check", "literals", &files);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("6 declaration(s) admitted"), "{said}");
}

/// The closure in `search` goes ahead whatever its first turn has spent.
#[test]
fn search_follows_a_block_of_five_binds() {
    passes(
        "five-binds-search",
        r#"from Prim.Native.Nat use ℕ

data Option : Type 0 where
  none : Option
  some : ℕ → Option

infix 4 ◌≡◌
abbrev ◌≡◌ : Option → Option → Type 0
◌≡◌ a b = Path Option a b

infixl 10 ◌>>=◌
abbrev ◌>>=◌ : Option → (ℕ → Option) → Option
none >>= f = none
some x >>= f = f x

abbrev five : (ℕ → Option) → ℕ → Option
five g x0 = do
  x1 ← g x0
  x2 ← g x1
  x3 ← g x2
  x4 ← g x3
  x5 ← g x4
  some x5

by-search : (g : ℕ → Option) (a b c d e f : ℕ) → g a ≡ some b → g b ≡ some c → g c ≡ some d → g d ≡ some e → g e ≡ some f → five g a ≡ some f
by-search g a b c d e f p q r s t = search
"#,
    );
}

/// All of a file that stands by itself is admitted.
fn passes(tag: &str, text: &str) {
    let out = run_as("check", tag, &[("Lib.antt", text)]);
    let said = [out.stdout, out.stderr].concat();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&said));
}

/// `cc` goes on to its further stages where the call would be refused, whatever the first turn has spent.
#[test]
fn cc_follows_a_block_of_five_binds() {
    passes(
        "five-binds",
        r#"from Prim.Native.Nat use ℕ

data Option : Type 0 where
  none : Option
  some : ℕ → Option

infix 4 ◌≡◌
abbrev ◌≡◌ : Option → Option → Type 0
◌≡◌ a b = Path Option a b

infixl 10 ◌>>=◌
abbrev ◌>>=◌ : Option → (ℕ → Option) → Option
none >>= f = none
some x >>= f = f x

abbrev five : (ℕ → Option) → ℕ → Option
five g x0 = do
  x1 ← g x0
  x2 ← g x1
  x3 ← g x2
  x4 ← g x3
  x5 ← g x4
  some x5

by-cc : (g : ℕ → Option) (a b c d e f : ℕ) → g a ≡ some b → g b ≡ some c → g c ≡ some d → g d ≡ some e → g e ≡ some f → five g a ≡ some f
by-cc = cc

fails : (g : ℕ → Option) (a b c d e : ℕ) → g a ≡ some b → g b ≡ some c → g c ≡ some d → g d ≡ some e → g e ≡ none → five g a ≡ none
fails = cc

in-a-hypothesis : (g : ℕ → Option) (a b c d e f w : ℕ) → g a ≡ some b → g b ≡ some c → g c ≡ some d → g d ≡ some e → g e ≡ some f → five g a ≡ some w → Path ℕ w f
in-a-hypothesis = cc
"#,
    );
}

/// `cc` looks again, with the steps of its last try, at a pair whose earlier look was broken off. Here the goal's two lines convert in about 23,000
/// steps: more than the look of the late means is given, and less than the last try's.
#[test]
fn cc_looks_again_with_more_steps_at_a_pair_that_was_broken_off() {
    passes(
        "looked-at-again",
        r#"from Prim.Native.Nat use ℕ, zero, suc
from std.Path use ◌≡◌

abbrev lp : ℕ → ℕ → ℕ
lp zero acc = acc
lp (suc n) acc = lp n (suc acc)

H : (𝕀 → ℕ) → ℕ
H l = zero

lines : (a b : ℕ) (p : a ≡ b) → H (λ j. lp 300000 (lp 8000 (p j))) ≡ H (λ j. lp 300000 (lp 4000 (lp 4000 (p j))))
lines a b p = cc
"#,
    );
}

/// A record of a term's fields is that term only at the term's own type.
#[test]
fn a_record_of_all_fields_at_another_type_is_another_term() {
    passes(
        "like-records",
        r#"from Prim.Native.Nat use ℕ, ◌≤◌
from std.Path use ◌≡◌

record A : Type 0 where
  val : ℕ
  ok : val ≤ 9

record B : Type 0 where
  val : ℕ
  ok : val ≤ 9

abbrev to_b : A → B
to_b p = record { val = p.val; ok = p.ok }

record P : Type 0 where
  x : ℕ

record V : Type 0 where
  x : ℕ

abbrev to_v : P → V
to_v p = record { x = p.x }

moved : (p q : A) (f : B → ℕ) → p ≡ q → f (to_b p) ≡ f (to_b q)
moved p q f e = grind

moved_qf : (p q : A) (f : B → ℕ) → p ≡ q → f (to_b p) ≡ f (to_b q)
moved_qf p q f e = grind_qf

written : (k : V → ℕ) (r s : P) → r ≡ s → k (record { x = r.x }) ≡ k (record { x = s.x })
written k r s e = grind_qf

taken : (p : P) (f : V → ℕ) (g : ℕ → ℕ) → ((v : V) → f v ≡ g v.x) → f (to_v p) ≡ g p.x
taken p f g h = grind
"#,
    );
}

/// A listed term whose implicit argument is solved in part serves as well beside a `let` that it does not use.
#[test]
fn an_argument_solved_in_part_does_not_take_a_let_for_its_binder() {
    passes(
        "idle-lets",
        r#"from std.Nat use ℕ, zero
from std.Path use ◌≡◌, refl
from std.HProp use HProp

card : (ℕ → HProp {0}) → ℕ
card s = zero

full : {s : ℕ → HProp {0}} → ((a : ℕ) → (s a).0) → card s ≡ zero
unfolding card
full h = refl

none : (s : ℕ → HProp {0}) → ((a : ℕ) → (s a).0) → card s ≡ zero
none s h = first_of (search full, rw (full h))

one : (s : ℕ → HProp {0}) → ((a : ℕ) → (s a).0) → card s ≡ zero
one s h = let x : ℕ = zero in first_of (search full, rw (full h))

two : (s : ℕ → HProp {0}) → ((a : ℕ) → (s a).0) → card s ≡ zero
two s h = let x : ℕ = zero in let y : ℕ = zero in first_of (search full, rw (full h))
"#,
    );
    let text = r#"from Prim.Native.Nat use ℕ
from std.Path use ◌≡◌, refl

record V : Type 0 where
  n : ℕ

abbrev pick : {s : ℕ → Type 0 × ℕ} → ((a : ℕ) → (s a).0) → V
pick {s = s} h = record { n = (s 5).1 }

mod _ (P : ℕ → Type 0) (h : (a : ℕ) → P a) where
  abbrev one : V
  one = let x : ℕ = 7 in search (pick h)

  seven : one.n ≡ 7
  seven = refl
"#;
    let out = run_as("report", "idle-let-value", &[("Lib.antt", text)]);
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).expect("a report");
    let all = report["declarations"].as_array().expect("a list");
    let seven = all.iter().find(|d| d["name"] == "seven").expect("seven");
    assert_ne!(seven["status"], "admitted", "{report}");
    assert_eq!(report["caught"], serde_json::json!([]), "{report}");
}

/// A recursive call in `rw`'s list serves a side condition through a listed rule.
#[test]
fn a_listed_recursive_call_serves_a_side_condition_of_rw() {
    passes(
        "listed-call",
        r#"from std.Nat use ℕ, zero, suc
from std.Path use refl, ◌≡◌

h : ℕ → ℕ
h n = n
data W (n : ℕ) : Type 0 where
  w : h n ≡ n → W n
data V (n : ℕ) : Type 0 where
  v : W n → V n
conv : (n : ℕ) → W n → V n
conv n x = v x
step : (n : ℕ) → V n → h (suc n) ≡ suc n
unfolding h
step n x = refl
base : h zero ≡ zero
unfolding h
base = refl
f : (n : ℕ) → W n
f zero = w base
f (suc n) = w (rw (step, conv, f n))
"#,
    );
}

/// A listed constant whose level has a bound is taken at the level that the goal shows, or at its least.
#[test]
fn a_listed_constant_may_have_a_level_with_a_bound() {
    passes(
        "bounded-level",
        r#"from std.Logic use ◌↔◌

data P {ℓ} : Type ℓ where
  p : P

data Q {ℓ} : Type ℓ where
  q : Q

data R {j} : Type j where
  r : Q {0} → R

k {j} : Q {0} → R {j}
k x = r x

l {h ≥ 1} : P {h} ↔ Q {h}
l = (λ _. q, λ _. p)

abbrev Ph {κ} : Type 0
Ph = P {0}

lh {h ≥ 1} : Ph {h} ↔ Q {0}
lh = (λ _. q, λ _. p)

shown : Q {3} → P {3}
shown x = simp l x

not_shown : Q {0} → Ph {3}
not_shown x = simp lh x

beside_another : Q {0} → Ph {3}
beside_another x = simp (lh, k q) x
"#,
    );
}

/// A refusal over a path that the goal binds is put into words, so `first_of` makes its next call.
#[test]
fn first_of_goes_on_after_a_refusal_under_a_bound_path() {
    passes(
        "bound-path",
        r#"from Prim.Native.Nat use ℕ
from std.Path use ◌≡◌, refl

op : ℕ → ℕ
op x = x

l : (x : ℕ) → op x ≡ x
unfolding op
l x = refl

xx : (a b : ℕ) (p : a ≡ b) → op (p 1) ≡ a
xx = first_of (grind, grind l)
"#,
    );
}

/// A `let` that names a data type does not hide its arguments from `hlevel`.
#[test]
fn hlevel_reads_the_arguments_of_a_type_that_a_let_names() {
    let one = |(name, ty, by): (&str, &str, &str)| {
        format!(
            "{name} : (A : Type 0) (p : IsSet A) → IsSet ({ty})\n{name} A p = let X : Type 0 = {ty} in {by}\n\n"
        )
    };
    let all = [
        ("option", "Option A", "hlevel"),
        ("list", "List A", "hlevel"),
        ("nested", "Option (List A)", "hlevel"),
        ("inside", "List A × ℕ", "let Y : Type 0 = List A in hlevel"),
    ];
    let said = report("let-names-a-type", &String::from_iter(all.map(one)));
    for (name, ..) in all {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// A proof whose type is a field, and which a call drops, is a premise of the lemma.
#[test]
fn a_proof_at_a_field_that_computes_away_is_a_premise() {
    passes(
        "premise-at-a-field",
        r#"from Prim.Native.Nat use ℕ, ◌≤◌

record Spec : Type 1 where
  Ok : Type 0
  n : ℕ

record Outer : Type 1 where
  spec : Spec

cost : Spec → ℕ
cost _ = 0

abbrev run : (s : Spec) → s.Ok → ℕ
run s _ = cost s

run-le : (s : Spec) (p : s.Ok) → run s p ≤ 3
unfolding cost
run-le s p = omega

of_a_variable : (s : Spec) (p : s.Ok) → run s p ≤ 4
of_a_variable s p = grind run-le

out-le : (o : Outer) (p : o.spec.Ok) → run o.spec p ≤ 3
out-le o p = run-le o.spec p

of_a_field : (o : Outer) (p : o.spec.Ok) → cost o.spec ≤ 4
of_a_field o p = grind out-le
"#,
    );
}

/// `cc` goes through the forms of a long recursion within its bounds, and the next call is made.
#[test]
fn cc_ends_soon_beside_a_long_recursion() {
    passes(
        "long-recursion",
        r#"from Prim.Native.Nat use ℕ, zero, suc, ◌≤◌
from std.Path use ◌≡◌

data Bool : Type 0 where
  true false : Bool

abbrev mutual
  ev : ℕ → Bool
  ev zero = true
  ev (suc n) = od n
  od : ℕ → Bool
  od zero = false
  od (suc n) = ev n

d : (a b : ℕ) → ev a ≡ od 3000 → a ≤ b → b ≤ a → a ≡ b
d a b h p q = first_of (cc, omega)
"#,
    );
}

/// A type former that is short of arguments tells its levels as a whole type does.
#[test]
fn a_former_short_of_arguments_tells_a_lemmas_levels() {
    passes(
        "levels-of-a-former",
        r#"from Prim.Native.Nat use ℕ, ◌≤◌
from std.Logic use Lift

data Box {a c} (F : Type a → Type c) : Type 0 where
  box : Box F

data Up {a b} (X : Type 0) (A : Type a) : Type (a ⊔ b) where
  up : X → A → Up X A

size {a c} : {F : Type a → Type c} → Box F → ℕ
size _ = 1

of_a_record {a b} : (x : Box (Lift {a, b})) → size x ≤ 1
unfolding size
of_a_record x = omega

of_data {a b} : (x : Box (Up {a, b} ℕ)) → size x ≤ 1
unfolding size
of_data x = omega

at_a_record {μ} : (x : Box (Lift {0, μ})) → size x ≤ 1
at_a_record x = grind of_a_record

at_data {μ ν} : (x : Box (Up {ν, μ} ℕ)) → size x ≤ 1
at_data x = grind of_data
"#,
    );
}

/// The type that is written on a λ's binder hides no level.
#[test]
fn a_typed_lambda_tells_a_lemmas_levels() {
    passes(
        "levels-of-a-typed-lambda",
        r#"from std.List use List, Sublist, pw_filter, pw_filter-sublist
from std.Logic use ◌≢◌
use std.Logic.Dec
from std.Path use ◌≡◌

abbrev dedup {ℓ} : {α : Type ℓ} → ((a b : α) → Dec (a ≡ b)) → List α → List α
dedup {α} dec = pw_filter (λ (a b : α). a ≢ b) λ a b. Dec.not (dec a b)

fewer {ℓ} : {α : Type ℓ} (dec : (a b : α) → Dec (a ≡ b)) (l : List α) → Sublist (dedup dec l) l
fewer dec l = grind pw_filter-sublist
"#,
    );
}

/// A record literal under a constructor, in a field or in a list is not joined to a term of another type that has its fields.
#[test]
fn a_record_literal_under_a_constructor_keeps_its_own_type() {
    let (p, q) = (
        "(record { val = p.val; ok = p.ok })",
        "(record { val = q.val; ok = q.ok })",
    );
    let mut text = String::from(
        r#"from Prim.Native.Nat use ℕ, ◌≤◌
from std.Path use ◌≡◌
from std.List use List, [], ◌∷◌

record A : Type 0 where
  val : ℕ
  ok : val ≤ 9

record B : Type 0 where
  val : ℕ
  ok : val ≤ 9

data U : Type 0 where
  ua : A → U
  ub : B → U

record Holds : Type 0 where
  it : B

taken : (p : A) (f : U → ℕ) (g : ℕ → ℕ) → ((v : B) → f (ub v) ≡ g v.val)
    → f (ub (record { val = p.val; ok = p.ok })) ≡ g p.val
taken p f g h = grind
"#,
    );
    let places = [
        ("U", "idle (ub #)"),
        ("U", "f (ub #)"),
        ("Holds", "f (record { it = # })"),
        ("List B", "f (# ∷ [])"),
    ];
    text += "\nabbrev idle : U → U\nidle u = u\n";
    for (k, (ty, place)) in places.into_iter().enumerate() {
        let (left, right) = (place.replace('#', p), place.replace('#', q));
        for by in ["grind", "grind_qf"] {
            let name = format!("t{k}_{by}");
            text += &format!(
                "\n{name} : (p q : A) (f : {ty} → ℕ) → p ≡ q → {left} ≡ {right}\n{name} p q f e = {by}\n"
            );
        }
    }
    passes("literals-under-constructors", &text);
}

/// A recursive call whose blank or implicit argument the text has told counts also in a call that `first_of` passes over.
#[test]
fn a_recursive_call_counts_in_a_call_that_is_passed_over() {
    let head = r#"from Prim.Native.Nat use suc, zero, ℕ, ◌+◌, ◌≤◌
from std.List use List, [], ◌∷◌
from std.Logic use ◌⊎◌, inl, inr
from std.Path use ◌≡◌, refl

abbrev sum : List ℕ → ℕ
sum [] = 0
sum (y ∷ l) = y + sum l

abbrev In : ℕ → List ℕ → Type 0
In x [] = ⊥
In x (y ∷ l) = (x ≡ y) ⊎ In x l

cases : {A B C : Type 0} → A ⊎ B → (A → C) → (B → C) → C
cases (inl a) f g = f a
cases (inr b) f g = g b

same : ℕ → ℕ
same n = n

is_same : (n : ℕ) → same n ≡ n
unfolding same
is_same n = refl

at : (n : ℕ) → same n ≡ n → same n ≡ n
at n q = q

abbrev second : {A B : Type 0} → A → B → B
second a b = b
"#;
    let right = r#"
left_out : {l : List ℕ} {x : ℕ} → In x l → x ≤ sum l
left_out {l = []} h = absurd h
left_out {l = y ∷ l} h =
  cases h (λ e. omega) λ m. first_of (cc (left_out m), omega (left_out m))

by_its_type : (n : ℕ) → same n ≡ n
by_its_type zero = is_same zero
by_its_type (suc k) =
  first_of (cc only (at k (by_its_type _)), assumption only (is_same (suc k)))

by_a_call : (n : ℕ) → same n ≡ n
by_a_call zero = is_same zero
by_a_call (suc k) =
  first_of (assumption only (at k (rw (by_a_call _))), assumption only (is_same (suc k)))
"#;
    passes("passed-recursive-calls", &format!("{head}{right}"));
    let wrong = r#"
no_smaller : (n : ℕ) → same n ≡ n
no_smaller zero = is_same zero
no_smaller (suc k) =
  first_of (omega only (second (at (suc k) (no_smaller _)) k), assumption only (is_same (suc k)))
"#;
    let text = format!("{head}{wrong}");
    let out = run_as("check", "passed-and-no-smaller", &[("Lib.antt", &text)]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("NotStructural"));
}

/// A premise equates a variable with a term that holds it only in an application that drops it.
#[test]
fn a_variable_that_an_application_drops_is_not_hidden() {
    passes(
        "dropped-variable",
        r#"from Prim.Native.Nat use ℕ, ◌≤◌
from Prim.Native.Nat.Arith use arith
from std.Path use ◌≡◌

f : ℕ → ℕ
f n = n

g : ℕ → ℕ
g n = f n

abbrev Step : (ℕ → ℕ → ℕ) → Type 0
Step k = (x y : ℕ) → y ≡ f (k x y) → g x ≡ y

step : Step (λ u v. u)
unfolding g
step x y e = grind

listed : (a : ℕ) → g a ≡ f a
listed a = grind step

at_hand : (a : ℕ) → Step (λ u v. u) → g a ≡ f a
at_hand a h = grind

under_a_let : (a : ℕ) → ((x y : ℕ) → y ≡ f (let z = y in x) → g x ≡ y) → g a ≡ f a
under_a_let a h = grind

abbrev Bound : (ℕ → ℕ → ℕ) → Type 0
Bound k = (x y : ℕ) → f (k x y) ≤ y → g x ≤ y

bounded : (a : ℕ) → Bound (λ u v. u) → g a ≤ f a
bounded a h = grind arith
"#,
    );
}

/// A record of a term's fields, written out as a part of a value or of a type, is not joined to a term of another type.
#[test]
fn a_record_of_all_fields_inside_a_value_is_another_term() {
    passes(
        "like-records-inside",
        r#"from Prim.Native.Nat use ℕ, ◌≤◌
from std.Option use Option, some
from std.Path use ◌≡◌

record A : Type 0 where
  val : ℕ
  ok : val ≤ 9

record B : Type 0 where
  val : ℕ
  ok : val ≤ 9

data At : B → Type 0 where
  at : (b : B) → At b

field : (p q : A) (f : Option B → ℕ) → p ≡ q
    → f (some (record { val = p.val; ok = p.ok })) ≡ f (some (record { val = q.val; ok = q.ok }))
field p q f e = grind

paired : (p q : A) (f : B × ℕ → ℕ) → p ≡ q
    → f (record { val = p.val; ok = p.ok }, 1) ≡ f (record { val = q.val; ok = q.ok }, 1)
paired p q f e = grind_qf

index : (p q : A) → p ≡ q → At (record { val = p.val; ok = p.ok }) → At (record { val = q.val; ok = q.ok })
index p q e h = grind
"#,
    );
}

/// An implicit family of records that an entry's match solves in part keeps its binder beside the `let`s around the call.
#[test]
fn a_family_that_is_solved_in_part_keeps_its_binder_beside_lets() {
    passes(
        "family-beside-lets",
        r#"from std.Nat use ℕ, zero
from std.Path use ◌≡◌, refl
from std.HProp use HProp

card : (ℕ → HProp {0}) → ℕ
card s = zero

full : {s : ℕ → HProp {0}} → ((a : ℕ) → (s a).0) → card s ≡ zero
unfolding card
full h = refl

none : (s : ℕ → HProp {0}) → ((a : ℕ) → (s a).0) → card s ≡ zero
none s h = first_of (search full, rw (full h))

one : (s : ℕ → HProp {0}) → ((a : ℕ) → (s a).0) → card s ≡ zero
one s h = let x : ℕ = zero in first_of (search full, rw (full h))

two : (s : ℕ → HProp {0}) → ((a : ℕ) → (s a).0) → card s ≡ zero
two s h = let x : ℕ = zero in let y : ℕ = zero in first_of (search full, rw (full h))
"#,
    );
}

/// A `let` around the call does not stand in for the part of an implicit family that nothing tells.
#[test]
fn a_let_does_not_tell_the_rest_of_a_family() {
    let head = "
abbrev card : (ℕ → ℕ × ℕ) → ℕ
card s = 0

data Dv (n : ℕ) : Type 0 where
  dv : ℕ → Dv n

abbrev dl : (P : ℕ → Type 0) {s : ℕ → ℕ × ℕ} → ((a : ℕ) → P (s a).0) → Dv (card s)
dl P {s = s} h = dv (s 3).1
";
    let around = [
        "",
        "let x : Bool = true in ",
        "let x : ℕ = 7 in ",
        "let x : ℕ = 7 in let y : ℕ = 8 in ",
    ];
    let one = |(k, lets): (usize, &str)| {
        let ty = "(P : ℕ → Type 0) (s : ℕ → ℕ × ℕ) (w : ℕ) → ((a : ℕ) → P (s a).0) → Dv (card s)";
        format!(
            "\nopen{k} : {ty}\nopen{k} P s w h = {lets}search (dl P h)\n\n\
             told{k} : {ty}\ntold{k} P s w h = {lets}search (dl P {{s = s}} h)\n"
        )
    };
    let all = String::from_iter(around.into_iter().enumerate().map(one));
    let said = report("a-let-tells-nothing", &format!("{head}{all}"));
    for k in 0..around.len() {
        assert_eq!(said[&format!("open{k}")].0, "rejected", "{said:?}");
        assert_eq!(said[&format!("told{k}")].0, "admitted", "{said:?}");
    }
}

/// A record literal that waits under two calls whose families are left out, in a clause that matches.
#[test]
fn a_record_that_waits_under_two_calls_has_the_type_of_its_place() {
    passes(
        "record-under-two-calls",
        r#"app : {A : Type 0} {B : A → Type 0} (a : A) → ((x : A) → B x) → B a
app a f = f a

record Lift (A : Type 0) : Type 0 where
  lower : A

data D (A : Type 0) : Type 0 where
  mk : A → D A

g : (P : Type 0) → D P → P → Lift P
g P (mk n) p = app n (λ d. app n (λ m. record { lower = p }))
"#,
    );
}

/// A variable that a constant family drops does not keep the look-up off.
#[test]
fn an_instance_is_looked_up_at_a_constant_family() {
    passes(
        "look-up-at-a-family",
        r#"from Prim.Native.Nat use ℕ, ◌≤◌
from std.Bool use Bool
from std.Option use Option, none, some

Fine : Type 0 → Type 0
Fine A = A

instance numbers : Fine ℕ
unfolding Fine
numbers = 0

at : {A : Type 0} {B : A → Type 0} → ((x : A) → B x) → A → ℕ
at f x = 1

at-le : {A : Type 0} {B : A → Type 0} (f : (x : A) → B x) (x : A) ⦃s : Fine (B x)⦄ → at f x ≤ 1
unfolding at
at-le f x = omega

written : (f : Bool → ℕ) (a : Bool) → at f a ≤ 1
written f a = grind at-le

under_a_binder : (f : Bool → ℕ) (a : Bool) → at f a ≤ 1
under_a_binder f = grind at-le

in_a_case : (f : ℕ → ℕ) (o : Option ℕ) → elim o [ none ↦ 0 | some a ↦ at f a ] ≤ 1
in_a_case f o = grind at-le
"#,
    );
}

#[test]
fn a_term_keeps_the_call_that_it_was_inside_another() {
    passes(
        "met-inside",
        r#"from std.Nat use ℕ, zero, suc, ◌+◌, ◌%◌, mod-add-mod
from std.Path use ◌≡◌

in_a_clause : (n m k : ℕ) → (n % m + k) % m ≡ (n + k) % m
in_a_clause n m zero = grind mod-add-mod
in_a_clause n m (suc k) = mod-add-mod n m (suc k)

at_a_numeral : (n m : ℕ) → (n % m + 0) % m ≡ (n + 0) % m
at_a_numeral = grind mod-add-mod
"#,
    );
}

/// A family that is left out is not read off the type of another argument when a clause is checked.
#[test]
fn a_clause_keeps_the_family_that_its_body_has_found() {
    passes(
        "family-in-a-clause",
        r#"from std.Nat use ℕ, zero, suc

record L (k : ℕ) : Type 0 where
  low : ℕ

at : {B : ℕ → Type 0} (a : ℕ) → B a → B a
at a b = b

second : {A C : Type 0} → A → C → C
second a c = c

plain : ℕ → (k : ℕ) → L k → L k
plain n k p = second (at n p) p

matching : ℕ → (k : ℕ) → L k → L k
matching zero k p = p
matching (suc n) k p = second (at n p) p
"#,
    );
}

#[test]
fn a_chain_of_aliases_is_cheap() {
    passes(
        "met-inside-once",
        r#"from Prim.Native.Nat use ℕ, zero, suc, ◌≤◌
from Prim.Native.Nat.Arith use arith
from std.Bool use Bool, true, false

abbrev neg : Bool → Bool
neg true = false
neg false = true

abbrev flip : Bool → Bool
flip x = neg x

abbrev ev : ℕ → Bool
ev zero = true
ev (suc n) = neg (ev n)

abbrev evp : ℕ × ℕ → Bool
evp p = ev p.0

t : (x : ℕ) (W V : Bool → ℕ)
    → V (flip (flip (flip (flip (flip (flip (flip (flip (flip (flip (flip (flip (flip (evp (x, 0))))))))))))))) ≤ 1
    → ((p : ℕ × ℕ) → W (evp p) ≤ p.1)
    → W (evp (x, 0)) ≤ 0
t x W V = grind arith
"#,
    );
}

/// An `unfold … in` at a definition that it opens may name a `let` from outside that holds a tactic's proof.
#[test]
fn a_form_names_a_let_that_holds_a_proof() {
    passes(
        "form-names-a-proof",
        r#"from Prim.Native.Nat use ℕ, ◌+◌, ◌≤◌, min
from std.Path use ◌≡◌

Shut : Type 0 → Type 0
Shut A = A

Step : Type 0
Step = ℕ → ℕ

under_a_binder : (a b c d : ℕ) → Shut (ℕ → a + b + c + d ≡ a + (b + c + d))
under_a_binder a b c d =
  let e : a + b + c + d ≡ a + (b + c + d) = omega only in unfold Shut in λ k. e

applied : (a b c : ℕ) → b ≤ min c 9 → a ≤ b → (a ≤ 9 → Step) → Step
applied a b c p q f = let k : Step = f (omega only (p, q)) in unfold Step in λ x. k x
"#,
    );
}

/// A call in an `unfold … in` may take a part of a `let` from outside whose type names more than the part does.
#[test]
fn a_call_in_a_form_takes_a_part_of_a_let() {
    passes(
        "form-takes-a-part",
        r#"from std.Nat use ℕ
from std.Path use ◌≡◌, refl

Shut : Type 0 → Type 0
Shut A = A

by_rw : (P : ℕ → Type 0) (a m n : ℕ) → m ≡ n → P a × P m → Shut (P a)
by_rw P a m n e h = let k = rw e at h in unfold Shut in assumption

by_simp : (P : ℕ → Type 0) (a m n : ℕ) → m ≡ n → P a × P m → Shut (P a)
by_simp P a m n e h = let k = simp e at h in unfold Shut in search
"#,
    );
}

/// At an order `rw` seeks a side condition, though a hypothesis is open that its last term tells.
#[test]
fn at_an_order_a_side_condition_is_sought_beside_an_open_let() {
    passes(
        "side-condition-at-an-order",
        r#"from std.Nat use ℕ, zero, suc
from std.Path use ◌≡◌

data Le : ℕ → ℕ → Type 0 where
  none : {n : ℕ} → Le zero n
  both : {m n : ℕ} → Le m n → Le (suc m) (suc n)

same : (n : ℕ) → Le n n
same zero = none
same (suc n) = both (same n)

t : (most : ℕ → ℕ → ℕ) (e : (a b : ℕ) → Le a b → most a b ≡ b) (c s : ℕ) → Le c s → Le s (most c s)
t most e c s l = let r = same _ in rw e r
"#,
    );
}

/// At `≤` as at a path, `first_of` goes on after a call inside a list that met a blank of that list.
#[test]
fn at_an_order_first_of_goes_on_beside_a_blank_of_the_list() {
    passes(
        "next-call-at-an-order",
        r#"from Prim.Native.Nat use ℕ, ◌+◌, ◌≤◌
from std.Path use ◌≡◌, refl

same : ℕ → ℕ
same n = n

is_same : (n : ℕ) → n ≤ n + 1 → same n ≡ n
unfolding same
is_same n p = refl

t : (a b : ℕ) → a ≡ b → b ≤ a
t a b h = first_of (simp (is_same _ omega), omega)
"#,
    );
}

/// A family of records that a lemma takes is found field by field from a listed hypothesis.
#[test]
fn a_family_of_records_is_found_by_its_fields() {
    passes(
        "family-by-its-fields",
        r#"from std.Nat use ℕ
from std.Path use ◌≡◌, refl

record R : Type 0 where
  a : ℕ
  b : ℕ

data P (x y : ℕ) : Type 0 where
  p : P x y

f : ℕ → ℕ
f n = 0

g : ℕ → ℕ
g n = n

l : (s : ℕ → R) → ((n : ℕ) → P (s n).a (s n).b) → f 0 ≡ 0
unfolding f
l s h = refl

t : (h : (n : ℕ) → P (f n) (g n)) → f 0 ≡ 0
t h = rw (l, h)
"#,
    );
}

/// The call in a field of the goal's pair has computed, and the lemma fits by that call.
#[test]
fn a_lemma_gives_a_pair_at_a_call_that_has_computed() {
    passes(
        "pair-at-a-numeral",
        r#"from Prim.Native.Nat use ℕ, ◌*◌, ◌+◌, ◌≤◌
from Prim.Native.Nat.Arith use arith

abbrev twice : ℕ → ℕ
twice n = n * 2

a_product : (P : ℕ → ℕ → Type 0) (up : (x : ℕ) → (m : ℕ) × P (x * 8) m) → (m : ℕ) × P (4 * 8) m
a_product P up = grind up

a_sum : (P : ℕ → ℕ → Type 0) (up : (x : ℕ) → (m : ℕ) × P (x + 8) m) → (m : ℕ) × P (4 + 8) m
a_sum P up = grind

a_call : (P : ℕ → ℕ → Type 0) (up : (x : ℕ) → (m : ℕ) × P (twice x) m) → (m : ℕ) × P (twice 4) m
a_call P up = grind

beside_a_bound : (P : ℕ → ℕ → Type 0) (up : (x : ℕ) → (m : ℕ) × (m ≤ x) × P (x * 8) m)
    → (m : ℕ) × (m ≤ 4) × P (4 * 8) m
beside_a_bound P up = grind arith
"#,
    );
}

/// A goal that names a hole's `let` through a second `let` is a goal of a sketch, as where the first is named.
#[test]
fn a_second_let_of_a_hole_leaves_a_sketch() {
    let one = |(name, goal): (&str, &str)| {
        format!(
            "{name} : (P : ℕ → ℕ → Type 0) → ℕ\n{name} P = let x : ℕ = ? in let a : (n : ℕ) → P n x = ? in let b : {goal} = search in 0\n\n"
        )
    };
    let all = [("once", "P 0 x"), ("twice", "(let v = x in P 0 v)")];
    let said = report("two-lets-of-a-hole", &String::from_iter(all.map(one)));
    for (name, _) in all {
        assert_eq!(said[name].0, "has-holes", "{name}: {}", said[name].2);
    }
}

/// The proof that a call in an `unfold … in` gives is not computed to see which variables it takes, if it plainly takes them.
#[test]
fn a_long_term_of_a_call_in_a_form_is_not_computed() {
    passes(
        "long-term-in-a-form",
        r#"from Prim.Native.Nat use ℕ, ◌≤◌, ◌<◌, compare, Ordering
from Prim.Native.Nat.Arith use arith
from std.Path use ◌≡◌
from std.Bool use Bool, true, false, cond
from std.List use List, [], ◌∷◌

abbrev below : ℕ → ℕ → Bool
below a b = elim (compare a b) [ Ordering.lt ↦ true | Ordering.eq ↦ false | Ordering.gt ↦ false ]

data Band : Type 0 where
  k0 k1 k2 k3 k4 k5 k6 k7 k8 k9 k10 k11 k12 k13 k14 k15 k16 k17 k18 : Band

data Place : Type 0 where
  home near far : Place

band : ℕ → Band
band b =
  cond (below b 10) k0 (
  cond (below b 20) k1 (
  cond (below b 30) k2 (
  cond (below b 40) k3 (
  cond (below b 50) k4 (
  cond (below b 60) k5 (
  cond (below b 70) k6 (
  cond (below b 80) k7 (
  cond (below b 90) k8 (
  cond (below b 100) k9 (
  cond (below b 110) k10 (
  cond (below b 120) k11 (
  cond (below b 130) k12 (
  cond (below b 140) k13 (
  cond (below b 150) k14 (
  cond (below b 160) k15 (
  cond (below b 170) k16 (
  cond (below b 180) k17 (k18))))))))))))))))))

go : Place → Band → Place
go home k0 = home
go home k1 = near
go near k0 = home
go _ _ = far

walk : Place → List ℕ → Place
walk s [] = s
walk s (b ∷ l) = walk (go s (band b)) l

t : (a : ℕ) → 140 ≤ a → a < 170 → walk home (a ∷ []) ≡ home → ⊥
t a l u h = unfold walk go band in grind_qf arith
"#,
    );
}

/// A row that has waited for a blank goes on as it does where the blank is written: what stands for its own term is not open to it.
#[test]
fn a_row_that_has_waited_goes_past_a_form_as_its_written_twin() {
    let row = "first_of (search (suc (unfold unit in B)) steps 1, assumption only n)";
    let one = |(name, entry): (&str, &str)| {
        let row = row.replace('B', entry);
        format!(
            "{name} : ℕ → ℕ\n{name} n = let x : ℕ = _ in let r : ℕ = {row} in let q : x ≡ 0 = refl in r\n\n"
        )
    };
    let all = [("right", "n"), ("told", "x"), ("ill", "true")];
    let text = "unit : ℕ\nunit = 1\n\n".to_string() + &String::from_iter(all.map(one));
    let said = report("has-waited", &text);
    let status = all.map(|it| &*said[it.0].0);
    assert_eq!(status, ["admitted", "admitted", "rejected"], "{said:?}");
}

/// `cc` goes as far in a row as it does alone: a block of five binds, each step told by a hypothesis.
#[test]
fn cc_in_a_row_goes_through_a_block_of_binds() {
    let text = "infixl 10 ◌>>=◌
abbrev ◌>>=◌ : Option ℕ → (ℕ → Option ℕ) → Option ℕ
none >>= f = none
some x >>= f = f x

abbrev five : (ℕ → Option ℕ) → ℕ → Option ℕ
five g a = g a >>= λ b. g b >>= λ c. g c >>= λ d. g d >>= λ e. g e >>= λ f. some f

mod _ (g : ℕ → Option ℕ) (a b c d e f : ℕ) (p : g a ≡ some b) (q : g b ≡ some c) (r : g c ≡ some d)
    (s : g d ≡ some e) (t : g e ≡ some f) where
  alone : five g a ≡ some f
  alone = cc

  before : five g a ≡ some f
  before = first_of (cc, omega)

  after : five g a ≡ some f
  after = first_of (omega, cc)
";
    let said = report("binds-in-a-row", text);
    for name in ["alone", "before", "after"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn many_data_types_do_no_harm_over_the_cache() {
    let each = |n: usize, between: &str, it: &str| {
        let all = (0..n).map(|k| it.replace('#', &k.to_string()));
        all.collect::<Vec<_>>().join(between)
    };
    let uses = "from std.Nat use suc, zero, ℕ\nfrom std.Path use ◌≡◌\n";
    let copy = "\ndata T# : Type 0 where\n  l# : T#\n  n# : (ℕ → T#) → T#\n\n\
         abbrev d# : T# → ℕ\nd# l# = 0\nd# (n# f) = suc (d# (f 0))\n\n\
         t# : (f : ℕ → T#) (n : ℕ) → d# (f 0) ≡ n → d# (n# f) ≡ suc n\nt# f n h = grind\n";
    let text = format!(
        "{uses}\nbig {{{}}} : Type ({}) → ℕ\nbig _ = zero\n{}{}",
        each(60, " ", "a#"),
        each(60, " ⊔ ", "(a# + 7)"),
        each(1000, "", "\np# : ℕ\np# = zero\n"),
        each(40, "", copy)
    );
    run_as("check", "sevens", &[("Lib.antt", uses)]);
    let out = run_with(&["check", "-j", "1"], "sevens", &[("Lib.antt", &text)]);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
}

/// A path that is written out is a proof at each type at which it stands.
#[test]
fn a_written_path_is_a_proof_at_two_types() {
    passes(
        "path-at-two-types",
        r#"from Prim.Native.Nat use ℕ, ◌+◌
from std.Bool use Bool, true, false
from std.List use List, []
from std.Option use Option, none, some
from std.Path use refl, ◌≡◌

abbrev NilN : Type 0
NilN = ◌≡◌ {A = List ℕ} [] []
abbrev NilB : Type 0
NilB = ◌≡◌ {A = List Bool} [] []
t1 : (F : NilN → ℕ) (G : NilB → ℕ) (p : NilN) (q : NilB) → F refl + G refl ≡ F p + G q
t1 F G p q = grind
t1q : (F : NilN → ℕ) (G : NilB → ℕ) (p : NilN) (q : NilB) → F refl + G refl ≡ F p + G q
t1q F G p q = grind_qf
t5 : (F : Option NilN → ℕ) (G : Option NilB → ℕ) (p : NilN) (q : NilB) → F (some refl) + G (some refl) ≡ F (some p) + G (some q)
t5 F G p q = grind
t5q : (F : Option NilN → ℕ) (G : Option NilB → ℕ) (p : NilN) (q : NilB) → F (some refl) + G (some refl) ≡ F (some p) + G (some q)
t5q F G p q = grind_qf
abbrev ON : Type 0
ON = ◌≡◌ {A = Option ℕ} none none
abbrev OB : Type 0
OB = ◌≡◌ {A = Option Bool} none none
t11 : (b : Bool) (p : ON) (q : OB) (F : ON → ℕ) (G : OB → ℕ) → elim b [ true ↦ F refl | false ↦ G refl ] ≡ elim b [ true ↦ F p | false ↦ G q ]
t11 b p q F G = grind
t11q : (b : Bool) (p : ON) (q : OB) (F : ON → ℕ) (G : OB → ℕ) → elim b [ true ↦ F refl | false ↦ G refl ] ≡ elim b [ true ↦ F p | false ↦ G q ]
t11q b p q F G = grind_qf
"#,
    );
}

/// A path that is written out is no proof at the type of a term that is only alike.
#[test]
fn a_written_path_is_not_taken_at_another_type() {
    let said = report(
        "path-at-another-type",
        "at_another : (a b : ℕ) (e : a ≡ b) (F : (n : ℕ) → n ≡ n → ℕ) (q : b ≡ b) → F a refl ≡ F b q
at_another a b e F q = grind

at_its_own : (a b : ℕ) (e : a ≡ b) (F : (n : ℕ) → n ≡ n → ℕ) (p : a ≡ a) (q : b ≡ b) → F a refl + F b q ≡ F a p + F b refl
at_its_own a b e F p q = grind_qf
",
    );
    assert_eq!(said["at_another"].1, "grind-not-looked-into");
    assert_eq!(said["at_its_own"].0, "admitted", "{}", said["at_its_own"].2);
}

/// A function that was read short as an argument is read so as a side of an equation.
#[test]
fn a_found_family_is_its_variable_in_an_equation() {
    passes(
        "short-side",
        r#"from std.Path use ◌≡◌

H : {A : Type 0} {p q : A → Type 0} → ((a : A) → p a) → ((a : A) → q a) → Type 1
H {p} {q} _ _ = p ≡ q

lem : {A : Type 0} {p q : A → Type 0} (x : (a : A) → p a) (y : (a : A) → q a) → H x y → (p ≡ q)
unfolding H
lem x y h = h

found : {A : Type 0} {p q : A → Type 0} (x : (a : A) → p a) (y : (a : A) → q a) → H x y → p ≡ q
found x y h = grind_qf (lem x y)

record S (A : Type 0) : Type 1 where
  mem : A → Type 0

fields : {A : Type 0} (s t : S A) (x : (a : A) → s.mem a) (y : (a : A) → t.mem a) → H x y → s.mem ≡ t.mem
fields s t x y h = grind_qf (lem x y)

denied : {A : Type 0} {p q : A → Type 0} (x : (a : A) → p a) (y : (a : A) → q a) → ¬ (p ≡ q) → ¬ (H x y)
denied x y n = grind (lem x y)
"#,
    );
}

/// A call that is refused after it has read a function short has a last course in which the function stays as it is written.
#[test]
fn a_last_course_leaves_functions_long() {
    let said = report(
        "last-course",
        "mod _ (c : Bool) (g : Bool → Bool) (H : (ℕ → ℕ) → ℕ) (b : ℕ) where
  handed_on : c ≡ true → either c (λ x. elim x [ true ↦ false | false ↦ true ]) g true ≡ false
  handed_on e = grind

  ground : c ≡ true → either c (λ x. elim x [ true ↦ false | false ↦ true ]) g true ≡ false
  ground e = grind_qf

  key : ((a : ℕ) → H (λ x. elim x [ zero ↦ a | suc m ↦ m ]) ≡ a) → H (λ x. elim x [ zero ↦ b | suc m ↦ m ]) ≡ b
  key h = grind

  last : c ≡ true → either c (λ x. elim x [ true ↦ false | false ↦ true ]) g true ≡ false
  last e = first_of (assumption, grind)

  not_so : c ≡ true → either c (λ x. elim x [ true ↦ false | false ↦ true ]) g true ≡ true
  not_so e = grind
",
    );
    for name in ["handed_on", "ground", "key", "last"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["not_so"].0, "rejected");
}

/// Where nothing follows a refusal, a search that nested too deep is made again with its deep tries stopped.
#[test]
fn a_last_course_stops_deep_tries_at_any_goal() {
    let said = report(
        "deep-tries",
        "mod _ (A : Type 0) (join : A → A → A) (unit : A) (size : A → ℕ) where
  abbrev times : A → ℕ → A
  times a zero = unit
  times a (suc n) = join a (times a n)

  record Closed : Type 1 where
    Has : A → Type 0
    down : (b : A) (l e : ℕ) → l ≤ e → Has (times b e) → Has (times b l)

  mod _ (inj : (a b : A) → size a ≡ size b → a ≡ b) (c : Closed) (a : A) (n : ℕ) (e : n < 4294967296) (h : c.Has (times a n)) where
    in_a_let : c.Has (times a (n / 2))
    in_a_let = let r : c.Has (times a (n / 2)) = grind in r

    abbrev read : c.Has (times a (n / 2))
    read = grind

    with_a_value : (k : ℕ) × (k ≡ n / 2) × c.Has (times a k)
    with_a_value = grind

    more : ℕ
    more = let r : c.Has (times a (n + 1)) = grind in 0

abbrev tri : ℕ → ℕ
tri zero = 0
tri (suc n) = suc n + tri n

mod _ (Q P : ℕ → Type 0) (a b : ℕ) (deep : ((y : ℕ) → P y → tri 900000 ≤ y) → Q 0) (low : a ≤ b → Q 0) (high : b ≤ a → Q 0) where
  past_a_deep_try : Q 0
  past_a_deep_try = grind

  abbrev read_past_a_deep_try : Q 0
  read_past_a_deep_try = grind
",
    );
    for name in ["in_a_let", "with_a_value", "past_a_deep_try"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!([&said["read"].0, &said["more"].0], ["rejected"; 2]);
    assert_eq!(said["read_past_a_deep_try"].1, "grind-count-met");
}

/// A law is taken at a wide bound outside any try. The last course of all leaves that instance out.
#[test]
fn a_last_course_leaves_out_deep_instances() {
    let said = report(
        "deep-instances",
        "record Cell (A : Type 0) : Type 0 where
  now : A

mod _ (A : Type 0) (join : A → A → A) (unit : A) where
  abbrev times : A → ℕ → A
  times a zero = unit
  times a (suc n) = join a (times a n)

  record Laws : Type 1 where
    Has : A → Type 0
    down : (b : A) (l e : ℕ) → l ≤ e → Has (times b e) → Has (times b l)
    Bad : Cell A → Type 0
    never : (b : A) → ¬ Bad (record { now = b })

  mod _ (Q : Type 0) (x : Cell A) (n : ℕ) (e : n < 4294967296) where
    premise : (c : Laws) → c.Has (times x.now n) → c.Bad x → Q
    premise = grind

    conclusion : (c : Laws) (Big : ℕ → Type 0) → ((k : ℕ) → Big k → c.Has (times x.now k)) → Big 4294967296 → c.Bad x → Q
    conclusion = grind

    last : (c : Laws) → c.Has (times x.now n) → c.Bad x → Q
    last = first_of (grind_qf, grind)

    not_so : (c : Laws) → c.Has (times x.now n) → Q
    not_so = grind
",
    );
    for name in ["premise", "conclusion", "last"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["not_so"].0, "rejected");
}

/// The witnesses are fields of coercions that are stuck. The last course of all looks into what is made of them.
#[test]
fn a_last_course_reads_what_is_stuck_on_a_coercion() {
    let said = report(
        "stuck-on-a-coercion",
        "record Cell : Type 0 where
  now : List ℕ

abbrev Splits : Cell → Option Cell → Type 0
Splits b (some rest) = (taken : List ℕ) × (b.now ≡ taken ++ rest.now)
Splits b none = ℕ

mod _ (assoc : (a b c : List ℕ) → (a ++ b) ++ c ≡ a ++ (b ++ c)) (start once again : Cell) (r s : Option Cell)
    (e : Splits start r) (is : r ≡ some once) (f : Splits once s) (so : s ≡ some again) where
  facts : (taken : List ℕ) × (start.now ≡ taken ++ again.now)
  facts =
    let (first, one) = rw is at e in
    let (second, two) = rw so at f in
    (first ++ second, grind_qf (one, two, assoc first second again.now))

  lemma : (taken : List ℕ) × (start.now ≡ taken ++ again.now)
  lemma =
    let (first, one) = rw is at e in
    let (second, two) = rw so at f in
    (first ++ second, grind)

  not_so : (taken : List ℕ) × (start.now ≡ taken ++ again.now)
  not_so =
    let (first, one) = rw is at e in
    let (second, two) = rw so at f in
    (second ++ first, grind)
",
    );
    for name in ["facts", "lemma"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["not_so"].0, "rejected");
}

/// Two functions that are equal at each argument stand in the cases of a recursion that waits. The last course knows their type by the call.
#[test]
fn a_last_course_types_the_functions_of_a_call() {
    let said = report(
        "functions-of-a-call",
        "abbrev below : ℕ → ℕ → Bool
below x y = not (leb y x)

abbrev under : ℕ → ℕ → Bool
under x y = leb (x + 1) y

abbrev Rising : {K : Type 0} → (K → K → Bool) → List K → Type 0
Rising _ [] = ℕ
Rising lt (a ∷ []) = ℕ
Rising lt (a ∷ b ∷ rest) = (lt a b ≡ true) × Rising lt (b ∷ rest)

pointwise : (l : List ℕ) → Rising below l → Rising under l
pointwise l r = grind arith

facts : (l m : List ℕ) → l ≡ m → Rising below l → Rising under m
facts l m e r = grind_qf arith

not_so : (l : List ℕ) → Rising below l → Rising leb l
not_so l r = grind arith
",
    );
    for name in ["pointwise", "facts"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["not_so"].0, "rejected");
}

/// The key's function and the term's are one code but for a type, and the term's lies in the body of an `abbrev`.
#[test]
fn the_last_course_of_all_fits_a_key_to_code_that_the_call_does_not_write() {
    let said = report(
        "code-behind-an-abbrev",
        "abbrev Same : {A : Type 0} → A → A → Type 0
Same a b = b ≡ a

abbrev Each : {A : Type 0} → (A → A → Type 0) → List A → List A → Type 0
Each _ [] [] = ℕ
Each r (a ∷ l) (b ∷ m) = r a b × Each r l m
Each _ _ _ = ⊥

abbrev or_equal : {A : Type 0} → (A → A → Type 0) → A → A → Type 0
or_equal r a b = (b ≡ a) ⊎ r a b

all_same : {A : Type 0} (l m : List A) → Each (or_equal Same) l m → m ≡ l
all_same [] [] _ = refl
all_same (a ∷ l) (b ∷ m) (inl p, rest) = λ i. p i ∷ all_same l m rest i
all_same (a ∷ l) (b ∷ m) (inr p, rest) = λ i. p i ∷ all_same l m rest i
all_same [] (_ ∷ _) never = absurd never
all_same (_ ∷ _) [] never = absurd never

record Rel (A : Type 0) : Type 1 where
  holds : A → A → Type 0

abbrev on_numbers : Rel ℕ
on_numbers = record { holds = λ a b. b ≡ a }

record Sheet : Type 0 where
  rows : List ℕ
  at : ℕ × ℕ

abbrev sheet : List ℕ → Sheet
sheet l = record { rows = l; at = (0, 0) }

behind : (l m : List ℕ) → Each (or_equal on_numbers.holds) l m → sheet m ≡ sheet l
behind l m e = grind all_same

not_so : (l m k : List ℕ) → Each (or_equal on_numbers.holds) l m → sheet k ≡ sheet l
not_so l m k e = grind all_same
",
    );
    assert_eq!(said["behind"].0, "admitted", "{}", said["behind"].2);
    assert_eq!(said["not_so"].0, "rejected");
}

/// Of two writings of a long list one waits far down. A last course reads it on.
#[test]
fn a_last_course_reads_on_what_waits_far_down() {
    let list = |k: usize| format!("(1 ∷ 2 ∷ 3 ∷ 4 ∷ 5 ∷ 6 ∷ 7 ∷ 8 ∷ 9 ∷ 10 ∷ 11 ∷ {k} ∷ [])");
    let case = |rest: String, k: usize| {
        format!("elim (same l {}) [ true ↦ {k} | false ↦ {rest} ]", list(k))
    };
    let known = |k: usize| format!("same l (copy s {}) ≡ {} → ", list(k), k == 35);
    let (which, known) = (
        (20..36).rfold("0".into(), case),
        String::from_iter((20..36).map(known)),
    );
    let text = format!(
        "abbrev same : List ℕ → List ℕ → Bool
same [] [] = true
same [] (_ ∷ _) = false
same (_ ∷ _) [] = false
same (x ∷ xs) (y ∷ ys) = leb x y && same xs ys

abbrev copy : Bool → List ℕ → List ℕ
copy s [] = []
copy s (x ∷ l) = x ∷ copy s l

abbrev which : List ℕ → ℕ
which l = {which}

t : (s : Bool) (l : List ℕ) → {known}which l ≡ 35
t = grind
"
    );
    let said = report("read-on", &text);
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

/// A call that finds no value for a field is made once more as one of `grind_qf`, which passes over the lemmas;
/// not if other declarations may read the value.
#[test]
fn a_call_that_finds_no_value_is_made_as_grind_qf() {
    let said = report(
        "as-grind-qf",
        "twice : (n : ℕ) → n + n ≡ 2 * n
twice n = omega

mod _ (Q : ℕ → ℕ → Type 0) (mid : ℕ) (low : (m : ℕ) → m < mid → (x : ℕ) × Q m x) (high : (m : ℕ) → mid ≤ m → (x : ℕ) × Q m x) where
  joined : (n : ℕ) → (x : ℕ) × Q n x
  joined = grind

  beside_a_lemma : (n : ℕ) → (x : ℕ) × Q n x
  beside_a_lemma = grind twice

  last : (n : ℕ) → (x : ℕ) × Q n x
  last = first_of (assumption, grind)

  followed : (n : ℕ) → (x : ℕ) × Q n x
  followed = first_of (grind, assumption)

  abbrev read : (n : ℕ) → (x : ℕ) × Q n x
  read = grind

  not_so : (n : ℕ) → (x : ℕ) × Q x n
  not_so = grind
",
    );
    for name in ["joined", "beside_a_lemma", "last", "followed"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    for name in ["read", "not_so"] {
        assert_eq!(said[name].0, "rejected", "{name}");
    }
}

#[test]
fn a_key_that_shares_a_part_takes_little_memory() {
    let twice = |end: &str| format!("{}{end}{}", "(d ".repeat(14), ")".repeat(14));
    let (key, goal) = (twice("(H (λ y. T y x))"), twice("(H (λ y. T y 3))"));
    let text = format!(
        "{HEAD}K : ℕ → ℕ → ℕ\nK a b = 0\n\nT : ℕ → ℕ → ℕ\nT a b = a\n\nH : (ℕ → ℕ) → ℕ\nH a = 0\n\nabbrev d : ℕ → ℕ\nd a = T a a\n
lem : (x : ℕ) → K {key} x ≡ 0\nunfolding K\nlem x = refl\n\nt : K {goal} 3 ≡ 0\nt = grind lem\n"
    );
    let words = ["check", "--process-memory", "640MiB"];
    let out = run_with(&words, "beginnings", &[("Lib.antt", &text)]);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
}

#[test]
fn a_match_counts_by_the_length_of_its_binding() {
    let twice = |end: &str| format!("{}{end}{}", "(d ".repeat(20), ")".repeat(20));
    let (key, goal) = (
        twice("(T z (H (λ y. T y x)))"),
        twice("(T z (H (λ y. T y 3)))"),
    );
    let said = report(
        "by-length",
        &format!(
            "K : ℕ → ℕ → ℕ\nK a b = 0\n\nT : ℕ → ℕ → ℕ\nT a b = a\n\nH : (ℕ → ℕ) → ℕ\nH a = 0\n\nabbrev d : ℕ → ℕ\nd a = T a a\n
lem : (x : ℕ) → K (H (λ z. T 1 {key})) x ≡ 0\nunfolding K\nlem x = refl\n\nt : K (H (λ z. T 2 {goal})) 3 ≡ 0\nt = grind lem steps 5000000\n"
        ),
    );
    assert_eq!(said["t"].0, "rejected");
}

#[test]
fn a_large_repeated_part_of_a_key_is_cheap() {
    let twice = |end: &str| format!("{}{end}{}", "(d ".repeat(12), ")".repeat(12));
    let level = |k: u32| {
        let below = k - 1;
        format!(
            "abbrev m{k} : ℕ → ℕ → ℕ\nm{k} k x = T (m{below} (k + k) x) (m{below} (k + k + 1) x)\n\n"
        )
    };
    let said = report(
        "put-off-once",
        &format!(
            "K : ℕ → ℕ → ℕ → ℕ → ℕ\nK a b c d = 0\n\nT : ℕ → ℕ → ℕ\nT a b = a\n\ng : ℕ → ℕ\ng a = a\n\nH : (ℕ → ℕ) → ℕ\nH a = 0\n
abbrev d : ℕ → ℕ\nd a = T a a\n\nabbrev m0 : ℕ → ℕ → ℕ\nm0 k x = T x k\n\n{}
lem : (f : ℕ → ℕ) (x y : ℕ) → K (g y) {} (H f) x ≡ 0\nunfolding K\nlem f x y = refl\n
t : (b : ℕ) → {}K b {} (H (λ z. 9)) 3 ≡ 0\nt b {}= grind lem\n",
            String::from_iter((1..13).map(level)),
            twice("(f (m12 1 x))"),
            String::from_iter((0..16).map(|k| format!("g {k} ≡ b → "))),
            twice("9"),
            String::from_iter((0..16).map(|k| format!("is{k} "))),
        ),
    );
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

#[test]
fn a_large_repeated_part_with_many_variables_is_cheap() {
    let each = |n: u32, it: &dyn Fn(u32) -> String| String::from_iter((0..n).map(it));
    let twice = |end: &str| format!("{}{end}{}", "(d ".repeat(11), ")".repeat(11));
    let xs = each(240, &|k| format!("x{k} "));
    let said = report(
        "computed-once",
        &format!(
            "data R : Type 0 where\n  mk : {}R\n\ndata S : Type 0 where\n  pr : {}S\n
K : ℕ → ℕ → (S → ℕ) → R → ℕ\nK a b c d = 0\n\nT : ℕ → ℕ → ℕ\nT a b = a\n\ng : ℕ → ℕ\ng a = a\n
abbrev d : ℕ → ℕ\nd a = T a a\n\nabbrev E : ℕ → R\nE a = mk {}\n
lem : (f : S → ℕ) ({xs}y : ℕ) → K (g y) {} f (mk {xs}) ≡ 0\nunfolding K\nlem f {xs}y = refl\n
t : (b : ℕ) → {}T (K b {nine} (λ _. 9) (E 4)) (K b {nine} (λ _. 9) (E 3)) ≡ T 0 0\nt b {}= grind lem\n",
            "ℕ → ".repeat(240),
            "R → ".repeat(8),
            "a ".repeat(240),
            twice(&format!("(f (pr {}))", format!("(mk {xs}) ").repeat(8))),
            each(16, &|k| format!("g {k} ≡ b → ")),
            each(16, &|k| format!("is{k} ")),
            nine = twice("9"),
        ),
    );
    assert_eq!(said["t"].0, "admitted", "{}", said["t"].2);
}

/// A record that two rewrites have moved is one term, also where the tubes in its fields are written in two ways.
#[test]
fn cc_joins_a_moved_record_with_itself() {
    let one = |(name, of): (&str, &str)| {
        format!(
            "{name} : (find : Pinned 0 → Found) (a b y : ℕ) → a ≡ b → b ≡ 0 → (p q : Pinned a) → y ≡ 0 → ℕ\n\
             {name} find a b y e f p q s =\n  let it = find (rw (e, f) at p) in\n  let other = find (rw (e, f) at q) in\n  \
             let h = rw it.ans at s in\n  let same : y ≡ {of}.w = cc only h in\n  0\n\n"
        )
    };
    let records = "record Pinned (n : ℕ) : Type 0 where\n  c : ℕ\n  eq : n ≡ c\n\n\
        record Found : Type 0 where\n  w : ℕ\n  ans : 0 ≡ w\n\n";
    let all = [("itself", "it"), ("another", "other")];
    let text = records.to_string() + &String::from_iter(all.map(one));
    let said = report("moved-record", &text);
    let status = all.map(|it| &*said[it.0].0);
    assert_eq!(status, ["admitted", "rejected"], "{said:?}");
}

/// The hypothesis at a field that takes arguments is the call that the text writes: one term, under equations and keys.
#[test]
fn a_hypothesis_at_a_field_with_arguments_is_the_written_call() {
    let said = report(
        "field-with-arguments",
        "data O : Type 0 where
  oz : O
  os : O → O
  lim : (ℕ → O) → O

abbrev d : ℕ → O → ℕ
d a oz = a + 1
d a (os b) = d a b
d a (lim f) = d a (f 0)

mutual
  data T (A : Type 0) : Type 0 where
    leaf : T A
    node : F A → T A
  data F (A : Type 0) : Type 0 where
    fun : (ℕ → T A) → F A

abbrev mutual
  sT : {A : Type 0} → T A → ℕ
  sT leaf = 1
  sT (node f) = sF f

  sF : {A : Type 0} → F A → ℕ
  sF (fun g) = sT (g 0)

block : (g : ℕ → T ℕ) → sT (g 0) ≡ 2 → suc (sF (fun g)) ≡ 3
block g e = grind

ground : (g : ℕ → T ℕ) → sT (g 0) ≡ 2 → suc (sF (fun g)) ≡ 3
ground g e = grind_qf

equal : (a b : ℕ) (f : ℕ → O) (o : O) → a ≡ b → f 0 ≡ o → d b o ≡ d a (lim f)
equal a b f o p q = grind

both : (a b : ℕ) (f : ℕ → O) (o : O) → a ≡ b → d a o + d a (lim f) ≡ d b (lim f) + d a o
both a b f o p = grind arith

key : (a : ℕ) (f : ℕ → O) → ((g : ℕ → O) → d a (lim g) ≤ 9) → d a (f 0) ≤ 9
key a f h = grind arith

term : (a : ℕ) (f : ℕ → O) → ((n : ℕ) → d a (f n) ≤ 9) → d a (lim f) ≤ 9
term a f h = grind arith

abbrev carried : ℕ → O → ℕ
carried s oz = s
carried s (os b) = carried s b
carried s (lim f) = carried s (f 0)

wide : (n : ℕ) (o : O) → n ≡ 18446744073709551648 → carried n o ≡ carried 18446744073709551648 o
wide n o e = grind

redex : (m n : ℕ) (f : ℕ → O) → m ≡ n → carried ((λ (z : ℕ). m) m) (lim f) ≡ carried n (f 0)
redex m n f e = grind

abbrev fuel : ℕ → (ℕ → O) → ℕ → ℕ
fuel zero code k = k
fuel (suc n) code k = elim (code k) [ oz ↦ fuel n code (k + 1) | os _ ↦ fuel n code (k * 2) | lim g ↦ k ]

idle : (code : ℕ → O) (x : ℕ) → fuel 20 code x ≤ 3 → fuel 20 code x ≤ 4
idle code x h = grind arith

apart : (a b : ℕ) (f : ℕ → O) (o : O) → f 0 ≡ o → d b o ≡ d a (lim f)
apart a b f o q = grind
",
    );
    let proved = [
        "block", "ground", "equal", "both", "key", "term", "wide", "redex", "idle",
    ];
    for name in proved {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["apart"].0, "rejected");
}

/// A hypothesis in reach asks for the goal itself: the last course does not try that premise.
#[test]
fn a_premise_that_is_the_goal_is_not_tried_at_last() {
    let said = report(
        "premise-is-the-goal",
        "given : (A : Type 0) → (((h i j c : ℕ) → h < c → i < c → j < c → (h + i) % c ≡ (h + j) % c → i ≡ j) → A) → A
given A k = k (grind arith)

denied : (((h i j c : ℕ) → h < c → i < c → j < c → (h + i) % c ≡ (h + j) % c → i ≡ j) → ⊥) → ⊥
denied k = k (grind arith)

not_so : (A : Type 0) → (((h i j c : ℕ) → h < c → i ≤ c → j < c → (h + i) % c ≡ (h + j) % c → i ≡ j) → A) → A
not_so A k = k (grind arith)
",
    );
    for name in ["given", "denied"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["not_so"].0, "rejected");
}

/// Codes that differ in what was written in for variables are read over a common code, last of all.
#[test]
fn codes_are_read_over_a_common_code() {
    passes(
        "common-code",
        r#"from Prim.Native.Nat use ℕ, zero, suc, ◌+◌, ◌≤◌
from Prim.Native.Nat.Arith use arith
from std.Path use ◌≡◌
from std.Bool use Bool, true, false
from std.List use List, [], ◌∷◌

abbrev All : (ℕ → Type 0) → List ℕ → Type 0
All P [] = Unit {0}
All P (a ∷ l) = P a × All P l

matched : (a b : ℕ) (l : List ℕ) → a ≡ b → All (λ x. x ≤ a) l → All (λ x. x ≤ b) l
matched zero b l e h = grind
matched (suc a) b l e h = grind

listed : (a b : ℕ) (l : List ℕ) (lem : (n : ℕ) → All (λ x. x ≤ n) l) → suc a ≡ b → All (λ x. x ≤ b) l
listed a b l lem e = grind_qf (lem (suc a))

stated : (a b : ℕ) (l : List ℕ) → let c = suc a in c ≡ b → All (λ x. x ≤ c) l → All (λ x. x ≤ b) l
stated = grind

moves : (W : ℕ → Type 0) (r : (n : ℕ) → W n) (h : (n : ℕ) → (ℕ → W n) → ℕ) (a b : ℕ)
    → a ≡ b → h a (λ _. r a) ≡ h b (λ _. r b)
moves W r h zero b e = grind
moves W r h (suc a) b e = grind

g : ℕ → ℕ
g _ = 0

lem : (c : Bool) (n : ℕ) → g (elim c [ true ↦ n + 1 | false ↦ n + 2 ]) ≤ n
unfolding g
lem c n = omega

needs : (c : Bool) (n : ℕ) → g (elim c [ true ↦ n + 1 | false ↦ n + 2 ]) ≤ n → ℕ
needs c n p = n

argument : (c : Bool) (a : ℕ) → ℕ
argument c a = needs c (a + 3) (grind lem)

by_cases : (n : ℕ) (c : Bool) → g (elim c [ true ↦ n + 1 | false ↦ n + 2 ]) ≤ n + 1
by_cases zero c = grind lem
by_cases (suc k) c = grind lem

neither : (a b : ℕ) (l : List ℕ) → a + 1 ≡ g b → All (λ x. x ≤ a + 1) l → All (λ x. x ≤ g b) l
neither a b l e h = grind_qf

wants : (P : ℕ → ℕ → Type 0) (n : ℕ) (l : List ℕ) → All (λ x. P x n) l → All (λ x. P x n) l
wants P n l h = h

unfolds : (P : ℕ → ℕ → Type 0) (a b : ℕ) (l : List ℕ) → g a ≡ b → All (λ x. P x b) l → All (λ x. P x (g a)) l
unfolding needs
unfolds P a b l e h = wants P (g a) l grind

helper : (a b : ℕ) (h : (ℕ → ℕ) → ℕ) (W : ℕ → Type 0) (r : (n : ℕ) → W n) (k : (n : ℕ) → (ℕ → W n) → ℕ)
    → a ≡ b → k a (λ _. r a) ≡ k b (λ _. r b)
helper a b h W r k = go a
  where
    go : (n : ℕ) → n ≡ b → k n (λ _. r n) ≡ k b (λ _. r b)
    go zero e = grind
    go (suc n) e = search arith
"#,
    );
}

/// A law is taken at the bound of a number, and its term would be read without end: the try is given up, and the search goes on.
#[test]
fn a_try_that_is_read_without_end_is_given_up() {
    let said = report(
        "read-without-end",
        "mod _ (A : Type 0) (join : A → A → A) (unit : A) (size : A → ℕ) where
  abbrev times : A → ℕ → A
  times a zero = unit
  times a (suc n) = join a (times a n)

  record Closed : Type 1 where
    Has : A → Type 0
    down : (b : A) (l e : ℕ) → l ≤ e → Has (times b e) → Has (times b l)

  mod _ (inj : (a b : A) → size a ≡ size b → a ≡ b) (c : Closed) (a : A) (n : ℕ) where
    half : n < 4294967296 → c.Has (times a n) → c.Has (times a (n / 2))
    half e h = grind

    more : n < 4294967296 → c.Has (times a n) → c.Has (times a (n + 1))
    more e h = grind
",
    );
    assert_eq!(said["half"].0, "admitted", "{}", said["half"].2);
    assert_eq!(said["more"].0, "rejected");
}

/// A no in a run that has turned to reading a recursive call's blank does not stand, so the last tries wait for the reading that follows.
#[test]
fn the_last_tries_wait_in_a_run_that_has_turned() {
    passes(
        "turned-value",
        r#"from Prim.Native.Nat use ℕ, zero, suc, ◌≤◌
from std.Path use ◌≡◌
from std.List use List, [], ◌∷◌
abbrev All : (ℕ → Type 0) → List ℕ → Type 0
All P [] = Unit {0}
All P (a ∷ l) = P a × All P l
data V : ℕ → Type 0 where
  v : (k : ℕ) → V k

data W (A : Type 0) : A → Type 0 where
  w : (a : A) → W A a

mod _ (b : ℕ) (l : List ℕ) (e : 0 ≡ b) (h0 : All (λ x. x ≤ 0) l)
    (pick : (t : All (λ x. x ≤ b) l) → (W (All (λ x. x ≤ b) l) t → ℕ) → ℕ) where
  f : (k : ℕ) → V k → (h : All (λ x. x ≤ b) l) → W (All (λ x. x ≤ b) l) h → ℕ → ℕ
  f k x h y zero = 0
  f k x h y (suc n) =
      let p = f k x h y n in
      let q = f _ (v (suc k)) h y n in
      let r = f k x h y n in
      let kk : p ≡ r → All (λ x. x ≤ b) l = λ _. h in
      let h : ℕ = 0 in
      pick grind_qf (λ y'. f k x _ y' n)
"#,
    );
    passes(
        "turned-key",
        r#"from Prim.Native.Nat use ℕ, ◌+◌, zero, suc
from std.Path use ◌≡◌
from std.Bool use Bool, true, false
G : ℕ → Type 0
G n = ℕ
lem : (c : Bool) (n : ℕ) → G (elim c [ true ↦ n + 1 | false ↦ n + 2 ])
unfolding G
lem c n = 0
mod _ (x y : ℕ) (V : ℕ → Type 0) (up : (k : ℕ) → V k → V (suc k)) (R : x ≡ y → ℕ → Type 0)
    (z : (j : x ≡ y) → R j zero) (J : (j : x ≡ y) (n : ℕ) → R j n → Type 0) (e : (j : x ≡ y) (n : ℕ) (q : R j n) → J j n q)
    (fin : (j w : x ≡ y) (n : ℕ) → R w n → R j n → R j (suc n)) (c : Bool) (a : ℕ)
    (k1 : G (elim c [ true ↦ a + 5 + 1 | false ↦ a + 5 + 2 ]) → x ≡ y) where
  a2 : (j : x ≡ y) (k n : ℕ) → V k → R j n
  a2 j k zero v = z j
  a2 j k (suc n) v =
    let q : R j n = a2 j k n v in
    let u : R j n = a2 j _ n (up k v) in
    let k2 : J j n q → x ≡ y = λ _. j in
    let w : x ≡ y = grind only (k2, e j n (a2 j k n v), k1, lem) in fin j w n (a2 _ k n v) u
  a4 : (j : x ≡ y) (k n : ℕ) → V k → R j n
  a4 j k zero v = z j
  a4 j k (suc n) v =
    let q : R j n = a4 j k n v in
    let u : R j n = a4 j _ n (up k v) in
    let k2 : J j n q → x ≡ y = λ _. j in
    let w : x ≡ y = first_of (assumption only k2, grind only (k2, e j n (a4 j k n v), k1, lem)) in fin j w n (a4 _ k n v) u
  a5 : (j : x ≡ y) (k n : ℕ) → V k → R j n
  a5 j k zero v = z j
  a5 j k (suc n) v =
    let q : R j n = a5 j k n v in
    let k2 : J j n q → x ≡ y = λ _. j in
    fin j (grind only (k2, e j n (a5 j k n v), k1, lem)) n (a5 _ k n v) (a5 j _ n (up k v))
  ind : (j : x ≡ y) (k n : ℕ) → V k → R j n
  ind j k zero v = z j
  ind j k (suc n) v =
    let u : R j n = ind j _ n (up k v) in
    let w : x ≡ y = grind only (k1, lem) in let i : R j n = u in fin j j n i u
"#,
    );
    passes(
        "turned-cc",
        r#"from Prim.Native.Nat use ℕ, zero, suc
from std.Option use some
from std.Path use ◌≡◌, refl, sym, ◌∙◌
mod _ {A : Type 0} {x c : A} (p : x ≡ c) (H : x ≡ x → ℕ) (B : Type 0) (a : B) (f : ℕ → ℕ → B)
    (I : (j n : ℕ) → f j n ≡ a → ℕ) (J : (j n : ℕ) → f j n ≡ a → B)
    (V : ℕ → Type 0) (up : (k : ℕ) → V k → V (suc k)) (z0 : (j : ℕ) → f j 0 ≡ a)
    (K : (j n : ℕ) (q : f j n ≡ a) → I j n q ≡ 2 → J j n q ≡ a → f j n ≡ a → f j (suc n) ≡ a)
    (m : (j n : ℕ) (q : f j n ≡ a) → I j n q ≡ H ((λ i. p i) ∙ sym (λ i. p i))) (h : H (p ∙ sym p) ≡ 2) (i : (j n : ℕ) (q : f j n ≡ a) → I j n q ≡ 2)
    (d : (j n : ℕ) (q : f j n ≡ a) → some (J j n q) ≡ some (f (suc j) n)) (e : (j n : ℕ) (q : f j n ≡ a) → J j n q ≡ f j n) where
  abbrev t : (j k n : ℕ) → V k → f j n ≡ a
  t j k zero v = z0 j
  t j k (suc n) v =
    let q : f j n ≡ a = t j k n v in
    let u : f j n ≡ a = t j _ n (up k v) in
    let y : I j n q ≡ 2 = cc only (m j n q, h, i j n (t j k n v)) in
    let w : J j n q ≡ a = cc only (e j n (t j k n v), t _ k n v, d j n q) in
    K j n q y w u
  abbrev written : (j k n : ℕ) → V k → f j n ≡ a
  written j k zero v = z0 j
  written j k (suc n) v =
    let q : f j n ≡ a = written j k n v in
    let u : f j n ≡ a = written j _ n (up k v) in
    let y : I j n q ≡ 2 = cc only (m j n q, h, i j n (written j k n v)) in
    let w : J j n q ≡ a = cc only (e j n (written j k n v), written j k n v, d j n q) in
    K j n q y w u
  same : (j k n : ℕ) (v : V k) → t j k n v ≡ written j k n v
  same j k n v = refl
"#,
    );
}

#[test]
fn a_key_of_65_places_fits_rightly() {
    let [types, holes] = ["Bool → ", "_ "].map(|it| it.repeat(65));
    let names = String::from_iter((0..62).map(|k| format!("y{k} ")));
    let same = "false ".repeat(62);
    let said = report(
        "wide-binding",
        &format!(
            "wide : {types}ℕ
wide {holes}= 1

law : (x {names}: Bool) → wide x (not x) {names}(not x) ≡ 1
unfolding wide
law x {names}= refl

both : wide false true {same}true ≤ wide false false {same}false + 1
both = grind (arith, law) steps 5000
"
        ),
    );
    assert_eq!(said["both"].0, "admitted", "{}", said["both"].2);
}

/// A line that serves by a last course is found, at the call that was refused and beside it; past a dear refusal the runs are short: one that meets its limit counts as not made, and one that gets past the refusal is told.
#[test]
fn trial_runs_spare_the_other_calls_and_grow_short() {
    let text = "abbrev spin : ℕ → ℕ → ℕ
spin zero a = a
spin (suc n) a = spin n a

inner : ℕ → ℕ
inner n = n

outer : ℕ → ℕ
outer n = inner n

mod _ (G P : ℕ → Type 0) (lem : (c : Bool) (n : ℕ) → G (elim c [ true ↦ n + 1 | false ↦ n + 2 ]))
    (c : Bool) (a : ℕ) (k : G (elim c [ true ↦ a + 5 + 1 | false ↦ a + 5 + 2 ]) → P a) where
  beside : P a × (sealed a ≡ a)
  beside = (grind, refl)

  itself : P (sealed a)
  itself = grind

soon : (n : ℕ) → (spin 1000 n ≡ n) × (outer n ≡ n)
soon n = (refl, grind)

dear : (n : ℕ) → (spin 1200000 n ≡ n) × (outer n ≡ n)
dear n = (refl, grind)
";
    let many: String = (40_000..40_024)
        .map(|k| format!("(spin {k} n ≡ n) × "))
        .collect();
    let past = format!(
        "\npast : (n : ℕ) → {many}(outer n ≡ n) × (n ≡ n + 1)\npast n = ({}grind, grind)\n",
        "cc, ".repeat(24)
    );
    let out = run("trials", &[("Lib.antt", &format!("{HEAD}{text}{past}"))]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let help = |name: &str| {
        let mut all = doc["declarations"].as_array().expect("declarations").iter();
        let it = &all.find(|d| d["name"] == name).expect("it")["unfolding_help"];
        (it["outcome"].to_string(), it["line"].to_string())
    };
    let is = |outcome: &str, line: &str| (format!("{outcome:?}"), format!("{line:?}"));
    assert_eq!(help("beside"), is("admitted", "unfolding sealed"));
    assert_eq!(help("itself"), is("admitted", "unfolding sealed"));
    assert_eq!(help("soon"), is("admitted", "unfolding outer inner"));
    assert_eq!(help("dear"), is("still-refused", "unfolding outer"));
    assert_eq!(help("past"), is("still-refused", "unfolding outer inner"));
}

/// Functions are compared in each case anew, till a written list and a computed one are opened to their ends.
#[test]
fn values_far_down_are_opened_once_comparisons_are_dear() {
    let said = report(
        "far-values",
        &format!(
            "abbrev sevens : ℕ → List ℕ
sevens zero = []
sevens (suc n) = 7 ∷ sevens n

abbrev under : ℕ → ℕ → Bool
under a b = elim (compare (suc a) b) [ Ordering.lt ↦ true | Ordering.eq ↦ true | Ordering.gt ↦ false ]

abbrev Either : ℕ ⊎ ℕ → (ℕ → Type 0) → (ℕ → Type 0) → Type 0
Either (inl v) P Q = P v
Either (inr e) P Q = Q e

abbrev Given : ℕ ⊎ ℕ → (ℕ → Type 0) → Type 0
Given r P = Either r P (λ _. Unit {{0}})

abbrev Pad : (ℕ → ℕ → ℕ) → ℕ → ℕ → Type 0
Pad g z zero = z ≡ z
Pad g z (suc n) = (g z n ≡ g n z) × Pad g z n

abbrev Off : Bool → ℕ → ℕ → Type 0
Off b n m = (b ≡ true × n < 4 × 9 ≤ m) ⊎ ((b ≡ true × 4 ≤ n) ⊎ (b ≡ false))

abbrev skip : Bool → ℕ → ℕ → ℕ → ℕ
skip b n m x = pick (b && under n 4 && under m 9) 0 x

t : (f : ℕ → List ℕ → ℕ) (g : ℕ → ℕ → ℕ) (x y z m i j k : ℕ) (a b c : Bool) (r : ℕ ⊎ ℕ)
  → Off a i m → Off b j m → Off c k m → Pad g z 300 → x ≡ y → Given r (λ v. v ≡ f y ({}[]))
  → Given r (λ v. v ≡ skip a i m (skip b j m (skip c k m (f x (sevens 16)))))
t f g x y z m i j k a b c r ha hb hc pad e h = first_of (grind, assumption)

idle : (h : List ℕ → ℕ) (g : (ℕ → ℕ) → Bool) (p : ℕ → Type 0) (a b : ℕ) → p (h (sevens 20000)) → p (h (sevens 20001))
  → a ≡ b → g (λ x. x + a) ≡ true → g (λ x. b + x) ≡ false → ⊥
idle h g p a b u v e q r = first_of (grind arith, assumption)

abbrev ends : Bool → List Bool
ends b = {}b ∷ []

mod _ (A : Type 0) (G : List Bool → A) (D F K : (ℕ → ℕ) → A) (g : ℕ → ℕ) (m : ℕ → ℕ → ℕ) (P : A → Type 0) (c d e : A) where
  a-variable : (a : Bool) → G (ends a) ≡ c → P (G (ends true)) → F (λ n. g n + 1) ≡ c → F (λ n. 1 + g n) ≡ d
    → K (λ n. g n + 2) ≡ d → K (λ n. 2 + g n) ≡ e → ((x y : ℕ) → m x y ≡ m y x) → ((x y z : ℕ) → m (m x y) z ≡ m x (m y z))
    → D (λ n. m (m n 1) (m 2 n)) ≡ c → P (D (λ n. m (m n 2) (m 3 n))) → D (λ n. m (m n 3) (m 4 n)) ≡ e → c ≡ e
  a-variable a p0 p1 p2 p3 p4 p5 comm assoc p8 p9 p10 = grind
",
            "7 ∷ ".repeat(16),
            "true ∷ ".repeat(11)
        ),
    );
    for name in ["t", "idle", "a-variable"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn a_value_at_two_types_is_led_by_its_parts() {
    let said = report(
        "two-types",
        "data Res (A : Type 0) : Type 0 where
  good : A → Res A
  bad : ℕ → Res A

data Is (A : Type 0) : A → Type 0 where
  is : (a : A) → Is A a

record Tagged (r : Res Pt) : Type 0 where
  tag : ℕ

abbrev Fails : Res Pt → Res ℕ → Type 0
Fails a (good _) = ℕ
Fails a (bad e) = a ≡ bad e

abbrev Stops : Res Pt → Res ℕ → Type 0
Stops a (good _) = Bool
Stops a (bad e) = a ≡ bad e

mod _ (r : Res ℕ) (e f : ℕ) (p : r ≡ bad e) (q : r ≡ bad f) (F : Type 0 → ℕ) (a : Res Pt) where
  at_an_end : F (a ≡ bad e) ≡ F (a ≡ bad f)
  at_an_end = grind

  ground : F (a ≡ bad e) ≡ F (a ≡ bad f)
  ground = grind_qf

  index : Is (Res Pt) (bad e) → Is (Res Pt) (bad f)
  index h = grind

  parameter : F (Tagged (bad e)) ≡ F (Tagged (bad f))
  parameter = grind

  field : (g : Res (Res Pt) → ℕ) → g (good (bad e)) ≡ g (good (bad f))
  field g = grind

  followed : (g : Res (Res Pt) → ℕ) → g (good (bad e)) ≡ g (good (bad f))
  followed g = first_of (grind, omega)

  not_so : (g : Res (Res Pt) → ℕ) → g (good (bad e)) ≡ g (good a)
  not_so g = grind

mod _ (e f : ℕ) where
  computed : (a : Res Pt) (r s : Res ℕ) → r ≡ s → r ≡ bad e → s ≡ bad f → Fails a r → Stops a s
  computed a r s o p q h = grind

  beside : (r : Res ℕ) (g : Res Pt × ℕ → ℕ) → r ≡ bad e → r ≡ bad f → g (bad e, 0) ≡ g (bad f, 0)
  beside r g p q = grind

abbrev on_a_number : (ℕ → ℕ) → ℕ → Bool → ℕ
on_a_number k x true = 0
on_a_number k x false = k x

abbrev on_a_bit : (Bool → ℕ) → Bool → Bool → ℕ
on_a_bit k x true = 0
on_a_bit k x false = k x

abbrev Held : ℕ → Type 0
Held zero = Bool
Held (suc _) = ℕ

abbrev Pair : Type 0
Pair = (n : ℕ) × Held n

-- the first proof takes one call for the other; the second goes through `r`, which has the type of the place
stays : (k : ℕ → ℕ) (j : Bool → ℕ) (a b u : ℕ) (x y z : Bool) (r : Pair) (g : Pair → ℕ) → on_a_number k u z ≡ u → x ≡ y
    → r ≡ (suc a, u) → r ≡ (suc b, u) → (on_a_bit j z x ≡ on_a_bit j z y) × (g (suc a, u) ≡ g (suc b, u))
stays = grind

stays_inside : (k : ℕ → ℕ) (j : Bool → ℕ) (a b u : ℕ) (x y z : Bool) (r : Pair) (g : Res Pair → ℕ) → on_a_number k u z ≡ u → x ≡ y
    → r ≡ (suc a, u) → r ≡ (suc b, u) → (on_a_bit j z x ≡ on_a_bit j z y) × (g (good (suc a, u)) ≡ g (good (suc b, u)))
stays_inside = grind
",
    );
    for name in "at_an_end ground index parameter field followed computed beside stays stays_inside"
        .split(' ')
    {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    assert_eq!(said["not_so"].1, "grind-goal-fails");
}

#[test]
fn a_step_that_changes_type_keeps_the_near_proof() {
    let of = |f: &str, n: u32| String::from_iter((0..n).map(|j| format!(" ({f} {j})")));
    let (few, a, b) = ("ℕ → ".repeat(8), of("a", 8), of("b", 8));
    let (many, c, d) = ("ℕ → ".repeat(20), of("a", 20), of("b", 20));
    let given = "(k a b g : ℕ → ℕ) (j : Bool → ℕ) (u n m p q : ℕ) (x y z : Bool) (F : ℕ → Type 0) (f : (n : ℕ) → F n)";
    let said = report(
        "dropped-pass",
        &format!(
            "abbrev on_a_number : (ℕ → ℕ) → ℕ → Bool → ℕ
on_a_number k x true = 0
on_a_number k x false = k x

abbrev on_a_bit : (Bool → ℕ) → Bool → Bool → ℕ
on_a_bit k x true = 0
on_a_bit k x false = k x

abbrev idle : ℕ → ℕ → ℕ
idle k zero = k
idle k (suc n) = idle k n

abbrev Dear : ℕ → Type 0
Dear zero = ℕ
Dear (suc j) = (before : Dear j) × (a : ℕ) × (a ≡ idle j 1000000)

data Few (A : Type 0) : Type 0 where
  one : {few}Few A
  two : {few}Few A

data Many (A : Type 0) : Type 0 where
  this : {many}Many A
  that : {many}Many A

beside : {given} (r : Few ℕ) (Q : (n : ℕ) → F n → Option (Few Bool) → ℕ)
  → on_a_number k u z ≡ u → x ≡ y → r ≡ one{a} → r ≡ one{b} → Dear 30 × ((n ≡ m) ⊎ (m ≡ n))
  → (on_a_bit j z x ≡ on_a_bit j z y) × (Q n (f n) (some (one{a})) ≡ Q m (f m) (some (one{b})))
beside = grind

inside : {given} (r : Many ℕ) (h : Option (Many Bool) → ℕ) (Q : (n : ℕ) → F n → ℕ → ℕ)
  → on_a_number k u z ≡ u → x ≡ y → r ≡ this{c} → r ≡ this{d} → g p ≡ h (some (this{c})) → g q ≡ h (some (this{d}))
  → p ≡ q → Dear 30 × ((n ≡ m) ⊎ (m ≡ n)) → (on_a_bit j z x ≡ on_a_bit j z y) × (Q n (f n) (g p) ≡ Q m (f m) (g q))
inside = grind
"
        ),
    );
    for name in ["beside", "inside"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn at_a_sum_with_a_side_of_data_it_says_to_write_the_side() {
    let said = report(
        "sides",
        "data Err : Type 0 where
  oops : Err

whole : (a b : ℕ) → a ≤ b → (a ≤ b) ⊎ Err
whole a b h = grind

written : (a b : ℕ) → a ≤ b → (a ≤ b) ⊎ Err
written a b h = inl grind

a_part : (a b : ℕ) → a ≤ b → (a ≤ a) × (ℕ ⊎ (a ≤ b))
a_part a b h = grind

all_data : (a : ℕ) → ℕ ⊎ Err
all_data a = grind

all_statements : (a b : ℕ) (Q : Type 0) → (a ≤ b) ⊎ Q
all_statements a b Q = grind
",
    );
    assert_eq!(said["written"].0, "admitted");
    for name in ["whole", "a_part", "all_data", "all_statements"] {
        let told = said[name].2.contains("the side that you mean");
        assert_eq!(told, !name.starts_with("all"), "{name}: {}", said[name].2);
        assert_eq!(said[name].0, "rejected");
    }
}

/// The look for the advice on sums stops no row, and the no that is told has it also in a list.
#[test]
fn the_look_at_the_sides_of_a_sum_has_a_share() {
    let said = report(
        "sides-share",
        "abbrev Long : ℕ → Type 0
Long zero = ℕ
Long (suc n) = Long n

data Dear : Type 0 where
  cheaply : ℕ → Dear
  dearly : Long 60000000 → Dear

data Err : Type 0 where
  oops : Err

unmade : (n : ℕ) → (Dear → n ≤ 3) → n ≤ 3 → n ≤ 3
unmade n k h = first_of (assumption only h, omega only (k grind))

passed : (n : ℕ) → (Dear → n ≤ 3) → n ≤ 3 → n ≤ 3
passed n k h = first_of (omega only (k grind), assumption only h)

alone : (n : ℕ) → Dear
alone n = grind

listed : (n : ℕ) → ((n ≤ 4) ⊎ Err → n ≤ 3) → n ≤ 4 → n ≤ 3
listed n k h = first_of (omega only (k grind), cc)
",
    );
    assert_eq!(said["unmade"].0, "admitted");
    assert_eq!(said["passed"].0, "admitted");
    assert!(
        !said["alone"].2.contains("broke off"),
        "{}",
        said["alone"].2
    );
    let told = &said["listed"].2;
    assert!(told.contains("the side that you mean"), "{told}");
}

/// The two ways on that the primers give pass, and the refusal names the first beside a term that was not looked into.
#[test]
fn a_listed_instance_serves_where_no_term_fits_a_key() {
    let said = report(
        "listed-instance",
        "shut : ℕ → ℕ
shut n = n

mod _ {A B : Type 0} (f : A → B) (g : B → A) (k : ℕ) (e : shut k ≡ 3) where
  no_term_fits : ((x : B) → f (g x) ≡ x) → (b : B) → ¬ ((x : A) → ¬ (f x ≡ b))
  no_term_fits = grind

  listed : ((x : B) → f (g x) ≡ x) → (b : B) → ¬ ((x : A) → ¬ (f x ≡ b))
  listed h b = grind (h b)

  no_such_hypothesis : k ≡ 3
  no_such_hypothesis = grind only e

mod _ where
  from native.Int use ℤ, linear, of_nat, of_parts, 𝟘, 𝟙, ◌+◌ as ◌+ᶻ◌, ◌≤◌ as ◌≤ᶻ◌

  an_equation : (x : ℤ) → x +ᶻ of_nat 1 ≡ of_nat 3 → x ≡ of_nat 2
  an_equation x h = grind (linear, of_parts x (of_nat 2))

  in_a_sum : (x : ℤ) → 𝟘 ≤ᶻ x → x ≤ᶻ 𝟙 → (x ≡ 𝟘) ⊎ (x ≡ 𝟙)
  in_a_sum x h k = grind (linear, of_parts x 𝟘, of_parts x 𝟙)
",
    );
    for name in ["listed", "an_equation", "in_a_sum"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
    for (name, both) in [("no_term_fits", true), ("no_such_hypothesis", false)] {
        let words = &said[name].2;
        assert!(words.contains("list a lemma about the terms"), "{words}");
        assert_eq!(words.contains("or the instance that you"), both, "{words}");
    }
}

#[test]
fn a_note_tells_that_the_term_is_of_its_course_as_grind_qf() {
    let (value, alone) = ("(n : ℕ) × (n ≡ a) × ", "(a ≤ a) × ");
    for (told, goal, call) in [
        (1, format!("{value}((b ≤ n) ⊎ Err)"), "grind"),
        (1, format!("{value}((b ≤ n) ⊎ Err)"), "first_of (grind, cc)"),
        (1, format!("{value}((b ≤ n) ⊎ Err)"), "first_of (cc, grind)"),
        (0, format!("{value}((b ≤ n) ⊎ Err)"), "grind_qf"),
        (0, format!("{value}(n ≤ a)"), "grind"),
        (0, format!("{alone}(b ≤ b)"), "grind"),
    ] {
        let text = format!(
            "{HEAD}data Err : Type 0 where\n  oops : Err\n\nt : (a b : ℕ) → {goal}\nt a b = {call}\n"
        );
        let out = run("as-grind-qf", &[("Lib.antt", &text)]);
        let report = String::from_utf8_lossy(&out.stdout);
        assert!(
            report.contains(r#""verdict": "accepted""#),
            "{goal}, {call}"
        );
        let notes = report.matches("ran again as `grind_qf`").count();
        assert_eq!(notes, told, "{goal}, {call}");
    }
}

#[test]
fn a_fact_of_another_search_stops_nothing() {
    let text = "from Prim.Native.Nat use ℕ, ◌+◌, ◌≤◌

data Opt (A : Type 0) : Type 0 where
  none : Opt A
  some : A → Opt A

abbrev first : ℕ → ℕ → ℕ
first a _ = a

mod _ (f h h2 : ℕ → ℕ) (P P2 P3 Q R S U W : ℕ → Type 0) (V V2 : Type 0) (a : ℕ) (r : R a)
    (pair : (x y : ℕ) → P y → R x → x + 1 ≤ h2 y → (w : ℕ) × W w × Q (f (first x w)))
    (plain : (x : ℕ) → U x → Q (f x))
    (to-s : (x : ℕ) → Q x → S x) (to-v2 : (x : ℕ) → S x → V2)
    (p2 : (y : ℕ) → P y → P2 y) (p3 : (y : ℕ) → P2 y → P3 y) (to-v : (y : ℕ) → P3 y → V) where
  beside : ((y : ℕ) → Path ℕ (h y) (h2 y) → a + 2 ≤ h y → P y → V) × ((y : ℕ) → U a → V2)
  beside = grind

mod _ (X : Type 0) (h : X → ℕ → ℕ) (f : ℕ → ℕ) (H Q R S U W : ℕ → Type 0) (V : Type 0)
    (a : ℕ) (b q : X) (j : ℕ → X) (r : R a) (hb : H (h b 3))
    (eq : (x : X) → h x 7 ≤ h x 7 + 1 → Path X q (j a))
    (pair : (x : ℕ) → R x → Path (Opt X) (some q) (some (j x)) → (w : ℕ) × W (f (first x w)))
    (to-u : (y : ℕ) → a ≤ y → U a) (plain : (x : ℕ) → U x → Q (f x))
    (to-s : (x : ℕ) → Q x → S x) (to-v : (x : ℕ) → S x → V) where
  given-up : V
  given-up = grind

mod _ (f : ℕ → ℕ) (P P2 P3 Q R S U W : ℕ → Type 0) (V V2 : Type 0) (a : ℕ) (r : R a)
    (pair : (x y : ℕ) → P y → R x → (w : ℕ) × W w × Q (f (first x w)))
    (plain : (x : ℕ) → U x → Q (f x))
    (to-s : (x : ℕ) → Q x → S x) (to-v2 : (x : ℕ) → S x → V2)
    (p2 : (y : ℕ) → P y → P2 y) (p3 : (y : ℕ) → P2 y → P3 y) (to-v : (y : ℕ) → P3 y → V) where
  above : ((y : ℕ) → P y → V) × (U a → V2)
  above = grind
";
    let out = run("foreign", &[("Lib.antt", text)]);
    let report = String::from_utf8_lossy(&out.stdout);
    assert!(
        report.contains("given-up") && !report.contains("internal error"),
        "{report}"
    );
}

/// The kernel's steps on equations of wide records grow little faster than the fields.
#[test]
fn wide_records_cost_the_kernel_little_at_any_width() {
    let text = |fields: usize| {
        format!(
            "record Wide (A : Type 0) : Type 0 where
{}
record Out (A : Type 0) : Type 0 where
  w : Wide A
  said : ℕ

abbrev out : {{A : Type 0}} → Wide A → ℕ → Out A
out w n = record {{ w = w; said = n }}

mod _ {{A : Type 0}} (t : A → Bool) (put : (ℕ → A) → ℕ → ℕ → A) where
  abbrev lower : Wide A → ℕ → Out A
  lower w r = either (t (w.f0 r) && t (w.f1 r)) (out w 0) (let h : Wide A = record w {{ f2 = put w.f2 r }} in either (t (w.f3 r) && t (w.f2 r)) (out h 1) (out h 0))

  abbrev tell : Wide A → ℕ → Out A
  tell w m = either (t (w.f4 m)) (lower (record w {{ f4 = put w.f4 m }}) m) (out w 0)

  moved : (w : Wide A) (m : ℕ) (u : ℕ → A) → (tell (record w {{ f9 = u }}) m).w ≡ record (tell w m).w {{ f9 = u }}
  moved w m u = grind_qf arith

  under_binders : (w : Wide A) (m : ℕ) (u : ℕ → A) → (tell (record w {{ f9 = u }}) m).said ≡ (tell w m).said
  under_binders = grind arith

  abbrev one : Wide A → ℕ → Wide A
  one w m = either (t (w.f4 m)) (record w {{ f4 = put w.f4 m }}) w

  an_argument : (w : Wide A) (m : ℕ) (u : ℕ → A) → one (record w {{ f9 = u }}) m ≡ record (one w m) {{ f9 = u }}
  an_argument w m u = grind_qf arith
",
            String::from_iter((0..fields).map(|j| format!("  f{j} : ℕ → A\n")))
        )
    };
    let [few, many] = [48, 192].map(|fields| kernel_steps("wider-records", &text(fields)));
    for name in ["moved", "under_binders", "an_argument"] {
        let (few, many) = (few[name], many[name]);
        assert!(many < 8 * few, "{name}: {few} and {many}");
    }
}

/// A wide record that is written at several places, and at several types, stays cheap for the kernel.
#[test]
fn a_shared_record_has_the_type_of_its_places() {
    let each = |f: &dyn Fn(usize) -> String| String::from_iter((0..64).map(f));
    let fields = each(&|j| format!("  f{j} : ℕ\n"));
    let wide = format!("record {{ {}}}", each(&|j| format!("f{j} = x + {j}; ")));
    let calls = format!("{}m{}", "g (".repeat(40), ")".repeat(40));
    let text = format!(
        "record At (n : ℕ) : Type 0 where
{fields}
record Twin : Type 0 where
{fields}
abbrev by_color : Color → (n : ℕ) → At n → ℕ
by_color red _ r = r.f0
by_color green _ r = r.f1
by_color blue _ r = r.f2

abbrev twin : Color → Twin → ℕ
twin red r = r.f0
twin green r = r.f1
twin blue r = r.f2

shut : (n : ℕ) → At n → ℕ
shut _ r = r.f0

moves : (c : Color) (m n x : ℕ) → m ≡ n → x + shut m ({wide}) ≤ by_color c m ({wide}) + shut n ({wide})
moves c m n x e = search arith

two_types : (c d e : Color) (x : ℕ) → x ≤ by_color c 0 ({wide}) + twin d ({wide}) + by_color e 1 ({wide})
two_types c d e x = search arith

abbrev towers : Color → (a : (ℕ → ℕ) → ℕ → ℕ) → (g : ℕ → ℕ) → At (a (a (a (a (a g)))) 0) → ℕ
towers red _ _ r = r.f0
towers green _ _ r = r.f1
towers blue _ _ r = r.f2

not_computed : (c : Color) (x : ℕ) → x ≤ towers c (λ g m. {calls}) (λ m. m) ({wide})
not_computed c x = search arith
"
    );
    let steps = kernel_steps("places", &text);
    for name in ["moves", "two_types", "not_computed"] {
        assert!(steps.get(name).is_some_and(|it| *it < 50_000), "{name}");
    }
}

/// Two walks through `p` and `q`: from equal numbers, each step's arguments are equal by the sums, and by the step before.
/// `read` is the first walk's call, `by` the relation in one step of the second.
fn two_walks(read: &str, by: &str) -> String {
    let each = |it: &dyn Fn(u32) -> String| Vec::from_iter((0..40).map(it)).join(" ");
    let step = |k: u32| {
        let f = ["p", "q"][(k * k / 3 % 2) as usize];
        let (next, c, d) = (k + 1, 1 + k * 7 % 5, 1 + k * 3 % 4);
        let (by, e) = (if next == 20 { by } else { "≡" }, c + d);
        let read = read.replace('f', f).replace('a', &format!("a{k}"));
        format!("(g{k} : a{next} ≡ {read} + {c}) (h{k} : b{next} + {d} {by} {e} + {f} b{k})")
    };
    let (all, steps) = (each(&|k| format!("a{k} b{k}")), each(&|k| step(39 - k)));
    format!("mod _ (p q : ℕ → ℕ) (t : Bool) ({all} a40 b40 : ℕ) {steps} where")
}

#[test]
fn arguments_that_the_equations_make_equal_are_joined() {
    let equal = "a0 ≡ b0 → a40 ≡ b40";
    let value = "a0 ≡ b0 → (n : ℕ) × (n ≡ a40) × (n ≡ b40)";
    let tested = "a0 + 1 ≡ pick t (b0 + 1) (1 + b0) → a40 ≡ b40";
    let second = "((x : ℕ) → x ≤ 1 → p 90 ≡ 5 → p 91 ≡ 5 → p (90 + x) ≡ 5) × (a0 ≡ b0 → a40 ≡ b40)";
    let calls = [
        ("admitted", "f a", "≡", equal, "grind"),
        ("admitted", "f a", "≡", equal, "grind_qf"),
        ("admitted", "f a", "≡", equal, "first_of (omega, grind)"),
        ("admitted", "set f (a + 2) 9 a", "≡", equal, "grind"),
        ("admitted", "f a", "≡", tested, "grind"),
        ("admitted", "f a", "≡", second, "grind"),
        ("admitted", "f a", "≡", equal, "grind steps 3000000"),
        ("rejected", "f a", "≤", equal, "grind"),
        ("admitted", "f a", "≡", value, "grind"),
    ];
    let mut text = "abbrev same : Ordering → Bool
same Ordering.eq = true
same _ = false

abbrev set : (ℕ → ℕ) → ℕ → ℕ → ℕ → ℕ
set m i v j = pick (same (compare i j)) v (m j)
"
    .to_string();
    for (j, (_, read, by, goal, call)) in calls.iter().enumerate() {
        let walks = two_walks(read, by);
        text += &format!("\n{walks}\n  t{j} : {goal}\n  t{j} = {call}\n");
    }
    let said = report("forced", &text);
    for (j, (status, _, by, ..)) in calls.iter().enumerate() {
        let (is, code, words) = &said[&format!("t{j}")];
        assert_eq!(is, status, "t{j}: {words}");
        let no = ["grind-count-met", "grind-goal-fails"][usize::from(*by == "≤")];
        assert!(is == "admitted" || code == no, "t{j}: {words}");
        assert!(!words.contains("last tries"), "t{j}: {words}");
    }
}

/// A term that is ill typed at the chosen values gives no internal error.
#[test]
fn the_check_of_values_types_what_it_computes() {
    let text = "from Prim.Native.Nat use ℕ, suc, ◌≤◌, ◌+◌, compare, Ordering
from Prim.Native.Nat.Arith use arith
from std.Path use ◌≡◌
from std.Bool use Bool, true, false
from std.List use List, [], ◌∷◌, ◌++◌

abbrev len : List ℕ → ℕ
len [] = 0
len (_ ∷ l) = suc (len l)

abbrev F : Ordering → Type 0
F Ordering.lt = List ℕ
F _ = List ℕ × ℕ

abbrev G : (o : Ordering) → F o → List ℕ → List ℕ
G Ordering.lt c k = c ++ k
G Ordering.eq c k = c.0 ++ k
G Ordering.gt c k = c.0 ++ k

abbrev R : Bool → Type 0
R true = ℕ
R false = List ℕ × ℕ

abbrev J : (b : Bool) → R b → List ℕ
J true n = []
J false c = c.0 ++ c.0

two-values : (y l : List ℕ) (n : ℕ) (w : List ℕ) (h : len w ≤ 9) (x : F (compare n 1))
  → n ≡ len l → y ≡ G (compare n 1) x l → w ≡ G (compare n 1) x y → y ≡ w
two-values = grind

behind-a-function : (f : List ℕ → List ℕ) (y l : List ℕ) (n : ℕ) (w : List ℕ) (h : len w ≤ 9) (x : F (compare n 1))
  → n ≡ len l → y ≡ G (compare n 1) x l → w ≡ f y ++ G (compare n 1) x y → y ≡ w
behind-a-function = grind

marked : (y z : List ℕ) (b : Bool) (q : (c : Bool) → ℕ → R c) (x : R b) → q b ≡ (λ _. x)
  → (b ≡ true → q true 0 ≤ 3 → q true 0 ≤ 4) × (b ≡ false → y ≡ J b x → y ≡ z)
marked = grind

at-a-pretype : (y : List ℕ) (f : 𝕀 → List ℕ) (z : List ℕ) → y ≡ f 0 ++ z → 1 ≤ len z → y ≡ []
at-a-pretype = grind

under-suc : (y l : List ℕ) (n k : ℕ) (w : List ℕ) (h : len w ≤ 9) (x : F (compare n 1))
  → n ≡ len l → y ≡ G (compare n 1) x l → k ≡ suc (len (G (compare n 1) x y)) → w ≡ y ++ y → y ≡ w
under-suc = grind

in-a-pair : (y l : List ℕ) (n : ℕ) (k : ℕ × ℕ) (w : List ℕ) (h : len w ≤ 9) (x : F (compare n 1))
  → n ≡ len l → y ≡ G (compare n 1) x l → k ≡ (suc (len (G (compare n 1) x y)), 3) → w ≡ y ++ y → y ≡ w
in-a-pair = grind_qf

a-row : (y : List ℕ) (n : ℕ) (l : List ℕ) (m k : ℕ) (h : k ≤ 9) (x : F (compare (n + m) 2))
  → y ≡ G (compare (n + m) 2) x l → k ≡ suc (len (G (compare (n + m) 2) x y))
  → n ≡ len l → m ≡ len l + n → m ≡ len l → l ++ l ≡ l
a-row = first_of (grind_qf arith, grind arith)
";
    let out = run("typed-values", &[("Lib.antt", text)]);
    let report = String::from_utf8_lossy(&out.stdout);
    assert!(!report.contains("internal error"), "{report}");
    for (code, times) in [
        ("grind-goal-fails", 6),
        // (no other error)
        ("", 6),
    ] {
        let said = format!("\"code\": \"{code}");
        assert_eq!(report.matches(&said).count(), times, "{report}");
    }
}

/// What one part of a goal has noted serves another: no variable of the first part is left in it, and it stands at the type of its place.
/// The last three calls fill values, which `refl` holds.
#[test]
fn what_is_shared_between_places_fits_each() {
    let text = "abbrev K : {A : Type 0} → A → Type 0 → Type 0
K x B = B

dropped : (a b : ℕ) (P : Type 0) → ((x : ℕ) → K x (a ≡ b) → a ≤ b + 1) × ((a ≡ b → P) → ((a ≡ b → ⊥) → P) → P)
dropped = grind

abbrev T : Bool → (ℕ → Type 0) → Type 0
T true P = (n : ℕ) → IsProp (P n)
T false P = ℕ

moved : (P : ℕ → Type 0) (Q : Type 0) (b : Bool) → b ≡ true → T b P → ∥ Q ∥₁ → (Q → P 0) → P 0
moved P Q b e t q f = grind

named : (P : ℕ → Type 0) (Q : (n : ℕ) → P n → ℕ → Type 0) (l : (n : ℕ) (h : n ≤ 5) → K h (P n)) (a : ℕ) → a ≤ 4
  → (p : P a) × ((y : ℕ) → Q a p y → (Q a p y × (y ≤ 1)) ⊎ (Q a p y × (1 < y)))
named P Q l a h = grind

abbrev Two : ℕ → ℕ → Type 0
Two a b = (a + a ≤ b + b + 1) × (a + a + a ≤ b + b + b + 2)

abbrev X : ℕ → ℕ → Type 0 → Type 0
X a b C = ℕ → Two a b ⊎ C

sides : (a b : ℕ) (B C P Q S : Type 0) → a ≤ b → (P → Q → S) → (Two a b ⊎ B → P) → (X a b C → X a b C → Q) → S
sides a b B C P Q S l h k j = grind

abbrev E : (A B : Type 0) → A → Type 0
E A B x = ◌≡◌ {A = (A × A × A) ⊎ B} (inl (x, x, x)) (inl (x, x, x))

stays : (A B C : Type 0) (x : A) → E A B x × E A B x × E A B x × E A B x × E A C x × E A C x × E A C x × E A C x
stays A B C x = grind

empty : (l : List ℕ) (P : Type 0) → (l ≡ [] → P) → ((l ≡ [] → ⊥) → P) → P
empty l P h k = grind

abbrev bound : (n : ℕ) (u : (m : ℕ) × (m < n)) → ((m : ℕ) × (m ≤ n)) → (k : ℕ) × (k ≤ n + 1)
bound n u = grind

is-bound : (n : ℕ) (u : (m : ℕ) × (m < n)) (r : (m : ℕ) × (m ≤ n)) → (bound n u r).0 ≡ r.0
is-bound n u r = refl

abbrev shut : (n : ℕ) (u : (m : ℕ) × (m < n)) → (k : ℕ) × (k ≤ k + 1)
shut n u = grind

is-shut : (n : ℕ) (u : (m : ℕ) × (m < n)) → (shut n u).0 ≡ u.0
is-shut n u = refl

abbrev first : (n : ℕ) (f : (j : ℕ) → (m : ℕ) × (m ≤ j)) → (k : ℕ) × (k ≤ n)
first n f = grind

is-first : (n : ℕ) (f : (j : ℕ) → (m : ℕ) × (m ≤ j)) → (first n f).0 ≡ 0
is-first n f = refl
";
    for (name, (status, _, words)) in report("shared-places", text) {
        assert_eq!(status, "admitted", "{name}: {words}");
    }
}

#[test]
fn two_pairs_of_one_type_each_give_the_facts_of_their_values() {
    proves(
        "two-pairs",
        "arith",
        &["(a b : Below × ℕ) → a.0.n + b.0.n < a.0.bound + b.0.bound"],
    );
}

#[test]
fn two_ladders_of_tests_are_compared_without_each_combination() {
    let ladder = |n: usize, [a, b]: [&str; 2]| {
        let rung = |rest, i| format!("pick ({a}{i} && {b}{i}) {i} ({rest})");
        (0..n).rev().fold(n.to_string(), rung)
    };
    let goal = |n: usize| {
        let tests = String::from_iter((0..n).map(|i| format!(" p{i} q{i}")));
        let [left, right] = [["p", "q"], ["q", "p"]].map(|it| ladder(n, it));
        format!(
            "t{n} : ({tests} : Bool) → {left} ≡ {right}\nt{n}{tests} = grind_qf steps 1000000\n\n"
        )
    };
    let said = report("two-ladders", &(goal(8) + &goal(12)));
    for name in ["t8", "t12"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

#[test]
fn a_long_value_that_the_proof_only_names_is_not_computed() {
    let text = "
abbrev many : ℕ → ℕ → List ℕ
many k zero = []
many k (suc n) = k ∷ many k n

short : (f : ℕ → List ℕ → ℕ) (x y : ℕ) → x ≡ y → f x (many 0 1000000) ≡ f y (many 0 1000000)
short f x y p = grind_qf

long : (f : ℕ → List ℕ → ℕ) (g : ℕ → ℕ → ℕ) (x y : ℕ) → x ≡ y
  → f x (many (g (g (g 0 1) (g 1 2)) (g (g 2 3) (g 3 4))) 1000000) ≡ f y (many (g (g (g 0 1) (g 1 2)) (g (g 2 3) (g 3 4))) 1000000)
long f g x y p = grind
";
    for (name, (status, _, words)) in report("long-value", text) {
        assert_eq!(status, "admitted", "{name}: {words}");
    }
}

#[test]
fn idle_laws_do_not_feed_the_search_or_change_a_value() {
    let steps = steps_of(
        "elaboration",
        "idle-laws",
        "feeds : (f : ℕ → ℕ) (h : ℕ → Option ℕ) → ((n : ℕ) → h n ≡ some (f n)) → ((n u v : ℕ) → h n ≡ some u → h (suc n) ≡ some v → u ≤ v) → (a b c : ℕ) (p : Bool) → pick p (f a) (f a + 1) ≤ b → h a ≡ some c → c ≤ b
feeds = grind arith

abbrev Laws : (ℕ → Type 0) → ℕ → ℕ → Type 0
Laws P zero y = P y
Laws P (suc n) y = (x : ℕ) → Laws P n x × Laws P n (x + y)

record Twice (P : ℕ → Type 0) (a : ℕ) : Type 0 where
  one : P a
  two : a ≤ 3 → P 0

nested : (P : ℕ → Type 0) (a : ℕ) → Laws P 22 0 → P a → P 0 → Twice P a
nested = grind arith

abbrev Small : Bool → Type 0
Small true = (n : ℕ) × (n ≤ 3)
Small false = Unit {0}

abbrev chosen : (b : Bool) → b ≡ true → (P : Type 0) → P → (P → Small b) → Small b
chosen = grind arith

kept : (P : Type 0) (p : P) (f : P → Small true) → (chosen true refl P p f).0 ≡ 0
kept P p f = refl
",
    );
    for name in ["feeds", "nested", "kept"] {
        assert!(steps.get(name).is_some_and(|&it| it < 10_000), "{name}");
    }
}

#[test]
fn functions_are_compared_at_new_variables_under_three_binders() {
    let text = "
three : (F : (ℕ → ℕ) → ℕ) (f g : ℕ → ℕ → ℕ) → ((x y : ℕ) → f x y ≡ g x y)
  → F (λ x. F (λ y. F (λ z. f y (x + z)))) ≡ F (λ x. F (λ y. F (λ z. g y (x + z))))
three = grind
";
    let said = report("three-binders", text);
    assert_eq!(said["three"].0, "admitted", "{}", said["three"].2);
}

#[test]
fn a_call_that_a_later_instance_shows_empty_fits_a_key() {
    proves(
        "shown-empty",
        "arith",
        &[
            "(k : ℕ → List ℕ) (s u : ℕ → ℕ) (Q R : ℕ → Type 0) (a : ℕ) → Q a → ((n : ℕ) → Q n → R (u n)) → ((n : ℕ) → R n → k (s n) ≡ []) → ((n : ℕ) → k n ≡ [] → ⊥) → ⊥",
            "(r : List ℕ → List ℕ) (u : ℕ → List ℕ) (s : ℕ → ℕ) (Q R : ℕ → Type 0) (a : ℕ) → Q a → ((n : ℕ) → Q n → R (s n)) → ((n : ℕ) → R n → (u n ≡ []) × (r (u n) ≡ [])) → ((l : List ℕ) → r l ≡ [] → ⊥) → ⊥",
        ],
    );
}

#[test]
fn of_two_functions_that_state_the_same_the_first_is_taken() {
    let said = report(
        "first-of-two",
        "abbrev Trans : (ℕ → ℕ → Type 0) → Type 0
Trans R = (a b c : ℕ) → R a b → R b c → R a c

record Pre (R : ℕ → ℕ → Type 0) : Type 0 where
  trans : (a b c : ℕ) → R a b → R b c → R a c

abbrev tr : (R : ℕ → ℕ → Type 0) (p q : Pre R) → Trans R
tr R p q = grind only (p.trans, q.trans)

pin : (R : ℕ → ℕ → Type 0) (p q : Pre R) → tr R p q ≡ p.trans
pin R p q = refl
",
    );
    assert_eq!(said["pin"].0, "admitted", "{}", said["pin"].2);
}

#[test]
fn a_family_over_a_sort_of_a_block_is_judged_without_the_other_sorts_constants() {
    let said = report(
        "family-over-a-block",
        "mutual
  data One : Type 0 where
    first : One
    second : One
  data Other : Type 0 where
    third : Other

abbrev Of : One → Type 0
Of first = ℕ
Of second = ℕ × ℕ

data Held : ℕ → Type 0 where
  held : (it : One) → Of it → Held 0

by_search : (x y : Held 0) → x ≡ y
by_search x y = search arith

by_facts : (x y : Held 0) → x ≡ y
by_facts x y = grind_qf arith
",
    );
    assert!(said["by_search"].1.starts_with("search-"), "{said:?}");
    assert!(said["by_facts"].1.starts_with("grind-"), "{said:?}");
}

/// A term is met at a type that a hypothesis equates with its own.
#[test]
fn the_check_of_values_ends_in_words_beside_a_path_between_data_types() {
    let said = report(
        "two-data-types",
        "data Two : Type 0 where
  two : ℕ → ℕ → Two

sum : (g : (Y : Type 0) → Y → ℕ) (a b : ℕ) (h : (a ≤ b) ⊎ (b ≤ a)) → ((a ≤ b) ⊎ (b ≤ a)) ≡ Two → g ((a ≤ b) ⊎ (b ≤ a)) h ≡ 1
sum g a b h e = grind arith

abbrev lf : List (ℕ → ℕ) → ℕ
lf [] = 0
lf (a ∷ l) = a 0 + lf l

list : (g : (Y : Type 0) → Y → ℕ) (l : List (ℕ → ℕ)) (m : List ℕ) → List (ℕ → ℕ) ≡ List ℕ → lf l ≡ 2 → g (List (ℕ → ℕ)) l ≡ g (List ℕ) m
list g l m e h = grind arith

turned : (g : (Y : Type 0) → Y → ℕ) (l : List (ℕ → ℕ)) (m : List ℕ) → List ℕ ≡ List (ℕ → ℕ) → len m ≡ 2 → g (List ℕ) m ≡ g (List (ℕ → ℕ)) l
turned g l m e h = grind_qf arith

abbrev lx : (X : Type 0) → List (X × ℕ) → ℕ
lx X [] = 0
lx X (a ∷ l) = a.1 + lx X l

open_type : (G : (Y : Type 0) → Y → ℕ) (X : Type 0) (m : List ℕ) (l : List (X × ℕ)) → List (X × ℕ) ≡ List ℕ → lx X l ≡ 2 → G (List ℕ) m ≡ G (List (X × ℕ)) l
open_type G X m l e h = grind arith

data Holds : Type 1 where
  holds : Type 0 → Holds

in_a_field : (G : (Y : Type 0) → Y → ℕ) (X : Type 0) (m : List ℕ) (l : List (X × ℕ)) → holds (List (X × ℕ)) ≡ holds (List ℕ) → lx X l ≡ 2 → G (List ℕ) m ≡ G (List (X × ℕ)) l
in_a_field G X m l e h = grind arith
",
    );
    for name in ["sum", "list", "turned", "open_type", "in_a_field"] {
        assert!(
            said[name].1.starts_with("grind-"),
            "{name}: {:?}",
            said[name]
        );
    }
}

/// Of the text's declarations just these are refused.
fn refuses_just(tag: &str, text: &str, refused: &[&str]) {
    for (name, (status, _, words)) in report(tag, text) {
        let passes = status == "admitted" || status == "axiom";
        assert_eq!(passes, !refused.contains(&&*name), "{name}: {words}");
    }
}

#[test]
fn no_value_is_made_up_from_what_only_the_goal_names() {
    let text = "a_function : (a : ℕ) (g : ℕ → ℕ) → (f : ℕ → ℕ) × (f a ≡ g a)
a_function a g = grind

abbrev a_type : (P Q : Type 0) → Type 0
a_type P Q = grind

an_argument : (f : ℕ → ℕ) (b : ℕ) → (z : ℕ) × (f z ≡ f b)
an_argument f b = grind

a_side : (a b : ℕ) → (z : ℕ) × ((a ≤ z) ⊎ (b ≤ z))
a_side a b = grind

abbrev for_others : (a : ℕ) → (m : ℕ) × (a ≤ m)
for_others a = search arith

not_zero : (z : ℕ) × (z ≡ 0 → ⊥)
not_zero = grind

is_one : not_zero.0 ≡ 1
unfolding not_zero
is_one = refl
";
    let refused = [
        "a_function",
        "a_type",
        "an_argument",
        "a_side",
        "for_others",
    ];
    refuses_just("made-up", text, &refused);
}

#[test]
fn no_instance_is_made_up() {
    let text = "record Class : Type 0 where
  v : ℕ

data Made : Type 0 where
  made : ℕ → Made

data At : ℕ → Type 0 where
  at : (n : ℕ) → ℕ → At n

instance abbrev usual : Class
usual = record { v = 1 }

make : ⦃c : Class⦄ → Made
make ⦃c⦄ = made c.v

beside_a_binder : ℕ → ⦃k : Class⦄ → Made
beside_a_binder = grind make

Shut : ℕ → Type 0
Shut n = ℕ

abbrev at_its_own : ⦃c : Class⦄ → Shut c.v
unfolding Shut
at_its_own ⦃c⦄ = c.v + 10

abbrev at_another : Shut 5
at_another = grind at_its_own

of_one : ⦃c : Class⦄ → At c.v
of_one ⦃c⦄ = at c.v 0

one_of_two : ⦃a : Class⦄ ⦃b : Class⦄ → (n : ℕ) × At n
one_of_two ⦃a⦄ ⦃b⦄ = grind of_one
";
    let refused = ["beside_a_binder", "at_another", "one_of_two"];
    refuses_just("made-up-instances", text, &refused);
}

#[test]
fn a_record_at_hand_goes_before_one_that_is_built() {
    let text = "record Class : Type 0 where
  v : ℕ

Shut : ℕ → Type 0
Shut n = ℕ

abbrev after : (n : ℕ) ⦃c : Class⦄ → Shut n
unfolding Shut
after n ⦃c⦄ = c.v

abbrev in_brackets : Class → Shut 3
in_brackets h = grind_qf (after 3)

takes_it : (h : Class) → in_brackets h ≡ after 3 ⦃c = h⦄
unfolding Shut
takes_it h = refl

as_a_premise : (S : Type 0) → (Class → S) → Class → S
as_a_premise S f h = grind_qf

takes_it_too : (S : Type 0) (f : Class → S) (h : Class) → as_a_premise S f h ≡ f h
unfolding as_a_premise
takes_it_too S f h = refl
";
    refuses_just("record-at-hand", text, &[]);
}

#[test]
fn a_value_turns_neither_on_the_place_nor_on_a_long_computation() {
    let text = "plain : (z : ℕ) × (w : ℕ) × (z ≤ 5) × (w ≤ z)
plain = grind

abbrev shown : (z : ℕ) × (w : ℕ) × (z ≤ 5) × (w ≤ z)
shown = grind

in_both_places : plain.0 ≡ shown.0
unfolding plain
in_both_places = refl

abbrev slow : ℕ → ℕ → ℕ
slow zero x = x
slow (suc n) x = slow n x

abbrev slow_type : ℕ → Type 0 → Type 0
slow_type zero A = A
slow_type (suc n) A = slow_type n A

mod _ (P : ℕ → Type 0) (a : ℕ) (two : P 2) where
  abbrev side : P (slow 200000 1) → P 1 ⊎ P 2
  side one = grind

  abbrev side_qf : P (slow 200000 1) → P 1 ⊎ P 2
  side_qf one = grind_qf

  abbrev side_of_a_type : slow_type 200000 (P 1) → P 1 ⊎ P 2
  side_of_a_type one = grind_qf

  abbrev side_by_an_equation : P a → a ≡ slow 200000 1 → P 1 ⊎ P 2
  side_by_an_equation one e = grind_qf

  abbrev witness : P (slow 200000 1) → (n : ℕ) × P n
  witness one = grind

  sides : (one : P 1) → (side one ≡ inl one) × (side_qf one ≡ inl one) × (side_of_a_type one ≡ inl one)
  sides one = (refl, refl, refl)

  first : (one : P a) (e : a ≡ slow 200000 1) → isLeft (side_by_an_equation one e) ≡ true
  first one e = refl

  nearest : (one : P 1) → (witness one).0 ≡ 1
  nearest one = refl
";
    refuses_just("values-stay", text, &[]);
}

/// The same for both tactics and for `search`'s question.
#[test]
fn a_private_field_stays_shut_for_each_call() {
    let shut = "from Prim.Native.Nat use ℕ, ◌<◌

pub record Box : Type 0 where
  n : ℕ
abbrev pub peek : Box → ℕ
peek b = b.n
abbrev pub box : ℕ → Box
box a = record { n = a }

pub record Low : Type 0 where
  pub v : ℕ
  lt : v < 8
abbrev pub low : (a : ℕ) → a < 8 → Low
low a p = record { v = a; lt = p }
abbrev pub proof : (l : Low) → l.v < 8
proof l = l.lt

pub record Fn : Type 0 where
  f : ℕ → ℕ
abbrev pub run : Fn → ℕ → ℕ
run g x = g.f x
";
    let refused = [
        "(P : ℕ → Type 0) → ((b : Box) → P (peek b)) → (a : ℕ) → P a",
        "(f : ℕ → ℕ) → ((b : Box) → f (peek b) ≤ 3) → (a : ℕ) → f a ≤ 3",
        "(F : (ℕ → ℕ) → ℕ) → ((g : Fn) → F (run g) ≤ 3) → (h : ℕ → ℕ) → F h ≤ 3",
        "(a b : Box) → peek a ≡ peek b → a ≡ b",
        "(g : Box → ℕ) (x : Box) (a : ℕ) → peek x ≡ a → g x ≡ g (box a)",
        "(a : ℕ) → (b : Box) × (peek b ≡ a)",
        "(l : Low) → l.v < 8",
        "(f : ℕ → Low) → (f 0).v < 8",
        "(l m : Low) → l.v ≡ m.v → l ≡ m",
        "(a b : ℕ) (p : a < 8) (q : b < 8) → a ≡ b → low a p ≡ low b q",
        "(a b : ℕ) (p : a < 8) (q : b < 8) (g : Low → ℕ) → a ≡ b → g (low a p) ≡ g (low b q)",
    ];
    let proved = [
        "(a b : Box) → a ≡ b → peek a ≡ peek b",
        "(a b : ℕ) → a ≡ b → box a ≡ box b",
        "(x : Box) (a : ℕ) → x ≡ box a → peek x ≡ a",
        "(l m : Low) (g : (n : ℕ) → n < 8 → ℕ) → l ≡ m → g l.v (proof l) ≡ g m.v (proof m)",
        "(l : Low) (a : ℕ) (p : a < 8) (g : (n : ℕ) → n < 8 → ℕ) → l ≡ low a p → g l.v (proof l) ≡ g a p",
    ];
    let calls = ["grind (arith, le_prop)", "grind_qf arith", "search arith"];
    let each = |name: &str, goals: &[&str]| {
        let all = goals.iter().flat_map(|goal| calls.map(|call| (goal, call)));
        let one = |(k, (goal, call))| format!("{name}{k} : {goal}\n{name}{k} = {call}\n\n");
        String::from_iter(all.enumerate().map(one))
    };
    let text = format!(
        "mod Shut\nfrom scratch.Shut use Box, peek, box, Low, low, proof, Fn, run\nfrom native.Bridge use le_prop\n{HEAD}{}{}",
        each("no", &refused),
        each("yes", &proved)
    );
    let out = run("private-each", &[("Lib.antt", &text), ("Shut.antt", shut)]);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("stdout is JSON");
    let (mut all, mut seen) = (
        doc["declarations"].as_array().expect("declarations").iter(),
        0,
    );
    let wrong = all.find(|d| {
        let name = d["name"].as_str().unwrap_or("");
        let no = name.starts_with("no") && name[2..].parse::<u32>().is_ok();
        seen += usize::from(no);
        (d["status"] == "admitted") == no
    });
    assert_eq!((wrong, seen), (None, refused.len() * calls.len()));
}

/// An argument that the end drops is met as a premise of data is: by an element at hand before a constant.
#[test]
fn grind_qf_meets_a_dropped_argument_by_an_element_at_hand() {
    let said = report(
        "dropped-argument",
        "abbrev c : ℕ → ℕ
c n = 0

data Q : ℕ → Type 0 where
  q : (n k : ℕ) → Q n

abbrev beside : (a b : ℕ) (m : (n : ℕ) → Q (c n)) → Q 0
beside a b m = grind_qf arith

takes_b : (a b : ℕ) (m : (n : ℕ) → Q (c n)) → beside a b m ≡ m b
takes_b a b m = refl

abbrev alone : (m : (n : ℕ) → Q (c n)) → Q 0
alone m = grind_qf arith

takes_0 : (m : (n : ℕ) → Q (c n)) → alone m ≡ m 0
takes_0 m = refl
",
    );
    for name in ["takes_b", "takes_0"] {
        assert_eq!(said[name].0, "admitted", "{name}: {:?}", said[name]);
    }
}

#[test]
fn a_truncation_chooses_no_side_and_no_function() {
    let rows = "grind_qf ⊢ (a : ℕ) → ∥ a ≤ 3 ∥₁ → (a ≤ 4) ⊎ (a ≤ 5)
grind ⊢ (a : ℕ) → ∥ ((a ≤ 3) ⊎ (a ≤ 4)) ∥₁ → (a ≤ 5) ⊎ (a ≤ 4)
grind_qf ⊢ (a : ℕ) (S : Type 0) → ∥ a ≤ 3 ∥₁ → (a ≤ 4 → S) → (a ≤ 5 → S) → S
grind ⊢ (a : ℕ) (S : Type 0) → ∥ a ≤ 3 ∥₁ → (a ≤ 5 → S) → (a ≤ 4 → S) → S";
    for (row, said) in called("beside-a-truncation", "", rows) {
        assert!(said.1.starts_with("grind-"), "{row}: {}", said.2);
    }
}

/// A value is chosen among few candidates, in one order, and is the same wherever the call stands.
#[test]
fn a_value_is_chosen_from_a_short_list_wherever_the_call_stands() {
    let rows = [
        ["", "", "(z : ℕ) × (z ≡ 0 → ⊥)", "1"],
        ["(a b : ℕ)", "a b", "(z : ℕ) × ((a ≤ z) ⊎ (b ≤ z))", ""],
        ["(f : ℕ → ℕ) (b : ℕ)", "f b", "(z : ℕ) × (f z ≡ f b)", ""],
        [
            "(f : ℕ → ℕ) (b : ℕ) (h : f b ≤ 9)",
            "f b h",
            "(z : ℕ) × (f z ≡ f b)",
            "b",
        ],
        ["", "", "(z : ℕ) × (w : ℕ) × (z ≤ 5) × (w ≤ z)", "5"],
        ["", "", "(z : ℕ) × (z ≤ 5)", "0"],
        ["", "", "(z : ℕ) × (3 ≤ z)", "3"],
        ["(a : ℕ)", "a", "(z : ℕ) × (a < z)", "suc a"],
        ["(a b : ℕ)", "a b", "(z : ℕ) × (a ≤ z) × (b ≤ z)", ""],
        [
            "(a b : ℕ) (h : b ≤ a)",
            "a b h",
            "(z : ℕ) × (a ≤ z) × (b ≤ z)",
            "a",
        ],
        [
            "(P : ℕ → Type 0) (k j : ℕ) (p : P k) (q : P j)",
            "P k j p q",
            "(z : ℕ) × P z",
            "j",
        ],
        [
            "(P : ℕ → Type 0) (h : (n : ℕ) → P n)",
            "P h",
            "(z : ℕ) × P z",
            "0",
        ],
        [
            "(P : ℕ → Type 0) (h : (n : ℕ) → P n)",
            "P h",
            "(z : ℕ) × P z × Bool",
            "",
        ],
        [
            "(P : ℕ → Type 0) (h : (n : ℕ) → P n)",
            "P h",
            "(z : ℕ) × (w : ℕ) × P z × P w",
            "",
        ],
        [
            "(a b t : ℕ) (e : t ≡ a * b)",
            "a b t e",
            "(z : ℕ) × (a * z ≡ t)",
            "b",
        ],
        ["(a b : ℕ)", "a b", "(z : ℕ) × (a * z ≡ a * b)", ""],
        [
            "(a b : ℕ) (h : a ≤ b)",
            "a b h",
            "(z : ℕ) × (a + z ≡ b)",
            "b - a",
        ],
        ["", "", "(b : Bool) × (n : ℕ) × (b ≡ false → n ≡ 1)", "true"],
        [
            "(H : List ℕ → List ℕ → Type 0) (h : (l : List ℕ) → H l l)",
            "H h",
            "(l : List ℕ) × (m : List ℕ) × H l m",
            "",
        ],
        ["(p : (n : ℕ) × (3 ≤ n))", "p", "(z : ℕ) × (2 ≤ z)", "p.0"],
        ["(a : ℕ)", "a", "(z : ℕ) × (z ≡ a → ⊥)", ""],
        ["(a : ℕ)", "a", "(z : ℕ) × ((z ≡ a) ⊎ (z ≡ 3))", "3"],
        ["(f : ℕ → ℕ) (c : ℕ)", "f c", "(z : ℕ) × (f z ≤ f c)", ""],
        ["(a b : ℕ)", "a b", "(z : ℕ) × (a ≤ z + b)", ""],
    ];
    let mut text = String::new();
    for (k, [binders, names, pair, value]) in rows.iter().enumerate() {
        let arrow = if binders.is_empty() { "" } else { "→" };
        for (name, mark, opens) in [("shut", "", true), ("open", "abbrev ", false)] {
            text += &format!(
                "{mark}{name}{k} : {binders} {arrow} {pair}\n{name}{k} {names} = grind arith\n\n"
            );
            if !value.is_empty() {
                let line = if opens {
                    format!("unfolding {name}{k}\n")
                } else {
                    String::new()
                };
                text += &format!(
                    "{name}{k}_is : {binders} {arrow} ({name}{k} {names}).0 ≡ {value}\n{line}{name}{k}_is {names} = refl\n\n"
                );
            }
        }
    }
    let said = report("short-list", &text);
    for (k, [.., pair, value]) in rows.iter().enumerate() {
        for name in ["shut", "open"] {
            let (last, wanted) = match value.is_empty() {
                true => (format!("{name}{k}"), "rejected"),
                false => (format!("{name}{k}_is"), "admitted"),
            };
            assert_eq!(said[&last].0, wanted, "{name}: {pair}: {}", said[&last].2);
        }
    }
}

/// Where other text reads the term, `search` gets no late number from `grind`; and `grind` chooses no type.
#[test]
fn no_late_number_for_a_search_that_is_read_and_no_type() {
    let said = report(
        "read-by-others",
        "abbrev read : (a b : ℕ) → (n : ℕ) × a ≤ n
read a b = search arith

stated : (a b : ℕ) (Q : ((n : ℕ) × a ≤ n) → Type 0) → Q (search arith) → ℕ
stated a b Q q = 0

unread : (a b : ℕ) → (n : ℕ) × a ≤ n
unread a b = search arith

a_type : (P Q : Type 0) → Type 0
a_type P Q = grind arith

for_a_premise : (G P : Type 0) → (Type 0 → G) → G
for_a_premise G P k = grind arith
",
    );
    for name in ["read", "stated", "a_type", "for_a_premise"] {
        assert_eq!(said[name].0, "rejected", "{name}");
    }
    assert_eq!(said["unread"].0, "admitted", "{}", said["unread"].2);
}

/// Where others read the term, a choice that is refuted is passed over, whatever was cut short beside it.
#[test]
fn a_refuted_choice_is_passed_over_beside_a_cut() {
    let said = report(
        "refuted-choice",
        "side : (U : ℕ → ℕ → Type 0) (f : ℕ → ℕ) → ((x : ℕ) → Inv U (f x) × Inv U (suc (f x)) × (f x ≤ 9)) → ((k : ℕ) × (k < 0)) ⊎ (f 3 ≤ 9)
side U f h = let x : ((k : ℕ) × (k < 0)) ⊎ (f 3 ≤ 9) = grind in x

abbrev constant : (U : ℕ → ℕ → Type 0) (a b : ℕ) → (Inv U a → Inv U b) → Inv U a → (z : Bool) × (z ≡ false → ⊥) × Inv U b
constant = grind
",
    );
    for name in ["side", "constant"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}

/// Where others read the term, the value does not turn on how deep or how many the things are that tell it.
#[test]
fn a_value_that_others_read_turns_on_no_small_count() {
    let deep = format!("{}P k{}", "(U × ".repeat(10), ")".repeat(10));
    let said = report(
        "small-counts",
        &format!(
            "abbrev inside : (U : Type 0) (P : ℕ → Type 0) (a : ℕ) → U → ((j : ℕ) → j ≤ 0 → P j) → P a → (k : ℕ) × {deep}
inside U P a u z h = grind

is_7 : (inside ℕ (λ _. ℕ) 7 0 (λ _ _. 0) 0).0 ≡ 7
is_7 = refl

abbrev four : (K : (ℕ → ℕ) → ℕ) (R : ℕ → Type 0) (b n : ℕ) → n ≡ b → R (K (λ w. K (λ z. K (λ y. K (λ x. n + x) + y) + z) + w))
    → R (K (λ w. K (λ z. K (λ y. K (λ x. b + x) + y) + z) + w)) ⊎ (b ≤ b)
four K R b n e s = grind

left : four (λ _. 0) (λ _. ℕ) 0 0 refl 7 ≡ inl 7
left = refl

abbrev steps : (P : ℕ → Type 0) (R : Type 0) (p : P 0) (s : (n : ℕ) → P n → P (suc n)) (r : R) (k : R → P 130) → P 130
steps P R p s r k = grind

by_steps : steps (λ _. ℕ) ℕ 5 (λ _ x. x) 0 (λ _. 7) ≡ 5
by_steps = refl
"
        ),
    );
    for name in ["is_7", "left", "by_steps"] {
        assert_eq!(said[name].0, "admitted", "{name}: {}", said[name].2);
    }
}
