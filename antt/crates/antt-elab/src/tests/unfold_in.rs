// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! `unfold ḡ in e` (spec §4.15).

use crate::session::{CheckOptions, Checked, DeclSteps, Status, check_file, check_file_with};
use antt_terms::globals::DefBody;
use antt_terms::syntax::Tm;

/// ℕ, paths with `refl`, an abstract `◌+◌` and `double`, and a family `D` over ℕ.
const PRE: &str = "data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\ninfix 4 ◌≡◌\nabbrev ◌≡◌ {ℓ} : {A : Type ℓ} → A → A → Type ℓ\n◌≡◌ {A = A} a b = (i : 𝕀) → A [ i = 0 ↦ a | i = 1 ↦ b ]\n\nabbrev refl {ℓ} : {A : Type ℓ} {a : A} → a ≡ a\nrefl {a = a} = λ _. a\n\ninfixl 6 ◌+◌\n◌+◌ : ℕ → ℕ → ℕ\nzero + n = n\nsuc m + n = suc (m + n)\n\ndouble : ℕ → ℕ\ndouble zero = zero\ndouble (suc n) = suc (suc (double n))\n\ndata D : ℕ → Type 0 where\n  mk : (n : ℕ) → D n\n\n";

fn run(text: &str) -> Checked {
    let text = format!("{PRE}{text}");
    antt_terms::with_large_stack(move |stack| check_file(&text, stack))
}

/// The declarations that are not admitted, each with its first error's words.
fn refused(c: &Checked) -> Vec<(String, String)> {
    assert!(c.stopped.is_none(), "{:?}", c.stopped);
    (c.decls.iter().filter(|d| d.status != Status::Admitted))
        .map(|d| {
            let words = d.errors.first().map(|e| e.message.finding());
            (d.name.clone(), words.unwrap_or_default())
        })
        .collect()
}

/// `text` has one declaration that is not admitted, `name`, and its error holds `words`.
#[track_caller]
fn only(text: &str, name: &str, words: &str) {
    let refused = refused(&run(text));
    let [(n, w)] = &refused[..] else {
        panic!("{refused:?}")
    };
    assert_eq!(n, name);
    assert!(w.contains(words), "{w}");
}

/// The form is lifted to two items ahead of its declaration: a definition that holds what follows `in`, and a sealed constant whose
/// face is the symbol of what is unfolded. The constant has no symbol of its own.
#[test]
fn the_form_is_a_sealed_constant_under_the_symbols_of_what_it_unfolds() {
    let c = run("one : ℕ\none = unfold ◌+◌ in (zero + suc zero)\n");
    assert_eq!(refused(&c), []);
    let (g, ts) = (&c.globals, c.globals.terms());
    let item = |n: &str| g.lookup(&super::own(n)).unwrap_or_else(|| panic!("no {n}"));
    let (held, chi) = (item("one.@unfold-1.@unfolding"), item("one.@unfold-1"));
    let rank = |d| g.def(d).expect("admitted").unfold_rank;
    assert!(rank(held) < rank(chi) && rank(chi) < rank(item("one")));
    assert!(matches!(
        g.def(held).expect("admitted").body,
        DefBody::Checked(_)
    ));
    let sealed = g.def(chi).expect("admitted");
    assert_eq!(sealed.body, DefBody::Sealed);
    let Tm::SubTy(_, face, _) = ts.get(sealed.ty) else {
        panic!("no face")
    };
    assert_eq!(ts.get(face), Tm::CofSym(item("@{◌+◌}")));
    assert!(g.lookup(&super::own("@{one.@unfold-1}")).is_none());
    let aux: Vec<&str> = (c
        .decls
        .iter()
        .find(|d| d.name == "one")
        .expect("reported")
        .auxiliary
        .iter())
    .map(|a| &*a.name)
    .collect();
    assert_eq!(aux.len(), 3, "{aux:?}");
}

/// It equals what follows `in` exactly where what it names unfolds.
#[test]
fn the_form_computes_where_what_it_names_unfolds() {
    let one = "one : ℕ\none = unfold ◌+◌ in (zero + suc zero)\n\n";
    assert_eq!(
        refused(&run(&format!(
            "{one}is : one ≡ suc zero\nunfolding one ◌+◌\nis = refl\n"
        ))),
        []
    );
    only(
        &format!("{one}stuck : one ≡ suc zero\nunfolding one\nstuck = refl\n"),
        "stuck",
        "one.@unfold-1",
    );
}

/// A form that is a field of what other modules see is printed as that field, and the print reads back.
#[test]
fn a_strict_field_is_printed_as_the_field() {
    let text = "pub data N : Type 0 where\n  z : N\n  s : N → N\n\nunfoldable pub f : N → N\nf n = n\n\n\
        pub record R : Type 0 where\n  pub g : N\n  pub law : ¬ ¬ Id N g g\n\nabbrev pub r : N → R\n\
        r n = record { g = f n; law = unfold f in λ (c : ¬ Id N n n). c Prim.refl }\n\n\
        data Is (x : R) : Type 0 where\n\nabbrev again : R → R\nagain x = record { g = x.g; law = x.law }\n\n";
    let with = |ty: &str| format!("{text}t : (n : N) → Is (again (r n)) → {ty}\nt n x = x\n");
    only(&with("Is (r (s n))"), "t", "law = (r n).law");
    let pasted = with("Is (record { g = f n; law = (r n).law })");
    assert_eq!(refused(&run(&pasted)), []);
    let idle = "abbrev pub q : N → N → R\nq m n = r n\n\nv : (m n : N) → Is (again (q m n)) → Is (q m z)\nv m n x = x\n";
    let idle = idle.replace(
        "r n",
        "record { g = f n; law = unfold f in λ c. c Prim.refl }",
    );
    only(&format!("{text}{idle}"), "v", "law = (q m n).law");
    let matched = "abbrev pub m : N × N → R\nm (a, b) = record { g = f z; law = unfold f in λ c. c Prim.refl }\n";
    only(&format!("{text}{matched}"), "m", "an `unfold … in` opens");
    // (a field that was solved to the constant of the signature is another term where `x` is shut)
    let solved = "pub record At (a : N) : Type 0 where\n  pub n : N\n  pub p : Id N n a\n\n\
        unfoldable pub x : At (unfold f in f z)\nx = record { n = _; p = Prim.refl }\n\nu : N\nu = x\n";
    only(&format!("{text}{solved}"), "u", "At x.@unfold-1");
    // (a trial run with the name on the line is not refused for the form)
    let tried = "pub g : N → N\ng n = n\n\nunfoldable pub w : (a : N) → Id N (g a) a × Id N (g a) a\n\
        w a = (unfold g in Prim.refl, Prim.refl)\n";
    only(
        &format!("{text}{tried}"),
        "w",
        "write the line `unfolding g`",
    );
    // (but it is for a form over another name)
    let other = tried.replace("Id N (g a) a × Id", "N × Id");
    let other = other.replace("unfold g in Prim.refl", "unfold f in f a");
    let said = refused(&run(&format!("{text}{other}")));
    assert!(!said[0].1.contains("write the line"), "{said:?}");
    // (nothing holds the fields of an abstract definition to one element)
    let shut =
        "pub y : N × N\ny = (unfold f in f z, z)\n\nv : Id N y.0 z\nunfolding y\nv = Prim.refl\n";
    only(&format!("{text}{shut}"), "v", "y.@unfold-1");
}

/// A signature that is well formed only where `◌+◌` unfolds; the `unfolding` line below it is for the clauses alone.
#[test]
fn the_form_stands_in_a_signature() {
    let claim = "(n : ℕ) (e : D n) → unfold ◌+◌ in (◌≡◌ {A = D (zero + n)} e e)";
    let c = run(&format!(
        "lemma : {claim}\nunfolding ◌+◌\nlemma n e = refl\n\nagain : {claim}\nunfolding ◌+◌\nagain n e = lemma n e\n"
    ));
    assert_eq!(refused(&c), []);
    only(
        "bare : (n : ℕ) (e : D n) → ◌≡◌ {A = D (zero + n)} e e\nunfolding ◌+◌\nbare n e = refl\n",
        "bare",
        "`◌+◌` does not unfold here",
    );
    only(
        &format!("no-line : {claim}\nno-line n e = refl\n"),
        "no-line",
        "no-line.@unfold-1 n e",
    );
}

/// What it depends on of its context: variables, a module's parameters, level parameters, a `let`, an enclosing line's symbols,
/// another form.
#[test]
fn the_form_is_closed_over_what_it_depends_on() {
    let c = run(
        "add1 : ℕ → ℕ\nadd1 n = unfold ◌+◌ in (suc zero + n)\n\nadd1-is : (n : ℕ) → add1 n ≡ suc n\nunfolding add1 ◌+◌\nadd1-is n = refl\n\nmod _ (A : Type 0) (a : A) where\n  k : ℕ → A\n  k n = unfold ◌+◌ in a\n\nlv {ℓ} : (A : Type ℓ) → A → A\nlv A a = unfold ◌+◌ in a\n\nlam1 : ℕ → ℕ\nlam1 = λ n. unfold ◌+◌ in (zero + n)\n\nlet1 : ℕ\nlet1 = let x : ℕ = suc zero in unfold ◌+◌ in (zero + x)\n\nlet1-is : let1 ≡ suc zero\nunfolding let1 ◌+◌\nlet1-is = refl\n\namb : ℕ\nunfolding double\namb = unfold ◌+◌ in (zero + double zero)\n\namb-is : amb ≡ zero\nunfolding amb ◌+◌\namb-is = refl\n\nnest : ℕ\nnest = unfold ◌+◌ in (zero + (unfold double in double zero))\n\nnest-is : nest ≡ zero\nunfolding nest ◌+◌ double\nnest-is = refl\n",
    );
    assert_eq!(refused(&c), []);
    only(
        "nest : ℕ\nnest = unfold ◌+◌ in (zero + (unfold double in double zero))\n\nhalf : nest ≡ zero\nunfolding nest ◌+◌\nhalf = refl\n",
        "half",
        "nest.@unfold-1",
    );
}

/// Where all that it names unfolds already, the form is what follows `in`, and nothing is lifted.
#[test]
fn where_it_unfolds_nothing_new_the_form_is_its_body() {
    let c = run("plain : ℕ\nunfolding ◌+◌\nplain = unfold ◌+◌ in (zero + zero)\n");
    assert_eq!(refused(&c), []);
    assert!(c.globals.lookup(&super::own("plain.@unfold-1")).is_none());
}

/// Under `λ i.` at a path type the path's ends are carried inward. The constant is stuck outside its face, so it has them by its type.
#[test]
fn under_a_dimension_the_boundary_is_in_the_constants_type() {
    let c = run(
        "inside : suc zero ≡ suc zero\ninside = λ i. unfold ◌+◌ in (zero + suc zero)\n\noutside : suc zero ≡ suc zero\noutside = unfold ◌+◌ in (λ i. zero + suc zero)\n",
    );
    assert_eq!(refused(&c), []);
    only(
        "wrong : suc zero ≡ zero\nwrong = λ i. unfold ◌+◌ in (zero + suc zero)\n",
        "wrong",
        "",
    );
}

/// A hole in the form: its goal is shown with the symbols among what it assumes, and nothing is lifted.
#[test]
fn a_hole_in_the_form_is_a_goal_under_its_symbols() {
    let c = run("h : ℕ\nh = unfold ◌+◌ in ?\n");
    let h = c.decls.iter().find(|d| d.name == "h").expect("reported");
    assert_eq!(
        (h.status, h.goals.len(), h.errors.len()),
        (Status::HasHoles, 1, 0)
    );
    assert_eq!(h.goals[0].unfolding, ["◌+◌"]);
}

/// The names are an `unfolding` line's, held to the same.
#[test]
fn the_names_are_held_to_what_a_lines_are() {
    only(
        "x : ℕ\nx = unfold nothing in zero\n",
        "x",
        "`nothing` is not in scope",
    );
    only(
        "x : ℕ → ℕ\nx n = unfold n in zero\n",
        "x",
        "`unfold` names definitions",
    );
    only(
        "x : ℕ\nx = unfold ◌+◌ ◌+◌ in zero\n",
        "x",
        "named twice after this `unfold`",
    );
    // (a name that unfolds everywhere already is idle, as on a line: a note, once)
    let c = run(
        "x : ℕ\nx = unfold refl in zero\n\ny : ℕ → ℕ\ny zero = zero\ny (suc n) = unfold refl ◌+◌ in (zero + n)\n",
    );
    assert_eq!(refused(&c), []);
    for name in ["x", "y"] {
        let notes = &c
            .decls
            .iter()
            .find(|d| d.name == name)
            .expect("reported")
            .notes;
        let idle = notes
            .iter()
            .filter(|n| format!("{n:?}").contains("on this `unfold … in` the name does nothing"));
        assert_eq!(idle.count(), 1, "{name}: {notes:?}");
    }
}

/// Where the form cannot stand yet, or ever, it is refused in words.
#[test]
fn where_the_form_cannot_stand_it_is_refused_in_words() {
    only(
        "x : ℕ\nx = let y = unfold ◌+◌ in zero in y\n",
        "x",
        "no type is known for this `unfold … in`",
    );
    only(
        "mod _ (n : unfold ◌+◌ in ℕ) where\n  x : ℕ\n  x = zero\n",
        "x",
        "not supported here yet",
    );
}

/// The rest of §4.15's "Not yet" that a text is known to reach, each by the words in which it is refused.
#[test]
fn the_other_places_where_the_form_cannot_stand() {
    only(
        "lemma : zero ≡ zero\nlemma = refl\n\nruleset S = (unfold ◌+◌ in lemma)\n",
        "S",
        "a `ruleset` lists the bare names",
    );
    only(
        "w : (i : 𝕀) → unfold ◌+◌ in ([ i = 0 ] → ℕ)\nw i = [ i = 0 ↦ zero ]\n",
        "w",
        "is a pretype or a sort",
    );
}

/// The form stands in a case of an `elim [ … ]` with no scrutinee: such a function is the clauses that it abbreviates, read once. The license holds: the case computes only where what the form names is unfolded too.
#[test]
fn the_form_stands_in_a_case_of_a_bare_elim() {
    let c = "c : ℕ → ℕ\nc = elim [ zero ↦ zero | suc k ↦ unfold ◌+◌ in (zero + k) ]\n\n";
    assert_eq!(
        refused(&run(&format!(
            "{c}c-is : (k : ℕ) → c (suc k) ≡ k\nunfolding c ◌+◌\nc-is k = refl\n"
        ))),
        []
    );
    only(
        &format!("{c}stuck : (k : ℕ) → c (suc k) ≡ k\nunfolding c\nstuck k = refl\n"),
        "stuck",
        "`c.@unfold-1` is the constant that an `unfold … in` stands for",
    );
    only(
        &format!("{c}shut : (k : ℕ) → c (suc k) ≡ k\nshut k = refl\n"),
        "shut",
        "`c` does not unfold here",
    );
}

/// The right-hand side of a clause that matches is read twice: at the clause compiler's leaf, where the form is lifted, and by the check of
/// the written clause, which finds the constant again.
#[test]
fn the_form_stands_in_a_clause_that_matches() {
    let c = run(
        "m : ℕ → ℕ\nm zero = zero\nm (suc n) = unfold ◌+◌ in (zero + n)\n\nm-is : (n : ℕ) → m (suc n) ≡ n\nunfolding m ◌+◌\nm-is n = refl\n\nv : {k : ℕ} → D k → ℕ → ℕ\nv (mk k) zero = unfold ◌+◌ in (zero + k)\nv (mk k) (suc n) = unfold ◌+◌ in (k + n)\n\nv-is : (k : ℕ) → v (mk k) zero ≡ k\nunfolding v ◌+◌\nv-is k = refl\n\nlamc : ℕ → ℕ → ℕ\nlamc zero = λ y. y\nlamc (suc n) = λ y. unfold ◌+◌ in (n + y)\n\nlamc-is : (y : ℕ) → lamc (suc zero) y ≡ y\nunfolding lamc ◌+◌\nlamc-is y = refl\n\nw : ℕ → ℕ\nw zero = zero\nw (suc n) = unfold ◌+◌ in (zero + h n)\n  where\n    h : ℕ → ℕ\n    h x = x\n\ntwo : ℕ → ℕ\ntwo zero = unfold ◌+◌ in (zero + zero)\ntwo (suc n) = suc (unfold ◌+◌ in (zero + n)) + (unfold ◌+◌ in (n + zero))\n\npc : (n : ℕ) → n ≡ n\npc zero = refl\npc (suc n) = λ i. unfold ◌+◌ in (zero + suc n)\n",
    );
    assert_eq!(refused(&c), []);
    // (one constant for a form, however often its text is read)
    assert!(c.globals.lookup(&super::own("m.@unfold-1")).is_some());
    assert!(c.globals.lookup(&super::own("m.@unfold-2")).is_none());
    only(
        "m : ℕ → ℕ\nm zero = zero\nm (suc n) = unfold ◌+◌ in (zero + n)\n\nstuck : (n : ℕ) → m (suc n) ≡ n\nunfolding m\nstuck n = refl\n",
        "stuck",
        "`m.@unfold-1` is the constant that an `unfold … in` stands for",
    );
}

/// The check of a written clause reads the binders of a `λ {x}.` that begins the right-hand side as patterns, so the two readings' right-hand
/// sides begin in different places.
#[test]
fn a_right_hand_side_that_begins_with_an_implicit_binder() {
    let c = run(
        "iml : ℕ → {m : ℕ} → D m → ℕ\niml zero = λ {m}. λ e. zero\niml (suc n) = λ {m}. λ e. unfold ◌+◌ in (n + m)\n\nimy : ℕ → {m : ℕ} → ℕ → D m → ℕ\nimy zero = λ {m}. λ y e. y\nimy (suc n) = λ {m}. λ y e. unfold ◌+◌ in (n + m)\n\nimy-is : (y : ℕ) (e : D (suc zero)) → imy (suc zero) y e ≡ suc zero\nunfolding imy ◌+◌\nimy-is y e = refl\n\nskip : ℕ → {a m : ℕ} → ℕ → D a → D m → ℕ\nskip zero = λ {m = m}. λ y d e. y\nskip (suc n) = λ {m = m}. λ y d e. unfold ◌+◌ in (n + m)\n\nskip-is : (y : ℕ) (d : D zero) (e : D (suc zero)) → skip (suc zero) y d e ≡ suc zero\nunfolding skip ◌+◌\nskip-is y d e = refl\n",
    );
    assert_eq!(refused(&c), []);
}

/// What one clause's leaf says of its variables is not kept for the next clause's `where` block.
#[test]
fn a_leafs_reading_ends_with_the_leaf() {
    let c = run(
        "data Bool : Type 0 where\n  true false : Bool\n\ngg : ℕ → Bool → ℕ\ngg zero b = zero\ngg (suc n) true = suc (gg n true) + unfold ◌+◌ in (zero + n)\ngg (suc n) false = h n\n  where\n    h : (m : ℕ) → ℕ\n    h m = unfold ◌+◌ in (zero + m)\n",
    );
    assert_eq!(refused(&c), []);
    // (nor for a later function of a block, or for the body around it, whose contexts are shorter)
    let wide = "data Wide : Type 0 where\n  none : Wide\n  five : ℕ → ℕ → ℕ → ℕ → ℕ → Wide\n\n";
    let first = "    first : Wide → ℕ\n    first none = zero\n    first (five a b c d e) = unfold ◌+◌ in (a + b)\n";
    let c = run(&format!(
        "{wide}later : Wide → ℕ\nlater w = next (first w)\n  where\n{first}    next : ℕ → ℕ\n    next x = unfold ◌+◌ in (zero + x)\n\naround : Wide → ℕ\naround w = unfold ◌+◌ in (zero + first w)\n  where\n{first}"
    ));
    assert_eq!(refused(&c), []);
}

/// The clause's own variables are found by the order in which the check binds them, which is by dependency and not as they are written.
#[test]
fn the_clauses_variables_are_found_whatever_their_order() {
    let dord = "dord : {n : ℕ} → D n → (k : ℕ) → ℕ\ndord (mk n) zero = zero\ndord (mk n) (suc k) = unfold ◌+◌ in (k + n)\n\n";
    assert_eq!(
        refused(&run(&format!(
            "{dord}is : dord (mk zero) (suc (suc zero)) ≡ suc zero\nunfolding dord ◌+◌\nis = refl\n"
        ))),
        []
    );
    only(
        &format!(
            "{dord}not : dord (mk (suc zero)) (suc zero) ≡ zero\nunfolding dord ◌+◌\nnot = refl\n"
        ),
        "not",
        "",
    );
}

/// The check of a written clause holds what was lifted to the text: what follows `in` is read again and compared with the constant, also where the form waits for a later
/// argument. That they differ is a bug of antt's, and a gate that goes by the kind or the verdict hears it.
#[test]
fn the_check_of_a_clause_reads_the_form_again() {
    let to = "to : {A : Type 0} → A → (A → ℕ) → ℕ\nto a f = f a\n\n";
    for body in [
        "unfold ◌+◌ in honest (b + a) a",
        "to (unfold ◌+◌ in honest (b + a) a) (λ (c : ℕ). c)",
    ] {
        let text = format!(
            "{PRE}{}{to}sw : ℕ → ℕ → ℕ\nsw zero b = b\nsw (suc a) b = {body}\n",
            super::HONEST_AND_LIAR
        );
        assert_eq!(
            super::clauses_checked::stated(text.clone(), "sw").len(),
            2,
            "{body}"
        );
        let spoiled = antt_terms::with_large_stack(move |stack| {
            let _lies = super::TheDoorLies::in_forms();
            check_file(&text, stack)
        });
        let refused = refused(&spoiled);
        assert!(
            matches!(&refused[..], [(n, w)] if n == "sw" && w.contains("second")),
            "{refused:?}"
        );
        assert_eq!(
            spoiled.verdict(),
            crate::session::Verdict::RejectedElaboratorBug
        );
    }
}

/// A form that unfolds nothing new is what follows its `in`, at the second reading as at the first: inside another form, and beside one
/// under a line.
#[test]
fn a_form_that_unfolds_nothing_new_is_read_twice_like_any_text() {
    let c = run(
        "hn : ℕ → ℕ\nhn zero = zero\nhn (suc n) = unfold ◌+◌ double in (zero + (unfold double in double n))\n\nhx : ℕ → ℕ\nunfolding ◌+◌\nhx zero = unfold double in double zero\nhx (suc n) = unfold ◌+◌ in (zero + n)\n",
    );
    assert_eq!(refused(&c), []);
}

/// A form is lifted over the result of a recursive call inside it, outright or through a `let`: its constant takes the result as an
/// argument, and the clause hands in the call. The kernel checks what comes of it.
#[test]
fn a_form_is_lifted_over_a_recursive_calls_result() {
    let c = run(
        "r : ℕ → ℕ\nr zero = zero\nr (suc n) = unfold ◌+◌ in (zero + r n)\n\nl : ℕ → ℕ\nl zero = zero\nl (suc n) = let x : ℕ = l n in unfold ◌+◌ in (zero + x)\n\nt : ℕ → ℕ\nt zero = zero\nt (suc zero) = zero\nt (suc (suc n)) = unfold ◌+◌ in (t n + t (suc n))\n\nabbrev ap : {A B : Type 0} (f : A → B) {a b : A} → a ≡ b → f a ≡ f b\nap f p = λ i. f (p i)\n\nu : (n : ℕ) → n + zero ≡ n\nu zero = unfold ◌+◌ in refl\nu (suc n) = unfold ◌+◌ in ap suc (u n)\n",
    );
    assert_eq!(refused(&c), []);
    // (a sealed constant, which takes the call's result alone: `zero + r n` names no other variable once the call is put aside)
    let (g, ts) = (&c.globals, c.globals.terms());
    let chi = (g.lookup(&super::own("r.@unfold-1"))).expect("the form's constant");
    let sealed = g.def(chi).expect("admitted");
    assert_eq!(sealed.body, DefBody::Sealed);
    let Tm::SubTy(ty, _, _) = ts.get(sealed.ty) else {
        panic!("no face")
    };
    let Tm::Pi(_, _, rest) = ts.get(ty) else {
        panic!("no argument")
    };
    assert!(!matches!(ts.get(rest), Tm::Pi(..)), "one argument");
}

/// A form is lifted over a recursive call that names a variable bound inside it, and one whose text leans on what a `let` that holds a
/// call stands for. The constant takes the call as a function, before the `let`, and computes where what it names unfolds.
#[test]
fn a_form_is_lifted_over_a_recursive_call_as_a_function() {
    for text in [
        "r : ℕ → ℕ → ℕ\nr zero = λ m. m\nr (suc n) = unfold ◌+◌ in λ m. zero + r n m\n\nr-is : (n m : ℕ) → r (suc n) m ≡ r n m\nunfolding r ◌+◌\nr-is n m = refl\n",
        "r : (n : ℕ) → n + zero ≡ n\nr zero = unfold ◌+◌ in refl\nr (suc n) = unfold ◌+◌ in λ i. suc (r n i)\n\nr-is : (n : ℕ) (i : 𝕀) → unfold ◌+◌ in (r (suc n) i ≡ suc (r n i))\nunfolding r ◌+◌\nr-is n i = refl\n",
        "r : (n m : ℕ) → D m → ℕ\nr zero m d = m\nr (suc n) m d = unfold ◌+◌ in r n (zero + m) d\n",
        "r : ℕ → ℕ\nr zero = zero\nr (suc n) = let x : ℕ = r n in unfold ◌+◌ in (let e : x ≡ r n = refl in x)\n\nr-is : (n : ℕ) → r (suc n) ≡ r n\nunfolding r ◌+◌\nr-is n = refl\n",
    ] {
        let c = run(text);
        assert_eq!(refused(&c), [], "{text}");
        let constant = |k: u32| c.globals.lookup(&super::own(&format!("r.@unfold-{k}")));
        let last = (1..=2).rev().find_map(constant).expect("a constant");
        let sealed = c.globals.def(last).expect("admitted");
        assert_eq!(sealed.body, DefBody::Sealed, "{text}");
    }
}

/// A form is refused if the argument that gets smaller fits a recursive call only there or names a variable bound there, if the type
/// of a variable around it names the call, and if a blank of the call is read by what is forced; the call's result can be handed in.
#[test]
fn a_recursive_call_inside_the_form_is_refused_where_it_cannot_be_handed_in() {
    let words = "this `unfold … in` uses the result of a recursive call";
    only(
        "data V : ℕ → Type 0 where\n  nil : V zero\n  cons : (n : ℕ) → V n → V (suc n)\n\nr : (n : ℕ) → V n → ℕ\nr zero nil = zero\nr (suc n) (cons _ v) = unfold ◌+◌ in r (zero + n) v\n",
        "r",
        words,
    );
    only(
        "r : ℕ → ℕ\nr zero = zero\nr (suc n) = let g : D (r n) → ℕ = λ d. unfold ◌+◌ in (let e : D (zero + r n) = d in zero) in g (mk (r n))\n",
        "r",
        words,
    );
    // (the variable stands in one tuple with the argument that gets smaller)
    only(
        "record P : Type 0 where\n  l : ℕ\n  m : ℕ\n\ng : (ℕ → ℕ) → ℕ\ng h = h zero\n\nr : P → ℕ\nr (record { l = zero; m = m }) = m\nr (record { l = suc n; m = m }) = unfold ◌+◌ in g (λ j. zero + r (record { l = n; m = j }))\n",
        "r",
        words,
    );
    // (the call's blank is read by what is forced; written, it is no obstacle)
    let le = "data Le : ℕ → Type 0 where\n  z : Le zero\n  s : {n : ℕ} → Le n → Le (suc n)\n\nr : {n : ℕ} → Le n\nr {n = zero} = z\n";
    assert_eq!(
        refused(&run(&format!(
            "{le}r {{n = suc n}} = unfold ◌+◌ in s (r {{n = n}})\n"
        ))),
        []
    );
    only(
        &format!("{le}r {{n = suc n}} = unfold ◌+◌ in s r\n"),
        "r",
        words,
    );
    // (ill typed, it is refused as ever)
    let c = run(
        "r : (n : ℕ) → n + zero ≡ n\nr zero = unfold ◌+◌ in refl\nr (suc n) = unfold ◌+◌ in r n\n",
    );
    let [(name, _)] = &refused(&c)[..] else {
        panic!("{:?}", refused(&c))
    };
    assert_eq!(name, "r");
    let r = c.decls.iter().find(|d| d.name == "r").expect("reported");
    assert_eq!(r.errors[0].kind.name(), "TypeMismatch", "{:?}", r.errors);
    assert_eq!(
        refused(&run(
            "r : ℕ → ℕ\nr zero = zero\nr (suc n) = h (r n)\n  where\n    h : ℕ → ℕ\n    h x = unfold ◌+◌ in (zero + x)\n"
        )),
        []
    );
}

/// A hole in a `let` that the form does not name is a goal, whatever the form leans on.
#[test]
fn a_hole_in_a_let_beside_a_form_that_leans_on_a_recursive_call_is_a_goal() {
    for lets in [
        "let x : ℕ = ? in let y : ℕ = r n in",
        "let y : ℕ = r n in let x : ℕ = r n + ? in",
    ] {
        let c = run(&format!(
            "r : ℕ → ℕ\nr zero = zero\nr (suc n) = {lets} unfold ◌+◌ in (let e : y ≡ zero + r n = refl in y)\n"
        ));
        let r = c.decls.iter().find(|d| d.name == "r").expect("reported");
        assert_eq!(
            (r.status, r.goals.len(), r.errors.len()),
            (Status::HasHoles, 1, 0),
            "{lets}: {:?}",
            r.errors
        );
    }
}

/// A hole in a form in such a clause is a goal at the leaf.
#[test]
fn a_hole_in_a_form_in_a_clause_that_matches_is_a_goal() {
    let c = run("h : ℕ → ℕ\nh zero = zero\nh (suc n) = unfold ◌+◌ in ?\n");
    let h = c.decls.iter().find(|d| d.name == "h").expect("reported");
    assert_eq!(
        (h.status, h.goals.len(), h.errors.len()),
        (Status::HasHoles, 1, 0)
    );
}

/// A `where` function is read once, in its clause's own variables.
#[test]
fn a_where_function_of_a_clause_that_matches_holds_the_form() {
    let c = run(
        "helped : ℕ → ℕ\nhelped zero = zero\nhelped (suc n) = h n\n  where\n    h : ℕ → ℕ\n    h m = unfold ◌+◌ in (zero + m)\n\nhelped-is : (n : ℕ) → helped (suc n) ≡ n\nunfolding helped ◌+◌\nhelped-is n = refl\n",
    );
    assert_eq!(refused(&c), []);
}

/// Under `--allow-holes` a declaration that stands by its signature takes with it the constants that the signature names, and not the
/// body's; what comes after it is checked against that signature.
#[test]
fn a_signature_that_stands_alone_takes_its_constants_with_it() {
    let text = format!(
        "{PRE}held : (n : ℕ) (e : D n) → unfold ◌+◌ in (◌≡◌ {{A = D (zero + n)}} e e)\nunfolding ◌+◌\nheld n e = let k : ℕ = unfold double in double zero in ?\n\nuser : (n : ℕ) (e : D n) → unfold ◌+◌ in (◌≡◌ {{A = D (zero + n)}} e e)\nunfolding ◌+◌\nuser n e = held n e\n"
    );
    let c = antt_terms::with_large_stack(move |stack| {
        let opts = CheckOptions {
            allow_holes: true,
            ..CheckOptions::on(stack)
        };
        check_file_with(&text, opts)
    });
    let status = |n: &str| {
        c.decls
            .iter()
            .find(|d| d.name == n)
            .expect("reported")
            .status
    };
    assert_eq!(
        (status("held"), status("user")),
        (Status::HasHoles, Status::Admitted)
    );
    let has = |n: &str| c.globals.lookup(&super::own(n)).is_some();
    assert!(has("held.@unfold-1") && has("held.@unfold-1.@unfolding"));
    assert!(
        !has("held.@unfold-2"),
        "the body's constant has nothing to stand in"
    );
}

/// A `mutual` block that stands by its signatures takes their constants with it: that of a later member's signature goes in, and that of a body does not.
#[test]
fn a_block_that_stands_by_its_signatures_takes_their_constants_with_it() {
    let text = format!(
        "{PRE}mutual\n  g : ℕ → ℕ\n  g zero = ?\n  g (suc n) = unfold double in double n\n  f : (n : ℕ) → (unfold ◌+◌ in D (zero + n)) → ℕ\n  f zero e = zero\n  f (suc n) e = g n\n\nuser : (n : ℕ) → D n → ℕ\nunfolding ◌+◌\nuser n e = f n e\n"
    );
    let c = antt_terms::with_large_stack(move |stack| {
        let opts = CheckOptions {
            allow_holes: true,
            ..CheckOptions::on(stack)
        };
        check_file_with(&text, opts)
    });
    let user = c.decls.iter().find(|d| d.name == "user").expect("reported");
    assert_eq!(user.status, Status::Admitted, "{user:#?}");
    let has = |n: &str| c.globals.lookup(&super::own(n)).is_some();
    assert!(has("g.@unfold-1") && !has("g.@unfold-2"));
}

/// A probe's runs admit the declaration and withdraw it again, between its first run and its admission.
#[test]
fn a_declaration_with_a_probe_and_a_form_is_judged() {
    let c = run(
        "p : ℕ → ℕ\np n = unfold ◌+◌ in {! zero + n !}\n\nq : ℕ → ℕ\nq n = let k : ℕ = unfold ◌+◌ in (zero + n) in {! k !}\n\nmutual\n  r : ℕ → ℕ\n  r zero = unfold ◌+◌ in {! zero + zero !}\n  r (suc n) = t n\n  t : ℕ → ℕ\n  t zero = let k : ℕ = unfold ◌+◌ in (zero + zero) in {! k !}\n  t (suc n) = r n\n",
    );
    for name in ["p", "q", "r", "t"] {
        let d = c.decls.iter().find(|d| d.name == name).expect("reported");
        assert_eq!(
            (d.status, d.errors.len(), d.goals.len()),
            (Status::HasHoles, 0, 1),
            "{name}: {:?}",
            d.errors
        );
        let probe = d.goals[0].probe.as_ref().expect("a probe");
        assert!(probe.fits, "{name}: {probe:?}");
    }
}

/// The editor's run, which records a type at every name.
#[test]
fn the_recording_run_sees_the_form() {
    let text = format!("{PRE}add1 : ℕ → ℕ\nadd1 n = unfold ◌+◌ in (suc zero + n)\n");
    let c = antt_terms::with_large_stack(move |stack| {
        let opts = CheckOptions {
            record_info: true,
            ..CheckOptions::on(stack)
        };
        check_file_with(&text, opts)
    });
    assert_eq!(refused(&c), []);
}

/// Text beneath a face that splits is read once for each branch, and the type that constructors share once for each constructor. Where two readings meet, the later constant is the earlier one: in a term and
/// in a type, as an argument, beneath further binders, faces and forms, in a binder group's type, and in a clause that matches. The license holds in each branch.
#[test]
fn readings_of_one_form_agree_where_they_meet() {
    let c = run("abbrev arg : (i j : 𝕀) → [ i = 0 ∨ j = 0 ] → ℕ
unfolding double
arg i j = suc (unfold ◌+◌ in (zero + zero))

opened : (i : 𝕀) → arg i 0 ≡ suc zero
unfolding ◌+◌ double
opened i = refl

shut : (i : 𝕀) → arg i 0 ≡ suc zero
unfolding double
shut i = refl

deep : (i j k : 𝕀) → [ i = 0 ∨ j = 0 ] → [ j = 0 ∨ k = 1 ] → ℕ → ℕ
deep i j k = λ n. suc (unfold ◌+◌ in (n + (unfold double in double zero)))

typed : (i j : 𝕀) → [ i = 0 ∨ j = 0 ] → (x y : unfold ◌+◌ in D (zero + zero)) → x ≡ y → ℕ
typed i j x y e = zero

tube : ℕ → (i j : 𝕀) → ℕ
tube zero i j = zero
tube n i j = hcom 0 1 (zero + n) [ j = 1 ∨ i = 0 ↦ k. let p : zero + n ≡ n = unfold ◌+◌ in refl in p k ]

named : (zero ≡ zero) → (j : 𝕀) → ℕ → (m : 𝕀) → ℕ
named p j zero m = zero
named p j (suc a) m = hcom 0 1 a [ m = 0 ∨ j = 0 ↦ _. let b : ℕ = unfold ◌+◌ in (p m + p j) in a ]

stuck : (i j : 𝕀) → ([ i = 0 ∨ j = 0 ] → ℕ) → ℕ
stuck i j w = zero

group : (i j : 𝕀) (x y : D (stuck i j ([ i = 0 ∨ j = 0 ↦ unfold ◌+◌ in zero ]))) → x ≡ y → ℕ
group i j x y e = zero

data E : Type 0 where
  c d : (n : ℕ) → D (unfold ◌+◌ in (zero + n)) → E

swap : E → E
swap (c n x) = d n x
swap (d n x) = c n x
");
    let names: Vec<String> = refused(&c).into_iter().map(|it| it.0).collect();
    assert_eq!(names, ["shut"]);
}

/// The check of the written clauses reads a bare `elim`'s cases again, and makes no constant.
#[test]
fn a_form_in_a_bare_elims_case_is_lifted_once() {
    let c = run("f : ℕ → ℕ\nf = elim [ zero ↦ unfold double in double zero | suc n ↦ n ]\n");
    let has = |n: &str| c.globals.lookup(&super::own(n)).is_some();
    assert!(has("f.@unfold-1") && !has("f.@unfold-2"));
}

/// A form in dead text is never read.
#[test]
fn a_form_in_dead_text_takes_nothing_from_a_tactic() {
    let c = run("g : ℕ × ℕ → ℕ
g p = p.0

lem : (x y : ℕ) → g (x, y) ≡ x
unfolding g
lem x y = refl

abbrev K : (A : Type 0) → A → Type 0
K A a = ℕ

abbrev k : ([ 0 = 1 ] → ℕ) → Type 0
k u = ℕ

record R (p : ℕ × ℕ) : Type 0 where
  a : k ([ 0 = 1 ↦ unfold ◌+◌ in zero ])
  b : K (g p ≡ p.0) (simp lem)
");
    assert_eq!(refused(&c), []);
}

/// The layer of a record grows with its forms.
#[test]
fn a_record_with_many_forms_is_admitted() {
    let fields: String = (0..20)
        .map(|k| format!("  f{k} : D (unfold ◌+◌ in (zero + zero))\n"))
        .collect();
    assert_eq!(
        refused(&run(&format!("record R : Type 0 where\n{fields}"))),
        []
    );
}

/// At a partial type no boundary can be put, so the form is refused where it stands, whatever else the declaration writes.
#[test]
fn a_form_whose_readings_cannot_be_made_to_agree_is_refused_where_it_stands() {
    let text = "part : (i : 𝕀) → ([ i = 0 ] → ℕ) → ℕ → ℕ\npart i p n = n\n\n\
        c : (i j k : 𝕀) → [ i = 0 ∨ j = 0 ] → ℕ\nc i j k = part k (unfold ◌+◌ in zero) (unfold double in double zero)\n";
    only(text, "c", "antt reads this `unfold … in` more than once");
    let c = run(text);
    let d = c.decls.iter().find(|d| d.name == "c").expect("reported");
    let whole = format!("{PRE}{text}");
    assert_eq!(d.errors[0].span.text(&whole), "unfold ◌+◌ in zero");
}

/// `(x y : A)` reads `A` once for each name. A form in `A` is lifted for the first name alone, and `x` and `y` have one type: `x ≡ y` is
/// a type. So it is in a signature, in a body, at the leaf of a clause that matches (where this was an internal error), for a form
/// in a term's place, beneath binders of `A`'s own, in the type of such a binder, in a group inside the group, under a dimension,
/// and in a λ's annotation.
#[test]
fn a_form_in_the_type_of_a_binder_group_is_lifted_once() {
    let c = run("one : (x y : unfold ◌+◌ in D (zero + zero)) → x ≡ y → ℕ
one x y e = zero

three : (x y z : D (unfold ◌+◌ in (zero + zero))) → x ≡ z → ℕ
three x y z e = zero

beneath : (f g : (n : ℕ) → unfold ◌+◌ in D (zero + n)) → f ≡ g → ℕ
beneath f g e = zero

body : ℕ → ℕ
body n = let p : (x y : unfold ◌+◌ in D (zero + n)) → x ≡ y → ℕ = λ x y e. n in n

leaf : ℕ → ℕ
leaf zero = zero
leaf (suc n) = let p : (x y : unfold ◌+◌ in D (zero + n)) → x ≡ y → ℕ = λ x y e. n in n

leaf-beneath : ℕ → ℕ
leaf-beneath zero = zero
leaf-beneath (suc n) = let p : (x y : (a : ℕ) → unfold ◌+◌ in D (zero + a)) → x ≡ y → ℕ = λ x y e. n in n

inner : (f g : (m n : ℕ) → (a : unfold ◌+◌ in D (zero + n)) → ℕ) → f ≡ g → ℕ
inner f g e = zero

unswapped : (f g : (m n : ℕ) → (a : unfold ◌+◌ in D (zero + n)) → ℕ) → f ≡ (λ m n. g m n) → ℕ
unswapped f g e = zero

groups : (f g : (a b : unfold ◌+◌ in D (zero + zero)) → a ≡ b → ℕ) → f ≡ g → ℕ
groups f g e = zero

bounded : (x y : ◌≡◌ {A = zero ≡ zero} (λ i. unfold ◌+◌ in (zero + zero)) refl) → x ≡ y → ℕ
bounded x y e = zero

both : {A : Type 0} → (A → A → ℕ) → ℕ
both f = zero

lam : ℕ
lam = both (λ (x y : unfold ◌+◌ in D (zero + zero)). zero)
");
    assert_eq!(refused(&c), []);
    // one pair of entries for each form, however many names the group has
    let all = [
        "one",
        "three",
        "beneath",
        "body",
        "leaf",
        "leaf-beneath",
        "inner",
        "unswapped",
        "groups",
        "bounded",
        "lam",
    ];
    for of in all {
        let has = |n: u32| (c.globals.lookup(&super::own(&format!("{of}.@unfold-{n}")))).is_some();
        assert!(has(1) && !has(2), "{of}");
    }
    // the later name's type is the first's, not the first's with the binders over the form mixed up: `g`'s third argument hangs on
    // its second, so `g` with its first two exchanged is no `f` (`unswapped`, above, differs in that alone)
    let refused = refused(&run(
        "swapped : (f g : (m n : ℕ) → (a : unfold ◌+◌ in D (zero + n)) → ℕ) → f ≡ (λ m n. g n m) → ℕ\nswapped f g e = zero\n",
    ));
    assert!(
        matches!(&refused[..], [(n, _)] if n == "swapped"),
        "{refused:?}"
    );
    // with a hole in it nothing is lifted, and the hole is one goal
    let holed = format!("{PRE}h : (x y : unfold ◌+◌ in D (zero + ?)) → ℕ\nh x y = zero\n");
    let c = antt_terms::with_large_stack(move |stack| {
        let options = CheckOptions {
            allow_holes: true,
            ..CheckOptions::on(stack)
        };
        check_file_with(&holed, options)
    });
    let h = c.decls.iter().find(|d| d.name == "h").expect("reported");
    assert_eq!((h.errors.len(), h.goals.len()), (0, 1), "{:?}", h.errors);
}

/// Every declaration of a `mod _` block reads the block's parameters for itself.
#[test]
fn a_form_in_a_modules_parameters_is_refused() {
    let refused = refused(&run(
        "mod _ (n : ℕ) (e : unfold ◌+◌ in D (zero + n)) where\n  k : ℕ\n  k = zero\n\n  data E : Type 0 where\n\n  record W : Type 0 where\n",
    ));
    let told = |(_, w): &(String, String)| w.contains("in the parameters of a `mod _` block");
    assert!(
        refused.len() == 3 && refused.iter().all(told),
        "{refused:?}"
    );
}

/// The form stands in a record's parameters and fields, in a constructor's fields, indices and faces, in a `mutual` block of data types, on an `open` line and in the line of a `com`.
/// The license holds: what it stands for computes only where its names are unfolded. Text that is dropped (`Dropped`'s annotation) may hold a form. A declaration that is refused leaves no constant behind.
#[test]
fn the_form_stands_in_data_types_records_and_open_lines() {
    let c = run("record W0 : Type 0 where
  k : ℕ

abbrev w0 : ℕ → W0
w0 n = record { k = n }

abbrev At : {A : Type 0} → A → Type 0
At a = ℕ

record W (n : ℕ) (x : unfold ◌+◌ in D (zero + n)) : Type 0 where
  p : D (unfold ◌+◌ in (zero + n))
  q : W0
  open q use k
  r : D k

data E : ℕ → Type 0 where
  e : (n : ℕ) → (unfold ◌+◌ in D (zero + n)) → E (unfold ◌+◌ in (zero + n))
  s : (n : ℕ) → E n → (unfold ◌+◌ in D (zero + n)) → E n

data H : Type 0 where
  pt : ℕ → H
  ln : (n : ℕ) (i : 𝕀) → H [ i = 0 ↦ pt (unfold ◌+◌ in (zero + n)) | i = 1 ↦ pt n ]

mutual
  data A : Type 0 where
    a : (unfold ◌+◌ in D (zero + zero)) → B → A
  data B : Type 0 where
    b : (unfold ◌+◌ in D (zero + zero)) → A → B

open w0 (unfold ◌+◌ in (zero + zero)) use k as k0

c : (k : 𝕀) → ℕ
c k = let y = com 0 1 (i. unfold ◌+◌ in ℕ) (unfold ◌+◌ in zero) [ k = 0 ↦ j. unfold ◌+◌ in zero ] in k0

group : (k : 𝕀) → (x y : At (com 0 1 (i. unfold ◌+◌ in ℕ) (unfold ◌+◌ in zero) [ k = 0 ↦ j. unfold ◌+◌ in zero ])) → ℕ
group k x y = x

abbrev second : ℕ → ℕ → ℕ
second m n = n

abbrev at_zero : (D zero → ℕ) → ℕ
at_zero g = g (mk zero)

record Dropped : Type 0 where
  p : D (at_zero (λ (x : D (second (unfold ◌+◌ in (zero + zero)) zero)). zero))

opened : (n : ℕ) → D n → E n
unfolding ◌+◌
opened n d = e n d

shut : (n : ℕ) → D n → E n
shut n d = e n d

data Bad : Type 1 where
  bad : (unfold ◌+◌ in D (zero + zero)) → (X : Type 1) → Bad
");
    let names: Vec<String> = refused(&c).into_iter().map(|it| it.0).collect();
    assert_eq!(names, ["shut", "Bad"]);
    let has = |n: &str| c.globals.lookup(&super::own(n)).is_some();
    assert!(has("W.@unfold-2") && has("E.@unfold-3") && has("A.@unfold-2"));
    assert!(!has("Bad.@unfold-1"));
}

/// One argument at both ends of a path constructor is one point, also where it holds a form.
#[test]
fn a_form_at_both_ends_of_a_path_constructor_is_one_constant() {
    let c = run("abbrev Loop : (A : Type 0) → A → Type 0
Loop A a = a ≡ a

data L : Type 0 where
  k : ℕ → L
  l : (n : ℕ) → Loop L (k (unfold ◌+◌ in (zero + n)))

ends : (n : ℕ) → Loop L (l n 0)
ends n = l n
");
    assert_eq!(refused(&c), []);
    // (an end is moved under the dimension, and a refusal inside it keeps its place)
    let wrong = "data F : ℕ → Type 0 where
  at : (n : ℕ) → F n
  up : (n : ℕ) → F n → F (suc n)
  p : (n : ℕ) → Path (F (suc n)) (at (suc n)) (up n (at (suc n)))
";
    let c = run(wrong);
    let at = c.decls.last().expect("F").errors[0].span.start as usize;
    assert!(at > PRE.len() + wrong.find("up n").expect("the end"));
}

/// A blank that was made outside the form is not settled by what holds only inside it.
#[test]
fn a_blank_made_outside_is_not_solved_inside() {
    let pre = "abbrev idD : (k : ℕ) → D k → D k\nidD k e = e\n\nabbrev one : {k : ℕ} → D k → ℕ\none a = zero\n\n";
    only(
        &format!("{pre}r : (n : ℕ) → D n → ℕ\nr n e = one (unfold ◌+◌ in idD (zero + n) e)\n"),
        "r",
        "decides no blank outside it); ?0",
    );
}

const THEN: &str = "then : {a b c : ℕ} → a ≡ b → b ≡ c → a ≡ c\nthen {a = a} p q = λ i. hcom 0 1 (p i) [ i = 0 ↦ _. a | i = 1 ↦ j. q j ]\n\n";

/// Of a form and a check that both wait to the end, the check is told, unless it waits for the form.
#[test]
fn a_check_that_is_left_is_told_before_a_form_that_waits() {
    let k = "k : {A : Type 0} → A → ℕ\nk a = zero\n\n";
    let inside = format!("{k}t : ℕ\nt = k (unfold ◌+◌ in (zero, zero))\n");
    only(&inside, "t", "a tuple is checked against a type not yet");
    let after = format!(
        "{THEN}t : (x y : ℕ) → zero + x ≡ y\nt x y = then (unfold ◌+◌ in refl) assumption\n"
    );
    only(&after, "t", "`assumption`");
    let behind = "g : {k : ℕ} (d : D k) → d ≡ d → ℕ\ng d e = zero\n\nt : ℕ\nt = g (unfold ◌+◌ in mk zero) assumption\n";
    only(behind, "t", "the implicit argument {k} of `g`");
}

/// The blank in the form's type is solved by a term that holds the form.
#[test]
fn a_form_that_waits_for_itself_names_the_blank() {
    let text = "abbrev N : ℕ → Type 0\nN k = ℕ\n\nf : {k : ℕ} (x : N k) → k ≡ double x → ℕ\nf x e = x\n\nt : ℕ\nt = f (unfold double in zero) refl\n";
    only(text, "t", "the implicit argument {k} of `f`");
}

/// A form that waits for what a hole leaves open stands as a hole, wherever the hole is written.
#[test]
fn a_form_that_waits_for_a_hole_is_no_refusal() {
    let f = "f : (k : ℕ) → zero + k ≡ k → D k → ℕ\nf k e d = zero\n\ng : (k : ℕ) → (D k → ℕ) → ℕ\ng k h = zero\n\nh : {k : ℕ} → D k → ℕ\nh d = zero\n\n";
    for body in [
        "f _ (unfold ◌+◌ in refl) ?",
        "f ? (unfold ◌+◌ in refl) (mk _)",
        "g ? (λ d. unfold ◌+◌ in h d)",
    ] {
        let c = run(&format!("{f}t : ℕ\nt = {body}\n"));
        let t = c.decls.iter().find(|d| d.name == "t").expect("reported");
        assert_eq!((t.errors.len(), t.goals.len()), (0, 1), "{body}");
    }
}

/// Each form of the chain waits for the one before it.
#[test]
fn a_chain_of_forms_that_wait_is_not_read_as_a_tree() {
    let links: String = (1..=40)
        .map(|k| format!("let x{k} : ℕ = unfold ◌+◌ in (x{} + x{0}) in ", k - 1))
        .collect();
    let c = run(&format!(
        "t : ℕ → ℕ\nt n = let x0 : ℕ = _ in {links}let e : x0 ≡ n = refl in x40\n"
    ));
    assert_eq!(refused(&c), []);
    only(
        &format!("t : ℕ → ℕ\nt n = let x0 : ℕ = _ in {links}x40\n"),
        "t",
        "decides no blank outside it); ?0",
    );
}

/// The constants are numbered as their texts are read, however long a form waits.
#[test]
fn a_form_that_waits_has_the_number_that_it_has_with_the_blank_written() {
    let f = "f : (k : ℕ) → zero + k ≡ k → ℕ → D k → ℕ\nf k e n d = zero\n\n";
    for k in ["_", "zero"] {
        let c = run(&format!(
            "{f}t : ℕ\nt = f {k} (unfold ◌+◌ in refl) (unfold double in zero) (mk zero)\n"
        ));
        let has = |n: &str| c.globals.lookup(&super::own(n)).is_some();
        assert!(has("t.@unfold-1.@unfolding") && !has("t.@unfold-2.@unfolding"));
    }
}

/// A try that is dropped takes its reading of a form with it, and the number.
#[test]
fn a_dropped_try_leaves_no_reading_behind() {
    let c = run("k : {A : Type 0} → (A → ℕ) → A → ℕ\nk f a = f a\n\nl : (n : ℕ) → n ≡ suc n → ℕ ≡ ℕ\nl n e = refl\n
t : ℕ → ℕ
t zero = zero
t (suc n) = first_of (rw (l n (unfold ◌+◌ in assumption)), assumption)

u : ℕ × ℕ → ℕ → ℕ
u p zero = zero
u p (suc n) = k (λ q. elim p.0 [ zero ↦ unfold ◌+◌ in q.1 + n | suc m ↦ m ]) p
");
    assert_eq!(refused(&c), []);
    let has = |n: &str| c.globals.lookup(&super::own(n)).is_some();
    assert!(!has("t.@unfold-1") && has("u.@unfold-1") && !has("u.@unfold-2"));
}

/// A goal whose type comes to name the constant after the hole was met keeps a text that names it.
#[test]
fn a_goal_never_shows_an_entrys_number() {
    let pre = "abbrev idD : (k : ℕ) → D k → D k\nidD k e = e\n\nabbrev const2 : {k : ℕ} → D k → D k → ℕ\nconst2 a b = zero\n\n";
    let c = run(&format!(
        "{pre}r : ℕ → ℕ\nr n = const2 (idD _ ?) (mk (unfold ◌+◌ in (zero + n)))\n"
    ));
    let shown = format!(
        "{:?}",
        c.decls
            .iter()
            .find(|d| d.name == "r")
            .expect("reported")
            .goals
    );
    assert!(shown.contains("D (r.@unfold-1 n)"), "{shown}");
}

/// A goal that shows the constant, in its type or only in its context, says that it does not paste back.
#[test]
fn a_goal_that_shows_the_constant_says_that_it_does_not_paste_back() {
    let c = run(
        "lem : (n : ℕ) → D (unfold ◌+◌ in (zero + n)) → ℕ\nlem n d = zero\n\n\
         a : ℕ → ℕ\na n = lem n ?\n\nb : ℕ → ℕ\nb n = let h = lem n in ?\n\nc : ℕ → ℕ\nc n = ?\n",
    );
    let says = |name: &str| {
        let it = c.decls.iter().find(|d| d.name == name).expect("reported");
        (it.goals[0].goal_text()).contains(crate::report::A_FORMS_CONSTANT)
    };
    assert_eq!([says("a"), says("b"), says("c")], [true, true, false]);
}

/// For a proof a goal shows `_`, which pastes back. Anything else, and a refusal, keeps the name.
#[test]
fn a_goal_leaves_the_constant_of_a_proof_blank() {
    let said = "with : (n : ℕ) → zero + n ≡ n → ℕ\nwith n p = n\n\nt : (n : ℕ) → with n (unfold ◌+◌ in refl) ≡ n\n";
    let c = run(&format!("{said}t n = ?\n"));
    let text = c.decls.last().expect("t").goals[0].goal_text();
    assert!(text.starts_with("with n _ ≡ n"), "{text}");
    assert!(text.contains(crate::report::A_FORM_LEFT_BLANK), "{text}");
    let c = run(&format!("{said}t n = let g : with n _ ≡ n = ? in g\n"));
    assert_eq!(c.decls.last().expect("t").status, Status::HasHoles);
    let goal = |text: &str| run(text).decls.last().expect("t").goals[0].goal_text();
    for data in [
        "abbrev N : Type 0\nN = ℕ\n\nt : (n : ℕ) (P : N → Type 0) → P (unfold ◌+◌ in zero + n)\nt n P = ?\n",
        "Z : Type 0\nZ = ℕ\n\nt : (n : ℕ) (P : Z → Type 0) → P (unfold Z in n)\nt n P = ?\n",
        "t : (n : ℕ) (P : D (zero + n) ≡ D n → Type 0) → P (unfold ◌+◌ in refl)\nt n P = ?\n",
    ] {
        let text = goal(data);
        assert!(text.starts_with("P (t.@unfold-1 n)"), "{text}");
    }
    let text = goal(
        "idx : {a : ℕ} → zero + a ≡ a → ℕ\nidx {a} p = a\n\nt : (n : ℕ) → idx {a = n} (unfold ◌+◌ in refl) ≡ n\nt n = ?\n",
    );
    assert!(text.starts_with("idx {a = n} _ ≡ n"), "{text}");
    let text = goal(
        "data W (n : ℕ) : Type 0 where\n  w : zero + n ≡ n → W n\n\nwn : {n : ℕ} → W n → ℕ\nwn {n} x = n\n\nix : {n : ℕ} → D n → ℕ\nix {n} x = n\n\nto : (n : ℕ) → D n\nto n = mk n\n\n\
         t : {c : ℕ} → ℕ → ℕ → ℕ\nt {c} zero a = a\nt {c} (suc n) a = let q : t {c = c} n (ix (to (wn {n = a} (w (unfold ◌+◌ in refl))))) ≡ a = ? in a\n",
    );
    assert!(text.contains("wn {n = a} (w _)"), "{text}");
    let again =
        "unfolding with\nt n = refl\n\nu : (n : ℕ) → with n (unfold ◌+◌ in refl) ≡ n\nu n = t n\n";
    only(&format!("{said}{again}"), "u", "t.@unfold-1 n");
}

/// The goal of `t n = let {bound} in {then}`, where `FORM` stands for an `unfold … in`.
fn beneath_a_let(bound: &str, then: &str) -> crate::report::Goal {
    let bound = bound.replace("FORM", "unfold ◌+◌ in (zero + n)");
    let c = run(&format!(
        "abbrev twice : ℕ → ℕ\ntwice zero = zero\ntwice (suc n) = suc (suc (twice n))\n\n\
         t : ℕ → ℕ\nt n = let {bound} in {then}\n"
    ));
    let t = c.decls.iter().find(|d| d.name == "t").expect("reported");
    t.goals[0].clone()
}

/// A `let`'s value that holds the constant is left out, since the text has it. It stays where it tells where a constant comes from that
/// a type or a blank's solution shows.
#[test]
fn a_value_that_holds_the_constant_is_left_out() {
    for bound in ["w : ℕ = FORM", "w : ℕ = suc (FORM)"] {
        let g = beneath_a_let(bound, "let x : D n = ? in n");
        assert_eq!(g.context_text(), "n : ℕ\nw ≔ … : ℕ");
        assert_eq!(g.goal_text(), "D n");
    }
    let g = beneath_a_let("(u, v) : ℕ × ℕ = (FORM, n)", "let x : D n = ? in n");
    assert_eq!(g.context_text(), "n : ℕ\nu ≔ … : ℕ\nv ≔ n : ℕ");
    let g = beneath_a_let("w : D n → ℕ = λ d. FORM", "let x : D (w (mk n)) = ? in n");
    let line = "w ≔ λ d. t.@unfold-1 n : D n → ℕ";
    assert_eq!(g.context_text(), format!("n : ℕ\n{line}"));
    assert!(g.goal_text().contains(crate::report::A_FORMS_CONSTANT));
    for then in [
        "let y : ℕ = _ in let x : D y = ? in let z : suc y ≡ w = refl in n",
        "let y : ℕ = _ in let z : suc y ≡ w = refl in let x : D zero = ? in n",
        "let (y, v) : ℕ × ℕ = (_, n) in let z : suc y ≡ w = refl in let x : D zero = ? in n",
    ] {
        let shown = beneath_a_let("w : ℕ = suc (FORM)", then).context_text();
        let lines = "w ≔ suc (t.@unfold-1 n) : ℕ\ny ≔ t.@unfold-1 n : ℕ";
        assert!(shown.contains(lines), "{shown}");
    }
}

/// A goal leaves the value out, and writes the constant by the `let`, also where the form still waits when the hole is met.
#[test]
fn a_goal_writes_a_form_that_waited_by_its_let() {
    let bound = "y : ℕ = _ in let w : ℕ = unfold ◌+◌ in (y + n)";
    let g = beneath_a_let(bound, "let x : D w = ? in let z : y ≡ n = refl in n");
    assert_eq!(g.goal_text(), "D w");
    assert!(g.context_text().ends_with("w ≔ … : ℕ"), "{g:?}");
}

/// A goal writes the constant by a `let` that holds it, and computes with the `let`'s name where the constant is stuck.
#[test]
fn a_goal_writes_the_constant_by_the_let_that_holds_it() {
    for (bound, stated, shown) in [
        ("w : ℕ × ℕ = (n, FORM)", "D w.0 × D w.1", "D n × D w.1"),
        (
            "w : ℕ → ℕ = λ n. FORM",
            "D (w (twice (suc n)))",
            "D (w (twice (suc n)))  (computed: D (w (suc (suc (twice n)))))",
        ),
        (
            "w : Type 0 = unfold ◌+◌ in D (zero + zero)",
            "w → D n",
            "w → D n",
        ),
    ] {
        let g = beneath_a_let(bound, &format!("let x : {stated} = ? in n"));
        assert_eq!(g.goal_text(), shown);
    }
    // what a blank is solved with after the hole
    for (then, line) in [
        (
            "let y : ℕ = _ in let x : D y = ? in let z : y ≡ suc w = refl in n",
            "y ≔ suc w : ℕ",
        ),
        ("(λ (d : D _). let x : D n = ? in n) (mk w)", "d : D w"),
    ] {
        let g = beneath_a_let("w : ℕ = FORM", then);
        assert_eq!(g.context_text(), format!("n : ℕ\nw ≔ … : ℕ\n{line}"));
    }
    // where the constant computes, a form computed with `w` as a variable would stop short
    let under = "unfold ◌+◌ in (let x : D (w + n) = ? in n)";
    let g = beneath_a_let("w : ℕ = FORM", under);
    assert_eq!(g.goal_text(), "D (w + n)  (computed: D (n + n))");
    assert!(g.context_text().contains("w ≔ 0 + n : ℕ"));
}

/// Where the constant computes, a print has what follows the `in`, and each such type is taken when it is pasted back.
#[test]
fn a_constant_that_computes_is_written_as_what_follows_in() {
    let pre = "twice : ℕ → ℕ\nunfolding ◌+◌\ntwice n = n + n\n\n\
        id {ℓ} : {A : Type ℓ} → A → A\nid a = a\n\n\
        at {ℓ} : (A : Type ℓ) (a : A) → ◌≡◌ {A = A} (unfold id in id a) a → ℕ\nat A a e = zero\n\n\
        nest : (n : ℕ) → D (unfold ◌+◌ in suc (unfold double in double (zero + n))) → ℕ\nnest n d = zero\n\n";
    for (of, line, body, shown) in [
        ("D (FORM)", "◌+◌", "HOLE", "D (0 + n)"),
        ("D (FORM)", "twice", "HOLE", "D (0 + n)"),
        ("(unfold ◌+◌ in D (zero + n))", "◌+◌", "HOLE", "D (0 + n)"),
        (
            "(let p : ℕ × ℕ = unfold ◌+◌ in (n + n, n) in D p.0)",
            "◌+◌",
            "HOLE",
            "D (n + n)",
        ),
        (
            "(let f : ℕ → ℕ = unfold ◌+◌ in λ k. n + k in D (f n))",
            "◌+◌",
            "HOLE",
            "D (n + n)",
        ),
        ("ℕ", "id", "at ℕ n (HOLE)", "id n ≡ n"),
        ("ℕ", "double", "unfold id in at ℕ n (HOLE)", "id n ≡ n"),
        (
            "ℕ",
            "◌+◌ double",
            "nest n (HOLE)",
            "D (suc (double (0 + n)))",
        ),
        ("ℕ", "◌+◌", "nest n (HOLE)", "D (suc (nest.@unfold-1 n))"),
    ] {
        let of = of.replace("FORM", "unfold ◌+◌ in (zero + n)");
        let t = |hole: &str| {
            let body = body.replace("HOLE", hole);
            let c = run(&format!(
                "{pre}t : (n : ℕ) → {of}\nunfolding {line}\nt n = {body}\n"
            ));
            (c.decls.into_iter().find(|d| d.name == "t")).expect("reported")
        };
        let hole = t("?");
        assert_eq!(hole.errors, [], "{shown}");
        assert_eq!(hole.goals[0].goal.as_ref().expect("shown").glued, shown);
        let said = t("Type 0").errors[0].words().into_owned();
        assert!(said.contains(&format!("`{shown}`")), "{said}");
        // (a blank that stays open under a form is refused)
        if !body.starts_with("unfold") {
            assert_eq!(t("_").obligations[0].decided_by[0].slot_type.glued, shown);
        }
        // (a blank serves for the name that no text can write)
        let shown = shown.replace("(nest.@unfold-1 n)", "_");
        let pasted = t(&format!("let x : {shown} = ? in x"));
        assert_eq!((pasted.errors, pasted.obligations), (vec![], vec![]));
    }
}

/// The constants keep their names where what follows an `in` is too long once its `let`s are written out, and the goal is computed in few steps.
#[test]
fn a_constant_keeps_its_name_where_what_follows_in_is_too_long() {
    let nest = |f: &str, deep, of| format!("{}{of}{}", f.repeat(deep), ")".repeat(deep));
    let chain = |first: &str, next: &dyn Fn(usize) -> String, long: usize| {
        let lets = (1..long).map(|k| format!("let a{} : {} in ", k + 1, next(k)));
        format!("let a1 : {first} in {}", String::from_iter(lets))
    };
    let doubling = |k| chain("ℕ = n", &|k| format!("ℕ = a{k} + a{k}"), k) + &format!("a{k}");
    let t = |of: &str, body: &str| {
        let text = format!(
            "{PRE}lem : (n : ℕ) → D (unfold ◌+◌ in {of}) × D (unfold ◌+◌ in zero + n) → ℕ\nlem n d = zero\n\n\
             g : {{k : ℕ}} → D k → D (unfold ◌+◌ in let a : ℕ = k in a + a)\ng d = mk _\n\n\
             both : {{k : ℕ}} → D k → D k → ℕ\nboth d e = zero\n\n\
             t : ℕ → ℕ\nt n = {body}\n"
        );
        antt_terms::with_large_stack(move |stack| {
            let c = check_file(&text, stack);
            let took = crate::session::COMPUTED_FORMS_TOOK.get();
            assert!(took < 100_000, "{took}");
            (c.decls.into_iter().find(|d| d.name == "t")).expect("reported")
        })
    };
    let goal = |of: &str, body: &str| t(of, body).goals[0].goal.clone().expect("shown").glued;
    let twice = nest("(λ (x : ℕ). x + x) (", 24, "n");
    let by_a_let = format!("let f : ℕ → ℕ = λ x. x + x in {}", nest("f (", 24, "n"));
    for of in [&doubling(24), &twice, &by_a_let] {
        let shown = goal(of, "unfold ◌+◌ in lem n ?");
        assert_eq!(shown, "D (lem.@unfold-1 n) × D (lem.@unfold-2 n)");
    }
    let calls = format!("unfold ◌+◌ in both ({}) ?", nest("g (", 24, "mk n"));
    let names = nest("(g.@unfold-1 ", 24, "n");
    assert_eq!(goal("n + n", &calls), format!("D {names}"));
    let own = doubling(24);
    let own = format!("let w : ℕ = unfold ◌+◌ in ({own}) in unfold ◌+◌ in both (mk w) ?");
    assert_eq!(goal("n + n", &own), "D w");
    // each value is used once; a short text doubles a few times
    let next = |k| format!("ℕ × ℕ = (n + a{k}.1, a{k}.0)");
    let once = chain("ℕ × ℕ = (n, n)", &next, 200) + "a200.0";
    assert!(!goal(&once, "unfold ◌+◌ in lem n ?").contains('@'));
    let refused = t(&doubling(9), "unfold ◌+◌ in lem n (Type 0)");
    assert!(!refused.errors[0].words().contains('@'));
    // each `let` holds a form that names the one before
    let next = |k| format!("ℕ = unfold ◌+◌ in suc a{k}");
    let held = t("n + n", &(chain("ℕ = n", &next, 200) + "unfold ◌+◌ in ?"));
    let value = |k: usize| {
        &held.goals[0].context[k]
            .value
            .as_ref()
            .expect("a let")
            .glued
    };
    assert_eq!(value(2), "let a1' : ℕ = n in suc a1'");
    assert_eq!(value(200), "t.@unfold-199 n");
}

/// What is printed when the declaration ends writes the constant by a `let` too; and a refusal on instances or of a match says what the constant is.
#[test]
fn late_prints_write_the_constant_by_a_let_and_say_what_it_is() {
    let pre = "abbrev pr : ℕ → ℕ\npr zero = zero\npr (suc n) = n\n\n\
        later : {a b : ℕ} → D (pr a) → a ≡ b → ℕ\nlater d e = zero\n\n\
        both : {a b : ℕ} → pr a ≡ pr a → a ≡ b → ℕ\nboth p e = zero\n\n\
        record Sz (n : ℕ) : Type 0 where\n  size : ℕ\n\n\
        want : (n : ℕ) → ⦃s : Sz n⦄ → ℕ\nwant n = n\n\n";
    let t = |body: &str| {
        let body = body.replace("FORM", "unfold ◌+◌ in (zero + n)");
        let c = run(&format!(
            "{pre}t : (n k : ℕ) → k ≡ n → ℕ\nt n k e = {body}\n"
        ));
        (c.decls.into_iter().find(|d| d.name == "t")).expect("reported")
    };
    let holds = "holds an `unfold … in`, which computes only where `◌+◌` is unfolded";
    let is = "`t.@unfold-1` is the constant that an `unfold … in` stands for";
    for (body, shows, says) in [
        (
            "let w : ℕ = FORM in later (mk w) e",
            "w`: does not hold",
            holds,
        ),
        (
            "let (a, b) : ℕ × ℕ = (n, FORM) in later (mk b) e",
            "≟ `b`",
            holds,
        ),
        ("let w : ℕ = FORM in both (λ i. pr w) e", "`pr w`", holds),
        ("later (mk (FORM)) e", "≟ `t.@unfold-1 n`", is),
        ("both (λ i. pr (FORM)) e", "`pr (t.@unfold-1 n)`", is),
        ("let w : ℕ = FORM in want w", "`Sz w`", holds),
        ("want (FORM)", "`Sz (t.@unfold-1 n)`", is),
        (
            "let w : ℕ = FORM in let f : D w → ℕ = λ d. elim d [ mk zero ↦ n ] in n",
            "the value `w`",
            holds,
        ),
        (
            "let w : ℕ = suc (FORM) in let y : ℕ = _ in let z : suc y ≡ w = refl in let x : D y = mk n in n",
            "type `D y`",
            holds,
        ),
    ] {
        let said = t(body).errors[0].words().into_owned();
        assert!(said.contains(shows) && said.contains(says), "{said}");
        assert_eq!(said.contains("@unfold-"), says == is, "{said}");
    }
    let text = |body: &str| {
        crate::report::obligations_text("t", &t(body).obligations, |_| String::new()).concat()
    };
    for (body, shows) in [
        ("let w : ℕ = FORM in let y : D w = _ in n", "type `D w`"),
        (
            "let g : ℕ → ℕ = λ n. FORM in let y : (j : ℕ) → D (g j) = _ in n",
            "type `(j : ℕ) → D (g j)`",
        ),
        (
            "let w : ℕ = FORM in let y : ℕ = _ in let d : D (pr y) = mk w in n",
            "≟ `w`",
        ),
        ("let y : D (FORM) = _ in n", crate::report::A_FORMS_CONSTANT),
    ] {
        let said = text(body);
        assert!(said.contains(shows), "{said}");
        assert_eq!(said.contains("@unfold-"), shows.contains('@'), "{said}");
    }
    let g = &t("later (mk (FORM)) ?").goals[0];
    assert!(g.goal_text().contains(crate::report::A_FORMS_CONSTANT));
}

/// A refusal writes the constant by a `let` that holds it, and the help with `unfolding` tries what the form names.
#[test]
fn a_refusal_writes_the_constant_and_asks_for_what_it_waits_for() {
    let c = run(
        "c : ℕ → ℕ\nc zero = zero\nc (suc k) = unfold ◌+◌ in (zero + k)\n\n\
         abbrev p : (n : ℕ) → zero + n ≡ n\np n = λ i. unfold ◌+◌ in n\n\n\
         abbrev T : Type 0\nT = unfold ◌+◌ in (D (zero + zero) → ℕ)\n\n\
         lem : (n : ℕ) → D (unfold ◌+◌ in (zero + n)) → ℕ\nlem n d = zero\n\n\
         held : ℕ → ℕ\nheld n = let w : ℕ = unfold ◌+◌ in (zero + n) in let x : w ≡ n = refl in n\n\n\
         field : ℕ → ℕ\nfield n = let w : ℕ × ℕ = (n, unfold ◌+◌ in (zero + n)) in let x : D w.1 = mk w.0 in n\n\n\
         apart : ℕ → ℕ\napart n = let w : ℕ = unfold ◌+◌ in (zero + n) in let x : D w = mk w in x\n\n\
         taken : ℕ → ℕ\ntaken n = let (a, b) : ℕ × ℕ = (n, unfold ◌+◌ in (zero + n)) in let x : D b = mk a in n\n\n\
         tactic : (n : ℕ) → (suc n ≡ n) → ℕ\ntactic n e = let w : ℕ = unfold ◌+◌ in (zero + n) in let x : w ≡ n = rw e refl in n\n\n\
         no-path : (n : ℕ) → (unfold ◌+◌ in D (zero + n)) → D n\nno-path n e = rw e (mk n)\n\n\
         call : (k : ℕ) → c (suc k) ≡ k\nunfolding c\ncall k = refl\n\n\
         ends : (n : ℕ) → (i : 𝕀) → D (p n i) → D n\nends n i d = d\n\n\
         a-type : T\na-type = λ d. zero\n\n\
         signature : ℕ → ℕ\nsignature n = lem n (mk n)\n",
    );
    let decl = |name: &str| c.decls.iter().find(|d| d.name == name).expect("reported");
    let holds = "`w` holds an `unfold … in`, which computes only where `◌+◌` is unfolded";
    for (name, shows, line) in [
        ("held", "expected type `w ≡ n`", Some("◌+◌")),
        ("field", "`D w.1` has `w.1` there", Some("◌+◌")),
        ("taken", "`D b` has `b` there", Some("◌+◌")),
        ("tactic", holds, Some("◌+◌")),
        ("apart", holds, None),
        ("a-type", "◌+◌`, which does not unfold here", Some("◌+◌")),
        ("call", "`c.@unfold-1` is the constant", Some("c ◌+◌")),
        ("ends", "`p.@unfold-1` is the constant", Some("◌+◌")),
        ("signature", "`lem.@unfold-1` is the constant", Some("◌+◌")),
    ] {
        let said = decl(name).errors[0].words();
        assert!(said.contains(shows), "{said}");
        assert_eq!(said.contains("@unfold-"), shows.contains('@'), "{said}");
        let help = decl(name).unfolding_help.as_ref();
        let tried = help.and_then(|help| help.line.as_ref()?.strip_prefix("unfolding "));
        assert_eq!(tried, line, "{name}");
    }
    let said = decl("no-path").errors[0].words();
    assert_eq!(said.matches("is the constant that").count(), 1, "{said}");
}

/// Checks `three`, which writes one `unfold … in` three times, under `max_steps` if given, and returns its status and steps.
fn three(max_steps: Option<u64>) -> (Status, DeclSteps) {
    // (the `let`s make its elaboration dearer than all above it)
    let (form, lets) = (
        "(unfold double in refl)",
        "let x : ℕ = suc zero in ".repeat(100),
    );
    let text = format!(
        "{PRE}keep : {{a b : ℕ}} → a ≡ b → a ≡ b → a ≡ b → ℕ\nkeep p q r = zero\n\nthree : ℕ\nthree = {lets}keep {{a = double (double (double (double (suc zero))))}} {{b = double (double (double (suc (suc zero))))}} {form} {form} {form}\n"
    );
    let c = antt_terms::with_large_stack(move |stack| {
        let limits = antt_terms::store::Limits::on(stack);
        let limits = max_steps.map_or(limits, |n| limits.with_max_steps(n));
        check_file_with(&text, CheckOptions::under(limits))
    });
    let d = c.decls.iter().find(|d| d.name == "three");
    let d = d.expect("reported");
    (d.status, d.steps)
}

/// The kernel checks each entry of a form in a task of its own, and the step limit is held against each task. So with three like forms
/// the largest kernel task is under a third of the kernel tasks' sum, and the declaration is admitted at a limit equal to its largest
/// task and refused at one step less.
#[test]
fn the_check_of_each_entry_is_reported_as_a_task_of_its_own() {
    let (status, steps) = three(None);
    assert_eq!(status, Status::Admitted);
    let largest = steps.largest_task;
    assert!(3 * largest.kernel < steps.kernel, "{steps:?}");
    let most = largest.elaboration.max(largest.kernel);
    assert_eq!(
        (three(Some(most)).0, three(Some(most - 1)).0),
        (Status::Admitted, Status::Rejected),
        "{steps:?}"
    );
}

/// What the check of an entry took is kept as soon as it ends. So it is reported where a limit ends the elaboration later.
#[test]
fn the_checks_of_the_entries_are_reported_where_a_limit_ends_the_elaboration() {
    let largest = three(None).1.largest_task;
    assert!(largest.kernel < largest.elaboration, "{largest:?}");
    let (status, steps) = three(Some(largest.elaboration - 1));
    assert_eq!(status, Status::Rejected);
    assert!(steps.kernel > 0, "{steps:?}");
}

/// A check that refuses its entry was work too: what it took is in the declaration's report.
#[test]
fn the_check_that_refuses_an_entry_is_reported_too() {
    let text = format!(
        "{PRE}{}bad : ℕ → ℕ\nbad zero = zero\nbad (suc a) = unfold ◌+◌ in ({} a)\n",
        super::KERNEL_ONLY_PRE,
        super::KERNEL_ONLY_ID
    );
    let c = antt_terms::with_large_stack(move |stack| {
        let _lies = super::TheDoorLies::here();
        check_file(&text, stack)
    });
    let bad = c.decls.iter().find(|d| d.name == "bad").expect("reported");
    assert_eq!(bad.status, Status::Rejected);
    assert!(bad.steps.kernel > 0, "{:?} {:?}", bad.steps, bad.errors);
}

/// The parser, the formatter and the reserved word.
#[test]
fn the_form_is_parsed_and_formatted() {
    let src = "x : ℕ\nx = unfold   ◌+◌  double   in  zero\n";
    let formatted = crate::fmt::format(src, antt_terms::StackBudget::UNLIMITED).expect("formats");
    assert_eq!(formatted, "x : ℕ\nx = unfold ◌+◌ double in zero\n");
    let stopped = format!("{:?}", run("x : ℕ\nx = unfold in zero\n").stopped);
    assert!(
        stopped.contains("the names of the definitions to unfold"),
        "{stopped}"
    );
}

/// The report of a declaration lists the constants that stand for its forms, each with its type and body. The session itself prints those lines,
/// outside any elaboration. They write an item of a module below a qualifier's module as a goal does, `Q.Nat.Two`,
/// and over the group's record they are the same lines. No record holds them: a check that prints none writes the same records.
#[test]
fn the_reports_lines_are_written_as_a_goal_is_and_are_the_same_from_the_record() {
    let dir = std::env::temp_dir().join(format!("antt-unfold-in-lines-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let run = |dir: std::path::PathBuf, for_a_report| {
        antt_terms::with_large_stack(move |stack| {
            let files = [
                ("lib.Algebra", "pub mod Nat\n"),
                (
                    "lib.Algebra.Nat",
                    "pub data Two : Type 0 where\n  ff tt : Two\n",
                ),
            ];
            let files = files.map(|(name, text)| (name.to_string(), text.to_string()));
            let mut resolve = crate::session::MemoryModules(files.into_iter().collect());
            let text = "use lib.Algebra as Q\n\nsame : Q.Nat.Two → Q.Nat.Two\nsame b = b\n\n\
                        t : Q.Nat.Two → Q.Nat.Two\nt b = unfold same in (same b)\n";
            let options = CheckOptions {
                cache: Some(crate::session::Cache { dir, threads: 0 }),
                for_a_report,
                ..CheckOptions::on(stack)
            };
            let c = crate::session::check_with(text, "lib.App", &mut resolve, options);
            assert_eq!(refused(&c), []);
            let t = c.decls.iter().find(|d| d.name == "t").expect("reported");
            let lines: Vec<(String, String)> = (t.auxiliary.iter())
                .map(|a| (a.ty.to_string(), a.body.to_string()))
                .collect();
            (t.reused, lines)
        })
    };
    let records = |dir| {
        let cache = crate::session::Cache { dir, threads: 0 };
        std::fs::read(cache.records_path_of("lib.App")).expect("written")
    };
    let (_, cold) = run(dir.join("report"), true);
    run(dir.join("check"), false);
    assert!(records(dir.join("report")) == records(dir.join("check")));
    let (reused, warm) = run(dir.join("check"), true);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(reused);
    assert_eq!(cold, warm);
    assert!(!cold.is_empty());
    for (ty, body) in &cold {
        assert!(ty.contains("Q.Nat.Two"), "{cold:?}");
        assert!(
            !ty.contains("lib.Algebra") && !body.contains("lib.Algebra"),
            "{cold:?}"
        );
    }
}

/// Those lines name no binder of an `elim`'s case like a constructor that the header brings, also where the declaration binds that spelling somewhere
/// else: a pattern looks at no such binder. The lines are printed while the group is in hand. Guards against such a line as
/// `mk nay b ↦ b`, in which `nay` is read as the constructor. The control binds nothing. So too for the word `Prim`, which is always the
/// first segment of a qualifier as well, where a line brings a constructor under it (guards against `mk Prim b ↦ b`).
#[test]
fn the_reports_lines_name_no_cases_binder_like_a_constructor_that_the_declaration_binds_anew() {
    for (word, leaf) in [("nay", "nay, "), ("Prim", "nay as Prim, ")] {
        for first in [
            "yea".to_string(),
            format!("let {word} : Tw = yea in {word}"),
        ] {
            let (_, types) = lines_of_a_case(word, leaf, &first, None);
            // (the form has several constants: one of them is closed over the context, and so holds the `elim`)
            let primed = format!("(w : W) → Q (elim w as (λ x. Tw) [ mk {word}' b ↦ b ]) → Tw");
            assert!(types.contains(&primed), "{first}: {types:?}");
            let bare = format!("mk {word} b");
            assert!(
                !types.iter().any(|ty| ty.contains(&bare)),
                "{first}: {types:?}"
            );
        }
    }
}

/// Whether `t`'s report came from a record, and the types in its lines, one of which holds `t`'s `elim`. The first field of `mk` is named `word`.
/// `leaf` goes into the header beside what the text names: it is empty, or a leaf that ends in ", ". `first` is a term of `t`'s body.
fn lines_of_a_case(
    word: &str,
    leaf: &str,
    first: &str,
    cache: Option<std::path::PathBuf>,
) -> (bool, Vec<String>) {
    let low = format!(
        "pub data Tw : Type 0 where\n  nay yea : Tw\n\npub data W : Type 0 where\n  mk : ({word} : Tw) → Tw → W\n\n\
         pub data Q : Tw → Type 0 where\n  q : (t : Tw) → Q t\n"
    );
    let text = format!(
        "from lib.Low use Tw, {leaf}yea, W, mk, Q\n\nsame : Tw → Tw\nsame b = b\n\nlater : Tw → Tw → Tw\nlater a b = b\n\n\
         t : (w : W) → Q (elim w [ mk _ b ↦ b ]) → Tw\nt w x = later ({first}) (unfold same in (same yea))\n"
    );
    antt_terms::with_large_stack(move |stack| {
        let mut resolve =
            crate::session::MemoryModules([("lib.Low".to_string(), low)].into_iter().collect());
        let options = CheckOptions {
            cache: cache.map(|dir| crate::session::Cache { dir, threads: 0 }),
            for_a_report: true,
            ..CheckOptions::on(stack)
        };
        let c = crate::session::check_with(&text, "lib.App", &mut resolve, options);
        assert_eq!(refused(&c), []);
        let t = c.decls.iter().find(|d| d.name == "t").expect("reported");
        (
            t.reused,
            t.auxiliary.iter().map(|a| a.ty.to_string()).collect(),
        )
    })
}

/// A line of the report depends on whether a `use` line brings an item under `Prim`. Under a header that brings none the binder keeps the name `Prim`. Once a line
/// brings a constructor under the word, the record is still taken, and the lines are those of a check with no cache.
#[test]
fn the_reports_lines_are_made_anew_once_the_header_brings_a_constructor_under_the_word_prim() {
    let dir = std::env::temp_dir().join(format!("antt-unfold-in-prim-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let lines = |leaf: &str, cache: bool| {
        let first = "let Prim : Tw = yea in Prim";
        lines_of_a_case("Prim", leaf, first, cache.then(|| dir.clone()))
    };
    let holds = |types: &[String], binder: &str| {
        types.contains(&format!(
            "(w : W) → Q (elim w as (λ x. Tw) [ mk {binder} b ↦ b ]) → Tw"
        ))
    };
    let (cold, warm, edited) = (
        lines("", true),
        lines("", true),
        lines("nay as Prim, ", true),
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(holds(&cold.1, "Prim"), "{cold:?}");
    assert_eq!(warm, (true, cold.1));
    assert!(holds(&edited.1, "Prim'"), "{edited:?}");
    assert_eq!(edited, (true, lines("nay as Prim, ", false).1));
}

/// The form is made a constant as soon as it is read, closed over what it depends on, so its type and those entries' types go to the kernel. A type whose parts are shared
/// in memory keeps its sharing there, by `let`s, once it is too large to write as a tree. As trees, thirty doublings would not
/// fit in a task's steps.
#[test]
fn a_form_at_a_type_whose_parts_are_shared_writes_no_tree() {
    let lets: String = (1..=30)
        .map(|i| {
            let half = match i {
                1 => "a".to_string(),
                _ => format!("z{}", i - 1),
            };
            format!("let z{i} : Pr = sep {half} {half} in ")
        })
        .collect();
    let goal = format!("{lets}sep z30 z30");
    let c = run(&format!(
        "mod _ (Pr : Type 0) (ent : Pr → Pr → Type 0) (sep : Pr → Pr → Pr) (a b c : Pr) (kk : (P : Pr) → ent P c) where

  hide : Pr → Pr
  hide x = sep b x

  at-the-goal : ent ({goal}) c
  at-the-goal = unfold hide in kk _

  in-a-let : ent a c
  in-a-let = let g : Pr = {goal} in let h : ent g c = unfold hide in kk _ in kk a

  -- the type of an entry that the form depends on
  over-a-hypothesis : ent ({goal}) c → ent ({goal}) c
  over-a-hypothesis h = unfold hide in h

  pick : {{P : Pr}} → ent P c → ent P c → ent a c
  pick _ _ = kk a

  -- the form's type holds a blank that the argument before it has solved, and the kernel takes no metavariable
  at-a-solved-blank : ent ({goal}) c → ent a c
  at-a-solved-blank h = pick h (unfold hide in h)
"
    ));
    for n in [
        "at-the-goal",
        "in-a-let",
        "over-a-hypothesis",
        "at-a-solved-blank",
    ] {
        let d = (c.decls.iter().find(|d| d.name == n)).expect("a report");
        assert_eq!(d.status, Status::Admitted, "{n}: {:?}", d.errors);
        let (e, k) = (d.steps.elaboration, d.steps.kernel);
        assert!(e < 60_000 && k < 20_000, "{n}: {e} and {k} steps");
    }
}

/// What follows `in` is one node: it stands in the constant's own type, and nothing holds it. The forms are numbered as they come.
#[test]
fn a_body_of_one_node_has_no_holder() {
    let c = run("both : {n : ℕ} → D n → D n → D n
both x _ = x

two : (n : ℕ) → D (zero + n) → D n
two n d = both (unfold ◌+◌ in d) (unfold ◌+◌ in mk (zero + n))

Shut : Type 0
Shut = ℕ

abbrev into : ℕ → Shut
into k = unfold Shut in k

back : Shut → ℕ
unfolding Shut
back x = x

computes : (k : ℕ) → back (into k) ≡ k
unfolding back
computes k = refl
");
    assert_eq!(refused(&c), []);
    let has = |n: &str| c.globals.lookup(&super::own(n)).is_some();
    assert!(has("two.@unfold-1") && !has("two.@unfold-1.@unfolding"));
    assert!(has("two.@unfold-2") && has("two.@unfold-2.@unfolding"));
}

/// A `let`'s variable brings its value, so it has a holder, and a value that stays open is told as it is in any other body.
#[test]
fn a_lets_variable_has_a_holder() {
    only(
        "cast : (n : ℕ) → D (zero + n) → D n
cast n d = let y : D (zero + n) = _ in let r : D n = unfold ◌+◌ in y in r
",
        "cast",
        "decides no blank outside it); ?0",
    );
}

/// A chain of solutions that the form's type names once is read through its value, in steps by its length: no `let` would shorten it.
#[test]
fn a_chain_of_solutions_is_not_written_out_twice() {
    let list = (0..1500).fold("nil".to_string(), |t, _| format!("(cons zero {t})"));
    let c = run(&format!(
        "data Vec : ℕ → Type 0 where
  nil : Vec zero
  cons : {{n : ℕ}} → ℕ → Vec n → Vec (suc n)

Fine : ℕ → Type 0
Fine _ = ℕ

len : {{n : ℕ}} → Vec n → Fine n → ℕ
len _ _ = zero

w : ℕ
w = len {list} (unfold Fine in zero)
"
    ));
    assert_eq!(refused(&c), []);
    let w = (c.decls.iter().find(|d| d.name == "w")).expect("a report");
    assert!(w.steps.elaboration < 1_500_000, "{:?}", w.steps);
}

/// The form's type names one solved blank at two hundred places. It is bound by a `let` there, also under an `unfolding` line and under a dimension.
/// Written out, each of these took over 770,000 steps in the elaborator and 1,290,000 in the kernel.
#[test]
fn a_forms_long_type_binds_a_solution_once() {
    let long = (0..100).fold("a".to_string(), |t, _| format!("(a + {t})"));
    let many = (0..100).fold("(mk n)".to_string(), |t, _| {
        format!("(both {{n = n}} (mk n) {t})")
    });
    let c = run(&format!(
        "both : {{n : ℕ}} → D n → D n → D n
both x _ = x

Fine : {{n : ℕ}} → D n → Type 0
Fine _ = ℕ

many : {{n : ℕ}} → D n → Fine {many} → ℕ
many _ _ = zero

held : (a : ℕ) → D {long} → ℕ
held a h = many h (unfold Fine in suc zero)

header : (a : ℕ) → D {long} → ℕ
unfolding double both
header a h = many h (unfold Fine in suc zero)

open_till_later : (a : ℕ) → D {long} → ℕ
open_till_later a h =
    let x : ℕ = _ in let r : ℕ = many h (unfold Fine in zero) in let e : x ≡ zero = refl in r

path : (a : ℕ) → D {long} → (i : 𝕀) → ℕ [ ]
path a h = λ i. many h (unfold Fine in zero)
"
    ));
    assert_eq!(refused(&c), []);
    for n in ["held", "header", "open_till_later", "path"] {
        let d = (c.decls.iter().find(|d| d.name == n)).expect("a report");
        let (e, k) = (d.steps.elaboration, d.steps.kernel);
        assert!(e < 200_000 && k < 400_000, "{n}: {e} and {k} steps");
    }
}
