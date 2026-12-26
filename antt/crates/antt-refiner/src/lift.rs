// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! What is closed over its context: `where` functions, shared parts, questions about dropped text (s4 §4.12, §4.16).

use crate::items::{Body, Question};
use crate::wait::{Ends, Mark as Since, On, Role as Blanks, Speaks, Until};
use crate::{Cx, El, Named, Out, Res, told};
use antt_tree::finding::parts::ReadAgain;
use antt_tree::finding::{
    Aside, CannotInfer, DependsOnUnadmitted, LevelOrigin, Meta, NotYetSupported, Thing,
};
use antt_tree::made::{About, Ask, Opened, Role};
use antt_tree::names::{Made, where_bound};
use antt_tree::syntax::{DeclId, DeclKind, List, Origin, Tm as Text};
use antt_tree::{Finding, Place, looks};
use antt_values::At;
use antt_values::level::FIRST_BLANK;
use antt_values::term::FUZZY;
use antt_values::{self as values, BlankId, DefId, Entry, Name, Node, SymId, Tm, Val};
use std::collections::BinaryHeap;

/// A field's label, its row, and the fixity of the nearest line through which it was found.
pub type Projected = (
    Name,
    Option<antt_tree::Item>,
    Option<antt_tree::rows::Fixity>,
);

#[derive(Default)]
pub struct State {
    /// what stands for a form that cannot be lifted yet, with the form's type and term
    pub forms_that_wait: Vec<(BlankId, [Tm; 2])>,
    /// what stands for a call in a type that is not yet made, and whose text is names alone; if names share it, where their type began
    pub calls_that_wait: Vec<(BlankId, antt_tree::syntax::TmId, Option<Since>)>,
    /// what stands for a term that waits no longer than the type around it is read
    pub end_with_their_type: Vec<(BlankId, antt_tree::syntax::TmId, crate::seal::AtTheEnd)>,
    /// the calls and forms that were read, each with the text at whose end it would stop waiting
    pub read_in_a_type: Vec<(antt_tree::syntax::TmId, u32)>,
    /// what constructors and sections in types have not said, where, and why their text is read again
    pub unsaid: Vec<(On, Thing, Place, Option<ReadAgain>)>,
    /// where a constructor last stated its type
    pub stating_in: Option<Cx>,
    /// how many texts with such an end were begun, and the numbers of those that are being read
    pub begun: u32,
    pub unended: Vec<u32>,
    /// the name under which `where` functions are lifted
    pub path: String,
    /// what the last `open` line names
    pub opened: Option<Vec<Opened>>,
    /// while one is read, the projections
    pub steps: Option<Vec<Projected>>,
    /// that is what the run was made for
    pub answered: bool,
    /// the fields that each line has named
    pub lines: Vec<(DeclId, Vec<Option<antt_tree::Item>>)>,
    /// in a sketch, where the body of each `where` function began and ended
    bodies: Vec<[Since; 2]>,
    /// what was open in a term that a compiled match has left out
    left_out: Option<On>,
    /// how often a `where` function was read
    readings: u32,
    helpers: Vec<(u32, Helper)>,
    /// for each of them the first of the run in which each follows the one before; their places by declaration
    runs: Vec<u32>,
    places_of: values::Map<DeclId, Vec<u32>>,
    /// the heads of all that was lifted, in order
    pub heads: Vec<Tm>,
    /// the places in `heads` of `where` functions
    wheres: values::Map<DefId, usize>,
    /// the same of calls' terms and shared parts, in a group that holds a form
    called: values::Map<DefId, usize>,
    /// the places in `heads` of `where` functions that solutions hold written out, by the term
    written_out: values::Map<Tm, usize>,
    /// the places in `heads` of shared parts, by type and term
    parts: values::Map<[Tm; 2], usize>,
    /// the names of `where` functions, and of each the numbers of its repetitions
    names: Vec<String>,
    repetitions: values::Map<String, Vec<u32>>,
    /// how many shared parts, and terms of calls, have names
    shared: [u32; 2],
    /// the blanks that are written as calls, with their terms
    solutions: Vec<(BlankId, At)>,
    /// the terms that have waited in the text of a form, as they were built
    pub waited: values::Map<BlankId, At>,
    stamps: values::Map<[u64; 5], u32>,
    /// what is computed now is for a form, which names no `where` function
    pub for_a_form: bool,
    /// the text in hand is that of a twin or `use` line that a form may name
    pub for_a_twin: bool,
    /// the text in hand is a statement, whose body may rule the twin out
    pub states: bool,
    pub forms: crate::seal::Forms,
    owed: Vec<Owed>,
}

/// A `where` function, at the variables of its clause: a term and its type in the context of its block.
#[derive(Clone, Copy)]
pub struct Helper {
    pub decl: DeclId,
    pub tm: Tm,
    pub ty: Tm,
    pub cx: Cx,
    pub skeleton: u32,
}

/// The term with what `done` has for its closed parts. No variable moves.
fn with_closed(m: &mut values::Machine, t: Tm, done: &mut values::Map<Tm, Tm>) -> Tm {
    if let Some(&known) = done.get(&t) {
        return known;
    }
    m.deeper();
    let kids = m.terms.children(t);
    let new = Vec::from_iter(kids.iter().map(|&it| with_closed(m, it, done)));
    let new = if new == kids {
        t
    } else {
        m.out().remake(t, &new)
    };
    done.insert(t, new);
    new
}

/// Text that is in no term: a type, or a term with its type.
pub struct Owed {
    cx: Cx,
    tm: Tm,
    ty: Option<Tm>,
    at: Place,
    /// something was open where it was read
    kept: bool,
}

impl Owed {
    pub fn parts(&self) -> (Cx, Tm, Option<Tm>, Place) {
        (self.cx, self.tm, self.ty, self.at)
    }
}

#[derive(Clone, Copy)]
pub struct Mark {
    put: looks::Mark,
    /// of names, heads, lines and solutions
    lists: [usize; 4],
    shared: [u32; 2],
    forms: crate::seal::FormsMark,
    owed: usize,
    read: usize,
    mentioned: usize,
    own: usize,
    made: usize,
}

/// What keeps a term from being closed.
#[derive(Clone, Copy)]
pub enum Unclosed {
    Open(On),
    /// it names the entry of this level, which a match has left behind
    Dead(u32),
}

/// The entries of a context that some terms need, as a telescope of their own.
pub struct Closing {
    /// name and type, and the value of a `let`
    binders: Vec<(Name, Tm, Option<Tm>)>,
    /// what the closed term is applied to, in the context
    pub args: Vec<Tm>,
    /// the new level of each entry
    to: values::Map<u32, u32>,
    depth: u32,
    env: values::Scope,
    /// no variable was given a value
    as_it_is: bool,
    /// those of which the first binders are proofs
    symbols: Vec<SymId>,
    /// the terms, solutions put in, in the context
    pub terms: Vec<Tm>,
}

impl Closing {
    /// The terms that follow stand where more symbols hold.
    pub fn stands_in(&mut self, inner: Cx) {
        self.env = inner.k.env;
    }

    pub fn levels(&self) -> Vec<u32> {
        self.to.sorted().into_iter().map(|it| *it.0).collect()
    }

    pub fn keeps(&self, level: u32) -> bool {
        self.to.contains_key(&level)
    }
}

impl El<'_, '_> {
    pub fn lifts_mark(&mut self) -> Mark {
        Mark {
            put: self.looks.mark(),
            mentioned: self.items.mentioned,
            own: self.items.own.len(),
            lists: [
                self.lifts.names.len(),
                self.lifts.heads.len(),
                self.lifts.lines.len(),
                self.lifts.solutions.len(),
            ],
            shared: self.lifts.shared,
            forms: self.lifts.forms.mark(),
            owed: self.lifts.owed.len(),
            read: self.lifts.read_in_a_type.len(),
            made: self.told.made.len(),
        }
    }

    /// What was put, named and owed since the mark is withdrawn.
    pub fn lifts_back_to(&mut self, mark: Mark) {
        self.looks.back_to(mark.put);
        self.items.mentioned = mark.mentioned;
        self.items.writer.mentions.truncate(mark.mentioned);
        for k in mark.made..self.told.made.len() {
            self.m.stays_open(self.told.made[k].0);
        }
        (self.items.withdrawn).extend(self.items.own.drain(mark.own..));
        // (what an inner mark withdrew may name these)
        (self.told.withdrawn).splice(..0, self.told.made.drain(mark.made..));
        for name in self.lifts.names.drain(mark.lists[0]..) {
            (self.lifts.repetitions.get_mut(&name)).map(Vec::pop);
        }
        self.lifts.heads.truncate(mark.lists[1]);
        self.lifts.stamps.clear();
        self.lifts.wheres.retain(|_, k| *k < mark.lists[1]);
        self.lifts.called.retain(|_, k| *k < mark.lists[1]);
        self.lifts.written_out.retain(|_, k| *k < mark.lists[1]);
        self.lifts.parts.retain(|_, k| *k < mark.lists[1]);
        self.lifts.lines.truncate(mark.lists[2]);
        let respelled = self.lifts.solutions.split_off(mark.lists[3]);
        for &(b, term) in respelled.iter().rev() {
            self.m.respell(b, term);
        }
        if !respelled.is_empty() {
            self.m.forget_spellings();
        }
        self.lifts.shared = mark.shared;
        self.lifts.forms.back_to(mark.forms);
        self.lifts.owed.truncate(mark.owed);
        self.lifts.read_in_a_type.truncate(mark.read);
    }

    /// The same; but what was put stays if the type that is to stand names some of it.
    pub fn lifts_back_to_but_for(&mut self, ty: Tm, mark: Mark) {
        let made = &self.items.own[mark.own..];
        let is_new = |it: Node| matches!(it, Node::Def(d, _) if made.iter().any(|it| it.0 == d));
        match values::data::any_node(self.m.terms, ty, &mut Default::default(), is_new) {
            true => self.lifts.owed.truncate(mark.owed),
            false => self.lifts_back_to(mark),
        }
    }

    pub fn lifted_so_far(&self) -> usize {
        self.lifts.heads.len()
    }

    pub fn has_lifted_nothing(&self) -> bool {
        self.lifts.heads.is_empty() && self.no_form_is_read()
    }

    /// The free variables of a term that holds no blank.
    pub fn free_in(&self, t: Tm) -> Vec<u32> {
        let terms = self.m.terms;
        if terms.flags(t) & FUZZY != 0 {
            return terms.all_free(t);
        }
        let (mask, near) = (terms.mask(t), 0..terms.loose(t).min(63));
        let far = if mask >> 63 == 1 {
            terms.far(t).expect("listed")
        } else {
            &[]
        };
        near.filter(|x| mask >> x & 1 == 1)
            .chain(far.iter().copied())
            .collect()
    }

    fn left_open(&mut self, t: Tm) -> Option<On> {
        (self.m.first_in_term(t)).map(|it| it.map_or_else(On::Level, On::Blank))
    }

    /// A blank that was given up, in a term in which nothing is open.
    fn given_up_in(&self, mut t: Tm) -> Option<BlankId> {
        while self.m.terms.hole(t) {
            if let Node::Blank(b) = self.m.node(t) {
                return Some(b);
            }
            t = (self.m.terms.kids(t).map(|it| it.0)).find(|&it| self.m.terms.hole(it))?;
        }
        None
    }

    /// `bare`: it names no `let`.
    fn closed_reading(&mut self, mut k: values::Cx, v: Val, bare: bool) -> Result<Tm, Unclosed> {
        if bare {
            k.lets = Val::NONE;
        }
        let t = self.m.quote(k, v);
        self.left_open(t)
            .map_or(Ok(t), |on| Err(Unclosed::Open(on)))
    }

    /// The value with the values of `let`s, and all computed but calls (of what is not a name for a tactic's term or a shared part nor, for a form, a `where` function), and coercions and compositions that stand by themselves in what is no data type.
    /// None: it holds a hole, computing has left a part without its type, or it is a closed part of a twin's statement and takes long.
    pub fn computed(&mut self, mut k: values::Cx, v: Val, ty: Val) -> Option<Tm> {
        const FOR_A_TWIN: u64 = 1 << 16;
        k.lets = Val::NONE;
        if self.sketch && self.m.open_in(v) == values::Open::Terms {
            let mut open = Vec::new();
            self.open_in_value(v, &mut open);
            let hole = |&on: &On| matches!(on, On::Blank(b) if self.role(b) == Blanks::Hole);
            (!open.iter().any(hole)).then_some(())?;
        }
        // (what names no variable decides no twin's parameters)
        let closed = |el: &mut Self| {
            let t = el.m.quote_at(k, v, ty);
            !el.m.terms.hole(t) && el.m.terms.loose(t) == 0
        };
        match self.lifts.states && !self.lifts.for_a_form && closed(self) {
            true => {
                values::view::within(self, |el| el.m, FOR_A_TWIN, |el| el.all_computed(k, v, ty))?
            }
            false => self.all_computed(k, v, ty),
        }
    }

    fn all_computed(&mut self, k: values::Cx, v: Val, ty: Val) -> Option<Tm> {
        let (way, stamp) = (values::Way::Normal, self.stamp_of_the_computed(k));
        // (what a form takes turns on shares of the steps)
        let anywhere = match self.group_holds_a_form() {
            true => 0,
            false => self.stamp_of_the_computed(self.m.outer(k, 0)),
        };
        let wheres = self.lifts.for_a_form.then(|| self.lifts.wheres.sorted());
        let through = wheres.into_iter().flatten();
        let through = through.chain(self.lifts.called.sorted());
        let through = through.map(|it| *it.0).collect();
        let mut by = values::Ren {
            way,
            stamp,
            anywhere,
            through,
            at_data: true,
            ..values::Ren::own(k)
        };
        let t = self.m.read_at(&by, v, ty, k.depth).ok()?;
        let mut t = self.m.as_computed(t);
        if self.lifts.for_a_form {
            return Some(t);
        }
        let twin = self.lifts.for_a_twin;
        if twin && self.m.terms.weight(t) < u8::MAX && !self.is_short(t) {
            (by.closed_too, by.stamp, by.anywhere) = (true, self.m.stamp(), 0);
            let all = self.m.read_at(&by, v, ty, k.depth).ok();
            t = all.map_or(t, |it| self.m.as_computed(it));
        }
        // (elsewhere only what it names counts, and whether a twin may hold it)
        let plain = self.m.read_at(&values::Ren::own(k), v, ty, k.depth).ok();
        let plain = plain.map(|it| self.m.zonk(k, it));
        let plain = plain.map(|it| self.m.as_computed(it));
        let plain = plain.filter(|&it| self.free_in(it) == self.free_in(t));
        let alike = |&it: &Tm| it == t || !twin || self.is_short(it) || !self.is_short(t);
        Some(plain.filter(alike).unwrap_or(t))
    }

    /// Readings in one context share what they have read.
    fn stamp_of_the_computed(&mut self, k: values::Cx) -> u32 {
        let through = if self.lifts.for_a_form {
            1 + self.lifts.heads.len()
        } else {
            0
        };
        let (list, binders) = (k.env.list.0, self.m.binders_of(k, k.depth).0);
        let key = [
            list,
            binders,
            k.held().0.into(),
            k.depth.into(),
            (self.lifts.called.len() as u64) << 32 | through as u64,
        ];
        *(self.lifts.stamps.entry(key)).or_insert_with(|| self.m.stamp())
    }

    /// The `computed` term, or else the value as it is written.
    pub fn computed_reading(&mut self, mut k: values::Cx, v: Val, ty: Val) -> Result<Tm, Unclosed> {
        k.lets = Val::NONE;
        let t = (self.computed(k, v, ty)).unwrap_or_else(|| self.m.quote_at(k, v, ty));
        self.left_open(t)
            .map_or(Ok(t), |on| Err(Unclosed::Open(on)))
    }

    /// The term with its solutions put in, each read in that way; `named`: also those that have names.
    pub fn with_computed_solutions(&mut self, cx: Cx, t: Tm, named: bool) -> Tm {
        let t = self.computed_in(t, named, &mut Default::default());
        self.m.zonk(cx.k, t)
    }

    /// The same for a part that is finished before the form, helper or twin around it; nothing else is put in.
    pub fn computed_ahead(&mut self, cx: Cx, t: Tm) -> Tm {
        let twin = self.lifts.for_a_twin;
        if !(twin || self.infers_by_value(cx) && self.group_holds(crate::text::UNFOLD)) {
            return t;
        }
        let form = self.ambient(cx).in_a_form;
        let outer = std::mem::replace(&mut self.lifts.for_a_form, form);
        let t = self.computed_in(t, false, &mut Default::default());
        self.lifts.for_a_form = outer;
        t
    }

    /// A term that has waited is text, with solutions of its own.
    fn computed_in(&mut self, t: Tm, named: bool, read: &mut values::Map<BlankId, At>) -> Tm {
        fn in_place(m: &mut values::Machine, t: Tm) -> Tm {
            m.meter.probe();
            m.rewrite(t, &mut |m, t, _| match m.node(t) {
                _ if !m.terms.hole(t) => Some(t),
                Node::Moved(inner, with) => {
                    let here = m.instantiate(inner, with);
                    Some(in_place(m, here))
                }
                _ => None,
            })
        }
        self.m.meter.probe();
        let (t, mut all) = (in_place(self.m, t), Vec::new());
        values::data::any_node(self.m.terms, t, &mut Default::default(), |n| {
            all.extend(if let Node::Blank(b) = n {
                Some(b)
            } else {
                None
            });
            false
        });
        all.retain(|&b| named || !self.lifts.solutions.iter().any(|it| it.0 == b));
        for b in all {
            let row = self.m.row(b);
            let (cx, ty, guard, value) = (row.cx, row.ty, row.guard, self.m.solution(b));
            let it = match (value, self.lifts.waited.get(&b)) {
                _ if read.contains_key(&b) => None,
                (Some(_), Some(&At { tm, cx })) => Some((self.computed_in(tm, named, read), cx)),
                (Some(v), None) if !guard => {
                    let found = self.computed_reading(cx, v, ty).ok();
                    if found.is_none() {
                        self.m.stays_a_name(b);
                    }
                    found.map(|t| (t, cx))
                }
                _ => None,
            };
            read.extend(it.map(|(tm, cx)| (b, At { tm, cx })));
        }
        self.m.rewrite(t, &mut |m, t, _| match m.node(t) {
            Node::Blank(b) if let Some(&it) = read.get(&b) => Some(m.in_place_of(t, it)),
            _ => (!m.terms.hole(t)).then_some(t),
        })
    }

    /// The support of the terms in `cx`, behind a proof of each of `symbols`. `in_order`: `let`s keep their places; else they come last,
    /// and no binder's type names one.
    pub fn closing(
        &mut self,
        cx: Cx,
        symbols: &[SymId],
        terms: &[Tm],
        in_order: bool,
    ) -> Result<Closing, Unclosed> {
        self.closing_with(cx, symbols, terms, (in_order, false), &|_| false, &[])
    }

    /// `closing`, with the `let`s at `variables` taken as variables.
    /// `computed`: the entries are read so, and their spelling decides nothing. `given`: variables that become `let`s of these terms, in their places.
    pub fn closing_with(
        &mut self,
        cx: Cx,
        symbols: &[SymId],
        terms: &[Tm],
        (in_order, computed): (bool, bool),
        variables: &dyn Fn(u32) -> bool,
        given: &[(u32, Tm)],
    ) -> Result<Closing, Unclosed> {
        let (depth, mut wanted) = (cx.depth(), BinaryHeap::new());
        if let Some(on) = terms.iter().find_map(|&t| self.left_open(t)) {
            return Err(Unclosed::Open(on));
        }
        self.m.given_up_met = None;
        let terms = Vec::from_iter(terms.iter().map(|&t| self.m.zonk(cx.k, t)));
        let gone = self.m.given_up_met.take();
        if let Some(gone) = gone.or_else(|| terms.iter().find_map(|&t| self.given_up_in(t))) {
            return Err(Unclosed::Open(On::Blank(gone)));
        }
        for &t in &terms {
            wanted.extend(self.free_in(t).into_iter().map(|x| depth - 1 - x));
        }
        if computed || self.ambient(cx).assumed != 0 {
            let assumed =
                |&l: &u32| matches!(self.m.entry_at(cx.k, l), Entry::Proof | Entry::Fixed);
            wanted.extend(self.m.cube_levels(cx.k).filter(assumed));
        }
        let (mut found, mut levels) = (Vec::new(), Vec::new());
        while let Some(l) = wanted.pop() {
            if levels.last() == Some(&l) {
                continue;
            }
            levels.push(l);
            let (mut kind, outer) = (self.m.entry_at(cx.k, l), self.m.outer(cx.k, l));
            if kind == Entry::Let && variables(l) {
                kind = Entry::Var;
            }
            let (of, value) = (self.m.type_at(cx.k, l), self.m.value_at(cx.k, l));
            let ty = match kind {
                Entry::Dead => return Err(Unclosed::Dead(l)),
                _ if computed => self.computed_reading(outer, of, Val::NONE)?,
                Entry::Var | Entry::Proof if !in_order => self.closed_reading(outer, of, true)?,
                _ => self.closed_reading(outer, of, false)?,
            };
            let value = match kind {
                _ if let Some(it) = given.iter().find(|it| it.0 == l) => {
                    kind = Entry::Let;
                    Some(it.1)
                }
                Entry::Let if computed => Some(self.computed_reading(outer, value, of)?),
                Entry::Let | Entry::Fixed => Some(self.closed_reading(outer, value, false)?),
                _ => None,
            };
            for t in [ty].into_iter().chain(value) {
                wanted.extend(self.free_in(t).into_iter().map(|x| l - 1 - x));
            }
            found.push((l, kind, ty, value));
        }
        let named = self.names_at(cx, &levels);
        let mut it = Closing {
            binders: Vec::new(),
            args: Vec::new(),
            to: Default::default(),
            depth,
            env: cx.k.env,
            as_it_is: given.is_empty(),
            symbols: symbols.to_vec(),
            terms,
        };
        let (star, psi) = (self.mk(Node::Star), self.m.name("ψ"));
        for &p in symbols {
            let phi = self.mk(Node::Sym(p));
            (it.binders).push((psi, self.mk(Node::PrfSort(phi)), None));
            it.args.push(star);
        }
        let mut all = Vec::from_iter(found.into_iter().zip(named).rev());
        if !in_order {
            // (a `let` that a binder's type still names keeps its place)
            let (mut early, late) = (Vec::new(), |l, kind| kind == Entry::Let || variables(l));
            for &((l, kind, ty, value), _) in all.iter().rev() {
                if !late(l, kind) || early.contains(&l) {
                    let named = [ty].into_iter().chain(value).flat_map(|t| self.free_in(t));
                    early.extend(named.map(|x| l - 1 - x));
                }
            }
            let last = |l, kind| (kind == Entry::Let, variables(l));
            all.sort_by_key(|it| match early.contains(&it.0.0) {
                true => Default::default(),
                false => last(it.0.0, it.0.1),
            });
        }
        for ((l, kind, ty, value), name) in all {
            let ty = self.moved(&it, ty, l, it.binders.len());
            let value = value.map(|t| {
                self.moved(
                    &it,
                    t,
                    l,
                    it.binders.len() + usize::from(kind == Entry::Fixed),
                )
            });
            it.to.insert(l, it.binders.len() as u32);
            it.binders
                .push((name, ty, value.filter(|_| kind == Entry::Let)));
            match kind {
                Entry::Let => {}
                Entry::Proof => it.args.push(star),
                _ => it.args.push(self.m.out().var(depth - 1 - l)),
            }
            if kind == Entry::Fixed {
                let (x, value) = (self.m.out().var(0), value.expect("its value"));
                let phi = match self.m.node(value) {
                    Node::Top => x,
                    _ => self.mk(Node::Eq(x, value)),
                };
                (it.binders).push((psi, self.mk(Node::PrfSort(phi)), None));
                it.args.push(star);
            }
        }
        Ok(it)
    }

    /// The names of the entries of these levels, which descend.
    pub fn names_at(&self, cx: Cx, levels: &[u32]) -> Vec<Name> {
        let (mut names, mut left) = (vec![None; levels.len()], levels.len());
        for (_, named, name) in self.names_of(cx) {
            if let Named::Level(l) = named
                && let Ok(k) = levels.binary_search_by(|it| l.cmp(it))
                && names[k].is_none()
            {
                (names[k], left) = (Some(name), left - 1);
            }
            if left == 0 {
                break;
            }
        }
        names.into_iter().map(Option::unwrap_or_default).collect()
    }

    /// A term under the first `from` entries of the context, under the first `to` binders.
    fn moved(&mut self, c: &Closing, t: Tm, from: u32, to: usize) -> Tm {
        assert!(!self.m.terms.hole(t), "nothing is open in what is closed");
        let stays = |x: u32| {
            c.to.get(&(from - 1 - x))
                .is_some_and(|&l| to as u32 - 1 - l == x)
        };
        match self.free_in(t).into_iter().all(stays) {
            true => t,
            false => (self
                .m
                .renamed(t, [from, to as u32], &|l| c.to.get(&l).copied()))
            .expect("it is closed over all that it names"),
        }
    }

    /// Under the binders; unlike `pi_over` and `lam_over`, it owes `antt_values::hold` nothing.
    pub(crate) fn over(&mut self, c: &Closing, t: Tm, lam: bool) -> Tm {
        let lets = c
            .binders
            .iter()
            .rev()
            .take_while(|it| it.2.is_some())
            .count();
        let bound = c.binders.len() - lets;
        let named = self
            .free_in(t)
            .into_iter()
            .any(|x| c.to[&(c.depth - 1 - x)] as usize >= bound);
        let all = &c.binders[..if named || lam { c.binders.len() } else { bound }];
        let t = self.moved(c, t, c.depth, all.len());
        all.iter().rev().fold(t, |t, &(x, a, value)| match value {
            Some(value) => self.m.out().let_in(x, a, value, t),
            None if lam => {
                let binder = self.binder_for(a);
                self.m.out().lam(x, binder, t)
            }
            None => self.m.out().pi(x, a, t),
        })
    }

    /// A type of the context, closed.
    pub fn pi_over(&mut self, c: &Closing, t: Tm) -> Tm {
        let closed = self.over(c, t, false);
        self.hold_closed(c, closed, t, Tm(0));
        closed
    }

    fn hold_closed(&mut self, c: &Closing, closed: Tm, t: Tm, ty: Tm) {
        if c.as_it_is {
            (self.m).hold_closed((c.env, c.depth), [closed, t, ty], &c.args);
        }
    }

    /// A term of the context, closed.
    pub fn lam_over(&mut self, c: &Closing, t: Tm) -> Tm {
        let closed = self.over(c, t, true);
        let typed = c.terms.get(1) == Some(&t);
        self.hold_closed(c, closed, t, if typed { c.terms[0] } else { Tm(0) });
        closed
    }

    pub fn not_closed(
        &mut self,
        cx: Cx,
        why: Unclosed,
        at: Place,
        open: impl FnOnce(Meta) -> Finding,
    ) -> Finding {
        match why {
            Unclosed::Open(on) => open(told::meta(on)),
            Unclosed::Dead(level) => {
                let argument = Thing::Bare(told::sym(self.names_at(cx, &[level])[0]));
                NotYetSupported::MentionsAnArgumentNotShared { argument }.at(at)
            }
        }
    }

    /// A term with its type becomes a definition over what they need; returns its call.
    pub fn lift(
        &mut self,
        cx: Cx,
        role: Role,
        whole: &str,
        [mut ty, mut tm]: [Tm; 2],
        at: Place,
    ) -> Res<Result<Tm, Unclosed>> {
        self.m.meter.probe();
        let named = self.infers_by_value(cx) && self.group_holds(crate::text::UNFOLD);
        // (a shared part that names no variable takes no face)
        let open = [ty, tm].iter().any(|&t| self.m.terms.loose(t) > 0);
        let computed = role == Role::Where || role == Role::Shared && named && open;
        let symbols = self.symbols(cx);
        if computed && [ty, tm].iter().all(|&t| self.left_open(t).is_none()) {
            [ty, tm] = [ty, tm].map(|t| self.with_computed_solutions(cx, t, false));
        }
        let c = match self.closing_with(cx, &symbols, &[ty, tm], (false, computed), &|_| false, &[])
        {
            Ok(c) => c,
            Err(why) => return Ok(Err(why)),
        };
        // (beside a hole no one waits for it)
        if let Some(on) = self.lifts.left_out.filter(|_| self.holes_met() > 0) {
            let star = self.mk(Node::Star);
            let gap = |it: Node| matches!(it, Node::The(a, b) if [a, b] == [star; 2]);
            if values::data::any_node(self.m.terms, c.terms[1], &mut Default::default(), gap) {
                return Ok(Err(Unclosed::Open(on)));
            }
        }
        self.put_closed(&c, role, whole, at).map(Ok)
    }

    /// What stands for a term that a compiled match cannot hold. It is as open as the term.
    pub fn a_gap_for(&mut self, tm: Tm) -> Tm {
        let open = self.m.first_in_term(tm);
        let open = open.map(|it| it.map_or_else(On::Level, On::Blank));
        self.lifts.left_out = self.lifts.left_out.or(open);
        let star = self.mk(Node::Star);
        self.mk(Node::The(star, star))
    }

    /// The definition of the second term at the first; returns its call.
    pub fn put_closed(&mut self, c: &Closing, role: Role, whole: &str, at: Place) -> Res<Tm> {
        let (ty, tm) = (self.pi_over(c, c.terms[0]), self.over(c, c.terms[1], true));
        let both = |m: &mut values::Machine| {
            let called = m.out().app(tm, &c.args);
            [called, c.terms[1]].map(|t| m.eval_in(c.env, t))
        };
        (self.m).audit("a lifted term", c.depth, Val::NONE, both, &[tm, c.terms[1]]);
        let both = |m: &mut values::Machine| {
            let args = Vec::from_iter(c.args.iter().map(|&t| m.eval_in(c.env, t)));
            let (whole, args) = (m.eval_in(c.env, ty), m.run_of(&args));
            [m.along(whole, args, false), m.eval_in(c.env, c.terms[0])]
        };
        (self.m).audit("a lifted type", c.depth, Val::NONE, both, &[ty, c.terms[0]]);
        // (equal parts are admitted once)
        let known = self
            .lifts
            .parts
            .get(&[ty, tm])
            .filter(|_| role == Role::Shared);
        if let Some(&head) = known.and_then(|&k| self.lifts.heads.get(k)) {
            return Ok(self.m.out().app(head, &c.args));
        }
        let tm = match role {
            Role::Where => self.with_types_named(&c.symbols, tm, at)?,
            _ => tm,
        };
        self.hold_closed(c, tm, c.terms[1], c.terms[0]);
        let head = self.put_own(role, whole, ty, Body::Defined(tm), at)?.1;
        if let Some((d, _)) = self.m.terms.def(head).filter(|_| role == Role::Where) {
            self.lifts.wheres.insert(d, self.lifts.heads.len());
            self.m.stays_open(d);
        }
        let beside_a_form = matches!(role, Role::Call | Role::Shared)
            && !c.args.is_empty()
            && self.group_holds(crate::text::UNFOLD);
        if let Some((d, _)) = self.m.terms.def(head).filter(|_| beside_a_form) {
            self.lifts.called.insert(d, self.lifts.heads.len());
            self.m.stays_open(d);
        }
        if role == Role::Shared {
            self.lifts.parts.insert([ty, tm], self.lifts.heads.len());
        }
        self.lifts.heads.push(head);
        Ok(self.m.out().app(head, &c.args))
    }

    /// The term with the `where` functions of the declaration in hand, and their parts that have names, written out.
    pub fn without_helpers(&mut self, t: Tm) -> Tm {
        let (mut named, mut bodies) = (self.helpers_in(t, true), values::Map::default());
        named.sort_unstable();
        let out = |m: &mut values::Machine, bodies: &values::Map<Tm, Tm>, t| {
            m.rewrite(t, &mut |_, it, _| bodies.get(&it).copied())
        };
        for (k, named_by, body) in named {
            let body = out(self.m, &bodies, body);
            bodies.extend([(self.lifts.heads[k], body), (named_by, body)]);
        }
        if bodies.is_empty() {
            t
        } else {
            out(self.m, &bodies, t)
        }
    }

    pub fn names_a_helper(&mut self, t: Tm) -> bool {
        !self.helpers_in(t, true).is_empty()
    }

    /// The lifted `where` functions that the term names or holds written out, each with that node and its body; `all`: and those that
    /// they name, and the names of parts.
    fn helpers_in(&mut self, t: Tm, all: bool) -> Vec<(usize, Tm, Tm)> {
        let (mut found, mut work, mut seen) = (Vec::new(), vec![t], values::Set::default());
        let none = self.lifts.wheres.is_empty() && self.lifts.called.is_empty();
        while let Some(t) = work.pop().filter(|_| !none) {
            self.m.meter.walk(1);
            let (terms, lifts) = (self.m.terms, &self.lifts);
            let part = |d| lifts.called.get(&d).filter(|_| all);
            let named = (terms.def(t)).and_then(|it| lifts.wheres.get(&it.0).or(part(it.0)));
            if let Some(&k) = named.or(lifts.written_out.get(&t)) {
                let d = terms.def(lifts.heads[k]).expect("a definition").0;
                let body = self.m.body_text(d, values::Held::NONE).expect("a body");
                found.push((k, t, body));
                work.extend((all && seen.insert(body)).then_some(body));
            } else {
                work.extend(terms.kids(t).map(|it| it.0).filter(|&it| seen.insert(it)));
            }
        }
        found
    }

    /// A value as a blank takes it: a call of a `where` function of the declaration in hand is opened at its head.
    pub fn as_a_solution(&mut self, mut v: Val) -> Val {
        while !self.lifts.wheres.is_empty() && v.waits() {
            let head = self.m.principal_of(v);
            let values::View::Call(d, ..) = self.m.view(head) else {
                break;
            };
            if !self.lifts.wheres.contains_key(&d) {
                break;
            }
            v = self.m.step(v);
            v = self.m.open(v);
        }
        v
    }

    pub fn name_of_a_call(&mut self) -> String {
        self.lifts.shared[1] += 1;
        Made::Call(self.lifts.shared[1]).below(&self.decls.first)
    }

    /// What the members of a block share. None: something in it is open.
    pub fn lift_shared(&mut self, cx: Cx, ty: Tm, tm: Tm, at: Place) -> Res<Option<Tm>> {
        let whole = Made::Shared(self.lifts.shared[0]).below(&self.decls.first);
        let before = self.lifts.heads.len();
        let found = self.lift(cx, Role::Shared, &whole, [ty, tm], at)?.ok();
        self.lifts.shared[0] += u32::from(self.lifts.heads.len() > before);
        Ok(found)
    }

    /// A finished body that is very long as a tree, with names for the large closed types that it holds twice. It stands under `symbols`.
    pub fn with_types_named(&mut self, symbols: &[SymId], body: Tm, at: Place) -> Res<Tm> {
        const LONG: u64 = if cfg!(antt_all_shared) { 300 } else { 100_000 };
        type Met = values::Map<Tm, (u64, u32)>;
        fn size(m: &mut values::Machine, t: Tm, met: &mut Met, order: &mut Vec<Tm>) -> u64 {
            if m.terms.weight(t) < u8::MAX {
                return m.terms.weight(t).into();
            }
            if let Some(it) = met.get_mut(&t) {
                it.1 += 1;
                return it.0;
            }
            m.meter.probe();
            let parts = m.terms.children(t).iter();
            let all = parts.fold(1, |n: u64, &it| n.saturating_add(size(m, it, met, order)));
            met.insert(t, (all, 1));
            order.push(t);
            all
        }
        let (mut met, mut order) = Default::default();
        if self.m.terms.hole(body) || size(self.m, body, &mut met, &mut order) <= LONG {
            return Ok(body);
        }
        let (empty, terms) = (self.empty_cx(), self.m.terms);
        let under = (!symbols.is_empty()).then(|| self.unfolding(empty, symbols));
        let mut named = values::Map::default();
        for t in order {
            let former = matches!(
                terms.node(terms.app(t).map_or(t, |it| it.0)),
                Node::Pi(..) | Node::RecTy(..) | Node::Data(..) | Node::Record(..)
            );
            if !former || met[&t].1 < 2 || terms.loose(t) > 0 {
                continue;
            }
            let short = (self.m).rewrite(t, &mut |_, it, _| named.get(&it).copied());
            let sort = |cx: Cx| Some((cx, self.m.sort_in(cx.k, short).ok()?));
            if terms.weight(short) >= 64
                && let Some((cx, values::Sort::Kan(level))) =
                    [empty].into_iter().chain(under).find_map(sort)
            {
                let universe = self.mk(Node::Type(level));
                let found = self.lift_shared(cx, universe, short, at)?;
                named.extend(found.map(|it| (t, it)));
            }
        }
        Ok(match named.is_empty() {
            true => body,
            false => (self.m).rewrite(body, &mut |_, it, _| named.get(&it).copied()),
        })
    }

    /// At the group's end, a body that would outgrow its parts calls the functions that were found for it, so that conversion
    /// may go by their arguments, and names the links of a chain of types.
    pub fn lift_solutions(&mut self, body: Tm) -> Res {
        let mut all = self.m.applied_twice(body);
        all.retain(|&b| {
            // (a type that was found stands behind a blank that only names it)
            let found = self.m.row(b).origin != u32::MAX && self.m.is_a_link(b);
            let (origin, here) = (self.origin(b), self.ambient(self.origin(b).cx));
            let named = origin.role == Blanks::Unknown
                && found
                && !(here.in_a_form || self.lifts.for_a_twin);
            (origin.role == Blanks::Free || named) && !here.declared_type
        });
        let short = match all.is_empty() {
            true => Default::default(),
            false => self.m.short_somewhere(),
        };
        for b in all {
            let (row, origin) = (self.m.row(b), self.origin(b));
            let (names, k, ty, at) = (origin.cx, row.cx, row.ty, origin.at);
            let cx = self.with_values(names, k);
            let (stated, term) = (self.quote(cx, ty), self.m.own_term(b));
            // (what holds a recursive call as it is written stays where the function is in scope)
            let whole = self.m.zonk(cx.k, term.tm);
            let calls = |&(_, l): &(_, u32)| {
                l < cx.depth() && self.m.terms.mentions(whole, cx.index(l), cx.index(l) + 1)
            };
            // (nor is that named which would stay folded to whoever opens the body)
            if self.functions_around(cx).iter().any(calls) || self.ends_in_cases(cx, whole, ty) {
                continue;
            }
            // (its name may ask for no more than each of its places gives)
            let [from, to] = [b.0, b.0 + 1].map(|b| short.partition_point(|it| it.0.0 < b));
            if from < to {
                let named = self.free_in(whole);
                let terms = self.m.terms;
                let lacks = |&(_, l): &(_, u32), c: &Closing| match l {
                    u32::MAX => (c.args.iter())
                        .any(|&it| terms.var(it).is_some_and(|x| !named.contains(&x))),
                    l => c.keeps(l),
                };
                let c = self.closing(cx, &[], &[stated, whole], false);
                if c.is_ok_and(|c| short[from..to].iter().any(|it| lacks(it, &c))) {
                    continue;
                }
            }
            if let Some(call) = self.lift_shared(cx, stated, term.tm, at)? {
                let [named, written] = [call, whole].map(|t| self.eval(cx, t));
                if !self.m.conv(cx.depth() as usize, ty, named, written) {
                    return Err(Finding::internal(
                        at,
                        "the definition that antt made for a blank's value differs from the value",
                    ));
                }
                self.m.respell(b, At { tm: call, cx: cx.k });
                self.lifts.solutions.push((b, term));
            }
        }
        Ok(())
    }

    /// At variables it comes to an eliminator that is stuck, or to nothing soon.
    fn ends_in_cases(&mut self, cx: Cx, t: Tm, ty: Val) -> bool {
        let stuck = |m: &mut values::Machine| {
            let (mut k, mut v, mut ty) = (cx.k, m.eval_in(cx.k.env, t), m.force(ty));
            while ty.tag() == values::Tag::Pi {
                let (dom, x);
                dom = m.pi_dom(ty);
                (k, x) = m.assume(k, dom);
                (v, ty) = (m.app(v, x), m.pi_cod(ty, x));
                ty = m.force(ty);
            }
            let v = m.force(v);
            v.stuck() && m.is_eliminated(v)
        };
        self.m.within(1 << 14, stuck) != Some(false)
    }

    /// The kernel's word on terms of `cx`: whether the one is a type, the second has the first for its type,
    /// or the second and third are equal at it. `given`: as to `closing_with`. `first`: what it unfolds first.
    pub fn ask_kernel(
        &mut self,
        cx: Cx,
        about: About,
        terms: &[Tm],
        given: (&[(u32, Tm)], &[DefId]),
        at: Place,
    ) -> Res<bool> {
        self.ask_kernel_past_lets(cx, about, terms, given, (0, at))
    }

    /// `ask_kernel`, with the `let`s beneath that depth as variables.
    pub fn ask_kernel_past_lets(
        &mut self,
        cx: Cx,
        about: About,
        terms: &[Tm],
        (given, first): (&[(u32, Tm)], &[DefId]),
        (depth, at): (u32, Place),
    ) -> Res<bool> {
        let (symbols, what) = (self.symbols(cx), "a question that cannot be closed");
        let c = self.closing_with(cx, &symbols, terms, (true, false), &|l| l < depth, given);
        let c = c.map_err(|why| match why {
            Unclosed::Open(On::Blank(b)) => self.holds_what_is_gone(Ok(b), at),
            Unclosed::Open(On::Level(p)) => self.holds_what_is_gone(Err(p), at),
            _ => Finding::internal(at, what),
        })?;
        let ty = self.pi_over(&c, c.terms[0]);
        let asked = match Vec::from_iter(c.terms[1..].iter().map(|&t| self.lam_over(&c, t)))[..] {
            [a, b] => Question::Equal(a, b, ty),
            [t] => Question::Has(ty, t),
            _ => {
                let [zero, one] = [0, 1].map(|n| {
                    let l = self.m.level_nat(n);
                    self.mk(Node::Type(l))
                });
                let ty = self.m.out().pi(Name(0), ty, one);
                Question::Has(ty, self.m.out().lam(Name(0), values::Binder::Term, zero))
            }
        };
        let first = Vec::from_iter(first.iter().map(|d| self.m.outer_id(d.0).1));
        self.put_question(about, &first, asked, at)
    }

    /// The type `tm` was read and goes into no term.
    pub fn owe_type(&mut self, cx: Cx, tm: Tm, at: Place) {
        self.lifts.owed.push(Owed {
            cx,
            tm,
            ty: None,
            at,
            kept: !self.nothing_open(),
        });
    }

    /// The term `tm` of type `ty` was read and goes into no term.
    /// `kept`: something was open where it was read.
    pub fn owe_term(&mut self, cx: Cx, [tm, ty]: [Tm; 2], at: Place, kept: bool) {
        self.lifts.owed.push(Owed {
            cx,
            tm,
            ty: Some(ty),
            at,
            kept: kept || !self.nothing_open(),
        });
    }

    pub fn owed(&self) -> &[Owed] {
        &self.lifts.owed
    }

    /// In place of number `k`.
    pub fn owe_anew(&mut self, k: usize, cx: Cx, tm: Tm, ty: Tm) {
        let it = &mut self.lifts.owed[k];
        (it.cx, it.tm, it.ty) = (cx, tm, Some(ty));
    }

    /// A group that is admitted owes nothing.
    pub fn all_text_is_asked_about(&self) -> Res {
        match self
            .lifts
            .owed
            .first()
            .filter(|_| self.nothing_open() && self.holes_met() == 0)
        {
            Some(it) => Err(Finding::internal(
                it.at,
                "this text was left out of the term, and the kernel did not check it",
            )),
            None => Ok(()),
        }
    }

    /// Text that names an open blank is dropped with the blank.
    pub fn ask_dropped_that_is_closed(&mut self) -> Res {
        let mut all = std::mem::take(&mut self.lifts.owed);
        all.retain(|it| {
            let terms = Vec::from_iter(it.ty.into_iter().chain([it.tm]));
            !matches!(
                self.closing(it.cx, &[], &terms, true),
                Err(Unclosed::Open(_))
            )
        });
        self.lifts.owed = all;
        self.ask_dropped()
    }

    pub fn owed_so_far(&self) -> usize {
        self.lifts.owed.len()
    }

    pub fn forget_owed_from(&mut self, first: usize) {
        self.lifts.owed.truncate(first);
    }

    /// For a signature that stands without its body: asks about the first of the dropped texts, and forgets the rest.
    pub fn ask_the_first_dropped(&mut self, so_many: usize) -> Res {
        self.lifts.owed.truncate(so_many);
        self.ask_dropped()
    }

    /// Asks the kernel about the texts that are in no term, once nothing is open.
    pub fn ask_dropped(&mut self) -> Res {
        self.calls_in_types_agree()?;
        self.calls_gave_one_type()?;
        self.ask_dropped_from(0)
    }

    pub fn ask_dropped_from(&mut self, first: usize) -> Res {
        for Owed {
            cx,
            tm,
            ty,
            at,
            kept,
        } in self.lifts.owed.split_off(first)
        {
            self.ask_kernel(
                cx,
                About::Dropped,
                &Vec::from_iter(ty.into_iter().chain([tm])),
                (&[], &[]),
                at,
            )
            .map_err(|no| {
                if kept {
                    no.aside(Aside::WasKept(at))
                } else {
                    no
                }
            })?;
        }
        Ok(())
    }

    pub fn with_helper(&mut self, cx: Cx, it: Helper) -> Cx {
        let outer = self.ambient(cx).members;
        self.lifts.helpers.push((outer, it));
        let members = self.lifts.helpers.len() as u32;
        let run = self.lifts.runs.last().filter(|_| outer + 1 == members);
        self.lifts.runs.push(run.copied().unwrap_or(members));
        (self.lifts.places_of.entry(it.decl).or_default()).push(members);
        let (decl, call) = (it.decl, it.tm);
        let cx = match self.tells() {
            true => self.mark_cx(cx, antt_tree::finding::Mark::Helper { decl, call }),
            false => cx,
        };
        self.with_ambient(cx, |it| it.members = members)
    }

    /// What is open in the level was left so by the bodies of `where` functions, whose types tell their universes.
    pub fn is_left_by_helpers(&mut self, l: values::Level) -> bool {
        let mut open = Vec::new();
        self.open_of_level(l, &mut open);
        let within =
            |on, [from, to]: [Since; 2]| !self.born_before(from, on) && self.born_before(to, on);
        (open.iter()).all(|&on| self.lifts.bodies.iter().any(|&it| within(on, it)))
    }

    pub fn how_many_lifted(&self) -> usize {
        self.lifts.heads.len() + self.lifts.forms.how_many()
    }

    /// All `where` functions that were elaborated, in order.
    pub fn helpers(&self) -> &[(u32, Helper)] {
        &self.lifts.helpers
    }

    /// The term with each `where` function written out, as a solution holds it: tactics go by that (s4 §4.13, "The matcher").
    pub fn helpers_written_out(&mut self, t: Tm) -> Tm {
        let mut done = values::Map::default();
        for (k, _, body) in self.helpers_in(t, false) {
            let head = self.lifts.heads[k];
            let ty = self
                .m
                .type_text(self.m.terms.def(head).expect("a definition").0);
            let typed = self.mk(Node::The(ty, body));
            self.lifts.written_out.insert(typed, k);
            done.insert(head, typed);
        }
        if done.is_empty() {
            return t;
        }
        with_closed(self.m, t, &mut done)
    }

    /// A finished term names them again.
    pub fn helpers_named(&mut self, t: Tm) -> Tm {
        if self.lifts.written_out.is_empty() {
            return t;
        }
        let written = self.helpers_in(t, false).into_iter();
        let mut done = written
            .map(|(k, node, _)| (node, self.lifts.heads[k]))
            .collect();
        with_closed(self.m, t, &mut done)
    }

    /// A value that a call has found for an argument, with each `where` function written out.
    pub fn with_helpers_written_out(&mut self, cx: Cx, v: Val) -> Val {
        if self.lifts.wheres.is_empty() {
            return v;
        }
        let Ok(t) = self.m.read(&values::Ren::own(cx.k), v) else {
            return v;
        };
        let written = self.helpers_written_out(t);
        if written == t {
            v
        } else {
            self.eval(cx, written)
        }
    }

    pub fn helper(&self, cx: Cx, g: DeclId) -> Option<Helper> {
        let (lifts, mut last) = (&self.lifts, self.ambient(cx).members);
        let mut places = lifts.places_of.get(&g)?.iter().rev().peekable();
        while last > 0 {
            let first = lifts.runs[last as usize - 1];
            while places.next_if(|&&at| at > last).is_some() {}
            if **places.peek()? >= first {
                return Some(lifts.helpers[*places.next()? as usize - 1].1);
            }
            last = lifts.helpers[first as usize - 1].0;
        }
        None
    }

    /// A use of a `where` function: the term, its type and its skeleton.
    pub fn where_head(&mut self, cx: Cx, g: DeclId, at: Place) -> Res<(Out, Val, u32)> {
        if let Some((out, ty)) = self.where_again(cx, g) {
            return Ok((out, ty, self.skeleton_of(g)));
        }
        let Some(it) = self.helper(cx, g) else {
            let function = Thing::Decl(g);
            return Err(DependsOnUnadmitted::WhereFunctionWasNotElaborated { function }.at(at));
        };
        let there = self.m.outer(cx.k, it.cx.depth()).env;
        let (val, ty) = (self.m.eval_in(there, it.tm), self.m.eval_in(there, it.ty));
        let tm = self.weaken(it.tm, it.cx, cx);
        Ok((Out { tm, val }, ty, it.skeleton))
    }

    /// A clause's block, member by member; returns the context of its right side (s4 §4.12).
    pub fn where_block(&mut self, mut cx: Cx, members: List<DeclId>) -> Res<Cx> {
        self.m.meter.probe();
        for &g in &self.tree[members] {
            let here = self.ambient(cx);
            let outer = (here.in_where, here.calls, here.case_outside, here.reading);
            self.lifts.readings += 1;
            let reading = self.lifts.readings;
            cx = self.outside_the_clause(cx);
            cx = self.with_ambient(cx, |it| {
                (it.in_where, it.case_outside, it.reading) = (true, it.case, reading)
            });
            match self.tree[g].kind {
                DeclKind::Function { .. } => cx = self.where_function(cx, g, members)?,
                _ => {
                    let (value, ty) = self.opened_value(cx, g)?;
                    if self.tells()
                        && let Some(ty) = self.uncounted(|el| el.quote(cx, ty))
                    {
                        let line = antt_tree::finding::Mark::Opened {
                            decl: g,
                            value: value.tm,
                            ty,
                            fields: std::mem::take(&mut self.told.fields_opened),
                        };
                        cx = self.mark_cx(cx, line);
                    }
                }
            }
            cx = self.with_ambient(cx, |it| {
                (it.in_where, it.calls, it.case_outside, it.reading) = outer
            });
        }
        Ok(cx)
    }

    /// The first name of this kind that is free.
    fn free_name(&mut self, name: String) -> String {
        let before = self.lifts.repetitions.get(&name).and_then(|it| it.last());
        let named = |k| {
            if k == 1 {
                name.clone()
            } else {
                Made::Again(k).below(&name)
            }
        };
        let k = (before.map_or(1, |it| it + 1)..).find(|&k| !self.looks.name_taken(&named(k)));
        let (k, whole) = k.map(|k| (k, named(k))).expect("a free name");
        (self.lifts.repetitions.entry(name.clone()).or_default()).push(k);
        self.lifts.names.push(name);
        whole
    }

    /// What a text that must be determined where it stands leaves open.
    pub fn first_unsolved(&mut self, since: Since) -> Option<(Meta, Place)> {
        let open = self.unsolved(since).first()?.open;
        Some(match open {
            Meta::Blank(b) => (open, self.origin(BlankId(b.0)).at),
            Meta::Level(k) => (open, self.level_origin(FIRST_BLANK + k).0),
        })
    }

    /// The name of the function to whose clause `g` belongs.
    fn lifted_under(&self, g: DeclId) -> String {
        let tree = self.tree;
        let has = |d: &&DeclId| matches!(tree[**d].kind, DeclKind::Function { clauses, .. } if tree[clauses].iter().any(|c| tree[c.wheres].contains(&g)));
        let member = match tree[tree.root()].kind {
            DeclKind::Mutual(members) => tree[members].iter().find(has),
            _ => None,
        };
        member.map_or_else(|| self.lifts.path.clone(), |&d| self.whole_name(d))
    }

    /// What a stand-in waits for in the end.
    pub fn cause_of(&self, mut on: On) -> On {
        let mut seen = Vec::new();
        while let On::Blank(b) = on
            && let Some(&[first, ..]) = self.waits_for(b).as_deref()
            && !seen.contains(&first)
        {
            seen.push(first);
            on = first;
        }
        on
    }

    /// The lift waits for a level that is older than `levels`: an `abbrev`'s body may decide those of its signature.
    fn lift_helper(
        &mut self,
        cx: Cx,
        g: DeclId,
        whole: String,
        [ty, tm]: [Tm; 2],
        mark: Since,
    ) -> Res<Tm> {
        self.m.meter.probe();
        let (function, at) = (Thing::Decl(g), self.tree[g].name.at);
        match self.lift(cx, Role::Where, &whole, [ty, tm], at)? {
            Ok(call) if self.is_not_to_be_admitted() => Ok(call),
            Ok(call) => self.check_clauses(cx, &[(g, [call, ty])]).map(|()| call),
            Err(Unclosed::Open(_)) if self.holes_met() > 0 => {
                let (its, value) = (self.eval(cx, ty), self.later(cx, tm));
                let tm = self.m.term_for(cx.k, its, value);
                Ok(self.mk(Node::The(ty, tm)))
            }
            Err(Unclosed::Open(on)) => match self.cause_of(on) {
                on @ On::Level(_) if self.born_before(mark, on) => {
                    let goal = self.eval(cx, ty);
                    let go = move |el: &mut El, _| {
                        el.lift_helper(cx, g, whole, [ty, tm], mark).map(Out::term)
                    };
                    Ok(self
                        .wait(cx, goal, at, Until::Solved(on), Speaks::Never, go)?
                        .tm)
                }
                on => {
                    // (of several blanks the last that was made: it is as a rule the one that is written)
                    let mut all = Vec::new();
                    self.all_open(tm, &mut all);
                    if let Some(no) = self.a_call_waits(&all) {
                        return Err(no);
                    }
                    let blank = |it| match self.cause_of(it) {
                        On::Blank(b) => Some(b),
                        On::Level(_) => None,
                    };
                    let on = all
                        .into_iter()
                        .filter_map(blank)
                        .max()
                        .map_or(on, On::Blank);
                    let (open, at) = (
                        told::meta(on),
                        if let On::Blank(b) = on {
                            self.origin(b).at
                        } else {
                            at
                        },
                    );
                    Err(CannotInfer::NotDeterminedByTheWhereBlock { function, open }
                        .at(at)
                        .about(open))
                }
            },
            Err(why) => Err(self.not_closed(cx, why, at, |_| unreachable!())),
        }
    }

    fn where_function(&mut self, cx: Cx, g: DeclId, block: List<DeclId>) -> Res<Cx> {
        let (decl, mark) = (self.tree[g], self.mark());
        let DeclKind::Function {
            ty: written,
            clauses,
        } = decl.kind
        else {
            unreachable!("a function")
        };
        let whole = self.free_name(where_bound(&self.lifted_under(g), &self.own_name(g)));
        let (function, at) = (Thing::Decl(g), decl.name.at);
        // (a run up to a later line has the function without its line)
        let opens_it = |&line: &DeclId| match self.tree[line].kind {
            DeclKind::Open { value, .. } => matches!(self.tree[value], Text::Where(it) if it == g),
            _ => false,
        };
        let of_an_open = decl.origin == Origin::Generated
            && matches!(self.tree[written], Text::Blank)
            // (a reading up to a later line has the function without its own)
            && (self.mode.ask == Ask::UpToTheOpen || self.tree[block].iter().any(opens_it));
        let inside = self.with_ambient(cx, |it| it.in_a_value = true);
        let (ty, tm) = if of_an_open {
            let value = self.tree[clauses][0].body;
            let (out, ty) = self.synth(inside, value, false)?;
            self.text_ends(mark)?;
            if let Some((open, at)) = self.first_unsolved(mark) {
                return Err(CannotInfer::NotDeterminedByTheOpenedValue { open }.at(at));
            }
            (self.quote(cx, ty), out.tm)
        } else {
            let (sig, _, places) = self.signature(cx, g)?;
            self.horizon(mark, Ends::ALocalSignature)?;
            self.levels_hold(mark)?;
            let ty = self.computed_ahead(cx, sig.tm);
            let ty = self.m.zonk(cx.k, ty);
            // A hole in the signature answers for no blank of the signature, but in an argument that an earlier function drops.
            let mut open = Vec::new();
            if self.sketch {
                let rest = self.without_helpers(ty);
                self.all_open(rest, &mut open);
            }
            if !open.iter().any(|&on| self.hangs_on_a_hole(on)) {
                self.all_open(ty, &mut open);
            }
            open.sort_by_key(|&on| self.rank_in_words(on));
            let own = |el: &Self, on| {
                !el.born_before(mark, on)
                    && match on {
                        On::Blank(b) => el.role(b) == Blanks::Free,
                        On::Level(p) => matches!(el.level_origin(p).1, LevelOrigin::Written),
                    }
            };
            let owed = |&&on: &&On| own(self, on) || !(self.sketch && self.is_left_to_a_hole(on));
            match open.iter().find(owed).copied() {
                Some(on) => {
                    let behind = |on: &On| match *on {
                        On::Blank(b) if self.role(b) == Blanks::StandIn => {
                            self.waits_for(b)?.first().copied()
                        }
                        _ => None,
                    };
                    let on = std::iter::successors(Some(on), behind).take(8).last();
                    let mentions = told::meta(on.expect("itself"));
                    let outer = Thing::Decl(self.tree.root());
                    let found = CannotInfer::TypeOfAWhereFunctionMentionsSomethingOpen {
                        function,
                        outer,
                        mentions,
                    };
                    return Err(found.at(self.tree.at(written)));
                }
                None if !open.is_empty() => {}
                None => {
                    let how = self.determined_signature(cx, g, ty, &places, 0)?;
                    (self.told.determined).extend((!how.is_empty()).then_some((g, how)));
                }
            }
            let goal = self.eval(cx, ty);
            // (it takes what the value of its type names, and no `let`)
            let names = !self.m.terms.hole(ty) && self.m.terms.loose(ty) > 0;
            let value = names.then(|| self.computed_reading(cx.k, goal, Val::NONE).ok());
            let ty = match value
                .flatten()
                .filter(|&it| self.free_in(it) != self.free_in(ty))
            {
                Some(value) => {
                    self.owe_type(cx, ty, self.tree.at(written));
                    value
                }
                None => ty,
            };
            // (beside a hole it may be computed with before the kernel has seen it)
            let began = self.mark();
            let tm = match self.sketch {
                true => {
                    self.guarded(cx, goal, at, |el| {
                        el.body(inside, g, goal, &whole).map(Out::term)
                    })?
                    .tm
                }
                false => self.unread(|el| el.body(inside, g, goal, &whole))?,
            };
            match self.holes_met() {
                0 => self.text_ends(mark)?,
                _ => self.horizon(mark, Ends::ForNow)?,
            }
            let body = self.sketch.then(|| [began, self.mark()]);
            self.lifts.bodies.extend(body);
            (ty, tm)
        };
        let it = Helper {
            decl: g,
            tm: self.lift_helper(cx, g, whole, [ty, tm], mark)?,
            ty,
            cx,
            skeleton: self.skeleton_of(g),
        };
        let inner = self.with_helper(cx, it);
        let kept = self.helper(inner, g).expect("kept").tm;
        if !self.sketch && !self.m.terms.hole(kept) {
            let (f, args) = values::data::spine(self.m.terms, kept);
            let d = self.m.terms.def(f).map(|it| it.0);
            match self.told.made.iter().find(|it| Some(it.0) == d) {
                Some(&(_, [_, body])) if self.m.terms.lams(body).0 as usize >= args.len() => {
                    (self.m).hold_closed((cx.k.env, cx.depth()), [body, tm, ty], &args);
                }
                _ => {
                    let all = [kept, tm, ty].map(|t| self.later(cx, t));
                    (self.m).hold_always(values::hold::Held::Solved(cx.depth(), all));
                }
            }
        }
        Ok(inner)
    }
}
