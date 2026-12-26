// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Clauses and `elim`, by the compiler of matches: its trait `Sem` over the values.

pub mod abbrev;
mod again;
mod below;
mod blanks;
mod called;
mod calls;
mod clauses;
mod declared;
mod drive;
mod faces;
mod given;
mod heads;
mod pats;
mod scope;
mod stated;
mod subject;
mod tm;
mod told;
mod witness;

use crate::wait::On;
use crate::{Cx, El};
use antt_matches::judge::Key;
use antt_matches::sem::*;
use antt_matches::state::Trail;
use antt_matches::stop::{Stop, Stopped};
use antt_matches::text::{ClauseId, FieldLabel};
use antt_matches::why::{Fault, Invariant};
use antt_tree::{Finding, Place as At};
use antt_values::hash::Map;
use antt_values::view::Sort as Of;
use antt_values::{
    Binder, ConId, DataId, DefId, Entry, Held, Level, Levels, Name, Node, RecId, Ren, Subst, Val,
};
pub use calls::Step;
use std::rc::Rc;
use tm::E;

/// The family of types that cross to the compiler.
pub struct K;

/// A value, and the term of which it is the value if the author wrote it.
#[derive(Clone, Copy)]
pub struct V {
    pub val: Val,
    pub text: T,
}

impl From<Val> for V {
    fn from(val: Val) -> V {
        V { val, text: T::NONE }
    }
}

/// An emitted term (tm.rs).
#[derive(Clone, Copy, PartialEq)]
pub struct T(u32);

impl T {
    pub const NONE: T = T(0);
}

/// A binder that a match has made.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct X(u32);

pub type SortId = (DataId, u32);

impl Types for K {
    type V = V;
    type Cof = Val;
    type Sort = SortId;
    type Con = ConId;
    type Record = RecId;
    type Field = Name;
    type Meta = On;
    type At = At;
    type Clo = Val;
    type Lv = Level;
    type Tm = T;
    type Var = X;
    type Limit = ();
    type Kernel = ();
}

/// The prelude's items, by the machine's ids.
#[derive(Clone, Copy)]
pub struct Prim {
    pub id: DataId,
    pub refl: ConId,
    pub j: DefId,
    pub j_sym: DefId,
    pub unit: RecId,
}

#[derive(Default)]
pub struct State {
    store: tm::Store,
    prim: Option<Prim>,
    declared: Map<(SortId, Held), Rc<Declared<K>>>,
    /// the types of an eliminator's parameters, motives and methods
    shared: Map<DataId, Rc<[antt_values::Tm]>>,
    bodies: Map<(DefId, Levels, Option<antt_values::Tm>), (u32, antt_values::Tm)>,
    pub reach: antt_values::Reach,
    /// those that head a pattern of the group, the longest first
    named: Rc<[(antt_tree::Item, At, Rc<abbrev::Spelled>)]>,
    leaves: Vec<Rc<given::AtALeaf>>,
    /// the `elim`s with which an application, a projection or an `elim` that is checked begins
    heads: antt_values::hash::Set<antt_tree::syntax::TmId>,
    /// the forms that have waited in a recursive call
    late_forms: Vec<antt_tree::syntax::TmId>,
    /// where the group writes `_` in a pattern
    blank_patterns: Option<Rc<antt_values::hash::Set<At>>>,
    rests: Vec<(antt_values::Scope, antt_values::Tm)>,
    shared_by_clauses: stated::Shared,
    hidden: Vec<drive::Hidden>,
    unwritten: Vec<Name>,
    /// a clause was left open, with the refusal that is told if other text has decided it
    left_open: Option<Finding>,
    /// in the clause at hand a face has met a case that was left open
    case_left_open: bool,
    /// what a face waits for outside its form, the stand-in, and the refusal
    faces_wait: Vec<(On, antt_values::BlankId, Finding)>,
    spelled: Map<antt_tree::Item, Rc<abbrev::Spelled>>,
    /// the definition whose mark `pattern` is held
    marked: Option<Rc<abbrev::Spelled>>,
    /// by a substitution's number
    prepared: Map<u64, antt_values::Puts>,
    numbers: u64,
    /// those that hold something
    used: Vec<u64>,
    again: again::State,
    below: below::State,
    /// the stand-ins for subtrees whose faces are owed
    pub(crate) owed: Vec<antt_values::BlankId>,
    seen: faces::Seen,
    calls: calls::State,
    clauses: clauses::State,
}

impl State {
    pub fn calls_met(&self) -> usize {
        self.calls.mark()
    }

    /// The recursive calls that were met since, and are `gone` by text and term, tell nothing. `alone`: nothing has waited in between.
    pub fn forget_calls(
        &mut self,
        since: usize,
        alone: bool,
        gone: impl Fn(antt_tree::syntax::TmId, antt_values::Tm) -> bool,
    ) {
        self.calls.forget(since, alone, |it| gone(it.0, it.2));
    }

    pub fn carried(&self) -> (u32, u32) {
        self.clauses.carried
    }

    pub fn refused(&mut self, the_last_definition: bool) {
        self.clauses.refused = the_last_definition;
    }

    /// What a subject's name stands for outside its case.
    pub fn outside(&self, hidden: u32) -> crate::Named {
        self.hidden[hidden as usize].outside
    }

    pub fn mark(&self) -> [usize; 7] {
        let left = self.left_open.is_some().into();
        [
            self.clauses.mark(),
            self.below.mark(),
            left,
            self.again.mark(),
            self.calls.mark(),
            self.late_forms.len(),
            self.case_left_open.into(),
        ]
    }

    pub fn heads_a_check(&mut self, tree: &antt_tree::Tree, mut h: antt_tree::syntax::TmId) {
        use antt_tree::syntax::Tm::{App, Elim, Let, Proj, ProjN};
        while let App(f, _) | Proj(f, _) | ProjN(f, ..) | Let { body: f, .. } = tree[h] {
            h = f;
        }
        if let Elim { .. } = tree[h] {
            self.heads.insert(h);
        }
    }

    /// What a trial that is dropped has noted and made once goes with it.
    pub fn back_to(&mut self, [noted, made, left, read, met, late, case]: [usize; 7]) {
        self.late_forms.truncate(late);
        self.case_left_open &= case == 1;
        self.calls.back_to(met);
        self.again.back_to(read);
        self.left_open.take_if(|_| left == 0);
        self.clauses.back_to(noted);
        self.below.back_to(made);
    }
}

/// One match, or one call that is served.
pub struct Judge<'j, 'a, 'h> {
    pub el: &'j mut El<'a, 'h>,
    /// Γ and every binder that is in force
    pub cx: Cx,
    /// the faces that are assumed
    pub face: Subst,
    /// the hypotheses that are bound, entries of the match or not
    pub hypotheses: Vec<X>,
    /// the records of hypotheses
    pub records: Vec<X>,
    /// the context in which the match assumed its first face
    pub before_the_faces: Option<antt_values::Cx>,
    /// the bodies beneath are evaluated: they stand under a cube with a face, or in a case of a type with paths
    pub evaluates: bool,
    /// the first level of the match's own
    pub base: u32,
    /// by level from there on: the binder, if the match made it
    pub own: Vec<Option<X>>,
    pub text: &'j drive::Text,
    stopped: bool,
    first: Option<Stopped<K>>,
    /// what the elaborator refused in a body
    pub refusal: Option<Finding>,
    pub drive: drive::State,
    pub faces: faces::State,
    told: told::State,
    /// what is compiled, for a refusal's place
    pub functions: &'j [antt_matches::text::Function<K>],
}

impl<'j, 'a, 'h> Judge<'j, 'a, 'h> {
    pub fn new(el: &'j mut El<'a, 'h>, cx: Cx, text: &'j drive::Text) -> Self {
        Judge {
            el,
            cx,
            face: Subst::ID,
            before_the_faces: None,
            hypotheses: Vec::new(),
            records: Vec::new(),
            evaluates: false,
            base: cx.depth(),
            own: Vec::new(),
            text,
            stopped: false,
            first: None,
            refusal: None,
            drive: Default::default(),
            faces: Default::default(),
            told: Default::default(),
            functions: &[],
        }
    }

    /// After the first stop nothing is answered.
    pub fn going(&self) -> Ask<()> {
        match self.stopped {
            true => Err(Stop::made_by_the_implementation()),
            false => Ok(()),
        }
    }

    pub fn stop<R>(&mut self, why: Stopped<K>) -> Ask<R> {
        if !std::mem::replace(&mut self.stopped, true) {
            self.first = Some(why);
        }
        Err(Stop::made_by_the_implementation())
    }

    pub fn waits<R>(&mut self, on: On) -> Ask<R> {
        self.drive.waited = Some(on);
        self.stop(Stopped::waits_on(on))
    }

    /// The stop is forgotten (matches 16.6 (b)).
    pub fn go_on(&mut self) {
        (self.stopped, self.first, self.drive.waited) = (false, None, None);
    }

    /// What the elaborator says, with its refusal as a stop.
    pub fn outside<R>(&mut self, found: crate::Res<R>) -> Ask<R> {
        found.or_else(|no| {
            self.refusal.get_or_insert(no);
            self.stop(Stopped::refused_outside())
        })
    }

    pub fn broken<R>(&mut self, what: &'static str) -> Ask<R> {
        self.outside(Err(Finding::internal(self.text.at, what)))
    }

    /// None, and a stop, while they are being declared.
    pub fn prim(&mut self) -> Option<Prim> {
        if let (None, Some(prim)) = (self.el.matches.prim, self.el.looks.prim()) {
            let m = &mut *self.el.m;
            self.el.matches.prim = Some(Prim {
                id: m.data_id(prim.id.data),
                refl: m.con_id(prim.refl.data, prim.refl.con),
                j: m.def_id(prim.j),
                j_sym: m.def_id(prim.j_sym),
                unit: m.record_id(prim.unit),
            });
        }
        if self.el.matches.prim.is_none() {
            _ = self.broken::<()>("this match needs Prim, which isn't checked yet");
        }
        self.el.matches.prim
    }
}

fn vals(vs: &[V]) -> Vec<Val> {
    vs.iter().map(|v| v.val).collect()
}

impl Sem for Judge<'_, '_, '_> {
    type T = K;
    type Here = Cx;

    fn type_head_plainly(&mut self, ty: V, _: Key) -> Ask<TypeHead<K>> {
        self.type_head(ty.val)
    }
    fn value_head_plainly(&mut self, v: Typed<V>, _: Key) -> Ask<ValueHead<K>> {
        self.value_head(v)
    }
    fn neutral_plainly(&mut self, v: Typed<V>, _: Key) -> Ask<Option<Neutral<K>>> {
        self.neutral(v.value.val, true)
    }
    fn type_is_inert_plainly(&mut self, ty: V, _: Key) -> Ask<bool> {
        Ok(self.neutral(ty.val, false)?.is_some())
    }
    fn converts_plainly(&mut self, a: V, b: V, ty: V) -> Ask<bool> {
        self.converts(Some(ty.val), a.val, b.val)
    }
    fn types_convert_plainly(&mut self, a: V, b: V) -> Ask<bool> {
        self.converts(None, a.val, b.val)
    }
    fn sort(&mut self, ty: V) -> Ask<SortOf<Level>> {
        let ty = ty.val;
        self.going()?;
        let ty = self.amb(ty);
        match self.el.m.sort_of(self.cx.depth(), ty) {
            // (a function has no later text to wait for, and is not compiled at a type that is a hole)
            Of::Kan(l) if !self.text.local && self.el.m.terms.has_blank(l) => {
                match self.el.first_open(ty) {
                    Some(on @ On::Blank(_)) if !self.el.is_left_by_helpers(l) => self.waits(on),
                    _ => Ok(SortOf::Kan(l)),
                }
            }
            Of::Kan(l) => Ok(SortOf::Kan(l)),
            Of::Pre | Of::Binder => Ok(SortOf::Pretype),
            Of::Open(Some(b)) => self.waits(On::Blank(b)),
            Of::Open(None) => self.broken("the universe of a type in this match isn't known"),
        }
    }
    fn compares_with_a_copy(&mut self, does: bool) {
        self.el.m.reads_empty_types = does;
    }
    fn one_element_plainly(&mut self, ty: V) -> Ask<bool> {
        self.one_element(ty.val)
    }
    fn lv_absorbs(&mut self, big: Level, small: Level) -> Ask<bool> {
        self.going()?;
        let [big, small] = [big, small].map(|l| self.el.m.solved_level(l));
        Ok(self.el.m.level_max(big, small) == big)
    }
    fn dims_equal(&mut self, a: V, b: V) -> Ask<bool> {
        self.going()?;
        Ok(self.amb(a.val) == self.amb(b.val))
    }
    /// The value does not name these binders, as it is spelled.
    fn surely_free_of(&mut self, v: V, seg: &Segment<K>, _: Key) -> bool {
        self.is_free_of(v.val, seg)
    }
    fn a_call_may_keep(&mut self) -> bool {
        self.may_keep()
    }

    fn fresh(&mut self, ty: V, hint: Hint<K>) -> (X, V) {
        let new = self.binder(ty.val, hint);
        match hint {
            Hint::Hypothesis(_) => self.hypotheses.push(new.0),
            Hint::Below => self.records.push(new.0),
            _ => {}
        }
        new
    }
    fn fresh_dims(&mut self, hints: &[Hint<K>]) -> Vec<(X, V)> {
        hints
            .iter()
            .map(|&it| self.binder(Val::INTERVAL, it))
            .collect()
    }
    fn scope<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let (cx, state) = (self.cx, &self.el.matches);
        let outer = (self.face, self.before_the_faces, self.evaluates);
        let (made, used) = (state.numbers, state.used.len());
        let (witnessed, hypotheses) = (self.drive.witnessed.len(), self.hypotheses.len());
        let found = f(self);
        self.hypotheses.truncate(hypotheses);
        self.drive.witnessed.truncate(witnessed);
        self.cx = cx;
        (self.face, self.before_the_faces, self.evaluates) = outer;
        self.own.truncate((cx.depth() - self.base) as usize);
        let state = &mut self.el.matches;
        for k in state.used.split_off(used) {
            match k <= made {
                true => state.used.push(k),
                false => _ = state.prepared.remove(&k),
            }
        }
        found
    }
    fn assume(&mut self, face: Val) -> Ask<bool> {
        self.going()?;
        if self.drive.dry || !self.text.local && self.el.reads_blanks(self.cx) {
            return Ok(false);
        }
        let face = self.amb(face);
        let mut clauses = self.el.m.clauses(face);
        match (clauses.next(), clauses.next()) {
            (None, _) => Ok(false),
            (Some(s), None) => {
                self.before_the_faces.get_or_insert(self.cx.k);
                self.cx = self.el.face(self.cx, s);
                self.face = self.el.m.compose(self.face, s);
                Ok(true)
            }
            _ => self.stop(Stopped::internal(Fault::StateBroken {
                invariant: Invariant::Telescope,
                state: Vec::new(),
            })),
        }
    }
    fn a_face_check_waits(&mut self, face: Val, found: V, demanded: V, goal: V, at: At) -> Waited {
        self.face_check_waits(face, found, demanded, goal, at)
    }
    fn the_faces_of_a_node<R>(&mut self, checks: impl FnOnce(&mut Self) -> R) -> (R, bool) {
        let outer = self.el.open_a_guard();
        self.faces.waits.clear();
        let found = checks(self);
        self.faces.owed = self.el.close_run(outer);
        (found, self.faces.owed.is_some())
    }
    fn stands_for_what_is_owed(
        &mut self,
        whole: T,
        ty: T,
        above: (&[X], &Trail<K>),
        at: At,
    ) -> Ask<T> {
        self.stands_for(whole, ty, above, at)
    }

    fn copy(&mut self, seg: &Segment<K>) -> Ask<Copied<K>> {
        self.going()?;
        let (mut rho, mut entries) = (self.numbered(Vec::new()), Vec::new());
        for entry in &seg.entries {
            entries.push(match entry {
                SegEntry::Variable(was) => {
                    let ty = self.moved(was.ty.val, &rho).into();
                    let new = Bound::fresh(self, ty, Hint::Like(was.var));
                    rho = rho.and(was.var, new.value);
                    SegEntry::Variable(new)
                }
                SegEntry::Cube(dims) => {
                    let mut new = Vec::new();
                    for was in dims {
                        new.push(self.binder(Val::INTERVAL, Hint::Like(was.0)));
                        rho = rho.and(was.0, new[new.len() - 1].1);
                    }
                    SegEntry::Cube(new)
                }
            });
        }
        let copies = Segment { entries };
        Ok(Copied { rho, copies })
    }
    fn bind(&mut self, puts: &[(X, V)]) -> Rho<K> {
        self.numbered(puts.to_vec())
    }
    fn under(&mut self, v: V, rho: &Rho<K>) -> Ask<V> {
        self.going()?;
        Ok(self.moved(v.val, rho).into())
    }
    fn under_face(&mut self, face: Val, rho: &Rho<K>) -> Ask<Val> {
        self.going()?;
        Ok(self.moved(face, rho))
    }
    fn under_at_a_face(&mut self, v: V, _: (Val, Val), rho: &Rho<K>) -> Ask<V> {
        let v = self.without_what_stays_behind(v.val, rho);
        Sem::under(self, v.into(), rho)
    }

    fn inst(&mut self, c: Val, arg: V) -> Ask<V> {
        self.going()?;
        if let Some((at, t)) = self.rest_of_a_method(c)
            && let Node::Pi(_, cod) = self.el.m.node(t)
        {
            let at = self.el.m.push_on(at, arg.val);
            return Ok(self.binder_by_binder(at, cod).into());
        }
        Ok(self.el.m.pi_cod(c, arg.val).into())
    }
    fn apply(&mut self, f: V, arg: V) -> Ask<V> {
        self.going()?;
        let [f, arg] = [f, arg].map(|v| self.amb(v.val));
        Ok(self.el.m.app(f, arg).into())
    }
    fn ext_apply(&mut self, e: V, dims: &[V]) -> Ask<V> {
        self.at_dims(e, dims)
    }
    fn project(&mut self, v: V, f: Name) -> Ask<V> {
        self.going()?;
        let key = (v.text.0, f, self.face);
        if let Some(&known) = self.faces.components.get(&key) {
            return Ok(known);
        }
        // (what a call writes for a component goes into the term as it is written)
        let text = self
            .faces
            .of_a_call
            .then(|| self.text_written_out(v))
            .flatten();
        if let Some((Node::Rec(labels, parts), cx)) = text.map(|it| (self.el.m.node(it.0), it.1))
            && let Some(k) = self
                .el
                .m
                .terms
                .labels(labels)
                .iter()
                .position(|&it| it == f)
        {
            let part = self.written_at(parts[k], cx);
            self.faces.components.insert(key, part);
            return Ok(part);
        }
        let v = self.amb(v.val);
        Ok(self.el.m.proj(v, f).into())
    }
    fn con(&mut self, c: ConId, lv: &[Level], ps: &[V], fields: &[V]) -> V {
        self.con_value(c, lv, &vals(ps), &vals(fields)).into()
    }
    fn label_of(&self, f: Name, _: usize) -> FieldLabel<K> {
        pats::label(self.el, f)
    }
    fn may_write(&mut self, record: RecId, k: usize, label: Option<At>) -> MayWrite {
        if let Some(at) = label.map(antt_tree::made::Hovered::Token) {
            self.el.hover_field(self.cx, at, Some(record), k, false);
        }
        self.may_be_written(record, k)
    }
    fn fields_rest_on(&mut self, r: RecId) -> Vec<FieldRests> {
        let (fields, terms) = (&self.el.m.record(r).fields, self.el.m.terms);
        let on = rests_on(fields.len(), |k, j| {
            terms.mentions(fields[k], (k - 1 - j) as u32, (k - j) as u32)
        });
        let names_one = |k: usize| terms.loose(fields[k]) > k as u32;
        let each = |(k, on_fields): (usize, Vec<usize>)| FieldRests {
            on_parameters: names_one(k) || on_fields.iter().any(|&j| names_one(j)),
            on_fields,
        };
        on.into_iter().enumerate().map(each).collect()
    }
    fn tuple(&mut self, ty: V, fields: &[V]) -> V {
        self.record_value(ty.val, &vals(fields)).into()
    }
    fn data_type(&mut self, s: SortId, lv: &[Level], ps: &[V], indices: &[V]) -> V {
        self.family(s, lv, ps.iter().chain(indices).map(|v| v.val))
            .into()
    }
    fn id_type(&mut self, level: Level, ty: V, a: V, b: V) -> V {
        let id = |j: &mut Self, it: Prim| j.family((it.id, 0), &[level], [ty.val, a.val, b.val]);
        self.prim().map_or(ty, |it| id(self, it).into())
    }
    fn refl_at(&mut self, _: V, _: V) -> V {
        self.prim()
            .map_or(Val::STAR, |it| Val::con0(it.refl.0))
            .into()
    }
    fn lv_join(&mut self, a: Level, b: Level) -> Level {
        self.el.m.level_max(a, b)
    }
    fn shared_layers(&mut self, target: V, scrutinee: V) -> Option<Layers<K>> {
        self.layers(target, scrutinee)
    }
    fn heads_at_once(&mut self, layers: &Layers<K>, kappa: Level) -> T {
        self.heads_of_layers(layers, kappa)
    }

    fn tele_type(&mut self, tele: &Tele<K>, earlier: &[V]) -> Ask<V> {
        Ok(self.entry_of(tele, &vals(earlier))?.into())
    }
    fn tele_rest(&mut self, tele: &Tele<K>, earlier: &[V]) -> Ask<V> {
        Ok(self.rest_of(tele, &vals(earlier))?.into())
    }
    fn con_tele(&mut self, con: ConId, lv: &[Level], ps: &[V]) -> Ask<ConTele<K>> {
        self.going()?;
        let (decl, levels, ps) = (self.con_decl(con), lv.to_vec(), ps.to_vec());
        let (of, len) = (TeleOf::Fields { con, levels, ps }, decl.fields.len());
        let (fields, dims) = (Tele { of, len }, decl.dims as usize);
        Ok(ConTele { fields, dims })
    }
    fn con_target(&mut self, tele: &ConTele<K>, fields: &[V]) -> Ask<Vec<Typed<V>>> {
        self.target_of(tele, &vals(fields))
    }
    fn ext_at_plainly(&mut self, ty: V, dims: &[V], _: Key) -> Ask<ExtAt<K>> {
        let found = self.ext_at(ty, dims)?;
        self.evaluates |= !found.faces.is_empty();
        Ok(found)
    }
    fn method_type(&mut self, c: ConId, head: &ElimHead<K>, earlier: &[T]) -> Ask<V> {
        Ok(self.type_of_method(c, head, earlier)?.into())
    }
    fn eval(&mut self, t: &T) -> Ask<V> {
        self.going()?;
        Ok(self.value_of(*t).into())
    }

    fn witness_plainly(
        &mut self,
        of: Subject<V>,
        before: X,
        from: &Segment<K>,
        client: Client,
    ) -> Ask<V> {
        let found = self.witness(of, before, from, client)?;
        if let Subject::Type(ty) = of
            && ty.val != found.val
        {
            self.drive.witnessed.push([ty.val, found.val]);
        }
        Ok(found)
    }
    fn probe_stack(&mut self) {
        self.el.m.meter.probe();
    }
    fn here(&self) -> Cx {
        self.cx
    }
    fn seeking(&self) -> bool {
        self.el.wording && !self.told.in_a_trial
    }
    fn apart(&mut self, check: impl FnOnce(&mut Self)) {
        let stop = (std::mem::take(&mut self.stopped), self.first.take());
        let why = (self.refusal.take(), self.drive.waited.take());
        check(self);
        (
            (self.stopped, self.first),
            (self.refusal, self.drive.waited),
        ) = (stop, why);
    }
    fn in_a_trial(&mut self, trial: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.told.in_a_trial, true);
        trial(self);
        self.told.in_a_trial = outer;
    }
    fn reading_no_body(&mut self, f: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.drive.dry, true);
        f(self);
        self.drive.dry = outer;
    }
    fn is_missing(&mut self, case: antt_matches::why::FailedOf<Self>) {
        let (taken, here) = antt_matches::judge::map::Taken::of(case);
        self.a_case_is_missing(&taken, here);
    }
    fn is_empty(&mut self, y: antt_matches::why::WhyEntry<K>) {
        self.a_split_is_empty(y.var);
    }
    fn turns_to_the_cases_of(&mut self, c: ConId) {
        self.drive.cases_of = Some(c);
    }
    fn checks_what_computes(&self) -> bool {
        cfg!(antt_audit_read_back)
    }
    fn debug_check(&mut self, subject: Subject<V>, gone: &Segment<K>) -> Ask<()> {
        if !cfg!(antt_audit_read_back) || self.stopped {
            return Ok(());
        }
        let value = match subject {
            Subject::Type(ty) => Typed::a_type(ty),
            Subject::Value(it) => it,
        };
        let [v, ty] = [value.value, value.ty].map(|it| self.amb(it.val));
        let closed = |j: &mut Self, v| j.el.m.open_in(v) == antt_values::Open::Nothing;
        if !closed(self, v) || !closed(self, ty) {
            return Ok(());
        }
        let (k, free) = (self.cx.k, self.is_free_of(v, gone));
        let a_type = matches!(subject, Subject::Type(_));
        let typed = self.el.m.unaudited(|m| {
            let Ok(t) = m.read_at(
                &Ren::own(k),
                v,
                if a_type { Val::NONE } else { ty },
                k.depth,
            ) else {
                return false;
            };
            // (a call is served beside values of the node's telescope as it stood)
            let dead = |l| {
                m.entry_at(k, l) == Entry::Dead && m.terms.mentions(t, k.depth - 1 - l, k.depth - l)
            };
            match () {
                _ if ty == Val::COF_SORT || (0..k.depth).any(dead) => true,
                _ if a_type => m.sort_in(k, t).is_ok(),
                _ => m.check_in(k, t, ty).is_ok(),
            }
        });
        match free && typed {
            true => Ok(()),
            false => self.stop(Stopped::internal(Fault::IllTypedToAJudgment {
                value,
                asked: None,
            })),
        }
    }
    fn debug_check_of(
        &mut self,
        subject: impl FnOnce(&mut Self) -> Ask<Option<Subject<V>>>,
        gone: &Segment<K>,
    ) -> Ask<()> {
        match cfg!(antt_audit_read_back) {
            true => subject(self)?.map_or(Ok(()), |it| self.debug_check(it, gone)),
            false => Ok(()),
        }
    }
    fn holds(&mut self, bytes: usize) {
        self.el.m.holds_beside(bytes);
    }
    fn takes_steps(&mut self, steps: usize) {
        self.el.m.meter.charge(steps as u64);
        self.el.m.meter.look();
    }

    fn declared(&mut self, s: SortId, _: At) -> Ask<Rc<Declared<K>>> {
        self.facts(s)
    }
    fn declared_by(&mut self, c: ConId, _: At) -> Ask<Rc<Declared<K>>> {
        self.facts_by(c)
    }
    fn target_in_full(&mut self, c: ConId, _: At) -> Ask<Vec<Place<K>>> {
        self.places_of(c, true)
    }

    fn quote(&mut self, v: V) -> Ask<T> {
        self.going()?;
        Ok(self.quote_tm(v))
    }
    fn var(&mut self, x: X) -> T {
        match self.bound(x).class {
            Binder::Proof(_) => self.constant(Node::Star),
            _ => self.node(E::Var(x)),
        }
    }
    fn lam(&mut self, x: X, body: T) -> T {
        self.node(E::Lam(x, self.bound(x).name, body))
    }
    fn pi(&mut self, x: X, dom: T, cod: T) -> T {
        self.node(E::Pi(x, self.bound(x).name, dom, cod))
    }
    fn pi_dim(&mut self, x: X, cod: T) -> T {
        let dom = self.constant(Node::Interval);
        self.pi(x, dom, cod)
    }
    fn ext(&mut self, dims: &[X], family: T, faces: Vec<(Val, T)>) -> T {
        let mut rows = Vec::new();
        for (face, mut value) in faces {
            if let E::Quote(v, k) = self.read(value) {
                let v = self.value_at_a_face(v);
                value = self.node(E::Quote(v, k));
            }
            rows.extend([self.node(E::Quote(face, self.cx.k)), value]);
        }
        let names = Vec::from_iter(dims.iter().map(|&i| self.bound(i).name));
        let names = self.el.m.out().labels(&names);
        let (dims, rows) = (self.vars(dims.iter().copied()), self.run(rows));
        self.node(E::Ext(dims, names, family, rows))
    }
    fn product(&mut self, parts: Vec<T>) -> T {
        self.sigma_tm(Vec::new(), parts)
    }
    fn sigma(&mut self, parts: Vec<(X, T)>) -> T {
        let (binders, parts) = parts.into_iter().unzip();
        self.sigma_tm(binders, parts)
    }
    fn ext_lam(&mut self, dims: &[X], body: T) -> T {
        (dims.iter().rev()).fold(body, |body, &i| {
            self.node(E::ExtLam(i, self.bound(i).name, body))
        })
    }
    fn ext_app(&mut self, e: T, dims: Vec<T>) -> T {
        let dims = self.run(dims);
        self.node(E::ExtApp(e, dims))
    }
    fn coe(&mut self, from: T, to: T, dim: X, line: T, t: T) -> T {
        let parts = self.run([from, to, line, t]);
        self.node(E::Coe(dim, self.bound(dim).name, parts))
    }
    fn app(&mut self, f: T, args: Vec<T>) -> T {
        self.el.m.meter.probe();
        if args.is_empty() {
            return f;
        }
        if let E::Body(takes, body) = self.read(f) {
            assert!(args.len() >= takes as usize, "a body at all its arguments");
            let (now, rest) = args.split_at(takes as usize);
            let now = self.run(now.iter().copied());
            let f = self.node(E::BodyAt(body, now));
            return self.app(f, rest.to_vec());
        }
        let args = self.run(args);
        self.node(E::App(f, args))
    }
    fn elim(
        &mut self,
        head: &ElimHead<K>,
        methods: Vec<T>,
        mut indices: Vec<T>,
        scrutinee: T,
    ) -> T {
        let cases = self.cases(head, methods);
        indices.push(scrutinee);
        self.app(cases, indices)
    }
    fn let_in(&mut self, x: X, ty: T, value: T, body: T) -> T {
        self.node(E::Let(x, self.bound(x).name, ty, value, body))
    }
    fn renamed(&mut self, pairs: Vec<(X, X)>, body: T) -> T {
        let pairs = self.vars(pairs.into_iter().flat_map(|(a, b)| [a, b]));
        self.node(E::Renamed(pairs, body))
    }
    fn let_eliminator(&mut self, e: X, ty: T, head: &ElimHead<K>, methods: Vec<T>, body: T) -> T {
        let cases = self.cases(head, methods);
        self.let_in(e, ty, cases, body)
    }
    fn j(
        &mut self,
        form: JForm,
        l: Level,
        k: Level,
        ty: T,
        a: T,
        motive: T,
        base: T,
        b: T,
        q: T,
    ) -> T {
        let (levels, args) = ([l, k], vec![ty, a, motive, base, b, q]);
        let Some(prim) = self.prim() else {
            return args[0];
        };
        let head = match form {
            JForm::J => {
                let elim = self.eliminator((prim.id, 0), &levels);
                self.closed(elim)
            }
            JForm::JPrime => self.written_out(prim.j_sym, &levels, None),
        };
        self.app(head, args)
    }
    fn refl(&mut self) -> T {
        let refl = self.prim().map_or(Node::Star, |it| Node::Con(it.refl, &[]));
        self.constant(refl)
    }
    fn con_tm(&mut self, c: ConId, lv: &[Level], ps: Vec<T>, fields: Vec<T>) -> T {
        if self.con_decl(c).dims == 0 {
            let fields = self.run(fields);
            return self.node(E::Con(c, fields));
        }
        let lv = self.levels(lv);
        let head = self.constant(Node::PathCon(c, lv));
        self.app(head, [ps, fields].concat())
    }
    fn proj(&mut self, t: T, f: Name) -> T {
        self.node(E::Proj(t, f))
    }
    fn proj_nth(&mut self, t: T, n: usize) -> T {
        let labels = self.places(n + 1);
        self.node(E::Proj(t, self.el.m.terms.labels(labels)[n]))
    }
    fn tuple_tm(&mut self, fields: Vec<T>) -> T {
        let (labels, fields) = (self.places(fields.len()), self.run(fields));
        self.node(E::Rec(labels, fields))
    }
    fn ascribe(&mut self, ty: T, t: T) -> T {
        self.node(E::The(ty, t))
    }
    fn shared(&mut self, term: T, ty: T) -> Ask<T> {
        self.admitted_once(term, ty)
    }
    fn made_once(
        &mut self,
        which: AtAFamily<K>,
        levels: &[Level],
        make: impl FnOnce(&mut Self) -> Ask<T>,
    ) -> Ask<T> {
        self.once(which, levels, make)
    }
    fn id(&mut self, l: Level, ty: T, a: T, b: T) -> T {
        let l = self.levels(&[l]);
        let id = self.prim().map_or(Node::Star, |it| Node::Data(it.id, 0, l));
        let id = self.constant(id);
        self.app(id, vec![ty, a, b])
    }
    /// A motive for each sort; `λ ȳ x. Unit {κ}` at one that computes nothing.
    fn motives(&mut self, head: &ElimHead<K>) -> Vec<T> {
        let sorts = &self.el.m.data(head.sort.0).sorts;
        let each = |(sort, k): (&antt_values::globals::Sort, u32)| {
            if k == head.sort.1 {
                return head.motive;
            }
            if let Some(it) = head.siblings.iter().find(|it| it.0.1 == k) {
                return it.1;
            }
            let unit = self.unit_type(head.motive_level);
            let motive = self.el.m.out().lams(sort.indices.len() as u32 + 1, unit);
            self.closed(motive)
        };
        sorts.iter().zip(0..).map(each).collect()
    }
    fn steps_beside(&mut self, head: &ElimHead<K>, given: &[(SortId, T)]) -> Vec<T> {
        self.other_steps(head, given)
    }
    fn universe(&mut self, lv: Level) -> T {
        self.constant(Node::Type(lv))
    }
    fn unit(&mut self, lv: Level) -> T {
        let unit = self.unit_type(lv);
        self.closed(unit)
    }
    fn derived(&mut self, s: SortId, which: Derived<K>, lv: &[Level], _: At) -> Ask<T> {
        self.derived_tm(s, which, lv)
    }
    fn body(&mut self, leaf: Leaf<K>) -> Ask<T> {
        self.at_a_leaf(leaf)
    }
    fn takes_the_case(&mut self, clause: ClauseId, covers: &Covers<K>) -> Ask<()> {
        self.takes(clause, covers)
    }
    fn read_the_block(&mut self, reading: Reading<K>) -> Ask<()> {
        self.block_alone(reading)
    }
    fn first_stop(&mut self) -> Stopped<K> {
        (self.first.take()).unwrap_or_else(|| Stopped::internal(Fault::NothingStopped))
    }
}
