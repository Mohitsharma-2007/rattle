// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Two readings of one text, held together by the kernel: for a build that tests antt (`tools/cfg/second-reading.toml`).
//! `tools/second-reading/README.md` has the variables and the lines of the report.
//!
//! The first run writes the items that it admitted. The second, under flips, has the kernel check those that differ beside its own,
//! asks whether the two convert, writes its report and ends the process.
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_fields,
    reason = "a test build's report: nothing that is saved goes by it"
)]

use crate::elab::{Table, error::ElabError, termmap};
use crate::fillings::Filling;
use crate::fillings::tree::{TreeDigest, Walk, unrenamed};
use crate::hash::{Map, Set as Met};
use crate::session::{Checked, DeclReport, ModuleReport};
pub use antt_matches::flip::*;
use antt_terms::Globals;
use antt_terms::globals::{DataName, DefBody, ItemRef, Statement};
use antt_terms::syntax::{ConRef, DataId, DefId, SortRef, Terms, Tm, TmId};
use antt_text::binary::Bodyless;
use antt_text::names::{Made, Segment, names_a_form, segments};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

/// What the name of an item of the first reading ends in, where the second has an item of that name.
const FIRST: &str = ".@first";

/// The steps for the question whether two bodies convert that nobody can unfold.
const FOR_A_SHUT_BODY: u64 = 3_000_000;

/// The lines that are said while the run is under way.
static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
static COUNTS: Mutex<BTreeMap<&str, u32>> = Mutex::new(BTreeMap::new());

type Rows = BTreeMap<String, String>;
type Levels = [Arc<str>];

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn told(refusal: Option<&ElabError>) -> String {
    let Some(e) = refusal else {
        return "something is left open".into();
    };
    let code = e.message.matter().map_or("", crate::matter::Matter::code);
    let limit = if e.at_a_limit() { " (a limit)" } else { "" };
    format!("{:?} {code}{limit}", e.kind)
}

/// `name` ends clean only without the flips.
pub(crate) fn fell(name: &str, refusal: Option<&ElabError>) {
    (SAID.lock().unwrap()).push(format!("fell\t{name}\t\t{}", told(refusal)));
}

/// The type of `d`, less its seal, against `alone`, its signature as read with no body in sight.
pub(crate) fn alone(g: &Globals, d: DefId, alone: TmId) {
    let def = g.def(d).expect("admitted");
    let ty = match (&def.body, g.terms().get(def.ty)) {
        (DefBody::Sealed, Tm::SubTy(ty, ..)) => ty,
        _ => def.ty,
    };
    if let Some(places) = types_part(g, &def.level_names, alone, ty) {
        (SAID.lock().unwrap()).push(format!("type\t{}\t\t{places}", def.name));
    }
}

pub(crate) fn the_cache_is_shut() -> bool {
    var("ANTT_READING_SHUTS_THE_CACHE").is_some()
}

pub(crate) fn begin_with_idle_nodes(ast: &mut crate::ast::Ast) {
    acts(Flip::Nodes);
    for _ in 0..idle_nodes(ast.tree()) {
        ast.push(Default::default(), crate::ast::Tm::I);
    }
}

/// For a twin `antt info` compares no items, so it keeps an edit that moves an item and no status.
pub(crate) fn statuses_alone<'a, T: 'a>(items: impl Iterator<Item = &'a mut Vec<T>>) {
    if var("ANTT_READING_TWIN").is_some() {
        items.for_each(Vec::clear);
    }
}

fn rows_of_modules(modules: &[ModuleReport]) -> impl Iterator<Item = (String, &[DeclReport])> {
    let stopped = modules.iter().filter(|m| m.stopped.is_some()).count();
    COUNTS
        .lock()
        .unwrap()
        .insert("modules stopped", stopped as u32);
    (modules.iter()).map(|m| (format!("{}.", m.name), &m.decls[..]))
}

fn from_the_cache(prefix: &str, decls: &[DeclReport]) {
    let line = |d: &DeclReport| format!("not held\t{prefix}{}\t\tit came from the cache", d.name);
    (SAID.lock().unwrap()).extend(decls.iter().filter(|d| d.reused).map(line));
}

pub(crate) fn a_file_is_checked(c: &mut Checked) {
    from_the_cache(&c.kernel_name(""), &c.decls);
    let rows = rows_of(rows_of_modules(&c.modules).chain([(c.kernel_name(""), &c.decls[..])]));
    at_the_end(&mut c.globals, &c.table, &rows);
}

pub(crate) fn modules_are_checked(mut g: Globals, table: &Table, all: &[ModuleReport]) -> Globals {
    for m in all
        .iter()
        .filter(|m| m.origin.taken_from_its_file().is_none())
    {
        from_the_cache(&format!("{}.", m.name), &m.decls);
    }
    at_the_end(&mut g, table, &rows_of(rows_of_modules(all)));
    g
}

fn at_the_end(g: &mut Globals, table: &Table, rows: &Rows) {
    if let Some(to) = var("ANTT_READING_OUT") {
        // (of a host that makes several checks, the first: there the second run ends)
        static FIRST_CHECK: std::sync::Once = std::sync::Once::new();
        let write = || std::fs::write(to, written(g, table, rows)).expect("ANTT_READING_OUT");
        FIRST_CHECK.call_once(write);
    } else if let Some(first) = var("ANTT_READING_IN") {
        let first = std::fs::read(first).expect("ANTT_READING_IN");
        report(g, table, rows, &first, "ANTT_READING_REPORT");
    }
}

/// `after` checks the text of `base` with its blanks written out.
pub(crate) fn twin(
    base: &Checked,
    blanks: &[Filling],
    after: impl FnOnce() -> Result<Checked, String>,
) {
    if var("ANTT_READING_TWIN").is_none() {
        return;
    }
    let mut after = after().expect("antt info has checked this text");
    let rows = |c: &Checked| rows_of([(c.kernel_name(""), &c.decls[..])].into_iter());
    let first = written(&base.globals, &base.table, &rows(base));
    let with_a_text = blanks.iter().filter(|it| it.outcome.is_ok()).count() as u32;
    let counts = [
        ("blanks", blanks.len() as u32),
        ("blanks written", with_a_text),
    ];
    COUNTS.lock().unwrap().extend(counts);
    let now = rows(&after);
    report(
        &mut after.globals,
        &after.table,
        &now,
        &first,
        "ANTT_READING_TWIN",
    )
}

fn report(g: &mut Globals, table: &Table, rows: &Rows, first: &[u8], to: &str) -> ! {
    let mut lines = std::mem::take(&mut *SAID.lock().unwrap());
    // (a run that left its last comparison to the kernel ends clean, and may yet be refused)
    let stands = |name: &str| (rows.get(&format!("{name} 0"))).is_none_or(|it| !it.contains(':'));
    lines.retain(|it| it.split('\t').nth(1).is_some_and(stands));
    let mut held = Held {
        own: own_items(g),
        g,
        table,
        lines,
        renamed: Default::default(),
        moved: Default::default(),
        helpers: None,
        unfolded: None,
        counts: std::mem::take(&mut *COUNTS.lock().unwrap()),
    };
    held.to(rows, first);
    let counts = (held.counts.iter().map(|(it, n)| format!("{it}={n}")))
        .chain(acted().map(|(it, n)| format!("acted {it}={n}")));
    let counts = format!("count\t{}\n", Vec::from_iter(counts).join(";"));
    held.lines.push(counts);
    std::fs::write(var(to).expect(to), held.lines.join("\n")).expect(to);
    std::process::exit(0)
}

fn name_of(g: &Globals, it: ItemRef) -> String {
    (antt_text::session::item_name(g, it).expect("held")).to_string()
}

fn is_trusted(g: &Globals, it: ItemRef) -> bool {
    let admission = match it {
        ItemRef::Def(d) => g.def(d).expect("held").admission,
        ItemRef::Data(x) => g.data(x).expect("held").admission,
        ItemRef::Record(r) => g.record(r).expect("held").admission,
    };
    admission.is_trusted()
}

/// What this run elaborated, each item after those that it mentions.
fn own_items(g: &Globals) -> Vec<ItemRef> {
    let of = var("ANTT_READING_OF").unwrap_or_default();
    let own = |it: ItemRef| {
        let the_kernels = matches!(it, ItemRef::Def(d) if g.is_prelude(d));
        !the_kernels && !is_trusted(g, it) && name_of(g, it).starts_with(&of)
    };
    let roots = g.item_refs().filter(|it| own(*it));
    let roots: BTreeMap<_, _> = roots.map(|it| (name_of(g, it), it)).collect();
    let (mut met, mut order) = (Met::new(), Vec::new());
    for root in roots.into_values() {
        let mut work = vec![(root, false)];
        while let Some((it, ready)) = work.pop() {
            if ready {
                order.push(it);
            } else if own(it) && met.insert(it) {
                work.push((it, true));
                work.extend(g.mentions_of(it).iter().map(|&below| (below, false)));
            }
        }
    }
    order
}

/// The status of each declaration that this run read, by its name and its number among those of that name; with the refusal, if it has one.
fn rows_of<'d>(rows: impl Iterator<Item = (String, &'d [DeclReport])>) -> Rows {
    let (mut out, of) = (Rows::new(), var("ANTT_READING_OF").unwrap_or_default());
    for (prefix, decls) in rows.filter(|it| it.0.starts_with(&of)) {
        for d in decls.iter().filter(|d| !d.reused) {
            let mut keys = (0..).map(|k| format!("{prefix}{} {k}", d.name));
            let key = keys.find(|it| !out.contains_key(it)).expect("one is free");
            let why = (d.errors.first()).map_or(String::new(), |e| format!(": {}", told(Some(e))));
            out.insert(key, format!("{}{why}", d.status.name()));
        }
    }
    out
}

fn encoded(g: &Globals, table: &Table, it: ItemRef) -> Vec<u8> {
    let signature = |x| table.data_sig(x).cloned();
    antt_text::binary::encode(g, &[it], &signature).expect("an admitted item")
}

/// The rows, then each item's name, whether it is a definition, and its bytes: each behind its length.
fn written(g: &Globals, table: &Table, rows: &Rows) -> Vec<u8> {
    let mut out = Vec::new();
    let mut put = |bytes: &[u8]| {
        out.extend((bytes.len() as u32).to_le_bytes());
        out.extend(bytes);
    };
    put((rows
        .iter()
        .map(|(k, v)| format!("{k}\t{v}\n"))
        .collect::<String>())
    .as_bytes());
    for it in own_items(g) {
        put(name_of(g, it).as_bytes());
        put(&[matches!(it, ItemRef::Def(_)).into()]);
        put(&encoded(g, table, it));
    }
    out
}

fn take<'a>(from: &mut &'a [u8]) -> &'a [u8] {
    let (n, rest) = from.split_first_chunk().expect("a length");
    let (it, rest) = rest.split_at(u32::from_le_bytes(*n) as usize);
    *from = rest;
    it
}

fn decode_usize_leb128(rest: &mut &[u8]) -> Option<usize> {
    let mut n = 0usize;
    let mut shift = 0u32;
    for (idx, &b) in rest.iter().enumerate() {
        if shift >= usize::BITS {
            return None;
        }
        let low = usize::from(b & 0x7f);
        let max_low = usize::MAX >> shift;
        if low > max_low {
            return None;
        }
        n |= low << shift;
        if b < 0x80 {
            *rest = &rest[idx + 1..];
            return Some(n);
        }
        shift += 7;
    }
    None
}

/// The strings of an item's bytes, which stand first (`antt_text::binary`), and what follows them.
fn strings(bytes: &[u8]) -> (Vec<&str>, &[u8]) {
    fn number(rest: &mut &[u8]) -> usize {
        decode_usize_leb128(rest).expect("valid LEB128 length")
    }
    let mut rest = &bytes[antt_text::binary::MAGIC.len()..];
    let all = (0..number(&mut rest)).map(|_| {
        let n = number(&mut rest);
        std::str::from_utf8(rest.split_off(..n).expect("a string")).expect("a string")
    });
    (all.collect(), rest)
}

fn with_strings(strings: &[&str], rest: &[u8]) -> Vec<u8> {
    fn number(out: &mut Vec<u8>, mut n: usize) {
        while n >= 0x80 {
            out.push(n as u8 | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
    }
    let mut out = antt_text::binary::MAGIC.to_vec();
    number(&mut out, strings.len());
    for it in strings {
        number(&mut out, it.len());
        out.extend(it.bytes());
    }
    [&out, rest].concat()
}

/// Whether antt made the definition for a part of another, under a name that can turn on the order of reading.
fn is_a_helper(name: &str) -> bool {
    use Made::{Belows, Eliminator, Generated, Symbol, Unfolding};
    let fixed = |it| matches!(it, Unfolding | Symbol(_) | Belows | Generated | Eliminator);
    segments(name).any(|it| matches!(it, Segment::Made(it) if !fixed(it)))
}

fn find(g: &Globals, name: &str, a_definition: bool) -> Option<ItemRef> {
    match a_definition {
        true => g.lookup(name).map(ItemRef::Def),
        false => g.lookup_data(name).map(|it| match it {
            DataName::Sort(s) => ItemRef::Data(s.data),
            DataName::Record(r) => ItemRef::Record(r),
        }),
    }
}

fn tree(g: &Globals, d: DefId) -> TreeDigest {
    Walk::new(g, &unrenamed).definition(g.def(d).expect("held"))
}

/// A helper by the declaration that it is made for, and by what it is.
fn helper(g: &Globals, name: &str, d: DefId) -> (String, TreeDigest) {
    let owner = name.split(".@").next().expect("a first part");
    (owner.to_string(), tree(g, d))
}

/// `None`: the kernel could not tell.
fn holds(g: &Globals, levels: &Levels, it: Statement) -> Option<bool> {
    let levels: Vec<&str> = levels.iter().map(|it| &**it).collect();
    Some(g.judge(&levels, it).ok()?.is_some())
}

/// [`parting`], if the kernel does not find the two types equal.
fn types_part(g: &Globals, levels: &Levels, a: TmId, b: TmId) -> Option<String> {
    let mut walk = Walk::new(g, &unrenamed);
    let equal = walk.term(a) == walk.term(b)
        || holds(g, levels, Statement::EqualTypes { a, b }) == Some(true);
    (!equal).then(|| parting(g, levels, a, b)).flatten()
}

/// The head of a term, or of what a type ends in.
fn head_of(g: &Globals, mut t: TmId) -> String {
    loop {
        t = match g.terms().get(t) {
            Tm::Pi(_, _, t) | Tm::Let(_, _, _, t) | Tm::App(t, _) | Tm::The(_, t) => t,
            Tm::Def(d, _) => return name_of(g, ItemRef::Def(d)),
            Tm::DataTy(s, _) => return name_of(g, ItemRef::Data(s.data)),
            Tm::RecordTy(r, _) => return name_of(g, ItemRef::Record(r)),
            _ => return String::new(),
        }
    }
}

fn shown(g: &Globals, levels: &Levels, depth: u32, t: TmId) -> String {
    if termmap::size_at_most(g.terms(), t, 4000).is_none() {
        return format!("(a large term; its head: {})", head_of(g, t));
    }
    let scope: Vec<_> = (0..depth)
        .map(|k| g.terms().name(&format!("v{k}")))
        .collect();
    let printer = antt_text::print::Printer::of(g, g.limits().stack);
    let text = printer.with_level_names(levels.to_vec()).term(&scope, t);
    let words = Vec::from_iter(text.split_whitespace()).join(" ");
    words.chars().take(260).collect()
}

/// The first place where two trees part, with helpers looked through. `None`: they part only in which of two equal `unfold … in`s they name.
fn parting(g: &Globals, levels: &Levels, a: TmId, b: TmId) -> Option<String> {
    let (ts, mut walk) = (g.terms(), Walk::new(g, &unrenamed));
    let helper = |t| match ts.get(t) {
        Tm::Def(d, _) => g.def(d).filter(|it| is_a_helper(&it.name)),
        _ => None,
    };
    let body = |t| helper(t).and_then(|it| it.body.held());
    let form = |t| {
        let (Tm::Def(_, at), holder) = (ts.get(t), Made::Unfolding.below(&helper(t)?.name)) else {
            return None;
        };
        let levels = Vec::from_iter((0..at.len()).map(|k| ts.level_arg_id(at, k)));
        Some((tree(g, g.lookup(&holder)?), levels))
    };
    let (mut work, mut met, mut forms) = (vec![(a, b, 0)], Met::new(), false);
    while let Some((a, b, depth)) = work.pop() {
        if walk.term(a) == walk.term(b) || !met.insert((a, b)) {
            continue;
        } else if form(a).is_some() && form(a) == form(b) {
            forms = true;
            continue;
        } else if body(a).or(body(b)).is_some() {
            work.push((body(a).unwrap_or(a), body(b).unwrap_or(b), depth));
            continue;
        }
        let (xs, ys, heads) = (
            ts.children_under(a),
            ts.children_under(b),
            [a, b].map(|t| head_of(g, t)),
        );
        let calls_part = matches!(ts.get(a), Tm::App(..))
            && heads[0] != heads[1]
            && !heads.iter().any(|it| is_a_helper(it));
        if calls_part
            || xs.is_empty()
            || xs.len() != ys.len()
            || !antt_text::copy::of_one_kind(ts, a, b)
        {
            let [a, b] = [a, b].map(|t| shown(g, levels, depth, t));
            return Some(format!("{a}\t{b}"));
        }
        work.extend((xs.iter().zip(ys).rev()).map(|(x, y)| (x.0, y.0, depth + x.1)));
    }
    (!forms).then(String::new)
}

/// `t`, naming the data declaration `to` where it named `from`.
fn retargeted(ts: &Terms, s: &mut termmap::Uncounted, t: TmId, ids: (DataId, DataId)) -> TmId {
    let (from, data) = ids;
    termmap::map_nodes_of_a_graph(ts, s, t, false, &mut |s, _, node| {
        Some(ts.add(match ts.get(node) {
            Tm::DataTy(it, at) if it.data == from => Tm::DataTy(SortRef { data, ..it }, at),
            Tm::Elim(it, at) if it.data == from => Tm::Elim(SortRef { data, ..it }, at),
            Tm::PathCon(it, at) if it.data == from => Tm::PathCon(ConRef { data, ..it }, at),
            Tm::Con(it, fields) if it.data == from => {
                let fields = ts.arg_vec(fields).into_iter();
                let fields = Vec::from_iter(fields.map(|t| retargeted(ts, s, t, ids)));
                Tm::Con(ConRef { data, ..it }, ts.args(&fields))
            }
            _ => return None,
        }))
    })
}

/// The second reading's session, while the first reading's items are held to it.
struct Held<'a> {
    g: &'a mut Globals,
    table: &'a Table,
    own: Vec<ItemRef>,
    lines: Vec<String>,
    /// the helpers of the first reading that have another name here
    renamed: BTreeMap<String, String>,
    moved: BTreeSet<String>,
    helpers: Option<BTreeMap<(String, TreeDigest), String>>,
    /// for each symbol, the items that mention it
    unfolded: Option<Map<DefId, Vec<String>>>,
    counts: BTreeMap<&'static str, u32>,
}

impl Held<'_> {
    fn count(&mut self, what: &'static str) {
        *self.counts.entry(what).or_default() += 1;
    }

    fn to(&mut self, rows: &Rows, mut first: &[u8]) {
        let mut left = rows.clone();
        for row in String::from_utf8_lossy(take(&mut first)).lines() {
            let (key, was) = row.split_once('\t').expect("a row");
            let now = left.remove(key).unwrap_or("no row".into());
            if now.split(':').next() != was.split(':').next() {
                self.lines.push(format!("verdict\t{key}\t{was}\t{now}"));
            }
        }
        (self.lines).extend(
            left.iter()
                .map(|(key, now)| format!("verdict\t{key}\tno row\t{now}")),
        );
        let admitted = rows.values().filter(|it| *it == "admitted").count();
        (self.counts).extend([("rows", rows.len() as u32), ("admitted", admitted as u32)]);
        while !first.is_empty() {
            let name = String::from_utf8_lossy(take(&mut first));
            let (a_definition, bytes) = (take(&mut first) == [1], take(&mut first));
            self.count("items");
            self.item(&name, a_definition, bytes);
        }
    }

    fn item(&mut self, name: &str, a_definition: bool, bytes: &[u8]) {
        let (names, rest) = strings(bytes);
        let here = find(self.g, name, a_definition);
        if here.is_some_and(|it| encoded(self.g, self.table, it) == bytes)
            && !names.iter().any(|it| self.renamed.contains_key(*it))
        {
            return;
        }
        let below = names.iter().any(|it| self.moved.contains(*it));
        let below = if below { "below" } else { "" };
        let own: Vec<String> = match here {
            Some(ItemRef::Data(x)) => {
                let sorts = &self.g.data(x).expect("held").sorts;
                sorts.iter().map(|it| it.name.to_string()).collect()
            }
            Some(_) => vec![name.to_string()],
            None => Vec::new(),
        };
        let copies: BTreeMap<_, _> = own.iter().map(|it| (it, format!("{it}{FIRST}"))).collect();
        let new = |it: &&'_ str| {
            let it = it.to_string();
            (copies.get(&it).or(self.renamed.get(&it)).cloned()).unwrap_or(it)
        };
        let names: Vec<String> = names.iter().map(new).collect();
        let bytes = with_strings(&Vec::from_iter(names.iter().map(|it| &**it)), rest);
        let mut session =
            antt_text::Session::on_globals(&mut *self.g).taking_bodyless(Bodyless::Any);
        let (pool, in_order) = (antt_text::Pool::new(0), antt_text::Schedule::Fifo);
        if let Err(why) = session.load_items(&bytes, "", &pool, in_order) {
            let why: String = why
                .to_string()
                .replace('\n', " ")
                .chars()
                .take(200)
                .collect();
            self.lines.push(format!("not held\t{name}\t{below}\t{why}"));
            self.moved.insert(name.to_string());
            return;
        }
        let copy = new(&name);
        let moved = match (find(self.g, &copy, a_definition).expect("loaded"), here) {
            (ItemRef::Def(a), None) => {
                self.has_its_like(name, a);
                None
            }
            (ItemRef::Def(a), Some(ItemRef::Def(b))) => self.definitions(name, copy, (a, b)),
            (ItemRef::Record(a), Some(ItemRef::Record(b))) => {
                let ts = self.g.terms();
                let [a, b] = [a, b].map(|r| self.g.record(r).expect("held"));
                let [its, ours] = [a, b].map(|r| {
                    let params = (0..r.params.len()).rev().map(|k| ts.field(r.params, k));
                    let fields = ts.add(Tm::RecTy(r.fields));
                    params.fold(fields, |t, (x, ty)| ts.add(Tm::Pi(x, ty, t)))
                });
                let mut pairs = [(a.formation_ty, b.formation_ty), (its, ours)].into_iter();
                let part = pairs.find_map(|(x, y)| types_part(self.g, &b.level_names, x, y));
                part.map(|it| ("record", it))
            }
            (ItemRef::Data(a), Some(ItemRef::Data(b))) => {
                let [its, ours] = [a, b].map(|x| {
                    let x = self.g.data(x).expect("held");
                    let formed = x.sorts.iter().map(|it| it.formation_ty);
                    Vec::from_iter(formed.chain(x.cons.iter().map(|it| it.ctor_ty)))
                });
                let levels = &self.g.data(b).expect("held").level_names;
                let part = its.iter().zip(&ours).find_map(|(x, y)| {
                    let x = termmap::outside_a_task(self.g.limits().stack, |s| {
                        retargeted(self.g.terms(), s, *x, (a, b))
                    });
                    types_part(self.g, levels, x.expect("a type that was checked"), *y)
                });
                (part.or((its.len() != ours.len()).then(String::new))).map(|it| ("data", it))
            }
            (_, None) => None,
            _ => Some(("type", "another kind of item".into())),
        };
        match moved {
            Some((kind, what)) => {
                self.lines.push(format!("{kind}\t{name}\t{below}\t{what}"));
                if !what.starts_with("shut") {
                    self.moved
                        .extend(Made::Unfolding.above(name).map(str::to_string));
                    self.moved.extend(own);
                }
            }
            None if here.is_none() && !is_a_helper(name) => self.count("only in the first"),
            None => self.count("differ, no line"),
        }
    }

    /// Whether this reading has a helper that is the same tree as `a`, the first reading's `name`. It stands for `name` from now on.
    fn has_its_like(&mut self, name: &str, a: DefId) -> bool {
        let g = &*self.g;
        let helpers = self.helpers.get_or_insert_with(|| {
            let named = self.own.iter().map(|it| (name_of(g, *it), *it));
            (named.filter_map(|(name, it)| match it {
                ItemRef::Def(d) if is_a_helper(&name) => Some((helper(g, &name, d), name)),
                _ => None,
            }))
            .collect()
        });
        let like = helpers
            .get(&helper(g, name, a))
            .filter(|_| is_a_helper(name));
        (like.map(|it| self.renamed.insert(name.to_string(), it.clone()))).is_some()
    }

    fn definitions(
        &mut self,
        name: &str,
        copy: String,
        (a, b): (DefId, DefId),
    ) -> Option<(&'static str, String)> {
        if tree(self.g, a) == tree(self.g, b) || self.has_its_like(name, a) {
            return None;
        }
        // (a helper with a body is looked through; the constant of an `unfold … in` is not, so it is held to the one of its name)
        let of_a_form = names_a_form(Made::Unfolding.above(name).unwrap_or(name));
        if is_a_helper(name) && !of_a_form {
            self.renamed.insert(name.to_string(), copy);
            return None;
        }
        let [x, y] = [a, b].map(|d| self.g.def(d).expect("held"));
        let (levels, whole, bodies) = (y.level_names.clone(), (x.ty, y.ty), (x.body, y.body));
        let [its, ours] = [x, y].map(|d| match (self.g.terms().get(d.ty), d.body) {
            (Tm::SubTy(stated, _, _), DefBody::Sealed) => stated,
            _ => d.ty,
        });
        let types = match x.level_params == y.level_params {
            true => types_part(self.g, &levels, its, ours),
            false => Some("another number of levels".into()),
        };
        if let Some(places) = types {
            if of_a_form {
                self.renamed.insert(name.to_string(), copy);
                return None;
            }
            return Some(("type", places));
        }
        match bodies {
            (DefBody::Checked(a), DefBody::Checked(its)) => {
                let (by, limits) = (self.read_by(b), self.g.limits());
                if by == "shut" {
                    self.g.set_limits(limits.with_max_steps(FOR_A_SHUT_BODY));
                }
                let same = holds(
                    self.g,
                    &levels,
                    Statement::Equal {
                        ty: ours,
                        a,
                        b: its,
                    },
                );
                self.g.set_limits(limits);
                let places = (same != Some(true)).then(|| parting(self.g, &levels, a, its));
                let kind = if same.is_some() { "body" } else { "undecided" };
                let goal = head_of(self.g, ours);
                Some((kind, format!("{by}\t{goal}\t{}", places.flatten()?)))
            }
            (DefBody::Sealed, DefBody::Sealed) if !self.moved.contains(name) => {
                Some(("seal", types_part(self.g, &levels, whole.0, whole.1)?))
            }
            (DefBody::Symbol(_), DefBody::Symbol(_)) => Some(("seal", String::new())),
            // (a declaration that has lost its body stands by its signature: its row tells)
            _ => None,
        }
    }

    /// Who can read the body that `d` holds.
    fn read_by(&mut self, d: DefId) -> &'static str {
        let g = &*self.g;
        let name = name_of(g, ItemRef::Def(d));
        let Some(of) = Made::Unfolding.above(&name) else {
            return "open";
        };
        let sealed = g.lookup(of);
        let row = sealed.and_then(|it| self.table.row_of_definition(it));
        if names_a_form(of) || row.is_none_or(|it| self.table.get(it).unfoldable) {
            return "unfoldable";
        }
        let face = sealed.and_then(|it| match g.terms().get(g.def(it)?.ty) {
            Tm::SubTy(_, face, _) => Some(g.terms().get(face)),
            _ => None,
        });
        let Some(Tm::CofSym(symbol)) = face else {
            return "open";
        };
        let its = name_of(g, ItemRef::Def(symbol));
        let (home, members) = crate::elab::symbol_members(&its).unwrap_or_default();
        let is_a_member = |it: &str| members.iter().any(|m| it.strip_prefix(home) == Some(m));
        let unfolded = self.unfolded.get_or_insert_with(|| {
            let mut by: Map<DefId, Vec<String>> = Map::new();
            for it in g.item_refs() {
                for below in g.mentions_of(it) {
                    if let ItemRef::Def(s) = *below
                        && matches!(g.def(s).expect("held").body, DefBody::Symbol(_))
                    {
                        by.entry(s).or_default().push(name_of(g, it));
                    }
                }
            }
            by
        });
        let another = |it: &String| !it.ends_with(FIRST) && !is_a_member(it);
        match unfolded.get(&symbol) {
            // (an `abbrev` with an `unfolding` line has no symbol of its own)
            _ if !is_a_member(of) => "open",
            Some(by) if by.iter().any(another) => "unfolded",
            _ => "shut",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::decode_usize_leb128;

    #[test]
    fn second_reading_leb128_rejects_overflow_and_truncation() {
        // 2^64 (overflows usize on 64-bit and 32-bit) must be rejected instead of wrapping to 0.
        let two_pow_64 = [0x80u8, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x02];
        let mut s = &two_pow_64[..];
        assert_eq!(decode_usize_leb128(&mut s), None);

        // Unterminated continuation bytes must return None without split_at panic.
        let unterminated = [0x80u8, 0x80];
        let mut s2 = &unterminated[..];
        assert_eq!(decode_usize_leb128(&mut s2), None);

        // Valid values decode and advance the slice.
        let valid = [0x80u8, 0x01, 0x42];
        let mut s3 = &valid[..];
        assert_eq!(decode_usize_leb128(&mut s3), Some(128));
        assert_eq!(s3, &[0x42]);
    }
}
