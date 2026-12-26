// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The interface's tests, on the model: 2.9's table on small values; section 6's worked example, in
//! both orders; stops; the state's operations; target places and the block; the initial state.
//! That a token cannot be forged is held by the doc tests of the crate's first page.

use super::prelude::Prelude;
use super::{M, MetaId, Span, Val, VarId};
use crate::judge::{self, AllStay, Elements, Head, TypeOrValue};
use crate::sem::{
    Ask, Asked, Bound, Client, ClosedBy, ElimHead, FaceKind, Hint, Open, Premise, Rule, SegEntry,
    Segment, Sem, SortOf, TypeHead, Typed, ValueHead,
};
use crate::state::{
    CaseInHand, Entry, Equation, FieldNow, Label, NodeId, Role, State, TargetPlace, TargetStep,
    Variable,
};
use crate::stop::{Asking, finish};
use crate::text::{Body, Clause, ClauseId, Form, Function, FunctionId, Pat, PatVar, Plicity};
use crate::why::{Ended, Why};

const BY: Asked = Asked {
    rule: Rule::Binder,
    premise: Premise::OtherSide,
};

fn ok<R>(answer: Result<R, crate::stop::Stop>) -> R {
    answer.unwrap_or_else(|_| panic!("a judgment stopped"))
}

fn fresh(ty: Val, p: &mut Prelude) -> Bound<M> {
    Bound::fresh(&mut p.m, ty, Hint::Nothing)
}

fn segment(bounds: &[Bound<M>]) -> Segment<M> {
    Segment {
        entries: bounds.iter().map(|b| SegEntry::Variable(*b)).collect(),
    }
}

/// The head form of a value at its type; none at a type with one element, where it cannot be asked.
fn head(value: Val, ty: Val, p: &mut Prelude) -> Ask<Option<Head<M>>> {
    match judge::elements(&mut p.m, ty)? {
        Ok(_) => Ok(None),
        Err(more) => judge::value_head(&mut p.m, value, &more).map(Some),
    }
}

fn is_variable(value: Val, ty: Val, p: &mut Prelude) -> Option<VarId> {
    match ok(head(value, ty, p)) {
        Some(Head::Variable(x)) => Some(x),
        _ => None,
    }
}

// ---- 2.9: which answers are kept

#[test]
fn a_types_head_form_is_kept_and_none_blocked_on_gamma_is_not() {
    let mut p = Prelude::new();
    let family = p.m.arrow(p.nat, p.type0);
    let (f, f_value) = p.m.outer("F", family);
    let (_, a) = p.m.outer("a", p.nat);
    let stuck = ok(p.m.apply(f_value, a));
    assert!(matches!(
        ok(crate::judge::type_head_or_none(&mut p.m, stuck).map(|h| h.0)),
        TypeHead::Stuck
    ));
    // at F := λ _. ℕ the same type has a head form: a "none, blocked on Γ" is not kept by σ
    let (x, _) = p.m.generic("_", p.nat);
    let constant = p.m.lam_value(x, p.nat);
    let at_sigma = ok(p.m.instance(stuck, &[(f, constant)]));
    assert!(matches!(
        ok(crate::judge::type_head_or_none(&mut p.m, at_sigma).map(|h| h.0)),
        TypeHead::Data { .. }
    ));
    // a head form is kept
    let vec = p.vec_ty(stuck, a);
    let vec_at_sigma = ok(p.m.instance(vec, &[(f, constant)]));
    for ty in [vec, vec_at_sigma] {
        let TypeHead::Data {
            sort, ps, indices, ..
        } = ok(crate::judge::type_head_or_none(&mut p.m, ty).map(|h| h.0))
        else {
            panic!("Vec is a data type")
        };
        assert!(sort == p.vec && ps.len() == 1 && indices.len() == 1);
    }
}

#[test]
fn a_value_is_a_variable_up_to_eta_and_a_variable_of_gamma_is_other() {
    let mut p = Prelude::new();
    let n = fresh(p.nat, &mut p);
    assert_eq!(is_variable(n.value, p.nat, &mut p), Some(n.var));
    let suc_n = p.suc_value(n.value);
    let suc = p.suc;
    assert!(matches!(
        ok(head(suc_n, p.nat, &mut p)),
        Some(Head::Con { con, fields }) if con == suc && fields.len() == 1
    ));
    let (_, a) = p.m.outer("a", p.nat);
    assert!(matches!(ok(head(a, p.nat, &mut p)), Some(Head::Other)));

    // `λ x. ((w x).0 , (w x).1)` IS w at `ℕ → ℕ × ℕ`, and no η-reduction of the spelling finds it (19.2)
    let pair = p.pair_ty(p.nat, p.nat);
    let fun = p.m.arrow(p.nat, pair);
    let w = fresh(fun, &mut p);
    let (x, x_value) = p.m.generic("x", p.nat);
    let wx = ok(p.m.apply(w.value, x_value));
    let (f0, f1) = (p.m.field(p.pair, 0), p.m.field(p.pair, 1));
    let parts = vec![ok(p.m.project(wx, f0)), ok(p.m.project(wx, f1))];
    let tuple = p.m.tuple_value(parts);
    let expanded = p.m.lam_value(x, tuple);
    assert_eq!(is_variable(expanded, fun, &mut p), Some(w.var));

    // a component
    let q = fresh(pair, &mut p);
    let q0 = ok(p.m.project(q.value, f0));
    assert!(matches!(
        ok(head(q0, p.nat, &mut p)),
        Some(Head::Component { of, path }) if of == q.var && path == vec![f0]
    ));
}

/// 2.3's last line, held by the interface: at a type with one element the value's head form is not asked,
/// whichever of the type's spellings is in hand: a live variable of Δ, a variable of Γ applied, the η-long form.
#[test]
fn at_a_type_with_one_element_no_head_form_is_asked() {
    let mut p = Prelude::new();
    let into_unit = p.m.arrow(p.nat, p.top);
    let g = Bound::fresh(&mut p.m, into_unit, Hint::Nothing);
    let to_that = p.m.arrow(p.nat, into_unit);
    let (_, h) = p.m.outer("h", to_that);
    let (_, n) = p.m.outer("n", p.nat);
    let hn = ok(p.m.apply(h, n));
    let (x, _) = p.m.generic("_", p.nat);
    let unit = p.m.tuple_value(Vec::new());
    let long = p.m.lam_value(x, unit);
    // the only way to a value's head form is a token that this type does not give
    assert!(ok(judge::elements(&mut p.m, into_unit)).is_ok());
    for value in [g.value, hn, long] {
        assert!(ok(head(value, into_unit, &mut p)).is_none());
    }
    // and at a data type or a universe the token comes with the head form, One element unasked
    let universe = p.m.universe_value(0);
    for ty in [p.nat, universe] {
        let (_, elements) = ok(judge::type_head_or_none(&mut p.m, ty));
        assert!(matches!(elements, Elements::MoreThanOne(_)));
    }
}

#[test]
fn other_and_a_failed_conversion_are_turned_by_an_instance() {
    // section 2's worked example, with g for h: `g n` is *other* at the base and `var n` at g := id
    let mut p = Prelude::new();
    let endo = p.m.arrow(p.nat, p.nat);
    let (g, g_value) = p.m.outer("g", endo);
    let n = fresh(p.nat, &mut p);
    let gn = ok(p.m.apply(g_value, n.value));
    assert!(matches!(ok(head(gn, p.nat, &mut p)), Some(Head::Other)));
    assert!(ok(judge::converts(&mut p.m, gn, n.value, p.nat)).is_err());
    let (x, x_value) = p.m.generic("x", p.nat);
    let id = p.m.lam_value(x, x_value);
    let at_sigma = ok(p.m.instance(gn, &[(g, id)]));
    assert_eq!(is_variable(at_sigma, p.nat, &mut p), Some(n.var));
    assert!(ok(judge::converts(&mut p.m, at_sigma, n.value, p.nat)).is_ok());
    // a conversion that holds is kept
    let gn_again = ok(p.m.apply(g_value, n.value));
    assert!(ok(judge::converts(&mut p.m, gn, gn_again, p.nat)).is_ok());
}

#[test]
fn one_element() {
    // 2.6's runs: yes at a record with no field, `ℕ → ⊤`, `⊤ × ⊤`; no at a data type with one constructor
    let mut p = Prelude::new();
    let into_top = p.m.arrow(p.nat, p.top);
    let tops = p.pair_ty(p.top, p.top);
    for ty in [p.top, into_top, tops] {
        assert!(ok(judge::elements(&mut p.m, ty)).is_ok());
    }
    let u1 = p.m.declare_data("U1", 0, vec![], vec![]);
    p.m.declare_con(u1, "u1", vec![], vec![]);
    let u1 = p.m.data_value(u1, vec![], vec![]);
    let half = p.pair_ty(p.top, p.nat);
    for ty in [u1, p.nat, p.bottom, half] {
        assert!(ok(judge::elements(&mut p.m, ty)).is_err());
    }
    // "one element: no" is turned by an instance
    let (a, a_value) = p.m.outer("A", p.type0);
    assert!(ok(judge::elements(&mut p.m, a_value)).is_err());
    let at_sigma = ok(p.m.instance(a_value, &[(a, p.top)]));
    assert!(ok(judge::elements(&mut p.m, at_sigma)).is_ok());
}

#[test]
fn sorts_and_levels() {
    let mut p = Prelude::new();
    assert!(matches!(ok(p.m.sort(p.nat)), SortOf::Kan(0)));
    assert!(matches!(ok(p.m.sort(p.type0)), SortOf::Kan(1)));
    let pre = p.m.pretype();
    let into_pre = p.m.arrow(p.nat, pre);
    assert!(ok(p.m.sort(pre)).is_pretype() && ok(p.m.sort(into_pre)).is_pretype());
    // a type that is stuck on a variable is a Kan type (15.1)
    let (_, a) = p.m.outer("A", p.type0);
    assert!(matches!(ok(p.m.sort(a)), SortOf::Kan(0)));
    assert!(ok(p.m.lv_absorbs(1, 0)) && !ok(p.m.lv_absorbs(0, 1)) && p.m.lv_join(0, 1) == 1);
}

// ---- section 6: the worked example

/// `f : ℕ → ⊤`, `g : ⊤ → ℕ`, made by `bind` in Γ or in Δ; then `g (f n)`.
fn g_of_f_of_n(p: &mut Prelude, f: Val, g: Val, n: Val) -> Val {
    let fn_ = ok(p.m.apply(f, n));
    ok(p.m.apply(g, fn_))
}

#[test]
fn lives_before_though_the_read_back_names_n() {
    // Γ = f , g ; Δ = n , q₂ : Id ℕ (g (f n)) n
    let mut p = Prelude::new();
    let (to_top, from_top) = (p.m.arrow(p.nat, p.top), p.m.arrow(p.top, p.nat));
    let (_, f) = p.m.outer("f", to_top);
    let (_, g) = p.m.outer("g", from_top);
    let n = fresh(p.nat, &mut p);
    let t = g_of_f_of_n(&mut p, f, g, n.value);
    let id = p.m.id_type(0, p.nat, t, n.value);
    let q2 = fresh(id, &mut p);
    let from = AllStay::of_all(n.var, segment(&[n, q2]));
    let yes = ok(judge::lives_before(
        &mut p.m,
        Typed {
            value: t,
            ty: p.nat,
        },
        n.var,
        BY,
        &from,
    ));
    let Ok(yes) = yes else {
        panic!("g (f n) lives before n: f n and f n' convert at ⊤")
    };
    assert!(yes.before() == n.var);
    // the witness names nothing that the copy takes (17.1, W1), and W2 was asked in `witness`
    let Ok(witnessed) = ok(judge::witness(&mut p.m, yes, Client::Solution)) else {
        panic!("W2 holds")
    };
    assert_eq!(p.m.show(witnessed.witness()), "(g ⟨⟩)");
    // `refl : Id ℕ n n` mentions nothing, and its type does (6.4): the type is asked all the same
    let refl = p.m.refl_at(p.nat, n.value);
    let refl_ty = p.m.id_type(0, p.nat, n.value, n.value);
    let no = ok(judge::lives_before(
        &mut p.m,
        Typed {
            value: refl,
            ty: refl_ty,
        },
        n.var,
        BY,
        &from,
    ));
    let Err(no) = no else {
        panic!("Id ℕ n n does not live before n")
    };
    assert!(no.into_parts().asked_of == TypeOrValue::Type);
}

#[test]
fn a_crossing_in_the_other_order() {
    // Δ = n , f , g , q₂: the copy is g' (f' n'), and the answer is no
    let mut p = Prelude::new();
    let (to_top, from_top) = (p.m.arrow(p.nat, p.top), p.m.arrow(p.top, p.nat));
    let n = fresh(p.nat, &mut p);
    let f = fresh(to_top, &mut p);
    let g = fresh(from_top, &mut p);
    let t = g_of_f_of_n(&mut p, f.value, g.value, n.value);
    let id = p.m.id_type(0, p.nat, t, n.value);
    let q2 = fresh(id, &mut p);
    let from = AllStay::of_all(n.var, segment(&[n, f, g, q2]));
    let t = Typed {
        value: t,
        ty: p.nat,
    };
    let Err(no) = ok(judge::lives_before(&mut p.m, t, n.var, BY, &from)) else {
        panic!("a crossing")
    };
    let parts = no.into_parts();
    assert!(parts.asked_of == TypeOrValue::Value && parts.w == n.var && parts.by == BY);
    assert!(
        parts.last.is_none(),
        "nothing is sought for a refusal's sake in the first run (18.2)"
    );
    assert!(parts.copies.entries.len() == 4);
    let (a, b, at) = parts.differs.into_parts();
    assert_eq!(
        (p.m.show(a), p.m.show(b)),
        ("(x (x x))".to_owned(), "(x' (x' x'))".to_owned())
    );
    assert!(at.is_some());
    // the second run seeks: t lives before q₂ and not before g
    p.m.second_run = true;
    let Err(no) = ok(judge::lives_before(&mut p.m, t, n.var, BY, &from)) else {
        panic!("a crossing")
    };
    assert!(no.into_parts().last == Some(g.var));
}

// ---- 19.7: stops are sticky

#[test]
fn after_the_first_stop_every_question_stops_and_finish_tells_the_first() {
    let mut p = Prelude::new();
    let hole = p.m.meta(MetaId(7));
    assert!(
        crate::judge::type_head_or_none(&mut p.m, hole)
            .map(|h| h.0)
            .is_err()
    );
    p.m.fuel = 0; // a limit would be met now, but the match has stopped already
    let Err(stop) = crate::judge::type_head_or_none(&mut p.m, p.nat).map(|h| h.0) else {
        panic!("a stop is sticky")
    };
    let asking = Asking::of(Asked::new(Rule::Split, Premise::TypeHead), Vec::new());
    let failed = finish(&mut p.m, stop, asking, Label::empty(Form::Clauses), Span(0));
    let (why, ..) = failed.into_parts();
    assert!(
        matches!(why, Why::WaitsOn { meta: MetaId(7), asked, .. } if asked.rule == Rule::Split)
    );
}

#[test]
fn a_limit_is_a_stop() {
    let mut p = Prelude::new();
    p.m.fuel = 0;
    let Err(stop) = p.m.sort(p.nat) else {
        panic!("no step is left")
    };
    let asking = Asking::of(Asked::new(Rule::Root, Premise::GoalSort), Vec::new());
    let failed = finish(&mut p.m, stop, asking, Label::empty(Form::Clauses), Span(0));
    assert!(matches!(failed.into_parts().0, Why::Limit { .. }));
}

/// 14.4 (a)'s `coe` goes into the last field of each cell. Carried twice there, a list of n cells takes 2ⁿ steps.
#[test]
fn a_coe_along_a_long_list_stays_within_the_steps() {
    let mut p = Prelude::new();
    let nat = p.nat;
    let (s, s_value) = p.m.generic("s", nat);
    let list = p.m.declare_data("L", 0, vec![s], vec![]);
    let nil = p.m.declare_con(list, "nil", vec![], vec![]);
    let at_s = p.m.data_value(list, vec![s_value], vec![]);
    let (x, _) = p.m.generic("x", nat);
    let (l, _) = p.m.generic("l", at_s);
    let cons =
        p.m.declare_con(list, "cons", vec![(x, false), (l, false)], vec![]);

    let interval = p.m.interval();
    let (_, i) = p.m.outer("i", interval);
    let (_, j) = p.m.outer("j", interval);
    let (k, _) = p.m.generic("k", interval);
    let zero = p.zero_value();
    let line = p.m.data_value(list, vec![zero], vec![]);
    let mut cells = p.m.con_value(nil, vec![]);
    for _ in 0..40 {
        cells = p.m.con_value(cons, vec![zero, cells]);
    }
    let carried = ok(p.m.coe_value(i, j, k, line, cells));
    assert!(ok(p.m.same(carried, cells)));
}

// ---- section 3: the state's operations

fn variable(p: &mut Prelude, bound: Bound<M>, role: Role<M>) -> Entry<M> {
    let sort = ok(p.m.sort(bound.ty));
    Entry::Variable(Variable {
        bound,
        sort,
        role,
        place: None,
    })
}

fn types_of(p: &Prelude, st: &State<M>) -> Vec<String> {
    st.delta
        .iter()
        .filter_map(Entry::as_variable)
        .map(|v| p.m.show(v.bound.ty))
        .collect()
}

#[test]
fn a_solution_takes_w_and_q_out_and_puts_what_it_bound_again_last() {
    // the end of section 3's worked example, shortened:
    // m , n° , h , q : Id ℕ (suc m) n° , w° : Vec B n° ⊢ Vec B n°, and then n° ≔ suc m.
    // (h stands after n° only to be left out, as a block's field is: 6.3.)
    let mut p = Prelude::new();
    let (_, b) = p.m.outer("B", p.type0);
    let m = fresh(p.nat, &mut p);
    let n = fresh(p.nat, &mut p);
    let h = fresh(p.nat, &mut p);
    let suc_m = p.suc_value(m.value);
    let id = p.m.id_type(0, p.nat, suc_m, n.value);
    let q = fresh(id, &mut p);
    let vec_n = p.vec_ty(b, n.value);
    let w = fresh(vec_n, &mut p);
    let equation = Equation {
        ty: p.nat,
        target: Typed {
            value: suc_m,
            ty: p.nat,
        },
        scrutinee: Typed {
            value: n.value,
            ty: p.nat,
        },
        place: Some(TargetPlace::index(0)),
        level: 0,
        later_fields: Vec::new(),
        index: 0,
        put_by: NodeId(0),
    };
    let mut st = State::empty(Form::Clauses, vec_n);
    st.delta = vec![
        variable(&mut p, m, Role::Argument),
        variable(&mut p, n, Role::Copy { node: NodeId(0) }),
        variable(&mut p, h, Role::Argument),
        variable(&mut p, q, Role::Equation(Box::new(equation))),
        variable(&mut p, w, Role::Argument),
    ];
    assert!(st.equation_in_hand().is_some_and(|e| e.q.var == q.var));
    let at_n = st.position(n.var).unwrap();
    let xi = st.movable_after(at_n, &[h.var, q.var]);
    assert!(xi == vec![w.var]);
    let refl = p.m.refl_at(p.nat, suc_m);
    let puts = vec![(n.var, suc_m), (q.var, refl)];
    let again = ok(st.bind_again(&mut p.m, puts, &[n.var, q.var], &xi, BY));
    assert!(again.old.len() == 1 && again.old[0].key() == w.var && again.new[0].key() != w.var);
    assert_eq!(types_of(&p, &st), ["ℕ", "ℕ", "(Vec B (suc x))"]);
    assert_eq!(p.m.show(st.goal), "(Vec B (suc x))");
    assert!(st.position(n.var).is_none() && st.position(w.var).is_none());
    assert!(
        st.delta[1].key() == h.var,
        "what was left out keeps its place"
    );
    assert!(st.equation_in_hand().is_none());
    assert!(st.gone.entries.len() == 3, "n°, q, and w°'s old binder");
    assert!(matches!(ok(st.check(&mut p.m)), Ok(())));
}

#[test]
fn what_is_at_a_pretype_stays() {
    let mut p = Prelude::new();
    let pre = p.m.pretype();
    let x = fresh(p.nat, &mut p);
    let e = fresh(pre, &mut p);
    let y = fresh(p.nat, &mut p);
    let mut st = State::empty(Form::Clauses, p.nat);
    st.delta = vec![
        variable(&mut p, x, Role::Argument),
        variable(&mut p, e, Role::Argument),
        variable(&mut p, y, Role::Argument),
    ];
    assert!(st.movable_after(0, &[]) == vec![y.var]);
    let stays = st.variables_that_stay_after(0);
    assert!(stays.len() == 1 && stays[0].var == e.var);
    // 15.2's premise, of all that stays at once: the token's list is as long as what stays
    let from = st.segment(&[x.var, y.var]);
    let Ok(all) = ok(judge::what_stays(&mut p.m, &st, x.var, BY, &from)) else {
        panic!("the pretype names nothing")
    };
    assert!(all.before() == x.var && all.yeses().len() == 1);
}

// ---- 3.6, 3.7: target places and the block

#[test]
fn places_and_the_block() {
    // 3.7's run: c : (f g : ℕ) → D f (plus f g)
    let mut p = Prelude::new();
    let binary = {
        let endo = p.m.arrow(p.nat, p.nat);
        p.m.arrow(p.nat, endo)
    };
    let (_, plus) = p.m.outer("plus", binary);
    let (i1, _) = p.m.generic("i", p.nat);
    let (i2, _) = p.m.generic("j", p.nat);
    let d = p.m.declare_data("D", 0, vec![], vec![i1, i2]);
    let (f, f_value) = p.m.generic("f", p.nat);
    let (g, g_value) = p.m.generic("g", p.nat);
    let sum = {
        let plus_f = ok(p.m.apply(plus, f_value));
        ok(p.m.apply(plus_f, g_value))
    };
    p.m.declare_con(d, "c", vec![(f, false), (g, false)], vec![f_value, sum]);
    let declared = ok(p.m.declared(d, Span(0)));
    assert!(
        declared.indices == 2 && declared.rests_on.iter().all(Vec::is_empty) && !declared.mutual()
    );
    let c = &declared.cons[0];
    // (1) holds the field f: a bare place
    assert!(
        c.at_place(&TargetPlace::index(0))
            .bare()
            .is_some_and(|(k, path)| k == 0 && path.is_empty())
    );
    // (2) holds something else, which names both fields
    let second = c.at_place(&TargetPlace::index(1));
    assert!(second.bare().is_none() && second.names.iter().eq([0, 1]));
    // past what the declared target has, the place holds nothing, and names what the last point names
    let past = c.at_place(&TargetPlace::index(1).then(TargetStep::Con(p.suc, 0)));
    assert!(past.holds.is_none() && past.names.iter().eq([0, 1]));

    let (bf, bg) = (fresh(p.nat, &mut p), fresh(p.nat, &mut p));
    let mut st = State::empty(Form::Clauses, p.nat);
    st.delta = vec![
        variable(
            &mut p,
            bf,
            Role::Field {
                position: 0,
                path: Vec::new(),
            },
        ),
        variable(
            &mut p,
            bg,
            Role::Field {
                position: 1,
                path: Vec::new(),
            },
        ),
    ];
    st.case = Some(CaseInHand {
        node: NodeId(0),
        declared,
        con: 0,
        fields: vec![FieldNow::Unsolved(bf.var), FieldNow::Unsolved(bg.var)],
        cubes_before: Vec::new(),
        at: Span(0),
    });
    let side = Typed {
        value: bf.value,
        ty: p.nat,
    };
    let mut equation = Equation {
        ty: p.nat,
        target: side,
        scrutinee: side,
        place: Some(TargetPlace::index(1)),
        level: 0,
        later_fields: Vec::new(),
        index: 1,
        put_by: NodeId(0),
    };
    assert!(st.block(&equation, None) == vec![bf.var, bg.var]);
    // less the fields that are solved
    st.take_out(bf.var);
    assert!(st.block(&equation, None) == vec![bg.var]);
    // an equation with no place has an empty block
    equation.place = None;
    assert!(st.block(&equation, None).is_empty());
}

// ---- 3.8: the initial state

fn clause(id: u32, explicit: usize) -> Clause<M> {
    Clause {
        id: ClauseId(id),
        at: Span(id),
        explicit: (0..explicit)
            .map(|k| Pat::Variable {
                name: PatVar(k as u32),
                at: Span(100 + k as u32),
            })
            .collect(),
        named: Vec::new(),
        body: Body::Term,
        calls: Vec::new(),
    }
}

/// `(A : Type 0) {n : ℕ} → Vec A n → ℕ → ℕ`
fn a_declared_type(p: &mut Prelude) -> Val {
    let (a, a_value) = p.m.generic("A", p.type0);
    let (n, n_value) = p.m.generic("n", p.nat);
    let vec = p.vec_ty(a_value, n_value);
    let rest = p.m.arrow(p.nat, p.nat);
    let from_vec = p.m.arrow(vec, rest);
    let from_n = p.m.pi_value(n, from_vec);
    p.m.pi_value(a, from_n)
}

#[test]
fn the_initial_state_has_the_binders_that_the_clauses_fill() {
    let mut p = Prelude::new();
    let ty = a_declared_type(&mut p);
    let f = Function {
        id: FunctionId(0),
        at: Span(9),
        ty,
        binders: vec![Plicity::Explicit, Plicity::Implicit],
        explicit: 2,
        clauses: vec![clause(0, 2), clause(1, 2)],
    };
    let Ok(st) = State::initial(&mut p.m, Form::Clauses, &f) else {
        panic!("admitted")
    };
    // A, the implicit n that stands between, and the vector; the last ℕ stays in the goal
    assert_eq!(types_of(&p, &st), ["Type0", "ℕ", "(Vec A n)"]);
    assert_eq!(p.m.show(st.goal), "((_ : ℕ) → ℕ)");
    assert!(st.label.columns.len() == 3 && st.label.in_order() == st.label.columns);
    let implicit: Vec<bool> = st
        .label
        .columns
        .iter()
        .map(|s| st.label.row(*s).implicit)
        .collect();
    assert!(implicit == [false, true, false]);
    for (entry, slot) in st.delta.iter().zip(&st.label.columns) {
        assert!(
            st.label.row(*slot).own == Some(entry.key()),
            "at the start a slot holds its own variable"
        );
    }
    assert!(matches!(ok(st.check(&mut p.m)), Ok(())));
}

#[test]
fn clauses_of_two_lengths_or_too_long_are_refused() {
    let mut p = Prelude::new();
    let ty = a_declared_type(&mut p);
    for clauses in [vec![clause(0, 2), clause(1, 1)], vec![clause(0, 4)]] {
        let f = Function {
            id: FunctionId(0),
            at: Span(9),
            ty,
            binders: vec![Plicity::Explicit, Plicity::Implicit],
            explicit: clauses[0].explicit.len(),
            clauses,
        };
        let Err(Ended::Refused(failed)) = State::initial(&mut p.m, Form::Clauses, &f) else {
            panic!("refused")
        };
        assert!(matches!(failed.into_parts().0, Why::Arity { .. }));
    }
}

#[test]
fn the_pages_example() {
    let mut p = Prelude::new();
    // declare a family:  data E : ℕ → Type 0 ;  c : (m : ℕ) → E (suc m)
    let (i, _) = p.m.generic("i", p.nat);
    let e = p.m.declare_data("E", 0, vec![], vec![i]);
    let (m, m_value) = p.m.generic("m", p.nat);
    let suc_m = p.suc_value(m_value);
    let c = p.m.declare_con(e, "c", vec![(m, false)], vec![suc_m]);
    // make a state:  n : ℕ , x : E n ⊢ ℕ,  from  f : (n : ℕ) (x : E n) → ℕ  and one clause  f n x = …
    let (n, n_value) = p.m.generic("n", p.nat);
    let e_n = p.m.data_value(e, vec![], vec![n_value]);
    let (x, _) = p.m.generic("x", e_n);
    let from_x = p.m.pi_value(x, p.nat);
    let ty = p.m.pi_value(n, from_x);
    let f = Function {
        id: FunctionId(0),
        at: Span(0),
        ty,
        binders: Vec::new(),
        explicit: 2,
        clauses: vec![clause(0, 2)],
    };
    let Ok(st) = State::initial(&mut p.m, Form::Clauses, &f) else {
        panic!("refused")
    };
    // ask judgments:  x's type is E at an index that IS the live variable n
    let x = st.delta[1].as_variable().unwrap().bound;
    let TypeHead::Data { sort, indices, .. } =
        ok(crate::judge::type_head_or_none(&mut p.m, x.ty).map(|h| h.0))
    else {
        panic!("no data")
    };
    assert!(sort == e);
    assert_eq!(
        is_variable(indices[0].value, indices[0].ty, &mut p),
        Some(st.delta[0].key())
    );
    // instantiate a declaration:  c's field, and its target at a value for the field
    let tele = ok(p.m.con_tele(c, &[], &[]));
    let field_ty = ok(p.m.tele_type(&tele.fields, &[]));
    let field = Bound::fresh(&mut p.m, field_ty, Hint::Field(c, 0));
    let target = ok(p.m.con_target(&tele, &[field.value]));
    assert_eq!(p.m.show(target[0].value), "(suc m)");
    // build a term, print it, evaluate it
    let (var, arg) = (p.m.var(x.var), p.m.var(field.var));
    let lam = p.m.lam(x.var, var);
    let tm = Sem::app(&mut p.m, lam, vec![arg]);
    assert_eq!(p.m.show_term(&tm), "((λ x. x) m)");
    let value = ok(p.m.eval(&tm));
    assert_eq!(p.m.show(value), "m");
}

// ---- the model's eliminator

#[test]
fn an_emitted_eliminator_computes_and_a_stuck_one_converts_with_itself() {
    use crate::sem::ElimHead;
    // plus k m = elim_ℕ (λ _. ℕ) m (λ n h. suc h) k
    let mut p = Prelude::new();
    let (k, m) = (fresh(p.nat, &mut p), fresh(p.nat, &mut p));
    let (x, n, h) = (
        fresh(p.nat, &mut p),
        fresh(p.nat, &mut p),
        fresh(p.nat, &mut p),
    );
    let nat = ok(p.m.quote(p.nat));
    let motive = p.m.lam(x.var, nat);
    let head = ElimHead {
        sort: p.nat_sort,
        levels: Vec::new(),
        motive_level: 0,
        ps: Vec::new(),
        motive,
        siblings: Vec::new(),
    };
    assert_eq!(
        {
            let ty = ok(p.m.method_type(p.suc, &head, &[]));
            p.m.show(ty)
        },
        "((n : ℕ) → ((h_n : ℕ) → ℕ))"
    );
    let suc_h = {
        let h = p.m.var(h.var);
        p.m.con_tm(p.suc, &[], Vec::new(), vec![h])
    };
    let step = {
        let inner = p.m.lam(h.var, suc_h);
        p.m.lam(n.var, inner)
    };
    let (base, scrutinee) = (p.m.var(m.var), p.m.var(k.var));
    let plus = p.m.elim(&head, vec![base, step], Vec::new(), scrutinee);
    let stuck = ok(p.m.eval(&plus));
    let again = ok(p.m.eval(&plus));
    assert!(ok(judge::converts(&mut p.m, stuck, again, p.nat)).is_ok());
    // at k := suc (suc zero) it computes: suc (suc m)
    let two = {
        let z = p.zero_value();
        let one = p.suc_value(z);
        p.suc_value(one)
    };
    let rho = p.m.bind(&[(k.var, two)]);
    let value = ok(p.m.under(stuck, &rho));
    let expected = {
        let one = p.suc_value(m.value);
        p.suc_value(one)
    };
    assert!(ok(judge::converts(&mut p.m, value, expected, p.nat)).is_ok());
    // another method, another neutral
    let other = {
        let b = p.m.var(k.var);
        let s = p.m.var(k.var);
        let step = {
            let v = p.m.var(n.var);
            let inner = p.m.lam(h.var, v);
            p.m.lam(n.var, inner)
        };
        p.m.elim(&head, vec![b, step], Vec::new(), s)
    };
    let other = ok(p.m.eval(&other));
    assert!(ok(judge::converts(&mut p.m, stuck, other, p.nat)).is_err());
}

// ---- the model's derived definitions (9.6), and its third answer

#[test]
fn the_derived_definitions_compute() {
    use crate::sem::Derived;
    let mut p = Prelude::new();
    let (nat_sort, suc) = (p.nat_sort, p.suc);
    let m = fresh(p.nat, &mut p);
    let derived = |p: &mut Prelude, which| {
        let tm = ok(p.m.derived(nat_sort, which, &[], Span(0)));
        ok(p.m.eval(&tm))
    };
    let apply = |p: &mut Prelude, mut f: Val, args: &[Val]| {
        for a in args {
            f = ok(p.m.apply(f, *a));
        }
        f
    };
    let refl = p.m.refl_at(p.nat, m.value);
    // ℕ.ap_suc m m refl ≡ refl, and it is stuck on a variable
    let ap = derived(&mut p, Derived::Ap(suc));
    let at_refl = apply(&mut p, ap, &[m.value, m.value, refl]);
    assert_eq!(p.m.show(at_refl), "refl");
    let id = p.m.id_type(0, p.nat, m.value, m.value);
    let q = fresh(id, &mut p);
    let stuck = apply(&mut p, ap, &[m.value, m.value, q.value]);
    assert_eq!(p.m.show(stuck), "(ℕ.ap_suc x x x)");
    // a stuck one converts with itself under a copy that rebuilds its arguments
    let zero = p.zero_value();
    let one = p.suc_value(zero);
    let at_one = apply(&mut p, ap, &[one, one, q.value]);
    let rho = p.m.bind(&[(m.var, zero)]);
    let rebuilt = ok(p.m.under(at_one, &rho));
    let suc_one = p.suc_value(one);
    let ty = p.m.id_type(0, p.nat, suc_one, suc_one);
    assert!(ok(judge::converts(&mut p.m, at_one, rebuilt, ty)).is_ok());
    // and when q is solved by refl it computes
    let rho = p.m.bind(&[(q.var, refl)]);
    let solved = ok(p.m.under(stuck, &rho));
    assert_eq!(p.m.show(solved), "refl");
    // ℕ.no_confusion R (suc m) (suc m) refl k ≡ k refl refl
    let (_, r) = p.m.outer("R", p.type0);
    let (_, k) = p.m.outer("k", p.type0);
    let suc_m = p.suc_value(m.value);
    let no_confusion = derived(&mut p, Derived::NoConfusion);
    let fired = apply(&mut p, no_confusion, &[r, suc_m, suc_m, refl, k]);
    assert_eq!(p.m.show(fired), "((k refl) refl)");
    // ℕ.Below P (suc m) is the record type of P m and ℕ.Below P m
    let family = p.m.arrow(p.nat, p.type0);
    let (_, motive) = p.m.outer("P", family);
    let below = derived(&mut p, Derived::Below);
    let at_suc = apply(&mut p, below, &[motive, suc_m]);
    assert_eq!(p.m.show(at_suc), "⟪(P x) × (ℕ.Below P x)⟫");
    // ℕ.rec_below P F (suc zero) ≡ F (suc zero) ⟨F zero ⟨⟩ , ⟨⟩⟩
    let (_, step) = p.m.outer("F", p.type0);
    let rec_below = derived(&mut p, Derived::RecBelow);
    let value = apply(&mut p, rec_below, &[motive, step, one]);
    assert_eq!(p.m.show(value), "((F (suc zero)) ⟨((F zero) ⟨⟩) , ⟨⟩⟩)");
}

#[test]
fn what_is_stuck_on_a_metavariable_waits() {
    // 2.11: no rule treats *waits* as *none*; 16.2: a no only if it fails whatever ?m is solved by
    let ask = |f: &dyn Fn(&mut Prelude, Val) -> bool| {
        let mut p = Prelude::new();
        let hole = p.m.meta(MetaId(3));
        let zero = p.zero_value();
        let spine = ok(p.m.apply(hole, zero));
        assert!(f(&mut p, spine), "it must stop");
        assert!(p.m.aside(|_| ()).1.is_none());
        let asking = Asking::of(BY, Vec::new());
        let stop = crate::stop::Stop::made_by_the_implementation();
        let failed = finish(&mut p.m, stop, asking, Label::empty(Form::Clauses), Span(0));
        assert!(matches!(
            failed.into_parts().0,
            Why::WaitsOn {
                meta: MetaId(3),
                ..
            }
        ));
    };
    ask(&|p, spine| {
        crate::judge::type_head_or_none(&mut p.m, spine)
            .map(|h| h.0)
            .is_err()
    });
    ask(&|p, spine| p.m.sort(spine).is_err());
    ask(&|p, spine| head(spine, p.nat, p).is_err());
    ask(&|p, spine| {
        let zero = p.zero_value();
        judge::converts(&mut p.m, zero, spine, p.nat).is_err()
    });
}

#[test]
fn a_wait_aside_is_forgotten_and_told() {
    let mut p = Prelude::new();
    let hole = p.m.meta(MetaId(5));
    let (answer, waited) = p.m.aside(|m| {
        crate::judge::type_head_or_none(m, hole)
            .map(|h| h.0)
            .is_err()
    });
    assert!(answer && waited == Some(MetaId(5)));
    assert!(
        crate::judge::type_head_or_none(&mut p.m, p.nat)
            .map(|h| h.0)
            .is_ok(),
        "the match itself has not stopped"
    );
}

#[test]
fn a_records_value_in_a_declared_target_is_a_record_of_places() {
    // section 8's worked example: c2 : (m : ℕ) → E2 (zero , m); the place (1, .1) is bare
    let mut p = Prelude::new();
    let pair = p.pair_ty(p.nat, p.nat);
    let (i, _) = p.m.generic("i", pair);
    let e2 = p.m.declare_data("E2", 0, vec![], vec![i]);
    let (m, m_value) = p.m.generic("m", p.nat);
    let zero = p.zero_value();
    let target = p.m.tuple_value(vec![zero, m_value]);
    p.m.declare_con(e2, "c2", vec![(m, false)], vec![target]);
    let declared = ok(p.m.declared(e2, Span(0)));
    let c2 = &declared.cons[0];
    let (f0, f1) = (p.m.field(p.pair, 0), p.m.field(p.pair, 1));
    let first = c2.at_place(&TargetPlace::index(0).then(TargetStep::Field(f0)));
    assert!(first.bare().is_none() && first.holds.is_some() && first.names.iter().count() == 0);
    let second = c2.at_place(&TargetPlace::index(0).then(TargetStep::Field(f1)));
    assert!(
        second
            .bare()
            .is_some_and(|(k, path)| k == 0 && path.is_empty())
    );
}

#[test]
fn the_witness_of_a_type_and_of_a_value_at_a_type_with_one_element() {
    // 17.3's clients 2 and 3 hand over a TYPE that spells w and does not depend on it
    let mut p = Prelude::new();
    let (to_top, from_top) = (p.m.arrow(p.nat, p.top), p.m.arrow(p.top, p.nat));
    let (_, f) = p.m.outer("f", to_top);
    let (_, g) = p.m.outer("g", from_top);
    let (_, b) = p.m.outer("B", p.type0);
    let n = fresh(p.nat, &mut p);
    let index = g_of_f_of_n(&mut p, f, g, n.value);
    let ty = p.vec_ty(b, index);
    let from = AllStay::of_all(n.var, segment(&[n]));
    let Ok(yes) = ok(judge::type_lives_before(&mut p.m, ty, n.var, BY, &from)) else {
        panic!("Vec B (g (f n)) lives before n")
    };
    let Ok(witnessed) = ok(judge::witness(&mut p.m, yes, Client::Stays)) else {
        panic!("W2")
    };
    assert_eq!(p.m.show(witnessed.witness()), "(Vec B (g ⟨⟩))");
    // a value at ℕ → ⊤, one of 2.6's own examples
    let (x, _) = p.m.generic("x", p.nat);
    let fn_ = ok(p.m.apply(f, n.value));
    let constant = p.m.lam_value(x, fn_);
    let t = Typed {
        value: constant,
        ty: to_top,
    };
    let Ok(yes) = ok(judge::lives_before(&mut p.m, t, n.var, BY, &from)) else {
        panic!("η at ⊤")
    };
    let Ok(witnessed) = ok(judge::witness(&mut p.m, yes, Client::Solution)) else {
        panic!("W2")
    };
    assert_eq!(p.m.show(witnessed.witness()), "(λ _. ⟨⟩)");
}

// ---- the reader

const ZIP_PRELUDE: &str = "
pub data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
pub data Vec (A : Type 0) : ℕ → Type 0 where
  nil  : Vec A zero
  cons : (n : ℕ) → A → Vec A n → Vec A (suc n)
pub data Pr (A B : Type 0) : Type 0 where
  pr : A → B → Pr A B
";

/// harness/terms/fx/B.Zl's hand.antt: zip, written by hand by the rules, and its two clauses.
const ZIP_HAND: &str = "
abbrev pub zip·hand : (A B : Type 0) (n : ℕ) → Vec A n → Vec B n → Vec (Pr A B) n
zip·hand A B n v w = (elim v as (λ y x'. (n° : ℕ) (q : Id ℕ y n°) (w° : Vec B n°) → Vec (Pr A B) n°)
  [ nil ↦ λ n° q w°. J ℕ zero (λ n₁ _. (w₁ : Vec B n₁) → Vec (Pr A B) n₁)
      (λ w₁. (elim w₁ as (λ y _. Id ℕ y zero → Vec (Pr A B) zero)
        [ nil ↦ λ e. ℕ.no_confusion {0} (Vec (Pr A B) zero) zero zero e (λ α. J' (Id ℕ zero zero) ℕ.ap_zero (λ e' _. Vec (Pr A B) zero) nil e α)
        | cons k b u ↦ λ e. ℕ.no_confusion {0} (Vec (Pr A B) zero) (suc k) zero e ]) refl) n° q w°
  | cons m a (t → h) ↦ λ n° q w°. J ℕ (suc m) (λ n₁ _. (w₁ : Vec B n₁) → Vec (Pr A B) n₁)
      (λ w₁. (elim w₁ as (λ y _. Id ℕ y (suc m) → Vec (Pr A B) (suc m))
        [ nil ↦ λ e. ℕ.no_confusion {0} (Vec (Pr A B) (suc m)) zero (suc m) e
        | cons k b u ↦ λ e. ℕ.no_confusion {0} (Vec (Pr A B) (suc m)) (suc k) (suc m) e (λ q₁ α.
            J' (Id ℕ (suc k) (suc m)) (ℕ.ap_suc k m q₁) (λ e' _. Vec (Pr A B) (suc m))
              (J' ℕ m (λ k' _. (b₁ : B) (u₁ : Vec B k') → Vec (Pr A B) (suc m)) (λ b₁ u₁. cons m (pr a b₁) (h m refl u₁)) k q₁ b u) e α) ]) refl) n° q w° ]) n refl w
-- the clauses, stated of the hand-written term
abbrev cl-1 : (A B : Type 0) → Id (Vec (Pr A B) zero) (zip·hand A B zero nil nil) nil
cl-1 A B = refl
abbrev cl-2 : (A B : Type 0) (m : ℕ) (a : A) (t : Vec A m) (b : B) (u : Vec B m) → Id (Vec (Pr A B) (suc m)) (zip·hand A B (suc m) (cons m a t) (cons m b u)) (cons m (pr a b) (zip·hand A B m t u))
cl-2 A B m a t b u = refl
wrong : (A B : Type 0) (m : ℕ) (a : A) (t : Vec A m) (b : B) (u : Vec B m) → Id (Vec (Pr A B) (suc m)) (zip·hand A B (suc m) (cons m a t) (cons m b u)) (cons m (pr a b) (zip·hand A B m t t))
wrong A B m a t b u = refl
";

fn no_serve() -> super::read::Serve {
    std::rc::Rc::new(|_, _, _, _, _| panic!("no call is served in this test"))
}

#[test]
fn a_term_written_by_hand_is_read_and_its_clauses_hold_by_refl() {
    let mut p = super::read::Program::new();
    let mut compile = |_: &mut super::Model, _: &Function<M>| Err("nothing to compile".to_owned());
    p.read(ZIP_PRELUDE, &no_serve(), &mut compile).unwrap();
    // (the last statement is ill typed on purpose where B is not A; the model only compares)
    p.read(ZIP_HAND, &no_serve(), &mut compile).unwrap();
    let said: Vec<(&str, bool)> = p.statements.iter().map(|(n, b)| (n.as_str(), *b)).collect();
    assert_eq!(said, [("cl-1", true), ("cl-2", true), ("wrong", false)]);
}

#[test]
fn clauses_are_read_to_the_crates_own_text() {
    let mut p = super::read::Program::new();
    let mut seen = None;
    let mut compile = |_: &mut super::Model, f: &Function<M>| {
        seen = Some((
            f.explicit,
            f.binders.clone(),
            f.clauses.len(),
            f.clauses[1].calls.len(),
        ));
        Err("stop here".to_owned())
    };
    p.read(ZIP_PRELUDE, &no_serve(), &mut compile).unwrap();
    let src = "
abbrev pub zip : (A B : Type 0) (n : ℕ) → Vec A n → Vec B n → Vec (Pr A B) n
zip A B _ nil nil = nil
zip A B _ (cons m a t) (cons _ b u) = cons m (pr a b) (zip A B m t u)
";
    assert_eq!(
        p.read(src, &no_serve(), &mut compile),
        Err("stop here".to_owned())
    );
    assert_eq!(seen, Some((5, vec![Plicity::Explicit; 5], 2, 1)));
    let f = &p.functions[0].1;
    let Pat::Con { cons, explicit, .. } = &f.clauses[1].explicit[3] else {
        panic!("cons m a t")
    };
    assert!(cons.len() == 1 && explicit.len() == 3);
    let call = &f.clauses[1].calls[0];
    assert!(call.args.len() == 5);
    assert!(
        matches!(call.args[3], crate::text::CallArg::Variable(PatVar(4), 0)),
        "t is the fifth name"
    );
    let Ok(st) = State::initial(&mut p.m, Form::Clauses, f) else {
        panic!("admitted")
    };
    assert_eq!(
        types_of_model(&p.m, &st),
        ["Type0", "Type0", "ℕ", "(Vec A n)", "(Vec B n)"]
    );
}

fn types_of_model(m: &super::Model, st: &State<M>) -> Vec<String> {
    st.delta
        .iter()
        .filter_map(Entry::as_variable)
        .map(|v| m.show(v.bound.ty))
        .collect()
}

#[test]
fn what_is_printed_reads_back_to_what_converts() {
    // the hand's zip, printed as surface text, read again under another name, and held to the first
    let mut p = super::read::Program::new();
    let mut compile = |_: &mut super::Model, _: &Function<M>| Err("nothing to compile".to_owned());
    p.read(ZIP_PRELUDE, &no_serve(), &mut compile).unwrap();
    p.read(ZIP_HAND, &no_serve(), &mut compile).unwrap();
    let hand = p.value("zip·hand").unwrap();
    let printed = p.m.antt_value(hand);
    assert!(
        printed.contains("elim ")
            && printed.contains("ℕ.no_confusion {0}")
            && printed.contains(" → ")
    );
    let again = format!(
        "zip·again : (A B : Type 0) (n : ℕ) → Vec A n → Vec B n → Vec (Pr A B) n\nzip·again = {printed}\n\
         same : (A B : Type 0) (n : ℕ) (v : Vec A n) (w : Vec B n) → Id (Vec (Pr A B) n) (zip·again A B n v w) (zip·hand A B n v w)\n\
         same A B n v w = refl\n"
    );
    p.read(&again, &no_serve(), &mut compile).unwrap();
    assert_eq!(p.statements.last(), Some(&("same".to_owned(), true)));
}

// ---- levels (9.5): the model holds each level that a builder is handed to its type

fn a_j(ty_level: u8, motive_level: u8) {
    // J ℕ n (λ k _. ℕ) n n q, whose levels are 0 and 0
    let mut p = Prelude::new();
    let n = fresh(p.nat, &mut p);
    let id = p.m.id_type(0, p.nat, n.value, n.value);
    let (q, k, e) = (fresh(id, &mut p), fresh(p.nat, &mut p), fresh(id, &mut p));
    let nat = ok(p.m.quote(p.nat));
    let motive = {
        let inner = p.m.lam(e.var, nat.clone());
        p.m.lam(k.var, inner)
    };
    let (a, q) = (p.m.var(n.var), p.m.var(q.var));
    p.m.j(
        crate::sem::JForm::J,
        ty_level,
        motive_level,
        nat,
        a.clone(),
        motive,
        a.clone(),
        a,
        q,
    );
}

#[test]
fn the_right_levels_pass() {
    a_j(0, 0);
}

#[test]
#[should_panic(expected = "the level of J's type")]
fn a_wrong_level_of_js_type_is_seen() {
    a_j(1, 0);
}

#[test]
#[should_panic(expected = "the level of J's motive")]
fn a_wrong_level_of_js_motive_is_seen() {
    a_j(0, 1);
}

#[test]
#[should_panic(expected = "the level of the type of an Id")]
fn a_wrong_level_of_an_id_is_seen() {
    // Id (Type 0) ℕ ℕ stands at level 1
    let mut p = Prelude::new();
    p.m.id_type(0, p.type0, p.nat, p.nat);
}

#[test]
#[should_panic(expected = "the level of an eliminator's motive")]
fn a_wrong_level_of_an_eliminators_motive_is_seen() {
    use crate::sem::ElimHead;
    // elim_Vec A (λ y x'. ℕ) … at motive level 1, which is 0
    let mut p = Prelude::new();
    let (_, a) = p.m.outer("A", p.type0);
    let n = fresh(p.nat, &mut p);
    let vec = p.vec_ty(a, n.value);
    let (v, y, x) = (fresh(vec, &mut p), fresh(p.nat, &mut p), fresh(vec, &mut p));
    let nat = ok(p.m.quote(p.nat));
    let motive = {
        let inner = p.m.lam(x.var, nat);
        p.m.lam(y.var, inner)
    };
    let ps = vec![ok(p.m.quote(a))];
    let head = ElimHead {
        sort: p.vec,
        levels: Vec::new(),
        motive_level: 1,
        ps,
        motive,
        siblings: Vec::new(),
    };
    let (index, scrutinee) = (p.m.var(n.var), p.m.var(v.var));
    p.m.elim(&head, Vec::new(), vec![index], scrutinee);
}

#[test]
fn a_definition_at_the_margin_ends_the_module() {
    let mut p = super::read::Program::new();
    let mut compile = |_: &mut super::Model, _: &Function<M>| Err("nothing to compile".to_owned());
    let text = "
data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
mod _ (a : ℕ) where
  inside : ℕ
  inside = suc a
outside : ℕ
outside = inside zero
holds : Id ℕ outside (suc zero)
holds = refl
";
    p.read(text, &no_serve(), &mut compile).unwrap();
    assert_eq!(p.statements, [("holds".to_owned(), true)]);
}

// ---- a `mutual` signature (11.9)

const TREES: &str = "
data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
mutual
  data Tree : Type 0 where
    node : ℕ → Forest → Tree
  data Forest : Type 0 where
    fnil : Forest
    fcons : Tree → Forest → Forest
";

#[test]
fn a_mutual_signature_is_declared_and_its_eliminator_computes() {
    use crate::sem::{ElimHead, Open};
    let mut p = super::read::Program::new();
    let mut compile = |_: &mut super::Model, _: &Function<M>| Err("nothing to compile".to_owned());
    p.read(TREES, &no_serve(), &mut compile).unwrap();
    let (tree_ty, forest_ty) = (
        p.term("Tree", None).unwrap(),
        p.term("Forest", None).unwrap(),
    );
    let sort_of =
        |m: &mut super::Model, ty| match ok(crate::judge::type_head_or_none(m, ty).map(|h| h.0)) {
            TypeHead::Data { sort, .. } => sort,
            _ => panic!("a data type"),
        };
    let (tree, forest) = (sort_of(&mut p.m, tree_ty), sort_of(&mut p.m, forest_ty));
    let facts = ok(p.m.declared(forest, Span(0)));
    assert!(facts.signature == [tree, forest] && facts.mutual());
    assert_eq!(facts.below, Open::Open);
    // fcons : Tree → Forest → Forest: both fields are recursive, each in its own member
    let members: Vec<usize> = facts.cons[1]
        .fields
        .iter()
        .map(|f| f.recursive.expect("recursive").member)
        .collect();
    assert_eq!(members, [0, 1]);
    // a field gives its own sort's motive
    let below = "λ P Q t f. Forest.Below {0} P Q (fcons t f)";
    let below = p.term(below, None).unwrap();
    let shown = p.m.show(below);
    assert!(
        shown.contains("(P t)") && shown.contains("(Q f)"),
        "{shown}"
    );

    // how many nodes: P_Tree = P_Forest = λ _. ℕ ;
    // node n f hf ↦ suc hf ; fnil ↦ zero ; fcons t ht f hf ↦ ht, which forgets the rest on purpose
    let nat = p.term("ℕ", None).unwrap();
    let to_nat = |p: &mut super::read::Program, from| {
        let universe = p.m.universe_value(0);
        let ty = p.m.arrow(from, universe);
        let v = p.term("λ _. ℕ", Some(ty)).unwrap();
        ok(p.m.quote(v))
    };
    let (at_tree, at_forest) = (to_nat(&mut p, tree_ty), to_nat(&mut p, forest_ty));
    let head = ElimHead {
        sort: tree,
        levels: Vec::new(),
        motive_level: 0,
        ps: Vec::new(),
        motive: at_tree,
        siblings: vec![(forest, at_forest)],
    };
    let cons: Vec<_> = [tree, forest]
        .iter()
        .flat_map(|s| {
            ok(p.m.declared(*s, Span(0)))
                .cons
                .iter()
                .map(|c| c.con)
                .collect::<Vec<_>>()
        })
        .collect();
    let types: Vec<String> = cons
        .iter()
        .map(|c| {
            let ty = ok(p.m.method_type(*c, &head, &[]));
            p.m.show(ty)
        })
        .collect();
    assert_eq!(types[0], "((_ : ℕ) → ((_ : Forest) → ((h__ : ℕ) → ℕ)))");
    assert_eq!(
        types[2],
        "((_ : Tree) → ((h__ : ℕ) → ((_ : Forest) → ((h__ : ℕ) → ℕ))))"
    );
    let mut methods = Vec::new();
    for (text, c) in ["λ n f hf. suc hf", "zero", "λ t ht f hf. ht"]
        .iter()
        .zip(&cons)
    {
        let ty = ok(p.m.method_type(*c, &head, &[]));
        let v = p.term(text, Some(ty)).unwrap();
        methods.push(ok(p.m.quote(v)));
    }
    let whole = p
        .term("node zero (fcons (node zero fnil) fnil)", Some(tree_ty))
        .unwrap();
    let scrutinee = ok(p.m.quote(whole));
    let term = p.m.elim(&head, methods, Vec::new(), scrutinee);
    let (value, two) = (
        ok(p.m.eval(&term)),
        p.term("suc (suc zero)", Some(nat)).unwrap(),
    );
    assert!(ok(judge::converts(&mut p.m, value, two, nat)).is_ok());

    // with no sibling the other sort's hypothesis is padded: Unit {κ}
    let alone = ElimHead {
        siblings: Vec::new(),
        ..head.clone()
    };
    let ty = ok(p.m.method_type(cons[0], &alone, &[]));
    assert_eq!(
        p.m.show(ty),
        "((_ : ℕ) → ((_ : Forest) → ((h__ : Unit {0}) → ℕ)))"
    );
}

#[test]
fn a_mutual_block_of_functions_is_read_compiled_and_computes() {
    use crate::text::FunctionId;
    let mut p = super::read::Program::new();
    let mut compile = |_: &mut super::Model, _: &Function<M>| Err("nothing to compile".to_owned());
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let notes = seen.clone();
    p.compile_block = Some(std::rc::Rc::new(move |m, block| {
        for f in block {
            let clauses: Vec<u32> = f.clauses.iter().map(|c| c.id.0).collect();
            let calls: Vec<FunctionId> = f
                .clauses
                .iter()
                .flat_map(|c| c.calls.iter().map(|c| c.of))
                .collect();
            notes.borrow_mut().push((f.id, clauses, calls));
        }
        crate::tree::compile_block(m, block).map_err(|ended| match ended {
            crate::why::Ended::Refused(failed) => {
                format!("refused: {}", failed.into_parts().0.name())
            }
            crate::why::Ended::Stopped(_) => "stopped".to_owned(),
        })
    }));
    let serve: super::read::Serve = std::rc::Rc::new(crate::rec::serve::<super::Model>);
    let text = "
data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
data Bool : Type 0 where
  true false : Bool
mutual
  even : ℕ → Bool
  even zero = true
  even (suc n) = odd n
  odd : ℕ → Bool
  odd zero = false
  odd (suc n) = even n
e0 : Id Bool (even zero) true
e0 = refl
e3 : Id Bool (even (suc (suc (suc zero)))) false
e3 = refl
o3 : Id Bool (odd (suc (suc (suc zero)))) true
o3 = refl
cl : (n : ℕ) → Id Bool (even (suc n)) (odd n)
cl n = refl
wrong : Id Bool (odd zero) true
wrong = refl
";
    assert_eq!(p.read(text, &serve, &mut compile), Ok(()));
    // each member by its place; the clauses numbered through the block; each call says whom it calls
    assert_eq!(
        *seen.borrow(),
        [
            (FunctionId(0), vec![0, 1], vec![FunctionId(1)]),
            (FunctionId(1), vec![2, 3], vec![FunctionId(0)])
        ]
    );
    let failing: Vec<&str> = p
        .statements
        .iter()
        .filter(|s| !s.1)
        .map(|s| s.0.as_str())
        .collect();
    assert_eq!(failing, ["wrong"]);
}

// ---- what nests deep (text::Kids)

/// Runs `f` on a thread with 256 KiB of stack: the copy and the drop that the compiler writes for a tree
/// take a frame or more for each level, and would overflow it long before `DEEP`.
fn on_a_small_stack(f: impl FnOnce() + Send + 'static) {
    let thread = std::thread::Builder::new().stack_size(256 << 10);
    thread
        .spawn(f)
        .expect("a thread")
        .join()
        .expect("it neither overflowed nor panicked");
}

const DEEP: usize = 200_000;

#[test]
fn a_pattern_that_nests_deep_is_copied_and_freed_on_a_small_stack() {
    use crate::text::Named;
    on_a_small_stack(|| {
        let at = Span(0);
        let mut p: Pat<M> = Pat::Variable {
            name: PatVar(0),
            at,
        };
        for k in 0..DEEP {
            let beside = Pat::blank(at);
            p = match k % 4 {
                0 => Pat::Con {
                    cons: Vec::new(),
                    explicit: vec![beside, p].into(),
                    named: Vec::new().into(),
                    at,
                },
                1 => {
                    let named = vec![Named {
                        positions: Vec::new(),
                        name_at: at,
                        pat: p,
                        after: 0,
                        passed_over: false,
                    }];
                    Pat::Con {
                        cons: Vec::new(),
                        explicit: Vec::new().into(),
                        named: named.into(),
                        at,
                    }
                }
                2 => Pat::Tuple {
                    parts: vec![p, beside].into(),
                    labels: crate::text::Labels::places(),
                    at,
                },
                _ => Pat::WithHypothesis {
                    field: std::rc::Rc::new(p),
                    hypothesis: None,
                    at,
                },
            };
        }
        assert!(!p.is_solved());
        // a copy shares what stands beneath; whichever goes last frees it
        let copy = p.clone();
        drop(p);
        drop(copy);
        // `(… ((x → _) → _) …)` is solved, however many names are put round it
        let mut q: Pat<M> = Pat::Variable {
            name: PatVar(0),
            at,
        };
        for _ in 0..DEEP {
            q = Pat::WithHypothesis {
                field: std::rc::Rc::new(q),
                hypothesis: None,
                at,
            };
        }
        assert!(q.is_solved());
    });
}

#[test]
fn a_calls_text_that_nests_deep_is_copied_and_freed_on_a_small_stack() {
    use crate::text::CallArg;
    on_a_small_stack(|| {
        let mut a: CallArg<M> = CallArg::Variable(PatVar(0), 0);
        for k in 0..DEEP {
            a = match k % 3 {
                0 => CallArg::Con {
                    cons: Vec::new(),
                    explicit: vec![CallArg::Blank, a].into(),
                    named: Vec::new().into(),
                },
                1 => CallArg::Con {
                    cons: Vec::new(),
                    explicit: Vec::new().into(),
                    named: vec![(Vec::new(), a)].into(),
                },
                _ => CallArg::Tuple(
                    vec![a, CallArg::Other].into(),
                    crate::text::Labels::places(),
                ),
            };
        }
        let copy = a.clone();
        drop(a);
        drop(copy);
    });
}

#[test]
fn a_declared_target_that_nests_deep_is_read_copied_and_freed_on_a_small_stack() {
    use super::{ConId, FieldId, NO_DECLARATION};
    use crate::sem::{FieldSet, Place};
    on_a_small_stack(|| {
        let mut place: Place<M> = Place::Field(7, Vec::new());
        for k in 0..DEEP {
            let beside = Place::Field(k % 3, Vec::new());
            place = match k % 2 {
                0 => Place::Con(ConId(0), vec![beside, place].into()),
                _ => Place::Record(
                    vec![(
                        FieldId {
                            rec: NO_DECLARATION,
                            index: 0,
                        },
                        place,
                    )]
                    .into(),
                ),
            };
        }
        assert_eq!(place.names(), FieldSet::of([0, 1, 2, 7]));
        let copy = place.clone();
        drop(place);
        drop(copy);
    });
}

#[test]
fn a_target_place_with_a_long_path_is_read_copied_and_freed_on_a_small_stack() {
    use super::ConId;
    use crate::state::{TargetPlace, TargetStep};
    on_a_small_stack(|| {
        let mut place: TargetPlace<M> = TargetPlace::index(0);
        // (a place beside, which shares the first half of the path)
        let mut beside = None;
        for k in 0..DEEP {
            place = place.then(TargetStep::Con(ConId(0), k % 3));
            if k == DEEP / 2 {
                beside = Some(place.then(TargetStep::Con(ConId(1), 0)));
            }
        }
        assert_eq!(place.path.len(), DEEP);
        let steps = place.path.steps();
        assert!(matches!(steps[DEEP - 1], TargetStep::Con(_, k) if k == (DEEP - 1) % 3));
        assert_eq!(place.path.before().len(), DEEP - 1);
        let copy = place.clone();
        drop(place);
        drop(copy);
        let beside = beside.expect("made half way");
        assert_eq!(beside.path.len(), DEEP / 2 + 2);
        drop(beside);
    });
}

#[test]
fn a_field_that_is_opened_deep_is_read_changed_copied_and_freed_on_a_small_stack() {
    use super::{FieldId, NO_DECLARATION, VarId};
    use crate::state::FieldNow;
    on_a_small_stack(|| {
        let (first, second) = (
            FieldId {
                rec: NO_DECLARATION,
                index: 0,
            },
            FieldId {
                rec: NO_DECLARATION,
                index: 1,
            },
        );
        let mut field: FieldNow<M> = FieldNow::Unsolved(VarId(1));
        for _ in 0..DEEP {
            field = FieldNow::Opened(vec![(first, field), (second, FieldNow::Solved)].into());
        }
        assert!(field.holds(VarId(1)) && !field.holds(VarId(2)));
        let path = vec![first; DEEP];
        assert!(matches!(
            field.reach(&path),
            (FieldNow::Unsolved(VarId(1)), [])
        ));
        // a change goes to the one that is changed, and not to a copy made before it
        let before = field.clone();
        let (innermost, rest) = field.reach_mut(&path);
        assert!(rest.is_empty());
        *innermost = FieldNow::Spared(VarId(2));
        assert!(field.holds(VarId(2)) && !field.holds(VarId(1)));
        assert!(before.holds(VarId(1)) && !before.holds(VarId(2)));
        drop(field);
        drop(before);
    });
}

#[test]
fn a_term_that_names_a_binder_of_the_crates_that_nothing_above_binds_is_told() {
    let mut p = Prelude::new();
    let x = Bound::fresh(&mut p.m, p.nat, Hint::Nothing);
    let y = Bound::fresh(&mut p.m, p.nat, Hint::Nothing);
    let (gamma, _) = p.m.outer("n", p.nat);
    let (vx, vy, vg) = (p.m.var(x.var), p.m.var(y.var), p.m.var(gamma));
    // λ x. suc-like application of Γ's n to x and y: y alone is unbound; Γ's variable is nobody's to bind
    let body = p.m.app(vg, vec![vx.clone(), vy.clone(), vy]);
    let closed_over_x = p.m.lam(x.var, body);
    assert_eq!(p.m.unbound(&closed_over_x), [y.var]);
    let closed = p.m.lam(y.var, closed_over_x);
    assert!(p.m.unbound(&closed).is_empty());
    // the binder does not reach what stands beside it, nor an ascription's type
    let nat = ok(p.m.quote(p.nat));
    let id = p.m.lam(x.var, vx.clone());
    let beside = p.m.app(id, vec![vx.clone()]);
    assert_eq!(p.m.unbound(&beside), [x.var]);
    let family = p.m.app(vx, vec![nat.clone()]);
    let ascribed = p.m.ascribe(family, nat);
    assert_eq!(p.m.unbound(&ascribed), [x.var]);
}

// ---- dimensions, faces, extension types, path constructors ([`super::cube`])

struct Circle {
    sort: super::SortId,
    ty: Val,
    base: super::ConId,
    lp: super::ConId,
    base_value: Val,
}

/// `data S¹ = base | loop (i : 𝕀) [ i = 0 ↦ base | i = 1 ↦ base ]`.
fn circle(p: &mut Prelude) -> Circle {
    let sort = p.m.declare_data("S¹", 0, Vec::new(), Vec::new());
    let base = p.m.declare_con(sort, "base", Vec::new(), Vec::new());
    let lp = p.m.declare_con(sort, "loop", Vec::new(), Vec::new());
    let interval = p.m.interval();
    let (i, i_value) = p.m.generic("i", interval);
    let (zero, one) = (p.m.end(false), p.m.end(true));
    let (at_0, at_1) = (p.m.face_eq(i_value, zero), p.m.face_eq(i_value, one));
    let base_value = p.m.con_value(base, Vec::new());
    p.m.declare_faces(lp, vec![i], vec![(at_0, base_value), (at_1, base_value)]);
    Circle {
        sort,
        ty: p.m.data_value(sort, Vec::new(), Vec::new()),
        base,
        lp,
        base_value,
    }
}

#[test]
fn faces_are_simplified() {
    let mut p = Prelude::new();
    let interval = p.m.interval();
    let (_, i) = p.m.outer("i", interval);
    let (j_var, j) = p.m.outer("j", interval);
    let (zero, one) = (p.m.end(false), p.m.end(true));
    let (i0, i1, j1, ij) = (
        p.m.face_eq(i, zero),
        p.m.face_eq(i, one),
        p.m.face_eq(j, one),
        p.m.face_eq(i, j),
    );
    let both_ends = p.m.face_and(&[i0, i1]);
    assert!(p.m.face_is_bottom(both_ends));
    let through_an_equation = p.m.face_and(&[ij, i0, j1]);
    assert!(p.m.face_is_bottom(through_an_equation));
    let same = p.m.face_eq(i, i);
    assert!(p.m.face_is_top(same));
    let ends = p.m.face_or(&[i0, i1]);
    assert!(!p.m.face_is_top(ends) && !p.m.face_is_bottom(ends));
    // σ: j := 0 makes `i = j` into `i = 0`, and `j = 1` false
    let at = |p: &mut Prelude, face| {
        let value = p.m.face_value(face);
        let under = ok(p.m.instance(value, &[(j_var, zero)]));
        p.m.show(under)
    };
    assert_eq!(at(&mut p, ij), "(i = 0)");
    assert_eq!(at(&mut p, j1), "(0 = 1)");
    let either = p.m.face_or(&[j1, i1]);
    assert_eq!(at(&mut p, either), "(i = 1)");
}

#[test]
fn a_path_constructor_computes_where_a_face_holds() {
    let mut p = Prelude::new();
    let c = circle(&mut p);
    let interval = p.m.interval();
    let (i_var, i) = p.m.outer("i", interval);
    let (zero, one) = (p.m.end(false), p.m.end(true));
    for end in [zero, one] {
        let at_the_end = p.m.con_value(c.lp, vec![end]);
        assert_eq!(p.m.show(at_the_end), "base");
    }
    let open = p.m.con_value(c.lp, vec![i]);
    assert_eq!(p.m.show(open), "(loop i)");
    // by σ
    let closed = ok(p.m.instance(open, &[(i_var, one)]));
    assert_eq!(p.m.show(closed), "base");
    // and under a face that is assumed, until the scope ends
    let at_0 = p.m.face_eq(i, zero);
    assert!(ok(judge::converts(&mut p.m, open, c.base_value, c.ty)).is_err());
    p.m.scope(|m| {
        assert!(ok(m.assume(at_0)));
        assert!(ok(judge::converts(m, open, c.base_value, c.ty)).is_ok());
        // what cannot hold under it is not assumed
        let at_1 = m.face_eq(i, one);
        assert!(!ok(m.assume(at_1)));
    });
    assert!(ok(judge::converts(&mut p.m, open, c.base_value, c.ty)).is_err());
}

/// 2.3: `pathcon` is answered only at dimensions of Δ, and to 11.8 alone.
#[test]
fn a_path_constructor_as_a_head() {
    let mut p = Prelude::new();
    let c = circle(&mut p);
    let interval = p.m.interval();
    let (_, outer) = p.m.outer("i", interval);
    let own = p.m.fresh_dims(&[Hint::Nothing])[0].1;
    let more = ok(judge::elements(&mut p.m, c.ty))
        .err()
        .expect("a data type");
    let at_own = p.m.con_value(c.lp, vec![own]);
    let at_outer = p.m.con_value(c.lp, vec![outer]);
    assert!(matches!(
        ok(judge::value_head_for_a_call(&mut p.m, at_own, &more)),
        ValueHead::PathCon { con, fields } if con == c.lp && fields.len() == 1
    ));
    assert!(matches!(
        ok(judge::value_head_for_a_call(&mut p.m, at_outer, &more)),
        ValueHead::Other
    ));
    assert!(matches!(
        ok(judge::value_head(&mut p.m, at_own, &more)),
        Head::Other
    ));
    assert!(matches!(
        ok(judge::value_head(&mut p.m, c.base_value, &more)),
        Head::Con { con, .. } if con == c.base
    ));
}

#[test]
fn an_extension_type_has_its_boundary_and_eta() {
    let mut p = Prelude::new();
    let c = circle(&mut p);
    let interval = p.m.interval();
    let (i, i_value) = p.m.generic("i", interval);
    let (zero, one) = (p.m.end(false), p.m.end(true));
    let (at_0, at_1) = (p.m.face_eq(i_value, zero), p.m.face_eq(i_value, one));
    let loops = p.m.ext_value(
        vec![i],
        c.ty,
        vec![(at_0, c.base_value), (at_1, c.base_value)],
    );
    assert!(matches!(
        ok(judge::type_head_or_none(&mut p.m, loops)).0,
        TypeHead::Ext { dims: 1 }
    ));
    assert!(matches!(ok(p.m.sort(loops)), SortOf::Kan(0)));
    // a NEUTRAL of that type meets the boundary
    let (_, q) = p.m.outer("q", loops);
    let at_the_end = ok(p.m.ext_apply(q, &[one]));
    assert_eq!(p.m.show(at_the_end), "base");
    let (_, j) = p.m.outer("j", interval);
    let open = ok(p.m.ext_apply(q, &[j]));
    assert_eq!(p.m.show(open), "(q @ j)");
    // η
    let (k, k_value) = p.m.generic("k", interval);
    let body = ok(p.m.ext_apply(q, &[k_value]));
    let long = p.m.ext_lam_value(vec![k], body);
    assert!(ok(judge::converts(&mut p.m, long, q, loops)).is_ok());
    // opened at fresh dimensions: a row for each face
    let (dims, at) = ok(judge::opened(&mut p.m, loops, &[Hint::Nothing]));
    assert!(dims.len() == 1 && at.faces.len() == 2);
    assert_eq!(p.m.show(at.family), "S¹");
}

/// 14.2: the type of a path constructor's method has its boundary from the methods already given; and the
/// eliminator computes at the constructor by the method at the dimension, so that it meets that boundary.
#[test]
fn the_eliminator_at_a_path_constructor() {
    let mut p = Prelude::new();
    let c = circle(&mut p);
    let (x, _) = p.m.generic("x", c.ty);
    let motive_value = p.m.lam_value(x, p.nat);
    let motive = ok(p.m.quote(motive_value));
    let head = ElimHead {
        sort: c.sort,
        levels: Vec::new(),
        ps: Vec::new(),
        motive,
        motive_level: 0,
        siblings: Vec::new(),
    };
    let zero_value = p.zero_value();
    let at_base = ok(p.m.quote(zero_value));
    let ty = ok(p.m.method_type(c.lp, &head, std::slice::from_ref(&at_base)));
    assert_eq!(
        p.m.show(ty),
        "((i : 𝕀) → ℕ [ i = 0 ↦ zero | i = 1 ↦ zero ])"
    );
    // at a neutral method of that type
    let (l_var, _) = p.m.outer("l", ty);
    let l = p.m.var(l_var);
    let interval = p.m.interval();
    let (j_var, j) = p.m.outer("j", interval);
    let at_j = p.m.con_value(c.lp, vec![j]);
    let scrutinee = ok(p.m.quote(at_j));
    let whole = p.m.elim(&head, vec![at_base, l], Vec::new(), scrutinee);
    let value = ok(p.m.eval(&whole));
    assert_eq!(p.m.show(value), "(l @ j)");
    let zero = p.m.end(false);
    let at_the_end = ok(p.m.instance(value, &[(j_var, zero)]));
    assert_eq!(p.m.show(at_the_end), "zero");
}

#[test]
fn what_is_declared_of_a_path_constructor() {
    let mut p = Prelude::new();
    let c = circle(&mut p);
    let at = p.m.span("S¹");
    let declared = ok(p.m.declared(c.sort, at));
    assert!(declared.path_constructors);
    assert!(matches!(
        declared.no_confusion,
        Open::ClosedByShape(ClosedBy::PathConstructor)
    ));
    assert!(matches!(
        declared.below,
        Open::ClosedByShape(ClosedBy::PathConstructor)
    ));
    let lp = &declared.cons[1];
    assert!(lp.dims == 1 && lp.faces.len() == 2);
    assert!(
        lp.faces
            .iter()
            .all(|kind| matches!(kind, FaceKind::Neighbor(d) if *d == c.base))
    );
}

// ---- cubical text, through the reader and the whole crate

const CIRCLE: &str = "
data ℕ : Type 0 where
  zero : ℕ
  suc : ℕ → ℕ
data Bool : Type 0 where
  true false : Bool
data S¹ : Type 0 where
  base : S¹
  loop : (i : 𝕀) → S¹ [ i = 0 ↦ base | i = 1 ↦ base ]
";

/// Reads `text` after [`CIRCLE`], every function compiled by the crate; what the reader or the crate says of it.
fn through_the_crate(text: &str) -> (super::read::Program, Result<(), String>) {
    let mut p = super::read::Program::new();
    let serve: super::read::Serve = std::rc::Rc::new(crate::rec::serve::<super::Model>);
    let mut compile = |m: &mut super::Model, f: &Function<M>| {
        crate::tree::compile(m, f).map_err(|ended| match ended {
            Ended::Stopped(_) => format!("stopped: {}", m.said_outside.take().unwrap_or_default()),
            Ended::Refused(failed) => format!("refused: {}", failed.into_parts().0.name()),
        })
    };
    p.read(CIRCLE, &serve, &mut compile).unwrap();
    let said = p.read(text, &serve, &mut compile);
    (p, said)
}

#[test]
fn a_function_on_the_circle_is_compiled() {
    let (p, said) = through_the_crate(
        "
f : S¹ → ℕ
f base = zero
f (loop i) = zero
at-base : Id ℕ (f base) zero
at-base = refl
at-loop : (j : 𝕀) → Id ℕ (f (loop j)) zero
at-loop j = refl
",
    );
    assert_eq!(said, Ok(()));
    assert!(p.statements.iter().all(|s| s.1), "{:?}", p.statements);
}

/// 14.5: the body of a path constructor's clause meets the end points' clauses on each face.
#[test]
fn a_face_that_is_not_met_is_refused() {
    let (_, said) = through_the_crate(
        "
f : S¹ → ℕ
f base = zero
f (loop i) = suc zero
",
    );
    assert_eq!(said, Err("refused: FaceNotMet".to_owned()));
}

#[test]
fn the_identity_on_the_circle() {
    let (p, said) = through_the_crate(
        "
id : S¹ → S¹
id base = base
id (loop i) = loop i
at-loop : (j : 𝕀) → Id S¹ (id (loop j)) (loop j)
at-loop j = refl
",
    );
    assert_eq!(said, Ok(()));
    assert!(p.statements.iter().all(|s| s.1), "{:?}", p.statements);
}

/// A split at an indexed family INSIDE a cube (harness/terms/fx/walk4.U4-term): the term of the case is a stuck
/// `no_confusion` at an extension type, applied; on a face it must be the boundary's value, so the model has to know
/// that neutral's type.
#[test]
fn a_stuck_no_confusion_at_an_extension_type_meets_the_boundary() {
    let (_, said) = through_the_crate(
        "
data Vec (A : Type 0) : ℕ → Type 0 where
  nil  : Vec A zero
  cons : (n : ℕ) → A → Vec A n → Vec A (suc n)
sv2 : (n : ℕ) (v : Vec ℕ (suc n)) (s : S¹) → ℕ
sv2 n v base = n
sv2 n (cons m a t) (loop i) = n
",
    );
    assert_eq!(said, Ok(()));
}

// ---- Law 2 at dimensions, on the model: the shapes of the laws' set 'dim'

const LINES: &str = "
Lp : Type 0
Lp = (i : 𝕀) → S¹ [ i = 0 ↦ base | i = 1 ↦ base ]
Qn : Type 0
Qn = (i : 𝕀) → ℕ [ ]
TB : S¹ → Type 0
TB base = Bool
TB (loop i) = Bool
data D2 (s : S¹) : Type 0 where
  d0 d1 : D2 s
data EE (A : Type 0) (a : A) : A → Type 0 where
  rf : EE A a a
";

/// **Law 2 at a dimension of Γ.** `decl` is a signature with its clauses, `@` for the function's name, over `oi : 𝕀` of
/// Γ. It is compiled at open `oi`, and at each end with the end written for `oi` in the text. What comes back: what
/// was said of the base; and for each end what was said of the instance, with, where both are admitted, whether the
/// base's type and term AT THAT σ convert with the instance's.
fn law_2_at_the_ends(decl: &str) -> (Result<(), String>, Vec<Result<bool, String>>) {
    let indented = |text: &str| text.lines().map(|l| format!("  {l}\n")).collect::<String>();
    let base = format!(
        "mod _ (oi : 𝕀) where\n{}",
        indented(&decl.replace('@', "fb"))
    );
    let (mut p, said) = through_the_crate(&format!("{LINES}{base}"));
    let mut ends = Vec::new();
    for end in ["0", "1"] {
        let name = format!("f{end}");
        let text = decl.replace('@', &name).replace("oi", end);
        let serve: super::read::Serve = std::rc::Rc::new(crate::rec::serve::<super::Model>);
        let mut compile = |m: &mut super::Model, f: &Function<M>| {
            crate::tree::compile(m, f).map_err(|ended| match ended {
                Ended::Stopped(_) => "stopped".to_owned(),
                Ended::Refused(failed) => format!("refused: {}", failed.into_parts().0.name()),
            })
        };
        let instance = p.read(&text, &serve, &mut compile);
        ends.push(instance.map(|()| {
            if said.is_err() {
                return true; // no law is owed
            }
            let sigma = [(p.outer("oi").unwrap(), p.m.end(end == "1"))];
            let (ty, value) = (p.ty("fb").unwrap(), p.value("fb").unwrap());
            let (ty, value) = (
                ok(p.m.instance(ty, &sigma)),
                ok(p.m.instance(value, &sigma)),
            );
            let (its_ty, its_value) = (p.ty(&name).unwrap(), p.value(&name).unwrap());
            ok(judge::types_convert(&mut p.m, ty, its_ty)).is_ok()
                && ok(judge::converts(&mut p.m, value, its_value, its_ty)).is_ok()
        }));
    }
    (said, ends)
}

const KEPT: [Result<bool, String>; 2] = [Ok(true), Ok(true)];

#[test]
fn law_2_a_body_that_names_a_dimension_of_gamma() {
    let leaf = law_2_at_the_ends("@ : (b : Bool) → S¹\n@ true = loop oi\n@ false = base");
    assert_eq!(leaf, (Ok(()), KEPT.to_vec()));
    let under_a_cube =
        law_2_at_the_ends("@ : (x : S¹) (q : Qn) → ℕ\n@ base q = q oi\n@ (loop j) q = q oi");
    assert_eq!(under_a_cube, (Ok(()), KEPT.to_vec()));
    let with_a_call =
        law_2_at_the_ends("@ : (n : ℕ) (q : Qn) → ℕ\n@ zero q = q oi\n@ (suc n) q = @ n q");
    assert_eq!(with_a_call, (Ok(()), KEPT.to_vec()));
}

#[test]
fn law_2_a_parameter_and_an_index_that_compute_on_a_dimension_of_gamma() {
    let parameter =
        law_2_at_the_ends("@ : (p : Lp) → D2 (p oi) → ℕ\n@ p d0 = zero\n@ p d1 = suc zero");
    assert_eq!(parameter, (Ok(()), KEPT.to_vec()));
    let index = law_2_at_the_ends("@ : (q : Qn) (n : ℕ) (e : EE ℕ n (q oi)) → ℕ\n@ q n rf = zero");
    assert_eq!(index, (Ok(()), KEPT.to_vec()));
}

/// 2.2: `TB (p oi)`, p a path of Δ, has no head form, and at an end it is `Bool`: so the base is refused, and no law
/// is owed. (Four rules once passed on there, and a flip was drawn through each.)
#[test]
fn law_2_a_type_that_computes_on_a_dimension_of_gamma_is_refused_at_the_base() {
    let (base, ends) = law_2_at_the_ends(
        "@ : (p : Lp) (x : TB (p oi)) → ℕ\n@ p true = zero\n@ p false = suc zero",
    );
    assert_eq!(base, Err("refused: NotData".to_owned()));
    assert_eq!(ends, KEPT.to_vec());
}

/// 3.8: a hypothesis `[φ]` that the match would bring in is refused whether or not its face can
/// hold: here at an opening, with no split.
#[test]
fn law_2_a_hypothesis_among_the_binders_is_refused_at_the_base_and_at_both_ends() {
    let (base, ends) = law_2_at_the_ends("@ : (p : ℕ × ℕ) → [ oi = 0 ] → ℕ\n@ (a , b) = a");
    let refused = || "refused: NotDesigned".to_owned();
    assert_eq!(base, Err(refused()));
    assert_eq!(ends, vec![Err(refused()), Err(refused())]);
}

/// That the comparison above is no empty one: the base at `oi := 0` does NOT convert with the instance at 1.
#[test]
fn law_2s_comparison_can_say_no() {
    let decl = "@ : (q : Qn) (b : Bool) → ℕ\n@ q true = q oi\n@ q false = zero";
    let text = format!(
        "{LINES}mod _ (oi : 𝕀) where\n  {}\n{}\n",
        decl.replace('@', "fb").replace('\n', "\n  "),
        decl.replace('@', "f1").replace("oi", "1")
    );
    let (mut p, said) = through_the_crate(&text);
    assert_eq!(said, Ok(()));
    let (base, other, ty) = (
        p.value("fb").unwrap(),
        p.value("f1").unwrap(),
        p.ty("f1").unwrap(),
    );
    let oi = p.outer("oi").unwrap();
    for (end, same) in [(false, false), (true, true)] {
        let sigma = [(oi, p.m.end(end))];
        let at = ok(p.m.instance(base, &sigma));
        assert_eq!(ok(judge::converts(&mut p.m, at, other, ty)).is_ok(), same);
    }
}

// ---- cubical subtypes

#[test]
fn a_cubical_subtype_is_a_pretype_with_its_boundary() {
    let mut p = Prelude::new();
    let interval = p.m.interval();
    let (_, i) = p.m.outer("i", interval);
    let (zero_end, zero) = (p.m.end(false), p.zero_value());
    let at_0 = p.m.face_eq(i, zero_end);
    let sub = p.m.sub_value(p.nat, vec![(at_0, zero)]);
    assert!(matches!(
        ok(judge::type_head_or_none(&mut p.m, sub)).0,
        TypeHead::Subtype
    ));
    assert!(ok(p.m.sort(sub)).is_pretype());
    // a neutral element, taken out, is the boundary's value where the face holds
    let (_, y) = p.m.outer("y", sub);
    let y_term = ok(p.m.quote(y));
    let taken_out = ok(p.m.eval(&std::rc::Rc::new(super::Term::OutS(y_term))));
    assert_eq!(p.m.show(taken_out), "(out_s y)");
    assert!(ok(judge::converts(&mut p.m, taken_out, zero, p.nat)).is_err());
    p.m.scope(|m| {
        assert!(ok(m.assume(at_0)));
        assert!(ok(judge::converts(m, taken_out, zero, p.nat)).is_ok());
    });
    assert!(ok(judge::converts(&mut p.m, taken_out, zero, p.nat)).is_err());
}

/// Section 15 from text: an entry at a pretype stays (15.2, 15.3), a goal at one is no motive's (15.4), and no pattern
/// stands at one (15.5): the harness's R.18.3 fixtures of those names.
#[test]
fn section_15_from_text() {
    let said = |text: &str| through_the_crate(text).1;
    let refused = |variant: &str| Err(format!("refused: {variant}"));
    assert_eq!(
        said(
            "f : (i : 𝕀) (x : ℕ) (y : ℕ [ i = 0 ↦ x ]) → ℕ\nf i zero y = zero\nf i (suc n) y = zero"
        ),
        refused("StaysOver")
    );
    assert_eq!(
        said("f : (i : 𝕀) (p : ℕ × ℕ) (y : ℕ [ i = 0 ↦ p.0 ]) → ℕ\nf i (a , b) y = a"),
        refused("StaysOver")
    );
    assert_eq!(
        said("f : (i : 𝕀) → Bool → (ℕ [ i = 0 ↦ zero ])\nf i true = zero\nf i false = zero"),
        refused("GoalIsAPretype")
    );
    assert_eq!(
        said("f : (i : 𝕀) (y : ℕ [ i = 0 ↦ zero ]) → ℕ\nf i zero = zero\nf i (suc n) = n"),
        refused("PatternAtAPretype")
    );
    // an entry at a pretype that names nothing of what is split stays where it stands, and the match is admitted
    assert_eq!(
        said(
            "f : (i : 𝕀) (y : ℕ [ i = 0 ↦ zero ]) (b : Bool) → ℕ\nf i y true = y\nf i y false = zero"
        ),
        Ok(())
    );
}
