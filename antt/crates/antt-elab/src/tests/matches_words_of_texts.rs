// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The words of a match's refusals OVER SMALL TEXTS: that they name what the text has, that what they propose can be pasted, that what they advise can be followed, and that a refusal in a
//! `mutual` block is its own function's. (`matches_words.rs` pins every sentence on samples built by hand; no sample shows whether the data that a real text gives is right.)

use crate::session::{CheckOptions, check_file_with};

/// A refusal: the declaration that bears it, its code, what was found, and what to write.
struct Told {
    declaration: String,
    kind: String,
    /// in bytes of the text
    span: (u32, u32),
    code: &'static str,
    finding: String,
    advice: String,
    /// all of it
    words: String,
    /// the report's `expected` and `actual`
    sides: (Option<String>, Option<String>),
}

/// Every refusal of `text`, in the text's order.
fn told(text: &str) -> Vec<Told> {
    told_with(text, false)
}

/// [`told`]; `allow_holes`: as `antt check --allow-holes` checks a sketch.
fn told_with(text: &str, allow_holes: bool) -> Vec<Told> {
    let text: &'static str = Box::leak(text.to_string().into_boxed_str());
    let checked = antt_terms::with_large_stack(move |stack| {
        let options = CheckOptions {
            allow_holes,
            ..CheckOptions::on(stack)
        };
        check_file_with(text, options)
    });
    assert!(
        checked.stopped.is_none(),
        "{:?}\n{text}",
        checked.stopped.map(|e| e.words().into_owned())
    );
    let mut all = Vec::new();
    for d in &checked.decls {
        for e in &d.errors {
            all.push(Told {
                declaration: d.name.clone(),
                kind: e.kind.name(),
                span: (e.span.start, e.span.end),
                code: e.message.matter().map_or("", |m| m.code()),
                finding: e.message.finding(),
                advice: e.advice().unwrap_or_default(),
                words: e.words().into_owned(),
                sides: (e.expected(), e.actual()),
            });
        }
    }
    all
}

/// The one refusal of `text`.
fn the_refusal(text: &str) -> Told {
    let mut all = told(text);
    assert_eq!(all.len(), 1, "{}", said(&all));
    all.pop().expect("counted")
}

fn said(all: &[Told]) -> String {
    (all.iter())
        .map(|t| {
            format!(
                "in `{}` [{}]: {}; WRITE: {}\n",
                t.declaration, t.code, t.finding, t.advice
            )
        })
        .collect()
}

#[track_caller]
fn admitted(text: &str) {
    let all = told(text);
    assert!(all.is_empty(), "{}", said(&all));
}

#[track_caller]
fn holds(whole: &str, part: &str) {
    assert!(whole.contains(part), "`{part}` is not in:\n{whole}");
}

// ---------------------------------------------------------------- what is proposed can be pasted

/// The clauses that a missing case's refusal says to write, each as it is to be pasted, with `body` for a `…`.
#[track_caller]
fn clauses_to_write(advice: &str, body: &str) -> Vec<String> {
    let one = (advice.split_once("write the clause `"))
        .and_then(|(_, rest)| rest.split_once('`'))
        .map(|(clause, _)| vec![clause]);
    let several = (advice.split_once("write the clauses:\n"))
        .map(|(_, rest)| rest.lines().map(str::trim).collect::<Vec<_>>());
    (one.or(several))
        .unwrap_or_else(|| panic!("no clause to write: {advice}"))
        .into_iter()
        .map(|clause| clause.replace('…', body))
        .collect()
}

/// `text` ends with the clauses of a function that lack cases. The clauses that the refusal says to write are pasted under them, behind `indent` and with `body` for a `…`, until none is missing. Each
/// pasted clause must be read as a case that was missing: any other refusal fails the test. It gives back what was pasted, round by round.
#[track_caller]
fn pasted_until_whole(text: &str, indent: &str, body: &str) -> Vec<Vec<String>> {
    let (mut text, mut rounds) = (text.to_string(), Vec::new());
    loop {
        let all = told(&text);
        let Some(first) = all.first() else {
            return rounds;
        };
        assert_eq!(first.code, "match-missing-case", "{}\n{text}", said(&all));
        assert!(rounds.len() < 8, "it does not end:\n{text}");
        let clauses = clauses_to_write(&first.advice, body);
        for clause in &clauses {
            text += &format!("{indent}{clause}\n");
        }
        rounds.push(clauses);
    }
}

/// A function, a constructor and a field that are spelled like a part of the name of an operator in scope.
#[test]
fn a_proposed_clause_writes_what_is_spelled_like_a_part_of_an_operator_so_that_it_is_read() {
    let head = r#"data N : Type 0 where
  z : N

data D : Type 0 where
  w : D
  y : D

infixl 6 ◌x◌
◌x◌ : N → N → N
a x b = a

x : D → N
(x) y = z
"#;
    assert_eq!(pasted_until_whole(head, "", "z"), [["(x) w = z"]]);
    let con = r#"data N : Type 0 where
  z : N

data D : Type 0 where
  x : N → D
  y : D

infixl 6 ◌x◌
◌x◌ : N → N → N
a x b = a

f : D → N
f y = z
"#;
    assert_eq!(pasted_until_whole(con, "", "z"), [["f ((x) _) = z"]]);
    let field = r#"data N : Type 0 where
  z : N

data D : Type 0 where
  c : (x : N) → D
  y : D

infixl 6 ◌x◌
◌x◌ : N → N → N
a x b = a

f : D → N
f y = z
"#;
    assert_eq!(pasted_until_whole(field, "", "z"), [["f (c _) = z"]]);
}

/// A constructor that a parameter of the block around the function hides stands behind its data type; a field that is called as a constructor is gets another name.
#[test]
fn a_proposed_clause_writes_a_constructor_as_a_pattern_there_can() {
    let hidden = r#"data N : Type 0 where
  z : N

data D : Type 0 where
  c : N → D
  y : D

mod _ (c : N) where
  f : D → N
  f y = z
"#;
    assert_eq!(pasted_until_whole(hidden, "  ", "z"), [["f (D.c _) = z"]]);
    let like = r#"data Tw : Type 0 where
  nay yea : Tw

data W : Type 0 where
  mk : (nay : Tw) → Tw → W

f : W → Tw
f (mk _ yea) = yea
"#;
    assert_eq!(pasted_until_whole(like, "", "yea").len(), 1);
    // (A variable hides what is spelled like it in the patterns of its own clause: a field that is declared under the name `D` is no name to propose beside `D.c`.)
    let hides_the_path = r#"data N : Type 0 where
  z : N

data D : Type 0 where
  c : N → D
  y : D

abbrev D' : Type 0
D' = D

data W : Type 0 where
  mk : (D : N) → D' → W

mod _ (c : N) where
  f : W → N
  f (mk _ y) = z
"#;
    assert_eq!(
        pasted_until_whole(hides_the_path, "  ", "z"),
        [["f (mk _ (D.c _)) = z"]]
    );
}

/// A field that is declared under an operator's name is no name for a pattern to bind beside that operator: it is proposed as a blank.
#[test]
fn a_proposed_clause_writes_no_name_that_a_pattern_would_not_bind() {
    let text = "data N : Type 0 where\n  z : N\n\ninfixl 6 ◌+´◌\ndata D : Type 0 where\n  c : N → D\n  ◌+´◌ : D → D → D\n\ndata E : Type 0 where\n  g : (◌+´◌+´◌ : N) → D → E\n\nf : E → N\nf (g n (c m)) = n\n";
    let rounds = pasted_until_whole(text, "", "z");
    assert!(
        rounds
            .iter()
            .flatten()
            .all(|clause| !clause.contains("◌+´◌+´◌")),
        "{rounds:?}"
    );
}

/// `{-` opens a comment.
#[test]
fn a_proposed_clause_keeps_a_brace_off_a_dash() {
    let dash = r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

data Tg (n : ℕ) : Type 0 where
  tg : Tg n

k : { -n : ℕ } → Tg -n → ℕ
k { -n = zero } t = zero
"#;
    assert_eq!(
        pasted_until_whole(dash, "", "zero"),
        [["k { -n = suc _} t = zero"]]
    );
}

/// An operator with a fixity in scope is proposed in operator form, and so are its patterns' constructors.
#[test]
fn a_proposed_clause_is_in_operator_form_where_that_is_read() {
    let text = r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

infixr 5 ◌∷◌
data List : Type 0 where
  [] : List
  ◌∷◌ : ℕ → List → List

infix 4 ◌≤?◌
abbrev ◌≤?◌ : List → ℕ → ℕ
[] ≤? n = n
(x ∷ []) ≤? zero = x
"#;
    let pasted = pasted_until_whole(text, "", "zero");
    assert_eq!(pasted[0][0], "(x ∷ []) ≤? suc _ = zero", "{pasted:?}");
}

// ---------------------------------------------------------------- every missing case, each as a whole clause

const DATA: &str = r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
data Three : Type 0 where
  a b c : Three
data Fin : ℕ → Type 0 where
  fz : {n : ℕ} → Fin (suc n)
  fs : {n : ℕ} → Fin n → Fin (suc n)
"#;

/// [`DATA`], and then `function`.
fn with_the_data(function: &str) -> String {
    format!("{DATA}{function}")
}

const ONE: &str = r#"abbrev f : (n : ℕ) → Fin n → ℕ
f (suc n) i = n
"#;
const SEVERAL: &str = r#"abbrev g : Three → Three → ℕ
g a a = zero
"#;
const IN_A_BLOCK: &str = r#"mutual
  data Node : Type 0 where
    leaf : Three → Node
    wrap : Chain → Node
  data Chain : Type 0 where
    nil : Chain
    cons : Node → Chain → Chain
abbrev mutual
  fnode : Node → ℕ
  fnode (leaf a) = zero
  fnode (leaf b) = zero
  fnode (leaf c) = zero
  fnode (wrap x) = fchain x
  fchain : Chain → ℕ
  fchain (cons n x) = suc (fnode n)
"#;
const BENEATH_A_RECURSION: &str = r#"abbrev h : ℕ → Three → ℕ
h zero a = zero
h (suc n) a = h n a
"#;
const AT_A_PATH_CONSTRUCTOR: &str = r#"data S¹ : Type 0 where
  base : S¹
  loop : (i : 𝕀) → S¹ [ i = 0 ↦ base | i = 1 ↦ base ]
abbrev k : S¹ → Three → ℕ
k base a = zero
k (loop i) a = zero
"#;
const SOME_EMPTY: &str = r#"data Vec : ℕ → Type 0 where
  vnil : Vec zero
  vcons : {n : ℕ} → ℕ → Vec n → Vec (suc n)
abbrev look : (n : ℕ) → Vec n → Fin n → Three → ℕ
look (suc n) (vcons x v) fz a = x
look (suc n) (vcons x v) (fs i) a = look n v i a
"#;
const IN_AN_ELIM: &str = r#"abbrev p : Three → ℕ
p x = elim x [ a ↦ zero ]
"#;

/// Where an argument of the missing case has a type that no constructor fits, the clause to write is whole; pasted, it is admitted.
#[test]
fn a_missing_case_with_an_argument_of_an_empty_type_is_told_as_a_whole_clause() {
    let t = the_refusal(&with_the_data(ONE));
    holds(
        &t.finding,
        "no clause covers the case `f zero i`: no constructor fits the type of `i` there, but antt does not search a case's arguments for one of an empty type",
    );
    assert_eq!(t.advice, "write the clause `f zero i = elim i [ ]`");
    assert_eq!(
        pasted_until_whole(&with_the_data(ONE), "", "zero"),
        [["f zero i = elim i [ ]"]]
    );
}

/// Where an index is a field of an argument that the text writes whole, a declared record stays whole in the clause to write, and a tuple has blanks.
#[test]
fn a_record_that_an_equation_opened_is_proposed_so_that_it_pastes() {
    let data = "data H : ℕ → Type 0 where\n  holds : (m : ℕ) → H m\ndata G : ℕ → ℕ → Type 0 where\n  both : (m n : ℕ) → G m n\nrecord R : Type 0 where\n  x : ℕ\n  y : ℕ\ndata E : Type 0 where\nabbrev same : ℕ → ℕ\nsame n = n\n";
    for (function, clauses) in [
        (
            "f : (p : ℕ × ℕ) → H p.1 → ℕ\nf p (holds zero) = zero\n",
            &["f (_ , suc _) (holds _) = zero"][..],
        ),
        (
            "f : (p : R) → H p.y → ℕ\nf p (holds zero) = zero\n",
            &["f p (holds (suc _)) = zero"],
        ),
        (
            "f : (p : R) → H (same p.y) → ℕ\nf p (holds zero) = zero\n",
            &["f p (holds (suc _)) = zero"],
        ),
        (
            "f : (p : R × ℕ) → H p.0.x → ℕ\nf (q , n) (holds zero) = zero\n",
            &["f (q , n) (holds (suc _)) = zero"],
        ),
        (
            "f : (p : R) → G p.x p.y → ℕ\nf _ (both zero zero) = zero\n",
            &[
                "f _ (both zero (suc _)) = zero",
                "f _ (both (suc _) _) = zero",
            ],
        ),
        (
            "f : (p : R) → H p.y → ℕ\nf p (holds zero) = zero\nf p (holds (suc zero)) = zero\n",
            &["f p (holds (suc (suc _))) = zero"],
        ),
        // (another place has the same value, and no clause matches there)
        (
            "f : (p : R) → G zero p.y → H p.x → ℕ\nf p (both _ _) (holds (suc k)) = k\n",
            &["f p (both _ _) (holds zero) = zero"],
        ),
        // (no name marked `pattern` around a constructor that was moved)
        (
            "pattern abbrev any : (m : ℕ) → H m\nany m = holds m\nf : (p : R) → H p.y → ℕ\nf p (holds zero) = zero\n",
            &["f p (holds (suc _)) = zero"],
        ),
        // (the body names a component)
        (
            "f : (p : ℕ × E) → H p.0 → ℕ\nf p (holds zero) = zero\n",
            &["f p (holds (suc _)) = elim p.1 [ ]"],
        ),
    ] {
        let text = format!("{NAT}{data}{function}");
        assert_eq!(
            pasted_until_whole(&text, "", "zero"),
            [clauses],
            "{function}"
        );
    }
}

/// A case of an `elim` has no place for the implicit binders that the form opens, so what the match has split there is proposed in the case's own pattern.
#[test]
fn a_case_is_proposed_without_the_implicit_binders_that_its_elim_opens() {
    let text = format!(
        "{NAT}data H : ℕ → Type 0 where\n  holds : (m : ℕ) → H m\nf : {{n : ℕ}} → H n → ℕ\nf = elim [ holds zero ↦ zero ]\n"
    );
    assert_eq!(
        the_refusal(&text).advice,
        "write the case `holds (suc _) ↦ …`"
    );
    admitted(&text.replace("↦ zero ]", "↦ zero | holds (suc _) ↦ zero ]"));
}

/// Every missing case is told at once, so that an author pastes once: also beneath a recursion, and where some of the cases have an argument of an empty type.
#[test]
fn all_the_missing_cases_are_told_at_once_and_pasted_once() {
    let t = the_refusal(&with_the_data(SEVERAL));
    holds(
        &t.finding,
        "no clause covers 4 cases, and their index equations do not rule them out",
    );
    assert_eq!(
        t.advice,
        "write the clauses:\n  g a b = …\n  g a c = …\n  g b _ = …\n  g c _ = …"
    );
    assert_eq!(
        pasted_until_whole(&with_the_data(SEVERAL), "", "zero").len(),
        1
    );
    assert_eq!(
        pasted_until_whole(&with_the_data(BENEATH_A_RECURSION), "", "zero"),
        [[
            "h zero b = zero",
            "h zero c = zero",
            "h (suc n) b = zero",
            "h (suc n) c = zero"
        ]]
    );
    let some_empty = pasted_until_whole(&with_the_data(SOME_EMPTY), "", "zero");
    assert_eq!(some_empty.len(), 1, "{some_empty:?}");
    assert_eq!(some_empty[0].len(), 5, "{some_empty:?}");
    assert!(some_empty[0][0].ends_with(" [ ]"), "{some_empty:?}");
}

/// The list does not hang on the bodies of the function's other clauses: one of them names a definition that is not admitted, in a case that stands after the first missing one. The cases after a missing
/// one are gone through with no body read. (While they were read, this text was told one clause alone, `g a _ = …`: a body that names what is not admitted is noted by `Elab::rests_on`, and the run that was
/// made for the words ended as `DependsOnUnadmitted`, so that its words were not taken.)
#[test]
fn the_missing_cases_are_listed_whatever_the_other_clauses_bodies_name() {
    let all = told(&with_the_data(
        "bad : ℕ → ℕ\nbad zero = zero\n\ng : Three → Three → ℕ\ng b a = bad zero\ng c a = zero\n",
    ));
    let g = (all.iter().find(|t| t.declaration == "g")).unwrap_or_else(|| panic!("{}", said(&all)));
    assert_eq!(g.code, "match-missing-case", "{}", g.words);
    assert_eq!(
        g.advice,
        "write the clauses:\n  g a _ = …\n  g b b = …\n  g b c = …\n  g c b = …\n  g c c = …"
    );
}

/// An `elim` with no case, and a clause whose body is one, claim that no constructor fits: EACH that does is told, to be written out.
#[test]
fn every_constructor_that_fits_is_told_at_an_elim_with_no_case() {
    let clause = the_refusal(&with_the_data("no : Three → ℕ\nno x = elim x [ ]\n"));
    assert_eq!(
        clause.code, "match-elim-with-no-cases-is-missing-a-case",
        "{}",
        clause.words
    );
    holds(
        &clause.finding,
        "this `elim … [ ]` claims that no constructor fits, and 3 cases are not ruled out by their index equations",
    );
    assert_eq!(
        clause.advice,
        "write the clauses:\n  no a = …\n  no b = …\n  no c = …"
    );
    admitted(&with_the_data(
        "no : Three → ℕ\nno a = zero\nno b = zero\nno c = zero\n",
    ));
    let form = the_refusal(&with_the_data("no : Three → ℕ\nno = λ x. elim x [ ]\n"));
    assert_eq!(
        form.advice, "write the cases:\n  a ↦ …\n  b ↦ …\n  c ↦ …",
        "{}",
        form.words
    );
    // (one that fits among those that do not)
    let one = the_refusal(&with_the_data(
        "only : Fin (suc zero) → ℕ\nonly i = elim i [ ]\n",
    ));
    holds(&one.finding, "claims that no constructor fits, and ");
}

/// Where not all are told at once, each round's clauses are still read: in a block of functions the first alone is told; at a type with a path constructor, those of one of its cases.
#[test]
fn in_a_block_and_at_a_path_constructor_the_rounds_end() {
    assert_eq!(
        pasted_until_whole(&with_the_data(IN_A_BLOCK), "  ", "zero"),
        [["fchain nil = zero"]]
    );
    let rounds = pasted_until_whole(&with_the_data(AT_A_PATH_CONSTRUCTOR), "", "zero");
    assert_eq!(
        rounds[0],
        ["k base b = zero", "k base c = zero"],
        "{rounds:?}"
    );
}

/// The cases of an `elim` expression, as they are written between its brackets.
#[test]
fn the_missing_cases_of_an_elim_are_told_as_cases() {
    let t = the_refusal(&with_the_data(IN_AN_ELIM));
    holds(&t.finding, "no case of the `elim` covers 2 cases");
    assert_eq!(t.advice, "write the cases:\n  b ↦ …\n  c ↦ …");
}

/// Under a written motive no case is ruled out, so each constructor with no case is told: as the case to paste. A field goes by its declared name only if a pattern binds that name, and once; a field
/// with no name and a dimension are blanks.
#[test]
fn the_cases_left_out_under_a_written_motive_are_told_as_cases() {
    let several = the_refusal(
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nmutual\n  data A : Type 0 where\n    a0 : A\n    ab : (zero : ℕ) → (n : ℕ) → (n : ℕ) → B → A\n\n  data B : Type 0 where\n    b0 : B\n    ba : A → B\n    np : (c : A) (i : 𝕀) → B [ i = 0 ↦ ba c | i = 1 ↦ ba c ]\n\na : A → ℕ\na x = elim x as (λ _. ℕ) (λ _. ℕ) [ a0 ↦ zero | ba (y → h) ↦ h ]\n",
    );
    assert_eq!(
        several.code, "match-no-case-for-a-constructor-under-a-written-motive",
        "{}",
        several.words
    );
    assert_eq!(
        several.advice,
        "write the cases:\n  ab _ n _ _ ↦ …\n  b0 ↦ …\n  np c _ ↦ …"
    );
    let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\n";
    let one = the_refusal(&format!(
        "{data}m : ℕ → ℕ\nm x = elim x as (λ _. ℕ) [ zero ↦ zero ]\n"
    ));
    assert_eq!(one.advice, "write the case `suc _ ↦ …`");
    admitted(&format!(
        "{data}m : ℕ → ℕ\nm x = elim x as (λ _. ℕ) [ zero ↦ zero | suc _ ↦ zero ]\n"
    ));
}

/// What is sought for those words is sought in a second run of the refused declaration, and reaches no verdict: kind, code and span are what a build WITHOUT the search tells of the same texts.
/// (The spans were taken from a build of the tree as it stood before the search was written. In the block that build filed the refusal on the block's first function.)
#[test]
fn what_is_sought_for_a_missing_cases_words_moves_no_kind_code_or_span() {
    for (function, declaration, span) in [
        (ONE, "f", (249, 252)),
        (SEVERAL, "g", (246, 247)),
        (IN_A_BLOCK, "fchain", (512, 518)),
        (BENEATH_A_RECURSION, "h", (247, 248)),
        (AT_A_PATH_CONSTRUCTOR, "k", (348, 349)),
        (SOME_EMPTY, "look", (379, 382)),
        (IN_AN_ELIM, "p", (247, 248)),
    ] {
        let t = the_refusal(&with_the_data(function));
        assert_eq!(
            (&*t.declaration, &*t.kind, t.code, t.span),
            (declaration, "MissingCases", "match-missing-case", span),
            "{function}"
        );
    }
}

// ---------------------------------------------------------------- the text's own names

/// A column that the signature does not name is called as the function's other clauses call it; one that it does name, as the clauses do.
#[test]
fn a_missing_case_is_told_by_the_names_of_the_other_clauses() {
    let text = r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
data Fin : ℕ → Type 0 where
  fz : {n : ℕ} → Fin (suc n)
  fs : {n : ℕ} → Fin n → Fin (suc n)

abbrev f : (n : ℕ) → (i : Fin n) → ℕ → ℕ
f (suc m) j zero = m
"#;
    let first = told(text).remove(0);
    assert_eq!(
        first.advice,
        "write the clauses:\n  f zero j _ = elim j [ ]\n  f (suc m) j (suc _) = …"
    );
}

/// The components of a tuple pattern, by the names that the clause in hand gives them; and no advice to "declare" what is declared nowhere.
///
/// (In this test and the three after it the equation's other side is a call of a definition that does not unfold here (`p`, `app`, `len`, `ind`: none is an `abbrev`). Under a constructor, or
/// in a call that is stuck on a variable of the match, the later variable would be left alone where it stands, and the text admitted: matches §6.3, the third left-out.)
#[test]
fn a_crossing_at_a_component_of_a_tuple_pattern_names_what_the_clause_names() {
    let t = the_refusal(
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

p : ℕ → ℕ
p n = n

data Eq : ℕ → ℕ → Type 0 where
  rfl : (k : ℕ) → Eq k k

abbrev f : (n : ℕ) → (u : ℕ × ℕ) → Eq (p u.0) n → ℕ → ℕ
f n (y , z) (rfl _) zero = y
f n (y , z) (rfl _) (suc m) = f n (p y , z) (rfl _) m
"#,
    );
    assert_eq!(
        t.code,
        "match-equation-solves-a-variable-by-what-stands-after-it"
    );
    holds(&t.finding, "cannot solve the index equation `p y` = `n`");
    holds(
        &t.finding,
        "depends on `y`, which the match binds after `n` (`y` is bound in the pattern of argument 2)",
    );
    holds(&t.finding, "in the case `f n (y , z) (rfl _) ");
    assert!(!t.advice.contains("declare"), "{}", t.advice);
    holds(
        &t.advice,
        "write a variable for the pattern `rfl`, and match on that variable in a `where` function that takes `y` and then `n` as arguments",
    );
}

// ---------------------------------------------------------------- what is advised can be followed

/// An argument at a pretype cannot be declared before what its type names. What it names can be moved, if that is not what the equation solves; else a helper serves.
#[test]
fn an_equation_under_an_argument_at_a_pretype_is_mended_by_the_order_or_by_a_helper() {
    let text = |args: &str, at: &str, rest: &str| {
        format!(
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ng : (i : 𝕀) ({args} : ℕ) (e : Id ℕ c n) (y : ℕ [ i = 0 ↦ {at} ]) → ℕ\ng i {args} {rest}\n"
        )
    };
    let helper = "write a variable for the pattern `Prim.refl`, and match on that variable in a `where` function that takes it, the variables in its type and what depends on them, and `y` at a type that is no pretype, or not at all";
    let t = the_refusal(&text("c n", "n", "refl y = y"));
    assert_eq!(t.advice, helper);
    admitted(&text(
        "c n",
        "n",
        "e y = h c n e y\n  where\n    h : (a b : ℕ) → Id ℕ a b → ℕ → ℕ\n    h a b refl w = w",
    ));
    let t = the_refusal(&text("c n z", "z", "refl y = y"));
    assert_eq!(t.advice, format!("declare `z` before `n`, or {helper}"));
    admitted(&text("c z n", "z", "refl y = y"));
}

/// Two declared arguments, in the text's order: their order in the signature is the first remedy, and a helper that keeps the signature the second. Both are admitted.
#[test]
fn a_crossing_of_two_declared_arguments_is_mended_by_their_order_or_by_a_helper() {
    let t = the_refusal(
        r#"data Nt : Type 0 where
  z : Nt
  s : Nt → Nt
data L : Type 0 where
  nil : L
  cons : Nt → L → L
app : L → L → L
app nil m = m
app (cons a l) m = cons a (app l m)
data Eq {A : Type 0} (x : A) : A → Type 0 where
  refl : Eq x x
data Lift : L → L → Type 0 where
  lz : {G : L} (As : L) → Lift G (app As G)
abbrev f : {G : L} → {G' : L} → (As : L) → (x : Eq G' (app As G)) → Lift G G'
f {G = G} As refl = lz {G = G} As
"#,
    );
    assert_eq!(
        t.code,
        "match-equation-solves-a-variable-by-what-stands-after-it"
    );
    holds(
        &t.finding,
        "depends on `As`, declared after argument 2 (`G'`)",
    );
    holds(
        &t.advice,
        "declare `As` before argument 2 (`G'`), or keep the signature: write a variable for the pattern `refl`, and match on that variable in a `where` function that takes `As` and then `G'` as arguments",
    );
    admitted(
        r#"data Nt : Type 0 where
  z : Nt
  s : Nt → Nt
data L : Type 0 where
  nil : L
  cons : Nt → L → L
app : L → L → L
app nil m = m
app (cons a l) m = cons a (app l m)
data Eq {A : Type 0} (x : A) : A → Type 0 where
  refl : Eq x x
data Lift : L → L → Type 0 where
  lz : {G : L} (As : L) → Lift G (app As G)
abbrev f : {G : L} → (As : L) → {G' : L} → (x : Eq G' (app As G)) → Lift G G'
f {G = G} As refl = lz {G = G} As
"#,
    );
    admitted(
        r#"data Nt : Type 0 where
  z : Nt
  s : Nt → Nt
data L : Type 0 where
  nil : L
  cons : Nt → L → L
app : L → L → L
app nil m = m
app (cons a l) m = cons a (app l m)
data Eq {A : Type 0} (x : A) : A → Type 0 where
  refl : Eq x x
data Lift : L → L → Type 0 where
  lz : {G : L} (As : L) → Lift G (app As G)
abbrev f : {G : L} → {G' : L} → (As : L) → (x : Eq G' (app As G)) → Lift G G'
f {G = G} {G' = G'} As x = go G As G' x
  where
    go : (G : L) → (As : L) → (G' : L) → Eq G' (app As G) → Lift G G'
    go G As _ refl = lz {G = G} As
"#,
    );
}

/// The later of the two is a field of a pattern: no order of the arguments puts it first. The helper is admitted.
#[test]
fn a_crossing_at_a_field_of_a_pattern_is_mended_by_a_helper() {
    let t = the_refusal(
        r#"data Nt : Type 0 where
  z : Nt
  s : Nt → Nt
data L : Type 0 where
  nil : L
  cons : Nt → L → L
len : L → Nt
len nil = z
len (cons _ l) = s (len l)
data Eq (a : Nt) : Nt → Type 0 where
  refl : Eq a a
data Lk : Nt → Type 0 where
  zr : {n : Nt} (As : L) → Eq (len As) n → Lk n
abbrev f : {n : Nt} → Lk n → Nt
f (zr As refl) = z
"#,
    );
    assert_eq!(
        t.code,
        "match-equation-solves-a-variable-by-what-stands-after-it"
    );
    assert!(!t.advice.contains("declare"), "{}", t.advice);
    holds(
        &t.advice,
        "a `where` function that takes `As` and then `n` as arguments",
    );
    admitted(
        r#"data Nt : Type 0 where
  z : Nt
  s : Nt → Nt
data L : Type 0 where
  nil : L
  cons : Nt → L → L
len : L → Nt
len nil = z
len (cons _ l) = s (len l)
data Eq (a : Nt) : Nt → Type 0 where
  refl : Eq a a
data Lk : Nt → Type 0 where
  zr : {n : Nt} (As : L) → Eq (len As) n → Lk n
abbrev f : {n : Nt} → Lk n → Nt
f {n = n} (zr As e) = go As n e
  where
    go : (As : L) → (n : Nt) → Eq (len As) n → Nt
    go As _ refl = z
"#,
    );
}

/// The earlier of the two is a field of an earlier pattern. To declare the later argument before the argument whose pattern binds the field does NOT help (the field took the place of an implicit
/// argument that it solved), so that is not advised; the helper is admitted.
#[test]
fn a_crossing_at_a_field_of_an_earlier_pattern_is_mended_by_a_helper_and_not_by_the_order() {
    for text in [
        r#"data Nt : Type 0 where
  z : Nt
  s : Nt → Nt
data Dc : Type 0 where
  induct : Nt → Dc
  axm : Nt → Dc
ind : Nt → Dc
ind n = induct n
data Ls : Type 0 where
  nl : Ls
  cs : Dc → Ls → Ls
data In (x : Dc) : Ls → Type 0 where
  here : {xs : Ls} → In x (cs x xs)
  there : {y : Dc} {xs : Ls} → In x xs → In x (cs y xs)
data Env : Ls → Type 0 where
  decl : {d : Dc} {ds : Ls} → Nt → Env (cs d ds)
abbrev g : {l : Ls} → Env l → (D : Nt) → In (ind D) l → Nt
g (decl {d = d} {ds = ds} w) D here = w
g (decl w) D (there i) = w
"#,
        r#"data Nt : Type 0 where
  z : Nt
  s : Nt → Nt
data Dc : Type 0 where
  induct : Nt → Dc
  axm : Nt → Dc
ind : Nt → Dc
ind n = induct n
data Ls : Type 0 where
  nl : Ls
  cs : Dc → Ls → Ls
data In (x : Dc) : Ls → Type 0 where
  here : {xs : Ls} → In x (cs x xs)
  there : {y : Dc} {xs : Ls} → In x xs → In x (cs y xs)
data Env : Ls → Type 0 where
  decl : {d : Dc} {ds : Ls} → Nt → Env (cs d ds)
abbrev g : {l : Ls} → (D : Nt) → Env l → In (ind D) l → Nt
g D (decl {d = d} {ds = ds} w) here = w
g D (decl w) (there i) = w
"#,
    ] {
        let t = the_refusal(text);
        assert_eq!(
            t.code,
            "match-equation-solves-a-variable-by-what-stands-after-it"
        );
        assert!(!t.advice.contains("declare"), "{}", t.advice);
        holds(
            &t.advice,
            "a `where` function that takes `D` and then `d` as arguments",
        );
    }
    admitted(
        r#"data Nt : Type 0 where
  z : Nt
  s : Nt → Nt
data Dc : Type 0 where
  induct : Nt → Dc
  axm : Nt → Dc
ind : Nt → Dc
ind n = induct n
data Ls : Type 0 where
  nl : Ls
  cs : Dc → Ls → Ls
data In (x : Dc) : Ls → Type 0 where
  here : {xs : Ls} → In x (cs x xs)
  there : {y : Dc} {xs : Ls} → In x xs → In x (cs y xs)
data Env : Ls → Type 0 where
  decl : {d : Dc} {ds : Ls} → Nt → Env (cs d ds)
abbrev g : {l : Ls} → Env l → (D : Nt) → In (ind D) l → Nt
g (decl {d = d} {ds = ds} w) D i = go D d ds i w
  where
    go : (D : Nt) → (d : Dc) → (ds : Ls) → In (ind D) (cs d ds) → Nt → Nt
    go D _ _ here w = w
    go D _ _ (there i) w = w
"#,
    );
}

/// Where the later argument's type names the earlier one, the two cannot change places as they are declared: the refusal says so, and the advice begins with the type. Here the type only spells `y`; stated
/// without it, and the two exchanged, the text is admitted.
#[test]
fn a_crossing_whose_later_argument_is_typed_over_the_earlier_says_so() {
    let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata Eq (a : ℕ) : ℕ → Type 0 where\n  rfl : Eq a a\n\ndouble : ℕ → ℕ\ndouble zero = zero\ndouble (suc n) = suc (suc (double n))\n\nabbrev K : ℕ → Type 0\nK n = ℕ\n\n";
    let t = the_refusal(&format!(
        "{data}pz : (y : ℕ) → (t : K y) → Eq (double t) y → ℕ\npz y t rfl = t\n"
    ));
    assert_eq!(
        t.code, "match-equation-solves-a-variable-by-what-stands-after-it",
        "{}",
        t.words
    );
    holds(
        &t.finding,
        "depends on `t`, declared after `y`, and whose type names `y`",
    );
    holds(
        &t.advice,
        "first state the type of `t` without `y`, if it can be; then declare `t` before `y`",
    );
    admitted(&format!(
        "{data}pz : (t : ℕ) → (y : ℕ) → Eq (double t) y → ℕ\npz t y rfl = t\n"
    ));
}

/// In a block of functions an argument at a pretype that the functions do not take alike is refused: the remedy is a module's parameter.
#[test]
fn an_argument_of_a_block_that_cannot_be_bound_again_becomes_a_modules_parameter() {
    let nat = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n";
    let t = the_refusal(&format!(
        "{nat}mod _ (ψ : 𝔽) where\n  mutual\n    f : (φ : 𝔽) → ℕ → ℕ\n    f φ zero = zero\n    f φ (suc n) = g n\n    g : ℕ → ℕ\n    g zero = zero\n    g (suc n) = f ψ n\n"
    ));
    assert_eq!(
        t.code,
        "match-mutual-function-has-a-dimension-or-an-argument-at-a-pretype"
    );
    holds(&t.advice, "declare `φ` as a module's parameter");
    admitted(&format!(
        "{nat}mod _ (φ : 𝔽) where\n  mutual\n    f : ℕ → ℕ\n    f zero = zero\n    f (suc n) = g n\n    g : ℕ → ℕ\n    g zero = zero\n    g (suc n) = f n\n"
    ));
}

/// One of a square's two dimensions on the left: an extension type's elements bind all their dimensions at once. The refusal says so, under the code that the elaborator has for that fact; what it advises,
/// all of them or none, is admitted both ways.
#[test]
fn some_of_a_squares_dimensions_on_the_left_are_told_all_or_none() {
    let head = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nsq : ℕ → (i j : 𝕀) → ℕ [ ]\n";
    let t = the_refusal(&format!(
        "{head}sq zero i = λ j. zero\nsq (suc n) i = λ j. n\n"
    ));
    assert_eq!(
        (t.code, &*t.kind),
        ("clause-binds-too-few-dimensions", "ExpectedFunctionType"),
        "{}",
        t.words
    );
    holds(
        &t.finding,
        "each clause writes 1 of the 2 dimension patterns",
    );
    holds(
        &t.advice,
        "write all 2 dimension patterns, or none and bind the dimensions on the right",
    );
    admitted(&format!("{head}sq zero i j = zero\nsq (suc n) i j = n\n"));
    admitted(&format!(
        "{head}sq zero = λ i j. zero\nsq (suc n) = λ i j. n\n"
    ));
}

/// A pattern at a type that is only SEALED: definitions are abstract by default, so an author meets this often. The refusal names the definition that the type is stuck on and says to unfold it, and
/// does not advise another order of the matches; with the line written the text is admitted (`tests::unfolding_help` holds the line that antt tries).
#[test]
fn a_pattern_at_a_type_that_is_only_sealed_is_told_what_to_unfold() {
    let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nNat : Type 0\nNat = ℕ\n\nTwo : Type 0\nTwo = ℕ × ℕ\n\nFun : Type 0\nFun = ℕ → ℕ\n\n";
    for (code, on, signature, clauses) in [
        (
            "match-on-no-data-type",
            "Nat",
            "pred : Nat → ℕ",
            "pred zero = zero\npred (suc n) = n",
        ),
        (
            "match-tuple-pattern-at-no-record",
            "Two",
            "fst : Two → ℕ",
            "fst (a , b) = a",
        ),
        (
            "pattern-at-no-function-type",
            "Fun",
            "more : ℕ → Fun",
            "more zero b = b\nmore (suc a) b = a",
        ),
        (
            "match-goal-is-no-function",
            "Fun",
            "bare : Fun",
            "bare = elim [ zero ↦ zero | suc n ↦ n ]",
        ),
    ] {
        let t = the_refusal(&format!("{data}{signature}\n{clauses}\n"));
        assert_eq!(t.code, code, "{}", t.words);
        holds(&t.words, &format!("{on}`, which does not unfold here"));
        assert!(
            !t.words.contains("match first on the argument"),
            "{}",
            t.words
        );
        admitted(&format!("{data}{signature}\nunfolding {on}\n{clauses}\n"));
    }
}

/// An implicit argument that a clause names twice, and one that the signature has not, are told as they are of a clause whose patterns are all names.
#[test]
fn an_implicit_that_a_clause_names_twice_is_told_so() {
    let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\n";
    let twice = the_refusal(&format!(
        "{data}f : {{A : Type 0}} → A → ℕ → A\nf {{A}} a {{A = B}} zero = a\nf {{A}} a {{A = B}} (suc n) = a\n"
    ));
    assert_eq!(twice.code, "implicit-named-again", "{}", twice.words);
    holds(
        &twice.words,
        "a pattern before this one already names `f`'s implicit `{A}`, and `f` has no further `{A}` before its next explicit argument",
    );
    // (so too of a constructor's implicit field)
    let field = the_refusal(&format!(
        "{data}data Vec : ℕ → Type 0 where\n  nil : Vec zero\n  cons : {{n : ℕ}} → ℕ → Vec n → Vec (suc n)\n\nh : {{k : ℕ}} → Vec k → ℕ\nh nil = zero\nh (cons {{n}} {{n = m}} x xs) = m\n"
    ));
    assert_eq!(field.code, "implicit-named-again", "{}", field.words);
    holds(
        &field.words,
        "a pattern before this one already names `cons`'s implicit `{n}`, and `cons` has no further `{n}`",
    );
    assert!(
        !field.words.contains("has no implicit field called"),
        "{}",
        field.words
    );
    let none = the_refusal(&format!(
        "{data}g : {{A : Type 0}} → A → ℕ → A\ng {{C = B}} a zero = a\ng {{C = B}} a (suc n) = a\n"
    ));
    assert_eq!(none.code, "pattern-names-no-implicit", "{}", none.words);
    holds(
        &none.words,
        "the signature has no implicit `C` at this position",
    );
}

/// Where a match waits for something that is left open, the advice is the edit that decides THAT: a hole is filled, an implicit argument given by its name, and of a term that waits for its type what
/// is written out is what the term waits for, the term itself being written already.
#[test]
fn a_match_that_waits_says_what_decides_what_it_waits_for() {
    let hole = the_refusal(
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

data Vec (A : Type 0) : ℕ → Type 0 where
  vnil : Vec A zero
  vcons : {n : ℕ} → A → Vec A n → Vec A (suc n)

abbrev h5 : (m : ℕ) → Vec ℕ ? → ℕ
h5 m vnil = zero
h5 m (vcons y ys) = y
"#,
    );
    assert_eq!(
        hole.code, "match-needs-what-is-still-open",
        "{}",
        hole.words
    );
    holds(&hole.advice, "fill the hole at ");
    let implicit = the_refusal(
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

data AtN : ℕ → Type 0 where
  hereN : (v : ℕ) → AtN v

abbrev mkN : {v : ℕ} → AtN v
mkN {v} = hereN v

abbrev k : ℕ
k = let a = mkN in elim a [ hereN v ↦ zero ]
"#,
    );
    assert_eq!(
        implicit.code, "match-needs-what-is-still-open",
        "{}",
        implicit.words
    );
    holds(&implicit.advice, "{v = …}");
    for t in [&hole, &implicit] {
        assert!(
            !t.words.contains("write the type or the argument that"),
            "{}",
            t.words
        );
    }
}

/// A face's refusal stands at the FIRST clause of the path constructor's case. Where a later argument is matched beneath the cube, the clause that gives the value is another: the sentence and the advice
/// say which by its left-hand side.
#[test]
fn a_face_that_is_not_met_is_told_of_the_case_that_gives_the_value() {
    let t = the_refusal(
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

data S¹ : Type 0 where
  base : S¹
  loop : (i : 𝕀) → S¹ [ i = 0 ↦ base | i = 1 ↦ base ]

abbrev w : ℕ → S¹ → ℕ
w zero s = zero
w (suc x) base = zero
w (suc zero) (loop i) = zero
w (suc (suc n)) (loop i) = w n (loop i)
"#,
    );
    assert_eq!(t.code, "match-face-not-met", "{}", t.words);
    holds(
        &t.finding,
        "on the face `i = 0` the case `w (suc (suc n)) (loop i)` gives ",
    );
    holds(
        &t.advice,
        "make the case `w (suc (suc n)) (loop i)` compute to the wanted value on the face `i = 0`",
    );
    // (Where a value shows the record of the recursion's hypotheses, nobody is told to name it on the left: no text can.)
    if t.finding.contains("`H ") {
        holds(
            &t.words,
            "(`H` holds what the recursion gives at the smaller parts of its argument",
        );
    }
    assert!(!t.words.contains("name it there first"), "{}", t.words);
}

/// An `elim n [ … ]` with no motive leaves the type that is expected as it is in every case (12.3). Where that type names `n`, a mismatch in a case's body is told with an aside that says so and what to write;
/// both remedies are admitted. The refusal itself is as it was; and where the type does not name `n`, nothing is added.
#[test]
fn a_mismatch_in_a_case_whose_goal_names_what_is_matched_on_says_so() {
    let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata Opt (A : Type 0) : Type 0 where\n  none : Opt A\n  some : A → Opt A\ndata Eq (a : ℕ) : ℕ → Type 0 where\n  refl : Eq a a\n\n";
    let signature = "is-zero : (n : ℕ) → Opt (Eq n zero)\n";
    let t = the_refusal(&format!(
        "{data}{signature}is-zero n = elim n [ zero ↦ some refl | suc m ↦ none ]\n"
    ));
    assert_eq!(t.kind, "TypeMismatch", "{}", t.words);
    holds(&t.words, "this `refl` lands at index `n`");
    holds(
        &t.words,
        "(The type that is expected here names `n`, which this `elim n [ … ]` matches on. With no motive that type stays as it is in every case: `n` is not replaced by the case's constructor. Write the motive, `elim n as (λ k. …) [ … ]`, or match on `n` by clauses.)",
    );
    admitted(&format!(
        "{data}{signature}is-zero n = elim n as (λ k. Opt (Eq k zero)) [ zero ↦ some refl | suc m ↦ none ]\n"
    ));
    admitted(&format!(
        "{data}{signature}is-zero zero = some refl\nis-zero (suc m) = none\n"
    ));
    // (so too after a refusal of another kind: a constructor of another type, here; not after a name that nothing binds)
    let other = the_refusal(&format!(
        "{data}{signature}is-zero n = elim n [ zero ↦ zero | suc m ↦ none ]\n"
    ));
    assert_ne!(other.kind, "TypeMismatch", "{}", other.words);
    holds(
        &other.words,
        "(The type that is expected here names `n`, which this `elim n [ … ]` matches on.",
    );
    let unbound = the_refusal(&format!(
        "{data}{signature}is-zero n = elim n [ zero ↦ nowhere | suc m ↦ none ]\n"
    ));
    assert_eq!(unbound.kind, "Scope", "{}", unbound.words);
    assert!(
        !unbound.words.contains("With no motive"),
        "{}",
        unbound.words
    );
    let slip = the_refusal(&format!(
        "{data}slip : ℕ → Opt ℕ → Opt ℕ\nslip n o = elim n [ zero ↦ some o | suc m ↦ o ]\n"
    ));
    assert_eq!(slip.kind, "TypeMismatch", "{}", slip.words);
    assert!(!slip.words.contains("With no motive"), "{}", slip.words);
}

/// A motive that leaves out the indices of the scrutinee's type is told what a motive binds, and the remedy is admitted.
#[test]
fn a_motive_that_is_short_of_an_index_is_told_what_a_motive_binds() {
    let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata Fin : ℕ → Type 0 where\n  fz : (n : ℕ) → Fin (suc n)\ndata Le : ℕ → ℕ → Type 0 where\n  le : (n : ℕ) → Le n n\n\n";
    let fin = |motive: &str| {
        format!("{data}f : (n : ℕ) → Fin n → ℕ\nf n x = elim x as ({motive}) [ fz k ↦ k ]\n")
    };
    let le = |motive: &str| {
        format!("{data}f : (n : ℕ) → Le n n → ℕ\nf n x = elim x as ({motive}) [ le k ↦ k ]\n")
    };
    for (short, aside, whole) in [
        (
            fin("λ y. ℕ"),
            "has 1 index. A motive binds the indices first, then the value: `as (λ i x. …)`.)",
            fin("λ i x. ℕ"),
        ),
        (fin("λ y. Id (Fin n) y y"), "has 1 index.", fin("λ i x. ℕ")),
        (
            le("λ j. λ y. ℕ"),
            "has 2 indices. A motive binds the indices first, then the value: `as (λ i1 i2 x. …)`.)",
            le("λ i1 i2 x. ℕ"),
        ),
    ] {
        let t = the_refusal(&short);
        assert_eq!(t.kind, "TypeMismatch", "{}", t.words);
        holds(&t.words, aside);
        admitted(&whole);
    }
    for other in [
        "λ i y. n",
        "λ y. nowhere",
        "λ i. elim i [ zero ↦ λ y. n | suc m ↦ λ y. ℕ ]",
    ] {
        let slip = the_refusal(&fin(other));
        assert!(!slip.words.contains("A motive binds"), "{}", slip.words);
    }
}

/// Where the place at which no exact split is lies within an argument's pattern, it is said so: the function has one argument, and no "argument 2".
#[test]
fn a_place_within_a_pattern_is_not_called_an_argument() {
    let t = the_refusal(
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nfirst : ℕ × ℕ → ℕ\nfirst (zero , n) = n\nfirst ((a , b) , n) = a\n",
    );
    assert_eq!(t.code, "match-not-exact-split", "{}", t.words);
    holds(
        &t.finding,
        "at component 1 of the tuple at argument 1 clause 1 has a constructor and clause 2 has a tuple or a record's pattern",
    );
    holds(
        &t.advice,
        "write the kind of pattern that the type at component 1 of the tuple at argument 1 takes",
    );
}

/// An `unfold … in` around a recursive call whose smaller argument fits only inside the form: the refusal names the call's result among
/// what it speaks of, and what it advises is admitted. (Where it fits outside the call is admitted as it stands: the form is lifted over it.)
#[test]
fn an_unfold_in_around_a_recursive_call_is_told_to_hand_the_result_in() {
    let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ninfixl 6 ◌+◌\n◌+◌ : ℕ → ℕ → ℕ\nzero + n = n\nsuc m + n = suc (m + n)\n\ndata V : ℕ → Type 0 where\n  nil : V zero\n  cons : (n : ℕ) → V n → V (suc n)\n\n";
    let r = format!("{data}r : (n : ℕ) → V n → ℕ\nr zero nil = zero\n");
    let t = the_refusal(&format!(
        "{r}r (suc n) (cons _ v) = unfold ◌+◌ in r (zero + n) v\n"
    ));
    assert_eq!(t.kind, "NotYetSupported", "{}", t.words);
    holds(&t.words, "the result of a recursive call");
    admitted(&format!(
        "{r}r (suc n) (cons _ v) = go (r n v)\n  where\n    go : ℕ → ℕ\n    go k = unfold ◌+◌ in (zero + k)\n"
    ));
    admitted(&format!(
        "{data}r : ℕ → ℕ → ℕ\nr zero = λ m. m\nr (suc n) = unfold ◌+◌ in λ m. zero + r n m\n"
    ));
    admitted(&format!(
        "{data}r : ℕ → ℕ\nr zero = zero\nr (suc n) = unfold ◌+◌ in (zero + r n)\n"
    ));
}

/// A clause whose body is `elim b [ ]` at a type that is no data type there is refused at the `elim`; the `unfolding` line is admitted where the refusal says, in a `mutual` block too.
#[test]
fn an_elim_of_no_case_at_no_data_type_is_refused_at_the_elim() {
    let data = format!("{NAT}Shut : Type 0\nShut = ⊥\n");
    for (before, after) in [
        ("c : Shut → ℕ\n", "c b = elim b [ ]\n"),
        (
            "c : ℕ → Shut → ℕ\n",
            "c zero b = zero\nc (suc n) b = elim b [ ]\n",
        ),
        (
            "mutual\n  ",
            "c : ℕ → Shut → ℕ\n  c zero b = elim b [ ]\n  c (suc n) b = d n\n  d : ℕ → ℕ\n  d zero = zero\n  d (suc n) = d n\n",
        ),
    ] {
        let text = format!("{data}{before}{after}");
        let t = the_refusal(&text);
        assert_eq!(t.code, "match-on-no-data-type", "{}", t.words);
        assert!(text[t.span.0 as usize..].starts_with("elim b"), "{text}");
        holds(
            &t.words,
            "on an `unfolding` line under this declaration's signature (in a `mutual` block: first inside the block; ",
        );
        let (_, indent) = before.rsplit_once('\n').expect("a line ends");
        admitted(&format!("{data}{before}unfolding Shut\n{indent}{after}"));
    }
    let text = format!("{NAT}c : (ℕ → ℕ) → ℕ\nc b = elim b [ ]\n");
    let t = the_refusal(&text);
    assert!(text[t.span.0 as usize..].starts_with("elim b"), "{text}");
}

/// Beneath a path constructor's split the calls are read against deep patterns. Under an overloaded name that does not double with each level: no step limit would end it.
#[test]
fn deep_patterns_under_an_overloaded_name_are_read_once_beneath_a_path_constructor() {
    let sucs = |k: usize, x: &str| format!("{}{x}{}", "(suc ".repeat(k), ")".repeat(k));
    let mut text = format!(
        "{NAT}data Od : Type 0 where\n  suc : Od → Od\ndata H : Type 0 where\n  pt : ℕ → H\n  seg : (n : ℕ) (i : 𝕀) → H [ i = 0 ↦ pt n | i = 1 ↦ pt n ]\nmutual\n  data T : Type 0 where\n    t0 : T\n    t1 : T → T\n  data U : Type 0 where\n    u : T → U\nf : H → T → ℕ\n"
    );
    for k in 0..30 {
        let small = sucs(k, "zero");
        text += &format!("f (pt {small}) t = zero\nf (seg {small} i) t = zero\n");
    }
    let n = sucs(30, "n");
    for h in [format!("(pt {n})"), format!("(seg {n} i)")] {
        text += &format!("f {h} t0 = zero\nf {h} (t1 t) = f {h} t\n");
    }
    admitted(&text);
}

/// A pattern on a field that the index equations make one with an earlier argument is a match on that argument. The call's text does descend there, and the refusal does not deny it; what it advises is
/// admitted.
#[test]
fn a_call_that_descends_where_the_equations_have_decided_is_told_where_to_write_the_pattern() {
    let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata Vec : ℕ → Type 0 where\n  nil : Vec zero\n  cons : {n : ℕ} → ℕ → Vec n → Vec (suc n)\ndata S : (n : ℕ) → Vec n → Type 0 where\n  mk : {n : ℕ} → (v : Vec n) → S n v\n\ng : (n : ℕ) → (w : Vec n) → S n w → ℕ\n";
    let t = the_refusal(&format!(
        "{data}g n w (mk nil) = zero\ng n w (mk (cons {{n = k}} x xs)) = suc (g k xs (mk xs))\n"
    ));
    assert_eq!(t.code, "match-not-structural", "{}", t.words);
    assert!(
        !t.finding
            .contains("at no argument is what it passes a proper part"),
        "{}",
        t.words
    );
    holds(
        &t.finding,
        "What it passes at field 1 of `mk` at argument 3 is a proper part of the pattern there; but the index equations decide what stands there, so that pattern is a match on another argument, argument 2",
    );
    holds(
        &t.advice,
        "write the pattern that stands at field 1 of `mk` at argument 3 at argument 2 as well",
    );
    admitted(&format!(
        "{data}g n nil (mk nil) = zero\ng n (cons {{n = k}} x xs) (mk (cons y ys)) = suc (g k xs (mk xs))\n"
    ));
}

/// A call leaves out the implicit argument on which the function recurses, and nothing forces it: the advice shows what to write, and with it the text is admitted.
#[test]
fn a_call_that_leaves_out_the_implicit_argument_that_gets_smaller_is_told_what_to_write() {
    let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata P : ℕ → Type 0 where\n  p : (n : ℕ) → P n\nign : {k : ℕ} → P k → ℕ\nign q = zero\n\nrep : {n : ℕ} → P n\nrep {n = zero} = p zero\nrep {n = suc n} = let u = ign ";
    let t = the_refusal(&format!("{data}rep in p (suc n)\n"));
    assert_eq!(t.code, "match-not-structural", "{}", t.words);
    holds(
        &t.advice,
        "write the implicit argument that gets smaller at the call, set to a part of its pattern: `rep {n = …}`",
    );
    admitted(&format!("{data}(rep {{n = n}}) in p (suc n)\n"));
}

/// A function whose whole body is `elim [ … ]` has no pattern of its own: a call of itself in a case is told so, and is not told to write "the pattern's own variable", which it does. Both remedies
/// are admitted.
#[test]
fn a_function_whose_body_is_an_elim_calls_itself_through_a_named_hypothesis() {
    let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndouble : ℕ → ℕ\n";
    let t = the_refusal(&format!(
        "{data}double = elim [ zero ↦ zero | suc n ↦ suc (suc (double n)) ]\n"
    ));
    assert_eq!(t.code, "match-not-structural", "{}", t.words);
    holds(&t.finding, "the function's clause writes no pattern");
    holds(
        &t.advice,
        "write the function by clauses that match on the argument that gets smaller; or, if its body is an `elim [ … ]`, name the hypothesis in the case, `(r → h)`, and write `h` for the call",
    );
    admitted(&format!(
        "{data}double = elim [ zero ↦ zero | suc (n → h) ↦ suc (suc h) ]\n"
    ));
    admitted(&format!(
        "{data}double zero = zero\ndouble (suc n) = suc (suc (double n))\n"
    ));
    // (no `elim` stands in this body, and none is spoken of but under an "if")
    let plain = the_refusal(&format!("{data}double = λ n. double n\n"));
    if plain.code == "match-not-structural" {
        holds(&plain.finding, "the function's clause writes no pattern");
        assert!(!plain.finding.contains("elim"), "{}", plain.words);
    }
}

/// Where a value holds a hypothesis of the recursion, the refusal shows the recursive call on the field. Nobody is told to name it.
#[test]
fn a_hypothesis_in_a_faces_refusal_is_shown_as_the_recursive_call() {
    let t = the_refusal(
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata T : Type 0 where\n  leaf : T\n  node : T → T\n  tp : (t : T) (i : 𝕀) → T [ i = 0 ↦ node t | i = 1 ↦ leaf ]\n\ng : T → ℕ\ng leaf = zero\ng (node t) = g t\ng (tp t i) = zero\n",
    );
    assert_eq!(t.code, "match-face-not-met", "{}", t.words);
    holds(
        &t.finding,
        "on the face `i = 0` the case `g (tp t i)` gives `0`, where `g t` is wanted",
    );
    assert!(!t.words.contains("name it there first"), "{}", t.words);
}

/// A path constructor's case that is matched at a fixed index carries the proofs of its index equations, and what is compared at its faces is printed as that machinery. The refusal also says what the two are
/// with those proofs put to `refl`, in the clause's own variables.
#[test]
fn a_faces_refusal_under_index_equations_says_the_two_in_plain_terms() {
    let t = the_refusal(
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
data Bool : Type 0 where
  true false : Bool
data D : Bool → Type 0 where
  dt : D true
  df : ℕ → D false
  dl : (n : ℕ) (i : 𝕀) → D false [ i = 0 ↦ df n | i = 1 ↦ df n ]

abbrev pW : D false → ℕ
pW (df n) = suc n
pW (dl n i) = suc n

abbrev p : D false → ℕ
p (df n) = suc n
p (dl n i) = n
"#,
    );
    assert_eq!(t.code, "match-face-not-met", "{}", t.words);
    holds(
        &t.finding,
        "In plain terms: on that face what is written computes to `n`, and there it must be `suc n` (both taken with this match's index equations proved by `refl`)",
    );
    // (they are two values, told in the order of the sentence: what is found, then what is required)
    holds(
        &t.words,
        "as printed, the two values differ only where one has `n` (found)",
    );
    assert!(!t.words.contains("the two types"), "{}", t.words);
    // (the proof on which the two as quoted are stuck is said to be one, and nobody is told to name it)
    holds(
        &t.finding,
        "is the proof of an index equation of this match)",
    );
    assert!(!t.words.contains("name it there first"), "{}", t.words);
}

/// At a fixed index the equations bind a recursive field and its hypothesis again; a face's refusal still shows the call, and in an `elim` the field by its name.
#[test]
fn a_faces_refusal_at_a_fixed_index_shows_the_recursive_call() {
    let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata T : ℕ → Type 0 where\n  a : (n : ℕ) → T n\n  w : (n : ℕ) → T n → T n\n  p : (n : ℕ) (x : T n) (i : 𝕀) → T n [ i = 0 ↦ w n x | i = 1 ↦ x ]\n\nf : T zero → ℕ\n";
    let t = the_refusal(&format!(
        "{data}f (a k) = k\nf (w k x) = suc (f x)\nf (p k x i) = suc (f x)\n"
    ));
    holds(&t.words, "gives `suc (f x)`, where `f x` is wanted");
    let t = the_refusal(&format!(
        "{data}f t = elim t [ a k ↦ k | w k (x → h) ↦ suc h | p k (x → h) i ↦ suc h ]\n"
    ));
    holds(&t.words, "is the induction hypothesis of `x`");
    assert!(!t.words.contains("is not in scope here"), "{}", t.words);
}

/// Where a face shows a dimension that the clause writes as `_`, the refusal says where the text binds it, and to write a name there. A dimension is never implicit: `{name = …}` is not advised. With
/// the dimension named nothing of the kind is said.
#[test]
fn a_face_that_shows_a_dimension_which_the_clause_writes_as_a_blank_says_where() {
    let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata S¹ : Type 0 where\n  base : S¹\n  loop : (i : 𝕀) → S¹ [ i = 0 ↦ base | i = 1 ↦ base ]\n\np : S¹ → ℕ → ℕ\np base n = n\n";
    let t = the_refusal(&format!("{data}p (loop _) i = suc i\n"));
    assert_eq!(t.code, "match-face-not-met", "{}", t.words);
    holds(
        &t.words,
        "the text binds it as `_`, at 10:9; write a name there first",
    );
    assert!(!t.words.contains("{name = …}"), "{}", t.words);
    // (nor of a dimension that a case of an `elim` expression writes)
    let in_an_elim = the_refusal(&format!(
        "{data}p (loop j) n = n\n\nq : ℕ → S¹ → ℕ\nq = elim [ zero ↦ λ _. zero | suc (n → hn) ↦ elim [ base ↦ hn base | loop i ↦ suc zero ] ]\n"
    ));
    assert_eq!(
        in_an_elim.code, "match-face-not-met",
        "{}",
        in_an_elim.words
    );
    assert!(
        !in_an_elim.words.contains("`i` is not in scope here"),
        "{}",
        in_an_elim.words
    );
    let named = the_refusal(&format!("{data}p (loop j) i = suc i\n"));
    holds(
        &named.finding,
        "on the face `j = 0` the case `p (loop j) i` gives `suc i`, where `i` is wanted",
    );
    assert!(
        !named.words.contains("not in scope here"),
        "{}",
        named.words
    );
}

/// Only a value whose every form is known to print as it is written is said in plain terms without a remark: of any other the sentence says that the notation is antt's.
#[test]
fn the_plain_sentence_remarks_on_a_value_that_is_not_vouched_for_as_source() {
    let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata Bool : Type 0 where\n  true false : Bool\ndata D : Bool → Type 0 where\n  dt : D true\n  df : ℕ → D false\n  dl : (n : ℕ) (i : 𝕀) → D false [ i = 0 ↦ df n | i = 1 ↦ df n ]\nabbrev idf : {A : Type 0} → A → A\nidf a = a\n\n";
    let remark = "proved by `refl`; the value is in the notation antt prints, which is not always source syntax)";
    // (an item with an implicit argument, which is left out of the print; a tuple)
    let implicit = the_refusal(&format!(
        "{data}f : (ℕ → ℕ) → D false → ℕ\nf g (df n) = idf (g n)\nf g (dl n i) = n\n"
    ));
    holds(&implicit.finding, remark);
    let tuple = the_refusal(&format!(
        "{data}t : D false → ℕ × ℕ\nt (df n) = (n , n)\nt (dl n i) = (n , zero)\n"
    ));
    holds(&tuple.finding, remark);
    // (a bound variable takes no implicit argument: applied, it prints as it is written)
    let variable = the_refusal(&format!(
        "{data}v : (ℕ → ℕ) → D false → ℕ\nv g (df n) = g n\nv g (dl n i) = n\n"
    ));
    holds(
        &variable.finding,
        "there it must be `g n` (both taken with this match's index equations proved by `refl`)",
    );
}

/// A face's refusal of a function by clauses stands at the BODY of the clause that makes the case, where one clause does: there its variables are in scope, and a hole shows the goal. Beneath a later
/// EARLIER argument's match that is the clause of the case in the sentence, and not the first clause of the path constructor's. Where several clauses make the case, the refusal stands where the compiler
/// put it.
#[test]
fn a_faces_refusal_stands_at_the_body_of_the_clause_that_makes_the_case() {
    let at = |text: &str| {
        let t = the_refusal(text);
        assert_eq!(t.code, "match-face-not-met", "{}", t.words);
        text[t.span.0 as usize..t.span.1 as usize].to_string()
    };
    assert_eq!(
        at(r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
data Bool : Type 0 where
  true false : Bool
data D : Bool → Type 0 where
  dt : D true
  df : ℕ → D false
  dl : (n : ℕ) (i : 𝕀) → D false [ i = 0 ↦ df n | i = 1 ↦ df n ]

abbrev pW : D false → ℕ
pW (df n) = suc n
pW (dl n i) = suc n

abbrev p : D false → ℕ
p (df n) = suc n
p (dl n i) = n
"#),
        "n"
    );
    // (the case is `w (suc (suc n)) (loop i)`, the fourth clause's; the first clause for `loop` is the third)
    assert_eq!(
        at(r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ

data S¹ : Type 0 where
  base : S¹
  loop : (i : 𝕀) → S¹ [ i = 0 ↦ base | i = 1 ↦ base ]

abbrev w : ℕ → S¹ → ℕ
w zero s = zero
w (suc x) base = zero
w (suc zero) (loop i) = zero
w (suc (suc n)) (loop i) = w n (loop i)
"#),
        // (an application's span ends with its last argument's, which has no parenthesis of its own: so for every refusal that stands at such a term)
        "w n (loop i"
    );
    // (Matched AFTER the path constructor, the second argument is split beneath the cube: the case that is held to its faces is `f (loop i) _`, which two clauses make. It has no one body: the refusal stands
    // where the compiler put it, at the first of them, whole.)
    let later = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata S¹ : Type 0 where\n  base : S¹\n  loop : (i : 𝕀) → S¹ [ i = 0 ↦ base | i = 1 ↦ base ]\n\nf : S¹ → ℕ → ℕ\nf base zero = zero\nf base (suc n) = zero\nf (loop i) zero = zero\nf (loop i) (suc n) = suc (suc zero)\n";
    assert_eq!(at(later), "f (loop i) zero = zero");
}

/// All of one message goes by one naming: the face, the case and the values call the dimension as the author does, also where the cube has been bound again since the label was made.
#[test]
fn a_faces_refusal_calls_the_dimension_as_the_author_does() {
    let t = the_refusal(
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
data Fin : ℕ → Type 0 where
  fz : {n : ℕ} → Fin (suc n)
  fs : {n : ℕ} → Fin n → Fin (suc n)
data S¹ : Type 0 where
  base : S¹
  loop : (i : 𝕀) → S¹ [ i = 0 ↦ base | i = 1 ↦ base ]
data Susp (A : Type 0) : Type 0 where
  north south : Susp A
  merid : (a : A) (i : 𝕀) → Susp A [ i = 0 ↦ north | i = 1 ↦ south ]
data D : Type 0 where
  d0 d1 : D
  dl : (x : Fin (suc (suc zero))) (i : 𝕀) → D [ i = 0 ↦ d0 | i = 1 ↦ d0 ]
data P : Type 0 where
  p0 p1 : P
  pp : (i : 𝕀) → P [ i = 0 ↦ p0 | i = 1 ↦ p0 ]
  pq : (i : 𝕀) → P [ i = 0 ↦ p0 | i = 1 ↦ p1 ]
abbrev g2 : D → P
g2 d0 = p0
g2 d1 = p1
g2 (dl fz i) = pp i
g2 (dl (fs fz) i) = pq i
"#,
    );
    assert_eq!(t.code, "match-face-not-met", "{}", t.words);
    holds(&t.finding, "on the face `i = 1` the case `g2 (dl (fs ");
    holds(&t.finding, ") i)` gives ");
}

/// Under a written motive a case's label holds the constructor's fields and not the constructor: the case is said as the text writes it.
#[test]
fn a_case_under_a_written_motive_is_said_under_its_constructor() {
    let t = the_refusal(
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
data Bool : Type 0 where
  true false : Bool
data J : Type 0 where
  ja jb : J
  jp : (i : 𝕀) → J [ i = 0 ↦ ja | i = 1 ↦ jb ]
data IB : ℕ → Type 0 where
  ibz : IB zero
  ibs : (n : ℕ) (b : Bool) → IB (suc n)
  ibp : (n : ℕ) (b : Bool) (i : 𝕀) → IB (suc n) [ i = 0 ↦ ibs n b | i = 1 ↦ ibs n b ]
abbrev w4 : (n : ℕ) → IB n → J
w4 n x = elim x as (λ _ _. J) [ ibz ↦ ja | ibs m b ↦ ja | ibp m true i ↦ jp i | ibp m false i ↦ ja ]
"#,
    );
    assert_eq!(t.code, "match-face-not-met", "{}", t.words);
    holds(&t.finding, "on the face `i = 1` the case `ibp ");
    holds(&t.finding, " true i` gives `jb`, where `ja` is wanted");
}

// ---------------------------------------------------------------- whose a refusal is

/// A refusal that lies in one member's clause is that member's, also where it is made after every body is read; and the clause's names are in scope there.
#[test]
fn a_refusal_in_a_mutual_block_is_filed_on_the_function_in_whose_clause_it_lies() {
    let t = the_refusal(
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
mutual
  data XA : Type 0 where
    a0 : ℕ → XA
    ap : (k : ℕ) (i : 𝕀) → XA [ i = 0 ↦ a0 k | i = 1 ↦ a0 k ]
  data XB : Type 0 where
    b0 : XA → XB
    bq : (k : ℕ) (i j : 𝕀) → XB [ i = 0 ↦ b0 (ap k j) | i = 1 ↦ b0 (ap k j) | j = 0 ↦ b0 (a0 k) | j = 1 ↦ b0 (a0 k) ]
  data XC : Type 0 where
    c0 : XB → XC
    cp : (k : ℕ) (i : 𝕀) → XC [ i = 0 ↦ c0 (bq k i i) | i = 1 ↦ c0 (b0 (a0 k)) ]
abbrev mutual
  hb : XB → ℕ
  hb (b0 x) = ha x
  hb (bq k i j) = k
  hc : XC → ℕ
  hc (c0 y) = hb y
  hc (cp k i) = suc k
  ha : XA → ℕ
  ha (a0 k) = k
  ha (ap k i) = k
"#,
    );
    assert_eq!((&*t.declaration, t.code), ("hc", "match-face-not-met"));
    holds(&t.finding, "` gives `suc k`, where `k` is wanted");
    assert!(!t.finding.contains("not in scope"), "{}", t.finding);
}

/// A pattern that does not fit the type of its argument is refused in a `mutual` block as in a function on its own: under the same code, at the pattern, in its function. The block may go by
/// the eliminators or by a memo, on one type or on two, and the slip may stand beside all the cases or in place of one.
#[test]
fn a_slip_in_a_pattern_is_told_in_a_mutual_block_as_in_a_lone_function() {
    let others = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata W : Type 0 where\n  w0 : W\n  ws : W → W\n  wn : ℕ → W\npattern abbrev none : W\nnone = w0\n";
    let sorts = "mutual\n  data T : Type 0 where\n    t0 : T\n    ts : U → T\n  data U : Type 0 where\n    u0 : U\n    us : T → U\n";
    let circle =
        "  data C : Type 0 where\n    pt : C\n    lp : (i : 𝕀) → C [ i = 0 ↦ pt | i = 1 ↦ pt ]\n";
    let vectors = "data V : ℕ → Type 0 where\n  v0 : V zero\n  vs : {k : ℕ} → V k → V (suc k)\n";
    let with_a_circle = format!("{sorts}{circle}");
    // the declarations; then for `g`, and for `f`, the type and its two constructors
    let types = [
        ("", ["ℕ", "zero", "suc"], ["ℕ", "zero", "suc"]),
        (sorts, ["T", "t0", "ts"], ["U", "u0", "us"]),
        (&*with_a_circle, ["T", "t0", "ts"], ["U", "u0", "us"]),
        (vectors, ["V k", "v0", "vs"], ["V k", "v0", "vs"]),
    ];
    for (data, [ty, base, step], [its_ty, its_base, its_step]) in types {
        let index = if ty == "V k" { "{k : ℕ} → " } else { "" };
        let (too_many, unknown) = (format!("{step} n m"), format!("{step} {{no = m}} n"));
        let slips = ["w0", "ws n", "wn n", "none", step, &too_many, &unknown];
        for (slip, in_place_of_a_case) in slips.iter().flat_map(|s| [(s, false), (s, true)]) {
            let g = |indent: &str, call: &str| {
                let body = if slip.contains(" n") { call } else { "zero" };
                let first = format!("{indent}g a {base} = a\n");
                let first = if in_place_of_a_case { "" } else { &first };
                format!(
                    "{indent}g : {index}ℕ → {ty} → ℕ\n{first}{indent}g a ({slip}) = {body}\n{indent}g a ({step} n) = {call}\n"
                )
            };
            let lone = the_refusal(&format!("{others}{data}{}", g("", "zero")));
            let block = format!(
                "{others}{data}mutual\n  f : {index}ℕ → {its_ty} → ℕ\n  f a {its_base} = a\n  f a ({its_step} n) = g a n\n{}",
                g("  ", "f a n")
            );
            let t = the_refusal(&block);
            assert_eq!((&*t.declaration, t.code), ("g", lone.code), "{block}");
            let pattern = block.find(&format!("({slip})")).expect("it is there") as u32;
            let within = pattern < t.span.0 && t.span.1 <= pattern + 1 + slip.len() as u32;
            assert!(within, "{block}\n{}", t.words);
        }
    }
}

/// A call that changes a field which it leaves out is told which field to write, in terms that are well typed; and what it is told to write is admitted.
#[test]
fn a_call_that_changes_a_field_which_it_leaves_out_is_told_to_write_it() {
    let text = |field: &str| {
        format!(
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata F : ℕ → Type 0 where\n  f : (n : ℕ) → F n\ndata St : Type 0 where\n  mk : {{n : ℕ}} → F n → ℕ → St\nrun : St → ℕ\nrun (mk {{n}} x zero) = n\nrun (mk {{n}} x (suc k)) = run (mk {field}(f (suc n)) k)\n"
        )
    };
    let t = the_refusal(&text(""));
    holds(
        &t.finding,
        "it passes `suc n`, where `n` is wanted (at type `ℕ`)",
    );
    holds(
        &t.advice,
        "write the implicit field `n` of `mk` at argument 1 out at the call, as `{n = suc n}`",
    );
    admitted(&text("{n = suc n} "));
}

/// A refusal counts the clauses of the function that it names, and not those of the whole block.
#[test]
fn the_clauses_of_a_function_in_a_mutual_block_are_counted_from_its_first() {
    let t = the_refusal(
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\nmutual\n  f : ℕ → ℕ\n  f zero = zero\n  f (suc n) = g n\n  g : ℕ → ℕ\n  g zero = zero\n  g (suc n) = f n\n  g k = k\n",
    );
    assert_eq!(t.declaration, "g");
    holds(&t.advice, "take clause 3 out");
}

/// In an `elim` expression, as in clauses: a face's refusal stands at the body of the one case that gives the value, and speaks of the case's fields and dimensions by the names that the case
/// gives them.
#[test]
fn in_an_elim_a_faces_refusal_stands_at_the_cases_body_and_goes_by_its_names() {
    let nat = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\n";
    let circle = format!(
        "{nat}data S¹ : Type 0 where\n  base : S¹\n  loop : (i : 𝕀) → S¹ [ i = 0 ↦ base | i = 1 ↦ base ]\n\nparity : S¹ → ℕ\nparity = elim [ base ↦ zero | loop i ↦ suc zero ]\n"
    );
    let t = the_refusal(&circle);
    assert_eq!(t.code, "match-face-not-met", "{}", t.words);
    assert_eq!(&circle[t.span.0 as usize..t.span.1 as usize], "suc zero");
    let line = format!(
        "{nat}data Sq : Type 0 where\n  pt : ℕ → Sq\n  ln : (n : ℕ) (i : 𝕀) → Sq [ i = 0 ↦ pt n | i = 1 ↦ pt (suc n) ]\n\ng : Sq → ℕ\ng s = elim s [ pt k ↦ k | ln m j ↦ m ]\n"
    );
    let t = the_refusal(&line);
    assert_eq!(t.code, "match-face-not-met", "{}", t.words);
    // (the last `m` of the text: the case's body)
    assert_eq!(
        t.span.0 as usize,
        line.rfind('m').expect("it is there"),
        "{}",
        t.words
    );
    holds(
        &t.finding,
        "on the face `j = 1` the case `ln m j` gives `m`, where `suc m` is wanted",
    );
}

/// A face is checked above the node that takes a later argument's tuple apart. The refusal speaks of that argument as the clause writes it, by the names of the tuple's parts, and by no name that
/// antt makes up; so nothing that it shows is out of scope where it stands, at the clause's body.
#[test]
fn a_faces_refusal_shows_a_tuple_pattern_by_its_names() {
    let text = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata D : Type 0 where\n  d0 : D\n  dl : (n : ℕ) (i : 𝕀) → D [ i = 0 ↦ d0 | i = 1 ↦ d0 ]\n\nf : D → ℕ × ℕ → ℕ\nf d0 (a , b) = a\nf (dl n i) (a , b) = suc a\n";
    let t = the_refusal(text);
    assert_eq!(t.code, "match-face-not-met", "{}", t.words);
    assert_eq!(&text[t.span.0 as usize..t.span.1 as usize], "suc a");
    holds(
        &t.finding,
        "on the face `i = 0` the case `f (dl n i) (a , b)` gives `suc a`, where `a` is wanted",
    );
    assert!(!t.words.contains("not in scope"), "{}", t.words);
}

/// Under a written motive each case is a match of its own, whose columns are the constructor's fields and dimensions. There too a face's refusal stands at the case's body and goes by the case's
/// names. And a dimension that a case writes as `_` is told of as in clauses: where the text binds it.
#[test]
fn so_under_a_written_motive_and_of_a_dimension_that_a_case_writes_as_a_blank() {
    let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata Sq : Type 0 where\n  pt : ℕ → Sq\n  ln : (n : ℕ) (i : 𝕀) → Sq [ i = 0 ↦ pt n | i = 1 ↦ pt (suc n) ]\n\n";
    let text = format!("{data}g : Sq → ℕ\ng s = elim s as (λ _. ℕ) [ pt k ↦ k | ln m j ↦ m ]\n");
    let t = the_refusal(&text);
    assert_eq!(t.code, "match-face-not-met", "{}", t.words);
    assert_eq!(
        t.span.0 as usize,
        text.rfind('m').expect("it is there"),
        "{}",
        t.words
    );
    holds(
        &t.finding,
        "on the face `j = 1` the case `ln m j` gives `m`, where `suc m` is wanted",
    );
    assert!(!t.words.contains("not in scope"), "{}", t.words);
    let t = the_refusal(&format!(
        "{data}g : Sq → ℕ\ng = elim [ pt k ↦ k | ln m _ ↦ m ]\n"
    ));
    assert_eq!(t.code, "match-face-not-met", "{}", t.words);
    holds(
        &t.words,
        "the text binds it as `_`, at 10:28; write a name there first",
    );
}

/// What stands in a case of an `elim` is no argument of a function: it is not called "argument 2".
#[test]
fn a_field_of_a_case_is_not_called_an_argument() {
    let t = the_refusal(
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata N : Type 0 where\n  lf : N\n  np : (c : ℕ) (i : 𝕀) → N [ i = 0 ↦ lf | i = 1 ↦ lf ]\n\na : N → ℕ\na x = elim x as (λ _. ℕ) [ lf ↦ zero | np c (i , j) ↦ zero ]\n",
    );
    assert_eq!(t.code, "match-pattern-at-a-dimension", "{}", t.words);
    holds(
        &t.finding,
        "a constructor, tuple or record pattern cannot stand at `i`: it is a dimension, which a pattern binds and does not match",
    );
    holds(&t.advice, "write a variable or `_` for the dimension `i`");
    assert!(!t.words.contains("argument"), "{}", t.words);
}

/// `(r → h)` at a field that has no hypothesis to name: the field goes by the name `r` that the text gives it, and by none that antt makes up.
#[test]
fn a_field_whose_hypothesis_cannot_be_named_goes_by_the_texts_name() {
    let nat = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\n";
    let t = the_refusal(&format!(
        "{nat}data L : Type 0 where\n  nil : L\n  cons : ℕ → L → L\n\nf : L → ℕ\nf = elim [ nil ↦ zero | cons (a → h) t ↦ h ]\n"
    ));
    assert_eq!(
        t.code, "match-hypothesis-of-no-recursive-field",
        "{}",
        t.words
    );
    holds(
        &t.finding,
        "`h` names the hypothesis of `a`, which is no recursive field",
    );
    let t = the_refusal(&format!(
        "{nat}mutual\n  data Tree : Type 0 where\n    leaf : ℕ → Tree\n    node : Forest → Tree\n\n  data Forest : Type 0 where\n    nil : Forest\n    cons : Tree → Forest → Forest\n\na : Tree → ℕ\na t = elim t as (λ _. ℕ) [ leaf n ↦ n | node (f → h) ↦ zero ]\n"
    ));
    assert_eq!(
        t.code, "match-hypothesis-where-no-motive-is-written",
        "{}",
        t.words
    );
    holds(&t.finding, "`f`");
    assert!(!t.finding.contains("`x`"), "{}", t.finding);
}

/// An index equation that cannot be solved is told at the pattern of the constructor in whose case it arose, and not at the first clause's pattern, in a clause with which nothing is wrong. (The
/// compiler before this one stood at that constructor's clause, whole, and in an `elim` at its case.)
#[test]
fn an_equations_refusal_stands_at_the_pattern_of_its_own_case() {
    let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ninfixl 6 ◌+◌\nabbrev ◌+◌ : ℕ → ℕ → ℕ\nzero + m = m\nsuc k + m = suc (k + m)\n\ndata Vv : ℕ → Type 0 where\n  v0 : (n : ℕ) → Vv n\n  v1 : (a b : ℕ) → Vv (a + b)\n\n";
    let at = |text: &str, t: &Told| text[t.span.0 as usize..t.span.1 as usize].to_string();
    // by clauses: the second clause's
    let text = format!("{data}f : (n : ℕ) → Vv (suc n) → ℕ\nf n (v0 k) = k\nf n (v1 a b) = a\n");
    let t = the_refusal(&text);
    assert_eq!(t.kind, "IndexEquationNotSolved", "{}", t.words);
    holds(&t.words, "in the case `f n (v1 a b)`");
    assert!(
        at(&text, &t).starts_with("v1"),
        "at `{}`: {}",
        at(&text, &t),
        t.words
    );
    // in an `elim`: the second case's
    let text =
        format!("{data}f : (n : ℕ) → Vv (suc n) → ℕ\nf n v = elim v [ v0 k ↦ k | v1 a b ↦ a ]\n");
    let t = the_refusal(&text);
    assert_eq!(t.kind, "IndexEquationNotSolved", "{}", t.words);
    assert!(
        at(&text, &t).starts_with("v1"),
        "at `{}`: {}",
        at(&text, &t),
        t.words
    );
    // two more, of which the compiler before this one refused the first at `same n ↦ n`, and admitted the second
    let pairs = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata E : ℕ → ℕ → Type 0 where\n  other : (a b : ℕ) → E a b\n  same : (n : ℕ) → E n n\n\ng : (h : ℕ → ℕ) (x : ℕ) → E (h x) (h x) → ℕ\n";
    for clauses in [
        "g h x e = elim e [ other a b ↦ a | same n ↦ n ]\n",
        "g h x (other a b) = a\ng h x (same n) = n\n",
    ] {
        let text = format!("{pairs}{clauses}");
        let t = the_refusal(&text);
        assert_eq!(t.kind, "IndexEquationNotSolved", "{}", t.words);
        assert!(
            at(&text, &t).starts_with("same"),
            "at `{}`: {}",
            at(&text, &t),
            t.words
        );
    }
    // beneath another argument's match: the clause that makes the case, and not the first that writes the constructor
    let text = format!(
        "{data}f : ℕ → (n : ℕ) → Vv (suc n) → ℕ\nf zero n v = n\nf (suc j) n (v0 k) = k\nf (suc j) n (v1 a b) = a\n"
    );
    let t = the_refusal(&text);
    assert_eq!(t.kind, "IndexEquationNotSolved", "{}", t.words);
    assert!(
        at(&text, &t).starts_with("v1"),
        "at `{}`: {}",
        at(&text, &t),
        t.words
    );
}

/// 7.2b's refusal says what antt cannot TELL, and claims nothing that is untrue of the text; and of why a part of the side may compute further it says the one reason that stands at the part's head.
#[test]
fn a_side_that_may_become_a_variable_is_told_as_what_antt_cannot_tell() {
    let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata E2 : ℕ × ℕ → Type 0 where\n  c2 : (c d : ℕ) → E2 (c , d)\n\n";
    let code = "match-side-of-an-equation-at-a-record-type-may-become-a-variable";
    // a variable from outside the match
    let t = the_refusal(&format!(
        "{data}mod _ (h : ℕ → ℕ) where\n  f : (p : ℕ × ℕ) → E2 (h p.0 , p.1) → ℕ\n  f p (c2 c d) = c\n"
    ));
    assert_eq!(t.code, code, "{}", t.words);
    holds(
        &t.finding,
        "`h p.0` computes further at other values of `h`, which is bound outside the match; antt cannot tell that `(h p.0, p.1)` never becomes `p` itself, or a part of it",
    );
    holds(
        &t.advice,
        "declare the parts of `p` as arguments of their own",
    );
    // an outer head over ONE part of the variable: no value of `gs` makes `p` of it, and nothing says that one does
    let t = the_refusal(&format!(
        "{data}mod _ (gs : ℕ → ℕ × ℕ) where\n  f : (p : ℕ × ℕ) → E2 (gs p.1) → ℕ\n  f p (c2 c d) = c\n"
    ));
    assert_eq!(t.code, code, "{}", t.words);
    holds(
        &t.finding,
        "at other values of `gs`, which is bound outside the match; antt cannot tell that `gs p.1` never becomes `p` itself",
    );
    assert!(!t.words.contains("could"), "{}", t.words);
    // a definition that is sealed here: which, and what to do about it
    let t = the_refusal(&format!(
        "{data}mk : ℕ × ℕ → ℕ × ℕ\nmk x = x\n\nf : (y : ℕ × ℕ) → E2 (mk y) → ℕ\nf y (c2 c d) = d\n"
    ));
    assert_eq!(t.code, code, "{}", t.words);
    holds(
        &t.finding,
        "`(mk y).0` computes further where `scratch.T.mk`, which is sealed here, is unfolded; antt cannot tell that `mk y` never becomes `y` itself",
    );
    holds(
        &t.words,
        "to compute this value further antt would have to unfold `scratch.T.mk`",
    );
    holds(
        &t.words,
        "name it on an `unfolding` line under this declaration's signature",
    );
    assert!(!t.words.contains("bound outside the match"), "{}", t.words);
    // a definition with holes: a sketch is told to fill them, and not to change its signature
    let sketch = format!(
        "{data}same-pair : ℕ × ℕ → ℕ × ℕ\nsame-pair p = ?\n\nf : (x : ℕ × ℕ) → E2 (same-pair x) → ℕ\nf x (c2 c d) = c\n"
    );
    let all = told_with(&sketch, true);
    let t = (all.iter().find(|t| t.code == code)).unwrap_or_else(|| panic!("{}", said(&all)));
    holds(
        &t.finding,
        "computes further once the holes are filled: `same-pair` stands by its signature alone, since it or its `mutual` block has holes",
    );
    holds(&t.advice, "fill the holes of `same-pair`");
    assert!(
        !t.advice.contains("as arguments of their own"),
        "{}",
        t.advice
    );
}

/// Two advices of the record rule's refusals, which named what nobody wrote or what nobody can do. EACH WAY THAT IS ADVISED IS TAKEN HERE, AND ADMITTED.
#[test]
fn the_record_rules_refusals_advise_what_can_be_followed() {
    let nat = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\n";
    // The first equation solves `p` whole; the second is stuck on the order of the constructor's own fields, which no order of the function's arguments changes.
    let head = format!(
        "{nat}data EP : ℕ × ℕ → ℕ → Type 0 where\n  ep : (c d : ℕ) → EP (d , c) c\n\nmod _ (k : ℕ → ℕ) where\n"
    );
    let code = "match-equation-solves-a-field-by-what-stands-after-it";
    let t = the_refusal(&format!(
        "{head}  f : (p : ℕ × ℕ) → EP p (k p.0) → ℕ\n  f p (ep c d) = c\n"
    ));
    assert_eq!(t.code, code, "{}", t.words);
    holds(
        &t.finding,
        "an earlier equation has solved `p` whole, which leaves the constructor's fields in the order in which they are declared",
    );
    // (the case is shown as the clause writes it)
    holds(&t.words, "in the case `f p (ep c d)`");
    holds(
        &t.advice,
        "declare the parts of `p` as arguments of their own, or write a tuple or a record's pattern for `p`",
    );
    assert!(!t.advice.contains("before the argument"), "{}", t.advice);
    admitted(&format!(
        "{head}  f : (a b : ℕ) → EP (a , b) (k a) → ℕ\n  f a b (ep c d) = c\n"
    ));
    admitted(&format!(
        "{head}  f : (p : ℕ × ℕ) → EP p (k p.0) → ℕ\n  f (a , b) (ep c d) = c\n"
    ));
    // (where the clause writes that argument as a blank, it is told by its number)
    let t = the_refusal(&format!(
        "{head}  f : (p : ℕ × ℕ) → EP p (k p.0) → ℕ\n  f _ (ep c d) = c\n"
    ));
    assert_eq!(t.code, code, "{}", t.words);
    holds(
        &t.advice,
        "declare the parts of argument 1 (`p`) as arguments of their own",
    );
    // The argument that is matched here has left the state, and has no name but one that antt made up: the two arguments are told by their numbers and by what matches them.
    let head = format!(
        "{nat}data S¹ : Type 0 where\n  base : S¹\n  loop : (i : 𝕀) → S¹ [ i = 0 ↦ base | i = 1 ↦ base ]\n\ndata Ep : ℕ × ℕ → Type 0 where\n  ep : (a b : ℕ) → Ep (a , b)\n\n"
    );
    let t = the_refusal(&format!(
        "{head}f : (p : ℕ × ℕ) → S¹ → Ep p → ℕ\nf p base (ep a b) = zero\nf p (loop i) (ep a b) = zero\n"
    ));
    assert_eq!(
        t.code, "match-equation-solves-across-a-dimension-with-faces",
        "{}",
        t.words
    );
    holds(&t.finding, "`p` stands before a dimension that has faces");
    holds(
        &t.advice,
        "declare argument 2, which the path constructor `loop` matches, before `p`, or after argument 3, which `ep` matches; or match it in the body by `elim`, or declare the parts of `p` as arguments of their own",
    );
    assert!(!t.advice.contains('x'), "{}", t.advice);
    admitted(&format!(
        "{head}f : S¹ → (p : ℕ × ℕ) → Ep p → ℕ\nf base p (ep a b) = zero\nf (loop i) p (ep a b) = zero\n"
    ));
    admitted(&format!(
        "{head}f : (p : ℕ × ℕ) → Ep p → S¹ → ℕ\nf p (ep a b) base = zero\nf p (ep a b) (loop i) = zero\n"
    ));
    admitted(&format!(
        "{head}f : (p : ℕ × ℕ) → S¹ → Ep p → ℕ\nf p s (ep a b) = elim s [ base ↦ zero | loop i ↦ zero ]\n"
    ));
    admitted(&format!(
        "{head}f : (c d : ℕ) → S¹ → Ep (c , d) → ℕ\nf c d base (ep a b) = zero\nf c d (loop i) (ep a b) = zero\n"
    ));
}

/// A face is checked above the node that matches a later argument: the refusal shows that argument as a variable, by a name that antt has made up. The clauses MATCH it, so there is no place in the text
/// to name it: it is told as what it is, and nobody is advised to name it on the left.
#[test]
fn an_argument_that_the_clauses_match_is_not_advised_to_be_named() {
    let t = the_refusal(
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata S¹ : Type 0 where\n  base : S¹\n  loop : (i : 𝕀) → S¹ [ i = 0 ↦ base | i = 1 ↦ base ]\n\nw3 : S¹ → ℕ → ℕ\nw3 base zero = suc zero\nw3 base (suc k) = suc k\nw3 (loop j) zero = zero\nw3 (loop j) (suc k) = suc k\n",
    );
    assert_eq!(t.code, "match-face-not-met", "{}", t.words);
    holds(
        &t.words,
        "stands for argument 2, which the clauses match: it has no name in the text, so what is shown does not paste back as it stands; put one of the patterns that the clauses write there in its place",
    );
    assert!(!t.words.contains("name it there first"), "{}", t.words);
    // (the advice is printed first: it shows no name that only the sentence explains)
    holds(
        &t.advice,
        "make the case `w3 (loop j) _` compute to the wanted value on the face `j = 0`",
    );
}

/// Where a match is "not supported yet", the refusal says what to write instead. EACH WAY THAT IS ADVISED IS TAKEN HERE, AS AN AUTHOR WOULD TAKE IT, AND ADMITTED: 10 ways, of the 7 such codes
/// that a text is known to draw. A row: the code; a text that draws it; what its advice must say; the ways, each with what it is.
#[test]
fn what_is_advised_where_a_match_is_not_supported_yet_is_admitted() {
    #[allow(clippy::type_complexity)]
    let rows: &[(&str, &str, &str, &[(&str, &str)])] = &[
        (
            "match-call-beside-a-dimension-or-an-argument-at-a-pretype",
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nf : ℕ → (i : 𝕀) → ℕ [ i = 0 ↦ zero ] → ℕ\nf zero = λ i x. zero\nf (suc n) = λ i x. f n i x\n",
            "take `i`, and every argument after it that the body binds, on the left of the `=`",
            &[(
                "on the left",
                "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nf : ℕ → (i : 𝕀) → ℕ [ i = 0 ↦ zero ] → ℕ\nf zero i x = zero\nf (suc n) i x = f n i x\n",
            )],
        ),
        (
            "match-mutual-function-has-a-dimension-or-an-argument-at-a-pretype",
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nmutual\n  f : ℕ → (k : 𝕀) → (s : ℕ [ k = 0 ↦ zero ]) → ℕ\n  f zero = λ k s. zero\n  f (suc n) = λ k s. g n k s\n\n  g : ℕ → (k : 𝕀) → (s : ℕ [ k = 0 ↦ zero ]) → ℕ\n  g zero = λ k s. zero\n  g (suc n) = λ k s. f n k s\n",
            "declare `k` as a module's parameter, and with it every other argument that is a dimension or stands at a pretype",
            &[(
                "both as a module's parameters",
                "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nmod _ (k : 𝕀) (s : ℕ [ k = 0 ↦ zero ]) where\n  mutual\n    f : ℕ → ℕ\n    f zero = zero\n    f (suc n) = g n\n\n    g : ℕ → ℕ\n    g zero = zero\n    g (suc n) = f n\n",
            )],
        ),
        (
            "match-mutual-functions-differ-in-parameters",
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc  : ℕ → ℕ\n\nmutual\n  data Tree (A : Type 0) : Type 0 where\n    node : A → Forest A → Tree A\n  data Forest (A : Type 0) : Type 0 where\n    fnil  : Forest A\n    fcons : Tree A → Forest A → Forest A\n\nmod _ (A B : Type 0) where\n  abbrev mutual\n    sizeT : Tree A → ℕ\n    sizeT (node a f) = suc (sizeF f)\n    sizeF : Forest B → ℕ\n    sizeF fnil        = zero\n    sizeF (fcons t f) = sizeT t\n",
            "give the types on which the block's functions recurse the same parameters",
            &[(
                "the same parameters",
                "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nmutual\n  data Tree (A : Type 0) : Type 0 where\n    node : A → Forest A → Tree A\n  data Forest (A : Type 0) : Type 0 where\n    fnil  : Forest A\n    fcons : Tree A → Forest A → Forest A\n\nmod _ (A : Type 0) where\n  mutual\n    sizeT : Tree A → ℕ\n    sizeT (node a f) = suc (sizeF f)\n    sizeF : Forest A → ℕ\n    sizeF fnil        = zero\n    sizeF (fcons t f) = sizeT t\n",
            )],
        ),
        (
            "match-mutual-functions-differ-in-the-kind-of-a-parameter",
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc  : ℕ → ℕ\n\nmutual\n  data Tree (A : Type 0) : Type 0 where\n    node : A → Forest A → Tree A\n  data Forest (A : Type 0) : Type 0 where\n    fnil  : Forest A\n    fcons : Tree A → Forest A → Forest A\n\nmod _ (A : Type 0) where\n  abbrev mutual\n    sizeT : {X : Type 0} → Tree X → ℕ\n    sizeT (node a f) = suc (sizeF f)\n    sizeF : Forest A → ℕ\n    sizeF fnil        = zero\n    sizeF (fcons t f) = sizeT t\n",
            "give parameter 1 of the recursion's type in the same way in every function of the block",
            &[
                (
                    "an argument in both",
                    "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nmutual\n  data Tree (A : Type 0) : Type 0 where\n    node : A → Forest A → Tree A\n  data Forest (A : Type 0) : Type 0 where\n    fnil  : Forest A\n    fcons : Tree A → Forest A → Forest A\n\nmutual\n  sizeT : {X : Type 0} → Tree X → ℕ\n  sizeT (node a f) = suc (sizeF f)\n  sizeF : {X : Type 0} → Forest X → ℕ\n  sizeF fnil        = zero\n  sizeF (fcons t f) = sizeT t\n",
                ),
                (
                    "the module's in both",
                    "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nmutual\n  data Tree (A : Type 0) : Type 0 where\n    node : A → Forest A → Tree A\n  data Forest (A : Type 0) : Type 0 where\n    fnil  : Forest A\n    fcons : Tree A → Forest A → Forest A\n\nmod _ (A : Type 0) where\n  mutual\n    sizeT : Tree A → ℕ\n    sizeT (node a f) = suc (sizeF f)\n    sizeF : Forest A → ℕ\n    sizeF fnil        = zero\n    sizeF (fcons t f) = sizeT t\n",
                ),
            ],
        ),
        (
            "match-pattern-at-a-pretype",
            "pub data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nabbrev pub f : (i : 𝕀) (y : ℕ [ i = 0 ↦ zero ]) → ℕ\nf i zero = zero\nf i (suc n) = n\n",
            "name argument 2 (`y`), and take it apart in the body",
            &[(
                "named, and taken apart in the body",
                "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nf : (i : 𝕀) (y : ℕ [ i = 0 ↦ zero ]) → ℕ\nf i y = elim y [ zero ↦ zero | suc n ↦ n ]\n",
            )],
        ),
        (
            "match-proof-among-the-arguments",
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata Bool : Type 0 where\n  true : Bool\n  false : Bool\n\nf : Bool → (k : 𝕀) → [ k = 0 ] → ℕ\nf true k = zero\nf false k = zero\n",
            "take the arguments by names alone, in one clause (the hypothesis itself takes no pattern), and match in its body, by `elim` or in a helper under `where`",
            &[
                (
                    "names alone, elim in the body",
                    "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata Bool : Type 0 where\n  true : Bool\n  false : Bool\n\nf : Bool → (k : 𝕀) → [ k = 0 ] → ℕ\nf b k = elim b [ true ↦ zero | false ↦ zero ]\n",
                ),
                (
                    "names alone, a helper under where",
                    "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata Bool : Type 0 where\n  true : Bool\n  false : Bool\n\nf : Bool → (k : 𝕀) → [ k = 0 ] → ℕ\nf b k = go b\n  where\n    go : Bool → ℕ\n    go true = zero\n    go false = zero\n",
                ),
            ],
        ),
        (
            "match-proof-among-the-arguments",
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata ⊥ : Type 0 where\n\nf : ⊥ → (k : 𝕀) → [ k = 0 ] → ℕ\nf y k = elim y [ ]\n",
            "write it under a `let`, as in `let z = … in elim y [ ]`",
            &[(
                "under a let",
                "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata ⊥ : Type 0 where\n\nf : ⊥ → (k : 𝕀) → [ k = 0 ] → ℕ\nf y k = let z = zero in elim y [ ]\n",
            )],
        ),
    ];
    for (code, text, advice, ways) in rows {
        let t = the_refusal(text);
        assert_eq!(t.code, *code, "{}", t.words);
        holds(&t.advice, advice);
        for (way, taken) in *ways {
            let all = told(taken);
            assert!(all.is_empty(), "{code}: {way}: {}", said(&all));
        }
    }
}

/// A match that waits for what nothing decides says what of the TEXT it has to look into, names what is open, says whose it is, and names the edit. The
/// form's own function type, which nobody wrote, is not shown.
#[test]
fn an_elim_that_waits_says_what_of_the_text_it_looks_into() {
    let nat = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\n";
    let code = "match-needs-what-is-still-open";
    // with no scrutinee, at a type that is itself what is open
    let t = the_refusal(&format!(
        "{nat}app : {{A B : Type 0}} → (A → B) → A → B\napp f a = f a\n\nelim-there : ℕ\nelim-there = app (λ x. zero) (elim [ zero ↦ zero | suc n ↦ zero ])\n"
    ));
    assert_eq!(t.code, code, "{}", t.words);
    holds(
        &t.finding,
        "`elim [ … ]` without a scrutinee is a function of the value it matches, but the type expected here is not yet determined: it waits for `?0` — here `?0` is the implicit argument {A} of `app`",
    );
    holds(&t.advice, "give it as `app {A = …}`");
    // the type of what is matched on is open: of the scrutinee, of the form's own argument, of a field under a nested pattern
    let open = "data List (A : Type 0) : Type 0 where\n  nil : List A\n  cons : A → List A → List A\n\ng : {A : Type 0} → (ℕ → A) → ℕ → A\ng f n = f n\n\non : {A : Type 0} → (A → ℕ) → ℕ\non f = zero\n\nnone : {A : Type 0} → ℕ → List A\nnone n = nil\n\n";
    for (body, advice) in [
        (
            "elim (g (λ x. elim e [ ]) t) [ zero ↦ zero | suc k ↦ k ]",
            "give it as `g {A = …}`",
        ),
        (
            "on (elim [ zero ↦ zero | suc k ↦ k ])",
            "give it as `on {A = …}`",
        ),
        (
            "elim (none t) [ nil ↦ zero | cons zero r ↦ zero | cons (suc k) r ↦ k ]",
            "give it as `none {A = …}`",
        ),
    ] {
        let t = the_refusal(&format!("{nat}{open}f : ⊥ → ℕ → ℕ\nf e t = {body}\n"));
        assert_eq!(t.code, code, "{}", t.words);
        holds(
            &t.finding,
            "the type of what this `elim` matches on here is not yet determined: it waits for `?0`",
        );
        holds(&t.advice, advice);
    }
    // an index is open
    let t = the_refusal(&format!(
        "{nat}data At : ℕ → Type 0 where\n  here : At zero\n\nany : {{v : ℕ}} → ⊥ → At v\nany e = elim e [ ]\n\nf : ⊥ → ℕ\nf e = elim (any e) [ here ↦ zero ]\n"
    ));
    assert_eq!(t.code, code, "{}", t.words);
    holds(
        &t.finding,
        "the match cannot go on until `?0` is known — here `?0` is the implicit argument {v} of `any`",
    );
    // (a match is read at an open parameter or level, which is then owed, with whose it is and what decides it)
    for (text, owed, edit) in [
        (
            "data LList {ℓ} (A : Type ℓ) : Type ℓ where\n  lnil : LList A\n  lcons : A → LList A → LList A\n\nt : ℕ\nt = elim lnil [ lnil ↦ zero | lcons _ _ ↦ zero ]\n",
            "the argument `A` of `LList`",
            "put `lnil …` where its data type is known",
        ),
        (
            "data LU {ℓ} : Type ℓ where\n  lu : LU\n\nt : ℕ → ℕ\nt n = let p : LU × ℕ = elim n [ zero ↦ (lu, zero) | suc k ↦ (lu, k) ] in zero\n",
            "the level argument {ℓ} of `LU`",
            "LU { ▢ }",
        ),
    ] {
        let text = format!("{nat}{text}");
        let checked = crate::session::check_file(&text, antt_terms::StackBudget::UNLIMITED);
        let t = checked.decls.last().expect("t");
        assert_eq!(t.status, crate::session::Status::Unsolved);
        let said = format!("{:?}", t.obligations[0]);
        holds(&said, owed);
        holds(&said, edit);
    }
}

/// A recursive call whose earlier argument makes a `×` type shorter than the clause's tuple pattern is refused, and is no internal error.
#[test]
fn a_call_at_a_shorter_tuple_type_is_refused() {
    let t = the_refusal(
        "data N : Type 0 where\n  z : N\n  s : N → N\n\ndata B : Type 0 where\n  t : B\n  ff : B\n\nabbrev U : B → Type 0\nU t = N × N × N\nU ff = N × N\n\nf : (c : B) → U c → N\nf t (k, z, m) = z\nf t (k, s n, m) = f ff (k, n)\nf ff r = z\n",
    );
    assert_eq!(t.code, "match-argument-of-a-call-is-at-no-record-type");
    holds(&t.finding, "lacks a field of what the pattern takes apart");
}

/// An equation that meets a path constructor's dimension does not advise to declare an argument before a field of that argument's own pattern. What it advises is admitted.
#[test]
fn no_argument_is_to_be_declared_before_a_field_of_its_own_pattern() {
    const B: &str = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata B : ℕ → Type 0 where\n  nil : B zero\n  cons : {n : ℕ} → B n → B (suc n)\n  p : {n : ℕ} (r : B n) → Prim.Path (B (suc (suc n))) (cons (cons r)) (cons (cons r))\n\n";
    let t = the_refusal(&format!(
        "{B}f : (n : ℕ) → B n → Prim.Id ℕ n 2 → ℕ\nf _ nil e = elim e [ ]\nf _ (cons r) e = zero\nf _ (p r i) refl = zero\n"
    ));
    holds(
        &t.advice,
        "which the path constructor `p` matches, after argument 3",
    );
    admitted(&format!(
        "{B}f : (n : ℕ) → Prim.Id ℕ n 2 → B n → ℕ\nf _ refl (cons r) = zero\nf _ refl (p r i) = zero\n"
    ));
    // (a part of another argument is still named)
    let t = the_refusal(&format!(
        "{B}f : (t : ℕ × ℕ) → B 2 → Prim.Id ℕ (t.0) 0 → ℕ\nf (x, y) (cons r) refl = zero\nf (x, y) (p r i) refl = zero\n"
    ));
    holds(&t.advice, "matches, before `x`, or after argument 3");
}

/// At a fixed index an end point that is an `fcoe` is not met by clauses: the refusal advises a variable index, which is admitted. Under a written motive it advises no motive.
#[test]
fn an_end_point_that_is_a_coercion_advises_a_variable_index() {
    let text = |ty: &str| {
        format!(
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata T : ℕ → Type 0 where\n  a : (n : ℕ) → T n\n  w : {{n : ℕ}} → T n → T n\n  q : {{n : ℕ}} (x : T n) → Prim.Path (T n) (w x) (fcoe 0 1 (k. T n) (w x))\n\nf : {ty} → ℕ\nf (a m) = zero\nf (w x) = f x\nf (q x i) = f x\n"
        )
    };
    holds(
        &the_refusal(&text("T 1")).advice,
        "where an index is fixed, take it as a variable",
    );
    admitted(&text("{n : ℕ} → T n"));
    let by_a_motive = format!(
        "{}\ng : T 1 → ℕ\ng y = elim y as (λ k z. ℕ) [ a _ ↦ zero | w (x → r) ↦ suc r | q (x → r) i ↦ r ]\n",
        text("{n : ℕ} → T n")
    );
    let advice = the_refusal(&by_a_motive).advice;
    assert!(!advice.contains("a motive over the indices"), "{advice}");
}

/// A tuple pattern matches a `×` type alone: at a DECLARED record it is refused. So where an earlier equation has solved a variable at a declared record whole, the advice names its parts as arguments and
/// a record's pattern, and no tuple pattern. (At a `×` type it names that: `the_record_rules_refusals_advise_what_can_be_followed`.) What is advised is taken, and admitted; what is not advised is taken too, and refused.
#[test]
fn a_tuple_pattern_is_advised_at_a_product_alone() {
    let head = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nrecord XY : Type 0 where\n  pub x : ℕ\n  pub y : ℕ\n\ndata EP : XY → ℕ → Type 0 where\n  ep : (c d : ℕ) → EP (record { x = d ; y = c }) c\n\nmod _ (k : ℕ → ℕ) where\n";
    let t = the_refusal(&format!(
        "{head}  f : (p : XY) → EP p (k p.x) → ℕ\n  f p (ep c d) = c\n"
    ));
    assert_eq!(
        t.code, "match-equation-solves-a-field-by-what-stands-after-it",
        "{}",
        t.words
    );
    holds(&t.finding, "an earlier equation has solved `p` whole");
    holds(
        &t.advice,
        "declare the parts of `p` as arguments of their own",
    );
    holds(&t.advice, "write a record's pattern for `p`");
    assert!(!t.advice.contains("tuple pattern"), "{}", t.advice);
    admitted(&format!(
        "{head}  f : (p : XY) → EP p (k p.x) → ℕ\n  f record {{ x = a ; y = b }} (ep c d) = c\n"
    ));
    admitted(&format!(
        "{head}  f : (a b : ℕ) → EP (record {{ x = a ; y = b }}) (k a) → ℕ\n  f a b (ep c d) = c\n"
    ));
    let t = the_refusal(&format!(
        "{head}  f : (p : XY) → EP p (k p.x) → ℕ\n  f (a , b) (ep c d) = c\n"
    ));
    assert_eq!(t.code, "match-tuple-pattern-at-no-record", "{}", t.words);
}

/// Under a record's pattern a missing case is proposed as one, in the order of the type's fields, and refusals name the place by its label.
#[test]
fn a_records_pattern_is_proposed_and_named_by_its_labels() {
    let head = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata S : Type 0 where\n  base : S\n  loop : (i : 𝕀) → S [ i = 0 ↦ base | i = 1 ↦ base ]\n\nrecord XY : Type 0 where\n  x : ℕ\n  y : ℕ\n\n";
    let text =
        format!("{head}infixl 6 ◌⊕◌\n◌⊕◌ : XY → ℕ → ℕ\nrecord {{ y = zero ; x = zero }} ⊕ n = n\n");
    assert_eq!(
        pasted_until_whole(&text, "", "zero"),
        [[
            "record { x = zero; y = suc _ } ⊕ n = zero",
            "record { x = suc _; .. } ⊕ n = zero"
        ]]
    );
    let text = format!(
        "{head}record C : Type 1 where\n  pick : {{A : Type 0}} → A → A\n  n : ℕ\n\nf : C → ℕ\nf record {{ pick = _ ; n = zero }} = zero\n"
    );
    assert_eq!(
        pasted_until_whole(&text, "", "zero"),
        [["f record { n = suc _; .. } = zero"]]
    );
    let t = the_refusal(&format!(
        "{head}f : S → XY → ℕ\nf base record {{ x = a ; y = b }} = a\nf (loop i) record {{ y = b ; x = a }} = b\n"
    ));
    holds(
        &t.finding,
        "the case `f (loop i) record { x = a; y = b }` gives `b`, where `a` is wanted",
    );
    let t = the_refusal(&format!(
        "{head}g : ℕ → ℕ → ℕ\ng a b = a\n\nf : XY → ℕ\nf record {{ x = zero ; y = b }} = b\nf record {{ x = suc a ; y = b }} = g (f (record {{ y = b ; x = a }})) (f (record {{ x = suc (suc a) ; y = b }}))\n"
    ));
    holds(&t.words, "is not structural");
}

/// The order in which a record's pattern writes its labels decides nothing, also where the clauses stand at two record types.
#[test]
fn the_order_of_a_patterns_labels_moves_no_verdict() {
    let head = "data B : Type 0 where\n  t f : B\n\nabbrev U : B → Type 0\nU t = record { b : B }\nU f = record { a : B ; b : B }\n\ndata K : B → Type 0 where\n  kt : K t\n  kf : K f\n\ng : (c : B) → K c → U c → B\n";
    let rest = "g c kf record { a = m ; b = f } = t\ng t k record { b = t } = t\ng t k record { b = f } = t\n";
    for first in ["a = m ; b = t", "b = t ; a = m"] {
        let t = the_refusal(&format!("{head}g c kf record {{ {first} }} = t\n{rest}"));
        assert_eq!(t.code, "match-records-pattern-at-no-record", "{}", t.words);
    }
}

/// A pattern's constructor that is none of the type's is told with BOTH types: the one that is matched on, as the text has it, and the one to which the constructor does belong; they are the report's
/// `expected` and `actual`, the latter where it is one. What of the quoted type's names the text cannot write is said after the sentence. So at each of the three places where the compiler refuses such a
/// pattern: at a split, in an `elim` with its motive, and at an argument whose value an equation has decided.
#[test]
fn a_wrong_constructor_is_told_with_both_types() {
    let sides = |a: &str, b: Option<&str>| (Some(a.to_string()), b.map(str::to_string));
    let drawn = |text: &str| {
        let t = the_refusal(text);
        assert_eq!(t.code, "match-wrong-constructor", "{}", t.words);
        t
    };
    // (a type that is written by the data type's bare name is not quoted a second time)
    for text in [
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata Bool : Type 0 where\n  true false : Bool\ndata Vec (A : Type 0) : ℕ → Type 0 where\n  nil : Vec A zero\n  cons : (n : ℕ) → A → Vec A n → Vec A (suc n)\n\nf : ℕ → ℕ\nf true = zero\nf false = zero\n",
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata Bool : Type 0 where\n  true false : Bool\ndata Vec (A : Type 0) : ℕ → Type 0 where\n  nil : Vec A zero\n  cons : (n : ℕ) → A → Vec A n → Vec A (suc n)\n\nf : ℕ → ℕ\nf n = elim n as (λ _. ℕ) [ true ↦ zero | suc k ↦ zero ]\n",
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata Bool : Type 0 where\n  true false : Bool\ndata Vec (A : Type 0) : ℕ → Type 0 where\n  nil : Vec A zero\n  cons : (n : ℕ) → A → Vec A n → Vec A (suc n)\n\ndata Eq (a : ℕ) : ℕ → Type 0 where\n  rfl : Eq a a\n\nf : (n : ℕ) → Eq (suc zero) n → ℕ\nf true rfl = zero\n",
    ] {
        let t = drawn(text);
        assert_eq!(
            t.finding,
            "this pattern's constructor `true` is no constructor of `ℕ`, the type that is matched on here: it belongs to `Bool`"
        );
        assert_eq!(t.sides, sides("ℕ", Some("Bool")));
    }
    // a name in the quoted type that the clause passes over
    let t = drawn(
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata Bool : Type 0 where\n  true false : Bool\ndata Vec (A : Type 0) : ℕ → Type 0 where\n  nil : Vec A zero\n  cons : (n : ℕ) → A → Vec A n → Vec A (suc n)\n\nf : (m : ℕ) → (n : ℕ) → Vec ℕ n → ℕ\nf n _ true = zero\n",
    );
    holds(
        &t.finding,
        "is no constructor of `Vec`, the type that is matched on here (`Vec ℕ n'`): it belongs to `Bool` — `n'` is not in scope here, so what is shown does not paste back as it stands: the text binds it as `_`, at 11:5; write a name there first",
    );
    assert_eq!(t.sides, sides("Vec ℕ n'", Some("Bool")));
    // a type that computes to the data type is quoted as it is written
    let t = drawn(
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata Bool : Type 0 where\n  true false : Bool\ndata Vec (A : Type 0) : ℕ → Type 0 where\n  nil : Vec A zero\n  cons : (n : ℕ) → A → Vec A n → Vec A (suc n)\n\nabbrev idn : ℕ → ℕ\nidn x = x\nabbrev Fam : ℕ → Type 0\nFam x = Vec ℕ (idn x)\n\nf : (k : ℕ) → Fam k → ℕ\nf idn true = zero\n",
    );
    assert_eq!(
        t.finding,
        "this pattern's constructor `true` is no constructor of `Vec`, the type that is matched on here (`Fam idn`): it belongs to `Bool`"
    );
    assert_eq!(t.sides, sides("Fam idn", Some("Bool")));
    // several candidates of one spelling: the name once, and no `actual`
    let t = drawn(
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata Bool : Type 0 where\n  true false : Bool\ndata Vec (A : Type 0) : ℕ → Type 0 where\n  nil : Vec A zero\n  cons : (n : ℕ) → A → Vec A n → Vec A (suc n)\n\ndata A1 : Type 0 where\n  mk : A1\ndata B1 : Type 0 where\n  mk : B1\n\nf : ℕ → ℕ\nf mk = zero\n",
    );
    assert_eq!(
        t.finding,
        "this pattern's name may stand for several constructors `mk`, and none of them is a constructor of `ℕ`, the type that is matched on here: they belong to `A1` / `B1`"
    );
    assert_eq!(t.sides, sides("ℕ", None));
}

/// The type against which a tuple pattern is held is the report's `expected`.
#[test]
fn a_tuple_patterns_refusal_has_the_type_as_data() {
    let t = the_refusal(
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata Bool : Type 0 where\n  true false : Bool\ndata Vec (A : Type 0) : ℕ → Type 0 where\n  nil : Vec A zero\n  cons : (n : ℕ) → A → Vec A n → Vec A (suc n)\n\nf : (n : ℕ) → Vec Bool n → ℕ\nf n (a , b) = zero\n",
    );
    assert_eq!(t.code, "match-tuple-pattern-at-no-record", "{}", t.words);
    assert_eq!(t.sides, (Some("Vec Bool n".to_string()), None));
    let t = the_refusal(
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata Bool : Type 0 where\n  true false : Bool\ndata Vec (A : Type 0) : ℕ → Type 0 where\n  nil : Vec A zero\n  cons : (n : ℕ) → A → Vec A n → Vec A (suc n)\n\nf : (n : ℕ) → (Vec Bool n × ℕ) → ℕ\nf n (a , b , c) = zero\n",
    );
    assert_eq!(t.code, "tuple-pattern-of-another-length", "{}", t.words);
    assert_eq!(t.sides, (Some("Vec Bool n × ℕ".to_string()), None));
}

/// A brace is kept from a `-` at the beginning of a name: `{-` would open a comment in the file of a reader who copies the sentence. On real texts, in each refusal of a constructor's implicit
/// field that writes one in braces.
#[test]
fn a_name_in_braces_is_kept_from_a_dash() {
    for (text, code, says, advises) in [
        (
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata I : ℕ → Type 0 where\n  i : (k : ℕ) → I k\ndata V2 : Type 0 where\n  mk : { -n : ℕ} → I -n → { -m : ℕ} → I -m → V2\n\nf : V2 → ℕ\nf (mk x { -n = a} y) = zero\n",
            "match-implicit-field-named-out-of-order",
            "`{ -n = …}` is written too late: constructor `mk`'s implicit `{ -n}` comes earlier",
            "move `{ -n = …}` left",
        ),
        (
            "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata I : ℕ → Type 0 where\n  i : (k : ℕ) → I k\ndata V2 : Type 0 where\n  mk : { -n : ℕ} → I -n → { -m : ℕ} → I -m → V2\n\nf : V2 → ℕ\nf (mk { -m = a} x y) = zero\n",
            "match-implicit-field-named-out-of-order",
            "constructor `mk` has no implicit argument `{ -m}` before its next explicit argument",
            "move `{ -m = …}` right",
        ),
    ] {
        let t = the_refusal(text);
        assert_eq!(t.code, code, "{}", t.words);
        holds(&t.finding, says);
        holds(&t.advice, advises);
        assert!(!t.words.contains("{-"), "{}", t.words);
    }
    // (what each advises, taken)
    admitted(
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata I : ℕ → Type 0 where\n  i : (k : ℕ) → I k\ndata V2 : Type 0 where\n  mk : { -n : ℕ} → I -n → { -m : ℕ} → I -m → V2\n\nf : V2 → ℕ\nf (mk { -n = a} x y) = zero\n",
    );
    admitted(
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata I : ℕ → Type 0 where\n  i : (k : ℕ) → I k\ndata V2 : Type 0 where\n  mk : { -n : ℕ} → I -n → { -m : ℕ} → I -m → V2\n\nf : V2 → ℕ\nf (mk x { -m = a} y) = zero\n",
    );
}

/// A constructor's pattern in one clause and a tuple pattern in another, at one place: whatever the type is, one of the two cannot match it. The refusal says that, and not only that "the others have none".
#[test]
fn a_constructor_and_a_tuple_pattern_at_one_place_are_told_as_that() {
    let t = the_refusal(
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata Bool : Type 0 where\n  true false : Bool\ndata Vec (A : Type 0) : ℕ → Type 0 where\n  nil : Vec A zero\n  cons : (n : ℕ) → A → Vec A n → Vec A (suc n)\ndata Wrap : Type 0 where\n  wrap : ℕ → Wrap\n\nf : ℕ → ℕ\nf zero = zero\nf (a , b) = zero\n",
    );
    assert_eq!(t.code, "match-not-exact-split", "{}", t.words);
    holds(
        &t.finding,
        "at argument 1 clause 1 has a constructor and clause 2 has a tuple or a record's pattern: no type is matched by both (a constructor matches a data type, the others a record type)",
    );
    holds(
        &t.advice,
        "write the kind of pattern that the type at argument 1 takes, in clause 1 or in clause 2",
    );
    // (taken: the type is a data type, so clause 2 has a constructor's pattern)
    admitted(
        "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata Bool : Type 0 where\n  true false : Bool\ndata Vec (A : Type 0) : ℕ → Type 0 where\n  nil : Vec A zero\n  cons : (n : ℕ) → A → Vec A n → Vec A (suc n)\ndata Wrap : Type 0 where\n  wrap : ℕ → Wrap\n\nf : ℕ → ℕ\nf zero = zero\nf (suc n) = zero\n",
    );
}

/// A quoted type names a variable of the ENCLOSING clause, which the helper's own binder of that spelling hides. No pattern passes it over, so nobody is told to "name it there first": the refusal says which
/// variable it is and what hides it. What it advises is taken: with the nearer one renamed, the outer one is in scope, and the type is quoted by its own name.
#[test]
fn a_variable_that_a_nearer_binder_hides_is_told_as_that() {
    let head = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata Bool : Type 0 where\n  true false : Bool\ndata Vec (A : Type 0) : ℕ → Type 0 where\n  nil : Vec A zero\n  cons : (n : ℕ) → A → Vec A n → Vec A (suc n)\n\n";
    let t = the_refusal(&format!(
        "{head}f : (n : ℕ) → Vec ℕ n → ℕ\nf q v = inner zero v where\n  inner : (k : ℕ) → Vec ℕ q → ℕ\n  inner q true = zero\n"
    ));
    assert_eq!(t.code, "match-wrong-constructor", "{}", t.words);
    holds(
        &t.finding,
        "the type that is matched on here (`Vec ℕ q'`): it belongs to `Bool` — `q'` is not in scope here, so what is shown does not paste back as it stands: it is the variable that the text writes `q` further out, and a nearer `q` hides it; once the nearer one has another name, it can be written",
    );
    assert!(!t.words.contains("name it there first"), "{}", t.words);
    let t = the_refusal(&format!(
        "{head}f : (n : ℕ) → Vec ℕ n → ℕ\nf q v = inner zero v where\n  inner : (k : ℕ) → Vec ℕ q → ℕ\n  inner r true = zero\n"
    ));
    assert_eq!(t.code, "match-wrong-constructor", "{}", t.words);
    assert_eq!(
        t.finding,
        "this pattern's constructor `true` is no constructor of `Vec`, the type that is matched on here (`Vec ℕ q`): it belongs to `Bool`"
    );
}

/// The type that an `elim` expression's refusal quotes is data too: what the context supplies is the report's `expected`, what the written text has is its `actual`.
#[test]
fn an_elims_refusal_has_the_type_that_it_quotes_as_data() {
    let nat = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\n";
    // no scrutinee, at a type that is no function type
    let t = the_refusal(&format!(
        "{nat}f : ℕ\nf = elim [ zero ↦ zero | suc n ↦ n ]\n"
    ));
    assert_eq!(t.code, "match-goal-is-no-function", "{}", t.words);
    holds(
        &t.finding,
        "the type that is expected here, `ℕ`, is a data type",
    );
    assert_eq!(t.sides, (Some("ℕ".to_string()), None));
    // no scrutinee, at a function type that has no argument to match on
    let t = the_refusal(&format!(
        "{nat}f : (ℕ → ℕ) → ℕ\nf = elim [ zero ↦ zero | suc n ↦ n ]\n"
    ));
    assert_eq!(
        t.code, "match-goal-has-no-argument-to-match-on",
        "{}",
        t.words
    );
    assert_eq!(t.sides, (Some("(ℕ → ℕ) → ℕ".to_string()), None));
    // with its motive, on a scrutinee at no data type
    let t = the_refusal(&format!(
        "{nat}f : (ℕ → ℕ) → ℕ\nf h = elim h as (λ _. ℕ) [ ]\n"
    ));
    holds(
        &t.finding,
        "`elim … as` needs a scrutinee of a data type, but this one has type `ℕ → ℕ`",
    );
    assert_eq!(t.sides, (None, Some("ℕ → ℕ".to_string())));
}

/// A pattern `{x = p}` for which the signature has no implicit of that name is told which it has there: in clauses that match, where the compiler of matches finds it, and in a clause of names alone, where the
/// elaborator does. What is advised is taken, and admitted. One that an earlier pattern of the clause has named is not listed again.
#[test]
fn a_pattern_that_names_no_implicit_is_told_which_the_signature_has() {
    let head = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata List (A : Type 0) : Type 0 where\n  [] : List A\n  cons : A → List A → List A\n\n";
    let code = "pattern-names-no-implicit";
    let lists = |names: &str| {
        format!(
            "name one of the implicit arguments that the signature has at this position: {names}"
        )
    };
    let f = "f : {A : Type 0} → {C : Type 0} → List A → List C → ℕ\n";
    for (clauses, mended) in [
        (
            "f {B = T} [] m = zero\nf {B = T} (cons x xs) m = zero\n",
            "f {A = T} [] m = zero\nf {A = T} (cons x xs) m = zero\n",
        ),
        ("f {B = T} l m = zero\n", "f {A = T} l m = zero\n"),
    ] {
        let t = the_refusal(&format!("{head}{f}{clauses}"));
        assert_eq!(t.code, code, "{}", t.words);
        holds(
            &t.finding,
            "`{B}`: the signature has no implicit `B` at this position",
        );
        assert_eq!(t.advice, lists("`{A}`, `{C}`"), "{clauses}");
        admitted(&format!("{head}{f}{mended}"));
    }
    // one that an earlier pattern of the clause has named is not listed again
    for clauses in [
        "f {A = S} {B = T} [] m = zero\nf {A = S} {B = T} (cons x xs) m = zero\n",
        "f {A = S} {B = T} l m = zero\n",
    ] {
        let t = the_refusal(&format!("{head}{f}{clauses}"));
        assert_eq!(t.code, code, "{}", t.words);
        assert_eq!(t.advice, lists("`{C}`"), "{clauses}");
    }
    // two runs of implicit arguments, parted by an explicit one; the wrong name stands in the second: the second run's alone are listed
    let g = "g : {A : Type 0} → List A → {B : Type 0} → {C : Type 0} → List B → List C → ℕ\n";
    for clauses in [
        "g {A = S} [] {Z = T} l m = zero\ng {A = S} (cons x xs) {Z = T} l m = zero\n",
        "g {A = S} k {Z = T} l m = zero\n",
    ] {
        let t = the_refusal(&format!("{head}{g}{clauses}"));
        assert_eq!(t.code, code, "{}", t.words);
        assert_eq!(t.advice, lists("`{B}`, `{C}`"), "{clauses}");
    }
    // A hypothesis's position does not part the run.
    let h = "h : (i : 𝕀) → {A : Type 0} → [ i = 0 ] → {C : Type 0} → List A → List C → ℕ\n";
    let t = the_refusal(&format!("{head}{h}h i {{B = T}} l m = zero\n"));
    assert_eq!(t.code, code, "{}", t.words);
    assert_eq!(t.advice, lists("`{A}`, `{C}`"));
    admitted(&format!("{head}{h}h i {{A = T}} l m = zero\n"));
    admitted(&format!("{head}{h}h i {{C = T}} l m = zero\n"));
}

/// Where a side of the equation is stuck on a SEALED definition, what opens the definition is advised first; and only what can be done where the text stands. In the definition's own module: mark it `abbrev`,
/// or put it on an `unfolding` line. From another module, which may not unfold it: mark it `abbrev`, if it is the author's to change; of an `unfolding` line nothing is said, since one there is refused.
/// EACH WAY THAT IS ADVISED IS TAKEN HERE, AND ADMITTED.
#[test]
fn what_opens_a_sealed_definition_is_advised_where_it_can_be_done() {
    let code = "match-side-of-an-equation-at-a-record-type-may-become-a-variable";
    let f = "f : (y : ℕ × ℕ) → E2 (swp y) → ℕ\n";
    let clause = "f y (c2 c d) = d\n";
    let by_parts = "f : (a b : ℕ) → E2 (swp (a , b)) → ℕ\nf a b (c2 c d) = d\n";
    // in the definition's own module
    let data = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata E2 : ℕ × ℕ → Type 0 where\n  c2 : (c d : ℕ) → E2 (c , d)\n\n";
    let swp = "swp : ℕ × ℕ → ℕ × ℕ\nswp x = (x.1 , x.0)\n\n";
    let t = the_refusal(&format!("{data}{swp}{f}{clause}"));
    assert_eq!(t.code, code, "{}", t.words);
    holds(
        &t.advice,
        "mark `scratch.T.swp` `abbrev` where it is declared (it can be one if it unfolds nothing itself), put it on an `unfolding` line under this declaration's signature (in a `mutual` block: first inside the block), declare the parts of `y` as arguments of their own, or ",
    );
    admitted(&format!("{data}abbrev {swp}{f}{clause}"));
    admitted(&format!("{data}{swp}{f}unfolding swp\n{clause}"));
    admitted(&format!("{data}{swp}{by_parts}"));
    // from another module
    let low = |marks: &str| {
        format!(
            "pub data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\npub data E2 : ℕ × ℕ → Type 0 where\n  c2 : (c d : ℕ) → E2 (c , d)\n{marks} swp : ℕ × ℕ → ℕ × ℕ\nswp x = (x.1 , x.0)\n"
        )
    };
    let of_f = |low: &str, text: &str| {
        let text = format!("from lib.Low use ℕ, E2, c2, swp\n\n{text}");
        let checked = super::modules::run_as(&[("lib.Low", low)], "lib.App", &text);
        let d = (checked.decls.iter().find(|d| d.name == "f")).expect("f");
        let first = d.errors.first();
        (
            d.status,
            first.map_or("", |e| e.message.matter().map_or("", |m| m.code())),
            first.and_then(|e| e.advice()).unwrap_or_default(),
        )
    };
    let (_, drawn, advice) = of_f(&low("pub"), &format!("{f}{clause}"));
    assert_eq!(drawn, code);
    holds(
        &advice,
        "if `lib.Low.swp` is yours to change, mark it `abbrev` where it is declared (it can be one if it unfolds nothing itself); else declare the parts of `y` as arguments of their own, or ",
    );
    assert!(!advice.contains("unfolding"), "{advice}");
    let admitted_there = |low: &str, text: &str| {
        let (status, drawn, advice) = of_f(low, text);
        assert_eq!(
            status,
            crate::session::Status::Admitted,
            "{drawn}: {advice}"
        );
    };
    admitted_there(&low("abbrev pub"), &format!("{f}{clause}"));
    admitted_there(&low("pub"), by_parts);
    // (why no `unfolding` line is advised there)
    let (_, drawn, _) = of_f(&low("pub"), &format!("{f}unfolding swp\n{clause}"));
    assert_eq!(drawn, "cannot-be-unfolded-here");
}

/// Where the functions of a refused `mutual` block do not all call each other, the refusal says which to declare outside it. A row: the functions' texts; the code; how the advice begins; and the
/// text that follows it, which is admitted.
#[test]
fn a_function_that_need_not_be_in_the_block_is_told_to_leave_it() {
    const OVER: &str = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata L (A : Type 0) : Type 0 where\n  nil : L A\n  cons : A → L A → L A\n";
    let on_n =
        |f: &str, step: &str| format!("{f} : ℕ → ℕ\n{f} zero = zero\n{f} (suc n) = {step}\n");
    let on_l = |f: &str, a: &str, step: &str| {
        format!("{f} : L {a} → ℕ\n{f} nil = zero\n{f} (cons x xs) = {step}\n")
    };
    let block = |all: &[&String]| {
        let lines = all.iter().flat_map(|it| it.lines());
        lines.fold("mutual\n".to_string(), |text, l| text + "  " + l + "\n")
    };
    let (h, sum) = (on_n("h", "suc (h n)"), on_l("sum", "ℕ", "h x"));
    let (f, g) = (on_n("f", "g n"), on_n("g", "f n"));
    let (f_h, main) = (on_n("f", "h (g n)"), on_n("main", "f (suc n)"));
    let add = "add : ℕ → ℕ → ℕ\nadd zero m = m\nadd (suc n) m = suc (add n m)\n".to_string();
    let (swapped, via) = (
        on_n("k", "add zero n"),
        "via : ℕ → ℕ\nvia n = h n\n".to_string(),
    );
    let top = on_n("top", "via n");
    let rows = [
        (
            block(&[&h, &sum]),
            "match-not-structural",
            "declare `h` before the block".to_string(),
            h.clone() + &block(&[&sum]),
        ),
        (
            block(&[&f_h, &g, &h]),
            "match-not-structural",
            "declare `h` before the block".to_string(),
            h.clone() + &block(&[&f_h, &g]),
        ),
        (
            block(&[&f, &g, &main]),
            "match-not-structural",
            "declare `main` after the block".to_string(),
            block(&[&f, &g]) + &main,
        ),
        (
            block(&[&add, &swapped]),
            "match-no-choice-of-arguments-serves-the-calls",
            "declare `add` before the block".to_string(),
            add.clone() + &swapped,
        ),
        (
            block(&[&top, &via, &h]),
            "match-mutual-function-has-no-argument-to-recurse-on",
            "declare `h`, `via` before the block, in this order, with `mutual` only around those calling each other".to_string(),
            h.clone() + &via + &block(&[&top]),
        ),
    ];
    for (refused, code, advice, followed) in rows {
        let t = the_refusal(&format!("{OVER}{refused}"));
        assert_eq!(t.code, code, "{refused}");
        assert!(t.advice.starts_with(&advice), "{}\n{refused}", t.advice);
        admitted(&format!("{OVER}{followed}"));
    }
    holds(
        &the_refusal(&format!("{OVER}{}", block(&[&h, &sum]))).finding,
        "`h` never calls `sum`, directly or through another function",
    );
    // (functions that call each other are named together, after what they call)
    let (aa, bb) = (on_n("aa", "add2 (bb n) (h n)"), on_n("bb", "aa n"));
    let others = ["u", "v", "w"].map(|f| on_n(f, "aa (suc n)"));
    let all = block(&[&aa, &bb, &h, &others[0], &others[1], &others[2]]);
    let plus = add.replace("add", "add2");
    holds(
        &the_refusal(&format!("{OVER}{plus}{all}")).advice,
        "declare `h`, `aa`, `bb` before the block",
    );
    // (a hole may be the call back)
    let open = format!("{OVER}{}", block(&[&on_n("h", "?"), &sum]));
    holds(&told_with(&open, true)[0].finding, "is not structural");
    // (a call on a cycle is told as ever, though a helper stands beside it)
    let t = the_refusal(&format!(
        "{OVER}{}",
        block(&[&on_n("f", "g (h n)"), &g, &h])
    ));
    holds(&t.finding, "the call `g (h n)` is not structural");
}

/// #32: A `mutual` block is cut by the CONNECTED COMPONENTS of its call graph, read UNDIRECTEDLY
/// (the matches specification, 11.9, Open 5). A call joins the member that makes it with the member
/// it runs to, whichever way it runs. Members that no call joins are each admitted on their own, a
/// part that is a true cycle is compiled together, and a one-way dependency keeps the block whole.
/// These are the shapes the cut turns on.
#[test]
fn a_block_is_cut_by_the_components_of_its_calls_read_undirected() {
    // (a) #32's repro: `f` recurses on ℕ and `k` on Bool, and no call joins them. Taken as one
    //     block they are two data types; cut, each part stands alone and is admitted.
    admitted(
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
data Bool : Type 0 where
  true false : Bool
mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = suc (f n)
  k : Bool → Bool
  k true = false
  k false = true
"#,
    );
    // (b) a true cycle beside a member no call joins: the cycle is compiled together and the lone
    //     member goes by 11.3, and both are admitted.
    admitted(
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = g n
  g : ℕ → ℕ
  g zero = zero
  g (suc n) = f n
  len : ℕ → ℕ
  len zero = zero
  len (suc n) = len n
"#,
    );
    // (c) two independent cycles: the cut parts them, and each part is a true cycle compiled together.
    admitted(
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = g n
  g : ℕ → ℕ
  g zero = zero
  g (suc n) = f n
  h : ℕ → ℕ
  h zero = zero
  h (suc n) = i n
  i : ℕ → ℕ
  i zero = zero
  i (suc n) = h n
"#,
    );
    // (d) a one-way dependency: `g` calls `f` and `f` never calls `g`. Read undirected the call
    //     joins them, so the block is kept whole and admitted as ever — the cut does not part it.
    admitted(
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = suc (f n)
  g : ℕ → ℕ
  g zero = zero
  g (suc n) = f n
"#,
    );
    // (e) a true cycle whose call is not structural is still refused: the cut parts no cycle.
    let t = the_refusal(
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = g n
  g : ℕ → ℕ
  g zero = zero
  g (suc n) = f (suc (suc n))
"#,
    );
    holds(&t.finding, "is not structural");
}

/// #488: a part of a cut block is renumbered within itself, so a refusal the part makes must be told
/// at the whole block's members. Here the refused cycle stands after a lone member: told at the part's
/// own numbers it would name `len` (member 0 of the block) where it means `f` and `g`.
#[test]
fn a_refusal_in_a_later_part_names_that_parts_members() {
    let t = the_refusal(
        r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
mutual
  len : ℕ → ℕ
  len zero = zero
  len (suc n) = len n
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = g n
  g : ℕ → ℕ
  g zero = zero
  g (suc n) = f (suc (suc n))
"#,
    );
    holds(&t.finding, "is not structural");
    let all = format!("{} {} {}", t.finding, t.advice, t.words);
    assert!(!all.contains("`len`"), "the part's numbers leaked: {all}");
    assert!(
        all.contains("`f`") || all.contains("`g`"),
        "no member of the part is named: {all}"
    );
}

/// A `mutual` block of functions for which no recursion is found is told THE REASON THAT HOLDS, WHERE IT HOLDS, and nothing untrue is said of a call (the matches specification, 11.9.2, 3). A row:
/// what it shows; the block; the function that bears the refusal, its code, and the text at which it begins; what was found, whole; what to write, whole; and EACH WAY THAT IS ADVISED, TAKEN AS AN AUTHOR
/// WOULD TAKE IT, AND ADMITTED.
#[test]
fn a_block_that_no_recursion_serves_is_told_the_reason_that_holds_where_it_holds() {
    const OVER: &str = r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
data Bool : Type 0 where
  true false : Bool
data ⊥ : Type 0 where
plus : ℕ → ℕ → ℕ
plus zero n = n
plus (suc m) n = suc (plus m n)
mutual
  data T1 : Type 0 where
    t0 : T1
    t1 : T2 → T1
  data T2 : Type 0 where
    u1 : T1 → T2
  data T3 : Type 0 where
    base : T3
    loop : (i : 𝕀) → T3 [ i = 0 ↦ base | i = 1 ↦ base ]
"#;
    #[allow(clippy::type_complexity)]
    let rows: &[(&str, &str, (&str, &str, &str), &str, &str, &[(&str, &str)])] = &[
        (
            "a later function's call of an earlier one passes no part of its clause's patterns; the earlier function's call is blameless",
            r#"mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = g n
  g : ℕ → ℕ
  g zero = zero
  g (suc n) = f (suc (suc n))
"#,
            ("g", "match-not-structural", "f (suc (suc n))"),
            "the call `f (suc (suc n))` is not structural: nothing that it passes is a proper part of a pattern of the clause in which it stands (antt reads the text of the call against the patterns, and no value)",
            "pass `f`, at an argument on which it matches, a variable that a pattern of the clause binds at a recursive field",
            &[(
                "a variable of the pattern is passed",
                r#"mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = g n
  g : ℕ → ℕ
  g zero = zero
  g (suc n) = f n
"#,
            )],
        ),
        (
            "of two such calls the first in the text is told",
            r#"mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = g n
  g : ℕ → ℕ
  g zero = zero
  g (suc n) = plus (f (suc n)) (g (suc (suc n)))
"#,
            ("g", "match-not-structural", "f (suc n)"),
            "the call `f (suc n)` is not structural: nothing that it passes is a proper part of a pattern of the clause in which it stands (antt reads the text of the call against the patterns, and no value)",
            "pass `f`, at an argument on which it matches, a variable that a pattern of the clause binds at a recursive field",
            &[(
                "both pass a variable of the pattern",
                r#"mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = g n
  g : ℕ → ℕ
  g zero = zero
  g (suc n) = plus (f n) (g n)
"#,
            )],
        ),
        (
            "a function's call of itself passes a part of another argument's pattern",
            r#"mutual
  f : ℕ → ℕ → ℕ
  f zero m = zero
  f (suc n) m = f m n
  g : ℕ → ℕ
  g zero = zero
  g (suc n) = f n n
"#,
            ("f", "match-not-structural", "f m n"),
            "the call `f m n` is not structural: at no argument is what it passes a proper part of that argument's own pattern (antt reads the text of the call against the patterns; a blank argument counts as what unification forces, any other blank as the pattern again)",
            "write the pattern's own variable at the argument that gets smaller; if only a size gets smaller, match on an index or an added number that counts it, and pass the smaller number at the call",
            &[(
                "the pattern's own variable at the argument that gets smaller",
                r#"mutual
  f : ℕ → ℕ → ℕ
  f zero m = zero
  f (suc n) m = f n m
  g : ℕ → ℕ
  g zero = zero
  g (suc n) = f n n
"#,
            )],
        ),
        (
            "a function's call of itself, in a path constructor's clause, passes no part (no variable of that pattern is at the function's own type: what is admitted is the value written out)",
            r#"mutual
  data MA (A : Type 0) : Type 0 where
    ma0 : ℕ → MA A
    ma1 : MB A → MA A
    map : (k : ℕ) (i : 𝕀) → MA A [ i = 0 ↦ ma0 k | i = 1 ↦ ma0 k ]
  data MB (A : Type 0) : Type 0 where
    mb0 : MB A
    mb1 : MA A → MB A → MB A
    mbp : (x : MA A) (i : 𝕀) → MB A [ i = 0 ↦ mb1 x mb0 | i = 1 ↦ mb1 x mb0 ]
abbrev mutual
  fa : (A : Type 0) (t : ℕ) (y : MA A) → ℕ
  fa A t (ma0 k) = plus k t
  fa A t (map k i) = plus k t
  fa A t (ma1 b) = fb A t b
  fb : (A : Type 0) (t : ℕ) (y : MB A) → ℕ
  fb A t mb0 = t
  fb A t (mb1 x r) = plus (fa A t x) (fb A t r)
  fb A t (mbp x i) = plus (fa A t x) (fb A t mb0)
"#,
            ("fb", "match-not-structural", "fb A t mb0"),
            "the call `fb A t mb0` is not structural: at no argument is what it passes a proper part of that argument's own pattern (antt reads the text of the call against the patterns; a blank argument counts as what unification forces, any other blank as the pattern again)",
            "if the call passes an end of `mbp`, or a part of one, write the call's value in its place (define it above if it is long): an end is no part of the pattern. Else write the pattern's own variable at the argument that gets smaller; if only a size gets smaller, match on an index or an added number that counts it, and pass the smaller number at the call",
            &[(
                "the value written out",
                r#"mutual
  data MA (A : Type 0) : Type 0 where
    ma0 : ℕ → MA A
    ma1 : MB A → MA A
    map : (k : ℕ) (i : 𝕀) → MA A [ i = 0 ↦ ma0 k | i = 1 ↦ ma0 k ]
  data MB (A : Type 0) : Type 0 where
    mb0 : MB A
    mb1 : MA A → MB A → MB A
    mbp : (x : MA A) (i : 𝕀) → MB A [ i = 0 ↦ mb1 x mb0 | i = 1 ↦ mb1 x mb0 ]
abbrev mutual
  fa : (A : Type 0) (t : ℕ) (y : MA A) → ℕ
  fa A t (ma0 k) = plus k t
  fa A t (map k i) = plus k t
  fa A t (ma1 b) = fb A t b
  fb : (A : Type 0) (t : ℕ) (y : MB A) → ℕ
  fb A t mb0 = t
  fb A t (mb1 x r) = plus (fa A t x) (fb A t r)
  fb A t (mbp x i) = plus (fa A t x) t
"#,
            )],
        ),
        (
            "a function that matches nothing, and that the block calls",
            r#"mutual
  f : ℕ → ℕ
  f x = x
  g : ℕ → ℕ
  g zero = zero
  g (suc n) = f n
"#,
            (
                "f",
                "match-mutual-function-has-no-argument-to-recurse-on",
                "f",
            ),
            "`f` stands in a `mutual` block, each of whose functions recurses on one of its arguments, and it has none to recurse on: no clause of it matches an argument on a constructor",
            "declare `f` before the block",
            &[(
                "before the block",
                r#"f : ℕ → ℕ
f x = x
mutual
  g : ℕ → ℕ
  g zero = zero
  g (suc n) = f n
"#,
            )],
        ),
        (
            "a function that matches nothing, calls the block and is called by it",
            r#"mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = g n
  g : ℕ → ℕ
  g n = f n
"#,
            (
                "g",
                "match-mutual-function-has-no-argument-to-recurse-on",
                "g",
            ),
            "`g` stands in a `mutual` block, each of whose functions recurses on one of its arguments, and it has none to recurse on: no clause of it matches an argument on a constructor",
            "write the body of `g` in place of the calls of it in the block's other functions, and declare it after the block",
            &[(
                "its body in place of the call, and itself after the block",
                r#"mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = f n
g : ℕ → ℕ
g n = f n
"#,
            )],
        ),
        (
            "a tuple pattern is no constructor's",
            r#"mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = g (n , n)
  g : ℕ × ℕ → ℕ
  g (a , b) = f a
"#,
            (
                "g",
                "match-mutual-function-has-no-argument-to-recurse-on",
                "g",
            ),
            "`g` stands in a `mutual` block, each of whose functions recurses on one of its arguments, and it has none to recurse on: no clause of it matches an argument on a constructor",
            "write the body of `g` in place of the calls of it in the block's other functions, and declare it after the block",
            &[(
                "its body in place of the call, and itself after the block",
                r#"mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = f n
g : ℕ × ℕ → ℕ
g (a , b) = f a
"#,
            )],
        ),
        (
            "a call gets smaller only from an argument on which its own function cannot recurse",
            r#"mutual
  a : T1 → Bool → ℕ
  a t0 true = zero
  a (t1 x) true = b x
  a y false = zero
  b : T2 → ℕ
  b (u1 x) = a x true
"#,
            ("a", "match-no-choice-of-arguments-serves-the-calls", "b x"),
            "the call `b x` is not structural: it gets smaller only where the recursion cannot go. What it passes at argument 1 of `b` is a proper part of the pattern at argument 1 of `a`, but a recursion on argument 1 of `a` would have to be the function's first match, because the type is declared in a `mutual` block that has a path constructor, and some clause writes no constructor there",
            "write a constructor at argument 1 in every clause of `a`",
            &[(
                "a constructor in every clause",
                r#"mutual
  a : T1 → Bool → ℕ
  a t0 true = zero
  a (t1 x) true = b x
  a t0 false = zero
  a (t1 x) false = zero
  b : T2 → ℕ
  b (u1 x) = a x true
"#,
            )],
        ),
        (
            "a call gets smaller only at an argument on which the function that it calls does not match",
            r#"mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = g n zero
  g : ℕ → ℕ → ℕ
  g a zero = zero
  g a (suc b) = f b
"#,
            (
                "f",
                "match-no-choice-of-arguments-serves-the-calls",
                "g n zero",
            ),
            "the call `g n zero` is not structural: it gets smaller only where the recursion cannot go. What it passes at argument 1 of `g` is a proper part of the pattern at argument 1 of `f`, but no clause of `g` writes a constructor at argument 1",
            "match on argument 1 in the clauses of `g`, or pass the part of the pattern at an argument on which `g` matches",
            &[
                (
                    "the function that is called matches there",
                    r#"mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = g n zero
  g : ℕ → ℕ → ℕ
  g zero zero = zero
  g (suc a) zero = zero
  g zero (suc b) = zero
  g (suc a) (suc b) = f a
"#,
                ),
                (
                    "the part is passed where it matches",
                    r#"mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = g zero n
  g : ℕ → ℕ → ℕ
  g a zero = zero
  g a (suc b) = f b
"#,
                ),
            ],
        ),
        (
            "a call gets smaller only at an argument before which another is matched in every clause",
            r#"mutual
  a : ℕ → T1 → ℕ
  a zero t0 = zero
  a zero (t1 x) = zero
  a (suc n) t0 = zero
  a (suc n) (t1 x) = b n x
  b : ℕ → T2 → ℕ
  b zero (u1 y) = zero
  b (suc m) (u1 y) = a (suc m) y
"#,
            (
                "b",
                "match-no-choice-of-arguments-serves-the-calls",
                "a (suc m) y",
            ),
            "the call `a (suc m) y` is not structural: it gets smaller only where the recursion cannot go. What it passes at argument 2 of `a` is a proper part of the pattern at argument 2 of `b`, but a recursion on argument 2 of `a` would have to be the function's first match, because the type is declared in a `mutual` block that has a path constructor, and every clause writes a constructor at an earlier argument too, which is matched first",
            "declare argument 2 before the other arguments of `a`",
            &[(
                "that argument is declared first",
                r#"mutual
  a : T1 → ℕ → ℕ
  a t0 zero = zero
  a (t1 x) zero = zero
  a t0 (suc n) = zero
  a (t1 x) (suc n) = b n x
  b : ℕ → T2 → ℕ
  b zero (u1 y) = zero
  b (suc m) (u1 y) = a y (suc m)
"#,
            )],
        ),
        (
            "two calls in one clause get smaller from two arguments; the block's third call is not named",
            r#"mutual
  f : ℕ → ℕ → ℕ
  f zero b = zero
  f (suc a) zero = zero
  f (suc a) (suc b) = plus (g a) (g b)
  g : ℕ → ℕ
  g zero = zero
  g (suc n) = f n n
"#,
            ("f", "match-no-choice-of-arguments-serves-the-calls", "g a"),
            "each function of a `mutual` block recurses on one of its arguments, and no choice of those arguments serves these calls together: `g a` passes, at argument 1 of `g`, a proper part of the pattern at argument 1 of `f`; `g b` passes, at argument 1 of `g`, a proper part of the pattern at argument 2 of `f`",
            "change one of the calls `g a`, `g b`, or the patterns of its clause, so that all of them get smaller along one argument of each function",
            &[(
                "one of the two is changed",
                r#"mutual
  f : ℕ → ℕ → ℕ
  f zero b = zero
  f (suc a) zero = zero
  f (suc a) (suc b) = plus (g a) (g a)
  g : ℕ → ℕ
  g zero = zero
  g (suc n) = f n n
"#,
            )],
        ),
        (
            "a function's call of itself and its call of another get smaller from two arguments",
            r#"mutual
  f : ℕ → ℕ → ℕ
  f zero b = zero
  f (suc a) zero = g a
  f (suc a) (suc b) = f (suc (suc a)) b
  g : ℕ → ℕ
  g zero = zero
  g (suc m) = f m m
"#,
            ("f", "match-no-choice-of-arguments-serves-the-calls", "g a"),
            "each function of a `mutual` block recurses on one of its arguments, and no choice of those arguments serves these calls together: `g a` passes, at argument 1 of `g`, a proper part of the pattern at argument 1 of `f`; `f (suc (suc a)) b` gets smaller at argument 2 of `f`",
            "change one of the calls `g a`, `f (suc (suc a)) b`, or the patterns of its clause, so that all of them get smaller along one argument of each function",
            &[(
                "one of the two is changed",
                r#"mutual
  f : ℕ → ℕ → ℕ
  f zero b = zero
  f (suc a) zero = g a
  f (suc a) (suc b) = f a b
  g : ℕ → ℕ
  g zero = zero
  g (suc m) = f m m
"#,
            )],
        ),
        (
            "each call can be served, and the two cannot be served together",
            r#"mutual
  f : ℕ → ℕ → ℕ
  f zero b = zero
  f (suc a) zero = zero
  f (suc a) (suc b) = g a b
  g : ℕ → ℕ → ℕ
  g zero b = zero
  g (suc a) zero = zero
  g (suc a) (suc b) = f b a
"#,
            (
                "f",
                "match-no-choice-of-arguments-serves-the-calls",
                "g a b",
            ),
            "each function of a `mutual` block recurses on one of its arguments, and no choice of those arguments serves these calls together: `g a b` passes, at argument 1 of `g`, a proper part of the pattern at argument 1 of `f`, or at argument 2 of `g`, a proper part of the pattern at argument 2 of `f`; `f b a` passes, at argument 2 of `f`, a proper part of the pattern at argument 1 of `g`, or at argument 1 of `f`, a proper part of the pattern at argument 2 of `g`",
            "change one of the calls `g a b`, `f b a`, or the patterns of its clause, so that all of them get smaller along one argument of each function",
            &[(
                "one of the two is changed",
                r#"mutual
  f : ℕ → ℕ → ℕ
  f zero b = zero
  f (suc a) zero = zero
  f (suc a) (suc b) = g a b
  g : ℕ → ℕ → ℕ
  g zero b = zero
  g (suc a) zero = zero
  g (suc a) (suc b) = f a b
"#,
            )],
        ),
        (
            "a call into a function at an argument from which that function's own call does not get smaller",
            r#"mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = g n (suc zero)
  g : ℕ → ℕ → ℕ
  g zero zero = zero
  g (suc a) zero = zero
  g (suc a) (suc b) = g (suc (suc a)) b
  g zero (suc b) = f b
"#,
            (
                "f",
                "match-no-choice-of-arguments-serves-the-calls",
                "g n (suc zero)",
            ),
            "each function of a `mutual` block recurses on one of its arguments, and no choice of those arguments serves these calls together: `g n (suc zero)` passes, at argument 1 of `g`, a proper part of the pattern at argument 1 of `f`; `g (suc (suc a)) b` gets smaller at argument 2 of `g`",
            "change one of the calls `g n (suc zero)`, `g (suc (suc a)) b`, or the patterns of its clause, so that all of them get smaller along one argument of each function",
            &[(
                "one of the two is changed",
                r#"mutual
  f : ℕ → ℕ
  f zero = zero
  f (suc n) = g (suc zero) n
  g : ℕ → ℕ → ℕ
  g zero zero = zero
  g (suc a) zero = zero
  g (suc a) (suc b) = g (suc (suc a)) b
  g zero (suc b) = f b
"#,
            )],
        ),
    ];
    for (shows, block, (declaration, code, at), finding, advice, ways) in rows {
        let text = format!("{OVER}{block}");
        let t = the_refusal(&text);
        assert_eq!((&*t.declaration, t.code), (*declaration, *code), "{shows}");
        assert!(text[t.span.0 as usize..].starts_with(at), "{shows}");
        assert_eq!((&*t.finding, &*t.advice), (*finding, *advice), "{shows}");
        for (way, mended) in *ways {
            let all = told(&format!("{OVER}{mended}"));
            assert!(all.is_empty(), "{shows}: {way}:\n{}", said(&all));
        }
    }
}

/// One of the two ways that are advised where a call gets smaller only at an argument on which its callee does not match can lead on: here the callee's own call then pulls the other way. The
/// next refusal says so, of both calls, and the other way is admitted.
#[test]
fn to_match_where_a_call_gets_smaller_can_set_it_against_another_call() {
    let over = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n";
    let block = |call: &str, g: &str| {
        format!(
            "{over}mutual\n  f : ℕ → ℕ\n  f zero = zero\n  f (suc n) = {call}\n  g : ℕ → ℕ → ℕ\n{g}"
        )
    };
    let matches_the_second = "  g a zero = zero\n  g a (suc b) = f b\n";
    let matches_both = "  g zero zero = zero\n  g (suc a) zero = zero\n  g zero (suc b) = f b\n  g (suc a) (suc b) = f b\n";
    let t = the_refusal(&block("g n zero", matches_the_second));
    assert_eq!(t.code, "match-no-choice-of-arguments-serves-the-calls");
    holds(
        &t.finding,
        "no clause of `g` writes a constructor at argument 1",
    );
    let t = the_refusal(&block("g n zero", matches_both));
    assert_eq!(t.code, "match-no-choice-of-arguments-serves-the-calls");
    holds(
        &t.finding,
        "`g n zero` passes, at argument 1 of `g`, a proper part of the pattern at argument 1 of `f`; `f b` passes, at argument 1 of `f`, a proper part of the pattern at argument 2 of `g`",
    );
    admitted(&block("g zero n", matches_the_second));
}

// ---------------------------------------------------------------- under a written motive a case is named with its constructor

const NAT: &str = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n";

/// Under a written motive each constructor's cases are a match of their own, over its fields (matches §12.1). A case that is missing among them is told with its constructor, as the case to paste; pasted
/// before the last bracket, each is admitted.
#[test]
fn a_case_missing_under_a_written_motive_is_told_with_its_constructor() {
    let rows: &[(&str, &str, &[&str])] = &[
        (
            "a case two deep",
            "f : ℕ → ℕ\nf n = elim n as (λ _. ℕ) [ zero ↦ zero | suc zero ↦ n ]\n",
            &["suc (suc _)"],
        ),
        (
            "two cases of one constructor",
            "data P : Type 0 where\n  mk : ℕ → ℕ → P\nf : P → ℕ\nf p = elim p as (λ _. ℕ) [ mk zero zero ↦ zero ]\n",
            &["mk zero (suc _)", "mk (suc _) _"],
        ),
        (
            "an implicit field",
            "data Vec (A : Type 0) : ℕ → Type 0 where\n  nil : Vec A zero\n  cons : {n : ℕ} → A → Vec A n → Vec A (suc n)\nf : (n : ℕ) → Vec ℕ n → ℕ\nf n xs = elim xs as (λ k _. ℕ) [ nil ↦ zero | cons zero ys ↦ zero ]\n",
            &["cons (suc _) ys"],
        ),
        (
            "two types in scope have a `cons`",
            "data List (A : Type 0) : Type 0 where\n  nil : List A\n  cons : A → List A → List A\ndata Vec (A : Type 0) : ℕ → Type 0 where\n  nil : Vec A zero\n  cons : {n : ℕ} → A → Vec A n → Vec A (suc n)\nf : (n : ℕ) → Vec ℕ n → ℕ\nf n xs = elim xs as (λ k _. ℕ) [ nil ↦ zero | cons zero ys ↦ zero ]\n",
            &["cons (suc _) ys"],
        ),
        (
            "and with as many fields",
            "data A : Type 0 where\n  mk : ℕ → ℕ → ℕ → A\ndata B : ℕ → Type 0 where\n  mk : {n : ℕ} → ℕ → ℕ → B n\nf : (k : ℕ) → B k → ℕ\nf k b = elim b as (λ j _. ℕ) [ mk zero y ↦ y ]\n",
            &["mk {n = n} (suc _) y"],
        ),
        (
            "an operator",
            "infixr 5 ◌∷◌\ndata L : Type 0 where\n  [] : L\n  ◌∷◌ : ℕ → L → L\nf : L → ℕ\nf xs = elim xs as (λ _. ℕ) [ [] ↦ zero | zero ∷ ys ↦ zero ]\n",
            &["suc _ ∷ ys"],
        ),
        (
            "the outer of two, after the inner was read",
            "data P : Type 0 where\n  mk : ℕ → P\ndata Q : Type 0 where\n  mq : ℕ → Q\nf : P → Q → ℕ\nf p q = elim p as (λ _. ℕ) [ mk zero ↦ elim q as (λ _. ℕ) [ mq k ↦ k ] ]\n",
            &["mk (suc _)"],
        ),
    ];
    for (shows, rest, cases) in rows {
        let text = format!("{NAT}{rest}");
        let t = the_refusal(&text);
        assert_eq!(t.code, "match-missing-case", "{shows}");
        let advice = match cases {
            [one] => format!("write the case `{one} ↦ …`"),
            _ => (cases.iter()).fold("write the cases:".to_string(), |said, case| {
                format!("{said}\n  {case} ↦ …")
            }),
        };
        assert_eq!(t.advice, advice, "{shows}");
        let (before, _) = text.rsplit_once(" ]").expect("the form's last bracket");
        let pasted: String = cases.iter().map(|c| format!(" | {c} ↦ zero")).collect();
        admitted(&format!("{before}{pasted} ]\n"));
    }
    // a path constructor's case: its faces ask for the end point's value, which is `zero`
    let path = format!(
        "{NAT}{}",
        "data C : Type 0 where\n  pt : ℕ → C\n  seg : (n : ℕ) (j : 𝕀) → C [ j = 0 ↦ pt n | j = 1 ↦ pt n ]\nf : C → ℕ\nf c = elim c as (λ _. ℕ) [ pt n ↦ zero | seg zero j ↦ zero ]\n"
    );
    assert_eq!(
        the_refusal(&path).advice,
        "write the case `seg (suc _) j ↦ …`"
    );
    admitted(&path.replace("j ↦ zero ]", "j ↦ zero | seg (suc _) j ↦ zero ]"));
    // what the case is to hold is said too, where no constructor fits a field's type
    let empty = format!(
        "{NAT}{}",
        "data ⊥ : Type 0 where\ndata E : Type 0 where\n  a : E\n  b : ⊥ → E\ndata P : Type 0 where\n  mk : E → P\nf : P → ℕ\nf p = elim p as (λ _. ℕ) [ mk a ↦ zero ]\n"
    );
    assert_eq!(
        the_refusal(&empty).advice,
        "write the case `mk (b x') ↦ elim x' [ ]`"
    );
    admitted(&empty.replace("a ↦ zero ]", "a ↦ zero | mk (b x') ↦ elim x' [ ] ]"));
    // a case that claims to be absurd and is not: the cases to write stand in its place, as where no motive is written
    let absurd = format!(
        "{NAT}{}",
        "data P : Type 0 where\n  mk : ℕ → ℕ → P\nf : P → ℕ\nf p = elim p as (λ _. ℕ) [ mk a b ↦ elim b [ ] ]\n"
    );
    let advice = "write the cases:\n  mk a zero ↦ …\n  mk a (suc _) ↦ …";
    assert_eq!(the_refusal(&absurd).advice, advice);
    let no_motive = absurd.replace(" as (λ _. ℕ)", "");
    assert_eq!(the_refusal(&no_motive).advice, advice);
    admitted(&absurd.replace(
        "mk a b ↦ elim b [ ]",
        "mk a zero ↦ zero | mk a (suc _) ↦ zero",
    ));
}

/// An `elim` in a case's body is a match of its own: a case that it lacks goes by ITS constructor, with a motive and with none; and one in a clause's body lends the function nothing.
#[test]
fn a_case_missing_in_an_inner_elim_goes_by_its_own_constructor() {
    for rest in [
        "data P : Type 0 where\n  mk : ℕ → P\ndata Q : Type 0 where\n  mq : ℕ → Q\nf : P → Q → ℕ\nf p q = elim p as (λ _. ℕ) [ mk n ↦ elim q as (λ _. ℕ) [ mq zero ↦ n ] ]\n",
        "data P : Type 0 where\n  mk : ℕ → P\ndata Q : Type 0 where\n  mq : ℕ → Q\nf : P → Q → ℕ\nf p q = elim p as (λ _. ℕ) [ mk n ↦ elim q [ mq zero ↦ n ] ]\n",
    ] {
        let text = format!("{NAT}{rest}");
        assert_eq!(the_refusal(&text).advice, "write the case `mq (suc _) ↦ …`");
        admitted(&text.replace("↦ n ] ]", "↦ n | mq (suc _) ↦ n ] ]"));
    }
    let in_a_clause = "data P : Type 0 where\n  mk : ℕ → P\ndata Q : Type 0 where\n  mq : ℕ → Q\nf : ℕ → Q → ℕ\nf zero q = elim q as (λ _. ℕ) [ mq k ↦ k ]\n";
    assert_eq!(
        the_refusal(&format!("{NAT}{in_a_clause}")).advice,
        "write the clause `f (suc _) q = …`"
    );
}

/// Cases that overlap under a written motive are told what they all match, with its constructor, and by the names that the last of them writes.
#[test]
fn cases_that_overlap_under_a_written_motive_are_told_the_constructor() {
    for (rest, said) in [
        (
            "f : ℕ → ℕ\nf n = elim n as (λ _. ℕ) [ zero ↦ zero | zero ↦ n | suc k ↦ k ]\n",
            "cases 1, 2 all match `zero`",
        ),
        (
            "f : ℕ → ℕ\nf n = elim n as (λ _. ℕ) [ zero ↦ zero | suc k ↦ k | suc m ↦ n ]\n",
            "cases 2, 3 all match `suc m`",
        ),
        (
            "f : ℕ → ℕ\nf n = elim n as (λ _. ℕ) [ zero ↦ zero | suc zero ↦ n | suc (suc k) ↦ k | suc (suc m) ↦ m ]\n",
            "cases 3, 4 all match `suc (suc m)`",
        ),
        (
            "data List (A : Type 0) : Type 0 where\n  nil : List A\n  cons : A → List A → List A\ndata Vec (A : Type 0) : ℕ → Type 0 where\n  nil : Vec A zero\n  cons : {n : ℕ} → A → Vec A n → Vec A (suc n)\nf : List ℕ → ℕ\nf xs = elim xs as (λ _. ℕ) [ nil ↦ zero | nil ↦ zero | cons x ys ↦ x ]\n",
            "cases 1, 2 all match `nil`",
        ),
        (
            "data List (A : Type 0) : Type 0 where\n  nil : List A\n  cons : A → List A → List A\ndata Vec (A : Type 0) : ℕ → Type 0 where\n  nil : Vec A zero\n  cons : {n : ℕ} → A → Vec A n → Vec A (suc n)\nf : (n : ℕ) → Vec ℕ n → ℕ\nf n xs = elim xs as (λ k _. ℕ) [ nil ↦ zero | cons x ys ↦ x | cons y zs ↦ y ]\n",
            "cases 2, 3 all match `cons {n = n'} y zs`",
        ),
        (
            "data S¹ : Type 0 where\n  base : S¹\n  loop : (i : 𝕀) → S¹ [ i = 0 ↦ base | i = 1 ↦ base ]\nf : S¹ → ℕ\nf x = elim x as (λ _. ℕ) [ base ↦ zero | loop i ↦ zero | loop j ↦ zero ]\n",
            "cases 2, 3 all match `loop j`",
        ),
        (
            "mutual\n  data Tree : Type 0 where\n    leaf : ℕ → Tree\n    node : Forest → Tree\n\n  data Forest : Type 0 where\n    nil : Forest\n    cons : Tree → Forest → Forest\n\na : Tree → ℕ\na t = elim t as (λ _. ℕ) (λ _. ℕ) [ leaf n ↦ n | node (f → h) ↦ h | nil ↦ zero | nil ↦ zero | cons u (g → k) ↦ k ]\n",
            "cases 3, 4 all match `nil`",
        ),
        (
            "data P : Type 0 where\n  mk : ℕ → P\ndata Q : Type 0 where\n  mq : ℕ → Q\nf : P → Q → ℕ\nf p q = elim p as (λ _. ℕ) [ mk zero ↦ elim q as (λ _. ℕ) [ mq k ↦ k ] | mk (suc a) ↦ a | mk (suc b) ↦ b ]\n",
            "cases 2, 3 all match `mk (suc b)`",
        ),
        (
            "data A : Type 0 where\n  mk : ℕ → ℕ → A\ndata B : ℕ → Type 0 where\n  mk : {n : ℕ} → ℕ → B n\nf : (k : ℕ) → B k → ℕ\nf k b = elim b as (λ j _. ℕ) [ mk x ↦ x | mk y ↦ y ]\n",
            "cases 1, 2 all match `mk {n = n} y`",
        ),
    ] {
        let t = the_refusal(&format!("{NAT}{rest}"));
        assert_eq!(t.code, "match-overlap", "{rest}");
        assert_eq!(
            t.finding,
            format!("{said}: the first takes it, so the others can never apply")
        );
    }
}

/// With a motive for each type of a `mutual` block, a constructor that is left out may be another type's than the scrutinee's: then the block is spoken of.
#[test]
fn a_constructor_of_another_type_of_the_block_is_not_called_the_scrutinees() {
    let block = format!(
        "{NAT}{}",
        "mutual\n  data Tree : Type 0 where\n    leaf : ℕ → Tree\n    node : Forest → Tree\n\n  data Forest : Type 0 where\n    nil : Forest\n    cons : Tree → Forest → Forest\n\n"
    );
    let cases = |cases: &str| {
        format!("{block}a : Tree → ℕ\na t = elim t as (λ _. ℕ) (λ _. ℕ) [ {cases} ]\n")
    };
    let t = the_refusal(&cases("leaf n ↦ n | node (f → h) ↦ h | nil ↦ zero"));
    holds(
        &t.finding,
        "an `elim … as` with a motive for each type has a case for every constructor of the `mutual` block of `Tree`, and none is written for `cons`",
    );
    assert_eq!(t.advice, "write the case `cons _ _ ↦ …`");
    admitted(&cases(
        "leaf n ↦ n | node (f → h) ↦ h | nil ↦ zero | cons _ _ ↦ zero",
    ));
    let t = the_refusal(&cases("node (f → h) ↦ h | nil ↦ zero | cons _ _ ↦ zero"));
    holds(
        &t.finding,
        "an `elim … as` has a case for every constructor of `Tree`, and none is written for `leaf`",
    );
}

/// An index of the recursion's type that is a variable at a cubical subtype is told as that, and both ways that are advised are admitted: where the subtype's dimension is a
/// module's parameter, where it is the function's own argument, and beneath a constructor. Where a call changes the variable, the second way is the one.
#[test]
fn a_variable_at_a_pretype_in_an_index_is_told_as_that() {
    let over = format!(
        "{NAT}{}",
        "data Lz : ℕ → ℕ → Type 0 where\n  z0 : (n m : ℕ) → Lz n m\n  z1 : (n m : ℕ) → Lz (suc n) m → Lz (suc (suc n)) m\n"
    );
    for (refused, as_a_parameter, at_the_type) in [
        (
            "mod _ (i : 𝕀) where\n  g : (q : ℕ) (s : ℕ [ i = 0 ↦ zero ]) (x : Lz (suc q) s) → ℕ\n  g q s (z0 k m) = zero\n  g q s (z1 k m t) = suc (g k s t)\n",
            "mod _ (i : 𝕀) (s : ℕ [ i = 0 ↦ zero ]) where\n  g : (q : ℕ) (x : Lz (suc q) s) → ℕ\n  g q (z0 k m) = zero\n  g q (z1 k m t) = suc (g k t)\n",
            "mod _ (i : 𝕀) where\n  g : (q : ℕ) (s : ℕ) (x : Lz (suc q) s) → ℕ\n  g q s (z0 k m) = zero\n  g q s (z1 k m t) = suc (g k s t)\n",
        ),
        (
            "g : (i : 𝕀) (q : ℕ) (s : ℕ [ i = 0 ↦ zero ]) (x : Lz (suc q) s) → ℕ\ng i q s (z0 k m) = zero\ng i q s (z1 k m t) = suc (g i k s t)\n",
            "mod _ (i : 𝕀) (s : ℕ [ i = 0 ↦ zero ]) where\n  g : (q : ℕ) (x : Lz (suc q) s) → ℕ\n  g q (z0 k m) = zero\n  g q (z1 k m t) = suc (g k t)\n",
            "g : (i : 𝕀) (q : ℕ) (s : ℕ) (x : Lz (suc q) s) → ℕ\ng i q s (z0 k m) = zero\ng i q s (z1 k m t) = suc (g i k s t)\n",
        ),
        (
            "mod _ (i : 𝕀) where\n  g : (q : ℕ) (s : ℕ [ i = 0 ↦ zero ]) (x : Lz (suc q) (suc s)) → ℕ\n  g q s (z0 k m) = zero\n  g q s (z1 k m t) = suc (g k s t)\n",
            "mod _ (i : 𝕀) (s : ℕ [ i = 0 ↦ zero ]) where\n  g : (q : ℕ) (x : Lz (suc q) (suc s)) → ℕ\n  g q (z0 k m) = zero\n  g q (z1 k m t) = suc (g k t)\n",
            "mod _ (i : 𝕀) where\n  g : (q : ℕ) (s : ℕ) (x : Lz (suc q) (suc s)) → ℕ\n  g q s (z0 k m) = zero\n  g q s (z1 k m t) = suc (g k s t)\n",
        ),
    ] {
        let t = the_refusal(&format!("{over}{refused}"));
        assert_eq!(
            t.code,
            "match-index-of-the-recursion-is-neither-fixed-nor-a-variable"
        );
        holds(
            &t.finding,
            "index 2 of its type holds `s`, a variable at the pretype `ℕ [ i = 0 ↦ 0 ]`: a recursion binds the variables in its argument's indices again, and one at a pretype cannot be bound again",
        );
        assert_eq!(
            t.advice,
            "declare `s` as a module's parameter, with whatever its type names, if every call passes it on as it is; else give it the type `ℕ`"
        );
        admitted(&format!("{over}{as_a_parameter}"));
        admitted(&format!("{over}{at_the_type}"));
    }
    let changes_it = format!(
        "{NAT}{}",
        "data Dn : ℕ → Type 0 where\n  d0 : (m : ℕ) → Dn m\n  d1 : (m : ℕ) → Dn (suc m) → Dn m\nmod _ (i : 𝕀) where\n  g : (s : ℕ [ 0 = 1 ↦ zero ]) (x : Dn s) → ℕ\n  g s (d0 m) = zero\n  g s (d1 m t) = suc (g (suc m) t)\n"
    );
    holds(
        &the_refusal(&changes_it).advice,
        "else give it the type `ℕ`",
    );
    admitted(&changes_it.replace("ℕ [ 0 = 1 ↦ zero ]", "ℕ"));
    // (what merely names such a variable is no variable, and is told as before)
    let names_it = format!(
        "{NAT}{}",
        "data D2 : ℕ → Type 0 where\n  d0 : (m : ℕ) → D2 m\n  d1 : (m : ℕ) → D2 m → D2 m\nmod _ (i : 𝕀) (k : ℕ → ℕ) where\n  gd : (s : ℕ [ i = 0 ↦ zero ]) → D2 (k s) → ℕ\n  gd s (d0 m) = zero\n  gd s (d1 m t) = suc (gd s t)\n"
    );
    holds(
        &the_refusal(&names_it).finding,
        "holds `k s`, which is neither a variable nor free of the function's arguments",
    );
}

// ---------------------------------------------------------------- a variable that the match has opened is shown as the text writes it

/// An opened variable can be an implicit argument that no clause binds. A refusal then shows its component under the signature's name, says so, and advises to bind it. It does not where
/// that name means something else in the clause, which the advice would hide.
#[test]
fn an_opened_implicit_argument_that_no_clause_binds_goes_by_the_signatures_name() {
    let over = format!(
        "{NAT}{}",
        "data Eq {A : Type 0} (x : A) : A → Type 0 where\n  rfl : Eq x x\nrecord Box : Type 0 where\n  left : ℕ → ℕ\n  right : ℕ\nabbrev many : Box → ℕ → Box\nmany b zero = b\nmany b (suc n) = many b n\n"
    );
    let f = "f : {a : Box} (b : Box) (n : ℕ) → Eq a (many b n) → ℕ\n";
    let t = the_refusal(&format!("{over}{f}f b n rfl = zero\n"));
    holds(
        &t.finding,
        "cannot solve the index equation `a.left` = `(many b n).left`: ",
    );
    holds(
        &t.finding,
        "in the case `f {a = a} b n rfl`, at type `ℕ → ℕ`; `a` is an implicit argument, which no clause binds",
    );
    holds(
        &t.advice,
        "bind what is passed over, as in `f {a = a} b n rfl`; then write a variable for the pattern `rfl`, and match on that variable in a `where` function that takes `n` and then `a` as arguments",
    );
    // the advice, taken to the letter
    admitted(&format!(
        "{over}{f}f {{a = a}} b n e = go n a e\n  where\n    go : (n : ℕ) (a : Box) → Eq a (many b n) → ℕ\n    go n a rfl = zero\n"
    ));
    // a pattern's variable, an item and an outer function's variable are spelled so
    for taken in [
        format!("{f}f a n rfl = zero\n"),
        format!("a : ℕ\na = zero\n{f}f b n rfl = a\n"),
        format!("g : ℕ → ℕ\ng a = a\n  where\n    {f}    f b n rfl = a\n"),
    ] {
        let t = the_refusal(&format!("{over}{taken}"));
        assert!(!t.words.contains("{a = a}"), "{}", t.words);
    }
}

/// Where the clause writes `_` for the variable that is opened, the advice names no component: it says to name it first.
#[test]
fn the_advice_names_no_component_of_an_opened_blank() {
    let over = format!(
        "{NAT}{}",
        "data Eq {A : Type 0} (x : A) : A → Type 0 where\n  rfl : Eq x x\nrecord Box : Type 0 where\n  left : ℕ → ℕ\n  right : ℕ\nabbrev many : Box → ℕ → Box\nmany b zero = b\nmany b (suc n) = many b n\n"
    );
    let t = the_refusal(&format!(
        "{over}f : (a b : Box) (n : ℕ) → Eq a (many b n) → ℕ\nf _ b n rfl = zero\n"
    ));
    holds(
        &t.advice,
        "takes `n` and then the part of argument 1 that has no name yet (name it first) as arguments",
    );
}

/// An index equation at a record type can open a variable that the text writes whole (matches §8.2). A refusal shows a component as `a.left`, and the record of them all as `a`: each side, pasted into a
/// signature over the same names, is read.
#[test]
fn an_opened_variable_is_shown_as_the_text_writes_it() {
    let over = format!(
        "{NAT}{}",
        "data Eq {A : Type 0} (x : A) : A → Type 0 where\n  rfl : Eq x x\n"
    );
    for (rest, binders, names, one, other, case) in [
        (
            "record Box : Type 0 where\n  left : ℕ → ℕ\n  right : ℕ\nabbrev step : Box → Box\nstep b = record { left = b.left ; right = suc b.right }\nabbrev many : Box → ℕ → Box\nmany b zero = b\nmany b (suc n) = many (step b) n\nf : (a b : Box) (n : ℕ) → Eq a (many b n) → ℕ\nf a b n rfl = zero\n",
            "(a b : Box) (n : ℕ)",
            "a b n",
            "a.left",
            "(many b n).left",
            "f a b n rfl",
        ),
        (
            "record Box : Type 0 where\n  left : ℕ → ℕ\n  right : ℕ\nabbrev step : Box → Box\nstep b = record { left = b.left ; right = suc b.right }\nabbrev many : Box → ℕ → Box\nmany b zero = b\nmany b (suc n) = many (step b) n\nf : (a b : Box) (n : ℕ) → Eq (step a) (many b n) → ℕ\nf a b n rfl = zero\n",
            "(a b : Box) (n : ℕ)",
            "a b n",
            "(step a).left",
            "(many b n).left",
            "f a b n rfl",
        ),
        (
            "record Box : Type 0 where\n  left : ℕ → ℕ\n  right : ℕ\nabbrev step : Box → Box\nstep b = record { left = b.left ; right = suc b.right }\nabbrev many : Box → ℕ → Box\nmany b zero = b\nmany b (suc n) = many (step b) n\nf : (a b c : Box) (n : ℕ) → Eq (step a) c → Eq (many b n) c → ℕ\nf a b c n rfl rfl = zero\n",
            "(a b : Box) (n : ℕ)",
            "a b n",
            "(many b n).left",
            "(step a).left",
            "f a b _ n rfl rfl",
        ),
        (
            "abbrev many : (ℕ → ℕ) × ℕ → ℕ → (ℕ → ℕ) × ℕ\nmany b zero = b\nmany b (suc n) = many b n\nf : (a b : (ℕ → ℕ) × ℕ) (n : ℕ) → Eq a (many b n) → ℕ\nf a b n rfl = zero\n",
            "(a b : (ℕ → ℕ) × ℕ) (n : ℕ)",
            "a b n",
            "a.0",
            "(many b n).0",
            "f a b n rfl",
        ),
        (
            "abbrev T : Type 0\nT = ((ℕ → ℕ) × ℕ) × ℕ\nabbrev many : T → ℕ → T\nmany b zero = b\nmany b (suc n) = many b n\nf : (a b : T) (n : ℕ) → Eq a (many b n) → ℕ\nf a b n rfl = zero\n",
            "(a b : T) (n : ℕ)",
            "a b n",
            "a.0.0",
            "(many b n).0.0",
            "f a b n rfl",
        ),
        (
            "record Box : Type 0 where\n  left : ℕ → ℕ\n  right : ℕ\nabbrev step : Box → Box\nstep b = record { left = b.left ; right = suc b.right }\nabbrev many : Box → ℕ → Box\nmany b zero = b\nmany b (suc n) = many (step b) n\ndata P : Type 0 where\n  mk : Box → P\nabbrev un : P → Box\nun (mk x) = x\nf : (p : P) (b : Box) (n : ℕ) → Eq (un p) (many b n) → ℕ\nf (mk a) b n rfl = zero\n",
            "(a b : Box) (n : ℕ)",
            "a b n",
            "(un (mk a)).left",
            "(many b n).left",
            "f (mk _) b n rfl",
        ),
        (
            "record Box : Type 0 where\n  left : ℕ → ℕ\n  right : ℕ\nabbrev step : Box → Box\nstep b = record { left = b.left ; right = suc b.right }\nabbrev many : Box → ℕ → Box\nmany b zero = b\nmany b (suc n) = many (step b) n\nf : (a b : Box) (n : ℕ) → Eq a (many b n) → ℕ\nf left b n rfl = zero\n",
            "(left b : Box) (n : ℕ)",
            "left b n",
            "left.left",
            "(many b n).left",
            "f left b n rfl",
        ),
    ] {
        let t = the_refusal(&format!("{over}{rest}"));
        assert_eq!(
            t.code,
            "match-equation-solves-a-variable-by-what-stands-after-it"
        );
        holds(
            &t.finding,
            &format!("cannot solve the index equation `{one}` = `{other}`: "),
        );
        holds(
            &t.finding,
            "which depends on `n`, declared after argument 1 (`",
        );
        holds(&t.finding, &format!(" — in the case `{case}`"));
        let (declared, _) = rest
            .split_once("\nf : ")
            .expect("the refused function comes last");
        admitted(&format!(
            "{over}{declared}\npasted : {binders} → Eq ({one}) ({other}) → ℕ\npasted {names} e = zero\n"
        ));
    }
    // the advice, taken to the letter
    let first = format!(
        "{over}{}",
        "record Box : Type 0 where\n  left : ℕ → ℕ\n  right : ℕ\nabbrev step : Box → Box\nstep b = record { left = b.left ; right = suc b.right }\nabbrev many : Box → ℕ → Box\nmany b zero = b\nmany b (suc n) = many (step b) n\nf : (a b : Box) (n : ℕ) → Eq a (many b n) → ℕ\nf a b n rfl = zero\n"
    );
    assert_eq!(
        the_refusal(&first).advice,
        "write a variable for the pattern `rfl`, and match on that variable in a `where` function that takes `n` and then `a` as arguments"
    );
    admitted(&first.replace(
        "f a b n rfl = zero\n",
        "f a b n e = go n a e\n  where\n    go : (n : ℕ) (a : Box) → Eq a (many b n) → ℕ\n    go n a rfl = zero\n",
    ));
    // a component that is left when another has been solved, in a later argument's equation
    let later = the_refusal(&format!(
        "{NAT}{}",
        "data E : ℕ → Type 0 where\n  ez : E zero\ndata F : ℕ → Type 0 where\n  fz : F zero\n  fs : (k : ℕ) → F (suc k)\nabbrev add : ℕ → ℕ → ℕ\nadd zero m = m\nadd (suc n) m = suc (add n m)\nf : (p : ℕ × ℕ) → E p.0 → F (add p.1 p.1) → ℕ\nf p ez fz = zero\nf p ez (fs k) = zero\n"
    ));
    holds(&later.finding, "`0` = `add p.1 p.1`");
    holds(&later.finding, " — in the case `f p ez fz`");
    // a record of more fields than a context reads notes: the first fields are shown so
    let fields: String = (0..300).map(|k| format!("  f{k} : ℕ → ℕ\n")).collect();
    let wide = format!(
        "{over}record W : Type 0 where\n{fields}abbrev many : W → ℕ → W\nmany b zero = b\nmany b (suc n) = many b n\nf : (a b : W) (n : ℕ) → Eq a (many b n) → ℕ\nf a b n rfl = zero\n"
    );
    holds(&the_refusal(&wide).finding, "`a.f0` = `(many b n).f0`");
}

// ---------------------------------------------------------------- what an ordinary author meets

const ORDINARY: &str = r#"data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
data Bool : Type 0 where
  false true : Bool
infixr 50 ◌∷◌
data List (A : Type 0) : Type 0 where
  [] : List A
  ◌∷◌ : A → List A → List A
data Vec : ℕ → Type 0 where
  nil : Vec zero
  cons : {n : ℕ} → ℕ → Vec n → Vec (suc n)
data Fin : ℕ → Type 0 where
  fz : {n : ℕ} → Fin (suc n)
  fs : {n : ℕ} → Fin n → Fin (suc n)
infix 40 ◌≤◌
data ◌≤◌ : ℕ → ℕ → Type 0 where
  z≤n : {n : ℕ} → zero ≤ n
  s≤s : {m n : ℕ} → m ≤ n → suc m ≤ suc n
data Exp : Type 0 where
  neg : Exp → Exp
  add sub : Exp → Exp → Exp
mutual
  data Even : ℕ → Type 0 where
    ez : Even zero
    es : {n : ℕ} → Odd n → Even (suc n)
  data Odd : ℕ → Type 0 where
    os : {n : ℕ} → Even n → Odd (suc n)
infixl 60 ◌+◌
abbrev ◌+◌ : ℕ → ℕ → ℕ
zero + m = m
suc n + m = suc (n + m)
infixl 60 ◌⊕◌
◌⊕◌ : ℕ → ℕ → ℕ
zero ⊕ m = m
suc n ⊕ m = suc (n ⊕ m)
two : ℕ
two = 2
three : ℕ
three = 3
data P : ℕ → Type 0 where
  p : P two
"#;

/// `text` is refused once, where `at` begins, and the refusal holds each of `words`; each of `mended` is admitted.
#[track_caller]
fn refused_and_mended(text: &str, at: &str, words: &[&str], mended: &[&str]) -> Told {
    let whole = format!("{ORDINARY}{text}");
    let t = the_refusal(&whole);
    let place = &whole[t.span.0 as usize..];
    assert!(place.starts_with(at), "at {place}\n{}", t.words);
    words.iter().for_each(|part| holds(&t.words, part));
    (mended.iter()).for_each(|mended| admitted(&format!("{ORDINARY}{mended}")));
    t
}

#[test]
fn a_recursive_call_without_its_parentheses_is_told_so() {
    let f = "f : ℕ → ℕ\nf zero = zero\nf (suc n) = n + ";
    refused_and_mended(
        &format!("ap : (ℕ → ℕ) → ℕ\nap g = g zero\n{f}ap f\n"),
        "f\n",
        &[
            "the name stands here with no argument",
            "write `f` with its arguments",
        ],
        &[&format!("{f}(f n)\n")],
    );
}

/// Of several calls the one that gets smaller nowhere is named, in whichever clause it stands.
#[test]
fn the_call_that_gets_smaller_nowhere_is_named() {
    let advice = "write the pattern's own variable at the argument that gets smaller";
    let f = "f : ℕ → ℕ\nf zero = zero\nf (suc n) = f n + f ";
    refused_and_mended(
        &format!("{f}(n + n)\n"),
        "f (n + n)",
        &[
            "the call `f (n + n)` is not structural: at no argument",
            advice,
        ],
        &[&format!("{f}n\n")],
    );
    let eval = "eval : Exp → ℕ\neval (neg a) = eval a\neval (add a b) = eval a + eval b\neval (sub a b) = eval ";
    refused_and_mended(
        &format!("{eval}(add a (neg b))\n"),
        "eval (add a (neg b))",
        &["the call `eval (add a (neg b))` is not structural", advice],
        &[&format!("{eval}a\n")],
    );
    // the implicit argument is advised only to a call whose own clause matches on it
    let rep = "ign : {k : ℕ} → Vec k → ℕ\nign v = zero\nrep : {n : ℕ} → Bool → Vec n\nrep {n = zero} b = nil\nrep {n = suc n} false = cons zero (rep {n = n} true)\nrep {n = suc n} true = cons (ign (rep ";
    refused_and_mended(
        &format!("{rep}false)) (rep {{n = n}} true)\n"),
        "rep false",
        &["write the implicit argument that gets smaller at the call"],
        &[&format!("{rep}{{n = n}} false)) (rep {{n = n}} true)\n")],
    );
    let g = "g : {n : ℕ} → Bool → Vec n → ℕ\ng {n = zero} false v = zero\ng {n = suc n} false v = g {n = n} true (h n)\ng true v = ";
    let h = "h : (n : ℕ) → Vec n\nh zero = nil\nh (suc n) = cons n (h n)\n";
    let t = refused_and_mended(
        &format!("{h}{g}g false v\n"),
        "g false v",
        &[advice],
        &[&format!("{h}{g}zero\n")],
    );
    assert!(!t.advice.contains("implicit"), "{}", t.words);
}

/// The search for that call does not double with each level of a pattern whose constructor's name is overloaded: no step limit would end it.
#[test]
fn the_call_is_sought_once_under_an_overloaded_name() {
    let sucs = |k: usize| format!("{}n{}", "(suc ".repeat(k), ")".repeat(k));
    let below: String = (0..40)
        .map(|k| format!("w {} = zero\n", sucs(k).replace('n', "zero")))
        .collect();
    let text = format!(
        "data Od : Type 0 where\n  suc : Od → Od\nw : ℕ → ℕ\n{below}w {} = w {}\n",
        sucs(40),
        sucs(41)
    );
    let t = the_refusal(&format!("{NAT}{text}"));
    assert_eq!(t.code, "match-not-structural", "{}", t.words);
}

/// Where every call gets smaller somewhere, the refusal says so, and names the call that stands in the way.
#[test]
fn a_call_that_gets_smaller_is_told_which_call_bars_the_place() {
    let both = "both : ℕ → ℕ → ℕ\nboth zero m = m\nboth (suc n) zero = n\nboth (suc n) (suc m) = both n (m + m) + both ";
    let t = refused_and_mended(
        &format!("{both}(n + n) m\n"),
        "both n (m + m)",
        &[
            "the call `both n (m + m)` gets smaller, but at no place where the recursion can go: at argument 1 the call `both (n + n) m` neither gets smaller nor passes its clause's pattern again",
            "change the call `both (n + n) m` so that at argument 1 it passes a proper part of its clause's pattern, or that pattern again",
        ],
        &[&format!("{both}n m\n"), &format!("{both}(suc n) m\n")],
    );
    assert!(!t.words.contains("at no argument"), "{}", t.words);
    refused_and_mended(
        "flat : List (List ℕ) → ℕ\nflat [] = zero\nflat ([] ∷ xss) = flat xss\nflat ((x ∷ xs) ∷ []) = x + flat (xs ∷ [])\nflat ((x ∷ xs) ∷ ys ∷ xss) = x + flat (xs ∷ ys ∷ xss)\n",
        "flat xss",
        &[
            "at argument 1 the call `flat (xs ∷ [])` neither gets smaller",
            "recurse in a function that takes the field as an argument of its own",
        ],
        &[
            "go : List ℕ → List (List ℕ) → ℕ\ngo [] [] = zero\ngo [] (xs ∷ xss) = go xs xss\ngo (x ∷ xs) xss = x + go xs xss\nflat : List (List ℕ) → ℕ\nflat xss = go [] xss\n",
        ],
    );
}

/// A call on what a case of an `elim` binds is told to nest the pattern in the clause; the function so written is the one that was meant.
#[test]
fn a_call_on_what_a_case_of_an_elim_binds_is_told_to_write_clauses() {
    let advice = "write a clause for each case of the `elim`, with the case's pattern in place of the variable that the `elim` matches on";
    let half = "abbrev half : ℕ → ℕ\nhalf zero = zero\n";
    let t = refused_and_mended(
        &format!("{half}half (suc n) = elim n [ zero ↦ zero | suc m ↦ suc (half m) ]\n"),
        "half m",
        &[
            "It passes a variable that a case of an `elim` binds",
            advice,
        ],
        &[&format!(
            "{half}half (suc zero) = zero\nhalf (suc (suc m)) = suc (half m)\nt : Id ℕ (half 4) 2\nt = Id.refl\n"
        )],
    );
    assert!(!t.advice.contains("hypothesis"), "{}", t.words);
    refused_and_mended(
        "g : List ℕ → ℕ\ng [] = zero\ng (x ∷ xs) = g xs + elim xs [ [] ↦ zero | y ∷ ys ↦ elim ys [ [] ↦ y | z ∷ zs ↦ g zs ] ]\n",
        "g zs",
        &[advice],
        &[
            "g : List ℕ → ℕ\ng [] = zero\ng (x ∷ []) = g [] + zero\ng (x ∷ y ∷ []) = g (y ∷ []) + y\ng (x ∷ y ∷ z ∷ zs) = g (y ∷ z ∷ zs) + g zs\n",
        ],
    );
    let block = "mutual\n  ev : ℕ → Bool\n  ev zero = true\n  ev (suc n) = od n\n  od : ℕ → Bool\n  od zero = false\n";
    refused_and_mended(
        &format!("{block}  od (suc n) = elim n [ zero ↦ true | suc m ↦ ev m ]\n"),
        "ev m",
        &["write the match by clauses, and pass `ev`"],
        &[&format!(
            "{block}  od (suc zero) = true\n  od (suc (suc m)) = ev m\n"
        )],
    );
    // (the implicit argument written at the call would be refused)
    let i = "i : {n : ℕ} → Vec n → ℕ\ni {n = zero} nil = zero\n";
    refused_and_mended(
        &format!(
            "{i}i {{n = suc n}} (cons x xs) = elim xs as (λ k v. ℕ) [ nil ↦ zero | cons y ys ↦ i ys ]\n"
        ),
        "i ys",
        &[advice],
        &[&format!(
            "{i}i {{n = suc n}} (cons x nil) = zero\ni {{n = suc n}} (cons x (cons y ys)) = i ys\n"
        )],
    );
    // an `elim` on a computed value has no variable for a pattern to replace
    let t = refused_and_mended(
        "c : ℕ → ℕ\nc zero = zero\nc (suc n) = elim (n + n) [ zero ↦ zero | suc m ↦ c m ]\n",
        "c m",
        &["write the pattern's own variable"],
        &[],
    );
    assert!(!t.words.contains("`elim`"), "{}", t.words);
}

#[test]
fn a_call_at_which_only_a_size_gets_smaller_is_told_to_match_on_the_size() {
    let advice = "if only a size gets smaller, match on an index or an added number that counts it, and pass the smaller number at the call";
    let no = "no : {n : ℕ} → Even n → Odd n → ⊥\n";
    refused_and_mended(
        &format!("{no}no ez o = elim o [ ]\nno (es o) (os e) = no e o\n"),
        "no e o",
        &[advice],
        &[&format!(
            "{no}no {{n = zero}} ez o = elim o [ ]\nno {{n = suc n}} (es o) (os e) = no {{n = n}} e o\n"
        )],
    );
    refused_and_mended(
        "mix : List ℕ → List ℕ → List ℕ\nmix [] ys = ys\nmix (x ∷ xs) ys = x ∷ mix ys xs\n",
        "mix ys xs",
        &[advice],
        &[
            "mix : ℕ → List ℕ → List ℕ → List ℕ\nmix zero xs ys = []\nmix (suc k) [] ys = ys\nmix (suc k) (x ∷ xs) ys = x ∷ mix k ys xs\n",
        ],
    );
}

#[test]
fn a_call_two_deep_into_a_mutual_type_is_told_that_the_helper_is_mutual() {
    let types = "mutual\n  data Ev : Type 0 where\n    e0 : Ev\n    e1 : Od → Ev\n  data Od : Type 0 where\n    o1 : Ev → Od\n  data Ring : Type 0 where\n    knot : Ring\n    round : (i : 𝕀) → Ring [ i = 0 ↦ knot | i = 1 ↦ knot ]\n";
    refused_and_mended(
        &format!("{types}half : Ev → ℕ\nhalf e0 = zero\nhalf (e1 (o1 e)) = suc (half e)\n"),
        "half e",
        &[
            "through a helper function that does the inner match and stands in a `mutual` block with `half`",
        ],
        &[&format!(
            "{types}mutual\n  half : Ev → ℕ\n  half e0 = zero\n  half (e1 o) = go o\n  go : Od → ℕ\n  go (o1 e) = suc (half e)\n"
        )],
    );
}

/// An unwritten argument that an index equation has solved, and that is not read (11.2a): what is to be written names a constructor's implicit field, which the advice binds.
#[test]
fn an_unwritten_argument_that_an_equation_solved_is_told_where_to_bind_its_variable() {
    let head = "mod _ (g : ℕ → ℕ) (mk : (a b : ℕ) → a ≤ b → a ≤ g b) where\n  f : {n : ℕ} (m : ℕ) → suc m ≤ n → ℕ\n  f zero (s≤s q) = zero\n";
    refused_and_mended(
        &format!("{head}  f (suc m) (s≤s q) = f m (mk _ _ q)\n"),
        "f m (mk _ _ q)",
        &[
            "bind `n'` on the left, as in `f (suc m) (s≤s {n = n'} q)`, and write argument 1 out at the call `f m (mk _ _ q)`, as `{n = g n'}`, or declare it after",
        ],
        &[&format!(
            "{head}  f (suc m) (s≤s {{n = n'}} q) = f {{n = g n'}} m (mk _ _ q)\n"
        )],
    );
    admitted(&format!(
        "{ORDINARY}f : (m : ℕ) {{n : ℕ}} → suc m ≤ n → Fin n\nf zero (s≤s q) = fz\nf (suc m) (s≤s q) = fs (f m q)\n"
    ));
}

/// An index equation that is stuck on a definition which does not unfold: the advice begins with the `unfolding` line.
#[test]
fn an_equation_that_is_stuck_on_an_abstract_definition_is_told_the_unfolding_line() {
    // (the line goes between the first two)
    for (signature, clauses, at, names) in [
        (
            "take : (m n : ℕ) → Vec (m ⊕ n) → Vec m",
            "take zero n xs = nil\ntake (suc m) n (cons x xs) = cons x (take m n xs)",
            "cons x xs",
            &["◌⊕◌"][..],
        ),
        (
            "hd : Vec two → ℕ",
            "hd (cons x xs) = x",
            "cons x xs",
            &["two"],
        ),
        (
            "e : (n : ℕ) → Vec (1 ⊕ n) → ℕ",
            "e n v = elim v [ cons x xs ↦ x ]",
            "cons x xs",
            &["◌⊕◌"],
        ),
        ("same : P two → ℕ", "same p = zero", "p", &["two"]),
        (
            "other : P three → ℕ",
            "other x = elim x [ ]",
            "other x = elim x [ ]",
            &["two", "three"],
        ),
        (
            "w : Vec two → ℕ",
            "w v = go v\n  where\n    go : Vec two → ℕ\n    go (cons x xs) = x",
            "cons x xs",
            &["two"],
        ),
        (
            "mutual",
            "  b : ℕ → ℕ\n  b zero = zero\n  b (suc n) = b n\n  a : ℕ → Vec two → ℕ\n  a zero (cons x xs) = x\n  a (suc n) v = b n",
            "cons x xs",
            &["two"],
        ),
    ] {
        let text = format!("{signature}\n{clauses}\n");
        let t = refused_and_mended(&text, at, &[" — it is stuck on `"], &[]);
        let (named, _) = (t.advice.strip_prefix("name "))
            .and_then(|rest| rest.split_once(" on an `unfolding` line under this declaration's signature (in a `mutual` block: first inside the block); if the equation is still not solved, "))
            .unwrap_or_else(|| panic!("{}", t.words));
        names
            .iter()
            .for_each(|name| holds(named, &format!("{name}`")));
        let indent = &clauses[..clauses.len() - clauses.trim_start().len()];
        let line = named.replace(" and ", " ").replace('`', "");
        admitted(&format!(
            "{ORDINARY}{signature}\n{indent}unfolding {line}\n{clauses}\n"
        ));
    }
    // nothing is said of unfolding where a side is stuck on a variable
    let t = refused_and_mended(
        "f : (m n : ℕ) → Vec (m + n) → ℕ\nf m n nil = zero\nf m n (cons x xs) = x\n",
        "nil",
        &[],
        &[],
    );
    assert!(!t.words.contains("unfold"), "{}", t.words);
}

#[test]
fn a_tuple_as_a_case_and_an_absurd_pattern_are_told_what_to_write() {
    let e = "e : (ℕ → ℕ × Bool) → ℕ\ne f = ";
    refused_and_mended(
        &format!("{e}elim (f zero) [ (a, false) ↦ a | (a, true) ↦ suc a ]\n"),
        "(a, false)",
        &["take a tuple apart first: `let (a, b) = e in elim b [ … ]`"],
        &[
            &format!("{e}let (a, b) = f zero in elim b [ false ↦ a | true ↦ suc a ]\n"),
            // (the note on `f zero ()`, whose words `matter_syntax` holds)
            "f : (n : ℕ) → Fin n → ℕ\nf zero i = elim i [ ]\nf (suc n) i = n\n",
        ],
    );
}

/// A constructor whose indices are no pattern is not known to be injective (7.3). What the refusal advises is admitted, of a family over such values and of an equation.
#[test]
fn a_constructor_that_is_not_invertible_is_told_a_way_that_is_admitted() {
    let over = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\ndata Two : ℕ → ℕ → Type 0 where\n  c : (n x : ℕ) → Two n n\n\
                data W : Two zero zero → Type 0 where\n  w : (x : ℕ) → W (c zero (suc x))\n";
    let of_a_family = "f : (y : ℕ) → W (c zero y) → (x : ℕ) × Id ℕ y (suc x)\n";
    let of_an_equation = "g : (n x y : ℕ) → Id (Two n n) (c n x) (c n y) → Id ℕ x y\n";
    for refused in [
        format!("{of_a_family}f y (w x) = (x, refl)\n"),
        format!("{of_an_equation}g n x y refl = refl\n"),
    ] {
        let t = the_refusal(&format!("{over}{refused}"));
        holds(
            &t.words,
            "with a result `F k` (`F` defined by clauses on `k`)",
        );
    }
    admitted(&format!(
        "{over}abbrev F : {{a b : ℕ}} → Two a b → Type 0\nF (c n y) = (x : ℕ) × Id ℕ y (suc x)\nat : (k : Two zero zero) → W k → F k\nat k (w x) = (x, refl)\n{of_a_family}f y p = at (c zero y) p\n\
         abbrev G : {{a b : ℕ}} → ℕ → Two a b → Type 0\nG x (c n y) = Id ℕ x y\n{of_an_equation}g n x y e = elim e as (λ k _. G x k) [ refl ↦ refl ]\n"
    ));
}

/// A binder of what the result type computes to goes by the name that the clause gives it, as one of the signature's does.
#[test]
fn a_binder_past_the_signature_has_the_clauses_name() {
    let text = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\nabbrev Loop : ℕ → Type 0\nLoop n = (i : 𝕀) → ℕ [ i = 0 ↦ n | i = 1 ↦ n ]\n\nk : (n : ℕ) → Loop n\nk zero j = suc zero\nk (suc m) j = suc m\n";
    let said = &told(text)[0].words;
    assert!(
        said.contains("on the face `j = 0`") && !said.contains("not in scope"),
        "{said}"
    );
}

/// A face that is not met beneath an index equation that was solved: the variables that the solution has bound again go by the clause's names, and a name that the clause writes for a solved
/// index is given to no other variable. What the text cannot name where the refusal stands is said.
#[test]
fn beneath_a_solved_index_a_refusal_goes_by_the_clauses_names() {
    let head = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ndata Vec : ℕ → Type 0 where\n  nil : Vec zero\n  cons : {n : ℕ} → ℕ → Vec n → Vec (suc n)\n\n\
                abbrev Loop : ℕ → Type 0\nLoop n = (i : 𝕀) → ℕ [ i = 0 ↦ n | i = 1 ↦ n ]\n\n";
    let none: &[&str] = &[];
    for (text, says, out_of_scope) in [
        (
            "k : (n : ℕ) → Vec n → (a b : ℕ) → Loop n\nk n nil a b j = a\nk n (cons x xs) a b j = n\n",
            "on the face `j = 0` the case `k n nil a b j` gives `a`, where `0` is wanted",
            none,
        ),
        // (two steps: the constructors' heads, then the solution)
        (
            "k : (n : ℕ) → Vec (suc n) → (a : ℕ) → Loop n\nk n (cons x xs) a j = x\n",
            "on the face `j = 0` the case `k n (cons {n = n'} x xs) a j` gives `x`, where `n` is wanted",
            none,
        ),
        // (the clause's `n` is `suc` of the field that it passes over)
        (
            "k : (n : ℕ) → Vec n → Vec n → Loop n\nk n nil nil j = n\nk n (cons x xs) (cons y ys) j = y\n",
            "gives `y`, where `suc n'` is wanted",
            &["n'"],
        ),
        (
            "k : (n : ℕ) → Vec n → ℕ → Loop n\nk n nil b j = n\nk n (cons x xs) zero j = x\nk n (cons x xs) (suc b) j = n\n",
            "gives `x`, where `suc n'` is wanted",
            &["n'"],
        ),
        // (another clause's name for that field means nothing in this body)
        (
            "k : (n : ℕ) → Vec n → ℕ → Loop n\nk n nil b j = n\nk _ (cons x xs) zero j = x\nk _ (cons {n = c} x xs) (suc b) j = suc c\n",
            "gives `x`, where `suc c` is wanted",
            &["c"],
        ),
        // (a refusal that quotes an argument's type, or the result type)
        (
            "k : {n : ℕ} → Vec n × ℕ × ℕ → ℕ\nk (a, b) = zero\n",
            "`Vec n × ℕ × ℕ` has 3",
            &["n"],
        ),
        (
            "k : (n : ℕ) → (i : 𝕀) → (b : ℕ) → ℕ [ i = 0 ↦ n ]\nk _ i zero = zero\nk _ i (suc b) = zero\n",
            "the result type `ℕ [ i = 0 ↦ n ]`",
            &["n"],
        ),
        (
            "k : (n m : ℕ) → Vec n × ℕ × ℕ → ℕ\nk _ zero (a, b) = zero\nk w (suc m) (a, b, c) = zero\n",
            "`Vec n × ℕ × ℕ` has 3",
            &["n"],
        ),
        // (a variable that the clause writes as a tuple, or as `_` where another clause matches it)
        (
            "k : (p : ℕ × ℕ) → (i : 𝕀) → (b : ℕ) → ℕ [ i = 0 ↦ p.0 ]\nk (a, c) i zero = zero\nk (a, c) i (suc d) = zero\n",
            "the result type `ℕ [ i = 0 ↦ a ]`",
            none,
        ),
        (
            "k : (p : ℕ × ℕ) → (i : 𝕀) → (b : ℕ) → ℕ [ i = 0 ↦ p.0 ]\nk (_, c) i zero = zero\nk (_, c) i (suc d) = zero\n",
            "the result type `ℕ [ i = 0 ↦ x ]`",
            &["x"],
        ),
        (
            "k : (n b : ℕ) → Loop n\nk _ zero j = zero\nk zero (suc b) j = zero\nk (suc m) (suc b) j = suc m\n",
            "the text binds it as `_`",
            &["n"],
        ),
        // (the type's own binder is no variable of the match)
        (
            "k : (x : ℕ) × Vec x → ℕ\nk (a, b, c) = zero\n",
            "`(x : ℕ) × Vec x` has 2",
            none,
        ),
        (
            "k : ((x : ℕ) → Vec x) → ℕ\nk zero = zero\n",
            "`(x : ℕ) → Vec x`",
            none,
        ),
    ] {
        let said = the_refusal(&format!("{head}{text}")).words;
        holds(&said, says);
        match out_of_scope {
            [x] => holds(&said, &format!("`{x}` is not in scope here")),
            _ => assert!(!said.contains("does not paste back"), "{said}"),
        }
    }
}

/// An `elim` that each copy of a catch-all holds is no nest: the check of the clauses passes nothing over, so one more constructor never costs fewer steps.
#[test]
fn the_copies_of_a_case_do_not_nest() {
    let steps = |n: usize| {
        let cons: String = (0..n).map(|k| format!("k{k} ")).collect();
        let text = format!(
            "{NAT}data K : Type 0 where\n  {cons}: K\nf : K → ℕ → ℕ\nf x y = elim x [ k0 ↦ zero | _ ↦ elim y [ zero ↦ zero | suc zero ↦ zero | suc (suc n) ↦ n ] ]\n"
        );
        let checked = crate::session::check_file(&text, antt_terms::StackBudget::UNLIMITED);
        let f = checked.decls.last().expect("f");
        assert_eq!(f.status, crate::session::Status::Admitted);
        f.steps.elaboration
    };
    let all: Vec<u64> = (6..13).map(steps).collect();
    let three: Vec<u64> = all.windows(4).map(|w| w[3].abs_diff(w[0])).collect();
    assert!(
        all.is_sorted() && three.iter().all(|more| 2 * more > three[0]),
        "{all:?}"
    );
}

/// Of nested `elim`s that the check of the clauses reads, those beyond the innermost eight are passed over, and a note at the outermost of each nest says so.
#[test]
fn a_nest_that_the_check_passes_over_is_told() {
    let notes = |deep: usize| {
        let nest = (0..deep).rev().fold(format!("x{deep}"), |inner, k| {
            let next = k + 1;
            format!("(elim x{k} [ zero ↦ zero | suc zero ↦ zero | suc (suc x{next}) ↦ {inner} ])")
        });
        let text = format!("{NAT}f : ℕ → ℕ → ℕ\nf zero x0 = {nest}\nf (suc y) x0 = {nest}\n");
        let checked = crate::session::check_file(&text, antt_terms::StackBudget::UNLIMITED);
        let f = checked.decls.last().expect("f");
        assert_eq!(f.status, crate::session::Status::Admitted);
        (f.noted.iter())
            .filter(|note| note.kind == crate::report::NoteKind::CasesNotChecked)
            .map(|note| note.at.text(&text).starts_with("elim x0"))
            .collect::<Vec<_>>()
    };
    assert!(notes(8).is_empty());
    assert_eq!(notes(9), [true, true]);
    assert_eq!(notes(11), [true, true]);
}

/// Of very many long cases that are missing the first are listed, and the refusal says that there are more.
#[test]
fn of_many_long_cases_the_first_are_listed_and_the_rest_counted() {
    let text = format!(
        "data L : Type 0 where\n  nil : L\n  cons : L → L → L\n\ng : L → L\ng {}r{} = nil\n",
        String::from_iter((0..200).map(|k| format!("(cons x{k} "))),
        ")".repeat(200)
    );
    let it = &told(&text)[0];
    assert!(
        it.finding.starts_with("no clause covers 16 cases") && it.finding.contains("; at least "),
        "{}",
        it.words
    );
    assert!(it.advice.contains("g (cons x0 nil) = …"), "{}", it.words);
}
