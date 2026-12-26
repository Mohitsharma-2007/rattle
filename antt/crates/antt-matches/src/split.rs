// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The rule for a split (section 5).
//!
//! One rule serves every split of a function's tree, indexed or not (10.1), an absurd split (4.8) and an
//! `ind` node (11.6) among them. [`split`] asks 5.1's premises and makes the node's record; [`case`] makes
//! each case's state (5.2) and has its equations taken; [`begin`] is the part of 5.2 that 11.7's state
//! shares. The terms are [`crate::lower`]'s.
//!
//! What sections 14 and 15 add is decided in [`crate::faces`], and called from here: 14.4 (a) among the
//! premises; a path constructor's cube (14.2); the face check (14.5) of that cube, of every cube that the
//! split has bound again, and of every cube that a step's Ξ has.

use std::rc::Rc;

use crate::deriv::{
    Behind, CaseStart, DataHead, Frame, NodeAt, Outcome, Split, SplitForm, SplitParts, Taken,
};
use crate::faces;
use crate::judge::{self, Elements, Formed, Head};
use crate::lower::{self, carry};
use crate::rec::at_or_beneath;
use crate::rec::descent::{Written, field_of_a_pattern};
use crate::sem::{
    Ask, Asked, At, Bound, Con, Copied, Declared, Dom, ElimHead, FaceKind, Hint, Lv, Premise, Rule,
    SegEntry, Sem, SortOf, Tm, Typed, Types, V, Var,
};
use crate::state::{
    CaseInHand, Cube, Entry, Equation, EquationAt, Face, FieldNow, InAStep, Label, NodeKind,
    NodeRecord, Part, Parts, Present, Recursion, Role, Slot, Standing, State, TargetPlace,
    Variable,
};

use crate::text::{Function, Pat, PatPlace, PatStep, PatVar, Pool, Unserved};
use crate::tree::{self, Alive};
use crate::unify;
use crate::why::{Ended, HeadKind, Invariant, Made, Why};

const EMISSION: Asked = Asked {
    rule: Rule::Lowering,
    premise: Premise::Emission,
};

/// The split of x (5.1): plain, absurd (4.8: `alive` is empty) or `ind` (11.6: `node` is there). It asks
/// 5.1's premises in their order, records the node (3.5), makes the [`Split`] and its motive
/// ([`crate::lower::motive`]), compiles the cases in the declaration's order by [`case`], each with the
/// earlier methods in hand (9.4), and emits by [`crate::lower::split`].
///
/// `at` is the span of the pattern that asked for the split; at an absurd split, of the clause. At an
/// `ind` node 11.5's premises have been asked by [`crate::rec::place`], and `node` holds their yeses; at any
/// other split 15.2's premise is asked here, of x.
pub fn split<S: Sem>(
    s: &mut S,
    f: &Function<S::T>,
    mut st: State<S::T>,
    x: Var<S>,
    at: At<S>,
    node: Option<NodeAt<S::T>>,
    alive: Vec<Alive<S::T>>,
    mut unserved: Unserved,
) -> Made<S, Tm<S>> {
    let rule = match &node {
        Some(_) => Rule::Ind,
        None if alive.is_empty() => Rule::AbsurdSplit,
        None => Rule::Split,
    };
    let at_the_root = st.root_bound_from.take();
    let in_a_step = st.step_names.take();
    let alone = node.is_none() && in_a_step.is_none() && unserved.pools.is_empty();
    let (mut split, declared) = premises_at(s, &mut st, x, at, node, rule, true)?;
    if alone && split.parts().behind.is_none() && !declared.path_constructors {
        let kept = kept_at(&st, &split);
        split = split.keeping(kept);
    }
    if let Some(behind) = &split.parts().behind {
        let head = lower::behind::motive(s, &split, behind);
        _ = (behind.head).set(st.asked(head, s, EMISSION, &[], at)?);
    }
    let head = st.asked(lower::motive(s, &split), s, EMISSION, &[], at)?;
    if declared.path_constructors {
        // 11.3, "Beneath a split at a higher inductive type": what is left in all the cases together.
        unserved.pools.push(Pool {
            node: split.parts().node.0,
            calls: unserved.own.clone(),
        });
    }

    let mut methods = Vec::with_capacity(declared.cons.len());
    #[cfg(antt_second_reading)]
    crate::flip::last_case_first(
        s,
        (f, &st),
        (&split, &head, &declared),
        (rule, at),
        (&alive, &unserved),
        &mut methods,
    )?;
    for con in methods.len()..declared.cons.len() {
        let here = Case {
            split: &split,
            head: &head,
            declared: &declared,
            con,
            earlier: &methods,
            rule,
            at,
        };
        let in_the_case = st.copied(s);
        match case(s, f, in_the_case, here, &alive, &unserved) {
            // Only to word the refusal, in the second run of a refused declaration (18.2): a case that is refused as missing (4.8)
            // has refused the match, and its refusal is what this split gives back. First the cases after it are gone
            // through, so that the refusal can list every clause that is wanted.
            Err(Ended::Refused(failed))
                if failed.is_a_missing_case() && !declared.path_constructors && s.seeking() =>
            {
                let so_far = Case {
                    split: &split,
                    head: &head,
                    declared: &declared,
                    con,
                    earlier: &methods,
                    rule,
                    at,
                };
                s.apart(|s| {
                    s.reading_no_body(|s| {
                        s.scope(|s| the_later_cases(s, f, &st, so_far, &alive, &unserved));
                    });
                });
                return Err(failed.into());
            }
            method => methods.push(method?),
        }
    }
    if let Some(behind) = &split.parts().behind {
        let mut own = behind.methods.take();
        own.sort_by_key(|it| it.0);
        let head = behind.head.get().expect("made above");
        let own = own.into_iter().map(|it| it.1).collect();
        return Ok(lower::behind::split(s, &split, behind, head, own));
    }
    let from = lower::bound_beneath_the_eliminator(&split, &st.delta);
    let term = match (from, at_the_root, in_a_step) {
        (Some(from), Some(bound_from), _) => {
            bound_from.set(from);
            lower::split_at_the_root(s, &split, &head, methods, &st.delta[from..])
        }
        (Some(_), None, Some(InAStep::Above(y, named))) if y == x => {
            lower::split_in_a_step(s, &split, head, methods, &named)
        }
        (_, None, Some(InAStep::AdmittedOnce))
            if let Some(outside) = not_bound_again(&split, &st.delta) =>
        {
            let named = lower::named_at_the_root(s, &split, &head, &[]);
            let (e, ty, applied) = st.asked(named, s, EMISSION, &[], at)?;
            let itself = s.var(e);
            let eliminator = s.let_eliminator(e, ty.clone(), &head, methods, itself);
            let once = admitted_once(s, &st.label, &outside, eliminator, ty.clone(), at)?;
            let once = at_its_binders(s, once, &outside);
            Ok(s.let_in(e, ty, once, applied))
        }
        _ => lower::split(s, &split, &head, methods),
    };
    Ok(st.asked(term, s, EMISSION, &[], at)?)
}

/// K of 5.4. For each record in one of whose fields x lies: its other fields in Δ₂ whose types can name neither x nor what is bound again. It reads declarations, places and positions.
fn kept_at<T: Types>(st: &State<T>, split: &Split<T>) -> Vec<T::Var> {
    let p = split.parts();
    let mut kept = Vec::new();
    let place = st.variable(p.x.var).and_then(|x| x.place.as_ref());
    let Some(place) = place.filter(|_| p.frame.xi.iter().all(|e| e.as_cube().is_none())) else {
        return kept;
    };
    let at_x = st.position(p.x.var).expect("x is live");
    for node in &st.nodes {
        let NodeKind::Opening(Some(fields)) = &node.kind else {
            continue;
        };
        let (Parts::Tuple(slots, _), Some(PatStep::Tuple(j, _))) = (
            &st.label.row(fields.slot).parts,
            (place.path.get(fields.place.path.len()))
                .filter(|_| at_or_beneath(place, &fields.place)),
        ) else {
            continue;
        };
        // (The parameters name what stood before the record. If all of that stands as it stood, nothing has been put for it. No cube is bound again here.)
        let before = node.telescope.iter().filter(|it| it.part == Part::Before);
        let before_x = |y| st.delta[..at_x].iter().any(|e| e.binds(y));
        let parameters_stand = { before }.all(|it| it.cube.is_some() || before_x(it.was));
        // by field: its variable, if its type names nothing that is bound again
        let mut clear: Vec<Option<T::Var>> = Vec::with_capacity(slots.len());
        for (k, rests) in fields.rest_on.iter().enumerate() {
            let row = st.label.row(slots[k]);
            let whole = row.own.filter(|_| matches!(row.parts, Parts::Whole));
            let whole = whole.filter(|y| k != *j && st.position(*y).is_some());
            clear.push(whole.filter(|y| {
                before_x(*y)
                    || ((parameters_stand || !rests.on_parameters)
                        && rests.on_fields.iter().all(|d| clear[*d].is_some()))
            }));
        }
        kept.extend(clear.into_iter().flatten().filter(|y| !before_x(*y)));
    }
    kept
}

/// The entries of `delta` that the node does not bind again, if each is a variable.
pub(crate) fn not_bound_again<T: Types>(
    split: &Split<T>,
    delta: &[Entry<T>],
) -> Option<Vec<SegEntry<T>>> {
    let p = split.parts();
    let again = |e: &Entry<T>| {
        e.binds(p.x.var) || (p.reach.iter().chain(&p.frame.xi)).any(|x| x.key() == e.key())
    };
    (delta.iter().filter(|e| !again(e)))
        .map(|e| Some(SegEntry::Variable(e.as_variable()?.bound)))
        .collect()
}

/// For a refusal's words alone ([`split`]): `failed` is a case that was refused as missing, with the methods before it. The cases
/// after it are compiled, and what is missing in them tells itself from inside ([`Sem::is_missing`]); nothing else comes of
/// them, and nothing comes out. It runs apart ([`Sem::apart`]), in a scope of its own, and no clause's body is read in it
/// ([`Sem::reading_no_body`]).
///
/// A method's type is read at its place among the methods (9.4, [`Sem::method_type`]), so for each case that gave no method a
/// variable of that method's type stands in. No later type looks into it: the data type has no path constructor.
fn the_later_cases<S: Sem>(
    s: &mut S,
    f: &Function<S::T>,
    st: &State<S::T>,
    failed: Case<'_, S::T>,
    alive: &[Alive<S::T>],
    unserved: &Unserved,
) {
    // (it goes down into the cases, which can come here again)
    s.probe_stack();
    // (every missing case beneath reads the whole label, so it is brought up to date once, here)
    let mut st = st.clone();
    for slot in st.label.in_order() {
        if st.label.brought_up(s, slot).is_err() {
            return;
        }
    }
    let mut methods = failed.earlier.to_vec();
    let mut wanting = true;
    for con in failed.con..failed.declared.cons.len() {
        if !wanting {
            let here = Case {
                con,
                earlier: &methods,
                ..failed
            };
            match case(s, f, st.clone(), here, alive, unserved) {
                Ok(method) => methods.push(method),
                Err(Ended::Refused(_)) => wanting = true,
                Err(Ended::Stopped(_)) => return,
            }
        }
        if std::mem::take(&mut wanting) {
            let c = failed.declared.cons[con].con;
            let Ok(ty) = s.method_type(c, failed.head, &methods) else {
                return;
            };
            let stands_in = Bound::fresh(s, ty, Hint::Nothing);
            methods.push(s.var(stands_in.var));
        }
    }
}

/// `λ over. term`, at `Π over. ty`, handed over to be admitted once ([`Sem::shared`]): what comes back is what is named
/// wherever the term is wanted. `term` and `ty` name nothing that this crate has bound but `over`.
pub(crate) fn admitted_once<S: Sem>(
    s: &mut S,
    label: &Label<S::T>,
    over: &[SegEntry<S::T>],
    term: Tm<S>,
    mut ty: Tm<S>,
    at: At<S>,
) -> Made<S, Tm<S>> {
    for entry in over.iter().rev() {
        ty = match entry {
            SegEntry::Variable(x) => {
                label.asked(lower::pi_all(s, &[*x], ty), s, EMISSION, &[], at)?
            }
            SegEntry::Cube(dims) => dims.iter().rev().fold(ty, |ty, i| s.pi_dim(i.0, ty)),
        };
    }
    let closed = lower::lam_all(s, binders_of(over).into_iter(), term);
    let reference = s.shared(closed, ty);
    Ok(label.asked(reference, s, EMISSION, &[], at)?)
}

/// `P ȳ y'`, as a term with no β-redex: a motive may be a λ, which the kernel checks and does not infer, so it cannot
/// stand at the head of an application. It is evaluated, applied, and read back.
pub(crate) fn motive_at<S: Sem>(s: &mut S, motive: &Tm<S>, binders: &[Bound<S::T>]) -> Ask<Tm<S>> {
    let mut at_them = s.eval(motive)?;
    for x in binders {
        at_them = s.apply(at_them, x.value)?;
    }
    s.quote_type(at_them)
}

/// What [`admitted_once`] gave, under `over`'s own binders.
pub(crate) fn at_its_binders<S: Sem>(
    s: &mut S,
    reference: Tm<S>,
    over: &[SegEntry<S::T>],
) -> Tm<S> {
    let binders = binders_of(over).into_iter().map(|x| s.var(x)).collect();
    lower::apply(s, reference, binders)
}

/// The binders of `entries`, one for each dimension of a cube.
pub(crate) fn binders_of<T: Types>(entries: &[SegEntry<T>]) -> Vec<T::Var> {
    (entries.iter())
        .flat_map(|entry| match entry {
            SegEntry::Variable(x) => vec![x.var],
            SegEntry::Cube(dims) => dims.iter().map(|i| i.0).collect(),
        })
        .collect()
}

/// `head`'s motive, admitted once at `Π ȳ (x' : X ps ȳ). Type κ`; under `over`'s binders.
pub(crate) fn motive_admitted_once<S: Sem>(
    s: &mut S,
    label: &Label<S::T>,
    split: &Split<S::T>,
    head: &ElimHead<S::T>,
    over: &[SegEntry<S::T>],
    at: At<S>,
) -> Made<S, Tm<S>> {
    let ty = s.scope(|s| {
        let (ys, scrutinee) = lower::indices_and_scrutinee(s, split)?;
        let binders: Vec<Bound<S::T>> = ys.into_iter().chain([scrutinee]).collect();
        let universe = s.universe(head.motive_level);
        lower::pi_all(s, &binders, universe)
    });
    let ty = label.asked(ty, s, EMISSION, &[], at)?;
    let motive = admitted_once(s, label, over, head.motive.clone(), ty, at)?;
    Ok(at_its_binders(s, motive, over))
}

/// 5.1's premises on the state, in their order, and the node's record (3.5). `st` is the state at the
/// node; it comes back with the node recorded, and with the type of each entry that stays as its witness
/// (15.2). x is still in it.
pub fn premises<S: Sem>(
    s: &mut S,
    st: &mut State<S::T>,
    x: Var<S>,
    at: At<S>,
    node: Option<NodeAt<S::T>>,
    rule: Rule,
) -> Made<S, (Split<S::T>, Rc<Declared<S::T>>)> {
    premises_at(s, st, x, at, node, rule, false)
}

/// [`premises`]; `behind`: whether x may stand behind a cube with a face that is no neighbor's ([`faces::behind_a_cube`]).
fn premises_at<S: Sem>(
    s: &mut S,
    st: &mut State<S::T>,
    x: Var<S>,
    at: At<S>,
    node: Option<NodeAt<S::T>>,
    rule: Rule,
    behind: bool,
) -> Made<S, (Split<S::T>, Rc<Declared<S::T>>)> {
    let position = st.position(x).expect("4.5 and 4.8 name a live variable");
    let variable = st
        .variable(x)
        .expect("x is a variable, no dimension")
        .clone();
    let bound = variable.bound;

    // T has head form X {ℓ̄} ps ē. A data type is a Kan type, and x's entry has its level.
    let by = Asked::new(rule, Premise::TypeHead);
    let not_data = |s: &mut S, st: &State<S::T>, head| {
        let why = Why::NotData {
            x: Some(st.tell(&st.delta[position])),
            scrutinee: bound.typed(),
            pattern: at,
            head,
        };
        st.refused(s, why, at)
    };
    let (head, _) = st.formed(s, bound.ty, by, at, |s| not_data(s, st, HeadKind::Stuck))?;
    let kind = HeadKind::from(&head);
    let (
        Formed::Data {
            sort,
            levels,
            ps,
            indices,
        },
        SortOf::Kan(level),
    ) = (head, variable.sort)
    else {
        return Err(not_data(s, st, kind).into());
    };

    // G is a Kan type.
    let by = Asked::new(rule, Premise::GoalSort);
    let goal = Typed {
        value: st.goal,
        ty: st.goal,
    };
    let SortOf::Kan(goal_level) = st.asked(s.sort(st.goal), s, by, &[goal], at)? else {
        let why = Why::GoalIsAPretype {
            goal: st.goal,
            node: by,
        };
        return Err(st.refused(s, why, at).into());
    };

    // Every face of every cube of Δ₁ is a neighbor's, or the term can go into the cube's type (14.4 (a)).
    let behind = match behind {
        true => faces::behind_a_cube(s, st, x, (sort, indices.len(), node.as_ref()), at)?,
        false => faces::inside_a_cube(s, st, x, at).map(|()| None)?,
    };

    // The type of every variable of Δ₂ that stays lives before x; before e₀ at a node with a reach.
    let (form, reach, serves, stays, parameters, block, pinned) = match node {
        Some(node) => (
            SplitForm::Ind,
            node.reach,
            node.serves,
            node.stays,
            node.parameters,
            node.block,
            node.pinned,
        ),
        None => {
            let by = Asked::new(rule, Premise::Stays);
            let from = st.copy_from(x, None, &[]);
            let stays = judge::what_stays(s, st, x, by, &from);
            match st.asked(stays, s, by, &[], at)? {
                Ok(stays) => (
                    SplitForm::Plain,
                    Vec::new(),
                    Vec::new(),
                    stays,
                    Vec::new(),
                    None,
                    Vec::new(),
                ),
                Err((entry, no)) => {
                    let why = Why::StaysOver {
                        entry: st.told_of(entry.var),
                        not_before: Box::new(no.told(st)),
                    };
                    return Err(st.refused(s, why, at).into());
                }
            }
        }
    };
    // What stays keeps its binder, and x and Δ₂'s old binders leave: its type is put in the state as its
    // witness (15.2; 17.3, 3). The search for the witness is run even where the type
    // already names nothing that leaves (17.2).
    unify::put_the_witnesses_of_what_stays(s, st, at, &stays, rule)?;

    // What the lowering wants and may not ask: the declaration's facts, and each index type's level.
    let by = Asked::new(rule, Premise::Declared);
    let declared = st.asked(s.declared(sort, at), s, by, &[bound.typed()], at)?;
    let mut index_levels = Vec::with_capacity(indices.len());
    for e in &indices {
        let by = Asked::new(rule, Premise::EntrySort);
        match st.asked(s.sort(e.ty), s, by, &[*e], at)? {
            SortOf::Kan(level) => index_levels.push(level),
            // `Id` is formed at no pretype (15.5 (b)), and no declaration has an index at one.
            SortOf::Pretype => return Err(st.broken(s, Invariant::Telescope, at).into()),
        }
    }

    // The node's record (3.5): its telescope and the label as they stand, before anything changes.
    let xi = st.movable_after(position, &[]);
    let kind = match (form, variable.place) {
        (SplitForm::Ind, Some(place)) => NodeKind::Ind(Recursion {
            sort,
            place,
            serves,
            indices: indices.clone(),
            goal: st.goal,
            block,
            pinned,
            solved: st.solved_places(),
        }),
        // A node on a variable at no place serves no call (11.3, 1), so nothing reads its record.
        (SplitForm::Ind, None) | (SplitForm::Plain, _) => NodeKind::Split,
    };
    let telescope = telescope(st, position, &reach);
    let record = NodeRecord {
        kind,
        at,
        telescope,
        columns: st.columns_now(),
    };
    s.holds(record.weight());
    let node = st.record_node(record);

    let parts = SplitParts {
        node,
        form,
        x: bound,
        data: DataHead {
            sort,
            levels,
            ps,
            level,
        },
        indices,
        index_levels,
        rests_on: declared.rests_on.clone(),
        behind,
        taken: Default::default(),
        kept: Vec::new(),
        reach: st.entries(&reach),
        frame: Frame {
            xi: st.entries(&xi),
            goal: st.goal,
            goal_level,
        },
    };
    Ok((Split::new(stays, parameters, parts), declared))
}

/// A node's telescope as its record has it (3.5): a row for every entry of Δ, in Δ's order, as it stands at
/// the node. `in_hand` is the position of x, or y; `reach` is Σ, by its keys.
pub fn telescope<T: Types>(st: &State<T>, in_hand: usize, reach: &[T::Var]) -> Vec<Present<T>> {
    let part = |i: usize| {
        let entry = &st.delta[i];
        if reach.contains(&entry.key()) {
            Part::Reach
        } else if i < in_hand {
            Part::Before
        } else if i == in_hand {
            Part::InHand
        } else if st.standing(i) == Standing::Stays {
            Part::Stays
        } else if brought_in(entry) {
            Part::BroughtIn
        } else {
            Part::After
        }
    };
    (0..st.delta.len())
        .flat_map(|i| present(&st.label, &st.delta[i], part(i)))
        .collect()
}

/// Whether an entry is of Δᵍ (15.4).
pub(crate) fn brought_in<T: Types>(entry: &Entry<T>) -> bool {
    entry.brought_in().is_some()
}

/// An entry as a node's record has it (3.5): a row for a variable, one for each dimension of a cube.
/// `label` is that of the state in which the entry stands as it is.
pub fn present<T: Types>(label: &Label<T>, entry: &Entry<T>, part: Part) -> Vec<Present<T>> {
    match entry {
        Entry::Variable(v) => vec![Present {
            was: v.bound.var,
            was_ty: Some(v.bound.ty),
            part,
            place: v.place.clone(),
            held: label.held_from_now(v.bound.value, Some(v.bound.ty)),
            cube: None,
        }],
        Entry::Cube(c) => (c.dims.iter().zip(&c.places))
            .map(|(dim, place)| Present {
                was: dim.0,
                was_ty: None,
                part,
                place: place.clone(),
                held: label.held_from_now(dim.1, None),
                cube: Some(c.dims[0].0),
            })
            .collect(),
    }
}

/// Which case of which split.
pub struct Case<'a, T: Types> {
    /// The split.
    pub split: &'a Split<T>,
    /// Its motive, with the sort, the levels and ps.
    pub head: &'a ElimHead<T>,
    /// X's declaration.
    pub declared: &'a Rc<Declared<T>>,
    /// c's position in it.
    pub con: usize,
    /// The methods already emitted: those of the earlier constructors (9.4).
    pub earlier: &'a [T::Tm],
    /// The rule under which the split's premises were asked: the case's questions are told under the same (19.7).
    pub rule: Rule,
    /// The split's span.
    pub at: T::At,
}

/// The case of a constructor (5.2). Inside one scope it binds the fields and the hypotheses, makes the
/// case's state ([`begin`]) and its [`CaseStart`], sorts the clauses and makes the fields' slots (4.6:
/// **before the equations are taken**, so that the slots' values are carried through the steps), has the
/// equations taken ([`crate::unify::equations`]), has the subtree built or the case held to 4.8 and 4.9
/// ([`crate::tree::beneath`]), wraps the steps ([`crate::faces::steps`]) and binds the method
/// ([`crate::lower::method`]). `st` is the state at the split, x still in it. It gives back the method.
pub fn case<S: Sem>(
    s: &mut S,
    f: &Function<S::T>,
    st: State<S::T>,
    case: Case<'_, S::T>,
    alive: &[Alive<S::T>],
    unserved: &Unserved,
) -> Made<S, Tm<S>> {
    s.scope(|s| in_its_scope(s, f, st, case, None, alive, unserved))
}

/// Δc⁺: a constructor's fields, each recursive one with its hypothesis, as the method's type gives them; and its cube.
pub struct Front<T: Types> {
    fields: Vec<(Bound<T>, SortOf<T::Lv>)>,
    /// Each with the position of its field.
    hypotheses: Vec<(usize, Bound<T>, SortOf<T::Lv>)>,
    /// c's cube (14.2), at no place yet, if c is a path constructor.
    cube: Option<faces::CaseCube<T>>,
}

/// Δc⁺, bound in the scope in which this is called. **The method's type is read, not built** (14.2): the
/// kernel's own type for c's method, at ps, the motives and the earlier methods, one Π at a time.
///
/// Where several functions declared together stand at one sort, c's method is `λ Δc⁺. (rest₀ , …)` (11.9.6):
/// Δc⁺ is bound once, by this; each member's part is [`case_beneath`]'s; [`over_the_front`] binds it.
pub fn front<S: Sem>(
    s: &mut S,
    st: &State<S::T>,
    case: &Case<'_, S::T>,
    alive: &[Alive<S::T>],
) -> Made<S, Front<S::T>> {
    let (p, at) = (case.split.parts(), case.at);
    let decl = &case.declared.cons[case.con];
    let rule = case.rule;
    let slot = st.label.slot_of(p.x.var);
    let mut rest = st.asked(
        s.method_type(decl.con, case.head, case.earlier),
        s,
        Asked::new(rule, Premise::Carrying),
        &[],
        at,
    )?;
    let (mut fields, mut hypotheses) = (Vec::new(), Vec::new());
    for (k, field) in decl.fields.iter().enumerate() {
        let hint =
            written(alive, slot, case.declared, case.con, k).unwrap_or(Hint::Field(decl.con, k));
        let (z, sort) = next_binder(s, st, &mut rest, hint, rule, at)?;
        fields.push((z, sort));
        if field.recursive.is_some() {
            let (h, sort) = next_binder(s, st, &mut rest, Hint::Hypothesis(z.var), rule, at)?;
            hypotheses.push((k, h, sort));
        }
    }
    let positions = decl.fields.len()..decl.fields.len() + decl.dims;
    let hints: Vec<Hint<S::T>> = positions
        .map(|k| written(alive, slot, case.declared, case.con, k).unwrap_or(Hint::Nothing))
        .collect();
    let cube = match decl.dims {
        0 => None,
        _ => Some(faces::case_cube(s, st, decl, rest, &hints, rule, at)?),
    };
    Ok(Front {
        fields,
        hypotheses,
        cube,
    })
}

/// A member's part of c's method, `λ Σ° q̄ Δ₂. body`, beneath what [`front`] has bound (11.9.6 (ii)). With the front goes the member's number among those at its sort.
pub fn case_beneath<S: Sem>(
    s: &mut S,
    f: &Function<S::T>,
    st: State<S::T>,
    case: Case<'_, S::T>,
    front: (&Front<S::T>, usize),
    alive: &[Alive<S::T>],
    unserved: &Unserved,
) -> Made<S, Tm<S>> {
    s.scope(|s| in_its_scope(s, f, st, case, Some(front), alive, unserved))
}

/// `λ Δc⁺. body`, each hypothesis straight after its field, and c's dimensions last (9.4).
pub fn over_the_front<S: Sem>(s: &mut S, front: &Front<S::T>, body: Tm<S>) -> Tm<S> {
    let body = match &front.cube {
        Some(own) => {
            let dims: Vec<_> = own.cube.dims.iter().map(|i| i.0).collect();
            s.ext_lam(&dims, body)
        }
        None => body,
    };
    let hypotheses = front.hypotheses.iter().map(|h| (h.0, h.1.var));
    lower::over_the_fields(s, front.fields.iter().map(|z| z.0.var), hypotheses, body)
}

/// Δc⁺ as the case's state and the node's record have it.
struct InTheState<T: Types> {
    fields: Vec<Bound<T>>,
    /// Each with the position of its field.
    hypotheses: Vec<(usize, Bound<T>)>,
    /// The fields, and at an `ind` node each hypothesis straight after its field. At a plain split a hypothesis is
    /// bound, and is no entry of the state (9.8).
    entries: Vec<Entry<T>>,
    /// The entries as rows of the node's record (3.5).
    rows: Vec<Present<T>>,
}

/// `place` is x's: field k of c stands at `place·c.k` (11.1).
fn front_in_the_state<T: Types>(
    label: &Label<T>,
    split: &Split<T>,
    con: T::Con,
    front: &Front<T>,
    place: Option<&PatPlace<T>>,
) -> InTheState<T> {
    let p = split.parts();
    let (mut fields, mut hypotheses) = (Vec::new(), Vec::new());
    let (mut entries, mut rows) = (Vec::new(), Vec::new());
    for (k, &(z, sort)) in front.fields.iter().enumerate() {
        let entry = Entry::Variable(Variable {
            bound: z,
            sort,
            role: Role::Field {
                position: k,
                path: Vec::new(),
            },
            place: place.map(|x| x.then(PatStep::Con(con, k))),
        });
        rows.extend(present(label, &entry, Part::Field(k)));
        entries.push(entry);
        fields.push(z);
        let Some(&(_, h, sort)) = front.hypotheses.iter().find(|h| h.0 == k) else {
            continue;
        };
        hypotheses.push((k, h));
        if p.form == SplitForm::Ind {
            let entry = Entry::Variable(Variable {
                bound: h,
                sort,
                role: Role::Hypothesis {
                    node: p.node,
                    field: k,
                },
                place: None,
            });
            rows.extend(present(label, &entry, Part::Hypothesis(k)));
            entries.push(entry);
        }
    }
    InTheState {
        fields,
        hypotheses,
        entries,
        rows,
    }
}

/// What [`case`] and [`case_beneath`] do inside their scope (5.2), in the order that [`case`]'s doc gives. With
/// `shared`, Δc⁺ is the caller's and the member's part beneath it comes back (11.9.6 (ii)); with none, Δc⁺ is
/// bound here by [`front`] and the whole method comes back.
fn in_its_scope<S: Sem>(
    s: &mut S,
    f: &Function<S::T>,
    mut st: State<S::T>,
    case: Case<'_, S::T>,
    shared: Option<(&Front<S::T>, usize)>,
    alive: &[Alive<S::T>],
    unserved: &Unserved,
) -> Made<S, Tm<S>> {
    let (p, at) = (case.split.parts(), case.at);
    // (x is not in the state for long)
    let behind = (p.behind.as_ref()).map(|behind| (behind, st.copied(s), st.told_of(p.x.var)));
    let decl = &case.declared.cons[case.con];
    let rule = case.rule;
    let carrying = Asked::new(rule, Premise::Carrying);
    let slot = st.label.slot_of(p.x.var);
    let place = st.variable(p.x.var).and_then(|x| x.place.clone());
    let first = p.reach.first().map_or(p.x.var, Entry::key);
    let first = st
        .position(first)
        .expect("the reach and x are live at the split");
    let cubes_before = st.delta[..first]
        .iter()
        .filter_map(Entry::as_cube)
        .map(|cube| cube.dims[0].0)
        .collect();

    // Δc, each hypothesis straight after its field.
    let own_front;
    let bound = match shared {
        Some((front, _)) => front,
        None => {
            own_front = front(s, &st, &case, alive)?;
            &own_front
        }
    };
    let InTheState {
        fields,
        hypotheses,
        mut entries,
        mut rows,
    } = front_in_the_state(&st.label, case.split, decl.con, bound, place.as_ref());
    // c's cube (14.2), after the fields and before the reach's copy. A path constructor's dimensions count as
    // its last fields (11.1).
    let mut dims: Vec<(Var<S>, V<S>)> = Vec::new();
    if let Some(own) = &bound.cube {
        let mut cube = own.cube.clone();
        cube.places = (decl.fields.len()..decl.fields.len() + decl.dims)
            .map(|k| Some(place.as_ref()?.then(PatStep::Con(decl.con, k))))
            .collect();
        // A member's part of the method is, at a face, its component of what the method is there.
        if let Some((_, j)) = shared {
            let by = Asked::new(rule, Premise::TypeHead);
            let broken = |s: &mut S| st.broken(s, Invariant::Telescope, at);
            let Formed::Record { fields, .. } = st.formed(s, own.family, by, at, broken)?.0 else {
                return Err(broken(s).into());
            };
            for face in &mut cube.faces {
                let projected = face.change(s, |s, value| s.project(value, fields[j]));
                st.asked(projected, s, carrying, &[], at)?;
            }
        }
        dims = cube.dims.clone();
        let entry = Entry::Cube(cube);
        let of_the_dims = present(&st.label, &entry, Part::Field(0))
            .into_iter()
            .enumerate();
        rows.extend(of_the_dims.map(|(k, row)| Present {
            part: Part::Field(decl.fields.len() + k),
            ..row
        }));
        entries.push(entry);
    }
    st.node_mut(p.node).telescope.extend(rows);

    // ū, and `c Δc`, c's dimensions after its fields.
    let ps: Vec<V<S>> = p.data.ps.iter().map(|p| p.value).collect();
    let values: Vec<V<S>> = fields.iter().map(|z| z.value).collect();
    let tele = s.con_tele(decl.con, &p.data.levels, &ps);
    let tele = st.asked(tele, s, carrying, &[], at)?;
    let targets = st.asked(s.con_target(&tele, &values), s, carrying, &[], at)?;
    let with_dims: Vec<V<S>> = (values.iter().copied())
        .chain(dims.iter().map(|i| i.1))
        .collect();
    let whole = s.con(decl.con, &p.data.levels, &ps, &with_dims);

    let begun = begin(
        s, &mut st, case.split, entries, &targets, whole, None, true, carrying,
    );
    let begun = st.asked(begun, s, carrying, &[], at)?;
    // The state holds the value at a face applied: φₖ ↦ mₖᴰ Σ° q̄ Δ₂ (14.2, 3.3).
    let mut cube = None;
    if let Some(first_dim) = dims.first() {
        let applied = faces::apply_the_case_cube(
            s,
            &mut st,
            first_dim.0,
            &begun.copies,
            &begun.equations,
            &begun.after,
        );
        st.asked(applied, s, carrying, &[], at)?;
        cube = st
            .delta
            .iter()
            .filter_map(Entry::as_cube)
            .find(|c| c.dims[0].0 == first_dim.0)
            .cloned();
    }

    let alive_here = match slot {
        Some(slot) => tree::sort(s, &mut st, slot, decl, &fields, &dims, alive)?,
        None => Vec::new(),
    };
    let unserved_here = tree::calls_beneath(f, &alive_here, unserved);
    st.case = Some(CaseInHand {
        node: p.node,
        declared: case.declared.clone(),
        con: case.con,
        fields: fields.iter().map(|z| FieldNow::Unsolved(z.var)).collect(),
        cubes_before,
        at,
    });
    unify::check_the_state(s, &st, rule, at)?;

    let label = st.label.copied(s);
    // 14.5's check wants the state at which the subtree beneath a cube begins; with no face in Δ it is never asked.
    let before_x = p.behind.iter().flat_map(|behind| &behind.before);
    let bound: Vec<Entry<S::T>> = (before_x.cloned())
        .chain(cube.iter().cloned().map(Entry::Cube))
        .chain(begun.after.iter().cloned())
        .collect();
    let mut beginning = faces::any_has_a_face(&st.delta).then(|| st.copied(s));
    // A face that is not met is told at the case's first clause; at the split, where the case has none.
    let first_clause = alive_here
        .first()
        .map_or(at, |a| tree::clause(f, a.clause).at);
    let calls = faces::CallsBehind::new(case.split, &fields, &hypotheses);
    if let (Some(_), Some((_, _, matched))) = (&calls, &behind) {
        st.calls_behind = Some((*matched, at));
    }
    let own = (cube.as_ref()).filter(|_| !begun.equations.is_empty());
    let outcome = the_equations(s, st, (p, decl.con), own.zip(beginning.as_mut()))?;
    let (goal, trail) = match &outcome {
        Outcome::Yes { state, .. } => {
            let trail = beginning.as_ref().map(|_| state.label.trail.clone());
            (Some(state.goal), trail.unwrap_or_default())
        }
        Outcome::Refuted { .. } => (None, Vec::new()),
    };
    let absurd = alive.is_empty();
    let (steps, subtree) =
        tree::beneath(s, f, outcome, at, &label, alive_here, unserved_here, absurd)?;
    // The steps round the subtree, with 14.5's check of every cube that a step's Ξ has bound again.
    let before = beginning.as_ref();
    let (around, rest) = (before.map(|it| (it, &trail)), subtree.zip(goal));
    let body = faces::steps(s, &label, around, &steps, rest, first_clause)?;
    let body = match before.filter(|_| faces::any_has_a_face(&bound)) {
        Some(beginning) => {
            faces::check_each_knowing(s, beginning, &bound, body, calls.as_ref(), first_clause)?
        }
        None => body,
    };
    if shared.is_some() {
        let (copies, equations, after) = (&begun.copies, &begun.equations, &begun.after);
        return Ok(lower::beneath_the_front(s, copies, equations, after, body));
    }
    let (kept, after): (Vec<_>, Vec<_>) = (begun.after.into_iter().zip(&p.frame.xi))
        .partition(|(_, was)| p.kept.contains(&was.key()));
    let start = CaseStart {
        con: decl.con,
        fields,
        hypotheses,
        cube,
        copies: begun.copies,
        equations: begun.equations,
        after: after.into_iter().map(|it| it.0).collect(),
        kept: (kept.iter().map(|(new, was)| (new.key(), was.key()))).collect(),
    };
    if let Some((behind, before_the_case, _)) = &behind {
        let own = behind_the_cube(s, before_the_case, (&case, behind), &start, body.clone())?;
        behind.methods.borrow_mut().push((case.con, own));
    }
    let method = lower::method(s, &start, body);
    let method = label.asked(method, s, EMISSION, &[], at)?;
    Ok(method)
}

/// 14.4 (a): the method that the term of a split behind a cube has for the case ([`lower::behind`]). `st` is the state at the split, `start` and `body` what the ordinary method is made of.
fn behind_the_cube<S: Sem>(
    s: &mut S,
    st: &State<S::T>,
    (case, behind): (&Case<'_, S::T>, &Behind<S::T>),
    start: &CaseStart<S::T>,
    body: Tm<S>,
) -> Made<S, Tm<S>> {
    let (p, at) = (case.split.parts(), case.at);
    let head = behind.head.get().expect("made at the split");
    let here = Case {
        split: case.split,
        head,
        declared: case.declared,
        con: case.con,
        // (there is no path constructor: no method's type looks into another)
        earlier: &[],
        rule: case.rule,
        at,
    };
    s.scope(|s| {
        let own = front(s, st, &here, &[])?;
        let anew = lower::behind::anew(s, case.split, behind, &start.copies);
        let made = lower::quote_all(s, p.data.ps.iter().map(|it| it.value)).and_then(|ps| {
            let own = own.fields.iter().map(|z| s.var(z.0.var)).collect();
            let whole = s.con_tm(start.con, &p.data.levels, ps, own);
            lower::behind::there(s, case.split, behind, &anew, whole)
        });
        let (there, ty) = st.asked(made, s, EMISSION, &[], at)?;
        let by = Asked::new(Rule::InsideACube, Premise::Carrying);
        let head = judge::formed_unsettled(s, ty, |s| st.broken(s, Invariant::Telescope, at));
        let fields = match st.asked(head, s, by, &[Typed::a_type(ty)], at)??.1 {
            Elements::MoreThanOne(of) => judge::value_head(s, there, &of),
            Elements::NotAsked(_) => return Err(st.broken(s, Invariant::Telescope, at).into()),
        };
        let fields = match st.asked(fields, s, by, &[], at)? {
            Head::Con { con, fields } if con == start.con => {
                Vec::from_iter(fields.into_iter().map(|field| field.value))
            }
            // ([`faces::behind_a_cube`] lets no type by at which a carried constructor is none)
            _ => return Err(st.broken(s, Invariant::Telescope, at).into()),
        };
        let hypotheses = Vec::from_iter(own.hypotheses.iter().map(|h| (h.0, h.1.var)));
        let method =
            lower::behind::method(s, case.split, (start, body), anew, &fields, &hypotheses);
        let method = st.asked(method, s, EMISSION, &[], at)?;
        Ok(over_the_front(s, &own, method))
    })
}

/// The equations of the case of `con`, at the state `st`. `own`: its cube, and a copy of `st`. Inside that cube the steps' terms are compared with the neighbors' part by part, so there they
/// serve if each face is a neighbor's that took the same steps. Otherwise the cube is put behind the equations, in the copy too, as a target names no dimension, and each step binds it again (14.2, 14.3).
fn the_equations<S: Sem>(
    s: &mut S,
    st: State<S::T>,
    (p, con): (&SplitParts<S::T>, Con<S>),
    own: Option<(&Cube<S::T>, &mut State<S::T>)>,
) -> Made<S, Outcome<S::T>> {
    let inside = unify::equations(s, st);
    let alike = |steps: &[Taken], face: &Face<S::T>| {
        let took = |c| (p.taken.borrow().iter()).any(|it| it.0 == c && it.1 == steps);
        matches!(face.kind, FaceKind::Neighbor(c) if took(c))
    };
    let Some((own, beginning)) = own.filter(|(own, _)| match &inside {
        Ok(outcome) => !own.faces.iter().all(|face| alike(&outcome.taken(), face)),
        Err(Ended::Refused(failed)) => failed.is_at_the_cases_own_cube(),
        Err(Ended::Stopped(_)) => false,
    }) else {
        return inside.inspect(|outcome| p.taken.borrow_mut().push((con, outcome.taken())));
    };
    let (last, _) = *beginning.equations().last().expect("it has equations");
    let [from, to] = [own.dims[0].0, last].map(|x| beginning.position(x).expect("live"));
    beginning.delta[from..=to].rotate_left(1);
    let st = beginning.copied(s);
    unify::equations(s, st)
}

/// The next binder of a method's type, made at the domain that the type gives; `rest` goes on to the
/// codomain there.
fn next_binder<S: Sem>(
    s: &mut S,
    st: &State<S::T>,
    rest: &mut V<S>,
    hint: Hint<S::T>,
    rule: Rule,
    at: At<S>,
) -> Made<S, (Bound<S::T>, SortOf<Lv<S>>)> {
    let about = [Typed {
        value: *rest,
        ty: *rest,
    }];
    let by = Asked::new(rule, Premise::TypeHead);
    let (head, _) = st.formed(s, *rest, by, at, |s| st.broken(s, Invariant::Telescope, at))?;
    let Formed::Pi {
        dom: Dom::Term(dom),
        cod,
    } = head
    else {
        return Err(st.broken(s, Invariant::Telescope, at).into());
    };
    let of_the_domain = [Typed {
        value: dom,
        ty: dom,
    }];
    let by = Asked::new(rule, Premise::EntrySort);
    let sort = st.asked(s.sort(dom), s, by, &of_the_domain, at)?;
    let bound = Bound::fresh(s, dom, hint);
    let next = s.inst(cod, bound.value);
    *rest = st.asked(next, s, Asked::new(rule, Premise::Carrying), &about, at)?;
    Ok((bound, sort))
}

/// The variable that the first clause alive which writes one has at field `k` of this case's constructor: the
/// binder is named from it (9.3, 20.5). No verdict reads a name.
fn written<T: Types>(
    alive: &[Alive<T>],
    slot: Option<Slot>,
    declared: &Declared<T>,
    con: usize,
    k: usize,
) -> Option<Hint<T>> {
    let slot = slot?;
    let patterns = alive
        .iter()
        .flat_map(|clause| clause.open.iter().map(|open| (clause.clause, open)))
        .filter(|(_, open)| open.0 == slot)
        .map(|(clause, open)| (clause, &open.1));
    for (clause, pattern) in patterns {
        let Pat::Con {
            cons,
            explicit,
            named,
            ..
        } = pattern
        else {
            continue;
        };
        let Some(nth) = declared.picks(con, cons) else {
            continue;
        };
        let decl = &declared.cons[con];
        if let Some(Written::Pat(field)) = field_of_a_pattern(decl, nth, explicit, named, k)
            && let Some((at, name)) = the_name(field)
        {
            return Some(Hint::Pattern(at, clause, name));
        }
    }
    None
}

/// The name that a pattern binds, with its span: a variable's or a named dimension's, read through any
/// hypothesis pattern round it. Any other pattern has none.
fn the_name<T: Types>(mut pattern: &Pat<T>) -> Option<(T::At, PatVar)> {
    while let Pat::WithHypothesis { field, .. } = pattern {
        pattern = field;
    }
    match pattern {
        Pat::Variable { name, at }
        | Pat::Dimension {
            name: Some(name),
            at,
        } => Some((*at, *name)),
        _ => None,
    }
}

/// What [`begin`] has made.
pub struct Begun<T: Types> {
    /// Σ°, the reach's copy.
    pub copies: Vec<Entry<T>>,
    /// `q̄ : targets ≃ ē[ρ]`.
    pub equations: Vec<EquationAt<T>>,
    /// `Δ₂[ρ, x̂/x]`: the movable entries under their new binders.
    pub after: Vec<Entry<T>>,
}

/// The change of state that a case's start (5.2, 11.6) and a `rec` node (11.7) share. `front` is what the
/// term binds first (Δc with its hypotheses; or ȳ, y', H), made by the caller, in that order, in the scope
/// in which this is called. `targets` is the target's side of the equations (ū; or ȳ), `carried` what stands
/// for x at that side (`c Δc`; or y'). Then, in the order in which the term binds:
///
/// 1. the reach is copied, Σ°, and its originals leave Δ, each slot following its copy (11.6);
/// 2. `q̄ : targets ≃ ē[ρ]` is bound, one equation for each index of X's declaration (5.1), each with the
///    place (k) if `places` (3.6: an equation that a recursion node puts has none);
/// 3. x̂ is made (9.2), x leaves Δ, and Δ₂'s movable entries are bound again at `[ρ, x̂/x]`.
///
/// It leaves `Δ = Δ₁⁻ , front , Σ° , q̄ , what stays of Δ₂ , Δ₂'s movable entries`. x's slot holds `carried`, at
/// `X ps targets` (3.9, (iii)); with `replaces`, which is y' at a `rec` node, the slot stays direct and belongs to y'.
/// The equations get their rows in the node's record; the front's rows are the caller's.
pub fn begin<S: Sem>(
    s: &mut S,
    st: &mut State<S::T>,
    split: &Split<S::T>,
    front: Vec<Entry<S::T>>,
    targets: &[Typed<V<S>>],
    carried: V<S>,
    replaces: Option<Var<S>>,
    places: bool,
    by: Asked,
) -> Ask<Begun<S::T>> {
    let p = split.parts();
    let (x, node) = (p.x.var, p.node);
    let family = carry::Family::new(&p.data, &p.index_levels, &p.rests_on);
    let slot = st.label.slot_of(x);

    let keys: Vec<Var<S>> = p.reach.iter().map(Entry::key).collect();
    let start = keys.first().copied().unwrap_or(x);
    let start = st
        .position(start)
        .expect("the reach and x are live at the node");
    let for_x: Vec<Var<S>> = front.iter().flat_map(Entry::binders).collect();
    st.leaves_before(x, &for_x);
    st.label.reached |= !keys.is_empty();
    let Copied { rho, copies } = s.copy(&st.segment(&keys))?;
    let mut sigma = Vec::with_capacity(keys.len());
    for (was, copy) in p.reach.iter().zip(&copies.entries) {
        sigma.push(match (was, copy) {
            (Entry::Variable(was), SegEntry::Variable(copy)) => {
                st.take_out_to(was.bound.var, copy.var);
                Entry::Variable(Variable {
                    bound: *copy,
                    sort: was.sort,
                    role: Role::Copy { node },
                    place: was.place.clone(),
                })
            }
            (Entry::Cube(was), SegEntry::Cube(dims)) => {
                for (was, copy) in was.dims.iter().zip(dims) {
                    st.label.is_bound_again(was.0, copy.0);
                    if let Some(slot) = st.label.slot_of(was.0) {
                        st.label.row_mut(slot).own = Some(copy.0);
                    }
                }
                st.take_out(was.dims[0].0);
                Entry::Cube(Cube {
                    dims: dims.clone(),
                    copied_by: Some(by),
                    ..was.clone()
                })
            }
            _ => unreachable!("a copy is of the kind of what it copies"),
        });
    }

    let from: Vec<V<S>> = targets.iter().map(|t| t.value).collect();
    let mut to = Vec::with_capacity(p.indices.len());
    for e in &p.indices {
        to.push(s.under(e.value, &rho)?);
    }
    let put = carry::equations(s, &family, &from, &to)?;
    let along: Vec<V<S>> = put.iter().map(|e| e.q.value).collect();
    let hat = carry::carried(s, &family, carried, &from, &to, &along)?;
    let equations: Vec<EquationAt<S::T>> = (0..put.len())
        .map(|k| EquationAt {
            q: put[k].q,
            equation: Equation {
                ty: put[k].ty,
                level: p.index_levels[k],
                target: targets[k],
                scrutinee: Typed {
                    value: to[k],
                    ty: put[k].ty,
                },
                place: places.then(|| TargetPlace::index(k)),
                later_fields: Vec::new(),
                index: k,
                put_by: node,
            },
        })
        .collect();

    let xi: Vec<Var<S>> = p.frame.xi.iter().map(Entry::key).collect();
    let mut puts = rho.puts().to_vec();
    puts.push((x, hat));
    let again = match replaces {
        Some(copy) => {
            // (y' is in the plain order already, with the front)
            st.label.plain.retain(|y| *y != x);
            st.take_out_to(x, copy);
            st.bind_again(s, puts, &[], &xi, by)?
        }
        None => st.bind_again(s, puts, &[x], &xi, by)?,
    };
    if let Some(slot) = slot {
        let ty = family.at(s, &from);
        st.label.row_mut(slot).held = st.label.held_from_now(carried, Some(ty));
    }

    let mut entries = front;
    entries.extend(sigma.iter().cloned());
    for (k, q) in equations.iter().enumerate() {
        let entry = Entry::Variable(Variable {
            bound: q.q,
            sort: SortOf::Kan(q.equation.level),
            role: Role::Equation(Box::new(q.equation.clone())),
            place: None,
        });
        let rows = present(&st.label, &entry, Part::Equation(k));
        st.node_mut(node).telescope.extend(rows);
        entries.push(entry);
    }
    st.insert(start, entries);
    Ok(Begun {
        copies: sigma,
        equations,
        after: again.new,
    })
}
