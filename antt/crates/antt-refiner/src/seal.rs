// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Seals, `unfolding` lines, twins and `unfold … in` (s4 §4.12, §4.14, §4.15).

use crate::block::Shared;
use crate::decl::{Stated, binder_sort};
use crate::items::{Body, Question};
use crate::lift::{Closing, Unclosed};
use crate::results::Calls;
use crate::wait::{Ending, Ends, Late, Mark, On, Role as Blanks, Site, Speaks, Until, When};
use crate::{Called, Cx, El, Goal, Named, Out, Res, Sort};
use antt_tree::finding::parts::ReadAgain;
use antt_tree::finding::{
    BlankOrigin, CannotInfer, DependsOnUnadmitted, ExpectedType, Matter, NotYetSupported, Scope,
    Thing,
};
use antt_tree::ids::{Ref, Table};
use antt_tree::made::{About, NoteKind, Role};
use antt_tree::names::{Made, segments};
use antt_tree::rows::{Kernel, Kind};
use antt_tree::syntax::{self, ArgPat, DeclId, DeclKind, List, Tm as Text, TmId};
use antt_tree::{Finding, Item, Place};
use antt_values::conv::Reads;
use antt_values::globals::Field;
use antt_values::hash::{Map, Set};
use antt_values::{Binder, BlankId, DefId, Entry, Held, Name, Node, SymId, Tm, Val, View};
use std::rc::Rc;

/// A twin's body has no more nodes, as a tree.
const SHORTHAND: usize = 256;

#[derive(Default)]
pub struct Forms {
    /// the symbols that are assumed, in the order of assumption: lists that contexts name
    unfolded: Vec<Vec<SymId>>,
    /// by number: the form, and whether it has been read
    numbers: Vec<(TmId, bool)>,
    /// the numbers that were given, in order
    taken: Vec<usize>,
    /// the forms that open nothing
    idle: Vec<TmId>,
    /// what a copy of a clause covers, within the copy around it
    cases: Map<(u32, Vec<u32>), u32>,
    /// all that were put, withdrawn or not, each with its text
    constants: Vec<(Tm, TmId)>,
    /// the calls in forms and in `where` functions beside them, with their terms and types
    calls: Vec<(TmId, Cx, Tm, Val)>,
    /// the recursive calls in a group that holds a form, with the terms that serve them
    served: Vec<(TmId, Cx, Tm)>,
    /// what look-ups have found there
    found: Vec<(Cx, Tm)>,
    /// two readings of a type, in which something is open
    twice: Vec<(Cx, TmId, [Val; 2])>,
    /// each reading of a form, with its context and what it became
    read: Vec<(TmId, Cx, Tm)>,
    /// texts that are read once more, each with how many variables have come in since
    again: Vec<(First, u32)>,
    /// [`El::value_with_strict_fields`], once it has been asked
    strict: Option<Option<TmId>>,
    /// the levels of the variables around it: lists that contexts name
    parameters: Vec<Vec<u32>>,
}

/// What becomes of a term that still waits when the type around it has been read.
#[derive(Clone, Copy)]
pub enum AtTheEnd {
    /// also at a binder inside a `let`, form or check
    Refused(ReadAgain, bool),
    Speaks,
}

/// The first reading of a text that several names share.
#[derive(Clone, Copy)]
pub struct First {
    pub cx: Cx,
    text: TmId,
    /// it serves the later names
    pub serves: bool,
    /// what it has left open, as a refusal names it
    open: Option<On>,
    unsaid: Option<(usize, On)>,
    since: Mark,
}

#[derive(Clone, Copy)]
pub struct FormsMark([usize; 8]);

impl Forms {
    pub fn how_many(&self) -> usize {
        self.constants.len()
    }

    pub fn mark(&self) -> FormsMark {
        FormsMark([
            self.numbers.len(),
            self.taken.len(),
            self.read.len(),
            self.idle.len(),
            self.calls.len(),
            self.found.len(),
            self.twice.len(),
            self.served.len(),
        ])
    }

    pub fn back_to(&mut self, mark: FormsMark) {
        let FormsMark([numbers, taken, read, idle, calls, found, twice, served]) = mark;
        self.twice.truncate(twice);
        self.calls.truncate(calls);
        self.found.truncate(found);
        self.served.truncate(served);
        (self.taken.drain(taken..)).for_each(|k| self.numbers[k].1 = false);
        self.idle.truncate(idle);
        self.numbers.truncate(numbers);
        self.read.truncate(read);
    }
}

fn variables_of(tree: &syntax::Tree, cof: syntax::CofId, all: &mut Vec<syntax::Var>) {
    let mut work = vec![cof];
    while let Some(it) = work.pop() {
        match tree[it] {
            syntax::Cof::Eq(r, s) => all.extend([r, s].into_iter().filter_map(|it| match it {
                syntax::Dim::Var(x) => Some(x),
                _ => None,
            })),
            syntax::Cof::And(a, b) | syntax::Cof::Or(a, b) => work.extend([a, b]),
            syntax::Cof::Forall(_, it) => work.push(it),
            syntax::Cof::Var(x) => all.push(x),
        }
    }
}

/// A form that has been read and is to be lifted.
#[derive(Clone)]
struct Form {
    psi: Vec<SymId>,
    /// the constant's type and what it stands for, in the form's context
    ty: Tm,
    tm: Tm,
    /// the type is a subtype of the form's
    bounded: bool,
    text: TmId,
    /// the levels of variables that the constant takes though it does not need them
    parameters: Vec<u32>,
    /// the levels of the `let`s that the constant takes as variables, since their values hold a recursive call
    lets: Vec<u32>,
    /// how many recursive calls were served before its text was read
    since: usize,
}

/// What a form's constant takes for the recursive calls in the form (s4 §4.15).
#[derive(Clone, Copy)]
enum Over {
    /// the result of each
    Results,
    /// what serves them, as functions of what the calls pass
    Functions,
    /// the same, and the `let`s that hold a call are bound again over the functions
    FunctionsAndLets,
}

fn takes_nothing_apart(tree: &syntax::Tree, p: syntax::PatId) -> bool {
    matches!(tree[p], syntax::Pat::Var(_) | syntax::Pat::Blank)
}

/// The body of a λ or a `let` that binds names alone.
fn beneath_plain_binders(tree: &syntax::Tree, t: TmId) -> Option<TmId> {
    let plain = |it: &syntax::LamBinder| !matches!(it, syntax::LamBinder::Pattern(..));
    match tree[t] {
        Text::Lam(all, body) => tree[all].iter().all(plain).then_some(body),
        Text::Let { pat, body, .. } => takes_nothing_apart(tree, pat).then_some(body),
        _ => None,
    }
}

/// What a term needs of a place where other modules see it, and what they would meet without it.
#[derive(Clone, Copy)]
struct Need {
    /// that this is assumed; none: no place will do
    symbol: Option<SymId>,
    hidden: Item,
    /// the definition in whose body it stands
    through: Option<Item>,
    by_a_form: bool,
    in_a_block: bool,
}

struct Known {
    /// what the declaration's own line assumes
    open: Held,
    /// what each definition needs beyond that
    needs: Map<DefId, Vec<Need>>,
    /// How many forms the walk is in. Outside them nothing can meet a need, so the walk stops at the first.
    forms: u32,
    /// whether private types count too
    types: bool,
}

impl Need {
    fn never(hidden: Item) -> Need {
        Need {
            symbol: None,
            hidden,
            through: None,
            by_a_form: false,
            in_a_block: false,
        }
    }
}

/// The item that the node names.
pub fn item_named(m: &mut antt_values::Machine, t: Tm) -> Option<Kernel> {
    use antt_tree::ids::{Con, Sort};
    Some(match m.node(t) {
        Node::Def(d, _) => Kernel::Def(m.outer_id(d.0).1),
        Node::Data(d, sort, _) => Kernel::Sort(Sort {
            data: m.outer_id(d.0).1,
            sort,
        }),
        Node::Record(r, _) => Kernel::Record(m.outer_id(r.0).1),
        Node::Con(c, _) | Node::PathCon(c, _) => {
            let c = m.con_ref(c);
            let (data, con) = (m.outer_id(c.data.0).1, c.at);
            Kernel::Con(Con { data, con })
        }
        _ => return None,
    })
}

impl El<'_, '_> {
    /// The symbols under which the named definitions unfold (s4 §4.14).
    #[expect(
        clippy::disallowed_methods,
        reason = "face_of has read the seal, and greatest_of reads the bounds"
    )]
    pub fn guard(&mut self, names: List<syntax::Named>) -> Res<Vec<SymId>> {
        let mut all = Vec::new();
        for &syntax::Named { item: g, at } in &self.tree[names] {
            let (row, item) = (self.looks.row(g), Thing::Item(g));
            match row.kernel {
                Kernel::Unadmitted => {
                    return Err(DependsOnUnadmitted::UnfoldingOfIt { item }.at(at));
                }
                Kernel::Sealed(_) if !row.unfoldable && !self.looks.at_home(g) => {
                    return Err(Scope::UnfoldingOfWhatDoesNotUnfoldHere { definition: item }.at(at));
                }
                Kernel::Sealed(id) => {
                    let d = self.m.def_id(id);
                    self.m.type_text(d);
                    let face = self.m.face_of(d);
                    all.extend(self.m.greatest(face));
                }
                Kernel::Symbol(id) => all.push(self.m.symbol_id(id)),
                Kernel::Def(id) if row.kind == Kind::Def => {
                    if row.axiom || !self.looks.stands_by_its_signature(id) {
                        self.note(at, NoteKind::UnfoldsNothing, vec![item]);
                    }
                }
                _ => return Err(Scope::UnfoldingOfNoDefinition { item }.at(at)),
            }
        }
        let name = |p: &SymId| self.looks.name_of(Ref(Table::Def, self.m.outer_id(p.0).1));
        let mut named = Vec::from_iter(all.iter().map(|p| (name(p), *p)));
        named.sort_by(|p, q| segments(p.0).cmp(segments(q.0)));
        named.dedup();
        let all = Vec::from_iter(named.into_iter().map(|it| it.1));
        Ok(self.m.greatest_of(&all))
    }

    /// The context with these symbols assumed.
    pub fn unfolding(&mut self, cx: Cx, more: &[SymId]) -> Cx {
        if more.is_empty() {
            return cx;
        }
        let all = self.m.greatest_of(&[&self.symbols(cx), more].concat());
        let held = self.m.held_of(all.clone());
        let s = self.m.holding(held);
        self.lifts.forms.unfolded.push(all);
        let (cx, unfolded) = (self.face(cx, s), self.lifts.forms.unfolded.len() as u32);
        self.with_ambient(cx, |it| it.unfolded = unfolded)
    }

    fn in_a_form(&mut self, cx: Cx, psi: &[SymId]) -> Cx {
        let cx = self.mark_cx(cx, antt_tree::finding::Mark::Form);
        let cx = self.with_ambient(cx, |it| it.in_a_form |= !psi.is_empty());
        self.unfolding(cx, psi)
    }

    /// The symbols that are assumed here.
    pub fn symbols(&self, cx: Cx) -> Vec<SymId> {
        let at = (self.ambient(cx).unfolded as usize).checked_sub(1);
        at.map_or(Vec::new(), |k| self.lifts.forms.unfolded[k].clone())
    }

    pub fn conjunction(&mut self, all: &[SymId]) -> Tm {
        let all = Vec::from_iter(all.iter().map(|&p| self.mk(Node::Sym(p))));
        let both = all.into_iter().reduce(|a, b| self.mk(Node::And(a, b)));
        both.unwrap_or_else(|| self.mk(Node::Top))
    }

    /// The symbol of an abstract function or block.
    pub fn own_symbol(
        &mut self,
        d: DeclId,
        members: &[DeclId],
        guard: &[SymId],
    ) -> Res<Option<SymId>> {
        if !self.tree[d].sealing.opaque {
            return Ok(None);
        }
        let names = Vec::from_iter(members.iter().map(|&d| self.own_name(d)));
        let (prefix, names) = (&self.looks.around().prefix, names.join(","));
        let whole = format!("{prefix}{}", Made::Symbol(&names));
        let (bound, at) = (self.conjunction(guard), self.tree[members[0]].name.at);
        self.put_symbol(&whole, bound, at).map(Some)
    }

    /// The holder of the body, and the constant (s4 §4.14). Returns what stands for the function where it unfolds.
    pub fn put_sealed(
        &mut self,
        it: &Stated,
        body: Option<Tm>,
        guard: &[SymId],
        symbol: Option<SymId>,
    ) -> Res<(Kernel, Tm)> {
        let (whole, at, psi) = (
            self.whole_name(it.d),
            self.tree[it.d].name.at,
            self.conjunction(guard),
        );
        let (mut ty, mut body) = (it.ty, body);
        if !guard.is_empty() {
            let (x, proofs) = (self.m.name("ψ"), self.mk(Node::PrfSort(psi)));
            ty = self.m.out().pi(x, proofs, ty);
            body = body.map(|t| self.m.out().lam(Name(0), Binder::Proof(psi), t));
        }
        let body = body.map_or(Body::Late, Body::Defined);
        if !self.m.terms.hole(it.ty) {
            self.items.writer.begin_with(self.m, it.ty);
        }
        let mut holder = self
            .put_own(Role::Holder, &Made::Unfolding.below(&whole), ty, body, at)?
            .1;
        if !guard.is_empty() {
            let star = self.mk(Node::Star);
            holder = self.m.out().app(holder, &[star]);
        }
        let face = symbol.map_or(psi, |p| self.mk(Node::Sym(p)));
        let ty = self.mk(Node::Sub(it.ty, face, holder));
        Ok((
            Kernel::Sealed(
                self.put_own(Role::Declared, &whole, ty, Body::Sealed, at)?
                    .0,
            ),
            holder,
        ))
    }

    /// Which of the blocks' parameters a closed definition uses.
    pub fn uses(&mut self, shared: &Shared, ty: Tm, body: Tm) -> Option<Vec<bool>> {
        (!self.tree.blocks.is_empty()).then(|| self.uses_of(shared.len(), ty, body))
    }

    fn uses_of(&mut self, n: usize, ty: Tm, body: Tm) -> Vec<bool> {
        let ((pis, ty), (_, body)) = (self.beneath(ty, n), self.beneath(body, n));
        let mut used = vec![false; n];
        (self.free_in(ty).into_iter().chain(self.free_in(body)))
            .for_each(|x| used[n - 1 - x as usize] = true);
        for k in (0..n).rev() {
            let dom = self.m.terms.children(pis[k])[0];
            for x in if used[k] {
                self.free_in(dom)
            } else {
                Vec::new()
            } {
                used[k - 1 - x as usize] = true;
            }
        }
        used
    }

    fn is_twin(&self, d: DefId) -> bool {
        let name = self.looks.name_of(Ref(Table::Def, self.m.outer_id(d.0).1));
        Made::Abbrev.above(name).is_some()
    }

    pub fn is_short(&mut self, t: Tm) -> bool {
        self.is_shorthand(t, &mut { SHORTHAND }, None)
    }

    /// A body that says no more than its name does.
    fn is_shorthand(&mut self, t: Tm, left: &mut usize, mut met: Option<&mut Set<Tm>>) -> bool {
        self.m.meter.probe();
        if met.as_mut().is_some_and(|it| !it.insert(t)) {
            return true;
        }
        let terms = self.m.terms;
        *left = match left.checked_sub(terms.app(t).map_or(1, |it| it.1.len())) {
            Some(left) => left,
            None => return false,
        };
        let plain = match terms.node(t) {
            Node::Elim(..) | Node::Ext(..) | Node::ExtLam(_) => false,
            Node::Coe(_) | Node::FCoe(_) | Node::TCoe(..) => false,
            Node::HCom(_, [_, ..]) | Node::Cap(_, [_, ..]) | Node::Box(_, [_, ..]) => false,
            // (a typed binder's annotation)
            Node::Let(_, x, _) => terms.var(x) == Some(0) && terms.binder(t) == Name(0),
            Node::Def(d, _) => {
                self.looks
                    .row_of(Kernel::Def(self.m.outer_id(d.0).1))
                    .is_some()
                    || self.is_twin(d)
            }
            _ => true,
        };
        plain
            && terms
                .children(t)
                .iter()
                .all(|&c| self.is_shorthand(c, left, met.as_deref_mut()))
    }

    /// Whether the term names something private that has no body to show.
    fn names_what_is_hidden(&mut self, t: Tm, seen: &mut Set<Tm>) -> bool {
        self.m.deeper();
        if !seen.insert(t) {
            return false;
        }
        let row = item_named(self.m, t).and_then(|it| self.looks.row_of(it));
        let private = row.map(|g| self.looks.row(g).private);
        if let (Node::Def(d, _), None | Some(true)) = (self.m.node(t), private) {
            let open = !self.m.is_sealed(d);
            let body = open
                .then(|| self.m.body_text(d, antt_values::Held::NONE))
                .flatten();
            return body.is_none_or(|body| self.names_what_is_hidden(body, seen));
        }
        private == Some(true)
            || (self.m.terms.children(t).iter()).any(|&c| self.names_what_is_hidden(c, seen))
    }

    /// As far as the marks tell: a statement does not turn on its body.
    pub fn may_have_a_twin(&self, d: DeclId) -> bool {
        let it = self.tree[d].sealing;
        !(self.tree.blocks.is_empty() || it.opaque || it.axiom || self.sketch)
            && it.unfolding.is_empty()
    }

    /// Refuses if other modules see, in these terms of `d`, a value that they can neither write nor unfold (s3 §3.1). `line`: the terms are of its body, which
    /// is read under these symbols; whether other modules can assume them by naming `d`; and its type. `own`: the types of its private fields or siblings.
    pub fn shows_nothing_hidden(
        &mut self,
        d: DeclId,
        (all, own): (&[Tm], &[Tm]),
        line: Option<(&[SymId], bool, Tm)>,
    ) -> Res {
        if self.tree[d].private || self.looks.is_built() {
            return Ok(());
        }
        let (symbols, for_others) = line.map_or((&[][..], false), |it| (it.0, it.1));
        let mut known = Known {
            open: self.m.held_of(symbols.to_vec()),
            needs: Map::default(),
            forms: 0,
            types: false,
        };
        let opened = self.opened_for_others(if for_others { symbols } else { &[] });
        let mut needs = self.needs_to_show(all, &opened, Held::NONE, &mut known);
        if let Some((k, mut listed, added)) =
            self.looks.refusal_for_a_form().filter(|_| line.is_some())
        {
            listed.retain(|&g| !(added && self.opens_under(g, known.open)));
            let free = listed.iter().all(|&g| self.others_unfold(&[g]))
                && self.forms_are_strict_fields(d, all, &mut known);
            if !(free || listed.is_empty()) {
                return Err(Finding::new(self.tree[d].name.at, Matter::BySession(k)));
            }
        }
        if !needs.is_empty() {
            // (what antt fills in from such a type passes as the type does)
            let near = Vec::from_iter(all.iter().chain(own).copied().chain(line.map(|it| it.2)));
            let types = [own, &self.types_not_held(near, &opened, known.open)].concat();
            for it in self.needs_to_show(&types, &[], Held::NONE, &mut known) {
                needs.retain(|need| need.hidden != it.hidden);
            }
        }
        if !(for_others || needs.is_empty()) {
            // (whatever lets others assume the line has to meet what the line itself needs, by the check of the text too)
            let opened = self.opened_for_others(symbols);
            (known.needs, known.types) = (Map::default(), true);
            for met in self.needs_to_show(&[], &opened, Held::NONE, &mut known) {
                needs.retain(|it| met.symbol.is_some() && it.symbol != met.symbol);
            }
        }
        let Some(it) = needs.first() else {
            return Ok(());
        };
        let found = Scope::HiddenInWhatIsShown {
            declared: Thing::Decl(d),
            hidden: Thing::Item(it.hidden),
            through: it.through.map(Thing::Item),
            in_the_signature: line.is_none(),
            by_a_form: it.by_a_form,
            in_a_block: it.in_a_block,
            may_go_on_the_line: it.symbol.is_some() && (for_others || !symbols.is_empty()),
        };
        Err(found.at(self.tree[d].name.at))
    }

    #[expect(clippy::disallowed_methods, reason = "face_of has read the seal")]
    fn opens_under(&mut self, g: Item, open: Held) -> bool {
        match self.looks.row(g).kernel {
            Kernel::Sealed(id) => {
                let e = self.m.def_id(id);
                let face = self.m.face_of(e);
                (self.m.greatest(face)).all(|p| self.m.symbol_holds(open, p))
            }
            Kernel::Symbol(id) => {
                let p = self.m.symbol_id(id);
                self.m.symbol_holds(open, p)
            }
            _ => false,
        }
    }

    /// Whether no one has to open a form in the body of `d` that opens more than the line: each is a field whose type has one element at most and shows
    /// nothing hidden, and the signature has no form, which a print could not tell from those.
    #[expect(
        clippy::disallowed_methods,
        reason = "face_of has read the seal, and held_of the bounds"
    )]
    fn forms_are_strict_fields(&mut self, d: DeclId, body: &[Tm], known: &mut Known) -> bool {
        // (a constant is named by the first of a block)
        let (DeclKind::Function { ty: stated, .. }, true) =
            (self.tree[d].kind, d == self.tree.root())
        else {
            return false;
        };
        let fields = self.fields_that_are_constants(body);
        self.lifts
            .forms
            .constants
            .clone()
            .into_iter()
            .all(|(it, text)| {
                let Node::Def(e, _) = self.m.node(it) else {
                    return false;
                };
                if self.items.withdrawn.contains_key(&e) {
                    return true;
                }
                if self.find_text(stated, |t| t == text).is_some() {
                    return false;
                }
                let face = self.m.face_of(e);
                if (self.m.greatest(face)).all(|p| self.m.symbol_holds(known.open, p)) {
                    return true;
                }
                let (ty, top) = (self.m.type_text(e), self.empty_cx());
                fields.contains(&e)
                    && (self.needs_to_show(&[ty], &[], Held::NONE, known)).is_empty()
                    && {
                        let ty = self.eval(top, ty);
                        matches!(self.m.is_read(0, ty), Reads::One | Reads::AtMostOne)
                    }
            })
    }

    /// The definitions that are fields: beneath λs, `let`s and record values alone, at the variables of those λs.
    fn fields_that_are_constants(&mut self, all: &[Tm]) -> Vec<DefId> {
        // (with how many binders lie around, and the levels of the λs)
        let mut todo = Vec::from_iter(all.iter().map(|&t| (t, 0, Vec::new(), false)));
        let (mut found, mut seen) = (Vec::new(), Set::default());
        while let Some((t, depth, mut lams, field)) = todo.pop() {
            self.m.meter.walk(1 + lams.len() as u64);
            if !seen.insert((t, depth, lams.len(), field)) {
                continue;
            }
            let (head, args) = antt_values::data::spine(self.m.terms, t);
            match self.m.node(head) {
                Node::Lam(Binder::Term, it) if args.is_empty() => {
                    lams.push(depth);
                    todo.push((it, depth + 1, lams, field));
                }
                Node::Let(.., it) if args.is_empty() => todo.push((it, depth + 1, lams, field)),
                Node::The(_, it) if args.is_empty() => todo.push((it, depth, lams, field)),
                Node::Rec(_, fields) => {
                    todo.extend(fields.iter().map(|&it| (it, depth, lams.clone(), true)));
                }
                Node::Def(e, _) if field => {
                    let given = args
                        .iter()
                        .filter(|&&it| !matches!(self.m.node(it), Node::Star));
                    let given = given.map(|&it| self.m.terms.var(it));
                    let theirs = lams.iter().map(|level| Some(depth - 1 - level));
                    found.extend(given.eq(theirs).then_some(e));
                }
                _ => {}
            }
        }
        found
    }

    /// The definition or type that the node names, and its row, if this module declares it. (Another module has been held to the rule itself. What a text
    /// names of a module above, the scope pass holds.)
    fn named_here(&mut self, t: Tm) -> Option<(u32, Option<Item>)> {
        let it = item_named(self.m, t)?;
        let (table, id) = match it {
            Kernel::Def(id) => (Table::Def, id),
            Kernel::Sort(it) => (Table::Data, it.data),
            Kernel::Record(id) => (Table::Record, id),
            _ => return None,
        };
        (self.looks.is_declared_here(Ref(table, id))).then(|| (id, self.looks.row_of(it)))
    }

    /// The types to which these lead and that no rule holds: those of private definitions and of private fields, and the parts of private types.
    fn types_not_held(
        &mut self,
        mut todo: Vec<Tm>,
        opened: &[(DefId, Item)],
        open: Held,
    ) -> Vec<Tm> {
        for &(e, _) in opened {
            todo.push(self.m.type_text(e));
            todo.extend(self.m.body_text(e, open));
        }
        let (mut all, mut seen) = (Vec::new(), Set::default());
        while let Some(t) = todo.pop() {
            self.m.meter.walk(1);
            if self.m.terms.flags(t) & antt_values::SYM == 0 || !seen.insert(t) {
                continue;
            }
            todo.extend(self.m.terms.children(t));
            let Some((id, row)) = self.named_here(t) else {
                continue;
            };
            let (private, from) = (row.is_some_and(|g| self.looks.row(g).private), todo.len());
            match self.m.node(t) {
                Node::Def(e, _) => {
                    let under = row.map_or_else(|| self.m.face_of(e), |_| open);
                    let (ty, body) = (self.m.type_text(e), self.m.body_text(e, under));
                    // (what antt made has the types of what it was made for, but for a call's term and a `where` function, which are parts of a body)
                    let name = self.looks.name_of(Ref(Table::Def, id));
                    let made = row.is_none()
                        && ![".@call-", ".@where."].iter().any(|it| name.contains(it));
                    all.extend((private || made).then_some(ty));
                    todo.extend(body.into_iter().chain([ty]));
                }
                Node::Data(data, ..) => {
                    let data = self.m.data(data);
                    todo.extend(data.sorts.iter().flat_map(|it| &it.indices));
                    for con in &data.cons {
                        todo.extend(&con.indices);
                        for field in &con.fields {
                            match field {
                                Field::Ext(ty) => todo.push(*ty),
                                Field::Rec { doms, indices, .. } => {
                                    todo.extend(doms.iter().chain(indices))
                                }
                            }
                        }
                    }
                    all.extend(todo[from..].iter().filter(|_| private));
                }
                Node::Record(r, _) => {
                    for (k, &ty) in (0..).zip(&self.m.record(r).fields) {
                        let kind = (self.looks.field(id, k)).map(|g| self.looks.row(g).kind);
                        let shut = matches!(kind, Some(Kind::Field { public: false, .. }));
                        all.extend((private || shut).then_some(ty));
                        todo.push(ty);
                    }
                }
                _ => {}
            }
        }
        all
    }

    /// Whether it is a type or a family of types, as far as its type shows through abbreviations.
    fn gives_types(&mut self, e: DefId) -> bool {
        use Node::*;
        let mut ty = self.m.type_text(e);
        loop {
            self.m.meter.walk(1);
            ty = match self.m.node(ty) {
                Pi(_, it) | Let(.., it) | Lam(_, it) | App(it, _) | The(_, it) => it,
                Def(e, _) if let Some(it) = self.m.body_text(e, Held::NONE) => it,
                it => return matches!(it, Type(_)),
            }
        }
    }

    /// What these terms and the bodies of `opened` need beyond `held`, each once.
    #[expect(clippy::disallowed_methods, reason = "held_of has read the bounds")]
    fn needs_to_show(
        &mut self,
        all: &[Tm],
        opened: &[(DefId, Item)],
        held: Held,
        known: &mut Known,
    ) -> Vec<Need> {
        self.m.deeper();
        let (mut todo, mut seen, mut unfolded) = (all.to_vec(), Set::default(), Vec::new());
        let (mut needs, mut met) = (Vec::new(), Set::default());
        while let Some(t) = todo.pop() {
            self.m.meter.walk(1);
            if self.m.terms.flags(t) & antt_values::SYM == 0 || !seen.insert(t) {
                continue;
            }
            // (once a term is computed, the type that a `let` or an ascription states is gone)
            let stated = matches!(self.m.node(t), Node::Let(..) | Node::The(..));
            todo.extend(&self.m.terms.children(t)[usize::from(stated)..]);
            let Node::Def(e, _) = self.m.node(t) else {
                let row = known.types.then(|| self.named_here(t)).flatten();
                let row = row.and_then(|it| it.1);
                needs.extend(row.filter(|&g| self.looks.row(g).private).map(Need::never));
                continue;
            };
            if let Some((_, row)) = self.named_here(t) {
                let hidden = row.is_none_or(|g| self.looks.row(g).private);
                unfolded.extend(hidden.then_some((e, row)));
            }
        }
        unfolded.extend(opened.iter().map(|&(e, g)| (e, Some(g))));
        for (e, row) in unfolded {
            if !known.needs.contains_key(&e) {
                let its = self.needs_to_unfold(e, row, known);
                known.needs.insert(e, its);
            }
            for &it in &known.needs[&e] {
                self.m.meter.walk(1);
                let is_met = it.symbol.is_some_and(|p| self.m.symbol_holds(held, p));
                if !is_met && met.insert((it.symbol, it.hidden)) {
                    needs.push(it);
                }
            }
        }
        needs
    }

    /// Of a definition that is shown by its body: first what opens it, then what the body needs.
    #[expect(
        clippy::disallowed_methods,
        reason = "face_of has read the seal, and held_of the bounds"
    )]
    fn needs_to_unfold(&mut self, e: DefId, row: Option<Item>, known: &mut Known) -> Vec<Need> {
        let (face, mut needs) = (self.m.face_of(e), Vec::new());
        let face = Vec::from_iter(self.m.greatest(face));
        for &p in &face {
            if self.m.symbol_holds(known.open, p) {
                continue;
            }
            // (with no row it is the constant of a form, which others can open where they can assume its symbols)
            let all = match row {
                Some(g) => vec![g],
                None => self.looks.sealed_by(self.m.outer_id(p.0).1),
            };
            let first = all.iter().min_by_key(|g| self.looks.row(**g).private);
            let shut = first.filter(|_| row.is_some() || !self.others_unfold(&all));
            let shut = shut.filter(|_| row.is_some() || !self.names_what_opens(e, p));
            needs.extend(shut.map(|&g| Need {
                symbol: Some(p),
                by_a_form: row.is_none(),
                in_a_block: all.len() > 1,
                ..Need::never(g)
            }));
        }
        // (a type that stays shut is for the check of the text)
        let a_type = !known.types && row.is_some() && self.gives_types(e);
        if (a_type || known.forms == 0) && !needs.is_empty() {
            return if a_type { Vec::new() } else { needs };
        }
        let a_form = u32::from(row.is_none() && !face.is_empty());
        let (face, id) = (self.m.held_of(face), self.m.outer_id(e.0).1);
        match (self.m.body_text(e, face), row) {
            (Some(body), _) => {
                let row = row.filter(|_| !self.looks.name_of(Ref(Table::Def, id)).contains(".@"));
                known.forms += a_form;
                let within = self.needs_to_show(&[body], &[], face, known);
                known.forms -= a_form;
                needs.extend(within.into_iter().map(|it| Need {
                    through: it.through.or(row),
                    ..it
                }));
            }
            (None, Some(g)) if !(a_type || self.looks.stands_by_its_signature(id)) => {
                needs.push(Need::never(g));
            }
            _ => {}
        }
        needs
    }

    /// Whether a form names an `unfoldable pub` definition whose unfolding opens the symbol: in its term, or in its list if the text is at hand.
    #[expect(clippy::disallowed_methods, reason = "held_of has read the bounds")]
    fn names_what_opens(&mut self, form: DefId, p: SymId) -> bool {
        let face = self.m.face_of(form);
        let (mut todo, mut seen) = (Vec::from_iter(self.m.body_text(form, face)), Set::default());
        let mut named = Vec::new();
        for &(constant, text) in &self.lifts.forms.constants {
            if let (Node::Def(it, _), Text::Unfold(list, _)) =
                (self.m.node(constant), self.tree[text])
                && it == form
            {
                named.extend(self.tree[list].iter().map(|it| it.item));
            }
        }
        while let Some(t) = todo.pop() {
            self.m.meter.walk(1);
            if self.m.terms.flags(t) & antt_values::SYM == 0 || !seen.insert(t) {
                continue;
            }
            todo.extend(self.m.terms.children(t));
            match (self.m.node(t), self.named_here(t)) {
                (_, Some((_, Some(g)))) => named.push(g),
                (Node::Def(e, _), Some(_)) => todo.extend(self.m.body_text(e, Held::NONE)),
                _ => {}
            }
        }
        named.into_iter().any(|g| match self.looks.row(g).kernel {
            Kernel::Sealed(id) if self.others_unfold(&[g]) => {
                let e = self.m.def_id(id);
                let face = self.m.face_of(e);
                let face = self.m.held_of(Vec::from_iter(self.m.greatest(face)));
                self.m.symbol_holds(face, p)
            }
            _ => false,
        })
    }

    /// Whether other modules may unfold one of these, which one symbol seals.
    fn others_unfold(&self, all: &[Item]) -> bool {
        let open = |g: &Item| !self.looks.row(*g).private && self.looks.row(*g).unfoldable;
        all.iter().any(open)
    }

    /// The file's `pub` definitions that unfold under a line, but for those that are held to the rule themselves.
    fn opened_for_others(&mut self, line: &[SymId]) -> Vec<(DefId, Item)> {
        let (mut todo, mut all, mut met) = (line.to_vec(), Vec::new(), Set::default());
        while let Some(p) = todo.pop() {
            self.m.meter.walk(1);
            let sealed = self.looks.sealed_by(self.m.outer_id(p.0).1);
            if sealed.is_empty() || self.others_unfold(&sealed) {
                continue;
            }
            for g in sealed {
                if let (Kernel::Sealed(id), false) =
                    (self.looks.row(g).kernel, self.looks.row(g).private)
                {
                    all.push((self.m.def_id(id), g));
                }
            }
            todo.extend(self.m.bound_of(p).iter().filter(|&&q| met.insert(q)));
        }
        all
    }

    /// As far as the text tells.
    pub fn body_may_be_short(&self, d: DeclId) -> bool {
        let (tree, it) = (self.tree, self.tree[d]);
        let DeclKind::Function { clauses, .. } = it.kind else {
            return false;
        };
        let long = |t| matches!(tree[t], Text::Let { .. } | Text::Elim { .. });
        let short =
            |c: &syntax::Clause| c.wheres.is_empty() && self.find_text(c.body, long).is_none();
        (self.is_direct(d) || matches!(tree[clauses], [it] if !self.names_a_member(it.body)))
            && tree[clauses].iter().all(short)
    }

    /// A closed term of a group that may have a twin, with its solutions computed.
    pub fn computed_for_a_twin(&mut self, t: Tm) -> Tm {
        let empty = self.empty_cx();
        match self.lifts.for_a_twin && self.m.first_in_term(t).is_none() {
            true => self.with_computed_solutions(empty, t, false),
            false => t,
        }
    }

    /// A definition that unfolds everywhere, with its twin if it has one (s4 §4.12). `used`: none, if it can have none.
    pub fn put_plain(
        &mut self,
        it: &Stated,
        mut body: Tm,
        used: Option<&[bool]>,
    ) -> Res<(Kernel, Tm)> {
        let (whole, at) = (self.whole_name(it.d), self.tree[it.d].name.at);
        if let Some(used) = used.filter(|it| it.contains(&false) && self.has_lifted_nothing()) {
            let n = used.len();
            let ((pis, ty), (lams, own)) = (self.beneath(it.ty, n), self.beneath(body, n));
            let hides = |el: &mut Self| {
                !el.tree[it.d].private && el.names_what_is_hidden(own, &mut Set::default())
            };
            if self.is_short(own) && !hides(self) {
                let kept = Vec::from_iter((0..n).filter(|&k| used[k]));
                let moved = |el: &mut Self, t, from: usize, to: usize| {
                    let new = |l: u32| Some(kept.binary_search(&(l as usize)).ok()? as u32);
                    (el.m.renamed(t, [from as u32, to as u32], &new))
                        .expect("it names what is kept")
                };
                let text = own;
                let [mut ty, mut own] = [ty, own].map(|t| moved(self, t, n, kept.len()));
                for (to, &k) in kept.iter().enumerate().rev() {
                    let (x, dom) = (
                        self.m.terms.binder(pis[k]),
                        moved(self, self.m.terms.children(pis[k])[0], k, to),
                    );
                    let binder = self.binder_for(dom);
                    ty = self.m.out().pi(x, dom, ty);
                    own = self.m.out().lam(x, binder, own);
                }
                let twin = self
                    .put_own(
                        Role::Twin,
                        &Made::Abbrev.below(&whole),
                        ty,
                        Body::Defined(own),
                        at,
                    )?
                    .1;
                let args =
                    Vec::from_iter(kept.iter().map(|&k| self.mk(Node::Var((n - 1 - k) as u32))));
                let call = self.m.out().app(twin, &args);
                let call = (lams.iter().rev()).fold(call, |t, &lam| self.m.out().remake(lam, &[t]));
                let written = std::mem::replace(&mut body, call);
                (self.m).hold_always(antt_values::hold::Held::Unfolds([call, written, it.ty]));
                // (the kernel is asked unless the call unfolds to the very text)
                let asked = Question::Equal(call, written, it.ty);
                let short = self.beneath(own, kept.len()).1;
                let inner = self.beneath(call, n).1;
                let args = antt_values::data::spine(self.m.terms, inner).1;
                if self.m.instantiate(short, &args) != text
                    && !self.put_question(About::Dropped, &[], asked, at)?
                {
                    return Err(Finding::internal(
                        at,
                        "the short form of this abbreviation differs from what is written",
                    ));
                }
            }
        }
        let (wire, f) = self.put_own(Role::Declared, &whole, it.ty, Body::Defined(body), at)?;
        Ok((Kernel::Def(wire), f))
    }

    /// The sealed definition on which a head form is stuck.
    pub fn waits_on(&mut self, v: Val) -> Vec<Item> {
        let head = self.m.principal_of(v);
        match self.m.view(head) {
            View::Rigid(d, ..) if self.m.is_sealed(d) => {
                Vec::from_iter(self.looks.row_of(Kernel::Sealed(self.m.outer_id(d.0).1)))
            }
            _ => Vec::new(),
        }
    }

    /// The symbols that the form adds to those that hold.
    #[expect(clippy::disallowed_methods, reason = "the set was made by held_of")]
    fn opened_by(&mut self, cx: Cx, e: TmId, names: List<syntax::Named>) -> Res<Vec<SymId>> {
        let root = self.tree[self.tree.root()].kind;
        if self.ambient(cx).header != 0 || matches!(root, DeclKind::Open { defines: false, .. }) {
            return Err(NotYetSupported::UnfoldInOutsideADefinition.at(self.tree.at(e)));
        }
        let mut psi = self.guard(names)?;
        psi.retain(|&p| !self.m.symbol_holds(cx.k.held(), p));
        if psi.is_empty() {
            self.lifts.forms.idle.push(e);
        }
        Ok(psi)
    }

    /// A text that names share has been read in `cx` since the mark, to these terms. They serve all names if they leave nothing of their
    /// own open but forms that wait for what is older, or if the text makes a term and holes alone are open.
    pub fn first_reading(&mut self, text: TmId, cx: Cx, terms: &[Tm], since: Mark) -> First {
        let mut open = Vec::new();
        terms.iter().for_each(|&t| self.all_open(t, &mut open));
        open.retain(|&on| !self.born_before(since, on));
        open = Vec::from_iter(
            open.into_iter()
                .filter_map(|on| self.left_open_by(on, since)),
        );
        let theirs = |el: &mut Self| {
            let mut goals = Vec::new();
            for b in (since.blanks..el.mark().blanks).map(BlankId) {
                if el.is_open(b) && el.role(b) == Blanks::Hole {
                    el.open_in_value(el.m.row(b).ty, &mut goals);
                }
            }
            (open.iter()).all(|&on| {
                el.hangs_on_a_hole(on) || goals.contains(&on) && el.is_left_to_a_hole(on)
            })
        };
        let serves =
            open.is_empty() || self.sketch && self.makes_a_term(text).is_some() && theirs(self);
        let serves = self.serves_the_group(cx, text, serves);
        let causes = open.iter().map(|&on| self.cause_of(on));
        let open = causes.min_by_key(|&on| (self.hangs_on_a_hole(on), self.rank_in_words(on)));
        First {
            cx,
            text,
            serves,
            open,
            unsaid: self.first_unsaid(since, true),
            since,
        }
    }

    /// The first reading serves the next name: the calls that wait in it are made for all.
    pub fn serves_another(&mut self, first: First) {
        let all = self.lifts.calls_that_wait.iter_mut();
        let these = all.filter(|it| it.0.0 >= first.since.blanks);
        these.for_each(|it| it.2 = it.2.or(Some(first.since)));
    }

    /// What `b` stood for is `out`. A call that names share leaves nothing of its own open but calls that wait, which are held alike.
    pub fn still_serves(&mut self, b: BlankId, out: Out) -> Res {
        let find = |el: &Self, b| el.lifts.calls_that_wait.iter().position(|it| it.0 == b);
        let shared = find(self, b).map(|k| self.lifts.calls_that_wait[k]);
        let Some((_, t, Some(since))) = shared else {
            return Ok(());
        };
        if let Some(View::Blank(g, _)) = out.val.some().map(|v| self.m.view(v))
            && self.waits_for(g).is_none_or(|it| !it.is_empty())
        {
            self.lifts.calls_that_wait.push((g, t, None));
        }
        let mut open = Vec::new();
        self.all_open(out.tm, &mut open);
        for on in open {
            match on {
                _ if self.born_before(since, on) || self.hangs_on_a_hole(on) => {}
                On::Blank(g) if let Some(k) = find(self, g) => {
                    self.lifts.calls_that_wait[k].2 = Some(since)
                }
                _ => {
                    let on = self.cause_of(on);
                    return Err(self.read_again_while_open(t, on, ReadAgain::ForEachName));
                }
            }
        }
        Ok(())
    }

    /// Itself; of a form that waits, what is open or unread in it that was made since the mark; of a call, what it waits for.
    fn left_open_by(&mut self, on: On, since: Mark) -> Option<On> {
        let form = |el: &Self, on| {
            let mut all = el.lifts.forms_that_wait.iter();
            all.find(|it| on == On::Blank(it.0)).map(|it| it.1)
        };
        let call = |el: &Self, b| el.lifts.calls_that_wait.iter().any(|it| it.0 == b);
        if form(self, on).is_none() && !matches!(on, On::Blank(b) if call(self, b)) {
            return Some(on);
        }
        let (mut all, mut seen) = (vec![on], Vec::new());
        while let Some(on) = all.pop() {
            let behind = match on {
                On::Blank(b) => self.behind(b).zip(self.waits_for(b)),
                _ => None,
            };
            let looks = match on {
                On::Blank(b) if self.role(b) == Blanks::Instance || call(self, b) => {
                    self.waits_for(b)
                }
                _ => None,
            };
            let looks = looks.filter(|it| !it.is_empty());
            match (form(self, on), behind) {
                _ if self.born_before(since, on) || seen.contains(&on) => {}
                (Some(parts), _) => parts.into_iter().for_each(|t| self.all_open(t, &mut all)),
                // (a look-up finds for each name what it finds for the first)
                _ if let Some(waits) = looks => all.extend(waits),
                (_, Some((built, waits))) => {
                    self.all_open(built, &mut all);
                    all.extend(waits);
                }
                _ => return Some(on),
            }
            seen.push(on);
        }
        None
    }

    fn makes_a_term(&self, text: TmId) -> Option<TmId> {
        let makes = |t| match self.tree[t] {
            Text::Unfold(..) => !self.lifts.forms.idle.contains(&t),
            _ => self.calls_a_tactic(t),
        };
        self.find_text(text, makes)
    }

    /// Whether the text holds a tactic's call. One beside a form is refused, since it cannot be read again.
    pub fn has_calls_alone(&self, text: TmId) -> Res<bool> {
        let call = self.find_text(text, |t| self.calls_a_tactic(t));
        let form = |t| matches!(self.tree[t], Text::Unfold(..));
        match call.and_then(|_| self.find_text(text, form)) {
            Some(t) => Err(NotYetSupported::UnfoldInReadMoreThanOnce.at(self.tree.at(t))),
            None => Ok(call.is_some()),
        }
    }

    /// Beside an `unfold … in` two readings of a type differ in no call's term.
    pub fn calls_give_one_type(&mut self, cx: Cx, text: TmId, [a, b]: [Val; 2]) -> Res {
        match self.find_text(text, |t| self.calls_a_tactic(t)) {
            Some(_) if self.first_open(a).is_some() || self.first_open(b).is_some() => {
                self.lifts.forms.twice.push((cx, text, [a, b]));
                Ok(())
            }
            Some(_) if !self.m.conv_ty(cx.depth() as usize, a, b) => self.gives_two_types(text),
            _ => Ok(()),
        }
    }

    fn gives_two_types(&self, text: TmId) -> Res {
        let call = self.find_text(text, |t| self.calls_a_tactic(t));
        match call.map(|t| (t, self.tree[t])) {
            Some((t, Text::Call(call))) => {
                let tactic = Thing::Item(self.tree[call].tactic);
                Err(NotYetSupported::CallInATypeGivesTwoTerms { tactic }.at(self.tree.at(t)))
            }
            _ => Ok(()),
        }
    }

    /// Of a group that is admitted, no such readings are left.
    pub fn all_readings_are_compared(&self) -> Res {
        let left = self.lifts.forms.twice.first();
        (left.filter(|_| self.holes_met() == 0)).map_or(Ok(()), |it| self.gives_two_types(it.1))
    }

    /// `calls_give_one_type` of the pairs that were open when it was asked.
    pub fn calls_gave_one_type(&mut self) -> Res {
        let all = std::mem::take(&mut self.lifts.forms.twice);
        (all.into_iter()).try_for_each(|(cx, text, both)| self.calls_give_one_type(cx, text, both))
    }

    /// `t`: the call or form.
    pub fn read_again_while_open(&self, t: TmId, open: On, again: ReadAgain) -> Finding {
        let tactic = match self.tree[t] {
            Text::Call(call) => Some(Thing::Item(self.tree[call].tactic)),
            _ => None,
        };
        let open = crate::told::meta(open);
        NotYetSupported::ReadAgainWhileOpen {
            tactic,
            open,
            again,
        }
        .at(self.tree.at(t))
    }

    /// The call or form `t` has become `out`. If it waits in a type that is read more than once, whose readings may come to different
    /// terms, or in a `data` or `record` declaration or the parameters of a block, nothing after that type decides it.
    pub fn may_wait(&mut self, cx: Cx, t: TmId, out: Out) -> Res {
        let call = self.calls_a_tactic(t);
        let on_a_side = call && self.first_branch(cx).is_some();
        match self.at_the_end(cx, on_a_side || call && self.now.in_a_type) {
            Some(end) => self.ends_with_its_type(t, out, end),
            None => Ok(()),
        }
    }

    /// The same of one that has been read.
    pub fn was_read(&mut self, cx: Cx, t: TmId, out: Out) -> Res {
        if self.now.ends != 0 && self.now.in_a_type {
            self.lifts.read_in_a_type.push((t, self.now.ends));
        }
        let names = |it| {
            use Text::{Back, Call, Global, Tuple, Var};
            matches!(it, Call(_) | Var(_) | Global(..) | Tuple(_) | Back(_))
        };
        if let (Text::Call(_), Some(View::Blank(g, _))) =
            (self.tree[t], out.val.some().map(|v| self.m.view(v)))
            && self.now.in_a_type
            && self.find_text(t, |it| !names(self.tree[it])).is_none()
        {
            self.lifts.calls_that_wait.push((g, t, None));
        }
        self.may_wait(cx, t, out)
    }

    /// `copies`: also in a term that is read more than once.
    fn at_the_end(&self, cx: Cx, copies: bool) -> Option<AtTheEnd> {
        let here = self.ambient(cx);
        let declares = |it| matches!(it, DeclKind::Data { .. } | DeclKind::Record { .. });
        Some(match () {
            _ if self.now.in_a_branch => AtTheEnd::Refused(ReadAgain::OnEachSide, false),
            _ if copies && self.first_branch(cx).is_some() => {
                AtTheEnd::Refused(ReadAgain::OnEachSide, true)
            }
            // (the body of a `where` function is a text of its own in each copy)
            _ if copies && here.case != here.case_outside => {
                AtTheEnd::Refused(ReadAgain::InEachCase, true)
            }
            _ if copies && here.case != 0 && here.declared_type => {
                AtTheEnd::Refused(ReadAgain::InEachCase, true)
            }
            _ if here.header != 0 || declares(self.tree[here.decl].kind) => AtTheEnd::Speaks,
            _ => return None,
        })
    }

    fn ends_with_its_type(&mut self, t: TmId, out: Out, end: AtTheEnd) -> Res {
        let Some(View::Blank(g, _)) = out.val.some().map(|v| self.m.view(v)) else {
            return Ok(());
        };
        self.lifts.end_with_their_type.push((g, t, end));
        match self.lifts.unended.contains(&self.now.ends) {
            true => Ok(()),
            false => self.these_end(self.lifts.end_with_their_type.len() - 1, true),
        }
    }

    /// The text in hand waits: so do the calls and forms in it.
    pub fn waits_unread(&mut self, cx: Cx, out: Out) -> Res {
        let here = self.ambient(cx);
        let plain = matches!(self.tree[here.decl].kind, DeclKind::Function { .. });
        let Some(e) =
            (self.told.in_hand).filter(|_| !plain || here.header != 0 || self.now.in_a_type)
        else {
            return Ok(());
        };
        let read = |t| self.lifts.read_in_a_type.contains(&(t, self.now.ends));
        let call = self.find_text(e, |t| self.calls_a_tactic(t) && !read(t));
        let form = |t| matches!(self.tree[t], Text::Unfold(..)) && !read(t);
        let form = |t| form(t) && !self.lifts.forms.idle.contains(&t);
        match call.or_else(|| self.find_text(e, form)) {
            Some(t) => self.may_wait(cx, t, out),
            None => Ok(()),
        }
    }

    /// The blank or level stands for what a constructor or section, at `at`, does not say of its type.
    pub fn left_unsaid(&mut self, cx: Cx, on: On, (by, at): (Thing, Place)) {
        let here = self.ambient(cx);
        let again = match self.at_the_end(cx, true) {
            _ if !self.now.in_a_type => return,
            Some(AtTheEnd::Refused(again, _)) => Some(again),
            _ => (here.again != 0 || here.header != 0).then_some(ReadAgain::ForEachName),
        };
        self.lifts.unsaid.push((on, by, at, again));
    }

    /// Each reading of the text could be told another.
    pub fn still_unsaid(&mut self, since: Mark) -> Res {
        match self.first_unsaid(since, false) {
            Some(it) => Err(self.is_unsaid(it)),
            None => Ok(()),
        }
    }

    /// Its place in the list, and what is open in it; unless `all` count, where the text is known to be read again.
    fn first_unsaid(&mut self, since: Mark, all: bool) -> Option<(usize, On)> {
        let older = |it: &(On, _, _, _)| self.born_before(since, it.0);
        let from = (self.lifts.unsaid.iter().rposition(older)).map_or(0, |k| k + 1);
        (from..self.lifts.unsaid.len()).find_map(|k| {
            let ((on, .., again), mut open) = (self.lifts.unsaid[k], Vec::new());
            match on {
                _ if self.sketch || !all && again.is_none() => {}
                On::Blank(b) if self.role(b) == Blanks::Dropped => {}
                On::Blank(b) if let Some(v) = self.m.solution(b) => {
                    self.open_in_value(v, &mut open)
                }
                On::Level(p) => {
                    let l = self.m.level_param(p);
                    self.open_of_level(l, &mut open);
                }
                _ => open.push(on),
            }
            Some((
                k,
                open.into_iter().find(|&it| !self.born_before(since, it))?,
            ))
        })
    }

    fn is_unsaid(&self, (k, open): (usize, On)) -> Finding {
        let (_, by, at, again) = self.lifts.unsaid[k];
        NotYetSupported::ReadAgainWhileOpen {
            tactic: Some(by),
            open: crate::told::meta(open),
            again: again.unwrap_or(ReadAgain::ForEachName),
        }
        .at(at)
    }

    /// Reads a type with nothing around it, or a text that is read more than once.
    pub fn until_it_ends<T>(&mut self, read: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        self.until_these_end(true, read)
    }

    /// The same of a case: what is read once waits as long as the type around it is read.
    pub fn until_the_case_ends<T>(
        &mut self,
        a_copy: bool,
        read: impl FnOnce(&mut Self) -> Res<T>,
    ) -> Res<T> {
        let goes_on = self.lifts.unended.contains(&self.now.ends);
        match goes_on && self.now.in_a_type && !a_copy {
            true => read(self),
            false => self.until_these_end(!goes_on, read),
        }
    }

    fn until_these_end<T>(&mut self, all: bool, read: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        let (mark, lifts) = (self.mark(), &mut self.lifts);
        let (from, depth) = (lifts.end_with_their_type.len(), lifts.unended.len());
        lifts.begun += 1;
        lifts.unended.push(lifts.begun);
        let outer = std::mem::replace(&mut self.now.ends, lifts.begun);
        let found = read(self);
        self.now.ends = outer;
        self.lifts.unended.truncate(depth);
        let found = found?;
        if self.lifts.end_with_their_type.len() > from {
            self.settle()?;
        }
        let speaks = |it: &(_, _, AtTheEnd)| matches!(it.2, AtTheEnd::Speaks);
        let these = &self.lifts.end_with_their_type[from..];
        let form =
            |it: &(_, TmId, _)| matches!(self.tree[it.1], Text::Unfold(..)) && self.is_open(it.0);
        // (what waits by choice in a form's text speaks before the form)
        if all && these.iter().all(speaks) && these.iter().any(form) {
            self.horizon(mark, Ends::TheText)?;
        }
        let these = &mut self.lifts.end_with_their_type;
        let later = Vec::from_iter(these.extract_if(from.., |it| !all && speaks(it)));
        self.these_end(from, true)?;
        self.lifts.end_with_their_type.extend(later);
        self.still_unsaid(mark).map(|()| found)
    }

    /// Unless `all` do, only those that end inside a `let`, form or check too.
    pub fn these_end(&mut self, from: usize, all: bool) -> Res {
        if self.lifts.end_with_their_type.len() <= from {
            return Ok(());
        }
        self.settle()?;
        let soon = |it| matches!(it, AtTheEnd::Refused(_, true));
        let ends = |it: &mut (_, _, AtTheEnd)| all || soon(it.2);
        let ended = self.lifts.end_with_their_type.extract_if(from.., ends);
        for (g, t, end) in Vec::from_iter(ended) {
            let on = self.cause_of(On::Blank(g));
            let waits = self.is_open(g) && self.role(g) == Blanks::StandIn;
            match end {
                _ if !waits || self.has_a_hole(t) || self.sketch && self.is_left_to_a_hole(on) => {}
                AtTheEnd::Refused(again, _) if !self.tells_its_type(g) => {
                    return Err(self.read_again_while_open(t, on, again));
                }
                _ => self.its_last_word(g, Ending::Text)?,
            }
        }
        Ok(())
    }

    /// Where a text is read whose first reading does not serve: one that makes a term is refused, since two readings may make two. What
    /// has been bound since is in the contexts of blanks alone.
    pub fn once_more(&mut self, cx: Cx, first: Option<First>) -> Res<Cx> {
        let Some(first) = first else {
            return Ok(cx);
        };
        if let Some(it) = first.unsaid {
            return Err(self.is_unsaid(it));
        }
        if let (Some(t), Some(open)) = (self.makes_a_term(first.text), first.open) {
            return Err(self.read_again_while_open(t, open, ReadAgain::ForEachName));
        }
        (self.lifts.forms.again).push((first, cx.depth() - first.cx.depth()));
        let (again, instances) = (
            self.lifts.forms.again.len() as u32,
            self.ambient(first.cx).instances,
        );
        Ok(self.with_ambient(cx, |it| (it.again, it.instances) = (again, instances)))
    }

    /// An `unfold … in` stands around, or one has been lifted.
    pub fn is_beside_a_form(&self, cx: Cx) -> bool {
        self.ambient(cx).in_a_form && self.group_holds(crate::text::UNFOLD)
            || self.lifts.forms.how_many() > 0
    }

    /// The shared texts around that are read once more, the innermost first, one for each name before, with how far out that began.
    pub fn copies(&self, cx: Cx, since: u32) -> impl Iterator<Item = (TmId, u32)> {
        let row =
            move |at: u32| Some(self.lifts.forms.again[(at > since).then(|| at - 1)? as usize]);
        let out = move |it: &(First, u32)| row(self.ambient(it.0.cx).again);
        std::iter::successors(row(self.ambient(cx).again), out)
            .map(move |(first, _)| (first.text, cx.depth() - first.cx.depth()))
    }

    /// The text beneath is the copy of its clause for these constructors, each with its whole place.
    pub fn in_a_case(&mut self, cx: Cx, covers: Vec<u32>) -> Cx {
        if covers.is_empty() {
            return cx;
        }
        let (around, all) = (self.ambient(cx).case, &mut self.lifts.forms.cases);
        let next = all.len() as u32 + 1;
        let case = *all.entry((around, covers)).or_insert(next);
        self.with_ambient(cx, |it| it.case = case)
    }

    /// The text beneath is in no term, so its readings have nothing to agree on.
    pub fn in_no_case(&mut self, cx: Cx) -> Cx {
        let own = self.lifts.forms.cases.len() as u32;
        self.in_a_case(cx, vec![own])
    }

    /// The readings in earlier branches of the faces around, each on the face where it meets this one (s4 §4.15).
    fn met_in_other_branches(&mut self, cx: Cx, e: TmId, ty: Val) -> Res<Vec<[Tm; 2]>> {
        let Some(since) = self.first_branch(cx) else {
            return Ok(Vec::new());
        };
        let (mut all, here) = (
            Vec::new(),
            Vec::from_iter(self.assumed(cx).map(|it| it.clause)),
        );
        // (a reading that went into no term bounds none)
        let gone = |t| matches!(self.m.node(t), Node::Blank(b) if self.role(b) == Blanks::Dropped);
        let stands = |it: &(_, _, Tm)| it.0 == e && !gone(it.2);
        for (_, was, tm) in Vec::from_iter(self.lifts.forms.read.iter().copied().filter(stands)) {
            let (its, own) = (self.ambient(was), self.ambient(cx));
            if its.assumed < since || its.case != own.case {
                continue;
            }
            let mut phi = Val::TOP;
            for it in Vec::from_iter(self.assumed(was)) {
                let clause = self.m.clause(it.clause);
                phi = self.m.cof_and(phi, clause);
            }
            phi = here.iter().rev().fold(phi, |phi, &s| self.m.subst(phi, s));
            // (what is not lifted beside a hole joins nothing)
            let open = self
                .m
                .first_in_term(tm)
                .map(|it| it.map_or_else(On::Level, On::Blank));
            if self.branches(phi).is_empty() || open.is_some_and(|on| self.hangs_on_a_hole(on)) {
                continue;
            }
            // (which constant bounds which goes by the text's order)
            let branches = |cx| Vec::from_iter(self.assumed(cx).map(|it| it.branch));
            let before = branches(was).iter().rev().lt(branches(cx).iter().rev());
            let alike = was.depth() == cx.depth() && self.named_alike(was, cx);
            if !(before && alike) || self.is_subtype(ty) || self.partial(ty).is_some() {
                return Err(NotYetSupported::UnfoldInReadMoreThanOnce.at(self.tree.at(e)));
            }
            all.push([self.quote(cx, phi), tm]);
        }
        Ok(all)
    }

    /// The type at which the constant is made: a subtype, if it has faces.
    fn bounded_by(&mut self, ty: Tm, faces: &[[Tm; 2]]) -> Tm {
        let Some(beta) = faces
            .iter()
            .map(|it| it[0])
            .reduce(|a, b| self.mk(Node::Or(a, b)))
        else {
            return ty;
        };
        let parts = self.mk(Node::Sys(faces));
        self.mk(Node::Sub(ty, beta, parts))
    }

    pub fn check_unfold(
        &mut self,
        cx: Cx,
        e: TmId,
        names: List<syntax::Named>,
        body: TmId,
        goal: Goal,
    ) -> Res<Out> {
        let psi = self.opened_by(cx, e, names)?;
        if psi.is_empty() {
            return self.check(cx, body, goal);
        }
        if let Some((out, ty)) = self.as_first_read(cx, e)? {
            let out = self.meet(cx, e, out, ty, goal)?;
            let inner = self.in_a_form(cx, &psi);
            let inner = self.outside_the_clause(inner);
            let ty = self.quote(cx, goal.ty);
            let (ty, want, faces) = (self.eval(inner, ty), true, 0);
            let again = self.check(
                inner,
                body,
                Goal {
                    ty,
                    want,
                    faces,
                    ..goal
                },
            )?;
            return self.hold_to_its_unfolding(inner, e, out, again.val, Some(ty));
        }
        let (ty, base) = (self.quote(cx, goal.ty), self.m.open(goal.ty));
        let faces = if self.is_subtype(base) || self.partial(base).is_some() {
            Vec::new()
        } else {
            self.carried(goal.faces)
        };
        let mut faces =
            Vec::from_iter((faces.into_iter()).map(|it| [it[0], it[1]].map(|v| self.quote(cx, v))));
        let carried = faces.len();
        faces.extend(self.met_in_other_branches(cx, e, base)?);
        let ty = self.bounded_by(ty, &faces);
        let inner = self.in_a_form(cx, &psi);
        let inner = self.outside_the_clause(inner);
        let inside = Goal {
            ty: self.eval(inner, ty),
            want: false,
            faces: 0,
            ..goal
        };
        let since = self.lifts.forms.served.len();
        // (with no hole in reach and no call to be refused the kernel checks it as it is lifted, also in a sketch)
        let bars = |t| matches!(self.tree[t], Text::Hole { .. } | Text::Call(_));
        let leaves = self.leaves || self.nothing_open() && self.find_text(body, bars).is_none();
        let outer = std::mem::replace(&mut self.leaves, leaves);
        let read = match leaves {
            true => self.unread(|el| el.check(inner, body, inside)),
            false => self.check(
                inner,
                body,
                Goal {
                    want: true,
                    ..inside
                },
            ),
        };
        self.leaves = outer;
        let tm = read?.tm;
        // (another branch may have been read meanwhile, for what waited)
        if carried + self.met_in_other_branches(cx, e, base)?.len() > faces.len() {
            return Err(NotYetSupported::UnfoldInReadMoreThanOnce.at(self.tree.at(e)));
        }
        self.form_is_read(cx, e, (psi, ty, tm, !faces.is_empty()), goal.ty, since)
    }

    /// In a type's place.
    pub fn unfold_type(
        &mut self,
        cx: Cx,
        e: TmId,
        names: List<syntax::Named>,
        body: TmId,
    ) -> Res<(Out, Sort)> {
        let psi = self.opened_by(cx, e, names)?;
        let mut inner = self.in_a_form(cx, &psi);
        if !psi.is_empty() {
            inner = self.outside_the_clause(inner);
        }
        let taken = if psi.is_empty() {
            None
        } else {
            self.as_first_read(cx, e)?
        };
        let since = self.lifts.forms.served.len();
        let outer = (self.now.inside, self.now.branch.take());
        self.now.inside |= taken.is_none();
        let read = self.ty(inner, body, taken.is_some());
        (self.now.inside, self.now.branch) = outer;
        let (out, sort) = read?;
        if let Some((first, _)) = taken {
            let out = self.hold_to_its_unfolding(inner, e, first, out.val, None)?;
            return Ok((out, sort));
        }
        match sort {
            _ if psi.is_empty() => Ok((out, sort)),
            Sort::Kan(l) => {
                let (ty, universe) = (self.mk(Node::Type(l)), self.m.universe_at(l));
                let faces = self.met_in_other_branches(cx, e, universe)?;
                let (ty, bounded) = (self.bounded_by(ty, &faces), !faces.is_empty());
                let tm = if bounded {
                    self.mk(Node::InS(out.tm))
                } else {
                    out.tm
                };
                Ok((
                    self.form_is_read(cx, e, (psi, ty, tm, bounded), universe, since)?,
                    sort,
                ))
            }
            _ => Err(ExpectedType::UnfoldInOfNoType {
                sort: binder_sort(sort),
            }
            .at(self.tree.at(e))),
        }
    }

    /// The constant of the first reading equals, where it unfolds, what the second reading has made of the text.
    fn hold_to_its_unfolding(
        &mut self,
        cx: Cx,
        e: TmId,
        out: Out,
        again: Val,
        ty: Option<Val>,
    ) -> Res<Out> {
        let at = self.tree.at(e);
        let no = move |_: &mut El, _| {
            Finding::internal(
                at,
                "an `unfold … in` was read as another term the second time",
            )
        };
        let (first, late) = (self.eval(cx, out.tm), Late::Says(Rc::new(no)));
        self.same(Site::new(cx, at, late), ty, [first, again], false, no)?;
        Ok(out)
    }

    /// The forms of a text are numbered as they are written when the first is read, less those known by then to open nothing; later
    /// readings follow.
    fn number_of_form(&mut self, e: TmId) -> u32 {
        let tree = self.tree;
        let texts = (0..tree.decls()).flat_map(|d| match tree[DeclId::new(d)].kind {
            DeclKind::Function { ty, clauses } => {
                Vec::from_iter(tree[clauses].iter().map(|c| c.body).chain([ty]))
            }
            _ => Vec::new(),
        });
        let (forms, mut all) = (&mut self.lifts.forms, vec![e]);
        if !forms.numbers.iter().any(|it| it.0 == e) {
            let mut seen = vec![false; tree.tms()];
            let of = |text| {
                let mut all = Vec::new();
                tree.parts_first_in(text, &mut seen, |t| {
                    all.extend(matches!(tree[t], Text::Unfold(..)).then_some(t))
                });
                all
            };
            all = (texts.map(of).find(|it| it.contains(&e))).unwrap_or(all);
            all.retain(|&t| t == e || !forms.idle.contains(&t));
        }
        let free = |it: &(TmId, bool)| *it == (e, false);
        if !forms.numbers.iter().any(free) {
            forms.numbers.extend(all.into_iter().map(|t| (t, false)));
        }
        let k = forms.numbers.iter().position(free).expect("a number");
        forms.numbers[k].1 = true;
        forms.taken.push(k);
        k as u32 + 1
    }

    fn form_is_read(
        &mut self,
        cx: Cx,
        e: TmId,
        (psi, ty, tm, bounded): (Vec<SymId>, Tm, Tm, bool),
        goal: Val,
        since: usize,
    ) -> Res<Out> {
        let (at, inner) = (self.tree.at(e), self.unfolding(cx, &psi));
        let form = Form {
            psi,
            ty,
            tm,
            bounded,
            text: e,
            parameters: Vec::new(),
            lets: Vec::new(),
            since,
        };
        let open = move |el: &mut El| match el.nothing_open() {
            true => None,
            false => match el.closing(inner, &[], &[ty, tm], false) {
                Err(Unclosed::Open(on)) if !matches!(on, On::Blank(b) if el.role(b) == Blanks::Hole) => {
                    Some(on)
                }
                _ => None,
            },
        };
        let lift = move |el: &mut El, when| {
            let last = when == When::Last;
            let ended = last && el.has_ended_before(cx, e) && !el.has_a_hole(e);
            let owed = last && el.holds_a_call_with_no_term(&[ty, tm]);
            let open = el.lacks_a_term(tm) || el.m.first_in_term(ty).is_some();
            match owed && !(ended && open) {
                true => el.owe_term(inner, [tm, ty], at, true),
                false if ended => {
                    let waits = !el.sketch && el.waits_for_no_call(e, &[ty, tm]);
                    el.leave_undone(cx, e, waits)?
                }
                false => return el.lift_form(cx, form, goal),
            }
            Ok(el.for_no_term(cx, e, goal))
        };
        let until = Until::Asked(Box::new(open));
        let out = self.wait(cx, goal, at, until, Speaks::RefusesLast, lift)?;
        self.was_read(cx, e, out)?;
        if let Some(View::Blank(g, _)) = out.val.some().map(|v| self.m.view(v)) {
            self.lifts.forms_that_wait.push((g, [ty, tm]));
        }
        self.lifts.forms.read.push((e, cx, out.tm));
        self.became_at_a_leaf(cx, e, out.tm, goal);
        Ok(out)
    }

    fn under_symbols(&mut self, symbols: &[SymId], t: Tm, lam: bool) -> Tm {
        symbols.iter().rev().fold(t, |t, &p| {
            let phi = self.mk(Node::Sym(p));
            let proofs = self.mk(Node::PrfSort(phi));
            match lam {
                true => self.m.out().lam(Name(0), Binder::Proof(phi), t),
                false => {
                    let x = self.m.name("ψ");
                    self.m.out().pi(x, proofs, t)
                }
            }
        })
    }

    /// The record value or tuple that the body is, beneath λs and `let`s that take nothing apart, if its fields may hold forms only by having one element at most.
    fn value_with_strict_fields(&mut self) -> Option<TmId> {
        // (a signature is read before the group is known to be a sketch)
        if self.sketch {
            return None;
        }
        if let Some(known) = self.lifts.forms.strict {
            return known;
        }
        let (tree, root) = (self.tree, &self.tree[self.tree.root()]);
        let listed = self.looks.refusal_for_a_form().map(|it| it.1);
        let owed = listed.is_some_and(|all| all.iter().all(|&g| self.others_unfold(&[g])))
            && !(root.private || self.looks.is_built())
            && !self.has_a_hole_on_its_line(tree.root());
        *self.lifts.forms.strict.get_or_insert_with(|| {
            let DeclKind::Function { clauses, .. } = root.kind else {
                return None;
            };
            let [clause] = &tree[clauses] else {
                return None;
            };
            let plain = |it: &ArgPat| match *it {
                ArgPat::Explicit(p) | ArgPat::Named(_, p) => takes_nothing_apart(tree, p),
                ArgPat::PassedOver { .. } => false,
            };
            (owed && clause.pats.is_none_or(|all| tree[all].iter().all(plain))).then_some(())?;
            let mut t = clause.body;
            while let Some(on) = beneath_plain_binders(tree, t) {
                t = on;
            }
            Some(t)
        })
    }

    /// Notes at that value which variables lie around it.
    pub fn at_a_value(&mut self, cx: Cx, e: TmId) -> Cx {
        if self.value_with_strict_fields() != Some(e) {
            return cx;
        }
        let kinds = (0..).zip(self.m.entries_at(cx.k, 0..cx.depth()));
        let its =
            |it: &(u32, Entry)| it.1 == Entry::Var && !self.recursion_around(cx).contains(&it.0);
        let levels = Vec::from_iter(kinds.filter(its).map(|it| it.0));
        self.lifts.forms.parameters.push(levels);
        let number = self.lifts.forms.parameters.len() as u32;
        self.with_ambient(cx, |it| it.parameters = number)
    }

    /// The variables around that value which `c` lacks, if the form is written as one of its fields and has one element at most. Every way to a field passes them, so
    /// a form that stands without this lacks none.
    fn parameters_of_a_field(&mut self, cx: Cx, form: &Form, c: &Closing) -> Vec<u32> {
        let noted = (self.ambient(cx).parameters as usize).checked_sub(1);
        let noted = noted.iter().flat_map(|&k| &self.lifts.forms.parameters[k]);
        let lacks = Vec::from_iter(noted.copied().filter(|&l| !c.keeps(l)));
        let value = self
            .value_with_strict_fields()
            .filter(|_| !lacks.is_empty());
        let (tree, mut todo) = (self.tree, Vec::from_iter(value));
        while let Some(t) = todo.pop() {
            match tree[t] {
                _ if t == form.text => {
                    let ty = self.eval(cx, form.ty);
                    return match self.m.is_read(cx.depth(), ty) {
                        Reads::One | Reads::AtMostOne => lacks,
                        _ => Vec::new(),
                    };
                }
                Text::Tuple(all) => todo.extend(&tree[all]),
                Text::RecordLit(all) | Text::RecordUpdate(_, all) => {
                    todo.extend(tree[all].iter().map(|it| it.1));
                }
                _ => todo.extend(beneath_plain_binders(tree, t)),
            }
        }
        Vec::new()
    }

    /// The constant's arguments (s4 §4.15): what the term names as it is written, with `where` functions written out, and what its
    /// solutions, its type and the types and values of those entries name when they are computed.
    fn support(
        &mut self,
        [cx, inner]: [Cx; 2],
        form: &mut Form,
        (at, closed): (Place, bool),
    ) -> Res<Result<Closing, Unclosed>> {
        self.lifts.for_a_form = true;
        let tm = self.with_computed_solutions(inner, form.tm, true);
        self.lifts.for_a_form = false;
        if self.names_a_helper(tm) {
            // (the arguments of helpers are asked about as they are written, before they are put in)
            let owed = self.owed_so_far();
            self.owe_term(inner, [tm, form.ty], at, false);
            self.ask_dropped_from(owed + usize::from(!closed))?;
        }
        self.lifts.for_a_form = true;
        let (plain, goal) = (self.without_helpers(tm), self.eval(cx, form.ty));
        let ty = self.computed_reading(cx.k, goal, Val::NONE);
        let lets = form.lets.clone();
        let variables = |l| lets.contains(&l);
        let found = ty.and_then(|ty| {
            let mut terms = vec![ty, plain];
            let c = self.closing_with(cx, &[], &terms, (false, true), &variables, &[])?;
            form.parameters = self.parameters_of_a_field(cx, form, &c);
            if form.parameters.is_empty() {
                return Ok(c);
            }
            terms.extend((form.parameters.iter()).map(|&l| self.m.out().var(cx.index(l))));
            let wider = self.closing_with(cx, &[], &terms, (false, true), &variables, &[]);
            // (if the type of one is still open, the seal refuses the form)
            Ok(wider.unwrap_or(c))
        });
        self.lifts.for_a_form = false;
        Ok(found)
    }

    /// Of an `abbrev` of the blocks around that has no twin, though it is short enough as a graph: the parameters that it uses.
    fn used_by_a_shorthand(&mut self, g: Item) -> Option<Vec<usize>> {
        let row = self.looks.row(g);
        let Kernel::Def(wire) = row.kernel else {
            return None;
        };
        let shared = row.shared_with(&self.looks.around().blocks)?.1;
        let written = row.kind == Kind::Def && Made::Generated.above(&row.name).is_none();
        (shared > 0 && shared == row.block_params() && !row.axiom && written).then_some(())?;
        let d = self.m.def_id(wire);
        let (ty, body) = (
            self.m.type_text(d),
            self.m.body_text(d, antt_values::Held::NONE)?,
        );
        (self.m.terms.lams(body).0 >= shared).then_some(())?;
        let (n, own) = (shared as usize, self.beneath(body, shared as usize).1);
        let short = self.is_shorthand(own, &mut { SHORTHAND }, Some(&mut Set::default()));
        let hides =
            |el: &mut Self| !row.private && el.names_what_is_hidden(own, &mut Set::default());
        let used =
            (short && !self.is_short(own) && !hides(self)).then(|| self.uses_of(n, ty, body))?;
        Some((0..n).filter(|&k| used[k]).collect())
    }

    /// What is inferred is made of the goal and of the types and values of what the text names or a look-up may take, so the constant takes
    /// no variable beyond those. One that does was spelled into what was inferred.
    fn idle_argument(&mut self, cx: Cx, form: &Form, c: &Closing) -> Option<u32> {
        self.beyond(cx, form, c, false)?;
        self.beyond(cx, form, c, true)
    }

    /// `chosen`: what look-ups and calls have taken counts too.
    fn beyond(&mut self, cx: Cx, form: &Form, c: &Closing, chosen: bool) -> Option<u32> {
        let (tree, mut names, mut helpers) = (self.tree, Vec::new(), Set::default());
        let (mut texts, mut found, mut any) = (vec![form.text], Vec::new(), false);
        // (a look-up takes what its term names; one in another context may have taken any candidate)
        for k in 0..self.lifts.forms.found.len() * usize::from(chosen) {
            let (there, tm) = self.lifts.forms.found[k];
            let (tm, inside) = (self.m.zonk(there.k, tm), self.m.is_made_from(there.k, cx.k));
            for l in self.free_in(tm).into_iter().map(|x| there.depth() - 1 - x) {
                match self.m.is_made_from(cx.k, self.m.outer(there.k, l + 1)) {
                    true => found.push(l),
                    false => any |= !inside,
                }
            }
        }
        if any {
            texts.extend(self.instances_by_name(cx));
        }
        // (a `where` function counts as its text)
        while let Some(text) = texts.pop() {
            let from = names.len();
            tree.walk(text, |t| {
                let live = t == text || !self.never_holds(t);
                names.extend(live.then_some(t));
                live
            });
            for &t in &names[from..] {
                if let Text::Where(d) = tree[t]
                    && let DeclKind::Function { ty, clauses } = tree[d].kind
                    && helpers.insert(d)
                {
                    texts.extend(tree[clauses].iter().map(|it| it.body).chain([ty]));
                }
            }
        }
        let hole = |&t: &TmId| matches!(tree[t], Text::Hole { .. }) && self.was_met(t);
        (!names.iter().any(hole)).then_some(())?;
        let call = |t: &&TmId| chosen && matches!(tree[**t], Text::Call(_));
        let written = Set::from_iter(names.iter().filter(call));
        let here = |it: &&(TmId, Cx, Tm, Val)| written.contains(&it.0);
        let calls = Vec::from_iter(self.lifts.forms.calls.iter().filter(here).copied());
        let (mut terms, mut shared) = (vec![c.terms[0]], 0);
        let var = |el: &mut Self, l| el.m.out().var(cx.index(l));
        terms.extend(form.parameters.iter().map(|&l| var(self, l)));
        let params = tree[tree.blocks].iter().flat_map(|b| &tree[b.params]);
        let all = params.map(|it| it.vars.len() as u32).sum();
        let around = &self.looks.around().blocks;
        let takes = |el: &Self, g| el.looks.row(g).shared_with(around).unwrap_or_default().1;
        let mut vars = Vec::new();
        for t in names {
            match tree[t] {
                Text::Var(x) => vars.push(x),
                Text::Prf(it) | Text::Cof(it) => variables_of(tree, it, &mut vars),
                Text::Ext(_, _, faces) | Text::Sub(_, faces) | Text::Sys(faces) => {
                    (tree[faces].iter()).for_each(|it| variables_of(tree, it.cof, &mut vars));
                }
                Text::Hcom { tubes, .. } | Text::Com { tubes, .. } => {
                    (tree[tubes].iter()).for_each(|it| variables_of(tree, it.cof, &mut vars));
                }
                Text::Global(g, by)
                    if by.steps.is_empty()
                        && let Some(kept) =
                            (self.kept_by_its_twin(g)).or_else(|| self.used_by_a_shorthand(g)) =>
                {
                    for k in kept {
                        terms.push(self.block_parameter(cx, k, Place::default()).ok()?.0.tm);
                    }
                }
                Text::Global(g, by)
                | Text::Derived {
                    sort: g,
                    passes: by,
                    ..
                } if by.steps.is_empty() => {
                    shared = shared.max(takes(self, g));
                }
                Text::Con(cons) => {
                    for &g in &tree[cons] {
                        let row = self.looks.row(g);
                        if let Kind::Con { sort } = row.kind
                            && takes(self, sort) > shared
                            && (cons.len() == 1
                                || self.holds_the_constructor(c.terms[1], row.kernel))
                        {
                            shared = takes(self, sort);
                        }
                    }
                }
                Text::Global(..) | Text::Derived { .. } | Text::Sibling(_) | Text::OwnCon(..) => {
                    shared = all;
                }
                _ => {}
            }
        }
        for x in vars {
            let mut named = self.named(cx, x);
            while let Some(Named::Subject(case)) = named {
                named = Some(self.matches.outside(case));
            }
            match named {
                Some(Named::Level(l)) => terms.push(var(self, l)),
                Some(it) if let Some(both) = it.written(self.m, cx.k) => {
                    terms.extend(both.map(|it| self.m.weaken(it, cx.k)));
                }
                _ => {}
            }
        }
        for k in 0..shared as usize {
            terms.push(self.block_parameter(cx, k, Place::default()).ok()?.0.tm);
        }
        // (the faces of the goal are entered as they are written)
        let goal = self.m.zonk(cx.k, form.ty);
        let faces = self.free_in(goal).into_iter().map(|x| cx.depth() - 1 - x);
        let faces = faces.filter(|&l| matches!(self.m.entry_at(cx.k, l), Entry::Dim | Entry::Cof));
        let taken = self.candidate_levels(cx).take_while(|_| any);
        let taken = taken.filter(|&l| c.keeps(l) || self.m.entry_at(cx.k, l) == Entry::Let);
        for l in Vec::from_iter(faces.chain(taken).chain(found)) {
            terms.push(var(self, l));
        }
        // (a call takes what its term names; where others read it, or the form is data, when that is computed)
        let read = calls.is_empty() || !self.is_in_a_shut_body(cx) || {
            let inner = self.unfolding(cx, &form.psi);
            let whole = self.eval(inner, goal);
            let data = |m: &mut _| crate::is_plainly_data(m, inner.k, whole);
            self.m.within(1 << 16, data).unwrap_or(true)
        };
        for (_, there, tm, ty) in calls {
            let mut computed = self.m.zonk(there.k, tm);
            if read {
                let value = self.eval(there, computed);
                computed = self.computed_reading(there.k, value, ty).ok()?;
            }
            for l in self
                .free_in(computed)
                .into_iter()
                .map(|x| there.depth() - 1 - x)
            {
                if self.m.is_made_from(cx.k, self.m.outer(there.k, l + 1)) {
                    terms.push(var(self, l));
                }
            }
        }
        self.lifts.for_a_form = true;
        let most = self.closing_with(cx, &[], &terms, (false, true), &|_| false, &[]);
        self.lifts.for_a_form = false;
        let most = most.ok()?;
        let mut idle = c.levels().into_iter().filter(|&l| !most.keeps(l));
        idle.find(|&l| {
            matches!(
                self.m.entry_at(cx.k, l),
                Entry::Var | Entry::Dim | Entry::Cof
            )
        })
    }

    pub fn note_a_call(&mut self, cx: Cx, e: TmId, tm: Tm, ty: Val) {
        if self.infers_by_value(cx) && self.group_holds(crate::text::UNFOLD) {
            self.lifts.forms.calls.push((e, cx, tm, ty));
        }
    }

    pub fn note_a_served_call(&mut self, cx: Cx, e: TmId, served: Tm) {
        // (outside a form it may stand in the value of a `let` that a form names)
        if self.group_holds(crate::text::UNFOLD) {
            self.lifts.forms.served.push((e, cx, served));
        }
    }

    pub fn note_a_look_up(&mut self, cx: Cx, tm: Tm) {
        if self.infers_by_value(cx) && self.group_holds(crate::text::UNFOLD) {
            self.lifts.forms.found.push((cx, tm));
        }
    }

    fn holds_the_constructor(&mut self, t: Tm, it: Kernel) -> bool {
        let Kernel::Con(it) = it else {
            return true;
        };
        let it = self.m.con_id(it.data, it.con);
        let is = |node: Node| matches!(node, Node::Con(c, _) | Node::PathCon(c, _) if c == it);
        antt_values::data::any_node(self.m.terms, t, &mut Set::default(), is)
    }

    /// The terms hold a hole, or what is open in them is left to one.
    fn beside_a_hole(&mut self, on: On, terms: [Tm; 2]) -> bool {
        let mut all = Vec::new();
        terms.into_iter().for_each(|t| self.all_open(t, &mut all));
        all.into_iter().any(|it| self.hangs_on_a_hole(it)) || self.is_left_to_a_hole(on)
    }

    pub fn forms_lifted(&self) -> usize {
        self.lifts.forms.constants.len()
    }

    /// After so many, one that stands in the text.
    pub fn has_lifted_a_form(&self, since: usize, e: TmId) -> bool {
        let mut all = self.lifts.forms.constants[since..].iter();
        all.any(|it| self.find_text(e, |t| t == it.1).is_some())
    }

    fn lift_form(&mut self, cx: Cx, as_read: Form, goal: Val) -> Res<Out> {
        let (at, owed) = (self.tree.at(as_read.text), self.owed_so_far());
        // (`within` extends `cx` by a variable for each recursive call's result that the form is lifted over, and by the `let`s that are
        // bound again after them)
        let (mut within, mut form, mut calls) = (cx, as_read.clone(), Vec::new());
        let (mut ways, mut tried) = (
            [Over::Results, Over::Functions, Over::FunctionsAndLets].into_iter(),
            None,
        );
        let mut refused = None;
        let mut c = loop {
            let inner = self.unfolding(within, &form.psi);
            let c = match self.closing(inner, &[], &[form.ty, form.tm], false) {
                Err(Unclosed::Open(on)) => Err(Unclosed::Open(on)),
                it => match self.support([within, inner], &mut form, (at, it.is_ok())) {
                    // (over the results the text may be ill typed, and not in the next way)
                    Err(no) if tried.is_some() && crate::drive::blames_the_text(&no) => {
                        refused = refused.or(Some(no));
                        Ok(None)
                    }
                    it => it?.map(Some),
                },
            };
            match c {
                Ok(Some(c))
                    if !self.recursion_around(within).iter().any(|&l| c.keeps(l))
                        && (tried.is_none() || self.holds_over_its_calls(inner, &c)) =>
                {
                    break c;
                }
                Err(Unclosed::Open(on))
                    if self.sketch && self.beside_a_hole(on, [form.ty, form.tm]) =>
                {
                    return Ok(self.blank(cx, goal, at, BlankOrigin::Hole, Blanks::Hole).1);
                }
                Err(Unclosed::Open(on)) => {
                    let mentions = crate::told::meta(on);
                    return Err(CannotInfer::UnfoldInMentionsSomethingOpen { mentions }.at(at));
                }
                Ok(_) => {
                    // (what a way that has failed leaves to be asked is about no term of the next one)
                    let kept = *tried.get_or_insert(self.owed_so_far());
                    self.forget_owed_from(kept);
                    let over = ways.find_map(|how| self.over_recursive_calls(cx, &as_read, how));
                    let no = || NotYetSupported::UnfoldInUsesARecursiveCall.at(at);
                    (within, form, calls) =
                        over.ok_or_else(|| refused.take().unwrap_or_else(no))?;
                }
                Err(_) => return Err(NotYetSupported::UnfoldInUsesARecursiveCall.at(at)),
            }
        };
        let inner = self.unfolding(within, &form.psi);
        // (the text names each call whose result the constant takes, and each `let` that is bound again after them)
        let results = cx.depth()..cx.depth() + calls.len() as u32;
        form.parameters.extend(results);
        self.ask_dropped_from(owed)?;
        let (outside, inside, star) = (
            self.symbols(within),
            self.symbols(inner),
            self.mk(Node::Star),
        );
        let (ty, mut tm) = (self.pi_over(&c, c.terms[0]), c.terms[1]);
        c.stands_in(inner);
        let call = |el: &mut Self, f, stars: usize| {
            let args = [&vec![star; stars], &c.args[..]].concat();
            el.m.out().app(f, &args)
        };
        let number = self.number_of_form(form.text);
        let whole = Made::Form(number).below(&self.decls.first);
        let of_a_let =
            |x| self.m.entry_at(within.k, within.depth() - 1 - x) == antt_values::Entry::Let;
        if !self.m.terms.children(tm).is_empty() || self.m.terms.var(tm).is_some_and(of_a_let) {
            let body = self.lam_over(&c, tm);
            let [ty, body] =
                [(ty, false), (body, true)].map(|(t, lam)| self.under_symbols(&inside, t, lam));
            let holder = self
                .put_own(
                    Role::HolderOfAForm,
                    &Made::Unfolding.below(&whole),
                    ty,
                    Body::Defined(body),
                    at,
                )?
                .1;
            tm = call(self, holder, inside.len());
        }
        // (the kernel has seen what is computed here)
        if let Some(l) = self.idle_argument(within, &form, &c) {
            let variable = self.named_at(within, l);
            return Err(NotYetSupported::UnfoldInTakesAnIdleVariable { variable }.at(at));
        }
        let tm = self.lam_over(&c, tm);
        let (ty, tm) = (
            self.under_symbols(&outside, ty, false),
            self.under_symbols(&outside, tm, true),
        );
        let psi = self.conjunction(&form.psi);
        let ty = self.mk(Node::Sub(ty, psi, tm));
        let constant = self.put_own(Role::Form, &whole, ty, Body::Sealed, at)?.1;
        self.lifts.forms.constants.push((constant, form.text));
        let mut tm = call(self, constant, outside.len());
        if !calls.is_empty() {
            // (each call's result is handed in as the call, served beside written, so the check of the clause meets it as a call)
            let (n, k) = (cx.depth(), within.depth());
            let given = |_: &mut _, l: u32| Some(calls[(l - n) as usize]);
            tm = (self.m.moved_by(tm, [k, n, n], &given)).expect("each variable has a term");
        }
        Ok(Out::term(if form.bounded {
            self.mk(Node::OutS(tm))
        } else {
            tm
        }))
    }

    /// The form over the results of the recursive calls in it (s4 §4.15): a context that extends `cx` by a variable for each, the form
    /// with each call put as its variable, and what the form hands in for them. [`Over::Results`]: a call that is served and names
    /// nothing bound inside the form is its own result. [`Over::Functions`]: calls that one hypothesis serves are a function's.
    /// A `let` of `cx` whose value holds a call is taken as a variable, or stands after them as a `let` ([`Over::FunctionsAndLets`]).
    /// None: there is nothing to lift it over.
    fn over_recursive_calls(
        &mut self,
        cx: Cx,
        form: &Form,
        how: Over,
    ) -> Option<(Cx, Form, Vec<Tm>)> {
        let (n, inner) = (cx.depth(), self.unfolding(cx, &form.psi));
        let recursion = self.recursion_around(cx).to_vec();
        let [ty, tm] = [form.ty, form.tm].map(|t| self.m.zonk(inner.k, t));
        if recursion.is_empty() || [ty, tm].iter().any(|&t| self.m.terms.hole(t)) {
            return None;
        }
        let again = matches!(how, Over::FunctionsAndLets);
        let mut lets = self.lets_that_hold_a_call(cx, &recursion, again);
        if again {
            lets = self.those_that_are_named(cx, lets, [ty, tm])?;
        }
        let levels = Vec::from_iter(lets.iter().map(|it| it.0));
        // (a call's type is the kernel's, outside the form: its result is handed in there)
        let (mut calls, mut generals) = (Vec::new(), None);
        match how {
            Over::Results => {
                let (mut all, mut seen) = (Vec::new(), Set::default());
                for t in [ty, tm] {
                    self.served_calls_in(t, [n, 0], &recursion, (&mut all, &mut seen));
                }
                for call in all {
                    calls.push((call, self.m.infer_in(cx.k, call).ok()?));
                }
            }
            Over::Functions | Over::FunctionsAndLets => {
                // (a `let`'s value was read before the form)
                let served = self
                    .lifts
                    .forms
                    .served
                    .get(if again { 0 } else { form.since }..);
                let served = served.unwrap_or_default().to_vec();
                let all = self.as_functions(cx, &served, if again { &levels } else { &[] });
                calls.extend(all.handed());
                generals = Some(all);
            }
        }
        if calls.is_empty() && lets.is_empty() {
            return None;
        }
        let (mut within, result) = (cx, self.m.name("result"));
        for &(_, ty) in &calls {
            within = self.bind(within, Called::Hint(result), ty).0;
        }
        let calls = Vec::from_iter(calls.into_iter().map(|it| it.0));
        let mut done = Map::default();
        let Some(generals) = &generals else {
            let [ty, tm] = [ty, tm].map(|t| self.over_calls(&calls, t, 0, &mut done));
            let (lets, form) = (levels, form.clone());
            return Some((
                within,
                Form {
                    ty,
                    tm,
                    lets,
                    ..form
                },
                calls,
            ));
        };
        let over = Calls {
            generals,
            depth: n,
            recursion: &recursion,
            lets: if again { &levels } else { &[] },
        };
        let (ty, tm) = (
            self.over_functions(&over, ty, 0, &mut done)?,
            self.over_functions(&over, tm, 0, &mut done)?,
        );
        if again {
            let from = within.depth() + lets.len() as u32;
            // (the names of the last come first)
            let names = self.names_at(cx, &Vec::from_iter(levels.iter().rev().copied()));
            for ((l, value, ty), name) in lets.into_iter().zip(names.into_iter().rev()) {
                let to = within.depth();
                let [ty, value] = [ty, value].map(|t| {
                    let t = self.m.shift(t, n - l);
                    let t = self.over_functions(&over, t, 0, &mut done)?;
                    // (it names no later one)
                    let t = self.m.moved_by(t, [from, to, to], &|_, _| None)?;
                    Some(self.eval(within, t))
                });
                within = self.define(within, Called::Hint(name), ty?, value?);
            }
        }
        let (lets, form) = (if again { Vec::new() } else { levels }, form.clone());
        Some((
            within,
            Form {
                ty,
                tm,
                lets,
                ..form
            },
            calls,
        ))
    }

    /// The `let`s of the context whose values name one of these functions or hypotheses, or such a `let`; `typed`: or whose types do.
    /// Each with its value and type in the context before it.
    fn lets_that_hold_a_call(
        &mut self,
        cx: Cx,
        recursion: &[u32],
        typed: bool,
    ) -> Vec<(u32, Tm, Tm)> {
        let mut lets = Vec::<(u32, Tm, Tm)>::new();
        for l in recursion.iter().min().map_or(cx.depth(), |&l| l)..cx.depth() {
            if self.m.entry_at(cx.k, l) == Entry::Let {
                let (outer, value) = (self.m.outer(cx.k, l), self.m.value_at(cx.k, l));
                let ty = self.m.type_at(cx.k, l);
                let [value, ty] = [value, ty].map(|v| self.m.quote(outer, v));
                let mut held = recursion.iter().copied().chain(lets.iter().map(|it| it.0));
                let names = |t, k| self.m.terms.mentions(t, l - 1 - k, l - k);
                if held.any(|k| k < l && (names(value, k) || typed && names(ty, k))) {
                    lets.push((l, value, ty));
                }
            }
        }
        lets
    }

    /// Those of these `let`s that the terms name, or one of those that are named. None: there is none, or something in one is open.
    fn those_that_are_named(
        &mut self,
        cx: Cx,
        lets: Vec<(u32, Tm, Tm)>,
        terms: [Tm; 2],
    ) -> Option<Vec<(u32, Tm, Tm)>> {
        let named_in = |el: &Self, t, depth: u32| {
            let free = el.free_in(t).into_iter();
            Vec::from_iter(free.map(|x| depth - 1 - x))
        };
        let levels = terms.map(|t| named_in(self, t, cx.depth())).concat();
        let (mut named, mut kept) = (Set::from_iter(levels), Vec::new());
        for it @ (l, value, ty) in lets.into_iter().rev() {
            if !named.contains(&l) {
                continue;
            }
            if self.m.terms.hole(value) || self.m.terms.hole(ty) {
                return None;
            }
            for t in [value, ty] {
                named.extend(named_in(self, t, l));
            }
            kept.push(it);
        }
        kept.reverse();
        (!kept.is_empty()).then_some(kept)
    }

    /// Collects the served calls in `t`, under `depth[1]` binders of its own in a context of `depth[0]`, that name a function or
    /// hypothesis of `recursion` and nothing bound in `t`, as terms of that context, each once.
    fn served_calls_in(
        &mut self,
        t: Tm,
        [depth, under]: [u32; 2],
        recursion: &[u32],
        (all, seen): (&mut Vec<Tm>, &mut Set<(Tm, u32)>),
    ) {
        // (as the compiler of matches reads a mask: an index past 63 counts as 63)
        let bits =
            (recursion.iter()).fold(0u64, |all, l| all | 1 << (depth + under - 1 - l).min(63));
        if self.m.terms.mask(t) & bits == 0 || !seen.insert((t, under)) {
            return;
        }
        self.m.deeper();
        if let Node::Both(..) = self.m.node(t) {
            let outside = self
                .m
                .moved_by(t, [depth + under, depth, depth], &|_, _| None);
            all.extend(outside.filter(|it| !all.contains(it)));
            return;
        }
        for (kid, k) in Vec::from_iter(self.m.terms.kids(t)) {
            self.served_calls_in(kid, [depth, under + k], recursion, (&mut *all, &mut *seen));
        }
    }

    /// The holder of a form that is lifted over recursive calls is well typed: the form's text may have leaned on what the calls
    /// or the `let`s that are now variables compute to.
    fn holds_over_its_calls(&mut self, inner: Cx, c: &Closing) -> bool {
        let [ty, tm] =
            [(c.terms[0], false), (c.terms[1], true)].map(|(t, lam)| self.over(c, t, lam));
        let ty = self.eval(inner, ty);
        self.m.check_in(inner.k, tm, ty).is_ok()
    }

    pub fn is_a_forms_call(&self, t: Tm) -> bool {
        let head = self.m.terms.head_of(t);
        (self.lifts.forms.constants.iter()).any(|it| it.0 == head)
    }

    pub fn no_form_is_read(&self) -> bool {
        self.lifts.forms.numbers.is_empty()
    }
}
