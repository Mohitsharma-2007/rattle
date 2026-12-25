// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Path constructors and faces (section 14).
//!
//! Section 14 adds to sections 3, 5, 7 and 11 one kind of entry, the cube ([`Cube`]), two premises,
//! one check, and one way of eliminating where every clause is absurd. This module has the code that
//! DECIDES and the check; the terms are [`crate::lower`]'s, whose `Π Ξ` binds a cube by its extension
//! type (14.3, section 14's `B`).
//!
//! | rule | here | called by |
//! |---|---|---|
//! | 14.2, the cube of a path constructor's case | [`case_cube`], [`apply_the_case_cube`] | `split::case` |
//! | 14.4 (a), a split inside a cube | [`out_of_the_cube`]; [`inside_a_cube`]; [`behind_a_cube`] | `tree::make` and `tree::with_its_recursion_node`; the latter and `split::premises`; `split::split` |
//! | 14.5, the face check | [`check`], and [`steps`] for the copies that a step's Ξ makes | whoever has bound a cube, or bound one again |
//! | 16.6 (b), what rests on an owed face check | [`stood_for`] | [`check`], [`check_each`], [`steps`] |
//! | 14.6, an absurd subtree | [`absurd_subtree`], [`applied`] | `tree::make` |
//!
//! Elsewhere: a cube's standing and the wall are positions ([`State::standing`],
//! [`State::wall_between`]; 14.4 (b) is asked in [`crate::unify`]); 14.7's "no path constructor" stands
//! in the guards of Refute and Heads; 14.8 and 11.3's pool are [`crate::rec`]'s; 15.2's premise is
//! [`judge::what_stays`]; 15.3's rider is `standing`'s second clause; 15.4's rider is
//! [`State::initial`]'s; 15.5 (a) is the tree's. 14.9's visits are the elaborator's: it joins them, and compares them
//! where two faces overlap, by its own rule for a system.

use crate::depend;
use crate::deriv::{Behind, NodeAt, Split, SplitForm, Step};
use crate::judge::{self, Formed};
use crate::lower;
use crate::sem::{
    Ask, Asked, At, Bound, Client, ConDecl, ExtAt, FaceKind, FieldDecl, Hint, Premise, Rule, Sem,
    Sort, SortOf, Subject, Tm, Typed, Types, V, Var,
};
use crate::state::{
    Cube, CubeOrigin, Entry, EquationAt, Face, Label, Role, Standing, State, Trail, Variable,
};
use crate::stop::{Asking, settle};
use crate::unify;

use crate::text::{Body, ClauseId, Function};
use crate::why::{Ended, EntryKind, FaceAt, Fault, Invariant, Made, Why, WhyEntry};

/// A value of type `B(entries ; …)`, applied to the entries (section 14's Notation): to a variable for a
/// variable; at ī, all together, for a cube, which B binds by its extension type.
fn apply_value_over<S: Sem>(s: &mut S, f: V<S>, entries: &[Entry<S::T>]) -> Ask<V<S>> {
    let mut value = f;
    for entry in entries {
        value = match entry {
            Entry::Variable(v) => s.apply(value, v.bound.value)?,
            Entry::Cube(c) => {
                let dims: Vec<V<S>> = c.dims.iter().map(|dim| dim.1).collect();
                s.ext_apply(value, &dims)?
            }
        };
    }
    Ok(value)
}

fn has_a_face<T: Types>(entry: &Entry<T>) -> bool {
    entry.as_cube().is_some_and(|cube| !cube.faces.is_empty())
}

/// Whether a cube with a face is among these entries: whether [`check_each`], or [`steps`] of a copy, may have something to ask,
/// and so will want the state at which the subtree beneath them begins.
pub fn any_has_a_face<T: Types>(entries: &[Entry<T>]) -> bool {
    entries.iter().any(has_a_face)
}

// ---------------------------------------------------------------------------------------------
// 14.2: a path constructor's case
// ---------------------------------------------------------------------------------------------

/// What [`case_cube`] reads off a path constructor's method type.
pub struct CaseCube<T: Types> {
    /// `(ī ; φₖ ↦ mₖᴰ)`. **The values are not yet applied:** each is mₖᴰ, at the type `family`.
    /// [`apply_the_case_cube`] makes them what the state holds.
    pub cube: Cube<T>,
    /// `P ū (c Δc ī)`: what the method's type is at ī, which is `B(Σ° q̄ Δ₂[x̂] ; G[x̂])`.
    pub family: T::V,
}

/// The cube of a path constructor's case (14.2). **The method's type is read, not built:** `rest` is
/// the eliminator's own type for c's method, at ps, the motive and the methods already emitted, after
/// c's fields and hypotheses. Its head form is `(ī : 𝕀) → P ū (c Δc ī) [ φₖ ↦ mₖᴰ ]`. The compiler never
/// makes an mₖᴰ.
///
/// The dimensions are made in the scope in which this is called, one for each of `hints`. The kind of
/// each face is the declaration's, fixed here, and a copy keeps it (14.1). They stand at no place yet.
pub fn case_cube<S: Sem>(
    s: &mut S,
    st: &State<S::T>,
    decl: &ConDecl<S::T>,
    rest: V<S>,
    hints: &[Hint<S::T>],
    rule: Rule,
    at: At<S>,
) -> Made<S, CaseCube<S::T>> {
    let about = [Typed::a_type(rest)];
    let broken = |s: &mut S| {
        let fault = Fault::StateBroken {
            invariant: Invariant::Telescope,
            state: st.told(),
        };
        st.refused(s, Why::Internal(fault), at)
    };
    let by = Asked::new(rule, Premise::TypeHead);
    match st.formed(s, rest, by, at, broken)?.0 {
        Formed::Ext { dims } if dims == decl.dims && dims == hints.len() => {}
        _ => return Err(broken(s).into()),
    }
    let opened = judge::opened(s, rest, hints);
    let (dims, ExtAt { family, faces }) = st.asked(opened, s, by, &about, at)?;
    if faces.len() != decl.faces.len() {
        return Err(broken(s).into());
    }
    let faces = faces
        .into_iter()
        .zip(&decl.faces)
        .map(|((face, value), kind)| Face {
            face,
            value,
            kind: *kind,
        })
        .collect();
    let places = vec![None; dims.len()];
    let cube = Cube {
        dims,
        faces,
        origin: CubeOrigin::Constructor(decl.con),
        copied_by: None,
        places,
        brought_in: None,
    };
    Ok(CaseCube { cube, family })
}

/// The state of a path constructor's case has `(ī ; φₖ ↦ mₖᴰ Σ° q̄ Δ₂)` (14.2): **the value at a face is
/// held applied** (3.3), to what the method binds after the cube, in the order in which it binds it.
/// `key` names the cube, which stands in Δ with its values as [`case_cube`] read them; the three lists
/// are what 5.2's change of state has made: Σ°, q̄, and Δ₂'s movable entries under their new binders.
pub fn apply_the_case_cube<S: Sem>(
    s: &mut S,
    st: &mut State<S::T>,
    key: Var<S>,
    copies: &[Entry<S::T>],
    equations: &[EquationAt<S::T>],
    after: &[Entry<S::T>],
) -> Ask<()> {
    let Some(Entry::Cube(cube)) = st.position(key).map(|p| &mut st.delta[p]) else {
        unreachable!("5.2's change of state has put the case's cube in Δ under `key`")
    };
    for face in &mut cube.faces {
        face.change(s, |s, value| {
            let mut value = apply_value_over(s, value, copies)?;
            for q in equations {
                value = s.apply(value, q.q.value)?;
            }
            apply_value_over(s, value, after)
        })?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// 14.4 (a)
// ---------------------------------------------------------------------------------------------

/// The position of the first cube with a face that is no neighbor's.
pub fn first_that_bars<T: Types>(entries: &[Entry<T>]) -> Option<usize> {
    let of_another_kind = |face: &Face<T>| !matches!(face.kind, FaceKind::Neighbor(_));
    let bars = |cube: &Cube<T>| cube.faces.iter().any(of_another_kind);
    entries.iter().position(|e| e.as_cube().is_some_and(bars))
}

/// Where a cube of Δ₁ has a face that is no neighbor's, x is moved in front of the first such cube, and with it the variables between the two on which
/// its type hangs, if the types of all of them live before the cube. A node on x then binds the cube again (14.3). If not, none is moved, and [`inside_a_cube`] refuses.
pub fn out_of_the_cube<S: Sem>(
    s: &mut S,
    st: &mut State<S::T>,
    x: Var<S>,
    at: At<S>,
) -> Made<S, ()> {
    let position = st.position(x).expect("x is live (3.4)");
    let Some(first) = first_that_bars(&st.delta[..position]) else {
        return Ok(());
    };
    let (kappa, by) = (
        st.delta[first].key(),
        Asked::new(Rule::InsideACube, Premise::Stays),
    );
    let between: Vec<Var<S>> = (st.delta[first..position].iter())
        .filter_map(|entry| Some(entry.as_variable()?.bound.var))
        .collect();
    let type_of = |st: &State<S::T>, y| st.variable(y).expect("a live variable").bound.ty;
    let ty = type_of(st, x);
    let hung_on = depend::those_it_hangs_on(s, st, Subject::Type(ty), between.clone(), &[]);
    let hung_on = st.asked(hung_on, s, by, &[Typed::a_type(ty)], at)?;
    let to_move = between.into_iter().filter(|y| hung_on.contains(y));
    // Each is asked with the earlier ones in front of the cube already, so they are moved in a copy, which counts if x is moved too.
    let mut there = st.copied(s);
    for (moved, y) in to_move.chain([x]).enumerate() {
        let ty = type_of(&there, y);
        let from_the_cube_on = judge::whole_from(&there, kappa);
        let lives = judge::type_lives_before(s, ty, kappa, by, &from_the_cube_on);
        let Ok(yes) = there.asked(lives, s, by, &[Typed::a_type(ty)], at)? else {
            return Ok(());
        };
        unify::put_the_witnesses(s, &mut there, at, &[y], &[yes], Client::LeftOut, by.rule)?;
        there.leaves_before(kappa, &[y]);
        let entry = (there.delta).remove(there.position(y).expect("it is live"));
        there.delta.insert(first + moved, entry);
    }
    *st = there;
    Ok(())
}

/// The premise that section 14 adds to 5.1's split of x.
///
/// **14.4 (a):** every face of every cube of Δ₁ is a neighbor's. At a face of another kind the value is
/// a variable applied, a composition or the goal's own boundary, and the emitted term there is an
/// eliminator stuck on x: 14.5 would refuse that term. It is asked once [`out_of_the_cube`] has done what it can; at a split
/// and an `ind` node [`behind_a_cube`] is asked, which can admit another term. It reads declarations and the origin of a cube, and its "no" only refuses. It is
/// not asked in an absurd subtree (14.6), and need not be told one: [`absurd_subtree`] has acted first,
/// and has left no face before x.
pub fn inside_a_cube<S: Sem>(s: &mut S, st: &State<S::T>, x: Var<S>, at: At<S>) -> Made<S, ()> {
    let position = st.position(x).expect("x is live (3.4)");
    let of_another_kind = st.delta[..position]
        .iter()
        .filter_map(Entry::as_cube)
        .flat_map(|cube| cube.faces.iter().map(move |face| (cube, face)))
        .find(|(_, face)| !matches!(face.kind, FaceKind::Neighbor(_)));
    if let Some((cube, face)) = of_another_kind {
        let why = Why::SplitInsideACube {
            x: st.told_of(x),
            cube: cube.origin,
            face: face.face,
            kind: face.kind,
        };
        return Err(st.refused(s, why, at).into());
    }
    Ok(())
}

/// Whether [`inside_a_cube`]'s no can be met by a term that goes into the cube's type ([`crate::lower::behind`]), and what it binds. None: x stands behind no such cube.
///
/// It can if x's type has no index (at an indexed type a `coe` does not compute at a constructor, though it be a constant line) and stands in no `mutual`
/// signature, it has no path constructor (there a `coe` comes to a composition), no constructor has a function to a recursive call where x is recursed on, x's type
/// names no variable between the cube and x, and nothing from the cube on stays (15.2). Every no only refuses.
pub fn behind_a_cube<S: Sem>(
    s: &mut S,
    st: &State<S::T>,
    x: Var<S>,
    (sort, indices, node): (Sort<S>, usize, Option<&NodeAt<S::T>>),
    at: At<S>,
) -> Made<S, Option<Behind<S::T>>> {
    let position = st.position(x).expect("x is live (3.4)");
    if first_that_bars(&st.delta[..position]).is_none() {
        return Ok(None);
    }
    // A cube before that one, whose faces are neighbors', is bound anew too: a neighbor's case can have moved x, and its eliminator does not convert with this one.
    let first = (st.delta[..position].iter().position(has_a_face)).expect("one that bars has one");
    let ty = st.variable(x).expect("a live variable").bound.ty;
    let about = [Typed::a_type(ty)];
    let by = Asked::new(Rule::InsideACube, Premise::Declared);
    let declared = st.asked(s.declared(sort, at), s, by, &about, at)?;
    let plain = |field: &FieldDecl| field.recursive.is_none_or(|it| it.binders == 0);
    let carries = |c: &ConDecl<S::T>| node.is_none() || c.fields.iter().all(plain);
    let stays = (first..st.delta.len()).any(|i| st.standing(i) == Standing::Stays);
    if indices > 0
        || declared.path_constructors
        || declared.mutual()
        || stays
        || !declared.cons.iter().all(carries)
    {
        return inside_a_cube(s, st, x, at).map(|()| None);
    }
    let before = &st.delta[first..position];
    let by = Asked::new(Rule::InsideACube, Premise::Stays);
    let variables = before.iter().filter(|entry| entry.as_cube().is_none());
    let variables = Vec::from_iter(variables.map(Entry::key));
    if let Some(first) = variables.first() {
        let others = st.delta.iter().map(Entry::key);
        let others = Vec::from_iter(others.filter(|y| !variables.contains(y)));
        let lives = judge::type_lives_before(s, ty, *first, by, &judge::all_but(st, &others));
        if st.asked(lives, s, by, &about, at)?.is_err() {
            return inside_a_cube(s, st, x, at).map(|()| None);
        }
    }
    // x is carried along each of the dimensions: whether its type varies along one is a question whose no an instance could turn. Not along the reach's, before
    // which x's parameters live (11.5, 1): each hypothesis is stated at every one of those.
    let reach = node.map_or(&[][..], |node| &node.reach);
    let cubes = before.iter().filter_map(Entry::as_cube);
    let cubes = cubes.filter(|cube| !reach.contains(&cube.dims[0].0));
    let along = cubes.flat_map(|c| c.dims.iter().map(|i| i.0)).collect();
    Ok(Some(Behind {
        before: before.to_vec(),
        along,
        head: Default::default(),
        methods: Default::default(),
    }))
}

/// What a case of a split behind a cube knows of its calls on a face of that cube: a hypothesis at a field l is there nₖ at x := l. Its type does not say so.
pub struct CallsBehind<'a, T: Types> {
    split: &'a Split<T>,
    /// Each hypothesis with its field.
    calls: Vec<(Bound<T>, Bound<T>)>,
}

impl<'a, T: Types> CallsBehind<'a, T> {
    /// Of the case with these fields, and hypotheses by the positions of theirs.
    pub fn new(
        split: &'a Split<T>,
        fields: &[Bound<T>],
        hypotheses: &[(usize, Bound<T>)],
    ) -> Option<Self> {
        let p = split.parts();
        let there = p.behind.is_some() && p.form == SplitForm::Ind;
        let calls = hypotheses.iter().map(|&(k, h)| (h, fields[k])).collect();
        (there && !hypotheses.is_empty()).then_some(CallsBehind { split, calls })
    }

    /// `body`, with what each hypothesis is on the `k`-th face of `cube`, which is assumed.
    fn on<S: Sem<T = T>>(
        &self,
        s: &mut S,
        (cube, k): (&Cube<T>, usize),
        mut body: Tm<S>,
    ) -> Ask<Tm<S>> {
        let p = self.split.parts();
        let before = p.behind.iter().flat_map(|behind| &behind.before);
        let as_it_stood = before
            .filter_map(Entry::as_cube)
            .find(|was| was.dims[0].0 == cube.dims[0].0);
        let Some(as_it_stood) = as_it_stood else {
            return Ok(body);
        };
        let xi = [&p.reach[..], &p.frame.xi].concat();
        for (h, l) in &self.calls {
            let demanded = as_it_stood.faces[k].value;
            let value = lower::value_over(s, &[(p.x.var, l.value)], &xi, demanded)?;
            let ty = s.quote_type(h.ty)?;
            body = s.let_in(h.var, ty, value, body);
        }
        Ok(body)
    }
}

/// A face that is not met beneath a call behind a cube ([`State::calls_behind`]): the text can be right all the same, since here nothing knows what the call is on the face. So the
/// refusal is 14.4's, of the argument that the call descends on.
fn unless_by_a_call<S: Sem>(
    s: &mut S,
    st: &State<S::T>,
    cube: &Cube<S::T>,
    ended: Ended<S::T, S::Here>,
) -> Ended<S::T, S::Here> {
    let of_another_kind = |face: &&Face<S::T>| !matches!(face.kind, FaceKind::Neighbor(_));
    match (
        st.calls_behind,
        cube.faces.iter().find(of_another_kind),
        ended,
    ) {
        (Some((x, at)), Some(face), Ended::Refused(failed)) if failed.is_a_face_not_met() => {
            let why = Why::SplitInsideACube {
                x,
                cube: cube.origin,
                face: face.face,
                kind: face.kind,
            };
            st.refused(s, why, at).into()
        }
        (_, _, ended) => ended,
    }
}

// ---------------------------------------------------------------------------------------------
// 14.5: the face check
// ---------------------------------------------------------------------------------------------

/// The face check (14.5). When the subtree beneath a cube, or beneath a copy of one, has been compiled
/// to `body`, then for each face `λ Δ'. body ≡ λ Δ'. nₖ` is asked, by conversion under φₖ.
///
/// `st` is the state at which that subtree BEGAN, and `cube` the cube as it stands there; `body` is
/// the subtree's term, at that state's G. The state holds nₖ applied, over the very binders of Δ' that
/// `body` is stated over, and those are alive here: so the question is asked applied, `body ≡ nₖ : G`,
/// which is what a type-directed conversion makes of the two λs. `at` is the span of the case's first
/// clause.
///
/// **It is owed at every cube and at every copy:** a path constructor's own cube (14.2); a goal's
/// boundary; a cube bound again by a split (14.3), by a recursion node, by an opening or by a step's Ξ
/// ([`steps`]). It leaves the state as it is. A "waits" makes the whole match wait (16.3). The kernel asks the same
/// again when it types the abstraction.
///
/// **What comes back is the term with which the tree goes on:** `body`, but in a sketch in which a face is owed
/// ([`stood_for`]).
pub fn check<S: Sem>(
    s: &mut S,
    st: &State<S::T>,
    cube: &Cube<S::T>,
    body: Tm<S>,
    at: At<S>,
) -> Made<S, Tm<S>> {
    let (met, owed) = s.the_faces_of_a_node(|s| check_one(s, st, cube, &body, None, at));
    met?;
    match owed {
        true => {
            let xi = from_the_cube_on(st, cube);
            stood_for(s, &st.label, &st.live(), &xi, st.goal, body, at)
        }
        false => Ok(body),
    }
}

/// Ξ for [`stood_for`]: `cube`, and every movable entry of the state after it, with a cube that has a face and stays (3.4, 3).
fn from_the_cube_on<T: Types>(st: &State<T>, cube: &Cube<T>) -> Vec<Entry<T>> {
    let position = (st.position(cube.dims[0].0))
        .expect("the cube stands in the state at which the subtree beneath it began");
    let after = st.movable_after(position, &[]);
    (st.delta[position..].iter().enumerate())
        .filter(|(i, entry)| *i == 0 || has_a_face(entry) || after.contains(&entry.key()))
        .map(|(_, entry)| entry.clone())
        .collect()
}

/// 16.6 (b): "What rests on an owed face check is stood for. Where a face of a cube is owed, the tree goes on beneath that
/// cube not with the subtree's term M but with `c @ ī`, c a stand-in at the cube's extension type, which `⟨ī⟩ M` solves
/// once every comparison that is owed for that cube has held."
///
/// `xi` is Ξ: the first cube of which a face is owed, and what the node binds after it; `goal` is G, and `body` M. Whoever
/// called will abstract what comes back over Ξ, at `B(Ξ ; G)`. M has the type G whatever its faces are; `λ Ξ. M` has `B(Ξ ; G)`
/// only if they are met, and it is a side of the face checks of every cube further out. `c Ξ` IS nₖ on φₖ, by the
/// boundary of c's type: so those sides are well typed. `above`: [`Sem::stands_for_what_is_owed`]'s.
fn stood_for<S: Sem>(
    s: &mut S,
    label: &Label<S::T>,
    above: &[Var<S>],
    xi: &[Entry<S::T>],
    goal: V<S>,
    body: Tm<S>,
    at: At<S>,
) -> Made<S, Tm<S>> {
    let emission = Asked::new(Rule::Face, Premise::Emission);
    let ty = lower::pi_over(s, Vec::new(), xi, goal);
    let ty = label.asked(ty, s, emission, &[], at)?;
    let whole = lower::lam_over(s, xi, body);
    let stand_in = s.stands_for_what_is_owed(whole, ty, (above, &label.trail), at);
    let stand_in = label.asked(stand_in, s, emission, &[], at)?;
    Ok(lower::apply_over(s, stand_in, Vec::new(), xi))
}

/// [`check`]'s questions, of one cube.
fn check_one<S: Sem>(
    s: &mut S,
    st: &State<S::T>,
    cube: &Cube<S::T>,
    body: &Tm<S>,
    calls: Option<&CallsBehind<'_, S::T>>,
    at: At<S>,
) -> Made<S, ()> {
    // `Δc⁺ , ī`, for a refusal: the fields and hypotheses of the case in hand, and the cube.
    let of_the_case = |entry: &&Entry<S::T>| match (entry.as_variable().map(|v| &v.role), &st.case)
    {
        (Some(Role::Field { .. }), Some(_)) => true,
        (Some(Role::Hypothesis { node, .. }), Some(case)) => *node == case.node,
        _ => entry.binds(cube.dims[0].0),
    };
    let entries = || {
        st.delta
            .iter()
            .filter(of_the_case)
            .map(|e| st.tell(e))
            .collect()
    };
    // (With the state in hand a refusal is told among Δ's own binders.)
    let made = met(s, &st.label, st.goal, (cube, calls), body, entries, at);
    made.map_err(|ended| match unless_by_a_call(s, st, cube, ended) {
        Ended::Refused(failed) => Ended::Refused(st.told_here(failed)),
        stopped @ Ended::Stopped(_) => stopped,
    })
}

/// [`check`] of each cube with a face among `bound`, the entries that whoever calls has just bound or bound again,
/// once the subtree beneath them has been compiled to `body`. `start` is the state at which that subtree began,
/// in which they all stand; `at` is the text by which a refusal is placed. Every face is asked of `body` itself, which
/// has the goal's type whatever its faces are. What comes back is the term with which the tree goes on, as from [`check`]:
/// where a face is owed, what stands for `body` from the first of those cubes on.
pub fn check_each<S: Sem>(
    s: &mut S,
    start: &State<S::T>,
    bound: &[Entry<S::T>],
    body: Tm<S>,
    at: At<S>,
) -> Made<S, Tm<S>> {
    check_each_knowing(s, start, bound, body, None, at)
}

/// [`check_each`], in the case of a split behind some of those cubes.
pub fn check_each_knowing<S: Sem>(
    s: &mut S,
    start: &State<S::T>,
    bound: &[Entry<S::T>],
    body: Tm<S>,
    calls: Option<&CallsBehind<'_, S::T>>,
    at: At<S>,
) -> Made<S, Tm<S>> {
    let cubes: Vec<&Cube<S::T>> = (bound.iter().filter(|entry| has_a_face(entry)))
        .map(|entry| {
            (start.position(entry.key()))
                .and_then(|position| start.delta[position].as_cube())
                .expect("the cube stands in the state at which the subtree beneath it began")
        })
        .collect();
    let (met, owed) = s.the_faces_of_a_node(|s| {
        (cubes.iter()).try_for_each(|cube| check_one(s, start, cube, &body, calls, at))
    });
    met?;
    match (owed, cubes.first()) {
        (true, Some(first)) => {
            let xi = from_the_cube_on(start, first);
            stood_for(s, &start.label, &start.live(), &xi, start.goal, body, at)
        }
        _ => Ok(body),
    }
}

/// [`check`], of a cube, a goal and a label from wherever they come.
fn met<S: Sem>(
    s: &mut S,
    label: &Label<S::T>,
    goal: V<S>,
    (cube, calls): (&Cube<S::T>, Option<&CallsBehind<'_, S::T>>),
    body: &Tm<S>,
    entries: impl Fn() -> Vec<WhyEntry<S::T>>,
    at: At<S>,
) -> Made<S, ()> {
    let by = Asked::new(Rule::Face, Premise::Conversion);
    for (k, face) in cube.faces.iter().enumerate() {
        let demanded = Typed {
            value: face.value,
            ty: goal,
        };
        let answer = s.scope(|s| {
            // A face that cannot hold here owes nothing: nothing is asked under it.
            if !s.assume(face.face)? {
                return Ok(None);
            }
            let value = match calls {
                Some(calls) => {
                    let body = calls.on(s, (cube, k), body.clone())?;
                    s.eval(&body)?
                }
                None => s.eval(body)?,
            };
            // The body's value first, being the text's (19.3).
            match judge::converts(s, value, face.value, goal) {
                Ok(answer) => Ok(answer.err()),
                // 16.6 (b): in a declaration in whose text a hole is written, a face check that waits is noted as owed,
                // and the tree goes on; but where the two differ whatever fills the hole, the face is not met. Which
                // it is, is the implementation's to say.
                Err(stop) => {
                    judge::a_face_check_stopped(s, stop, face.face, value, face.value, goal, at)
                }
            }
        });
        let asking = || Asking {
            under: Some(face.face),
            ..Asking::of(by, vec![demanded])
        };
        if let Some(differs) = settle(answer, s, asking, label, at)? {
            let why = Why::FaceNotMet {
                at: FaceAt {
                    cube: cube.origin,
                    copy_of: cube.copied_by,
                    face: face.face,
                    kind: face.kind,
                },
                differs,
                entries: entries(),
            };
            return Err(label.refused(s, why, at).into());
        }
    }
    Ok(())
}

/// The steps wrapped round *rest*, the last step innermost, as [`lower::steps()`] wraps them; and of
/// every copy of a cube that a step's Ξ has made, the face check (14.5: "The same is asked of every
/// copy: of a cube bound again … by a step's Ξ, when the subtree beneath the copy has been compiled to
/// M, at the copy's own dimensions").
///
/// The subtree beneath the copies of step k is the term of the state that step k leaves: the later
/// steps round *rest*. Its goal is the goal before step k + 1, and after the last step the goal that
/// comes with `rest`. `rest` is `None` exactly where the last step refutes; a step that refutes binds
/// nothing again, and owes nothing: its term stands at `B(Ξ ; G)`, applied to Ξ, and IS nₖ on a face.
///
/// `before`: the state before the first step. Its live binders all stand above the steps' term, and a refusal is told among them ([`bound_again_by`]).
/// It is read only where a step has bound a cube with a face again, so whoever calls may give none where that state holds no such cube. With it comes the trail after the last step,
/// by which a refusal at that step shows a hypothesis as its call.
pub fn steps<S: Sem>(
    s: &mut S,
    label: &Label<S::T>,
    before: Option<(&State<S::T>, &Trail<S::T>)>,
    steps: &[Step<S::T>],
    rest: Option<(Tm<S>, V<S>)>,
    at: At<S>,
) -> Made<S, Tm<S>> {
    let emission = Asked::new(Rule::Lowering, Premise::Emission);
    let (mut term, mut goal) = match rest {
        Some((term, goal)) => (Some(term), Some(goal)),
        None => (None, None),
    };
    for (k, step) in steps.iter().enumerate().rev() {
        if let (Some(body), Some(goal)) = (term.take(), goal) {
            let rebound = step.rebound();
            let (all_met, owed) = s.the_faces_of_a_node(|s| {
                (rebound.iter().filter_map(Entry::as_cube)).try_for_each(|copy| {
                    let entries = || {
                        vec![WhyEntry {
                            var: copy.dims[0].0,
                            slot: label.slot_of(copy.dims[0].0),
                            ty: None,
                            kind: EntryKind::Cube,
                        }]
                    };
                    let made = met(s, label, goal, (copy, None), &body, entries, at);
                    made.map_err(|ended| match before {
                        Some((before, _)) => unless_by_a_call(s, before, copy, ended),
                        None => ended,
                    })
                })
            });
            all_met.map_err(|ended| match (ended, before) {
                (Ended::Refused(failed), Some((before, trail))) => {
                    let mut now = bound_again_by(before, &steps[..=k]);
                    if k + 1 == steps.len() {
                        now.label.trail.clone_from(trail);
                    }
                    Ended::Refused(now.told_here(failed))
                }
                (ended, _) => ended,
            })?;
            // (16.6 (b): from the first copy with a face on)
            term = Some(match (owed, rebound.iter().position(has_a_face)) {
                (true, Some(first)) => {
                    // (above the subtree of step k: what stood above the steps, and what the steps up to k have bound again)
                    let again = steps[..=k].iter().flat_map(|step| step.rebound());
                    let above: Vec<Var<S>> = (before.iter().flat_map(|before| before.0.live()))
                        .chain(again.flat_map(|entry| entry.binders()))
                        .collect();
                    stood_for(s, label, &above, &rebound[first..], goal, body, at)?
                }
                _ => body,
            });
        }
        let wrapped = lower::step(s, step, term, at);
        term = Some(label.asked(wrapped, s, emission, &[], at)?);
        goal = Some(step.frame().goal);
    }
    Ok(term.expect("no step and no rest: a case that is neither refuted nor has a subtree (5.3)"))
}

/// `before`, with each entry that `steps` have bound again under its newest binder. For a refusal's words alone, so that they call a variable as the text does. A variable that a
/// step has solved stays if it stands in the patterns, since the refusal's label, which is `before`'s, shows it; an equation that a step has used goes. Nothing else that the steps did is in it.
fn bound_again_by<T: Types>(before: &State<T>, steps: &[Step<T>]) -> State<T> {
    let mut now = before.clone();
    for step in steps {
        let again = &step.frame().xi;
        let used = |v: &Variable<T>| matches!(v.role, Role::Equation(_));
        (now.delta).retain(|entry| {
            !again.iter().any(|old| old.key() == entry.key())
                && !entry.as_variable().is_some_and(used)
        });
        if let Step::Solution(solution) = step {
            let gone = |v: &Variable<T>| v.bound.var == solution.parts().w && v.place.is_none();
            (now.delta).retain(|entry| !entry.as_variable().is_some_and(gone));
        }
        now.delta.extend(step.rebound().iter().cloned());
    }
    now
}

// ---------------------------------------------------------------------------------------------
// 14.6: an absurd subtree eliminates into the cubes' type
// ---------------------------------------------------------------------------------------------

/// That an absurd subtree is compiled at `T = B(κ Δ' ; G)` (14.6): what its term is applied to.
pub struct IntoTheCubes<T: Types> {
    /// κ and the movable entries of Δ', as they stood where the subtree began.
    applied_to: Vec<Entry<T>>,
}

/// 14.6. To be called at a node that splits x, before anything else is made of the node, a recursion
/// node above it too. `alive` are the clauses alive there.
///
/// A subtree is *absurd* if every leaf of it is an absurd clause (4.8: the clause's whole body is
/// `elim y [ ]`), which is read from the text: every clause alive at its root is one.
///
/// Let κ be the first cube WITH A FACE that stands before x. If there is none, 14.3 serves AT THIS SPLIT,
/// and `None` comes back: the split binds again the cubes after x, and the rule is asked anew at each split
/// beneath, where a copy stands before the split variable, not once at the first split of the maximal absurd subtree.
/// (`u (merid true i) z = elim z [ ]`, `u (merid false i) z = elim z [ ]` first splits the field, which stands before
/// the cube; the term that then splits z at the plain goal beneath the copy is refused by the kernel, and the one that
/// goes into the copy's type is admitted.) It does not act twice on one cube,
/// since it leaves no face behind. Otherwise, *premise:* the type of each entry after κ that stays lives before κ (15.2).
/// The state comes back with the goal `T = B(κ Δ' ; G)`: the outermost cube's extension type over the
/// entries after it, cube within cube, as Δ stands. The subtree is compiled there by the ordinary
/// rules, and [`applied`] applies its term to κ Δ'. A stuck eliminator with no method that computes
/// cannot become a neighbor's value; at type T, applied at ī, it IS nₖ on φₖ, by the boundary rule.
///
/// **In the state that comes back the cubes from κ on have no face.** T has taken the faces with their
/// values; those values stand at G, and nothing of type T is owed on a face.
pub fn absurd_subtree<S: Sem>(
    s: &mut S,
    f: &Function<S::T>,
    st: &mut State<S::T>,
    alive: &[ClauseId],
    x: Var<S>,
    at: At<S>,
) -> Made<S, Option<IntoTheCubes<S::T>>> {
    const RULE: Rule = Rule::AbsurdSubtree;
    let is_absurd = |id: &ClauseId| {
        f.clauses
            .iter()
            .any(|c| c.id == *id && matches!(c.body, Body::ElimOfNoCase(_)))
    };
    if !alive.iter().all(is_absurd) {
        return Ok(None);
    }
    let position = st.position(x).expect("x is live (3.4)");
    let Some(first) = st.delta[..position].iter().position(has_a_face) else {
        return Ok(None);
    };
    let kappa = st.delta[first].key();

    let by = Asked::new(RULE, Premise::Stays);
    let from = st.copy_from(kappa, None, &[]);
    let stays = judge::what_stays(s, st, kappa, by, &from);
    if let Err((entry, no)) = st.asked(stays, s, by, &[], at)? {
        let why = Why::StaysOver {
            entry: st.told_of(entry.var),
            not_before: Box::new(no.told(st)),
        };
        return Err(st.refused(s, why, at).into());
    }
    let by = Asked::new(RULE, Premise::GoalSort);
    let sort = s.sort(st.goal);
    if let SortOf::Pretype = st.asked(sort, s, by, &[Typed::a_type(st.goal)], at)? {
        let why = Why::GoalIsAPretype {
            goal: st.goal,
            node: by,
        };
        return Err(st.refused(s, why, at).into());
    }

    let mut keys = vec![kappa];
    keys.extend(st.movable_after(first, &[]));
    let applied_to = st.entries(&keys);
    let goal = st.goal;
    let ty = lower::pi_over(s, Vec::new(), &applied_to, goal).and_then(|ty| s.eval(&ty));
    let by = Asked::new(RULE, Premise::Emission);
    st.goal = st.asked(ty, s, by, &[Typed::a_type(goal)], at)?;
    for entry in &mut st.delta[first..] {
        if let Entry::Cube(cube) = entry {
            cube.faces.clear();
        }
    }
    Ok(Some(IntoTheCubes { applied_to }))
}

/// 14.6's `M κ Δ'`: the absurd subtree's term, applied to the entries present where the subtree began.
/// T binds each cube by its extension type, so a cube's dimensions go in one application of that kind.
pub fn applied<S: Sem>(s: &mut S, into: &IntoTheCubes<S::T>, m: Tm<S>) -> Tm<S> {
    lower::apply_over(s, m, Vec::new(), &into.applied_to)
}

#[cfg(test)]
mod behind;
#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod laws;
#[cfg(test)]
mod moves;
