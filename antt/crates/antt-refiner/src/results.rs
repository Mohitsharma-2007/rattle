// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The results of recursive calls as functions, for the constant of an `unfold … in` (s4 §4.15).

use crate::matches::Step;
use crate::{Called, Cx, El};
use antt_matches::rec;
use antt_values::hash::Map;
use antt_values::{Binder, Kind, Name, Node, Tm, Val};
use std::rc::Rc;

/// What serves a call, up to its first argument: the level of the hypothesis, and the fields that are taken of it.
type Front = (u32, Vec<Name>);

/// Where a call has an argument of the function that stands for it.
#[derive(Clone, Copy)]
enum Has {
    /// a step of its spine
    Step(usize),
    /// at that step, a dimension
    Dim(usize, usize),
    /// at that step, an argument of the part `z t̄`: the step of that part's spine
    Within(usize, usize),
}

impl Has {
    fn step(self) -> usize {
        match self {
            Has::Step(k) | Has::Dim(k, _) | Has::Within(k, _) => k,
        }
    }

    fn in_a_cube_with(&self, next: &Has) -> bool {
        matches!((self, next), (Has::Dim(j, _), Has::Dim(k, _)) if j == k)
    }
}

/// A call at the variables of its function, which are the innermost ones.
struct Shape {
    call: Tm,
    has: Vec<Has>,
    /// how many steps it has
    steps: usize,
    /// what serves it there; where that has the variables, if it has each as an argument; and its steps
    by: Tm,
    by_has: Option<Vec<Has>>,
    by_steps: usize,
}

/// The calls that one hypothesis serves alike, as a function of what they pass where it is general.
struct General {
    /// the function: each call beside what serves it
    handed: Tm,
    ty: Val,
    has: Vec<Has>,
    whole: Shape,
    /// without the last variables, if it is handed in so: a form inside this one has taken it so
    short: Option<Shape>,
}

/// A function by its number, its arguments, and what stands on the call beyond them.
type Found<'h> = (usize, Vec<Tm>, Vec<Step<'h>>);

/// The terms that are done, each under so many binders of its own.
pub type Done = Map<(Tm, u32), Tm>;

/// What a term is taken over.
pub struct Calls<'a> {
    pub generals: &'a Generals,
    /// the depth of the context
    pub depth: u32,
    /// the levels of the functions and hypotheses
    pub recursion: &'a [u32],
    /// the levels of the `let`s that are bound again, over the functions
    pub lets: &'a [u32],
}

impl Calls<'_> {
    /// How many variables come in: one for each function, and then the `let`s.
    fn count(&self) -> u32 {
        (self.generals.all.len() + self.lets.len()) as u32
    }
}

/// The functions for a form's calls.
#[derive(Default)]
pub struct Generals {
    all: Vec<General>,
    by_call: Map<Tm, bool>,
    by_front: Map<Front, Vec<usize>>,
}

impl Generals {
    /// What the form hands in for each, with its type.
    pub fn handed(&self) -> impl Iterator<Item = (Tm, Val)> {
        self.all.iter().map(|it| (it.handed, it.ty))
    }
}

impl<'h> El<'_, 'h> {
    /// The functions for those of these calls that stand in contexts that extend `cx`, or that of the value of one of these `let`s of
    /// `cx`: each with its text and the term that serves it. A call for which there is none is left out.
    pub fn as_functions(
        &mut self,
        cx: Cx,
        calls: &[(antt_tree::syntax::TmId, Cx, Tm)],
        lets: &[u32],
    ) -> Generals {
        let mut all = Generals::default();
        for &(e, there, served) in calls {
            self.m.meter.probe();
            // (a function that matches in a `where` block has calls of its own)
            let alike = match (self.serving(there), self.serving(cx)) {
                (Some(a), Some(b)) => Rc::ptr_eq(&a.block, &b.block) && a.clause == b.clause,
                _ => false,
            };
            let shared = match self.m.is_made_from(there.k, cx.k) {
                _ if !alike => None,
                true => Some(cx.depth()),
                false => lets.iter().rev().copied().find(|&l| {
                    let outer = self.m.outer(cx.k, l);
                    self.m.is_made_from(there.k, outer)
                }),
            };
            if let Some(shared) = shared {
                let depths = [cx.depth(), shared];
                // (where the call needs one argument of a part `z t̄`, the part is taken as it is)
                [true, false].into_iter().find(|&parts| {
                    let call = (e, there, served);
                    (self.generalized(depths, parts, cx, call, &mut all)).is_some()
                });
            }
        }
        all
    }

    fn front(&self, served: Tm, depth: u32) -> Option<Front> {
        let (head, steps) = self.spine(served);
        let fields = steps.iter().map_while(|it| match it {
            Step::Field(name) => Some(*name),
            _ => None,
        });
        Some((depth - 1 - self.m.terms.var(head)?, fields.collect()))
    }

    /// Variables go for the arguments that the serving node binds again (matches 11.8, 2) and for those of a part `z t̄`, there and
    /// where another argument repeats one. The rest names nothing but the first `shared` variables, which are those of `cx` too, and the
    /// call so made is served anew, outside the form. `parts`: a part's arguments are general.
    fn generalized(
        &mut self,
        [n, shared]: [u32; 2],
        parts: bool,
        cx: Cx,
        (e, there, served): (antt_tree::syntax::TmId, Cx, Tm),
        all: &mut Generals,
    ) -> Option<()> {
        let (mut depth, mut both) = (there.depth(), self.m.zonk(there.k, served));
        // (a call that leaves out columns is served under a λ for each)
        let written = loop {
            both = match self.m.node(both) {
                Node::Both(_, written) => break written,
                Node::The(_, it) => it,
                Node::Lam(_, it) | Node::ExtLam(it) => {
                    depth += 1;
                    it
                }
                _ => return None,
            };
        };
        if self.m.terms.hole(written) {
            return None;
        }
        let serving = self.serving(there)?.clone();
        let (call, nodes) = (
            serving.block.calls[serving.clause].get(&e)?,
            serving.nodes.as_ref()?,
        );
        let taken = rec::takes_by_the_calls_choice(nodes, call.id)?;
        let (place, _, count) = rec::descends_at(nodes, call.id)?;
        let (f, steps) = self.spine(written);
        let f = depth - 1 - self.m.terms.var(f)?;
        if f >= shared {
            return None;
        }
        // the steps that the columns take, with the first column of each
        let (mut columns, mut taken_up) = (Vec::new(), 0);
        for step in &steps {
            if taken_up == call.args.len() {
                break;
            }
            columns.push(taken_up);
            taken_up += match step {
                Step::Arg(_) => 1,
                Step::Dims(dims) => dims.len(),
                _ => return None,
            };
        }
        if taken_up != call.args.len() {
            return None;
        }
        let general = |j: usize| {
            j != place.column && taken.iter().any(|it| it.column == j && it.path.is_empty())
        };
        let (mut has, mut contexts) = (Vec::new(), vec![cx]);
        let last = |all: &[Cx]| *all.last().expect("the first");
        // the arguments of a part of an infinitary field
        let mut part = None;
        if parts && count > 0 && place.path.is_empty() {
            let at = columns.iter().position(|&j| j == place.column)?;
            let Step::Arg(arg) = steps[at] else {
                return None;
            };
            let (z, given) = self.spine(arg);
            let from = given.len().checked_sub(count)?;
            let z = self.stepped(z, &given[..from]);
            let z = self.m.moved_by(z, [depth, n, shared], &|_, _| None)?;
            let mut ty = self.m.infer_in(cx.k, z).ok()?;
            let mut puts = Vec::new();
            for (k, step) in given.iter().enumerate().skip(from) {
                let Step::Arg(t) = step else {
                    return None;
                };
                let (former, y) = self.variable_for(&mut contexts, ty)?;
                ty = self.m.pi_cod(former, y);
                has.push(Has::Within(at, k));
                puts.push(*t);
            }
            part = Some((at, z, puts));
        }
        let puts = part.as_ref().map_or(Vec::new(), |it| it.2.clone());
        let (within_parts, mut done) = (puts.len() as u32, Map::default());
        // the call at those variables, each argument in the context that was reached there
        let (mut ty, mut args) = (self.m.type_at(cx.k, f), Vec::new());
        for (at, (step, &j)) in steps.iter().zip(&columns).enumerate() {
            let former = self.m.force(ty);
            let dims = match step {
                Step::Dims(dims) => *dims,
                Step::Arg(a) => std::slice::from_ref(a),
                _ => return None,
            };
            let cube = matches!(step, Step::Dims(_));
            let right = if cube { Kind::Ext } else { Kind::Pi };
            if self.m.kind(former) != right || cube && self.m.binds(former) != dims.len() {
                return None;
            }
            let mut values = Vec::new();
            for (k, &a) in dims.iter().enumerate() {
                if general(j + k) {
                    let y = match cube {
                        true => {
                            let i = Called::Hint(self.m.name("i"));
                            let (inner, y) = self.bind(last(&contexts), i, Val::INTERVAL);
                            contexts.push(inner);
                            y
                        }
                        false => self.variable_for(&mut contexts, ty)?.1,
                    };
                    has.push(if cube { Has::Dim(at, k) } else { Has::Step(at) });
                    args.push((self.m.out().var(0), last(&contexts).depth()));
                    values.push(y);
                    continue;
                }
                let here = last(&contexts);
                let new = match &part {
                    Some((of, z, puts)) if *of == at => {
                        let z = self.m.shift(*z, here.depth() - n);
                        let ys = (0..puts.len() as u32).map(|k| here.index(n + k));
                        let ys = Vec::from_iter(ys.map(|x| self.m.out().var(x)));
                        self.m.out().app(z, &ys)
                    }
                    _ => {
                        let a = match puts.iter().position(|&t| t == a) {
                            Some(k) => self.m.out().var(within_parts - 1 - k as u32),
                            None => self.over_calls(&puts, a, 0, &mut done),
                        };
                        let put = |m: &mut antt_values::Machine<'_>, l: u32| {
                            let k = l.checked_sub(depth)?;
                            Some(m.out().var(here.depth() - 1 - n - k))
                        };
                        let depths = [depth + within_parts, here.depth(), shared];
                        self.m.moved_by(a, depths, &put)?
                    }
                };
                values.push(self.eval(here, new));
                args.push((new, here.depth()));
            }
            ty = match cube {
                true => {
                    let run = self.m.run_of(&values);
                    self.m.family(former, run)
                }
                false => self.m.pi_cod(former, values[0]),
            };
        }
        let whole = last(&contexts);
        let up = |el: &mut Self, (a, at): (Tm, u32)| el.m.shift(a, whole.depth() - at);
        let args = Vec::from_iter(args.into_iter().map(|it| up(self, it)));
        let (mut w, mut from) = (self.m.out().var(whole.index(f)), 0);
        for step in &steps[..columns.len()] {
            w = match step {
                Step::Dims(dims) => {
                    let new = &args[from..from + dims.len()];
                    from += dims.len();
                    self.mk(Node::ExtApp(w, new))
                }
                _ => {
                    from += 1;
                    self.m.out().app(w, &[args[from - 1]])
                }
            };
        }
        if let Some(&made) = all.by_call.get(&w) {
            return made.then_some(());
        }
        all.by_call.insert(w, false);
        let served = self.try_to_serve(whole, e, w, None).ok()?.ok()?;
        let served = self.m.zonk(whole.k, served);
        let Node::Both(by, w) = self.m.node(served) else {
            return None;
        };
        let front = self.front(by, whole.depth())?;
        let (handed, ty, short) = self.over_its_variables(&contexts, [by, w])?;
        let short = short.map(|(left, by, w)| self.at_its_variables(&has[..left], by, w));
        let whole = self.at_its_variables(&has, by, w);
        all.by_call.insert(whole.call, true);
        all.by_front.entry(front).or_default().push(all.all.len());
        all.all.push(General {
            handed,
            ty,
            has,
            whole,
            short,
        });
        Some(())
    }

    fn at_its_variables(&self, has: &[Has], by: Tm, call: Tm) -> Shape {
        Shape {
            call,
            has: has.to_vec(),
            steps: self.spine(call).1.len(),
            by,
            by_has: self.has_each_variable(by, has.len() as u32),
            by_steps: self.spine(by).1.len(),
        }
    }

    /// Where the term has the innermost variables, the outermost of them first, as arguments of its head.
    fn has_each_variable(&self, t: Tm, count: u32) -> Option<Vec<Has>> {
        let steps = self.spine(t).1;
        let find = |x| {
            let is = |t: &Tm| self.m.terms.var(*t) == Some(x);
            steps.iter().enumerate().find_map(|(at, step)| match step {
                Step::Arg(a) => is(a).then_some(Has::Step(at)),
                Step::Dims(dims) => dims.iter().position(is).map(|k| Has::Dim(at, k)),
                _ => None,
            })
        };
        (0..count).rev().map(find).collect()
    }

    /// Binds a variable of the domain of a Π type; the type's own form, and the variable.
    fn variable_for(&mut self, contexts: &mut Vec<Cx>, ty: Val) -> Option<(Val, Val)> {
        let former = self.m.force(ty);
        if self.m.kind(former) != Kind::Pi {
            return None;
        }
        let dom = self.m.pi_dom(former);
        // (a dimension, a cofibration or a proof is handed on by no hypothesis)
        if matches!(dom, Val::INTERVAL | Val::COF_SORT) {
            return None;
        }
        let text = self.m.text_in(former);
        let name = self.m.terms.binder(text);
        let outer = *contexts.last().expect("the first");
        let (inner, y) = self.bind(outer, Called::Hint(name), dom);
        contexts.push(inner);
        (y != Val::STAR).then_some((former, y))
    }

    /// What serves a call and the call as it is written, as a function of the variables since the first of these contexts, with its
    /// type: that of the call without the last arguments that are variables. Third, if the function is what serves the call beside it
    /// without some of these: how many variables are left, and the two.
    fn over_its_variables(
        &mut self,
        contexts: &[Cx],
        [mut by, mut w]: [Tm; 2],
    ) -> Option<(Tm, Val, Option<(usize, Tm, Tm)>)> {
        let (cx, mut left) = (contexts[0], contexts.len() - 1);
        let whole = self.mk(Node::Both(by, w));
        let (mut handed, mut alike) = (whole, true);
        while left > 0 {
            let depth = contexts[left].depth();
            let Some((shorter, cube)) = self.without_the_last(w, depth, left as u32) else {
                break;
            };
            let count = cube.unwrap_or(1);
            let served = self.without_the_last(by, depth, left as u32);
            alike &= served.is_some_and(|it| it.1 == cube);
            left -= count as usize;
            w = shorter;
            handed = match (served, cube) {
                (Some((shorter, _)), _) if alike => {
                    by = shorter;
                    self.mk(Node::Both(by, w))
                }
                (_, Some(count)) => (0..count).fold(handed, |t, _| self.mk(Node::ExtLam(t))),
                (_, None) => {
                    let name = self.name_of_the_last(contexts[left + 1]);
                    self.m.out().lam(name, Binder::Term, handed)
                }
            };
        }
        let short = (alike && left + 1 < contexts.len()).then_some((left, by, w));
        let mut ty = self.m.infer_in(contexts[left].k, w).ok()?;
        for k in (0..left).rev() {
            let (outer, inner) = (contexts[k], contexts[k + 1]);
            let of = self.m.type_at(inner.k, outer.depth());
            if of == Val::INTERVAL {
                return None;
            }
            let (dom, cod) = (self.m.quote(outer.k, of), self.m.quote(inner.k, ty));
            let name = self.name_of_the_last(inner);
            handed = self.m.out().lam(name, Binder::Term, handed);
            let pi = self.m.out().pi(name, dom, cod);
            ty = self.eval(outer, pi);
        }
        assert!(
            self.m.terms.loose(handed) <= cx.depth(),
            "each variable of the function is bound"
        );
        Some((handed, ty, short))
    }

    fn name_of_the_last(&mut self, cx: Cx) -> Name {
        self.names_at(cx, &[cx.depth() - 1])[0]
    }

    /// The term without its last step, if that is the innermost variables, at most so many, and the rest names none of them; of a
    /// cube, with how many there are.
    fn without_the_last(&mut self, t: Tm, depth: u32, most: u32) -> Option<(Tm, Option<u32>)> {
        let (head, steps) = self.spine(t);
        let (last, before) = steps.split_last()?;
        let (all, cube) = match last {
            Step::Arg(a) => (std::slice::from_ref(a), None),
            Step::Dims(dims) => (*dims, Some(dims.len() as u32)),
            _ => return None,
        };
        let count = all.len() as u32;
        let innermost =
            (all.iter().zip((0..count).rev())).all(|(&a, x)| self.m.terms.var(a) == Some(x));
        if !innermost || count > most {
            return None;
        }
        let shorter = self.stepped(head, before);
        let to = depth - count;
        let shorter = self.m.moved_by(shorter, [depth, to, to], &|_, _| None)?;
        Some((shorter, cube))
    }

    /// `t`, under `under` binders of its own in the context, with each recursive call as its function at the call's arguments. The
    /// functions, and after them the `let`s, are new variables right outside those binders. None: there is none for one of the calls.
    pub fn over_functions(
        &mut self,
        over: &Calls,
        t: Tm,
        under: u32,
        done: &mut Done,
    ) -> Option<Tm> {
        if self.m.terms.loose(t) <= under {
            return Some(t);
        }
        if let Some(&known) = done.get(&(t, under)) {
            return Some(known);
        }
        self.m.deeper();
        let here = over.depth + under;
        let level = |x| here - 1 - x;
        let names = |el: &Self, t| {
            let mut all = over.recursion.iter();
            all.any(|&l| el.m.terms.mentions(t, level(l), level(l) + 1))
        };
        let head = |el: &Self| el.m.terms.var(el.spine(t).0).map(level);
        let new = match self.m.node(t) {
            Node::Var(x) if let Some(k) = over.lets.iter().rposition(|&l| l == level(x)) => {
                let after = over.lets.len() - 1 - k;
                self.m.out().var(under + after as u32)
            }
            Node::Both(served, written) if names(self, t) => {
                let found = self.its_function(over, [served, written], true, under)?;
                self.the_function_for(over, found, under, done)?
            }
            // (a value shows what serves a call, and not the call)
            Node::Var(_) | Node::App(..) | Node::ExtApp(..) | Node::Proj(..) | Node::OutS(_)
                if head(self).is_some_and(|l| over.recursion.contains(&l)) =>
            {
                let found = self.its_function(over, [t, t], false, under)?;
                self.the_function_for(over, found, under, done)?
            }
            Node::Var(x) => self.m.out().var(x + over.count()),
            _ => {
                let kids = Vec::from_iter(self.m.terms.kids(t));
                let kids = (kids.into_iter())
                    .map(|(kid, k)| self.over_functions(over, kid, under + k, done));
                let kids = kids.collect::<Option<Vec<_>>>()?;
                self.m.out().remake(t, &kids)
            }
        };
        done.insert((t, under), new);
        Some(new)
    }

    fn the_function_for(
        &mut self,
        over: &Calls,
        (at, args, rest): Found<'h>,
        under: u32,
        done: &mut Done,
    ) -> Option<Tm> {
        let all = &over.generals.all;
        let args = args
            .into_iter()
            .map(|a| self.over_functions(over, a, under, done));
        let args = args.collect::<Option<Vec<_>>>()?;
        let (mut new, mut from) = (self.m.out().var(under + over.count() - 1 - at as u32), 0);
        for same in all[at].has[..args.len()].chunk_by(Has::in_a_cube_with) {
            let these = &args[from..from + same.len()];
            from += same.len();
            new = match same[0] {
                Has::Dim(..) => self.mk(Node::ExtApp(new, these)),
                _ => self.m.out().app(new, these),
            };
        }
        for step in rest {
            new = match step {
                Step::Arg(a) => {
                    let a = self.over_functions(over, a, under, done)?;
                    self.m.out().app(new, &[a])
                }
                Step::Dims(dims) => {
                    let dims = (dims.iter()).map(|&r| self.over_functions(over, r, under, done));
                    let dims = dims.collect::<Option<Vec<_>>>()?;
                    self.mk(Node::ExtApp(new, &dims))
                }
                _ => self.stepped(new, &[step]),
            };
        }
        Some(new)
    }

    /// Of a call that is served: its function, the arguments at which that gives the call, and what stands on the call beyond. It is
    /// known by the call as it is written, or, if only that is at hand, by what serves it.
    fn its_function(
        &mut self,
        over: &Calls,
        [served, shown]: [Tm; 2],
        written: bool,
        under: u32,
    ) -> Option<Found<'h>> {
        let (generals, here) = (over.generals, over.depth + under);
        let (level, mut fields) = self.front(served, here)?;
        let (head, steps) = self.spine(shown);
        loop {
            let these = generals.by_front.get(&(level, fields.clone()));
            let shapes = these.into_iter().flatten().flat_map(|&at| {
                let it = &generals.all[at];
                [Some(&it.whole), it.short.as_ref()].map(|shape| (at, shape))
            });
            for (at, shape) in shapes {
                let Some(it) = shape else {
                    continue;
                };
                let (whole, has, count) = match (written, &it.by_has) {
                    (true, _) => (it.call, &it.has, it.steps),
                    (false, Some(has)) => (it.by, has, it.by_steps),
                    (false, None) => continue,
                };
                let Some(columns) = steps.get(..count) else {
                    continue;
                };
                let args = has.iter().map(|&has| self.what_it_has(columns, has));
                let Some(args) = args.collect::<Option<Vec<_>>>() else {
                    continue;
                };
                let general = self.m.shifted(whole, under, args.len() as u32);
                if self.m.put_for(general, here, &args) == self.stepped(head, columns) {
                    return Some((at, args, steps[count..].to_vec()));
                }
            }
            fields.pop()?;
        }
    }

    fn what_it_has(&self, steps: &[Step], has: Has) -> Option<Tm> {
        match (has, steps[has.step()]) {
            (Has::Step(_), Step::Arg(a)) => Some(a),
            (Has::Dim(_, k), Step::Dims(dims)) => dims.get(k).copied(),
            (Has::Within(_, k), Step::Arg(a)) => match self.spine(a).1.get(k) {
                Some(&Step::Arg(a)) => Some(a),
                _ => None,
            },
            _ => None,
        }
    }
}
