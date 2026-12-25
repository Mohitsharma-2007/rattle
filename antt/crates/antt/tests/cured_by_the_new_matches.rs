// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Four faults that the compiler of matches cured, held through the built binary.

mod common;

use std::path::PathBuf;
use std::process::Command;

const NAT: &str = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\n";

/// Runs `antt args… --no-cache file after…` in a fresh project of one library, `lib`, that holds `files`: whether it exits 0, and its standard output.
/// `tag` names the folder, so each call has its own: the tests run in parallel.
fn antt(
    tag: &str,
    files: &[(&str, &str)],
    args: &[&str],
    file: &str,
    after: &[&str],
) -> (bool, String) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("cured-by-matches-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let project = r#"{ "name": "lib", "src": "." }"#;
    std::fs::write(dir.join("antt-project.json"), project).unwrap();
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let out = Command::new(common::antt_program())
        .args(args)
        .arg("--no-cache")
        .arg(dir.join(file))
        .args(after)
        .output()
        .expect("antt runs");
    let _ = std::fs::remove_dir_all(&dir);
    (out.status.success(), String::from_utf8(out.stdout).unwrap())
}

fn report(tag: &str, files: &[(&str, &str)], flags: &[&str], file: &str) -> serde_json::Value {
    let args: Vec<&str> = ["report"].iter().chain(flags).copied().collect();
    serde_json::from_str(&antt(tag, files, &args, file, &[]).1).expect("a report")
}

fn declaration<'r>(report: &'r serde_json::Value, name: &str) -> &'r serde_json::Value {
    (report["declarations"].as_array().unwrap().iter())
        .find(|d| d["name"].as_str().unwrap().rsplit('.').next() == Some(name))
        .expect("the declaration is reported")
}

/// The kind and the words of the first error of `name`.
fn refusal(report: &serde_json::Value, name: &str) -> (String, String) {
    let error = &declaration(report, name)["errors"][0];
    let text = |key: &str| error[key].as_str().unwrap().to_owned();
    (text("kind"), text("message"))
}

/// A known fault: the goal had a computed form that wrote the inner match out as a raw `elim`, and said no more than the stated type.
#[test]
fn a_goal_at_a_match_two_deep_that_fired_once_has_no_raw_computed_form() {
    let text = format!(
        "{NAT}data L : Type 0 where
  nil : L
  cons : ℕ → L → L

abbrev stars : L → ℕ
stars nil = zero
stars (cons c nil) = c
stars (cons c (cons d g)) = suc (stars (cons d g))

squeeze : L → L
squeeze g = g

data P : ℕ → Type 0 where
  p : (n : ℕ) → P n

goal : (c : ℕ) (g : L) → P (stars (cons c (squeeze g)))
goal c g = ?

control : (c : ℕ) → P (stars (cons c nil))
control c = ?
"
    );
    let report = report(
        "goal",
        &[("Lib.antt", &text)],
        &["--allow-holes"],
        "Lib.antt",
    );
    let goal = &declaration(&report, "goal")["goals"][0];
    assert_eq!(goal["goal"]["glued"], "P (stars (cons c (squeeze g)))");
    assert!(goal["computed"].is_null(), "{goal}");
    // a goal that does compute shows what it computes to
    let control = &declaration(&report, "control")["goals"][0];
    assert!(control.to_string().contains("P c"), "{control}");
    assert!(control.get("computed").is_some(), "{control}");
}

/// A known fault: the call two constructors down got a vaguer refusal than the call one down. (A form is now lifted over a
/// call's result, also where its own binder reaches the call, so those are admitted; one whose smaller
/// argument fits the call inside the form alone is refused, alike however deep the call.)
#[test]
fn an_unfold_over_a_recursive_call_gets_one_refusal_however_deep_the_call() {
    let text = format!(
        "{NAT}infixl 6 ◌+◌
◌+◌ : ℕ → ℕ → ℕ
zero + m = m
suc n + m = suc (n + m)

data Vec : ℕ → Type 0 where
  nil : Vec zero
  cons : (n : ℕ) → Vec n → Vec (suc n)

t : (n : ℕ) → Vec n → ℕ
t zero nil = zero
t (suc zero) (cons _ nil) = zero
t (suc (suc n)) (cons _ (cons _ v)) = unfold ◌+◌ in t (zero + n) v

u : (n : ℕ) → Vec n → ℕ
u zero nil = zero
u (suc n) (cons _ v) = unfold ◌+◌ in u (zero + n) v

bound_t : ℕ → ℕ → ℕ
bound_t zero = λ m. m
bound_t (suc zero) = λ m. m
bound_t (suc (suc n)) = unfold ◌+◌ in λ m. zero + bound_t n m

bound_u : ℕ → ℕ → ℕ
bound_u zero = λ m. m
bound_u (suc n) = unfold ◌+◌ in λ m. zero + bound_u n m

lifted_t : ℕ → ℕ
lifted_t zero = zero
lifted_t (suc zero) = zero
lifted_t (suc (suc n)) = unfold ◌+◌ in (zero + lifted_t n)

lifted_u : ℕ → ℕ
lifted_u zero = zero
lifted_u (suc n) = unfold ◌+◌ in (zero + lifted_u n)
"
    );
    let report = report("unfold", &[("Lib.antt", &text)], &[], "Lib.antt");
    let (two_down, one_down) = (refusal(&report, "t"), refusal(&report, "u"));
    assert_eq!(two_down, one_down);
    assert!(
        two_down.1.contains("uses the result of a recursive call"),
        "{two_down:?}"
    );
    for name in ["bound_t", "bound_u", "lifted_t", "lifted_u"] {
        let d = declaration(&report, name);
        assert_eq!(d["status"], "admitted", "{d}");
    }
}

/// A known fault: at a record with numbered fields the refusal was in poorer words than at one with named fields.
#[test]
fn a_tuple_pattern_at_an_index_of_a_record_is_refused_alike_whatever_the_fields_are_called() {
    let text = format!(
        "{NAT}record Pn : Type 0 where
  0 : ℕ
  1 : ℕ

record Px : Type 0 where
  x : ℕ
  y : ℕ

data Fn : Pn → Type 0 where
  c : (a : ℕ) → Fn (record {{ 0 = a ; 1 = a }})

data Fx : Px → Type 0 where
  d : (a : ℕ) → Fx (record {{ x = a ; y = a }})

h : {{v : Pn}} → Fn v → ℕ
h {{v = (p, _)}} (c a) = p

k : {{v : Px}} → Fx v → ℕ
k {{v = (p, _)}} (d a) = p
"
    );
    let report = report("tuple", &[("Lib.antt", &text)], &[], "Lib.antt");
    let (numbered, named) = (refusal(&report, "h"), refusal(&report, "k"));
    assert_eq!(numbered.0, "ExpectedRecord");
    assert_eq!(numbered.0, named.0);
    assert_eq!(numbered.1.replace("`Pn`", "`Px`"), named.1);
}

const BLOCK: &str = "\
pub data B : Type 0 where
  b0 : B
  b1 : B

mutual
  pub data S : Type 0 where
    nil : S
    cons : T → S

  pub data T : Type 0 where
    nil2 : T
";

/// A module with `from lib.M use always`, then a `use` line for each of `lines` in that order, then `body`.
fn over_the_block(always: &str, lines: &[&str], body: &str) -> String {
    let lines: String = (lines.iter())
        .map(|line| format!("from lib.M use {line}\n"))
        .collect();
    format!("from lib.M use {always}\n{lines}\n{body}")
}

/// A known fault: where one name stood for two constructors of a `mutual` block, the order of the `use` lines moved a term and a verdict.
#[test]
fn one_name_for_two_constructors_of_a_block_fares_alike_in_both_orders_of_the_use_lines() {
    let project = |text: &str| -> Vec<(String, String)> {
        [
            ("Lib.antt", "pub mod M\nmod A\n"),
            ("M.antt", BLOCK),
            ("A.antt", text),
        ]
        .map(|(name, text)| (name.to_owned(), text.to_owned()))
        .to_vec()
    };
    fn borrowed(files: &[(String, String)]) -> Vec<(&str, &str)> {
        files
            .iter()
            .map(|(n, t)| (n.as_str(), t.as_str()))
            .collect()
    }
    // one motive: the same term in both orders
    let one_motive = "abbrev pub f : S → B\nf = λ x. elim x [ nil ↦ b0 | cons t ↦ b1 ]\n";
    let printed = |tag: &str, lines: &[&str]| {
        let files = project(&over_the_block("B, b0, b1, S, cons", lines, one_motive));
        let (ok, text) = antt(tag, &borrowed(&files), &["print"], "A.antt", &["f"]);
        assert!(ok, "{text}");
        text
    };
    let first = printed("p1", &["nil", "nil2 as nil"]);
    assert!(first.contains("elim"), "{first}");
    assert_eq!(first, printed("p2", &["nil2 as nil", "nil"]));
    // a motive for each type: the same refusal in both orders
    let kind = |tag: &str, always: &str, lines: &[&str], last: &str| {
        let body = format!(
            "abbrev pub g : S → B\ng = λ x. elim x as (λ _. B) (λ _. B) [ p ↦ b0 | cons (t → h) ↦ h | {last} ↦ b1 ]\n"
        );
        let files = project(&over_the_block(always, lines, &body));
        refusal(&report(tag, &borrowed(&files), &[], "A.antt"), "g").0
    };
    let base = "B, b0, b1, S, cons";
    let one_way = ["nil as p", "nil2 as p", "nil2 as q", "nil as q"];
    let other_way = ["nil2 as p", "nil as p", "nil as q", "nil2 as q"];
    assert_eq!(kind("k1", base, &one_way, "q"), "CannotInfer");
    assert_eq!(kind("k2", base, &other_way, "q"), "CannotInfer");
    let named = "B, b0, b1, S, cons, nil2";
    for (tag, lines) in [
        ("k3", ["nil as p", "nil2 as p"]),
        ("k4", ["nil2 as p", "nil as p"]),
    ] {
        assert_eq!(kind(tag, named, &lines, "nil2"), "CannotInfer");
    }
}
