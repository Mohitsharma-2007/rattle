// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Recursive calls: as text, and served where they stand (matches §11).

use super::abbrev::Shape;
use super::blanks::Reading;
use super::drive::{Short, Text};
use super::pats::{label, pat_var};
use super::tm::E;
use super::{Judge, K, T, V, X};
use crate::drive::at_a_limit;
use crate::wait::{Because, On, Speaks, Until};
use crate::{Called, Cx, El, Out, Res};
use antt_matches::rec;
use antt_matches::sem::{Ask, Asked, Hint, Leaf, LeafName, Premise, Rule, Sem, Typed, ValueHead};
use antt_matches::state::{NodeKind, NodeRecord, Nodes, Part, Recursion};
use antt_matches::stop::{Asking, finish};
use antt_matches::text::{Call, CallArg, CallId, Clause, Function, FunctionId, Labels, PatStep};
use antt_matches::why::Why;
use antt_tree::Finding;
use antt_tree::finding::parts::Unleveled;
use antt_tree::finding::{
    DependsOnUnadmitted, Kind as Of, Matter, NotStructural, Thing, TypeMismatch,
};
use antt_tree::names::bare;
use antt_tree::syntax::{
    self, ArgKind, ArgPat, BinderKind, DeclId, DeclKind, List, Pat, PatHead, PatId, Tm as Written,
    TmId, Var,
};
use antt_values::hash::{Map, Set};
use antt_values::limit::Meter;
use antt_values::{BlankId, Entry, Kind, Name, Node, Subst, Tm, Val, View};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A function that is being compiled.
#[derive(Clone)]
pub struct Member {
    pub decl: DeclId,
    /// of the variable that stands for it
    pub level: u32,
    /// its columns; an implicit one with its name, and whether it is an instance
    pub columns: Vec<Option<(antt_tree::Name, bool)>>,
}

/// The functions that are compiled together, in one run of the compiler.
pub struct Block {
    pub members: Rc<[Member]>,
    /// each with the level of its variable
    pub levels: Rc<[(DeclId, u32)]>,
    /// of each clause, by the node that writes them
    pub calls: Vec<Map<TmId, Call<K>>>,
    /// those that wait for a hole from the start (matches 16.6 (c)), stand in one, or go across while the members are apart (d)
    uncounted: Rc<[CallId]>,
    /// their clauses, with the calls that the tree is to count
    pub functions: Vec<Function<K>>,
    how: How,
    asked_to_keep: Cell<bool>,
    /// the run has ended, and turns no more
    over: Cell<bool>,
    /// from the moment at which the run only reads the calls' blanks (matches 11.2a)
    pub reading: RefCell<Option<Reading>>,
}

pub type Met = (TmId, Cx, Tm);
type Told = (TmId, Tm, Vec<usize>);

#[derive(Clone, Copy, Default)]
struct How {
    /// no body is read
    dry: bool,
    /// a call may keep a place (matches 11.3)
    keeps: bool,
    /// a call that is refused for a blank turns the run into the reading
    turns: bool,
    /// its refusal is told, with the goals that it has met
    told: bool,
}

/// What a leaf serves its calls by; above the leaves, the block alone.
pub struct Serving {
    pub text: Text,
    pub block: Rc<Block>,
    pub clause: usize,
    /// the case that it covers
    pub case: Vec<u32>,
    /// if the clause has calls
    pub nodes: Option<Nodes<K>>,
    pub leaf: Cx,
    /// the levels of its hypotheses and of the functions, if it has calls
    pub recursion: Vec<u32>,
    pub base: u32,
    pub own: Vec<Option<X>>,
    /// its body has gone into the compiled term
    ended: Cell<bool>,
}

#[derive(Default)]
pub struct State {
    serving: Vec<Rc<Serving>>,
    waiting: Vec<Waiting>,
    /// Calls with a blank in the bodies at hand, once for each reading; none: the run has turned to reading there. Each after its number.
    met: Vec<(usize, Rc<Block>, Option<Met>)>,
    made: usize,
    /// what `calls_that_are_told` said of each call when it was first met, after its number
    told: Vec<(usize, Told)>,
    /// the blanks that were open when a tactic ran that a row has gone past, by the term of the call and the column
    not_told: Set<(Tm, usize)>,
    /// the calls of leaves that have ended, until they are read
    ended: Vec<(Rc<Serving>, Vec<LeafName<K>>, Vec<Met>)>,
    /// of a function and a visit: the calls as they were read, and whether one keeps a place
    found: Vec<(DeclId, Vec<u32>, Vec<Vec<(TmId, Call<K>)>>, bool)>,
}

/// A call for which a stand-in stands.
struct Waiting {
    stand_in: BlankId,
    cx: Cx,
    e: TmId,
    tm: Tm,
    ty: Val,
    on: On,
    /// its type names `on`, so the goal has not told what that is
    untold: bool,
    /// it can be served, and waits for what goes into no term
    served: bool,
}

impl State {
    pub fn mark(&self) -> usize {
        self.made
    }

    /// A run that has turned in a trial that is dropped goes on as before.
    pub fn back_to(&mut self, mark: usize) {
        while let Some((_, block, met)) = self.met.pop_if(|it| it.0 >= mark) {
            if met.is_none() {
                block.reading.take();
            }
        }
    }

    /// Those of the calls since the mark go. A run that has turned stays so, unless it was `alone` and met no other.
    pub fn forget(&mut self, since: usize, alone: bool, here: impl Fn(Met) -> bool) {
        let text = |it: &(usize, _, Option<Met>)| it.2.filter(|_| it.0 >= since);
        match alone && self.met.iter().filter_map(text).all(&here) {
            true => self.back_to(since),
            false => self.met.retain(|it| !text(it).is_some_and(&here)),
        }
    }

    fn ended_in(&mut self, block: &Rc<Block>) -> Vec<(Rc<Serving>, Vec<LeafName<K>>, Vec<Met>)> {
        Vec::from_iter(
            self.ended
                .extract_if(.., |it| Rc::ptr_eq(&it.0.block, block)),
        )
    }

    fn meets(&mut self, block: &Rc<Block>, met: Option<Met>) {
        self.met.push((self.made, block.clone(), met));
        self.made += 1;
    }
}

/// How a recursion is refused.
enum Refused {
    /// and whether a call could keep a place
    As(Finding, bool),
    /// for a blank, and the run came to no end
    Turned(Finding),
    /// and the blanks have been read; `true`: not to the end
    Read(Reading, bool),
}

/// One step of a spine.
#[derive(Clone, Copy)]
pub enum Step<'h> {
    Arg(Tm),
    Dims(&'h [Tm]),
    Field(Name),
    Out,
}

impl<'h> El<'_, 'h> {
    fn bound_by(&self, p: PatId, names: &mut Vec<Var>) {
        self.m.meter.probe();
        match self.tree[p] {
            syntax::Pat::Var(x) => names.push(x),
            syntax::Pat::Blank => {}
            syntax::Pat::Hyp(x, h) => names.extend([x, h]),
            syntax::Pat::Tuple(parts) => self.tree[parts]
                .iter()
                .for_each(|&p| self.bound_by(p, names)),
            syntax::Pat::Record { parts, .. } => self.tree[parts]
                .iter()
                .for_each(|p| self.bound_by(p.1, names)),
            syntax::Pat::Con(_, args) => self.bound_by_all(args, names),
        }
    }

    fn bound_by_all(&self, args: List<ArgPat>, names: &mut Vec<Var>) {
        self.m.meter.probe();
        self.tree[args].iter().for_each(|&arg| match arg {
            ArgPat::Explicit(p) | ArgPat::Named(_, p) => self.bound_by(p, names),
            ArgPat::PassedOver { var, .. } => names.push(var),
        })
    }

    /// The calls that were met since and in which all has been found, or a blank at which the call may descend, or the beginning of that
    /// for which it was refused; each with the columns of the blanks that are not found whole.
    pub fn calls_that_are_told(&mut self, since: usize) -> Vec<Told> {
        let all = self.matches.calls.met.iter().rev();
        let all = Vec::from_iter(all.take_while(|it| it.0 >= since).filter_map(|it| it.2));
        let told = |(e, cx, tm): Met| {
            let (serving, steps) = (self.serving(cx)?.clone(), self.spine(tm).1);
            let call = &serving.block.calls[serving.clause][&e];
            let all = serving.block.functions.iter();
            let mut all = all.flat_map(|f| f.clauses.iter().map(move |c| (f, c)));
            let ((f, clause), args) = (all.nth(serving.clause)?, &call.args);
            let descends = |j| call.of != f.id || rec::names_beneath(f, clause, j).is_some();
            let plain = steps.iter().all(|it| matches!(it, Step::Arg(_)));
            let blanks = (0..args.len()).filter(|&j| matches!(args[j], CallArg::Blank));
            let open = |&j: &usize| match steps.get(j) {
                Some(&Step::Arg(a)) if plain => self.m.first_in_term(a).is_some(),
                _ => true,
            };
            let open = Vec::from_iter(blanks.clone().filter(open));
            let refused = serving
                .block
                .reading
                .borrow()
                .as_ref()
                .and_then(|it| it.first.blank_of_a_call.filter(|it| it.0 == e));
            let begun = match refused.and_then(|it| steps.get(it.1 as usize)) {
                Some(&Step::Arg(a)) if plain => {
                    let a = self.m.zonk(cx.k, a);
                    !matches!(self.m.node(self.spine(a).0), Node::Blank(_))
                }
                _ => false,
            };
            match self.m.first_in_term(tm) {
                None => Some((e, tm, Vec::new())),
                Some(_) => (begun || blanks.filter(|j| !open.contains(j)).any(descends))
                    .then_some((e, tm, open)),
            }
        };
        all.into_iter().filter_map(told).collect()
    }

    /// The same, as it was when each was met.
    pub fn calls_that_were_told(&self, since: usize) -> Vec<Told> {
        let all = self.matches.calls.told.iter().rev();
        Vec::from_iter(all.take_while(|it| it.0 >= since).map(|it| it.1.clone()))
    }

    /// What the blanks at these columns come to is no text of the call.
    pub fn are_not_told(&mut self, call: Tm, columns: &[usize]) {
        (self.matches.calls.not_told).extend(columns.iter().map(|&j| (call, j)));
    }

    pub fn is_told(&self, call: Tm, column: usize) -> bool {
        !self.matches.calls.not_told.contains(&(call, column))
    }

    /// The calls of the block's functions in a clause's body, numbered from `next` on.
    pub fn calls_in(
        &mut self,
        members: &[Member],
        clause: syntax::Clause,
        (next, unread): (&mut u32, &mut Option<Finding>),
    ) -> Vec<(TmId, Call<K>)> {
        let (tree, mut found) = (self.tree, Vec::new());
        let member = |e: TmId| match tree[e] {
            Written::Sibling(d) => members.iter().position(|it| it.decl == d),
            _ => None,
        };
        let (mut head, mut splits) = (None, Vec::new());
        tree.walk(clause.body, |e| {
            if let (
                Written::Elim {
                    subject: Some(x),
                    cases,
                    ..
                },
                true,
            ) = (tree[e], self.wording)
            {
                splits.push((x, cases));
            }
            let called = match tree[e] {
                Written::App(f, _) | Written::Section(f, _) => {
                    member(f).inspect(|_| head = Some(f))
                }
                _ => member(e).filter(|_| head.take() != Some(e)),
            };
            found.extend(called.map(|f| (e, f)));
            self.names_a_member(e)
        });
        let mut names = Vec::new();
        if let (Some(pats), false) = (clause.pats, found.is_empty()) {
            self.bound_by_all(pats, &mut names);
            names.sort_unstable();
        }
        // (for a refusal's words: what the cases of an `elim` on such a name bind)
        let mut local = Vec::new();
        for (x, cases) in splits {
            if matches!(tree[x], Written::Var(x) if names.contains(&x) || local.contains(&x)) {
                tree[cases]
                    .iter()
                    .for_each(|c| self.bound_by(c.pat, &mut local));
            }
        }
        let names = [&names[..], &local];
        let each = |(e, f): (TmId, usize)| {
            let given = self
                .by_column(&members[f], e)
                .0
                .into_iter()
                .zip(&members[f].columns);
            let args = given.map(|it| match it {
                (Some(a), _) => self.call_arg(a, names).unwrap_or_else(|item| {
                    let no = DependsOnUnadmitted::NotAdmitted { item };
                    unread.get_or_insert(no.at(tree.at(a)));
                    CallArg::Other
                }),
                (None, Some(_)) => CallArg::Blank,
                (None, None) => CallArg::Other,
            });
            let args = args.collect();
            let (id, at, of) = (CallId(*next), tree.at(e), FunctionId(f as u32));
            *next += 1;
            (e, Call { id, at, of, args })
        };
        found.into_iter().map(each).collect()
    }

    /// What the call writes at each column, and beyond them.
    pub fn by_column(&self, f: &Member, e: TmId) -> (Vec<Option<TmId>>, Vec<TmId>) {
        let tree = self.tree;
        let written = match tree[e] {
            Written::App(_, args) => {
                let all = tree[args].iter().map(|it| Some(it.kind));
                Vec::from_iter(all.filter(|it| !matches!(it, Some(ArgKind::Levels(_)))))
            }
            Written::Section(_, places) => {
                Vec::from_iter(tree[places].iter().map(|it| it.map(ArgKind::Explicit)))
            }
            _ => Vec::new(),
        };
        let mut rest = &written[..];
        let column = |column: &Option<(antt_tree::Name, bool)>| {
            // (a name that fits no place is refused where the call is read)
            while let (None, Some(Some(ArgKind::Named(..)))) = (column, rest.first()) {
                rest = &rest[1..];
            }
            let given = match (*rest.first()?, *column) {
                (Some(ArgKind::Named(by, a)), Some(it)) if (by.label.name, by.instance) == it => {
                    Some(a)
                }
                (_, Some(_)) => return None,
                (Some(ArgKind::Explicit(a)), None) => Some(a),
                _ => None,
            };
            rest = &rest[1..];
            given
        };
        let columns = Vec::from_iter(f.columns.iter().map(column));
        let beyond = rest.iter().flatten().filter_map(|&it| match it {
            ArgKind::Explicit(a) | ArgKind::Named(_, a) => Some(a),
            ArgKind::Levels(_) => None,
        });
        (columns, beyond.collect())
    }

    /// Err: it is written with a `pattern abbrev` that was not admitted.
    fn call_arg(&mut self, e: TmId, names: [&[Var]; 2]) -> Result<CallArg<K>, Thing> {
        self.m.meter.probe();
        let tree = self.tree;
        let (head, args) = match tree[e] {
            Written::App(head, args) => (head, &tree[args]),
            _ => (e, &[][..]),
        };
        Ok(match tree[head] {
            Written::Blank | Written::Hole { .. } if args.is_empty() => CallArg::Blank,
            Written::Var(x) if names[0].binary_search(&x).is_ok() => {
                CallArg::Variable(pat_var(x), args.len())
            }
            Written::Var(x) if names[1].contains(&x) => CallArg::Local,
            Written::Con(items) => {
                let (items, cons) = self.candidates(&tree[items]);
                let (mut explicit, mut named) = (Vec::new(), Vec::new());
                for arg in args {
                    match arg.kind {
                        ArgKind::Explicit(a) => explicit.push(self.call_arg(a, names)?),
                        ArgKind::Named(by, a) => {
                            named.push((self.fields_named(&items, by), self.call_arg(a, names)?))
                        }
                        ArgKind::Levels(_) => return Ok(CallArg::Other),
                    }
                }
                let (explicit, named) = (explicit.into(), named.into());
                CallArg::Con {
                    cons,
                    explicit,
                    named,
                }
            }
            Written::Global(g, _) | Written::FromOutside(g)
                if self.looks.row(g).pattern
                    && !args.iter().any(|it| matches!(it.kind, ArgKind::Levels(_))) =>
            {
                let explicit = args.iter().filter_map(|it| match it.kind {
                    ArgKind::Explicit(a) => Some(self.call_arg(a, names)),
                    _ => None,
                });
                let explicit = explicit.collect::<Result<Vec<_>, _>>()?;
                // (from outside its blocks their parameters come first)
                let row = self.looks.row(g);
                let shared = self.passed_along(head);
                let given = row.telescope.iter().take(row.block_params() as usize);
                let given = given
                    .skip(shared as usize)
                    .filter(|it| it.is_none())
                    .count();
                match self.spelled_out(g, tree.at(head)) {
                    Ok(it) if given + it.takes == explicit.len() => {
                        spelled(&self.m.meter, &it.shape, &explicit[given..])
                    }
                    Err(no) if matches!(no.matter, Matter::DependsOnUnadmitted(_)) => {
                        return Err(Thing::Item(g));
                    }
                    found => {
                        found.inspect_err(|no| self.passes_over(no)).ok();
                        CallArg::Other
                    }
                }
            }
            Written::Tuple(parts) if args.is_empty() => {
                let parts = tree[parts].iter().map(|&a| self.call_arg(a, names));
                CallArg::Tuple(parts.collect::<Result<_, _>>()?, Labels::places())
            }
            Written::RecordLit(fields) if args.is_empty() => {
                let labels = tree[fields].iter().map(|(f, _)| {
                    let name = self.name(f.name);
                    (label(self, name), f.at)
                });
                let labels = labels.collect();
                let parts = tree[fields].iter().map(|&(_, a)| self.call_arg(a, names));
                CallArg::Tuple(parts.collect::<Result<_, _>>()?, labels)
            }
            _ => CallArg::Other,
        })
    }

    /// How many parameters of its blocks the name has here.
    fn passed_along(&mut self, head: TmId) -> u32 {
        let Written::Global(g, passes) = self.tree[head] else {
            return 0;
        };
        let shared = self.looks.row(g).shared_with(&self.looks.around().blocks);
        (self.terms_given(g, passes)).unwrap_or(shared.map_or(0, |it| it.1))
    }

    /// A pattern in the text may be of a type with a path constructor.
    fn has_faces_to_meet(&mut self) -> bool {
        let tree = self.tree;
        (0..tree.pats()).any(|p| match tree[PatId::new(p)] {
            Pat::Con(PatHead::Con(all), _) => (self.candidates(&tree[all]).1.into_iter())
                .any(|c| self.m.con_of(c).1.cons.iter().any(|it| it.dims > 0)),
            it => matches!(it, Pat::Con(PatHead::Def(_), _)),
        })
    }

    /// A hole stands where the pattern binds a variable, and no argument passes a variable of its column's pattern but in that pattern
    /// written again.
    fn waits_for_a_hole(
        &self,
        members: &[Member],
        f: &Function<K>,
        clause: &Clause<K>,
        (e, call): &(TmId, Call<K>),
    ) -> bool {
        let (tree, own) = (self.tree, call.of == f.id);
        let beneath = |j| rec::names_beneath(f, clause, j).unwrap_or_default();
        let all = Vec::from_iter(
            (0..members[f.id.0 as usize].columns.len())
                .filter(|_| !own)
                .flat_map(beneath),
        );
        let (mut hole, given) = (false, self.by_column(&members[call.of.0 as usize], *e).0);
        for (j, (arg, text)) in call.args.iter().zip(given).enumerate() {
            let bound = if own { beneath(j) } else { all.clone() };
            let shown = |head| match tree[head] {
                Written::Global(g, _) => self.looks.row(g).pattern,
                head => matches!(head, Written::Con(_)),
            };
            for text in text.into_iter().filter(|_| !bound.is_empty()) {
                tree.walk(text, |t| match tree[t] {
                    Written::App(head, _) => shown(head),
                    it => {
                        hole |= matches!(it, Written::Hole { .. });
                        matches!(it, Written::Tuple(_) | Written::RecordLit(_))
                    }
                });
            }
            let mut work =
                Vec::from_iter((!own || !rec::is_written_again(f, clause, j, arg)).then_some(arg));
            while let Some(arg) = work.pop() {
                match arg {
                    CallArg::Variable(x, _) if bound.contains(x) => return false,
                    CallArg::Con {
                        explicit, named, ..
                    } => work.extend(explicit.iter().chain(named.iter().map(|it| &it.1))),
                    CallArg::Tuple(parts, _) | CallArg::Again(parts) => work.extend(parts),
                    _ => {}
                }
            }
        }
        hole
    }

    /// A call writes no levels, or the function's own in their order.
    pub fn at_its_own_levels(&self, cx: Cx, f: DeclId, e: TmId) -> Res {
        let tree = self.tree;
        let Written::App(head, args) = tree[e] else {
            return Ok(());
        };
        let shared: u32 = tree[tree.blocks].iter().map(|b| b.levels).sum();
        let own = shared..tree[f].levels.len() as u32;
        if let Some(arg) = tree[args].first()
            && let ArgKind::Levels(ls) = arg.kind
        {
            if self.ambient(cx).in_where {
                let after = Unleveled::WhereBoundFunction;
                return Err(TypeMismatch::TakesNoLevelArguments { after }.at(tree.at(head)));
            }
            let param = |&l| match tree[l] {
                syntax::Level::Param(p) => Some(p),
                _ => None,
            };
            if !tree[ls].iter().map(param).eq(own.clone().map(Some)) {
                let function = Thing::Decl(f);
                return Err(NotStructural::RecursiveCallAtOtherLevels { function }.at(arg.upto));
            }
        }
        Ok(())
    }

    /// The functions' terms. A refusal gives way to a `pattern abbrev` that was not admitted, and that a call passes.
    pub fn with_their_calls(
        &mut self,
        members: &[(DeclId, Val)],
        text: &Text,
        all: Vec<Function<K>>,
        block: bool,
    ) -> Res<Vec<Tm>> {
        let mut unread = None;
        let found = self.as_their_calls_allow(members, text, (all, block), &mut unread);
        found.map_err(|no| match unread {
            Some(it) if no.kind() != Of::Internal && !at_a_limit(&no) && !no.is_declined() => it,
            _ => no,
        })
    }

    /// The functions' terms. Where the recursion is refused, a body is read for the calls' blanks (matches 11.2a), and once more with
    /// what they were read as, or so that a call may keep a place (matches 11.3). What the text alone refuses is asked of the tree
    /// without bodies.
    fn as_their_calls_allow(
        &mut self,
        members: &[(DeclId, Val)],
        text: &Text,
        (all, block): (Vec<Function<K>>, bool),
        unread: &mut Option<Finding>,
    ) -> Res<Vec<Tm>> {
        let (tree, mut cx, mut these) = (self.tree, text.outer, Vec::new());
        for (&(decl, ty), f) in members.iter().zip(&all) {
            self.narrow_what_waits(ty);
            let (level, name) = (
                cx.depth(),
                self.m.name(bare(tree.name(tree[decl].name.name))),
            );
            cx = self.bind(cx, Called::Hint(name), ty).0;
            cx = self.mark_cx(cx, antt_tree::finding::Mark::Function { level, decl });
            let columns = self.columns(decl, f);
            these.push(Member {
                decl,
                level,
                columns,
            });
        }
        let (mut calls, mut next) = (Vec::new(), 0);
        for member in &these {
            let DeclKind::Function { clauses, .. } = tree[member.decl].kind else {
                unreachable!("a function")
            };
            for &written in &tree[clauses] {
                calls.push(self.calls_in(&these, written, (&mut next, unread)));
            }
        }
        // (a member that matches on no argument may do so once its hole is split; until then each member has its own tree)
        let matches = |f: &Function<K>, c: &Clause<K>| {
            let mut columns = 0..these[f.id.0 as usize].columns.len();
            columns.any(|j| rec::names_beneath(f, c, j).is_some())
        };
        let may_yet_match = |f: &Function<K>| {
            let mut its = f.clauses.iter().map(|c| c.id.0 as usize);
            its.clone().any(|k| self.has_a_hole(text.clauses[k].body))
                && its.all(|k| calls[k].iter().all(|it| self.has_a_hole(it.0)))
        };
        let unsplit = |f: &&Function<K>| !f.clauses.iter().any(|c| matches(f, c));
        let mut unsplit = all.iter().filter(unsplit).peekable();
        let apart = block && self.sketch && unsplit.peek().is_some() && unsplit.all(may_yet_match);
        let apart = apart && !self.has_faces_to_meet();
        self.decls.apart |= apart;
        let (block, mut uncounted) = (block && !apart, Vec::new());
        for f in all.iter().filter(|_| self.sketch) {
            for clause in &f.clauses {
                let waits = |it: &&(TmId, Call<K>)| {
                    apart && it.1.of != f.id || self.waits_for_a_hole(&these, f, clause, it)
                };
                uncounted.extend(
                    calls[clause.id.0 as usize]
                        .iter()
                        .filter(waits)
                        .map(|it| it.1.id),
                );
            }
        }
        let uncounted = Rc::<[_]>::from(uncounted);
        let (members, levels) = (
            Rc::<[Member]>::from(these),
            cx.depth() - members.len() as u32,
        );
        let levels: Rc<[_]> = members.iter().map(|it| it.decl).zip(levels..).collect();
        let run = |el: &mut Self, all, calls: &[Vec<(TmId, Call<K>)>], how: How, reading| {
            let whole = Rc::new(Block {
                members: members.clone(),
                levels: levels.clone(),
                calls: calls
                    .iter()
                    .map(|it| it.iter().cloned().collect())
                    .collect(),
                uncounted: uncounted.clone(),
                functions: all,
                how,
                asked_to_keep: Cell::new(false),
                over: Cell::new(false),
                reading: RefCell::new(reading),
            });
            let root = Serving {
                text: Text::aside(text.at, text.outer),
                block: whole.clone(),
                clause: usize::MAX,
                case: Vec::new(),
                nodes: None,
                leaf: cx,
                recursion: Vec::new(),
                base: cx.depth(),
                own: Vec::new(),
                ended: Cell::new(false),
            };
            let root = el.serving_by(cx, root);
            let found = el.compiled(root, text, &whole.functions, block, how.dry);
            el.matches.calls.ended_in(&whole);
            (found, whole)
        };
        if next == 0 {
            return Ok(run(self, all, &calls, How::default(), None).0?);
        }
        // Its terms, or a refusal that is told. Err: its recursion is refused.
        let in_a_body = Cell::new(false);
        let tried = |el: &mut Self,
                     calls: &[Vec<(TmId, Call<K>)>],
                     how: How,
                     reading: Option<Reading>| {
            let clause = |c: &Clause<K>| {
                let these = calls[c.id.0 as usize].iter().map(|it| &it.1);
                let counted = |it: &&Call<K>| reading.is_none() && !uncounted.contains(&it.id);
                Clause {
                    calls: these.filter(counted).cloned().collect(),
                    ..c.clone()
                }
            };
            let function = |f: &Function<K>| Function {
                binders: f.binders.clone(),
                clauses: f.clauses.iter().map(clause).collect(),
                ..*f
            };
            let (functions, trial) = (
                all.iter().map(function).collect(),
                el.begin_trial_in_place(),
            );
            let (noted, made) = (el.told.hovers.len(), el.tasks.calls_made());
            let goals = el.told.keep_dropped(usize::MAX);
            let (found, ran) = run(el, functions, calls, how, reading);
            ran.over.set(true);
            let own = |no: &Finding| {
                no.blank_of_a_call
                    .is_some_and(|it| calls.iter().flatten().any(|c| c.0 == it.0))
            };
            let refused = match (found, ran.reading.take()) {
                // (a call that was served need not agree with one that stands as it is written)
                (Err(Short::Refused(_, no)), Some(it)) if it.turned && !blames_no_text(&no) => {
                    Refused::Turned(it.first)
                }
                (Err(Short::Refused(why, no)), Some(it))
                    if matches!(*why, Why::RefusedOutside) && !it.in_a_copy
                        || blames_no_text(&no) =>
                {
                    return Ok(el.keep_with(trial, Err(no)));
                }
                (Err(Short::Refused(_, no)), None) if how.turns && own(&no) => Refused::Turned(no),
                (found, Some(it)) => {
                    if let Err(Short::Refused(_, no)) = &found {
                        el.passes_over(no);
                    }
                    Refused::Read(it, found.is_err())
                }
                (Err(Short::Refused(why, no)), _)
                    if !how.told && (no_node_serves(&why) || own(&no)) =>
                {
                    Refused::As(no, ran.asked_to_keep.get())
                }
                (found, _) if !how.dry => {
                    let told = |no: Finding| match &unread {
                        Some(it) if no.kind() == antt_tree::finding::Kind::NotStructural => {
                            it.clone()
                        }
                        _ => no,
                    };
                    // (else it is the recursion of a `where` function that is refused)
                    let at_a_call = |at: antt_tree::Place| {
                        let holds = |it: antt_tree::Place| it.start <= at.start && at.end <= it.end;
                        calls.iter().flatten().any(|it| holds(it.1.at))
                    };
                    in_a_body.set(matches!(&found, Err(Short::Refused(why, no))
                        if matches!(**why, Why::RefusedOutside)
                            && (no.kind() != Of::NotStructural || !at_a_call(no.at))));
                    let found = found.map_err(Finding::from).map_err(told);
                    return Ok(el.keep_with(trial, found));
                }
                _ => {
                    el.drop_trial(trial).does_not_count(Because::AskedAgain);
                    return Ok(Ok(Vec::new()));
                }
            };
            el.keep_hovers_aside(noted);
            el.tasks.are_no_cases(made);
            el.drop_trial(trial).does_not_count(Because::AskedAgain);
            el.told.keep_dropped(goals);
            Err(refused)
        };
        // What an earlier run of the function around has read for this visit serves again.
        let (decl, known) = (members[0].decl, &self.matches.calls.found);
        let visit = known
            .iter()
            .any(|it| it.0 == decl)
            .then(|| self.visit(text.outer));
        let mut known = self.matches.calls.found.iter();
        let known = known.find(|it| it.0 == decl && Some(&it.1) == visit.as_ref());
        if let Some((texts, keeps)) = known.map(|it| (it.2.clone(), it.3))
            && let Ok(found) = tried(
                self,
                &texts,
                How {
                    keeps,
                    ..How::default()
                },
                None,
            )
        {
            return found;
        }
        let blank = |it: &(TmId, Call<K>)| it.1.args.iter().any(|a| matches!(a, CallArg::Blank));
        let (dry, turns) = (
            How {
                dry: true,
                ..How::default()
            },
            calls.iter().flatten().any(blank),
        );
        // A blank can descend, or a call keep a place, only where a pattern shows a constructor.
        let shows = |(f, clause): (&Function<K>, &Clause<K>)| {
            let fits = |(j, arg): (usize, &CallArg<K>)| {
                !matches!(arg, CallArg::Variable(..) | CallArg::Other)
                    && rec::names_beneath(f, clause, j).is_some()
            };
            let fits =
                |it: &(TmId, Call<K>)| it.1.of != f.id || it.1.args.iter().enumerate().any(fits);
            calls[clause.id.0 as usize].iter().any(fits)
        };
        let mut clauses = all
            .iter()
            .flat_map(|f| f.clauses.iter().map(move |c| (f, c)));
        let asks = turns && clauses.any(shows);
        let mut refused = match asks.then(|| tried(self, &calls, dry, None)) {
            Some(Err(refused)) => Err(refused),
            _ => tried(
                self,
                &calls,
                How {
                    turns,
                    ..How::default()
                },
                None,
            ),
        };
        if let (Err(Refused::As(no, _) | Refused::Turned(no)), true) = (&refused, turns) {
            // (else the refusal is certain, and the reading finds its words)
            if asks || self.wording || matches!(refused, Err(Refused::Turned(_))) {
                refused = tried(
                    self,
                    &calls,
                    How::default(),
                    Some(Reading::after(no.clone())),
                );
            }
        }
        let written = (self.wording && self.sketch).then(|| calls.clone());
        let stands = |el: &mut Self, first| {
            let told = How {
                told: true,
                ..How::default()
            };
            match written.as_ref().map(|calls| tried(el, calls, told, None)) {
                Some(Ok(Err(no))) => Err(no),
                _ => Err(first),
            }
        };
        let (first, keeps, cut_short) = match refused {
            Ok(found) => return found,
            Err(Refused::As(no, true)) => (no, true, false),
            Err(Refused::As(no, _) | Refused::Turned(no)) => return stands(self, no),
            Err(Refused::Read(reading, cut_short)) => {
                let (first, unread) = reading.put_into(&mut calls);
                if unread || cut_short && !self.wording {
                    return stands(self, first);
                }
                match tried(self, &calls, dry, None) {
                    Err(Refused::As(_, true)) if !cut_short => (first, true, false),
                    Err(_) => return stands(self, first),
                    Ok(_) => (first, false, cut_short),
                }
            }
        };
        match tried(
            self,
            &calls,
            How {
                keeps,
                ..How::default()
            },
            None,
        ) {
            Ok(Err(no)) if !keeps || in_a_body.get() => Err(no),
            Ok(Err(no)) if blames_no_text(&no) || blames_a_bare_name(&no) => Err(no),
            Ok(Ok(terms)) if !cut_short => {
                if self.serving(text.outer).is_some() {
                    let visit = self.visit(text.outer);
                    self.matches.calls.found.push((decl, visit, calls, keeps));
                }
                Ok(terms)
            }
            _ => stands(self, first),
        }
    }

    /// The cases and faces under which a function of a `where` block is read.
    fn visit(&self, mut cx: Cx) -> Vec<u32> {
        let (m, k) = (&*self.m, cx.k);
        let cube = (0..k.depth)
            .filter(|&l| matches!(m.entry_at(k, l), Entry::Dim | Entry::Cof | Entry::Fixed));
        let cube = Vec::from_iter(cube.map(|l| m.at_level(k.env, l)));
        let nth = |x: &Val| {
            cube.iter()
                .position(|y| x == y)
                .expect("a variable of the cube") as u32
        };
        let mut all = Vec::from_iter(cube.iter().map(|x| {
            if x.flags() == 0 {
                !(x.0 as u32)
            } else {
                nth(x)
            }
        }));
        while let Some(it) = self.serving(cx) {
            all.extend([it.block.members[0].decl.ix() as u32, it.clause as u32]);
            all.extend(&it.case);
            cx = it.text.outer;
        }
        all
    }

    fn serving_by(&mut self, cx: Cx, it: Serving) -> Cx {
        self.matches.calls.serving.push(Rc::new(it));
        let serving = self.matches.calls.serving.len() as u32;
        self.with_ambient(cx, |it| it.serving = serving)
    }

    /// The text stands in the run that reads the blanks of calls (matches 11.2a).
    pub fn reads_blanks(&self, cx: Cx) -> bool {
        self.serving(cx)
            .is_some_and(|it| it.block.reading.borrow().is_some())
    }

    /// A run around the text has turned to that reading, so that the text is read again if it is refused.
    pub fn has_turned(&self, mut cx: Cx) -> bool {
        while let Some(it) = self.serving(cx) {
            if (it.block.reading.borrow().as_ref()).is_some_and(|it| it.turned) {
                return true;
            }
            cx = it.text.outer;
        }
        false
    }

    /// The refusal of the first call among these that waits.
    pub fn a_call_waits(&mut self, open: &[On]) -> Option<Finding> {
        let all = &self.matches.calls.waiting;
        let waits = |it: &&Waiting| !it.served && open.contains(&On::Blank(it.stand_in));
        let &Waiting {
            stand_in,
            cx,
            e,
            on,
            ..
        } = all.iter().find(waits)?;
        let serving = self.serving(cx).expect("a call in a clause").clone();
        let why = Why::WaitsOn {
            meta: on,
            asked: Asked::new(Rule::Call, Premise::Conversion),
            values: Vec::new(),
            under: None,
        };
        let label = serving.nodes.as_ref().expect("a node").label.clone();
        let failed = antt_matches::why::Failed::new(why, label, self.tree.at(e), cx);
        let mut j = Judge::new(self, cx, &serving.text);
        j.told.serving = Some(serving.block.calls[serving.clause][&e].of.0);
        let no = Finding::from(j.short(failed));
        Some(no.about(crate::told::meta(On::Blank(stand_in))))
    }

    /// The term with a variable for each open blank, and the context that has them.
    pub fn over_its_blanks(&mut self, mut cx: Cx, tm: Tm) -> (Cx, Tm) {
        let (outer, tm, mut open) = (cx, self.m.zonk(cx.k, tm), Vec::new());
        self.m.rewrite(tm, &mut |m, t, under| match m.node(t) {
            Node::Blank(id) => Some((t, open.extend((under == 0).then_some((id, t)))).0),
            _ => (!m.terms.hole(t)).then_some(t),
        });
        open.sort_unstable();
        open.dedup_by_key(|it| it.0);
        let as_variables = |el: &mut Self, t, bound: &[(BlankId, Tm)], to: Cx| {
            let (by, t) = (bound.len() as u32, el.weaken(t, outer, to));
            el.m.rewrite(t, &mut |m, t, under| match m.node(t) {
                Node::Blank(id) if let Some(k) = bound.iter().position(|it| it.0 == id) => {
                    Some(m.out().var(by - 1 - k as u32 + under))
                }
                _ => (!m.terms.hole(t)).then_some(t),
            })
        };
        for (k, &(_, t)) in open.iter().enumerate() {
            let blank = self.eval(outer, t);
            let ty = self.m.type_of(blank);
            let ty = self.quote(outer, ty);
            let ty = as_variables(self, ty, &open[..k], cx);
            let ty = self.eval(cx, ty);
            cx = self.bind(cx, Called::Hint(Name(0)), ty).0;
        }
        (cx, as_variables(self, tm, &open, cx))
    }

    /// Of the stand-in of a call in a tactic's list: its refusal, if at variables for its open blanks the call differs from what the
    /// recursion keeps (matches 11.2a).
    pub fn why_a_call_waits(&mut self, stand_in: BlankId) -> Option<Finding> {
        let all = &self.matches.calls.waiting;
        let &Waiting { cx, e, tm, .. } = all.iter().find(|it| it.stand_in == stand_in)?;
        let (cx, tm) = self.over_its_blanks(cx, tm);
        let no = match self.try_to_serve(cx, e, tm, None) {
            Err(Short::Refused(why, no)) if matches!(*why, Why::CallDiffers { .. }) => no,
            _ => return None,
        };
        let code = "match-call-leaves-to-a-tactic-an-argument-that-the-recursion-keeps";
        let Matter::OfAMatch { kind, whole, .. } = no.matter.clone() else {
            unreachable!("the compiler's")
        };
        let found = Finding::new(self.tree.at(e), Matter::OfAMatch { kind, code, whole });
        Some(found.for_a_blank(no.blank_of_a_call))
    }

    /// The binders up to the last explicit one that has a pattern, or that a clause names (matches 3.8).
    fn columns(&self, d: DeclId, f: &Function<K>) -> Vec<Option<(antt_tree::Name, bool)>> {
        let DeclKind::Function { ty, .. } = self.tree[d].kind else {
            unreachable!("a function")
        };
        let named = f
            .clauses
            .iter()
            .flat_map(|c| &c.named)
            .filter_map(|it| it.positions[0]);
        let (until, binders) = (named.max().map_or(0, |k| k + 1), self.written_binders(ty));
        let (mut all, mut taken) = (Vec::new(), 0);
        for k in 0.. {
            match binders.get(k) {
                _ if taken >= f.explicit && k >= until => break,
                Some((BinderKind::Cof, _)) => {}
                Some(&(kind @ (BinderKind::Implicit | BinderKind::Instance), Some(x))) => {
                    all.push(Some((self.tree[x].name, kind == BinderKind::Instance)))
                }
                _ => {
                    all.push(None);
                    taken += 1;
                }
            }
        }
        all
    }

    /// The functions that are being compiled around this place, each with the level of its variable.
    pub fn functions_around(&self, cx: Cx) -> Rc<[(DeclId, u32)]> {
        self.serving(cx)
            .map_or(Rc::new([]), |it| it.block.levels.clone())
    }

    pub fn has_calls(&self, cx: Cx) -> bool {
        self.serving(cx).is_some_and(|it| {
            it.block
                .calls
                .get(it.clause)
                .is_some_and(|it| !it.is_empty())
        })
    }

    pub fn serving(&self, cx: Cx) -> Option<&Rc<Serving>> {
        let at = self.ambient(cx).serving.checked_sub(1)?;
        Some(&self.matches.calls.serving[at as usize])
    }

    /// The level of the variable that stands for the function, if it is being compiled around this place.
    pub fn being_compiled(&self, cx: Cx, d: DeclId) -> Option<u32> {
        let members = &self.serving(cx)?.block.members;
        members.iter().find(|it| it.decl == d).map(|it| it.level)
    }

    /// The variable of this level stands for such a function.
    pub fn is_to_be_served(&self, cx: Cx, level: u32) -> bool {
        let has = |it: &Rc<Serving>| it.block.members.iter().any(|it| it.level == level);
        self.serving(cx).is_some_and(has)
    }

    /// The head of a term, and what stands on it, the innermost first.
    pub fn spine(&self, mut t: Tm) -> (Tm, Vec<Step<'h>>) {
        let mut steps = Vec::new();
        loop {
            t = match self.m.node(t) {
                Node::App(f, args) => {
                    steps.extend(args.iter().rev().map(|&a| Step::Arg(a)));
                    f
                }
                Node::ExtApp(e, dims) => {
                    steps.push(Step::Dims(dims));
                    e
                }
                Node::Proj(r, label) => {
                    steps.push(Step::Field(label));
                    r
                }
                Node::OutS(x) => {
                    steps.push(Step::Out);
                    x
                }
                _ => break,
            };
        }
        steps.reverse();
        (t, steps)
    }

    pub fn stepped(&mut self, t: Tm, steps: &[Step]) -> Tm {
        steps.iter().fold(t, |t, &step| match step {
            Step::Arg(a) => self.m.out().app(t, &[a]),
            Step::Dims(dims) => self.mk(Node::ExtApp(t, dims)),
            Step::Field(label) => self.mk(Node::Proj(t, label)),
            Step::Out => self.mk(Node::OutS(t)),
        })
    }

    /// What the faces and symbols that were assumed between `outer` and `cx` put.
    pub fn faces_since(&mut self, outer: Cx, cx: Cx) -> Subst {
        let (m, depth) = (&mut *self.m, outer.depth());
        let held = m.holding(cx.k.held());
        if m.cut(cx.k.env.list, depth) == outer.k.env.list {
            return held;
        }
        let fixed = m.cube_levels(cx.k);
        let fixed = fixed.filter(|&l| l < depth && m.entry_at(cx.k, l) == Entry::Fixed);
        let mut map = Vec::from_iter(fixed.map(|l| (l, m.at_level(cx.k.env, l))));
        m.substitution(&mut map, cx.k.held())
    }

    /// The call as it is written, for which this stands.
    pub fn call_behind(&self, stand_in: BlankId) -> Option<Tm> {
        let mut all = self.matches.calls.waiting.iter();
        all.find(|it| it.stand_in == stand_in).map(|it| it.tm)
    }

    /// A call that still waits in text that goes into no term is taken as it is written.
    pub fn take_as_written(&mut self, stand_in: BlankId) {
        let mut all = self.matches.calls.waiting.iter();
        if let Some(&Waiting { cx, e, tm, .. }) = all.find(|it| it.stand_in == stand_in) {
            self.drop_filling(stand_in);
            let val = self.later(cx, tm);
            self.fill(stand_in, Out { tm, val });
            self.mark_read(e);
        }
    }

    /// What stands, or stood, for a call that waits.
    pub fn calls_that_wait(&self) -> impl Iterator<Item = BlankId> {
        self.matches.calls.waiting.iter().map(|it| it.stand_in)
    }

    /// The calls for which these stand will not be served. They are owed as they are written, if they are given more than variables.
    pub fn owe_calls(&mut self, gone: &[On]) {
        for k in 0..self.matches.calls.waiting.len() {
            let Waiting {
                stand_in,
                cx,
                e,
                tm,
                ty,
                ..
            } = self.matches.calls.waiting[k];
            let mut more = false;
            (self.tree).kids(e, |it| {
                use Written::{Blank, Sibling, Var};
                more |= !matches!(self.tree[it], Var(_) | Blank | Sibling(_))
            });
            if more && gone.contains(&On::Blank(stand_in)) {
                let ty = self.quote(cx, ty);
                self.owe_term(cx, [tm, ty], self.tree.at(e), false);
            }
        }
    }

    fn serve_later(&mut self, cx: Cx, e: TmId, tm: Tm, ty: Val, checked: bool, on: On) -> Res<Out> {
        let go = move |el: &mut El, _| el.serve_now(cx, e, tm, ty, checked);
        let mut open = Vec::new();
        if !self.matches.hidden.is_empty() {
            self.open_in_value(ty, &mut open);
        }
        let out = self.wait(
            cx,
            ty,
            self.tree.at(e),
            Until::Solved(on),
            Speaks::Never,
            go,
        )?;
        if let Node::Blank(stand_in) = self.m.node(out.tm) {
            (self.matches.calls.waiting).push(Waiting {
                stand_in,
                cx,
                e,
                tm,
                ty,
                on,
                untold: open.contains(&on),
                served: false,
            });
        }
        Ok(out)
    }

    /// `tm : ty` is the call `e`, with the function's variable at its head. `checked`: its type is known from outside.
    pub fn serve(&mut self, cx: Cx, e: TmId, tm: Tm, ty: Val, checked: bool) -> Res<Out> {
        let since = self.matches.calls.mark();
        let served = self.serve_now(cx, e, tm, ty, checked);
        if self.tree.calls() > 0 {
            let told = self.calls_that_are_told(since).into_iter();
            self.matches.calls.told.extend(told.map(|it| (since, it)));
        }
        served
    }

    fn serve_now(&mut self, cx: Cx, e: TmId, tm: Tm, ty: Val, checked: bool) -> Res<Out> {
        self.m.meter.probe();
        let serving = self.serving(cx).expect("a call in a clause").clone();
        let Some(call) = serving.block.calls[serving.clause].get(&e) else {
            return Err(Finding::internal(
                self.tree.at(e),
                "this recursive call was not found before its clause was read",
            ));
        };
        self.not_at_a_subject(cx, e, serving.base)?;
        // (a step beyond the columns may wait for its type)
        if let Node::Blank(id) = self.m.node(self.spine(tm).0) {
            return match self.is_open(id) {
                true => self.serve_later(cx, e, tm, ty, checked, On::Blank(id)),
                false => {
                    let tm = self.m.zonk(cx.k, tm);
                    self.serve_now(cx, e, tm, ty, checked)
                }
            };
        }
        let name = match self.tree[e] {
            Written::App(name, _) | Written::Section(name, _) => name,
            _ => e,
        };
        let named =
            |it: &&(DeclId, u32)| matches!(self.tree[name], Written::Sibling(d) if d == it.0);
        let head = serving
            .block
            .levels
            .iter()
            .find(named)
            .map(|it| cx.index(it.1));
        assert!(
            head == self.m.terms.var(self.spine(tm).0),
            "a call of the function that is written"
        );
        if serving.block.uncounted.contains(&call.id) {
            let its = &serving.block.functions[call.of.0 as usize].clauses;
            let own = its.iter().any(|c| c.id.0 as usize == serving.clause);
            let waits = own || !self.decls.apart;
            return match self.m.first_in_term(tm).filter(|_| waits) {
                Some(open) => self.serve_later(
                    cx,
                    e,
                    tm,
                    ty,
                    checked,
                    open.map_or_else(On::Level, On::Blank),
                ),
                None => Ok(Out::term(tm)),
            };
        }
        if call.args.iter().any(|it| matches!(it, CallArg::Blank)) {
            self.matches.calls.meets(&serving.block, Some((e, cx, tm)));
        }
        if self.reads_blanks(cx) {
            return Ok(Out::term(tm));
        };
        let found = match self.try_to_serve(cx, e, tm, (!checked).then_some(ty)) {
            Err(Short::Refused(_, no))
                if serving.block.how.turns
                    && !serving.block.over.get()
                    && no.blank_of_a_call.is_some() =>
            {
                let mut reading = Reading::after(no);
                (reading.in_a_copy, reading.turned) = (!serving.case.is_empty(), true);
                serving.block.reading.replace(Some(reading));
                self.matches.calls.meets(&serving.block, None);
                return Ok(Out::term(tm));
            }
            found => found?,
        };
        match found {
            Ok(served) => {
                // (what serves the call lacks the arguments that are only compared)
                let taken = serving
                    .nodes
                    .as_ref()
                    .and_then(|it| rec::takes(it, call.id));
                let whole = |j| {
                    taken
                        .iter()
                        .flatten()
                        .any(|it| it.column == j && it.path.is_empty())
                };
                let texts = self
                    .by_column(&serving.block.members[call.of.0 as usize], e)
                    .0;
                let left = || (call.args.iter().enumerate()).filter(|it| !whole(it.0));
                let text = |j: usize| texts.get(j).copied().flatten();
                let mut gives =
                    |how| left().any(|it| text(it.0).is_some_and(|t| self.gives_more(t, how)));
                let (more, written) = (gives(false), gives(true));
                if let Some(on) = more.then(|| self.dropped(cx, served, tm)).flatten() {
                    let out = self.serve_later(cx, e, tm, ty, checked, on)?;
                    let last = self.matches.calls.waiting.last_mut();
                    last.into_iter().for_each(|it| it.served |= it.tm == tm);
                    return Ok(out);
                }
                if written || left().any(|it| holds_a_term(it.1)) {
                    let ty = self.quote(cx, ty);
                    self.owe_term(cx, [tm, ty], call.at, false);
                }
                self.a_call_is_served(cx, served, ty);
                self.note_a_served_call(cx, e, served);
                self.note_served(cx, served, tm);
                Ok(Out::term(self.as_its_leaf_takes_it(cx, served)))
            }
            Err(on) => self.serve_later(cx, e, tm, ty, checked, on),
        }
    }

    /// A term that comes after its clause's body has gone into the compiled term has its calls as they are served.
    pub fn as_its_leaf_takes_it(&mut self, cx: Cx, tm: Tm) -> Tm {
        let late = |it: &&Rc<Serving>| it.ended.get() && it.nodes.is_some();
        let Some(it) = self.serving(cx).filter(late) else {
            return tm;
        };
        if self.ambient(cx).second {
            return tm;
        }
        let levels = it.block.levels.iter().map(|it| it.1);
        let levels = Vec::from_iter(levels.filter(|&l| l < cx.depth()));
        let whole = self.computed_ahead(cx, tm);
        let whole = self.m.zonk(cx.k, whole);
        let served = self.one_side(whole, cx.depth(), &levels, false);
        if served == whole { tm } else { served }
    }

    /// The argument names a `pattern abbrev` that takes something for which its pattern has no place. `written`: only if the argument may write that.
    fn gives_more(&mut self, arg: TmId, written: bool) -> bool {
        let (tree, mut found) = (self.tree, false);
        let named = |it: &syntax::Arg| matches!(it.kind, ArgKind::Named(..));
        tree.walk(arg, |t| {
            let (head, args) = match tree[t] {
                Written::App(head, args) => (head, &tree[args]),
                _ => (t, &[][..]),
            };
            match tree[head] {
                Written::Global(g, _) | Written::FromOutside(g) => {
                    let (row, passed) = (self.looks.row(g), self.passed_along(head));
                    let mut places = row.telescope.iter().skip(passed as usize);
                    let hidden =
                        places.any(Option::is_some) && (!written || args.iter().any(named));
                    let levels = !written && !row.level_names.is_empty();
                    found |= row.pattern && (hidden || levels || row.block_params() > passed);
                    row.pattern && !found
                }
                it => matches!(
                    it,
                    Written::Con(_) | Written::Tuple(_) | Written::RecordLit(_)
                ),
            }
        });
        found
    }

    /// What is open in the call as it is written, and not in what serves it.
    fn dropped(&mut self, cx: Cx, served: Tm, written: Tm) -> Option<On> {
        let levels = Vec::from_iter(self.functions_around(cx).iter().map(|it| it.1));
        let served = self.one_side(served, cx.depth(), &levels, false);
        let (mut open, mut kept) = (Vec::new(), Vec::new());
        self.all_open(served, &mut kept);
        self.all_open(written, &mut open);
        (open.into_iter()).find(|&it| !self.hangs_on_a_hole(it) && !kept.contains(&it))
    }

    /// The term that serves the call, or what that waits for.
    pub fn try_to_serve(
        &mut self,
        cx: Cx,
        e: TmId,
        tm: Tm,
        stated: Option<Val>,
    ) -> Result<Result<Tm, On>, Short> {
        let serving = self.serving(cx).expect("a call in a clause").clone();
        let (call, nodes) = (
            &serving.block.calls[serving.clause][&e],
            serving.nodes.as_ref().expect("a node"),
        );
        let face = self.faces_since(serving.leaf, cx);
        let mut j = Judge::new(self, cx, &serving.text);
        (j.face, j.base, j.own) = (face, serving.base, serving.own.clone());
        j.faces.of_a_call = true;
        j.told.serving = Some(call.of.0);
        let served = j.served(nodes, call, (e, tm), stated);
        let found = match (served, j.drive.waited) {
            (Ok(Ok(served)), _) => Ok(Ok(served)),
            (_, Some(on)) => Ok(Err(on)),
            (Ok(Err(failed)), _) => Err(j.short(failed)),
            (Err(stop), None) => {
                let asking = Asking::of(Asked::new(Rule::Call, Premise::Conversion), Vec::new());
                let failed = finish(&mut j, stop, asking, nodes.label.clone(), call.at);
                Err(j.short(failed))
            }
        };
        found.map_err(|short| match short {
            Short::Refused(why, no) => {
                let column = match &*why {
                    Why::CallDiffers { place, .. } | Why::CallHasNoHead { path: place, .. } => {
                        Some(place.column)
                    }
                    _ => None,
                };
                let blank = column.filter(|&j| matches!(call.args[j], CallArg::Blank));
                let no = no.for_a_blank(blank.map(|j| (e, j as u32)));
                Short::Refused(why, no.in_text(Some(e)))
            }
            waits => waits,
        })
    }

    /// The levels of the hypotheses and functions that the calls of the clause around may name.
    pub fn recursion_around(&self, cx: Cx) -> &[u32] {
        self.serving(cx).map_or(&[], |it| &it.recursion)
    }
}

pub struct Arguments<'h> {
    pub args: Vec<Typed<V>>,
    /// what stands on the call beyond its columns
    pub rest: Vec<Step<'h>>,
    /// its type at the columns
    pub ty: Val,
    /// for the columns that it leaves out; `true`: a dimension of a cube
    pub binders: Vec<(X, bool)>,
    /// the call at those
    expanded: T,
}

impl<'h> Judge<'_, '_, 'h> {
    pub fn may_keep(&mut self) -> bool {
        let block = &self.el.serving(self.cx).expect("a function").block;
        block.asked_to_keep.set(true);
        block.how.keeps
    }

    /// The context in which a clause's body has its calls served.
    pub fn serving(&mut self, cx: Cx, leaf: &Leaf<K>) -> Cx {
        if self.text.local {
            return cx;
        }
        let (block, clause) = (
            self.el.serving(cx).expect("a function").block.clone(),
            leaf.clause.0 as usize,
        );
        if let Some(reading) = &mut *block.reading.borrow_mut() {
            reading.in_a_copy = !leaf.covers.is_empty();
        }
        let calls = !block.calls[clause].is_empty();
        let hypotheses = self.left_out(leaf).into_iter();
        let recursion = hypotheses.chain(block.levels.iter().map(|it| it.1));
        let it = Serving {
            text: Text {
                members: self.text.members.clone(),
                ..Text::aside(self.text.at, self.text.outer)
            },
            clause,
            case: super::drive::case_of(&leaf.covers),
            nodes: calls.then(|| {
                let own = block.calls[clause].sorted().into_iter();
                let own = Set::from_iter(own.map(|it| it.1.id.0));
                lean(&leaf.nodes, &|id| own.contains(&id.0))
            }),
            leaf: cx,
            recursion: recursion.filter(|_| calls).collect(),
            base: self.base,
            own: if calls { self.own.clone() } else { Vec::new() },
            ended: Cell::new(false),
            block,
        };
        self.el.serving_by(cx, it)
    }

    /// The levels of what no text names at the leaf: also a hypothesis that a later recursion has bound again.
    pub fn left_out(&mut self, leaf: &Leaf<K>) -> Vec<u32> {
        let mut all = Vec::from_iter(leaf.left_out.iter().map(|&x| self.bound(x).level));
        for row in leaf.nodes.list.iter().flat_map(|it| &it.telescope) {
            if let (Part::Hypothesis(_) | Part::Below, true) = (row.part, leaf.nodes.list.len() > 1)
                && let Ok((now, _)) = row.held.read(self, &leaf.nodes.label.trail)
                && let View::Var(level) = self.el.m.view(now.val)
                && !all.contains(&level)
            {
                all.push(level);
            }
        }
        all
    }

    /// At a leaf's end its calls' blanks are read, or kept for that.
    pub fn a_leaf_ends(&mut self, leaf: &Leaf<K>, cx: Cx) -> Ask<()> {
        let serving = self.el.serving(cx).expect("a function").clone();
        serving.ended.set(true);
        let (block, all) = (serving.block.clone(), &mut self.el.matches.calls.met);
        let met = all.extract_if(.., |it| Rc::ptr_eq(&it.1, &block));
        let met = Vec::from_iter(met.filter_map(|it| it.2));
        if !met.is_empty() && (block.how.turns || self.el.reads_blanks(cx)) {
            (self.el.matches.calls.ended).push((serving, leaf.names.clone(), met));
        }
        if self.el.reads_blanks(cx) {
            for (serving, names, met) in self.el.matches.calls.ended_in(&block) {
                let read = self.el.read_the_blanks(&serving, &names, met);
                self.outside(read)?;
            }
        }
        Ok(())
    }

    /// The values at the call's columns.
    pub fn arguments(&mut self, call: &Call<K>, tm: Tm) -> Ask<Arguments<'h>> {
        let (cx, (f, steps)) = (self.cx, self.el.spine(tm));
        let f = cx.depth() - 1 - self.el.m.terms.var(f).expect("the function's variable");
        let (mut ty, mut args, mut taken) = (self.el.m.type_at(cx.k, f), Vec::new(), 0);
        let (mut binders, mut expanded) = (Vec::new(), self.here_tm(tm, Val::NONE));
        while args.len() < call.args.len() {
            let former = self.head(ty)?;
            let (from, cube) = (args.len(), self.kind(former) == Some(Kind::Ext));
            let dom = if cube {
                Val::INTERVAL
            } else {
                self.el.m.pi_dom(former)
            };
            let written = match steps.get(taken) {
                Some(Step::Arg(a)) => std::slice::from_ref(a),
                Some(Step::Dims(dims)) => dims,
                _ => &[],
            };
            for &a in written {
                let value = self.el.later(cx, a);
                let a = match (self.el.m.node(a), value.as_nat()) {
                    (Node::Con(_, []), Some(zero)) => self.el.m.nat_node(zero),
                    _ => a,
                };
                let text = self.node(E::At(antt_values::At { tm: a, cx: cx.k }, value));
                args.push(typed(V { val: value, text }, dom));
            }
            if written.is_empty() {
                let hint = if cube {
                    Hint::Nothing
                } else {
                    Hint::Binder(former)
                };
                let new =
                    Vec::from_iter((0..self.el.m.binds(former)).map(|_| self.binder(dom, hint)));
                let vars = Vec::from_iter(new.iter().map(|x| self.var(x.0)));
                expanded = if cube {
                    self.ext_app(expanded, vars)
                } else {
                    self.app(expanded, vars)
                };
                args.extend(new.iter().map(|x| typed(x.1, dom)));
                binders.extend(new.iter().map(|x| (x.0, cube)));
            } else {
                taken += 1;
            }
            let these = Vec::from_iter(args[from..].iter().map(|a| a.value.val));
            ty = match cube {
                true => {
                    let dims = self.el.m.run_of(&these);
                    self.el.m.family(former, dims)
                }
                false => self.el.m.pi_cod(former, these[0]),
            };
        }
        let rest = steps[taken..].to_vec();
        Ok(Arguments {
            args,
            ty,
            rest,
            binders,
            expanded,
        })
    }

    /// The term that serves the call, beside the call as it is written.
    fn served(
        &mut self,
        nodes: &Nodes<K>,
        call: &Call<K>,
        (e, tm): (TmId, Tm),
        stated: Option<Val>,
    ) -> Ask<Result<Tm, antt_matches::why::FailedOf<Self>>> {
        let cx = self.cx;
        let given = self.arguments(call, tm)?;
        let applied = self.applied_in(nodes, call, &given.args)?;
        let served = match rec::serve(self, nodes, call, &given.args, &applied)? {
            Ok(served) => served,
            Err(failed) => return Ok(Err(failed)),
        };
        if !self.el.matches.hidden.is_empty() {
            let mut waited = self.el.matches.calls.waiting.iter();
            let told = !waited.any(|it| it.tm == tm && it.untold);
            let how = (&given, [stated.is_none(), told]);
            self.takes_no_subject(cx, e, nodes, call, how, &applied)?;
        }
        let Arguments {
            rest,
            binders,
            expanded,
            ..
        } = given;
        let depth = self.cx.depth();
        let served = self.emit(served, depth);
        if binders.is_empty() {
            let served = self.el.stepped(served, &rest);
            return Ok(Ok(self.el.mk(Node::Both(served, tm))));
        }
        let expanded = self.emit(expanded, depth);
        let mut whole = self.el.mk(Node::Both(served, expanded));
        for &(x, cube) in binders.iter().rev() {
            whole = match cube {
                true => self.el.mk(Node::ExtLam(whole)),
                false => {
                    let it = self.bound(x);
                    self.el.m.out().lam(it.name, it.class, whole)
                }
            };
        }
        if let Some(ty) = stated {
            let ty = self.el.quote(cx, ty);
            whole = self.el.mk(Node::The(ty, whole));
        }
        Ok(Ok(whole))
    }

    /// The arguments t̄ of the part `z t̄` that the call passes.
    fn applied_in(
        &mut self,
        nodes: &Nodes<K>,
        call: &Call<K>,
        args: &[Typed<V>],
    ) -> Ask<Vec<Typed<V>>> {
        let Some((place, _, count @ 1..)) = rec::descends_at(nodes, call.id) else {
            return Ok(Vec::new());
        };
        let mut part = args[place.column];
        for step in place.path.iter() {
            part = self.part_as_written(part, *step)?;
        }
        let (part, terms) = (part.value, self.el.m.terms);
        let text = self.text_of(part).and_then(|(tm, at)| {
            let (head, given) = antt_values::data::spine(terms, self.el.m.zonk(at, tm));
            let z = terms.var(head).filter(|_| !given.is_empty())?;
            Some((at.depth - 1 - z, given, at))
        });
        // (the value does not tell them where an equation has solved the field)
        let Some((z, given, depth)) = text else {
            self.head(part.val)?;
            let what = "the arguments of a field in this call could not be found";
            return self.outside(Err(Finding::internal(call.at, what)));
        };
        let given = Vec::from_iter(given.iter().map(|&a| self.written_at(a, depth)));
        let mut ty = self.el.m.type_at(self.cx.k, z);
        let mut all = Vec::new();
        for value in given {
            let pi = self.head(ty)?;
            all.push(typed(value, self.el.m.pi_dom(pi)));
            ty = self.el.m.pi_cod(pi, value.val);
        }
        Ok(all.split_off(all.len().saturating_sub(count)))
    }

    /// The part to which a step of a place leads, with its text if the value's shows it.
    pub fn part_as_written(&mut self, whole: Typed<V>, step: PatStep<K>) -> Ask<Typed<V>> {
        let PatStep::Con(c, k) = step else {
            let ty = self.head(whole.ty.val)?;
            let Some(labels) = self
                .el
                .m
                .record_fields(ty)
                .map(|it| self.el.m.terms.labels(it.2))
            else {
                return Ok(whole);
            };
            let Some(k) = step.position(labels.len(), |k| label(self.el, labels[k])) else {
                return Ok(whole);
            };
            let record = self.amb(whole.value.val);
            let text = self.text_written_out(whole.value);
            let value = match text.map(|it| (self.el.m.node(it.0), it.1)) {
                Some((Node::Rec(_, fields), depth)) => self.written_at(fields[k], depth),
                _ => self.el.m.proj(record, labels[k]).into(),
            };
            return Ok(typed(value, self.el.m.field_type(ty, record, k)));
        };
        Ok(match self.value_head(whole)? {
            ValueHead::Con { con, fields } | ValueHead::PathCon { con, fields } if con == c => {
                fields[k]
            }
            _ => whole,
        })
    }

    /// The term that the author wrote for the value, and the depth at which it stands.
    pub fn text_of(&self, v: V) -> Option<(Tm, antt_values::Cx)> {
        match (v.text != T::NONE).then(|| self.read(v.text))? {
            E::At(it, _) => Some((it.tm, it.cx)),
            _ => None,
        }
    }

    pub fn written_at(&mut self, tm: Tm, cx: antt_values::Cx) -> V {
        assert!(
            self.el.m.is_made_from(self.cx.k, cx) || self.el.m.extends(self.cx.k, cx),
            "a term is used outside the context in which it was written"
        );
        let val = self.el.m.later_in(cx.env, tm);
        let val = self.amb(val);
        let text = self.node(E::At(antt_values::At { tm, cx }, val));
        V { val, text }
    }
}

/// The nodes with what they keep for these calls alone, so that n leaves do not hold n² of them. (One more shows that a node serves.)
pub fn lean(nodes: &Nodes<K>, these: &dyn Fn(CallId) -> bool) -> Nodes<K> {
    let less = |it: &Recursion<K>| Recursion {
        serves: (it.serves.iter().enumerate())
            .filter(|(k, it)| *k == 0 || these(it.call))
            .map(|it| it.1.clone())
            .collect(),
        place: it.place.clone(),
        indices: it.indices.clone(),
        block: it.block.clone(),
        pinned: it.pinned.clone(),
        solved: it.solved.clone(),
        ..*it
    };
    let each = |node: &Rc<NodeRecord<K>>| {
        let kind = match &node.kind {
            NodeKind::Ind(it) if it.serves.len() > 8 => NodeKind::Ind(less(it)),
            NodeKind::Rec(it) if it.serves.len() > 8 => NodeKind::Rec(less(it)),
            _ => return node.clone(),
        };
        let (telescope, columns) = (node.telescope.clone(), node.columns.clone());
        Rc::new(NodeRecord {
            kind,
            at: node.at,
            telescope,
            columns,
        })
    };
    Nodes {
        list: nodes.list.iter().map(each).collect(),
        label: nodes.label.clone(),
    }
}

/// What a `pattern abbrev` stands for, at these arguments.
fn spelled(meter: &Meter, shape: &Shape, args: &[CallArg<K>]) -> CallArg<K> {
    meter.probe();
    match shape {
        Shape::Con(c, parts) => CallArg::Con {
            cons: vec![*c],
            explicit: parts.iter().map(|it| spelled(meter, &it.1, args)).collect(),
            named: Vec::new().into(),
        },
        Shape::Tuple(parts) if parts.is_empty() => CallArg::Blank,
        Shape::Tuple(parts) => CallArg::Tuple(
            parts.iter().map(|it| spelled(meter, it, args)).collect(),
            Labels::places(),
        ),
        Shape::Arg(k, false) => args[*k].clone(),
        Shape::Arg(k, true) => CallArg::Again(vec![args[*k].clone()].into()),
    }
}

/// It is more than names, blanks, constructors and tuples.
fn holds_a_term(arg: &CallArg<K>) -> bool {
    let mut work = vec![arg];
    while let Some(arg) = work.pop() {
        match arg {
            CallArg::Con {
                explicit, named, ..
            } => work.extend(explicit.iter().chain(named.iter().map(|it| &it.1))),
            CallArg::Tuple(parts, _) | CallArg::Again(parts) => work.extend(parts),
            CallArg::Blank | CallArg::Variable(_, 0) | CallArg::Local => {}
            CallArg::Variable(..) | CallArg::Other => return true,
        }
    }
    false
}

fn blames_no_text(no: &Finding) -> bool {
    no.is_declined() || no.kind() == Of::DependsOnUnadmitted
}

/// The call passes its pattern again, with a constructor that wants its whole path.
fn blames_a_bare_name(no: &Finding) -> bool {
    use TypeMismatch::BareConstructorAtOtherParameters as Bare;
    matches!(no.matter, Matter::TypeMismatch(Bare { .. }))
}

fn no_node_serves(why: &Why<K>) -> bool {
    use Why::*;
    matches!(why, NotStructural { .. } | NoChoiceServes { .. })
}

fn typed(value: V, ty: Val) -> Typed<V> {
    let ty = ty.into();
    Typed { value, ty }
}
