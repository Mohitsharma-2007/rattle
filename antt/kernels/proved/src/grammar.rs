// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The grammar of raw terms (raw-terms.md), after antt-judge's load.rs. It can only refuse: no yes rests on it. census.rs reads `Items`.
use kernel::advice::door::Board;
use kernel::advice::{Stop, stop};
use kernel::tag::*;
use kernel::wire::{Body, Con, Node, Part, Tele};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::atomic::{
    AtomicU32,
    Ordering::{Acquire, Release},
};
use std::sync::{Arc, Mutex, OnceLock};

pub type Res<X = ()> = Result<X, u8>;

pub fn want(ok: bool, kind: u8) -> Res {
    ok.then_some(()).ok_or(kind)
}

/// A count that fits the grammar's `u32` tables.
fn fit_u32(n: usize) -> Option<u32> {
    u32::try_from(n).ok()
}

/// A grammar table size or index; one past `u32::MAX` meets the limit of bytes rather than wrapping.
fn count_u32(n: usize) -> u32 {
    fit_u32(n).unwrap_or_else(|| stop(Stop::Limit(0)))
}

/// A new row of `Far::lists`; its number plus one is a `u32` key in `Far::first`.
fn list_u32(n: usize) -> Option<u32> {
    fit_u32(n).filter(|&it| it < u32::MAX)
}

/// The slot of a value in `PerItem::values`: its stored `n + 1` fits `u32` and its slot lies in the 2^31 rows.
fn value_u32(n: usize) -> Option<u32> {
    fit_u32(n).filter(|&it| it < 1 << 31)
}

/// A value for each definition, data declaration and record, for all hands. Few values differ, so each is kept once.
#[derive(Default)]
pub struct PerItem<X> {
    tables: [Board<AtomicU32>; 3],
    values: Board<OnceLock<X>>,
    numbers: Mutex<HashMap<X, u32>>,
}

impl<X: Clone + Eq + Hash> PerItem<X> {
    #[inline(always)]
    pub fn get(&self, table: usize, id: u64) -> Option<&X> {
        self.values
            .get(
                self.tables[table]
                    .get(id)?
                    .load(Acquire)
                    .checked_sub(1)?
                    .into(),
            )?
            .get()
    }

    pub fn set(&self, table: usize, id: u64, x: X) {
        let mut numbers = self.numbers.lock().expect("numbers");
        let n = if let Some(&n) = numbers.get(&x) {
            n
        } else {
            let Some(n) = value_u32(numbers.len()) else {
                stop(Stop::Limit(0))
            };
            numbers.insert(x.clone(), n);
            n
        };
        let stored = n.checked_add(1).unwrap_or_else(|| stop(Stop::Limit(0)));
        self.values.at(n.into()).get_or_init(|| x);
        self.tables[table].at(id).store(stored, Release);
    }
}

/// What the grammar knows of an item.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub enum Item {
    #[default]
    None,
    /// levels, and whether its body is still to come
    Def(u64, bool),
    Symbol,
    Record(u64),
    Data(Arc<Counts>),
}

#[derive(PartialEq, Eq, Hash)]
pub struct Counts {
    levels: u64,
    params: usize,
    sorts: usize,
    /// the number of fields, and whether there are dimensions
    cons: Vec<(usize, bool)>,
}

#[derive(Default)]
pub struct Items {
    all: Arc<PerItem<Item>>,
    /// the data declarations that an item's texts eliminate or have literals of
    pub uses: Arc<PerItem<Arc<[u64]>>>,
    bound: Arc<[OnceLock<u64>; 3]>,
    /// `bound`, as it was at the last `refresh`
    pub sorts: [Option<u64>; 3],
    /// how many parts came on trust
    pub trusted: usize,
}

fn counts(p: &Part, params: &Tele, sorts: &[Tele], cons: &[Con]) -> Item {
    let cons = cons.iter().map(|c| (c.fields.len(), c.dims > 0)).collect();
    Item::Data(Arc::new(Counts {
        levels: p.arity,
        params: params.roots.len(),
        sorts: sorts.len(),
        cons,
    }))
}

impl Items {
    fn get(&self, table: usize, id: u64) -> &Item {
        self.all.get(table, id).unwrap_or(&Item::None)
    }

    /// For a hand, which sees all that is added later.
    pub fn share(&self) -> Items {
        Items {
            all: self.all.clone(),
            uses: self.uses.clone(),
            bound: self.bound.clone(),
            sorts: self.sorts,
            trusted: 0,
        }
    }

    pub fn refresh(&mut self) {
        self.sorts = self.bound.each_ref().map(|it| it.get().copied());
    }

    /// The part's id is free, or names what the part is for.
    pub fn takes(&self, p: &Part) -> Res {
        let free = |table| p.id < 1 << 31 && matches!(self.get(table, p.id), Item::None);
        let ok = match &p.body {
            Body::Def(..) | Body::BuiltIn(_) => free(0),
            Body::Data(..) => free(1),
            Body::Record(..) => free(2),
            Body::Gift(_) | Body::NoGift => matches!(self.get(0, p.id), Item::Def(_, true)),
            Body::Judge(first, kind, _) => {
                *kind < 3 && first.iter().all(|&d| !matches!(self.get(0, d), Item::None))
            }
            Body::BindSort(_) => matches!(self.get(1, p.id), Item::Data(_)),
            Body::BindOp(..) => matches!(self.get(0, p.id), Item::Def(..)),
        };
        want(ok, NO_FRAME)
    }

    pub fn add(&mut self, p: &Part) {
        match &p.body {
            Body::Def(_, 3, ..) => self.all.set(0, p.id, Item::Symbol),
            Body::Def(_, kind, ..) => self.all.set(0, p.id, Item::Def(p.arity, *kind == 4)),
            Body::Data(_, params, sorts, cons) => {
                self.all.set(1, p.id, counts(p, params, sorts, cons))
            }
            Body::Record(..) => self.all.set(2, p.id, Item::Record(p.arity)),
            Body::Gift(_) | Body::NoGift => self.all.set(0, p.id, Item::Def(self.arity(p), false)),
            Body::BindSort(x) => {
                self.sorts[*x as usize] = Some(*self.bound[*x as usize].get_or_init(|| p.id))
            }
            _ => {}
        }
    }

    fn arity(&self, p: &Part) -> u64 {
        match (&p.body, self.get(0, p.id)) {
            (Body::Gift(_) | Body::NoGift, Item::Def(levels, _)) => *levels,
            _ => p.arity,
        }
    }
}

// The places at which text may stand. LINE and SPEC are those of a binder over a term and over the line of a tcoe, FACES of a system
// of terms, INSIDE of what stands under a binder of an extension type.
const T: u16 = 1;
const K: u16 = 2;
const D: u16 = 4;
const N: u16 = 8;
const R: u16 = 16;
const PHI: u16 = 32;
const S: u16 = 64;
const LINE: u16 = 128;
const SPEC: u16 = 256;
const FACES: u16 = 512;
const INSIDE: u16 = 1024;
const TERM: u16 = T | K | D | N;

/// Why text may stand nowhere; the last speaks first.
const WHY: [u8; 10] = [
    ILL_SORTED,
    INVALID_LITERAL,
    CONSTRUCTOR_ARITY,
    EXPECTED_COFIBRATION,
    LEVEL_TOO_LARGE,
    LEVEL_SCOPE,
    LEVEL_ARITY,
    UNKNOWN_DATA,
    UNBOUND_VARIABLE,
    INVALID_SIGNATURE,
];
const MAX_ARGS: u32 = 1 << 12;
/// So many rows of a system are copied without being counted.
const SHORT: usize = 16;
/// A node with more free far variables than this is crowded. antt-judge tells apart 63 near and 128 far ones.
const LISTED: usize = 192;

/// After how many arguments a spine is cut. shape.rs reads a face's application of a sort, a path constructor or a recursive field
/// as one tree, so a data declaration has room for the widest of those.
fn max_args(body: &Body) -> u32 {
    let Body::Data(_, params, sorts, cons) = body else {
        return MAX_ARGS;
    };
    let indices = sorts.iter().map(|s| s.roots.len());
    let paths = cons
        .iter()
        .map(|c| c.fields.len().saturating_add(c.dims as usize));
    let own = indices
        .chain(paths)
        .map(|n| n.saturating_add(params.roots.len()));
    let fields = cons.iter().flat_map(|c| &c.fields).map(|f| f.domains.len());
    own.chain(fields)
        .map(|n| n.try_into().unwrap_or(u32::MAX))
        .fold(MAX_ARGS, u32::max)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Class {
    Term,
    Dim,
    Cof,
    Proof,
}

#[derive(Clone, Copy, Default)]
struct Info {
    /// for each class, which of the innermost 64 variables may not be of it
    not: [u64; 4],
    loose: u32,
    /// 0, or 1 if it names a sort of its own declaration, or 2 + the last own constructor that it names
    own: u32,
    /// how many arguments its tree has; how many a tree with its head may have, if that is an eliminator
    args: u32,
    room: u32,
    places: u16,
    why: u8,
    var: bool,
    /// a variable is of another class than its place asks for
    mixed: bool,
    /// a variable past the 64 occurs in it
    far: bool,
    /// its number, and where its steps end
    at: u32,
    steps: u32,
}

/// How a node with `far` was put together.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Step {
    Begin,
    Has(u32, u16),
    Bind(Class),
}

/// What `mixed_far` keeps from root to root. The tables by node after `same` are filled only for nodes that stand for themselves.
#[derive(Default)]
struct Far {
    /// by list of classes (0: terms alone) and class, the list with that class added
    lists: Vec<[u32; 4]>,
    /// By node, the first that has the same steps, which stands for it: antt-judge has one term for texts that differ in names alone.
    /// Until a node is met under a second key, each stands for itself.
    same: Vec<u32>,
    merged: bool,
    /// by node, how often it is a child, up to 255; 255 for a root of a declaration
    uses: Vec<u8>,
    /// by node, the key under which it was first walked (0: none)
    first: Vec<u32>,
    /// other keys under which crowded nodes were walked
    again: HashSet<(u32, u32)>,
    /// what `count` has not yet charged
    quarters: u64,
    /// By node, its outermost `LISTED + 1` free far variables, outermost first: 16 * index + a bit for each class that it may not have.
    /// Binders take the innermost away, so a shorter set is complete. None: not asked for again, or crowded.
    sets: Vec<Option<Box<[u32]>>>,
    /// how many more variables the sets may hold, and how many they took since the process was asked for room
    room: u64,
    unasked: usize,
}

fn reserved<E>(it: Result<(), E>) {
    it.unwrap_or_else(|_| store::no_room())
}

/// The roots of a declaration. Those of other parts are closed.
fn open_roots(body: &Body) -> Vec<u64> {
    match body {
        Body::Data(_, params, sorts, cons) => {
            let fields = cons.iter().flat_map(|c| &c.fields).flat_map(|f| {
                (f.domains.iter().chain(&f.indices)).chain((!f.recursive).then_some(&f.sort))
            });
            let ends = cons
                .iter()
                .flat_map(|c| c.indices.iter().chain(&c.boundary));
            let teles = [params].into_iter().chain(sorts).flat_map(|t| &t.roots);
            teles.chain(fields).chain(ends).copied().collect()
        }
        Body::Record(_, params, fields) => [&params.roots[..], &fields.roots].concat(),
        _ => Vec::new(),
    }
}

impl Far {
    /// It points the steps at the nodes of `same`.
    fn new(infos: &[Info], mut steps: &mut [Step], merged: bool, room: u64, body: &Body) -> Far {
        let (mut same, mut uses) = (Vec::<u32>::new(), vec![0u8; infos.len()]);
        let (mut seen, mut start) = (HashMap::new(), 0);
        reserved(seen.try_reserve(infos.iter().filter(|it| it.far && merged).count()));
        for it in infos {
            let its = (steps.split_off_mut(..(it.steps - start) as usize)).expect("its steps");
            start = it.steps;
            for step in &mut *its {
                if let Step::Has(k, _) = step {
                    *k = same[*k as usize];
                }
            }
            let key = (&*its, if it.var { it.loose } else { 0 });
            same.push(match it.far && merged {
                true => *seen.entry(key).or_insert(it.at),
                false => it.at,
            });
            for step in key.0.iter().filter(|_| same[it.at as usize] == it.at) {
                if let Step::Has(k, _) = *step {
                    uses[k as usize] = uses[k as usize].saturating_add(1);
                }
            }
        }
        for k in open_roots(body)
            .iter()
            .filter_map(|&k| same.get(k as usize))
        {
            uses[*k as usize] = u8::MAX;
        }
        Far {
            lists: vec![[0; 4]],
            same,
            merged,
            uses,
            first: vec![0; infos.len()],
            room,
            ..Far::default()
        }
    }

    /// Four quarters make a step. antt-judge counts a step for an argument; here its two children cost a quarter each, and testing one at most two.
    fn count(&mut self, left: &Cell<u64>, quarters: usize) {
        self.quarters += quarters as u64;
        charge(left, self.quarters / 4);
        self.quarters %= 4;
    }

    /// The free far variables of node `k`, unless it is crowded. It makes the sets up to that node.
    fn set(
        &mut self,
        infos: &[Info],
        steps: &[Step],
        left: &Cell<u64>,
        k: usize,
    ) -> Option<&[u32]> {
        let mut set = Vec::<u32>::new();
        for at in self.sets.len()..=k {
            let start = at.checked_sub(1).map_or(0, |before| infos[before].steps);
            let stands = self.same[at] as usize == at;
            let steps =
                &steps[start as usize..if stands { infos[at].steps } else { start } as usize];
            for &step in steps {
                match step {
                    Step::Begin => {}
                    Step::Bind(_) => {
                        set.pop_if(|it| *it < 16);
                        set.iter_mut().for_each(|it| *it -= 16);
                    }
                    // (no root reaches an index of more than 28 bits)
                    Step::Has(kid, place) if infos[kid as usize].var => {
                        set.push(
                            classes(place)
                                .iter()
                                .rfold(infos[kid as usize].loose - 1, |it, &may| {
                                    it << 1 | u32::from(!may)
                                }),
                        );
                    }
                    Step::Has(kid, _) => {
                        let its = self.sets[kid as usize].as_deref();
                        set.extend(its.expect("kept for its last use"));
                    }
                }
                self.count(left, set.len() / 32);
                // (this sort is linear on two sorted runs)
                set.sort_by(|a, b| b.cmp(a));
                set.dedup_by(|it, kept| {
                    let same = *it / 16 == *kept / 16;
                    *kept |= if same { *it } else { 0 };
                    same
                });
                set.truncate(LISTED + 1);
            }
            // (the set of a child of this node alone is asked for again only in a repeated walk of the node, or for a closed root with the same steps)
            let settled = set.len() <= LISTED;
            for &step in steps {
                if let Step::Has(kid, _) = step
                    && self.uses[kid as usize] == 1
                {
                    let its = self.sets[kid as usize].take_if(|it| settled || it.len() > LISTED);
                    self.room += its.map_or(0, |it| it.len() as u64);
                }
            }
            let room = self.room.checked_sub(set.len() as u64);
            self.room = room.unwrap_or_else(|| stop(Stop::Limit(0)));
            self.unasked += set.len();
            if self.unasked > 1 << 20 {
                store::want_room(1 << 25);
                self.unasked = 0;
            }
            self.sets.push(Some(set.drain(..).collect()));
        }
        self.sets[k].as_deref().filter(|it| it.len() <= LISTED)
    }
}

struct Taking<'a>(Info, &'a mut Vec<Step>);

impl std::ops::Deref for Taking<'_> {
    type Target = Info;
    fn deref(&self) -> &Info {
        &self.0
    }
}

impl std::ops::DerefMut for Taking<'_> {
    fn deref_mut(&mut self) -> &mut Info {
        &mut self.0
    }
}

/// For each class, whether a variable of it may stand at the place.
#[inline(always)]
fn classes(place: u16) -> [bool; 4] {
    [
        place & TERM != 0,
        place & (R | N) != 0,
        place & (PHI | N) != 0,
        false,
    ]
}

impl Taking<'_> {
    /// Takes in a child that stands at this place.
    #[inline(always)]
    fn has(&mut self, kid: &Info, place: u16) -> bool {
        if kid.far {
            self.1.extend((!self.0.far).then_some(Step::Begin));
            self.1.push(Step::Has(kid.at, place));
            self.far = true;
        }
        for (class, may) in classes(place).into_iter().enumerate() {
            self.not[class] |= if kid.var && may { 0 } else { kid.not[class] };
        }
        (self.loose, self.own, self.why) = (
            self.loose.max(kid.loose),
            self.own.max(kid.own),
            self.why.max(kid.why),
        );
        self.mixed |= kid.mixed;
        kid.places & place != 0
    }

    /// All that it has taken in stands under a variable.
    #[inline(always)]
    fn bind(&mut self, class: Class) {
        if self.far {
            self.1.push(Step::Bind(class));
        }
        self.mixed |= self.not[class as usize] & 1 == 1;
        (self.not, self.loose) = (self.not.map(|x| x >> 1), self.loose.saturating_sub(1));
    }

    #[inline(always)]
    fn under(&mut self, class: Class, kid: &Info, place: u16) -> bool {
        let ok = self.has(kid, place);
        self.bind(class);
        ok
    }
}

impl Info {
    #[inline(always)]
    fn unless(&mut self, fault: Res, places: u16) -> u16 {
        let Err(kind) = fault else { return places };
        self.why = self
            .why
            .max(WHY.iter().position(|&k| k == kind).unwrap_or(0) as u8);
        0
    }
}

fn level(l: &[u64], arity: u64) -> Res {
    want(l.iter().step_by(2).all(|&n| n <= 1 << 24), LEVEL_TOO_LARGE)?;
    want(l.iter().skip(1).step_by(2).all(|&p| p < arity), LEVEL_SCOPE)
}

fn canonical(n: &Node) -> bool {
    let chars =
        || String::from_utf8(n.xs.iter().map(|&x| x as u8).collect()).map(|s| s.chars().count());
    match n.a {
        0 => n.xs.last() != Some(&0),
        1 => chars() == Ok(1),
        _ => chars().is_ok(),
    }
}

struct Walk<'a> {
    items: &'a Items,
    told: &'a [Vec<u64>],
    p: &'a Part,
    arity: u64,
    own: Option<Item>,
    max_args: u32,
    infos: Vec<Info>,
    plan: Vec<usize>,
    steps: Vec<Step>,
    far: Option<Far>,
    mixed_face: bool,
    /// the steps left for long lists that the loader copies, for the dimensions of each face, and for `mixed_far`
    left: Cell<u64>,
    /// the most that the sets, and the tables of repeated walks, may each hold
    bytes: u64,
}

fn charge(left: &Cell<u64>, steps: u64) {
    let rest = left.get().checked_sub(steps);
    left.set(rest.unwrap_or_else(|| stop(Stop::Limit(2))));
}

impl Walk<'_> {
    #[inline(always)]
    fn reference(&self, n: &Node, it: &mut Info) -> Res<u16> {
        let own = self
            .own
            .as_ref()
            .filter(|_| matches!(n.tag, 11..=14) && n.a == self.p.id);
        let table = usize::from(matches!(n.tag, 11..=15)) + usize::from(n.tag == 15);
        it.own = own.map_or(0, |_| {
            if matches!(n.tag, 12 | 14) {
                n.b.min(1 << 30) as u32 + 2
            } else {
                1
            }
        });
        let takes = match (n.tag, own.unwrap_or(self.items.get(table, n.a))) {
            (4, _) => Ok(1),
            (_, Item::None) => return Err(NO_FRAME),
            (1, Item::Def(levels, _)) | (15, Item::Record(levels)) => Ok(*levels),
            (49, Item::Symbol) => Ok(0),
            (11, Item::Data(d)) if n.b < d.sorts as u64 => Ok(d.levels),
            (11 | 13, _) if own.is_some() => Err(INVALID_SIGNATURE),
            (13, Item::Data(d)) if n.b < d.sorts as u64 => {
                let width = d
                    .params
                    .saturating_add(d.sorts)
                    .saturating_add(d.cons.len());
                it.room = count_u32(width);
                Ok(d.levels + 1)
            }
            (11 | 13, _) => Err(UNKNOWN_DATA),
            (_, Item::Data(d)) => match (n.tag, d.cons.get(n.b as usize)) {
                (_, None) => Err(UNKNOWN_DATA),
                (12, Some(&shape)) if shape == (n.xs.len(), false) => return Ok(TERM),
                (14, Some((_, true))) => Ok(d.levels),
                _ => Err(CONSTRUCTOR_ARITY),
            },
            _ => Err(EXPECTED_COFIBRATION),
        };
        let fault = takes.and_then(|takes| {
            want(takes == n.xs.len() as u64, LEVEL_ARITY)?;
            n.xs.iter().try_for_each(|&l| {
                // (a level is built anew at each use, at some 16 parameters a step)
                charge(&self.left, self.told[l as usize].len() as u64 / 32);
                level(&self.told[l as usize], self.arity)
            })
        });
        Ok(it.unless(fault, if n.tag == 49 { PHI | N } else { TERM }))
    }

    /// (a copy of the code for each of the commonest tags)
    #[inline(always)]
    fn node(&mut self, n: &Node) -> Res {
        match n.tag {
            7 => self.tagged(n, 7),
            0 => self.tagged(n, 0),
            1 => self.tagged(n, 1),
            5 => self.tagged(n, 5),
            6 => self.tagged(n, 6),
            10 => self.tagged(n, 10),
            tag => self.tagged(n, tag),
        }
    }

    #[inline(always)]
    fn tagged(&mut self, n: &Node, tag: u8) -> Res {
        let (i, mut it) = (self.infos.len(), Info::default());
        let at = count_u32(i);
        let named = if matches!(tag, 1 | 4 | 11..=15 | 49) {
            self.reference(n, &mut it)?
        } else {
            0
        };
        let mut it = Taking(
            Info {
                at,
                far: tag == 0 && n.a >= 64,
                ..it
            },
            &mut self.steps,
        );
        let (infos, plan, nodes, xs) = (&self.infos, &mut self.plan, &self.p.nodes, &n.xs[..]);
        let back = |c: u64| {
            if c.wrapping_sub(1) < i as u64 {
                Ok(i - c as usize)
            } else {
                Err(NO_FRAME)
            }
        };
        // (an application is built only where it is more than a part of a spine)
        let mut kid = |c: u64| back(c).map(|k| (plan[k] = planned(&infos[k]), &infos[k]).1);
        let only = |ok: bool, places: u16| if ok { places } else { 0 };
        let either = |t: bool, k: bool| only(t, TERM) | only(k, K | D);
        let is_term = |x: &Info| x.places & T != 0;
        it.places = match tag {
            7 => {
                let f = &infos[back(n.a)?];
                let full = f.args >= if f.room > 0 { f.room } else { self.max_args };
                (it.args, it.room) = if full {
                    (kid(n.a).map(|_| 1)?, 0)
                } else {
                    (f.args + 1, f.room)
                };
                only(it.has(f, T) & it.has(kid(n.b)?, N), TERM)
            }
            0 => {
                (it.var, it.loose, it.not) = (
                    true,
                    n.a.min(1 << 30) as u32 + 1,
                    [if n.a < 64 { 1 << n.a } else { 0 }; 4],
                );
                it.unless(want(n.a < 1 << 28, UNBOUND_VARIABLE), TERM | R | PHI)
            }
            1 | 4 | 11 | 13..=15 | 49 => named,
            48 => it.unless(
                want(
                    self.items.sorts[n.a as usize].is_some() && canonical(n),
                    INVALID_LITERAL,
                ),
                TERM,
            ),
            16 | 19 => D,
            17 | 18 => R | N,
            23 | 24 => PHI | N,
            26 => N,
            2 => {
                let body = kid(n.c)?;
                let ok =
                    it.under(Class::Term, body, K) & it.has(kid(n.a)?, K) & it.has(kid(n.b)?, T);
                either(ok && is_term(body), ok)
            }
            5 => {
                let (dom, cod) = (kid(n.a)?, kid(n.b)?);
                let class = match nodes[back(n.a)?].tag {
                    16 => Class::Dim,
                    19 => Class::Cof,
                    25 => Class::Proof,
                    _ => Class::Term,
                };
                either(
                    is_term(dom) && is_term(cod),
                    it.under(class, cod, K) & it.has(dom, D),
                )
            }
            3 => only(it.has(kid(n.a)?, K) & it.has(kid(n.b)?, T), TERM),
            6 => only(it.under(Class::Term, kid(n.a)?, T), TERM),
            28 | 33 => only(it.under(Class::Dim, kid(n.a)?, T), TERM),
            29 => only(it.under(Class::Cof, kid(n.a)?, T), TERM),
            30 => only(
                it.under(Class::Proof, kid(n.b)?, T) & it.has(kid(n.a)?, PHI),
                TERM,
            ),
            27 => {
                only(it.under(Class::Dim, kid(n.a)?, T), LINE)
                    | only(kid(n.a)?.places & S != 0, SPEC)
            }
            31 => only(it.under(Class::Dim, kid(n.a)?, INSIDE), TERM | INSIDE),
            32 => {
                // (the loader copies the rows)
                let rows = nodes[back(n.b)?].xs.len() / 2;
                charge(&self.left, rows.saturating_sub(SHORT) as u64);
                only(it.has(kid(n.a)?, T) & it.has(kid(n.b)?, FACES), INSIDE)
            }
            10 | 36 | 37 => only(it.has(kid(n.a)?, T), TERM),
            20 => only(it.has(kid(n.a)?, R) & it.has(kid(n.b)?, R), PHI | N),
            21 | 22 => only(it.has(kid(n.a)?, PHI) & it.has(kid(n.b)?, PHI), PHI | N),
            25 => only(it.has(kid(n.a)?, PHI), D),
            35 => either(
                false,
                it.has(kid(n.a)?, K) & it.has(kid(n.b)?, PHI) & it.has(kid(n.c)?, T),
            ),
            8 | 9 => {
                let mut ok = true;
                for field in xs.chunks(2).rev() {
                    if n.tag == 8 {
                        it.bind(Class::Term);
                    }
                    ok &= it.has(kid(field[1])?, T);
                }
                only(ok, TERM)
            }
            tag => {
                let (front, row): (&[u16], &[u16]) = match tag {
                    12 => (&[], &[T]),
                    34 => (&[T, R], &[R]),
                    38 => (&[], &[PHI, K]),
                    39 | 40 => (&[R, R, LINE, T], &[]),
                    41 => (&[R, R, SPEC, T], &[T]),
                    42 | 47 => (&[R, R, T, T], &[PHI, LINE]),
                    43 => (&[R, T, T, T], &[]),
                    44 => (&[R, T, T, T, T, T], &[]),
                    45 => (&[R, T, T, T, T], &[]),
                    46 => (&[R, R, T, T], &[PHI, LINE, T]),
                    _ => (&[T], &[T]),
                };
                want(
                    xs.len()
                        .checked_sub(front.len())
                        .is_some_and(|rest| rest.is_multiple_of(row.len())),
                    NO_FRAME,
                )?;
                let (mut ok, mut terms) = (true, true);
                for (&c, &place) in xs.iter().zip(front.iter().chain(row.iter().cycle())) {
                    let x = kid(c)?;
                    (ok, terms) = (ok & it.has(x, place), terms && (place != K || is_term(x)));
                }
                match tag {
                    12 => only(ok, named),
                    38 => either(ok && terms, ok) | only(ok && terms, FACES),
                    50 => only(ok && nodes[back(xs[0])?].tag == 11, S),
                    _ => only(ok, TERM),
                }
            }
        };
        self.plan.push(usize::from(tag != 7 && it.places != 0));
        let steps = count_u32(it.1.len());
        self.infos.push(Info { steps, ..it.0 });
        Ok(())
    }

    /// Node `k` at this place, under so many variables, of which the last `dims` are dimensions.
    fn root(&mut self, k: u64, place: u16, depth: usize, dims: u64, own: u32) -> Res {
        // (the steps of the root before)
        (self.steps).truncate(self.infos.last().map_or(0, |it| it.steps as usize));
        charge(&self.left, dims / 4);
        let (node, mut it) = (
            self.infos.get(k as usize).ok_or(NO_FRAME)?,
            Taking(Info::default(), &mut self.steps),
        );
        self.plan[k as usize] = planned(node);
        // (in a constructor's face the grammar of boundary terms speaks first)
        let why = |kind| {
            if own > 0 && matches!(kind, ILL_SORTED | UNBOUND_VARIABLE) {
                INVALID_SIGNATURE
            } else {
                kind
            }
        };
        want(it.has(node, place), why(WHY[usize::from(node.why)]))?;
        want(
            it.own <= own,
            if own == 0 {
                UNKNOWN_DATA
            } else {
                INVALID_SIGNATURE
            },
        )?;
        want(it.loose as usize <= depth, why(UNBOUND_VARIABLE))?;
        (0..dims).for_each(|_| it.bind(Class::Dim));
        let mixed = it.mixed || it.not[Class::Term as usize] != 0 || it.far && self.mixed_far();
        self.mixed_face |= mixed;
        want(!mixed || own > 0 && place == T, why(ILL_SORTED))
    }

    /// Whether a far variable is of another class than its place asks for, down from the last step, which is the root's.
    /// A node's first walk settles the variables that it binds, so under other scopes only its free ones are tested.
    /// A crowded node is walked again under each list of classes. That costs steps, and so does making large sets.
    fn mixed_far(&mut self) -> bool {
        self.walk_far(false).unwrap_or_else(|| {
            self.far = None;
            self.walk_far(true).expect("merged")
        })
    }

    /// None: it is to begin again, with equal nodes merged. `merged` counts only when the tables are made.
    fn walk_far(&mut self, merged: bool) -> Option<bool> {
        let far = self.far.get_or_insert_with(|| {
            let room = self.bytes / 4;
            Far::new(&self.infos, &mut self.steps, merged, room, &self.p.body)
        });
        let (infos, steps) = (&self.infos, &self.steps);
        // for each binder: its class, the number of the list of classes up to it, and how many terms end that list
        let mut scope = Vec::<(Class, u32, u32)>::new();
        let mut work = vec![(steps.len(), 0, false)];
        while let Some((end, depth, repeated)) = work.pop() {
            scope.truncate(depth);
            let (_, list, terms) = scope.last().copied().unwrap_or((Class::Term, 0, 0));
            // (a binder is paid for with its child, but for the run of binders where fields of a record type have no far variable)
            let counts = matches!(
                steps[..end],
                [.., Step::Has(..)] | [.., Step::Bind(_), Step::Bind(_)]
            );
            if repeated && counts {
                far.count(&self.left, 1);
                let rows = (far.lists.len() + far.again.len()).saturating_sub(steps.len());
                if rows as u64 > (self.bytes / 32).min(1 << 31) {
                    stop(Stop::Limit(0))
                }
            }
            match steps[end - 1] {
                Step::Begin => {}
                Step::Bind(class) => {
                    let (term, list) = (matches!(class, Class::Term), list as usize);
                    if far.lists[list][class as usize] == 0 && !(term && list == 0) {
                        let Some(next) = list_u32(far.lists.len()) else {
                            stop(Stop::Limit(0))
                        };
                        far.lists[list][class as usize] = next;
                        reserved(far.lists.try_reserve(1));
                        far.lists.push([0; 4]);
                    }
                    scope.push((
                        class,
                        far.lists[list][class as usize],
                        if term { terms + 1 } else { 0 },
                    ));
                    work.push((end - 1, depth + 1, repeated));
                }
                Step::Has(k, place) => {
                    work.push((end - 1, depth, repeated));
                    let k = far.same[k as usize];
                    let (at, kid) = (k as usize, &infos[k as usize]);
                    let class = |index: u32| {
                        depth
                            .checked_sub(index as usize + 1)
                            .map_or(Class::Term, |at| scope[at].0) as usize
                    };
                    // (equal keys give the kid's free variables equal classes)
                    let key = 1 + if kid.loose <= terms { 0 } else { list };
                    if kid.var {
                        if !classes(place)[class(kid.loose - 1)] {
                            return Some(true);
                        }
                    } else if far.first[at] == 0 {
                        far.first[at] = key;
                        work.push((kid.steps as usize, depth, false));
                    } else if far.first[at] != key && !self.p.trusted {
                        // (a part on trust may have no limits)
                        far.merged.then_some(())?;
                        let set = far.set(infos, steps, &self.left, at);
                        if (set.iter().flat_map(|it| *it)).any(|it| it >> class(it / 16) & 1 == 1) {
                            return Some(true);
                        }
                        let (price, new) = match set.map(<[u32]>::len) {
                            Some(len) => (len / 65, false),
                            // (each walk of its one parent gives it a new list, but may give it terms alone again)
                            None if far.uses[at] == 1 && key != 1 => (0, true),
                            None => {
                                reserved(far.again.try_reserve(1));
                                (2, far.again.insert((k, key)))
                            }
                        };
                        far.count(&self.left, if repeated { price } else { 0 });
                        work.extend(new.then_some((kid.steps as usize, depth, true)));
                    }
                }
            }
        }
        Some(false)
    }

    fn closed(&mut self, roots: &[(u64, u16)]) -> Res {
        roots
            .iter()
            .try_for_each(|&(k, place)| self.root(k, place, 0, 0, 0))
    }

    fn tele(&mut self, ks: &[u64], depth: usize) -> Res {
        ks.iter()
            .zip(depth..)
            .try_for_each(|(&k, depth)| self.root(k, T, depth, 0, 0))
    }

    fn terms(&mut self, ks: &[u64], depth: usize) -> Res {
        ks.iter().try_for_each(|&k| self.root(k, T, depth, 0, 0))
    }

    fn data(&mut self, universe: &[u64], params: &[u64], sorts: &[Tele], cons: &[Con]) -> Res {
        want(cons.iter().all(|c| c.boundary.len() % 2 == 0), NO_FRAME)?;
        let known = |sort: u64| sort < sorts.len() as u64;
        let sorted = cons
            .iter()
            .all(|c| known(c.sort) && c.fields.iter().all(|f| !f.recursive || known(f.sort)));
        want(sorted && !sorts.is_empty(), INVALID_SIGNATURE)?;
        level(universe, self.arity)?;
        self.tele(params, 0)?;
        sorts
            .iter()
            .try_for_each(|s| self.tele(&s.roots, params.len()))?;
        for (c, own) in cons.iter().zip(1..) {
            let mut depth = params.len();
            for f in &c.fields {
                if f.recursive {
                    self.terms(&f.indices, depth + f.domains.len())?;
                    self.tele(&f.domains, depth)?;
                } else {
                    self.terms(&[f.sort], depth)?;
                    depth += 1;
                }
            }
            self.terms(&c.indices, depth)?;
            let depth = params.len() + c.fields.len() + c.dims as usize;
            c.boundary
                .iter()
                .zip([PHI, T].iter().cycle())
                .try_for_each(|(&k, &place)| self.root(k, place, depth, c.dims, own))?;
        }
        Ok(())
    }
}

#[inline(always)]
fn planned(it: &Info) -> usize {
    match it.args {
        _ if it.places == 0 => 0,
        0 => 1,
        args => 2 * args as usize + usize::from(args == it.room),
    }
}

/// The plan for `load::all`, and a refusal that is to come after those of a declaration's shape. It unwinds at a limit.
pub fn walk(
    items: &Items,
    told: &[Vec<u64>],
    p: &Part,
    steps: u64,
    bytes: u64,
) -> Res<(Vec<usize>, Res)> {
    items.takes(p)?;
    count_u32(p.nodes.len());
    let own = if let Body::Data(_, params, sorts, cons) = &p.body {
        Some(counts(p, params, sorts, cons))
    } else {
        None
    };
    let (infos, plan) = (
        Vec::with_capacity(p.nodes.len()),
        Vec::with_capacity(p.nodes.len()),
    );
    let mut w = Walk {
        items,
        told,
        p,
        arity: items.arity(p),
        own,
        max_args: max_args(&p.body),
        infos,
        plan,
        steps: Vec::new(),
        far: None,
        mixed_face: false,
        left: Cell::new(steps),
        bytes: bytes.max(8 << 20),
    };
    p.nodes.iter().try_for_each(|n| w.node(n))?;
    match &p.body {
        &Body::Def(_, 0, ty, body) => w.closed(&[(ty, K), (body, T)])?,
        &Body::Def(_, 3, bound, _) => {
            want(p.arity == 0, INVALID_SEAL).and_then(|()| w.closed(&[(bound, PHI)]))?
        }
        &Body::Def(_, _, ty, _) => w.closed(&[(ty, K)])?,
        &Body::Gift(body) => w.closed(&[(body, T)])?,
        Body::Judge(_, 0, ts) => w.closed(&[(ts[0], K), (ts[1], T)])?,
        Body::Judge(_, 1, ts) => w.closed(&[(ts[0], K), (ts[1], K)])?,
        Body::Judge(_, _, ts) => w.closed(&[(ts[2], K), (ts[0], T), (ts[1], T)])?,
        Body::Data(universe, params, sorts, cons) => {
            w.data(universe, &params.roots, sorts, cons)?
        }
        Body::Record(universe, params, fields) => {
            let mut seen = HashSet::new();
            want(
                params
                    .names
                    .iter()
                    .chain(&fields.names)
                    .all(|name| seen.insert(name)),
                INVALID_SIGNATURE,
            )?;
            level(universe, p.arity)?;
            w.tele(&params.roots, 0)?;
            w.tele(&fields.roots, params.roots.len())?;
        }
        _ => {}
    }
    Ok((w.plan, want(!w.mixed_face, ILL_SORTED)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_beyond_u32_are_refused() {
        // Reaching these bounds through `Walk` or `PerItem` would need a frame of over 4 GiB or
        // 2^31 distinct values; test the checked conversions at their boundaries instead.
        assert_eq!(fit_u32(0), Some(0));
        assert_eq!(fit_u32(1), Some(1));
        assert_eq!(fit_u32(u32::MAX as usize), Some(u32::MAX));
        assert_eq!(list_u32(0), Some(0));
        assert_eq!(list_u32((u32::MAX - 1) as usize), Some(u32::MAX - 1));
        assert_eq!(list_u32(u32::MAX as usize), None);
        assert_eq!(value_u32(0), Some(0));
        assert_eq!(value_u32((1usize << 31) - 1), Some((1 << 31) - 1));
        assert_eq!(value_u32(1usize << 31), None);
        assert_eq!(value_u32(u32::MAX as usize), None);
        if let Some(over) = (u32::MAX as usize).checked_add(1) {
            assert_eq!(fit_u32(over), None);
            assert_eq!(list_u32(over), None);
            assert_eq!(value_u32(over), None);
            let why = std::panic::catch_unwind(|| count_u32(over)).unwrap_err();
            assert!(matches!(why.downcast_ref::<Stop>(), Some(Stop::Limit(0))));
        }
    }
}
