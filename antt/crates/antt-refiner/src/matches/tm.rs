// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Emitted terms: a tree over the match's binders, written once where it is wanted.

use super::{Judge, K, T, V, X};
use antt_matches::sem::{ElimHead, Sem};
use antt_values::At;
use antt_values::hash::Map;
use antt_values::{
    Binder, ConId, DataId, DefId, Exact, Labels, Level, Levels, Machine, Name, Node, Ren, Tag, Tm,
    Val, narrow,
};

/// A run of `Store::lists`.
#[derive(Clone, Copy)]
pub struct Run(u32, u32);

#[derive(Clone, Copy)]
pub enum E {
    /// a term, and its value if that is at hand
    At(At, Val),
    /// a value, to be read back in this context
    Quote(Val, antt_values::Cx),
    Var(X),
    Lam(X, Name, T),
    Pi(X, Name, T, T),
    Let(X, Name, T, T, T),
    /// one dimension of an extension type's abstraction
    ExtLam(X, Name, T),
    /// dimensions (as `Var`s), the family, then face and value by turns
    Ext(Run, Labels, T, Run),
    ExtApp(T, Run),
    /// the dimension that the line binds; from, to, the line, what is carried
    Coe(X, Name, Run),
    App(T, Run),
    /// binders (as `Var`s, or none), types
    RecTy(Labels, Run, Run),
    Rec(Labels, Run),
    Proj(T, Name),
    The(T, T),
    Con(ConId, Run),
    /// the second of each pair for the first
    Renamed(Run, T),
    /// the body of a closed function of so many arguments, which is written out at them
    Body(u32, Tm),
    BodyAt(Tm, Run),
}

#[derive(Clone, Copy)]
pub struct Bound {
    pub level: u32,
    pub class: Binder,
    pub val: Val,
    pub name: Name,
    /// a pattern has given the name
    pub named: bool,
    /// the binder for which it stands
    pub like: Option<X>,
}

/// What the matches in progress have made.
#[derive(Default)]
pub struct Store {
    pub binders: Vec<Bound>,
    nodes: Vec<E>,
    lists: Vec<T>,
    /// of nodes that are evaluated as terms, under no face, as far as they were asked for
    values: Map<u32, Val>,
    /// the first term that was written for a node
    written: Map<u32, At>,
    /// the levels below it are those of the context in which a term is being written
    front: u32,
    /// the binders beneath which it is
    placed: Vec<X>,
    /// above the level of every binder
    pub top: u32,
    pub renamed: Exact<2>,
}

impl crate::El<'_, '_> {
    /// The labels `0`, `1`, …
    pub fn positions(&mut self, n: usize) -> Labels {
        self.m.out().positions(n)
    }
}

impl Judge<'_, '_, '_> {
    pub fn node(&mut self, e: E) -> T {
        self.el.m.holds_beside(2 * size_of::<E>());
        let nodes = &mut self.el.matches.store.nodes;
        nodes.push(e);
        T(nodes.len() as u32)
    }

    pub fn read(&self, t: T) -> E {
        self.el.matches.store.nodes[t.0 as usize - 1]
    }

    pub fn run(&mut self, ts: impl IntoIterator<Item = T>) -> Run {
        let lists = &mut self.el.matches.store.lists;
        let from = lists.len();
        lists.extend(ts);
        Run(from as u32, narrow(lists.len()))
    }

    fn nth(&self, run: Run, k: u32) -> T {
        self.el.matches.store.lists[(run.0 + k) as usize]
    }

    pub fn bound(&self, x: X) -> Bound {
        self.el.matches.store.binders[x.0 as usize]
    }

    pub fn vars(&mut self, xs: impl IntoIterator<Item = X>) -> Run {
        let all = Vec::from_iter(xs.into_iter().map(|x| self.node(E::Var(x))));
        self.run(all)
    }

    fn var_at(&self, run: Run, k: u32) -> X {
        match self.read(self.nth(run, k)) {
            E::Var(x) => x,
            _ => unreachable!("a binder"),
        }
    }

    /// Of the outermost eliminator in `t`: what stands in the method of `c`, under these binders; none: any.
    pub fn method_of(&self, mut t: T, c: ConId, binders: &[Option<X>]) -> Option<T> {
        let args = loop {
            t = match self.read(t) {
                E::Lam(.., inner) | E::Let(.., inner) => inner,
                E::App(f, args) if matches!(self.read(f), E::At(..)) => break args,
                E::App(f, _) => f,
                _ => return None,
            };
        };
        let con = self.el.m.con_ref(c);
        let data = self.el.m.data(con.data);
        let method = self.nth(args, (data.params.len() + data.sorts.len()) as u32 + con.at);
        binders
            .iter()
            .try_fold(method, |t, binder| match self.read(t) {
                E::Lam(x, _, body) | E::ExtLam(x, _, body) if binder.is_none_or(|it| it == x) => {
                    Some(body)
                }
                _ => None,
            })
    }

    /// A term that names no variable.
    pub fn closed(&mut self, t: Tm) -> T {
        let cx = antt_values::Cx::empty(self.cx.k.env.lv);
        self.node(E::At(At { tm: t, cx }, Val::NONE))
    }

    pub fn constant(&mut self, n: Node<'_>) -> T {
        let t = self.reference(n);
        self.closed(t)
    }

    fn reference(&mut self, n: Node<'_>) -> Tm {
        match n {
            Node::Def(..)
            | Node::Data(..)
            | Node::Record(..)
            | Node::PathCon(..)
            | Node::Elim(..) => self.el.m.reference(n),
            _ => self.el.mk(n),
        }
    }

    /// A term of the elaborator's, under the context in hand.
    pub fn here_tm(&mut self, t: Tm, val: Val) -> T {
        self.node(E::At(
            At {
                tm: t,
                cx: self.cx.k,
            },
            val,
        ))
    }

    /// What the author wrote, with its value.
    pub fn written(&mut self, tm: Tm, val: Val) -> V {
        let text = self.here_tm(tm, val);
        V { val, text }
    }

    pub fn levels(&mut self, ls: &[Level]) -> Levels {
        self.el.m.levels(ls)
    }

    pub fn quote_tm(&mut self, v: V) -> T {
        // (a name for a variable is written as that variable)
        let name =
            |j: &Self| matches!(j.read(v.text), E::At(it, _) if j.el.m.terms.var(it.tm).is_some());
        if v.text != T::NONE && !(v.val.tag() == Tag::Var && name(self)) {
            return v.text;
        }
        let val = self.amb(v.val);
        self.node(E::Quote(val, self.cx.k))
    }

    /// `0`, `1`, …
    pub fn places(&mut self, n: usize) -> Labels {
        self.el.positions(n)
    }

    pub fn sigma_tm(&mut self, binders: Vec<X>, parts: Vec<T>) -> T {
        let labels = self.places(parts.len());
        let (binders, parts) = (self.vars(binders), self.run(parts));
        self.node(E::RecTy(labels, binders, parts))
    }

    pub fn eliminator(&mut self, (d, sort): (DataId, u32), levels: &[Level]) -> Tm {
        let levels = self.levels(levels);
        self.el.m.elim_node(d, sort, levels)
    }

    /// The eliminator at its parameters, motives and methods. A sort that computes nothing has trivial methods.
    pub fn cases(&mut self, head: &ElimHead<K>, methods: Vec<T>) -> T {
        let levels = [&head.levels[..], &[head.motive_level]].concat();
        let elim = self.eliminator(head.sort, &levels);
        let elim = self.closed(elim);
        let mut args = head.ps.clone();
        args.extend(self.motives(head));
        let (data, mut methods) = (self.el.m.data(head.sort.0), methods.into_iter());
        for k in 0..data.cons.len() {
            args.push(match self.computes(head, data.cons[k].sort) {
                true => methods.next().expect("a method for each constructor"),
                false => self.trivial_method(head.sort.0, k),
            });
        }
        self.app(elim, args)
    }

    pub fn computes(&self, head: &ElimHead<K>, sort: u32) -> bool {
        sort == head.sort.1 || head.siblings.iter().any(|it| it.0.1 == sort)
    }

    pub fn trivial_method(&mut self, d: DataId, k: usize) -> T {
        let (data, none) = (self.el.m.data(d), self.places(0));
        let mut body = self.el.mk(Node::Rec(none, &[]));
        for _ in 0..data.cons[k].dims {
            body = self.el.mk(Node::ExtLam(body));
        }
        let recs = &data.info().cons[k].recs;
        let takes = recs.len() + recs.iter().flatten().count();
        let method = self.el.m.out().lams(takes as u32, body);
        self.closed(method)
    }

    pub fn unit_type(&mut self, l: Level) -> Tm {
        let l = self.levels(&[l]);
        let unit = self
            .prim()
            .map_or(Node::Star, |it| Node::Record(it.unit, l));
        self.reference(unit)
    }

    /// The definition as its body at its arguments, with the eliminator for `J` (matches 9.1). `diag`: this term for the call of that
    /// definition.
    pub fn written_out(&mut self, d: DefId, levels: &[Level], diag: Option<(DefId, Tm)>) -> T {
        let levels = self.levels(levels);
        let key = (d, levels, diag.map(|it| it.1));
        let known = self.el.matches.bodies.get(&key).copied();
        let (takes, body) = known.unwrap_or_else(|| {
            let whole = (self.el.m.body_text(d, Default::default()))
                .expect("a derived definition has its body");
            let (takes, body) = self.el.m.terms.lams(whole);
            let body = self.at_levels(body, levels, diag);
            self.el.matches.bodies.insert(key, (takes, body));
            (takes, body)
        });
        match takes {
            0 => self.closed(body),
            _ => self.node(E::Body(takes, body)),
        }
    }

    fn at_levels(&mut self, t: Tm, levels: Levels, diag: Option<(DefId, Tm)>) -> Tm {
        let prim = self.prim();
        let call_of =
            |m: &Machine, f| diag.filter(|it| m.terms.def(f).is_some_and(|d| d.0 == it.0));
        self.el.m.rewrite(t, &mut |m, t, _| match m.node(t) {
            Node::App(..) if let Some((_, by)) = call_of(m, m.terms.head_of(t)) => Some(by),
            Node::Type(l) => {
                let l = m.inst_level(l, levels);
                Some(m.out().mk(Node::Type(l)))
            }
            node => {
                let ls = m.inst_levels(m.terms.levels_at(t)?, levels);
                Some(match (node, prim) {
                    (Node::Def(d, _), Some(prim)) if d == prim.j => m.elim_node(prim.id, 0, ls),
                    _ => m.at_levels(t, ls),
                })
            }
        })
    }

    pub fn value_of(&mut self, t: T) -> Val {
        self.el.m.meter.probe();
        match self.read(t) {
            E::Quote(v, _) => v,
            E::At(_, v) if v != Val::NONE => v,
            E::Var(x) => self.bound(x).val,
            E::The(_, t) => self.value_of(t),
            E::App(f, args) => {
                let f = self.value_of(f);
                let args =
                    Vec::from_iter((0..args.1 - args.0).map(|k| self.value_of(self.nth(args, k))));
                self.el.m.apps(f, args)
            }
            E::Proj(r, label) => {
                let r = self.value_of(r);
                self.el.m.proj(r, label)
            }
            _ => {
                let keeps = self.face == antt_values::Subst::ID;
                if let Some(&known) = self.el.matches.store.values.get(&t.0).filter(|_| keeps) {
                    return known;
                }
                let tm = self.emit(t, self.cx.depth());
                let cx = self.before_the_faces.unwrap_or(self.cx.k);
                if cx.depth == self.cx.depth() {
                    let written = &mut self.el.matches.store.written;
                    written.entry(t.0).or_insert(At { tm, cx });
                }
                let v = self.el.eval(self.cx, tm);
                if keeps {
                    self.el.matches.store.values.insert(t.0, v);
                }
                v
            }
        }
    }

    /// The term under the first `depth` entries of the context, beyond which it names nothing.
    pub fn emit(&mut self, t: T, depth: u32) -> Tm {
        let mut out = Ren::own(self.cx.k);
        (out.prefix, out.src) = (depth, self.el.matches.store.top.max(self.cx.depth()));
        self.el.matches.store.front = depth;
        self.write(t, depth, &mut out)
    }

    /// From here on the level is written at this place. Returns what `back` takes.
    fn place(level: u32, place: u32, out: &mut Ren) -> (u32, u32, Option<u32>) {
        let prefix = out.prefix;
        out.extra.extend((level + 1..prefix).map(|l| (l, l)));
        let stays = u32::from(level == prefix && level == place);
        (out.prefix, out.stamp) = (prefix.min(level) + stays, 0);
        (prefix, level, out.extra.level(level, place))
    }

    fn back((prefix, level, old): (u32, u32, Option<u32>), out: &mut Ren) {
        (out.prefix, out.stamp) = (prefix, 0);
        match old {
            Some(place) => out.extra.level(level, place),
            None => out.extra.remove(level),
        };
    }

    fn under<R>(
        &mut self,
        x: X,
        place: u32,
        out: &mut Ren,
        f: impl FnOnce(&mut Self, &mut Ren) -> R,
    ) -> R {
        let (level, front) = (self.bound(x).level, self.el.matches.store.front);
        let was = Self::place(level, place, out);
        self.el.matches.store.front = front.min(level);
        self.el.matches.store.placed.push(x);
        let found = f(self, out);
        self.el.matches.store.placed.pop();
        self.el.matches.store.front = front;
        Self::back(was, out);
        found
    }

    /// In the audit: each variable of the text is the one of the binder that is written for its level.
    fn names_its_binders(&mut self, it: At) {
        for x in Vec::from_iter(self.el.m.free(it.tm, false)) {
            let level = it.cx.depth - 1 - x;
            let mut placed = self
                .el
                .matches
                .store
                .placed
                .iter()
                .rev()
                .map(|&x| self.bound(x));
            let (meant, placed) = (
                self.el.m.at_level(it.cx.env, level),
                placed.find(|it| it.level == level),
            );
            if let Some(placed) =
                placed.filter(|it| [it.val, meant].iter().all(|v| v.tag() == Tag::Var))
            {
                let [a, b] = [placed.val, meant].map(|v| self.el.m.binder_of(v));
                assert!(
                    a == b,
                    "audit: a text names another binder than is written for it"
                );
            }
        }
    }

    fn stamped(&mut self, depth: u32, out: &mut Ren) {
        if out.stamp == 0 || out.dst != depth {
            (out.stamp, out.dst) = (self.el.m.stamp(), depth);
        }
    }

    /// What is not to be admitted may hold a call as it is written, which has no term outside.
    fn relocated(&mut self, tm: Tm, from: u32, out: &Ren) -> Option<Tm> {
        let el = &mut *self.el;
        el.m.relocate(tm, from, out, &mut el.matches.store.renamed)
            .or_else(|| {
                let calls = |it: &(_, u32)| {
                    it.1 < from && el.m.terms.mentions(tm, from - 1 - it.1, from - it.1)
                };
                let open = el.is_not_to_be_admitted();
                (open && el.functions_around(self.cx).iter().any(calls)).then(|| el.a_gap_for(tm))
            })
    }

    fn or_none(&mut self, t: Option<Tm>) -> Tm {
        t.unwrap_or_else(|| {
            _ = self
                .broken::<()>("a term of the compiled match names a variable that is not in scope");
            self.el.mk(Node::Star)
        })
    }

    fn all(&mut self, run: Run, depth: u32, out: &mut Ren) -> Vec<Tm> {
        (0..run.1 - run.0)
            .map(|k| self.write(self.nth(run, k), depth, out))
            .collect()
    }

    /// Under the binders of the run from the k-th on.
    fn under_all<R>(
        &mut self,
        xs: Run,
        k: u32,
        depth: u32,
        out: &mut Ren,
        f: impl FnOnce(&mut Self, u32, &mut Ren) -> R,
    ) -> R {
        self.el.m.meter.probe();
        if xs.0 + k == xs.1 {
            return f(self, depth, out);
        }
        let x = self.var_at(xs, k);
        self.under(x, depth, out, |j, out| {
            j.under_all(xs, k + 1, depth + 1, out, f)
        })
    }

    fn write(&mut self, t: T, depth: u32, out: &mut Ren) -> Tm {
        self.el.m.meter.probe();
        self.el.m.meter.walk(1);
        let inner = |j: &mut Self, x, body, out: &mut Ren| {
            j.under(x, depth, out, |j, out| j.write(body, depth + 1, out))
        };
        let written = self.el.matches.store.written.get(&t.0);
        match written.map_or(self.read(t), |&it| E::At(it, Val::NONE)) {
            E::Quote(v, k) => {
                if cfg!(antt_audit_read_back)
                    && let Ok(tm) = self.el.m.unaudited(|m| m.read(&Ren::own(k), v))
                {
                    self.names_its_binders(At { tm, cx: k });
                }
                self.stamped(depth, out);
                (out.env, out.lets, out.home) = (k.env.list, k.lets, k);
                let computed = self.el.computed_for_a_form(self.cx, k, v, Val::NONE);
                let renamed = &mut self.el.matches.store.renamed;
                let tm = computed.and_then(|t| self.el.m.relocate(t, k.depth, out, renamed));
                let tm = tm.or_else(|| self.el.m.read(out, v).ok()).or_else(|| {
                    // (an open blank may stand at what has left, and does not read it)
                    let tm = self.el.m.read(&Ren::own(k), v).ok()?;
                    self.relocated(tm, k.depth, out)
                });
                let tm = tm.map(|t| self.el.m.as_computed(t));
                self.or_none(tm)
            }
            E::At(At { tm, cx }, _) => {
                if cfg!(antt_audit_read_back) {
                    self.names_its_binders(At { tm, cx });
                }
                let (from, front) = (cx.depth, self.el.matches.store.front);
                let shared = self.el.m.outer(cx, from.min(front));
                assert!(
                    self.el.m.is_made_from(self.cx.k, shared)
                        || self.el.m.extends(self.cx.k, shared),
                    "a term is used outside the context in which it was written"
                );
                self.stamped(depth, out);
                let tm = self.relocated(tm, from, out);
                self.or_none(tm)
            }
            E::Var(x) => {
                let level = self.bound(x).level;
                let place = if level < out.prefix {
                    Some(level)
                } else {
                    out.extra.get(level)
                };
                let tm = place.map(|place| self.el.mk(Node::Var(depth - 1 - place)));
                self.or_none(tm)
            }
            E::Lam(x, name, body) => {
                let body = inner(self, x, body, out);
                let binder = self.bound(x).class;
                self.el.m.out().lam(name, binder, body)
            }
            E::Pi(x, name, dom, cod) => {
                let (dom, cod) = (self.write(dom, depth, out), inner(self, x, cod, out));
                self.el.m.out().pi(name, dom, cod)
            }
            E::Let(x, name, ty, value, body) => {
                let (ty, value) = (self.write(ty, depth, out), self.write(value, depth, out));
                let body = inner(self, x, body, out);
                self.el.m.out().let_in(name, ty, value, body)
            }
            E::ExtLam(x, name, body) => {
                let body = inner(self, x, body, out);
                self.el.m.out().named(Node::ExtLam(body), &[name])
            }
            E::Ext(dims, names, family, faces) => {
                self.under_all(dims, 0, depth, out, |j, depth, out| {
                    let (family, faces) = (j.write(family, depth, out), j.all(faces, depth, out));
                    let ext = Node::Ext(dims.1 - dims.0, family, faces.as_chunks().0);
                    let names = j.el.m.terms.labels(names);
                    j.el.m.out().named(ext, names)
                })
            }
            E::ExtApp(e, dims) => {
                let (e, dims) = (self.write(e, depth, out), self.all(dims, depth, out));
                self.el.mk(Node::ExtApp(e, &dims))
            }
            E::Coe(x, name, parts) => {
                let [r, s, t] = [0, 1, 3].map(|k| self.write(self.nth(parts, k), depth, out));
                let line = inner(self, x, self.nth(parts, 2), out);
                self.el.m.out().named(Node::Coe([r, s, line, t]), &[name])
            }
            E::App(f, args) => {
                let (f, args) = (self.write(f, depth, out), self.all(args, depth, out));
                self.el.mk(Node::App(f, &args))
            }
            E::RecTy(labels, binders, parts) => {
                let (mut done, mut old) = (Vec::new(), Vec::new());
                for k in 0..parts.1 - parts.0 {
                    done.push(self.write(self.nth(parts, k), depth + k, out));
                    if k < binders.1 - binders.0 {
                        let level = self.bound(self.var_at(binders, k)).level;
                        old.push(Self::place(level, depth + k, out));
                    }
                }
                old.into_iter().rev().for_each(|was| Self::back(was, out));
                self.el.mk(Node::RecTy(labels, &done))
            }
            E::Rec(labels, fields) => {
                let fields = self.all(fields, depth, out);
                self.el.mk(Node::Rec(labels, &fields))
            }
            E::Proj(r, label) => {
                let r = self.write(r, depth, out);
                self.el.mk(Node::Proj(r, label))
            }
            E::The(ty, t) => {
                let (ty, t) = (self.write(ty, depth, out), self.write(t, depth, out));
                self.el.mk(Node::The(ty, t))
            }
            E::Con(c, fields) => {
                let fields = self.all(fields, depth, out);
                self.el.mk(Node::Con(c, &fields))
            }
            E::Renamed(pairs, body) => {
                if pairs.0 == pairs.1 {
                    return self.write(body, depth, out);
                }
                let to = out
                    .level(self.bound(self.var_at(pairs, 1)).level)
                    .expect("a binder in scope");
                let rest = self.node(E::Renamed(Run(pairs.0 + 2, pairs.1), body));
                self.under(self.var_at(pairs, 0), to, out, |j, out| {
                    j.write(rest, depth, out)
                })
            }
            E::Body(..) => unreachable!("a body stands at its arguments"),
            E::BodyAt(body, args) => {
                let args = self.all(args, depth, out);
                let put = |_: &mut Machine, l: u32| Some(args[l as usize]);
                let at = self
                    .el
                    .m
                    .moved_by(body, [args.len() as u32, depth, 0], &put);
                at.expect("a variable of the term was given no value")
            }
        }
    }
}
