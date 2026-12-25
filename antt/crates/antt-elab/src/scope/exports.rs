// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! What a module exports, and what a file has asked of other modules' tables.

use super::*;
use crate::carried::shelf::{Shelf, Shown};
use crate::pieces::InPieces;
pub use antt_bytes::reads::{Led, Walked};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// A name that denotes a global, with its fixity if any: a ROW of a module's table ([`ModuleExports`]), or a
/// name made visible unqualified (the prelude's; what a `use` line brings; what a host lends).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    pub spelling: String,
    pub global: GlobalId,
    pub fixity: Option<Fixity>,
    /// as a row: it is marked `pub`. (Whoever holds the row may name it; only a `pub` row may be passed on by
    /// `pub use`.) Elsewhere it says nothing
    pub public: bool,
    /// as a row: whoever holds it may unfold what it denotes, if that is a definition.
    /// Elsewhere it says nothing
    pub unfold: bool,
    /// what the name passes to the global: as a row, over the parameters of the module's `module` line ([`ModuleExports::passes`])
    pub passes: Passes,
    /// The table's module declares the global. Set by [`ModuleExports::at`] alone.
    pub own: bool,
}

impl Import {
    /// A name that is LENT into a scope and is no row of any table (the prelude's, a host's, a test's): nobody reads
    /// its marks. A row of a table is written out field by field, so that its marks are said.
    pub fn lent(spelling: &crate::names::Name, global: GlobalId, fixity: Option<Fixity>) -> Import {
        Import::lent_as(spelling.canonical().to_string(), global, fixity)
    }

    /// [`Import::lent`] under a name that antt itself holds, in its canonical spelling.
    pub(crate) fn lent_as(spelling: String, global: GlobalId, fixity: Option<Fixity>) -> Import {
        Import {
            spelling,
            global,
            fixity,
            public: true,
            unfold: true,
            passes: Passes::default(),
            own: false,
        }
    }
}

/// The name of the definition that antt makes for a `module` line with terms: a function of the line's parameters, to which a `use` line's arguments are given.
pub(crate) const PARAMETERS: &str = "module.@generated";

/// Whether antt made the name of the row, which no text writes: [`PARAMETERS`], or the definition that lists the arguments of a `pub use` line.
pub(crate) fn is_made(row: &Import) -> bool {
    row.spelling.contains('@')
}

/// A row of a module's table that denotes a MODULE: `use a.b` makes the row `b`.
#[derive(Clone)]
pub struct ModuleRow {
    pub spelling: Unmarked<'static>,
    /// that module's table as any module sees it ([`ModuleExports::outside`])
    pub table: Arc<ModuleExports>,
    pub public: bool,
}

/// (the module's name alone: its table shown whole would show the tables that it holds, and so on down)
impl std::fmt::Debug for ModuleRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModuleRow")
            .field("spelling", &self.spelling)
            .field("table", &self.table.module)
            .field("public", &self.public)
            .finish()
    }
}

/// The rows of a module's table that denote modules ([`ModuleExports::modules`]).
#[derive(Clone, Debug, Default)]
pub struct ModuleRows(
    Vec<ModuleRow>,
    /// their places, in the order of the spellings
    Vec<u32>,
    /// the place of the first that leads to a table which lacks rows ([`LeftOut::lacks_rows`]), at once or through further rows
    Option<u32>,
    /// [`ModuleExports::with_blocks`]
    Arc<[Block]>,
);

/// The table of a named block, from outside and whole; and whether `pub` rows lead to it from the top of its file.
type Block = ([Arc<ModuleExports>; 2], bool);

impl ModuleRows {
    pub fn new(rows: Vec<ModuleRow>) -> ModuleRows {
        let mut by_spelling: Vec<u32> = (0..rows.len() as u32).collect();
        by_spelling.sort_by_key(|&at| rows[at as usize].spelling.characters());
        #[expect(
            clippy::disallowed_fields,
            reason = "only Asked::may_miss goes by this mark, and it writes down the table to which the mark leads"
        )]
        let lacks =
            |row: &ModuleRow| row.table.hidden.lacks_rows() || row.table.modules.2.is_some();
        let to_a_lack = rows.iter().position(lacks).map(|at| at as u32);
        ModuleRows(rows, by_spelling, to_a_lack, Arc::default())
    }

    /// The first row whose spelling has these characters.
    pub(crate) fn spelled(&self, characters: &str) -> Option<&ModuleRow> {
        let row = |at: &u32| &self.0[*at as usize];
        let first = (self.1).partition_point(|at| row(at).spelling.characters() < characters);
        (self.1.get(first).map(row)).filter(|row| row.spelling.characters() == characters)
    }
}

impl<'r> IntoIterator for &'r ModuleRows {
    type Item = &'r ModuleRow;
    type IntoIter = std::slice::Iter<'r, ModuleRow>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl std::ops::Deref for ModuleRows {
    type Target = [ModuleRow];
    fn deref(&self) -> &[ModuleRow] {
        &self.0
    }
}

/// Freed by a loop: a row holds the table of the module that it denotes, which holds rows of its own, as deep as
/// modules pass one another on by `pub use`.
impl Drop for ModuleRows {
    fn drop(&mut self) {
        free_tables(
            std::mem::take(&mut self.0)
                .into_iter()
                .map(|row| row.table)
                .collect(),
        );
    }
}

/// Frees `held` and the tables that they alone hold, by their rows, their [`Reach`] and their kept views, with no recursion.
#[expect(
    clippy::disallowed_fields,
    reason = "it frees tables: nothing is learned of them"
)]
fn free_tables(mut held: Vec<Arc<ModuleExports>>) {
    while let Some(table) = held.pop() {
        if let Some(mut last_use) = Arc::into_inner(table) {
            held.extend(
                std::mem::take(&mut last_use.modules.0)
                    .into_iter()
                    .map(|row| row.table),
            );
            held.extend(last_use.reach.take());
            held.extend(last_use.names.1.take_the_views());
        }
    }
}

/// A module's TABLE as some other module sees it (docs/packaging.md §1): the top-level names that the module
/// declared or brought in by `use`, constructors sharing a spelling as separate entries, each with its fixity
/// and its marks. There are two views. The module itself and the modules below it see every row; that is what
/// the session builds from [`Scoper::exports`] once the module is elaborated. Every other module sees the
/// `pub` rows ([`ModuleExports::outside`]). The loader hands a file the view that it may have
/// ([`ModuleExports::seen_whole_from`]), so whoever holds a row may name it.
///
/// Whoever reads ANOTHER module's table for a scope check asks it through [`Asked`], which writes each question down. The fields that say
/// something of the module, and the functions that read them, are on the lists of `crates/antt-elab/clippy.toml`.
#[allow(
    clippy::disallowed_fields,
    reason = "the type's own declaration: what is derived for it reads its fields. (An `expect` is not handed on to what is derived)"
)]
#[derive(Clone, Debug)]
pub struct ModuleExports {
    /// its dotted name, for messages
    pub module: String,
    /// which of the two views this is: every row, or the `pub` rows ([`ModuleExports::outside`])
    pub whole: bool,
    /// the file it was read as (go-to-definition on a `use` lands at its start)
    pub file: FileId,
    pub names: Exports,
    /// the rows that denote modules
    pub modules: ModuleRows,
    /// what this view leaves out: a use of such a spelling is told that it is private
    pub hidden: LeftOut,
    /// in the whole table: the globals that the module declares and that only it and the modules below it may name on an
    /// `unfolding` line: all but the definitions that it marks `unfoldable` and those that unfold everywhere
    /// ([`Sealing::everywhere`]), which are idle on a line. Their rows say `unfold`, which holds for the module itself
    /// and those below it; [`ModuleExports::outside`] takes it back
    pub sealed: Set<GlobalId>,
    /// which of `names`' globals have members written after a dot ([`GlobalTable::namespaces`]), but for those on a shelf: ask [`ModuleExports::is_namespace`]
    pub namespaces: Set<GlobalId>,
    /// the spellings of the rows that are spelled like a child which a `mod` line declares, in order. Before a dot such a name means the child
    pub beside_a_child: Vec<String>,
    /// its SYNTAX exports, a kind of their own: no global stands behind one, so it is no term, and
    /// it can be imported and used and nothing else (`crate::plugin`). Only a plug-in's module has any
    pub syntax: Vec<String>,
    /// a plug-in's module's identity (`crate::plugin::PluginModule::identity`), else empty
    pub identity: String,
    /// a plug-in's module's own imports, by the names its text writes, with their export sets: what
    /// its plug-in may name wherever the module's syntax is used. Else empty
    pub reach: Reach,
    /// how many level parameters its `module` line has; a host makes that line by [`crate::build::Builder::module_line`]
    pub takes: u32,
    /// what a `use` line has given to the module ([`ModuleExports::at`]). In another module's row it is over that module's parameters
    pub taken_at: Passes,
    /// Of a named block's table (`mod X where`), whose `module` is `lib.File.X`: the bytes of `lib.File`, the module whose text has the block. Else 0
    pub block_in: usize,
}

/// The spellings that a view of a table leaves out, in order, and which rows it lacks if it is a part's. Code outside antt cannot read them, and the scope check asks of one at a time, through [`Asked`], which records it. So a file that is held to all that a view says is not held to
/// this list, and a private name may come and go without moving the files of those who cannot see it.
#[derive(Clone, Default)]
pub struct LeftOut(Vec<String>, NotCarried);

/// Which rows a part lacks ([`crate::carried`]). That such a table has no row of a spelling says nothing of its module.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum NotCarried {
    /// it is no part's, or the view from outside of a part that shows its `pub` rows
    #[default]
    Nothing,
    ThePrivate,
    All,
}

impl LeftOut {
    pub(crate) fn new(mut spellings: Vec<String>) -> LeftOut {
        spellings.sort();
        spellings.dedup();
        LeftOut(spellings, NotCarried::Nothing)
    }

    pub(crate) fn of_a_part(rows: NotCarried) -> LeftOut {
        LeftOut(Vec::new(), rows)
    }

    /// Whether the view lacks rows that the same view of the whole module may have.
    pub(crate) fn lacks_rows(&self) -> bool {
        self.1 != NotCarried::Nothing
    }

    pub(crate) fn has(&self, spelling: &str) -> bool {
        (self.0.binary_search_by(|h| h.as_str().cmp(spelling))).is_ok()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }
}

/// (It shows no spelling, or whoever holds the table could read them so.)
impl std::fmt::Debug for LeftOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LeftOut")
    }
}

/// A module's exports in the order of their spellings; those of one spelling (constructors that share
/// it) stay in the order in which they were given. An empty one and a copy apart, only
/// [`Exports::new`] makes one, and only [`Exports::insert`] changes one, so it is always in that order,
/// and an export is found by a search. It is read as a slice.
#[derive(Clone, Debug, Default)]
pub struct Exports(Vec<Import>, OnceAsked, Option<OnAShelf>, Option<Late>);

/// Rows of a cached module's table that pass on items of modules which had not been opened when it was. The checking loop looks a row up when a text may ask for it
/// (`crate::session`, `looks_up`). None is a constructor's, or is spelled as an operator, as a name that antt made, or like another row of its table.
#[derive(Debug)]
pub(crate) struct NotLookedUp {
    /// in the order of the spellings
    rows: Vec<Unseen>,
    left: AtomicUsize,
    /// The session's. Somebody went by a row that was not looked up, so the check is to start over.
    missed: Arc<AtomicBool>,
}

#[derive(Debug)]
pub(crate) struct Unseen {
    /// the stable name of the row that it denotes, how many bytes of that are its module's name, and that module's file
    pub of: (String, usize, FileId),
    /// [`antt_formats::rows::Use::home`]
    pub home: usize,
    /// the row, with no global yet
    pub row: Import,
    /// the row with its global, and whether that has members
    pub found: std::sync::OnceLock<(Import, bool)>,
}

/// What a spelling on an `unfolding` line would mean: a row, or the whole name of one that has not been looked up.
pub type OnALine = Result<GlobalId, String>;

/// Rows to look up: one, or all.
pub(crate) type Missed = (Arc<NotLookedUp>, Option<usize>);

impl NotLookedUp {
    /// Those of the rows `which` that are left, each with its place.
    pub(crate) fn left(&self, which: Option<usize>) -> impl Iterator<Item = (usize, &Unseen)> {
        let places = which.map_or(0..self.rows.len(), |at| at..at + 1);
        (places.map(|at| (at, &self.rows[at]))).filter(|it| it.1.found.get().is_none())
    }

    pub(crate) fn is_found(&self, at: usize, global: GlobalId, has_members: bool) {
        let it = &self.rows[at];
        let row = Import {
            global,
            ..it.row.clone()
        };
        if it.found.set((row, has_members)).is_ok() {
            self.left.fetch_sub(1, Ordering::Release);
        }
    }
}

/// The rows to look up later, as one view of the table has them.
#[derive(Clone, Debug)]
struct Late {
    rows: Arc<NotLookedUp>,
    pub_alone: bool,
    /// these with the others, once all are found and somebody has gone through them
    all: Arc<std::sync::OnceLock<Vec<Import>>>,
}

impl Late {
    fn seen(&self) -> impl Iterator<Item = &Unseen> {
        (self.rows.rows.iter()).filter(|it| it.row.public || !self.pub_alone)
    }

    fn spelled(&self, spelling: &str) -> Option<(usize, &Unseen)> {
        let all = &self.rows.rows;
        let at = (all.binary_search_by(|it| (*it.row.spelling).cmp(spelling))).ok()?;
        (all[at].row.public || !self.pub_alone).then(|| (at, &all[at]))
    }
}

/// More exports, which are read when they are asked for. Each is of an item that the module declares, is `pub`, passes nothing, and is spelled as no other.
#[derive(Clone, Debug)]
struct OnAShelf {
    shown: Arc<Shown>,
    /// [`Import::own`]
    own: bool,
    /// these with the others, once somebody has gone through them
    all: Arc<std::sync::OnceLock<Vec<Import>>>,
}

impl PartialEq for Exports {
    fn eq(&self, other: &Exports) -> bool {
        **self == **other
    }
}

impl Eq for Exports {}

/// What is made of a table when it is first asked for. A copy begins without it, since its rows or its file may change, and no comparison looks at it.
#[derive(Default)]
struct OnceAsked {
    /// [`ModuleExports::other_files`]
    other_files: std::sync::OnceLock<Box<[FileId]>>,
    /// [`ModuleExports::declared_apart`]
    apart: [std::sync::OnceLock<ToldApart>; 3],
    /// [`ModuleExports::kept_at`]
    views: std::sync::Mutex<Vec<Arc<ModuleExports>>>,
    /// [`ModuleExports::passed_on_once`]
    passed_on: std::sync::OnceLock<PassedOnOnce>,
}

type ToldApart = (Vec<Arc<Declared>>, Vec<Import>);
type PassedOnOnce = (crate::elab::PassedOn, Vec<FileId>, Vec<Import>);

/// Rows of a table that need no listing: of definitions, data types and records that `module` declares under these names. (`module` and the levels are
/// empty where the kernel was not asked.)
#[derive(Debug)]
struct Declared {
    module: Arc<str>,
    passes: Passes,
    /// sorted by name, each with the number of levels of the `module` line above it
    all: Vec<(Box<str>, GlobalId, u32)>,
}

impl antt_text::show::Many for Declared {
    fn places(&self) -> usize {
        self.all.len()
    }

    fn place(&self, name: &str) -> Option<usize> {
        self.all.binary_search_by(|it| (*it.0).cmp(name)).ok()
    }

    fn name(&self, place: usize) -> Option<&str> {
        Some(&self.all[place].0)
    }

    fn number(&self, place: usize) -> u32 {
        self.all[place].1.0
    }

    fn takes(&self, place: usize, passes: &Passes) -> bool {
        let levels = self.all[place].2 as usize;
        !passes.all_given() || levels > 0 && levels == passes.levels().len()
    }
}

/// What the kernel holds for a row.
pub struct HeldAs {
    pub whole_name: String,
    /// how many levels the `module` line above it has
    pub levels: u32,
    pub sealed: bool,
}

pub(crate) type AsksTheKernel<'u> = &'u dyn Fn(GlobalId) -> Option<HeldAs>;

/// Names behind a qualifier that [`written_behind`] does not give one by one.
#[derive(Default)]
pub(crate) struct Unlisted<'u> {
    pub all: Vec<antt_text::show::Behind>,
    pub declared: Option<Apart<'u>>,
}

/// How rows that have their items' own names are told apart from the others, to stay unlisted. Those of the file `here`'s own table are left out.
#[derive(Clone, Copy)]
pub(crate) struct Apart<'u> {
    pub here: FileId,
    pub said: Said<'u>,
    /// `None`: nothing is going to be printed
    pub held: Option<AsksTheKernel<'u>>,
    /// whether a table that has a shelf is told apart too
    pub beside_a_shelf: bool,
    /// the tables whose rows are listed all the same
    pub but: &'u dyn Fn(&ModuleExports) -> bool,
    /// so is a table with an unlisted item of such a module
    pub but_of: &'u dyn Fn(&str) -> bool,
}

#[cfg(test)]
thread_local! {
    /// (test hook) How many rows of tables were gone through or copied.
    pub(crate) static ROWS_WALKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl OnceAsked {
    fn take_the_views(&mut self) -> Vec<Arc<ModuleExports>> {
        std::mem::take((self.views.get_mut()).unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}

impl Drop for OnceAsked {
    fn drop(&mut self) {
        free_tables(self.take_the_views());
    }
}

impl std::fmt::Debug for OnceAsked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OnceAsked")
    }
}

impl Clone for OnceAsked {
    fn clone(&self) -> OnceAsked {
        OnceAsked::default()
    }
}

impl Exports {
    /// `names`, put in order.
    pub fn new(mut names: Vec<Import>) -> Exports {
        names.sort_by(|a, b| a.spelling.cmp(&b.spelling));
        Exports(names, OnceAsked::default(), None, None)
    }

    pub(crate) fn and_later(&mut self, mut rows: Vec<Unseen>, missed: &Arc<AtomicBool>) {
        rows.sort_by(|a, b| a.row.spelling.cmp(&b.row.spelling));
        let (left, missed) = (rows.len().into(), Arc::clone(missed));
        self.3 = Some(Late {
            rows: Arc::new(NotLookedUp { rows, left, missed }),
            pub_alone: false,
            all: Default::default(),
        });
    }

    /// The rows that are still to be looked up, if the row `spelling` is one of them; or, with no spelling, if there are any.
    pub(crate) fn waits(&self, spelling: Option<&str>) -> Option<Missed> {
        let late = (self.3.as_ref()).filter(|it| it.rows.left.load(Ordering::Acquire) > 0)?;
        let at = match spelling {
            Some(it) => Some(late.spelled(it).filter(|it| it.1.found.get().is_none())?.0),
            None => None,
        };
        Some((Arc::clone(&late.rows), at))
    }

    /// The rows that were to be looked up later, whether they have been or not.
    pub(crate) fn late(&self) -> impl Iterator<Item = &Unseen> {
        self.3.iter().flat_map(Late::seen)
    }

    /// The one of [`Exports::late`] that is so spelled.
    pub(crate) fn late_row(&self, spelling: &str) -> Option<&Unseen> {
        Some(self.3.as_ref()?.spelled(spelling)?.1)
    }

    /// All rows but those that have not been looked up, in order. Among them are all constructors.
    pub(crate) fn at_hand(&self) -> Vec<&Import> {
        match self.3 {
            Some(_) => self.with_those_found(),
            None => self.iter().collect(),
        }
    }

    fn with_those_found(&self) -> Vec<&Import> {
        let found = self.late().filter_map(|it| Some(&it.found.get()?.0));
        let mut all = Vec::from_iter(self.0.iter().chain(found));
        all.sort_by_key(|it| &it.spelling);
        all
    }

    /// The spellings of all rows, in order.
    pub(crate) fn spellings(&self) -> Vec<&str> {
        if self.3.is_none() {
            return self.iter().map(|it| &*it.spelling).collect();
        }
        let rows = self.0.iter().chain(self.late().map(|it| &it.row));
        let mut all = Vec::from_iter(rows.map(|it| &*it.spelling));
        all.sort_unstable();
        all
    }

    pub(crate) fn and_those(&mut self, shown: Shown) {
        let (shown, (own, all)) = (Arc::new(shown), Default::default());
        (self.1, self.2) = (OnceAsked::default(), Some(OnAShelf { shown, own, all }));
    }

    /// Among them are all operators, all names that antt made, and all that denote an item of another module but for [`Exports::late`].
    pub(crate) fn not_on_a_shelf(&self) -> &[Import] {
        &self.0
    }

    pub(crate) fn shelf(&self) -> Option<&Arc<Shelf>> {
        self.2.as_ref().map(|it| &it.shown.0)
    }

    /// Those on the shelf that denote a sealed definition; with `unfold`, only those that may unfold it.
    pub(crate) fn sealed_on_the_shelf(&self, unfold: bool) -> impl Iterator<Item = &Import> {
        (self.2.iter()).flat_map(move |it| it.shown.all(it.own, (true, unfold)))
    }

    pub fn len(&self) -> usize {
        self.0.len() + self.2.as_ref().map_or(0, |it| it.shown.len()) + self.late().count()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
            && self.late().next().is_none()
            && (self.2.iter()).all(|it| it.shown.all(false, (false, false)).next().is_none())
    }

    /// Put one more export in: after those of its spelling that are there.
    pub fn insert(&mut self, i: Import) {
        let at = self.0.partition_point(|o| o.spelling <= i.spelling);
        self.0.insert(at, i);
        self.1 = OnceAsked::default();
        self.2.iter_mut().for_each(|it| it.all = Default::default());
        self.3.iter_mut().for_each(|it| it.all = Default::default());
    }

    /// Every export of that spelling: several when constructors share it.
    pub fn named(&self, spelling: &str) -> &[Import] {
        let from = self.0.partition_point(|i| i.spelling.as_str() < spelling);
        let rest = &self.0[from..];
        let found = &rest[..rest.partition_point(|i| i.spelling == spelling)];
        if let Some(late) = self.3.as_ref().filter(|_| found.is_empty())
            && let Some((_, it)) = late.spelled(spelling)
        {
            let row = it.found.get().map(|it| std::slice::from_ref(&it.0));
            late.rows.missed.fetch_or(row.is_none(), Ordering::Relaxed);
            return row.unwrap_or_default();
        }
        let shelf = self.2.as_ref().filter(|_| found.is_empty());
        let shelved = shelf.and_then(|it| it.shown.spelled(spelling, it.own));
        shelved.map_or(found, std::slice::from_ref)
    }
}

impl std::ops::Deref for Exports {
    type Target = [Import];
    fn deref(&self) -> &[Import] {
        if let Some(late) = &self.3 {
            if self.waits(None).is_some() {
                late.rows.missed.store(true, Ordering::Relaxed);
                return &self.0;
            }
            return (late.all)
                .get_or_init(|| self.with_those_found().into_iter().cloned().collect());
        }
        let Some(it) = &self.2 else { return &self.0 };
        it.all.get_or_init(|| {
            let shelved = it.shown.all(it.own, (false, false));
            Exports::new(self.0.iter().chain(shelved).cloned().collect()).0
        })
    }
}

impl<'a> IntoIterator for &'a Exports {
    type Item = &'a Import;
    type IntoIter = std::slice::Iter<'a, Import>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// A path that a text can write, and what the row that it comes to says ([`written_behind`]).
pub(crate) struct Reached {
    pub path: String,
    pub item: GlobalId,
    pub fixity: Option<Fixity>,
    /// [`Import::unfold`]
    pub unfold: bool,
    /// [`ModuleExports::passes`]
    pub passes: Passes,
}

/// What a text can write behind `q`, a name that it has for the module whose table is `table`: `q.x` for
/// each row `x` of the table, an item of that module or one that it passes on; and the same behind each module that the table has a row for,
/// `q.AA.x`, and so on down. A row that denotes several things (constructors that share a spelling) is left out; with `several` only such rows are given, once for each thing.
///
/// `asked` is told of each table whose rows are gone through, with the item beside its name (see below). `below` gives the table that a row which denotes a module leads to, in the view that
/// the caller goes by; `None`: no path goes down there. Only the rows of the items that `wanted` says yes to are given.
///
/// A name for a module may also mean an item that has members, and behind it the item's members come first. `beside`: such an item
/// for `q` itself, if there is one; further down the tables say it. `covers`: whether that item has a member spelled like the row, which is another thing
/// than what the row denotes. Such a row is left out: `q.x` would be read as the member.
///
/// With `unlisted`, a table's rows on a shelf are not given one by one: one entry of `unlisted` stands for them all, where it can; and so with the rows that [`Apart`] tells. For a text's header, those that may unfold a sealed definition are given all the same.
///
/// It goes level by level, and takes for each module the best way of the fewest names: all the ways behind one name begin alike, so a nearer name
/// hides them together, and no second one could ever be taken.
#[expect(
    clippy::disallowed_fields,
    clippy::disallowed_methods,
    reason = "whoever calls is told of each table by `asked`, and answers for what is written down"
)]
pub(crate) fn written_behind(
    (q, beside): (&str, Option<GlobalId>),
    (table, several): (&Arc<ModuleExports>, bool),
    asked: &dyn Fn(&ModuleExports, Option<GlobalId>),
    below: &dyn Fn(&ModuleExports, &ModuleRow) -> Option<Arc<ModuleExports>>,
    wanted: &dyn Fn(GlobalId) -> bool,
    covers: &dyn Fn(GlobalId, &Import) -> bool,
    mut unlisted: Option<&mut Unlisted<'_>>,
) -> Vec<Reached> {
    let mut names = Vec::new();
    let mut met: TextSet<String> = std::iter::once(table.module.clone()).collect();
    let mut level = vec![(q.to_string(), beside, Arc::clone(table))];
    while !level.is_empty() {
        // (by module: one way to each, or modules that pass one another on crosswise would double the ways at every level)
        type Way = (String, Option<GlobalId>, Arc<ModuleExports>);
        let mut next: std::collections::BTreeMap<String, Way> = Default::default();
        for (path, beside, table) in level {
            asked(&table, beside);
            // (the asker has been told, and what it makes of this counts for nothing)
            let waits = table.names.waits(None).is_some();
            let at_once = (unlisted.as_mut()).filter(|_| !(several || beside.is_some()));
            let shelf = table.behind(&path).filter(|_| !table.whole);
            let apart = (at_once.as_ref().and_then(|it| it.declared))
                .filter(|_| !waits)
                .filter(|it| table.names.shelf().is_none() || it.beside_a_shelf && shelf.is_some())
                .filter(|it| !(it.but)(&table))
                .map(|it| (it, table.declared_apart(&it)))
                .filter(|(it, (all, _))| !all.iter().any(|of| (it.but_of)(&of.module)));
            let (at_once, apart) = match (at_once, apart) {
                (Some(unlisted), Some((it, (declared, rest)))) => {
                    unlisted.all.extend(shelf.clone());
                    let (text, others): (Arc<str>, _) =
                        (path.as_str().into(), table.file != it.here);
                    let declared = declared.iter().filter(|_| others);
                    (unlisted.all).extend(declared.map(|it| antt_text::show::Behind {
                        text: Arc::clone(&text),
                        module: Arc::clone(&it.module),
                        passes: it.passes.clone(),
                        items: Arc::clone(it) as _,
                    }));
                    (None, Some(&rest[..]))
                }
                (at_once, _) => (at_once, None),
            };
            let shelved = at_once.zip(shelf).map(|(unlisted, it)| {
                unlisted.all.push(it);
                let unfold = table.names.sealed_on_the_shelf(true);
                Exports::new(table.names.0.iter().chain(unfold).cloned().collect())
            });
            let rows = match waits {
                true => &[],
                false => apart.unwrap_or_else(|| shelved.as_ref().unwrap_or(&table.names)),
            };
            #[cfg(test)]
            ROWS_WALKED.set(ROWS_WALKED.get() + rows.len());
            let rows = rows.chunk_by(|a, b| a.spelling == b.spelling);
            for row in rows.filter(|row| (row.len() > 1) == several).flatten() {
                if !is_made(row)
                    && wanted(row.global)
                    && !beside.is_some_and(|item| covers(item, row))
                {
                    names.push(Reached {
                        path: format!("{path}.{}", row.spelling),
                        item: row.global,
                        fixity: row.fixity,
                        unfold: row.unfold,
                        passes: table.passes(row),
                    });
                }
            }
            for row in (table.modules.iter()).filter(|row| !met.contains(&row.table.module)) {
                let Some(led_to) = below(&table, row) else {
                    continue;
                };
                let beside = table.item_beside(row);
                let path = format!("{path}.{}", row.spelling);
                let length = |path: &str| (path.chars().count(), path.to_string());
                match next.get_mut(&led_to.module) {
                    Some((best, ..)) if length(best) <= length(&path) => {}
                    Some(best) => *best = (path, beside, led_to),
                    None => _ = next.insert(led_to.module.clone(), (path, beside, led_to)),
                }
            }
        }
        met.extend(next.keys().cloned());
        level = next.into_values().collect();
    }
    names
}

/// Export sets by the names that a plug-in's module's text imports them under
/// ([`ModuleExports::reach`]).
#[derive(Clone, Default)]
pub struct Reach(Arc<InPieces<(Link, ReachedSet), A_PIECE>>);

/// So that a piece with its `Arc`'s counts fits a block of 512 bytes, a size that the allocator has.
const A_PIECE: usize = 20;

/// What the lists of [`Reach::with_sets_to_come`] share.
pub(crate) type ReachPieces = crate::pieces::Pieces<(Link, ReachedSet), A_PIECE>;

#[derive(Clone)]
pub(crate) enum ReachedSet {
    Held(Arc<ModuleExports>),
    /// of a module that had not been opened when the table was made (`crate::by_need::Late`)
    ToCome(Arc<SetToCome>),
}

/// The set comes when its module is opened, which is before anyone can go through the table to it.
pub(crate) struct SetToCome {
    pub module: String,
    pub file: FileId,
    pub set: std::sync::OnceLock<Arc<ModuleExports>>,
}

impl ReachedSet {
    fn set(&self) -> &Arc<ModuleExports> {
        match self {
            ReachedSet::Held(set) => set,
            ReachedSet::ToCome(late) => (late.set.get()).expect("what an import reaches is opened"),
        }
    }
}

impl Reach {
    pub fn new(reach: Vec<(String, Arc<ModuleExports>)>) -> Reach {
        let held = |(written, set)| (Link::new(written, None), ReachedSet::Held(set));
        Reach(Arc::new(Vec::from_iter(reach.into_iter().map(held)).into()))
    }

    pub(crate) fn with_sets_to_come(
        reach: Vec<(Link, ReachedSet)>,
        pieces: &mut ReachPieces,
    ) -> Reach {
        let mark = |(link, set): &(Link, ReachedSet)| match set {
            ReachedSet::Held(set) => (link.address(), Arc::as_ptr(set) as usize),
            ReachedSet::ToCome(late) => (link.address(), Arc::as_ptr(late) as usize),
        };
        Reach(Arc::new(pieces.cut(reach, mark)))
    }

    /// (Not public: a plug-in sees the sets that its module's text imports and no further, which is
    /// as far as a reader's cached file holds them: `crate::artifact::led_into`.)
    pub(crate) fn get(&self, written: &str) -> Option<&Arc<ModuleExports>> {
        (self.0.iter().find(|(w, _)| w.module() == written)).map(|(_, e)| e.set())
    }

    pub(crate) fn sets(&self) -> impl Iterator<Item = &Arc<ModuleExports>> {
        self.0.iter().map(|(_, e)| e.set())
    }

    /// Of each set: the name under which it is imported, its module, and that module's file.
    pub(crate) fn names(&self) -> impl Iterator<Item = (&str, &str, FileId)> {
        self.0.iter().map(|(written, set)| match set {
            ReachedSet::Held(set) => (&**written.module(), &*set.module, set.file),
            ReachedSet::ToCome(late) => (&**written.module(), &*late.module, late.file),
        })
    }

    /// Takes out the sets that this alone keeps, for [`free_tables`]: none while the table's other view shares the list.
    fn take(&mut self) -> impl Iterator<Item = Arc<ModuleExports>> + use<> {
        let alone = Arc::get_mut(&mut self.0).map(std::mem::take);
        (alone.into_iter().flat_map(InPieces::into_its_own)).filter_map(|(_, set)| match set {
            ReachedSet::Held(set) => Some(set),
            ReachedSet::ToCome(late) => Arc::into_inner(late)?.set.into_inner(),
        })
    }
}

/// (the names alone: a set shown whole would show those it holds, and so on down)
impl std::fmt::Debug for Reach {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let shown = self.names().map(|(written, module, _)| (written, module));
        f.debug_map().entries(shown).finish()
    }
}

/// Freed by a loop: a set holds those of its module's imports, as deep as a plug-in's modules
/// import one another.
impl Drop for Reach {
    fn drop(&mut self) {
        free_tables(self.take().collect());
    }
}

#[expect(clippy::disallowed_fields, reason = "the table's own code")]
impl ModuleExports {
    /// The module whose text declares this table: itself, or that of a named block.
    pub fn home(&self) -> &str {
        match self.block_in {
            0 => &self.module,
            bytes => &self.module[..bytes],
        }
    }

    /// Of a named block's table: its path in [`Self::home`].
    pub(crate) fn block_path(&self) -> Option<&str> {
        (self.block_in > 0).then(|| &self.module[self.block_in + 1..])
    }

    /// A file's table with those of all its named blocks, each from outside and whole, and after those to which it has rows.
    pub(crate) fn with_blocks(mut self, all: Vec<[Arc<ModuleExports>; 2]>) -> ModuleExports {
        let public = |it: &Self| it.names.0.iter().all(|it| it.public);
        assert!(all.iter().all(|it| public(&it[1])), "`pub` rows alone");
        let (mut seen, mut todo) = (TextSet::default(), vec![&self]);
        while let Some(table) = todo.pop() {
            let own = |it: &&ModuleRow| it.public && it.table.file == self.file;
            let own = table.modules.iter().filter(own).map(|it| &*it.table);
            todo.extend(own.filter(|it| seen.insert(&*it.module)));
        }
        // (from outside there is nothing to be had of the others)
        let marked = |[outside, whole]: &[Arc<Self>; 2]| match seen.contains(&*whole.module) {
            true => ([outside.clone(), whole.clone()], true),
            false => {
                let shut = self.lacks_its_block(whole.block_path().expect("a block's"));
                ([shut, whole.clone()], false)
            }
        };
        let blocks = all.iter().map(marked).collect();
        self.modules.3 = blocks;
        self
    }

    /// The tables of all its blocks, whole if this view is; each with whether `pub` rows lead to it.
    pub(crate) fn blocks(&self) -> impl Iterator<Item = (&Arc<ModuleExports>, bool)> {
        (self.modules.3.iter()).map(|it| (&it.0[usize::from(self.whole)], it.1))
    }

    /// This table, and those of the blocks to which it leads.
    pub(crate) fn and_its_blocks(&self) -> impl Iterator<Item = &ModuleExports> {
        let in_view = self.blocks().filter(|it| self.whole || it.1);
        std::iter::once(self).chain(in_view.map(|it| &**it.0))
    }

    /// The table of the block at `path`, from outside or whole.
    pub(crate) fn block(&self, path: &str, whole: bool) -> Option<&Arc<ModuleExports>> {
        let found = (self.modules.3.iter()).find(|it| it.0[0].block_path() == Some(path));
        found.map(|it| &it.0[usize::from(whole)])
    }

    /// With nothing but the names of the blocks to which no `pub` row leads.
    pub(crate) fn with_hidden_blocks_shut(mut self) -> ModuleExports {
        let shut = |it: &Block| match (it.1, it.0[0].block_path()) {
            (false, Some(path)) => ([(); 2].map(|()| self.lacks_its_block(path)), false),
            _ => it.clone(),
        };
        self.modules.3 = self.modules.3.iter().map(shut).collect();
        self
    }

    fn lacks_its_block(&self, path: &str) -> Arc<ModuleExports> {
        let mut it = ModuleExports::of_no_text(&format!("{}.{path}", self.module), self.file);
        (it.hidden, it.block_in) = (LeftOut::of_a_part(NotCarried::All), self.module.len());
        it.into()
    }

    /// [`Self::block`], or an empty table marked as lacking rows if an interface does not have the block.
    pub(crate) fn block_or_its_lack(&self, path: &str, whole: bool) -> Arc<ModuleExports> {
        (self.block(path, whole).cloned()).unwrap_or_else(|| self.lacks_its_block(path))
    }

    /// The same from outside, for a row of another module. One that is not `pub` may lead to a hidden block: its module stands below this one.
    pub(crate) fn block_for_a_row(&self, path: &str, public: bool) -> Arc<ModuleExports> {
        let hidden = |it: &&Block| !(public || it.1) && it.0[1].block_path() == Some(path);
        match self.modules.3.iter().find(hidden) {
            Some(it) => it.0[1].outside().into(),
            None => self.block_or_its_lack(path, false),
        }
    }

    /// Its rows that are still to be looked up.
    pub(crate) fn waits(&self) -> Option<Missed> {
        self.names.waits(None)
    }

    /// Whether the row of that spelling is still to be looked up.
    pub(crate) fn waits_for(&self, spelling: &str) -> bool {
        self.names.waits(Some(spelling)).is_some()
    }

    /// Whether it or one of its blocks was opened with rows to look up later.
    pub(crate) fn has_late_rows(&self) -> bool {
        (self.and_its_blocks()).any(|it| it.names.3.is_some())
    }

    /// The tables to which the rows that are so `spelled` lead.
    pub(crate) fn behind_rows(
        &self,
        spelled: impl Fn(&str) -> bool,
    ) -> impl Iterator<Item = &ModuleExports> {
        let rows = (self.modules.iter()).filter(move |it| spelled(it.spelling.characters()));
        rows.map(|it| &*it.table)
    }

    /// Every export of that spelling: several when constructors share it.
    pub fn named(&self, spelling: &str) -> Vec<&Import> {
        self.names.named(spelling).iter().collect()
    }

    /// The row of that spelling that denotes a module.
    pub fn module_named(&self, spelling: &Unmarked<'_>) -> Option<&ModuleRow> {
        self.modules.spelled(spelling.characters())
    }

    /// The item that is spelled like `row`, one of the rows that denote modules, if it has members: behind that spelling they come first.
    #[expect(clippy::disallowed_methods, reason = "the table's own code")]
    pub(crate) fn item_beside(&self, row: &ModuleRow) -> Option<GlobalId> {
        match self.names.named(row.spelling.characters()) {
            [item] if self.is_namespace(item) => Some(item.global),
            _ => None,
        }
    }

    /// The other files that declare what its rows denote, sorted. The first call's `file_of` decides: a global's file is the same for every caller.
    pub(crate) fn other_files(&self, file_of: impl Fn(GlobalId) -> FileId) -> &[FileId] {
        self.names.1.other_files.get_or_init(|| {
            let late = self.names.late().map(|it| it.of.2);
            let all = (self.names.0.iter().map(|row| file_of(row.global))).chain(late);
            let others: std::collections::BTreeSet<_> = all.filter(|it| *it != self.file).collect();
            others.into_iter().collect()
        })
    }

    /// Whether the module `viewer` sees every row of the module `module`: it is that module, or stands below it.
    pub fn seen_whole_from(module: &str, viewer: &str) -> bool {
        viewer
            .strip_prefix(module)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    }

    /// Of the whole table, what a module sees that is neither this one nor below it: the `pub` rows.
    pub fn outside(&self) -> ModuleExports {
        let (mut seen, left): (Vec<Import>, Vec<Import>) =
            (self.names.0.iter().cloned()).partition(|i| i.public);
        crate::hash::fit(&mut seen);
        for i in &mut seen {
            i.unfold &= !self.sealed.contains(&i.global);
        }
        let hidden = LeftOut::new(
            (left.into_iter().map(|i| i.spelling))
                .chain(
                    (self.names.late().filter(|it| !it.row.public))
                        .map(|it| it.row.spelling.clone()),
                )
                .chain((self.modules.iter().filter(|m| !m.public)).map(|m| m.spelling.to_string()))
                .chain(self.hidden.iter().map(str::to_string))
                .collect(),
        );
        let hidden = match self.hidden.1 {
            NotCarried::All => LeftOut::of_a_part(NotCarried::All),
            _ => hidden,
        };
        let namespaces = (seen.iter().map(|i| i.global))
            .filter(|g| self.namespaces.contains(g))
            .collect();
        let mut names = Exports::new(seen);
        names.2 = (self.names.2.clone()).map(|it| OnAShelf {
            all: Default::default(),
            ..it
        });
        names.3 = (self.names.3.clone()).map(|it| Late {
            pub_alone: true,
            all: Default::default(),
            ..it
        });
        let mut beside_a_child = self.beside_a_child.clone();
        beside_a_child.retain(|spelling| !names.named(spelling).is_empty());
        let mut modules =
            ModuleRows::new(self.modules.iter().filter(|m| m.public).cloned().collect());
        modules.3 = Arc::clone(&self.modules.3);
        ModuleExports {
            module: self.module.clone(),
            whole: false,
            file: self.file,
            names,
            modules,
            hidden,
            sealed: Set::new(),
            namespaces,
            beside_a_child,
            takes: self.takes,
            taken_at: self.taken_at.clone(),
            block_in: self.block_in,
            syntax: self.syntax.clone(),
            identity: self.identity.clone(),
            reach: self.reach.clone(),
        }
    }

    /// The table of a built-in module that has no text, before its rows are entered. `file`: where their sites lie.
    pub(crate) fn of_no_text(module: &str, file: FileId) -> ModuleExports {
        ModuleExports {
            module: module.to_string(),
            whole: false,
            file,
            names: Exports::new(Vec::new()),
            modules: ModuleRows::new(Vec::new()),
            hidden: LeftOut::default(),
            sealed: Set::new(),
            namespaces: Set::new(),
            beside_a_child: Vec::new(),
            takes: 0,
            taken_at: Default::default(),
            block_in: 0,
            syntax: Vec::new(),
            identity: String::new(),
            reach: Default::default(),
        }
    }

    /// A built-in module has no `mod` lines: a child of it is a `pub` row of its table. `table`: the child's, as any module sees it.
    pub(crate) fn has_the_child(&mut self, spelling: Unmarked<'_>, table: ModuleExports) {
        let child = ModuleRow {
            spelling: spelling.kept(),
            table: Arc::new(table),
            public: true,
        };
        self.modules = ModuleRows::new(self.modules.iter().cloned().chain([child]).collect());
    }

    /// The table, taken at `levels`: its own items get them, and what it passes on gets what its lines pass at them. `own`: whether the module declares an item.
    pub fn at(&self, levels: Passes, own: &dyn Fn(GlobalId) -> bool) -> ModuleExports {
        let mut table = self.clone();
        #[cfg(test)]
        ROWS_WALKED.set(ROWS_WALKED.get() + table.names.0.len());
        for row in &mut table.names.0 {
            row.own = own(row.global) && row.passes.is_empty();
        }
        if let Some(it) = &mut table.names.2 {
            (it.own, it.all) = (own(GlobalId(it.shown.0.ids().start)), Default::default());
        }
        (table.names.3.iter_mut()).for_each(|it| it.all = Default::default());
        table.taken_at = levels;
        table
    }

    /// [`Self::takes`], and 1 if the module takes terms too, else 0.
    pub(crate) fn takes_in_all(&self) -> (u32, u32) {
        (self.takes, self.names.named(PARAMETERS).len() as u32)
    }

    /// Whether it was taken with nothing for its terms, so that a line may still apply it.
    pub(crate) fn wants_its_terms(&self) -> bool {
        self.taken_at == Passes::wanting()
    }

    /// What `row` gives to its module, where this table was taken.
    pub(crate) fn takes_the_module_at(&self, row: &ModuleRow) -> Passes {
        (row.table.taken_at).at(self.takes_in_all(), &self.taken_at)
    }

    /// What a name that is taken from `row` passes to its item, where this table was taken.
    pub fn passes(&self, row: &Import) -> Passes {
        match row.own {
            true => self.taken_at.clone(),
            false => row.passes.at(self.takes_in_all(), &self.taken_at),
        }
    }

    /// The rows that are on no shelf: those that need no listing, by the module that declares them and what they pass to it; and the rest, among which are
    /// operators and what a line may unfold. The first caller's answer is kept, so the modules have to be finished, but for the asker's own.
    fn declared_apart(&self, how: &Apart<'_>) -> &ToldApart {
        // (what the asker's file declares may have no row yet)
        let own = self.file == how.here;
        let kept = &self.names.1.apart[how.held.map_or(2, |_| usize::from(own))];
        let apart = |it: &Import| {
            let (name, said) = (&it.spelling, how.said);
            let plain = !(is_made(it) || antt_text::atoms::has_a_hole(name))
                && said.is_declared_as(it.global, name)
                && (!own || said.file_of(it.global) == self.file);
            let passes = plain.then(|| self.passes(it))?;
            let Some(held) = how.held.filter(|_| !own) else {
                return Some((String::new(), passes, 0));
            };
            let held = held(it.global).filter(|held| !(held.sealed && it.unfold))?;
            let module = held.whole_name.strip_suffix(&**name)?.strip_suffix('.')?;
            Some((module.to_string(), passes, held.levels))
        };
        kept.get_or_init(|| {
            let (mut all, mut rest) = (Vec::<Declared>::new(), Vec::new());
            let mut of_a_module: TextMap<String, Vec<usize>> = Default::default();
            let listed = self
                .names
                .3
                .as_ref()
                .map_or(&self.names.0[..], |_| &self.names);
            for rows in listed.chunk_by(|a, b| a.spelling == b.spelling) {
                let told = (rows.len() == 1).then(|| apart(&rows[0])).flatten();
                let told = told.filter(|it| it.1.rows().next().is_none());
                let Some((module, passes, levels)) = told else {
                    rest.extend_from_slice(rows);
                    continue;
                };
                let those = of_a_module.entry(module.clone()).or_default();
                let k = those.iter().copied().find(|k| all[*k].passes == passes);
                let k = k.unwrap_or_else(|| {
                    those.push(all.len());
                    all.push(Declared {
                        module: module.into(),
                        passes,
                        all: Vec::new(),
                    });
                    all.len() - 1
                });
                (all[k].all).push((rows[0].spelling.as_str().into(), rows[0].global, levels));
            }
            (all.into_iter().map(Arc::new).collect(), rest)
        })
    }

    /// Of the rows for which `counts` gives a file: the whole names of those whose file has a `home`, those files, and the other rows. The first caller's answer is kept.
    pub(super) fn passed_on_once<'h>(
        &self,
        counts: &dyn Fn(&Import) -> Option<FileId>,
        home: &dyn Fn(FileId) -> Option<&'h str>,
    ) -> &PassedOnOnce {
        self.names.1.passed_on.get_or_init(|| {
            let (mut wholes, mut files, mut rest) = (Vec::new(), Vec::new(), Vec::new());
            let alone = self.names.0.chunk_by(|a, b| a.spelling == b.spelling);
            for row in alone.filter(|rows| rows.len() == 1).flatten() {
                let Some(file) = counts(row) else { continue };
                match home(file) {
                    Some(home) => {
                        wholes.push((format!("{home}.{}", row.spelling).into(), home.len()));
                        files.push(file);
                    }
                    None => rest.push(row.clone()),
                }
            }
            // (its whole name says where it was declared, and as what)
            for Unseen { of, row, .. } in self.names.late() {
                if row.public && self.passes(row).is_empty() && of.0[of.1 + 1..] == row.spelling {
                    wholes.push((of.0.as_str().into(), of.1));
                    files.push(of.2);
                }
            }
            wholes.sort();
            files.sort();
            files.dedup();
            (wholes.into(), files, rest)
        })
    }

    /// [`Self::at`], which many files and terms ask for alike: the last few are kept, so `own` has to say the same each time.
    pub(crate) fn kept_at(
        &self,
        levels: Passes,
        own: &dyn Fn(GlobalId) -> bool,
    ) -> Arc<ModuleExports> {
        let mut kept =
            (self.names.1.views.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        let view = match kept.iter().position(|it| it.taken_at == levels) {
            Some(k) => kept.remove(k),
            None => Arc::new(self.at(levels, own)),
        };
        kept.insert(0, Arc::clone(&view));
        kept.truncate(4);
        view
    }

    /// The rows on its shelf as they are written behind `path`, unless they pass terms.
    fn behind(&self, path: &str) -> Option<antt_text::show::Behind> {
        let it = self.names.2.as_ref()?;
        let passes = match it.own {
            true => self.taken_at.clone(),
            false => Passes::default().at(self.takes_in_all(), &self.taken_at),
        };
        passes.rows().next().is_none().then_some(())?;
        Some(antt_text::show::Behind {
            text: path.into(),
            module: self.module.as_str().into(),
            passes,
            items: Arc::clone(&it.shown) as _,
        })
    }

    /// Whether this view leaves out a row spelled `name`: the module has one, and whoever has the view does not see it.
    pub(crate) fn hides(&self, name: &str) -> bool {
        self.hidden.has(name)
    }

    /// ": it is private to `M` …" if this view leaves out a row spelled `name`, else nothing: for the end of a
    /// refusal that says that the module has no such name. (The module's name stands as a text writes it: a library called `package` is `«package»`.)
    pub(crate) fn if_hidden(&self, name: &str) -> String {
        match self.hidden.has(name) {
            true if self.block_in > 0 => crate::matter::scope::KEPT_BY_A_BLOCK.into(),
            true => format!(
                ": it is private to `{m}` and the modules below it; to be named from here it wants `pub` where `{m}` declares it or brings it in",
                m = crate::names::written(&self.module)
            ),
            false => String::new(),
        }
    }

    /// Whether export `i` opens a dotted namespace of its own (`R.f`, `Y.diag`): a record or a data sort
    /// ([`GlobalTable::namespaces`]).
    pub fn is_namespace(&self, i: &Import) -> bool {
        self.namespaces.contains(&i.global)
            || (self.names.shelf()).is_some_and(|it| it.is_a_record(i.global))
            || (self
                .names
                .3
                .iter()
                .filter_map(|it| it.spelled(&i.spelling)?.1.found.get()))
            .any(|it| it.1 && it.0.global == i.global)
    }
}

/// What one scope check asked of one view of another module's table ([`Asked`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AskedOfView {
    /// the spellings that it asked for, found or not
    pub spellings: std::collections::BTreeSet<String>,
    /// those of them of which it asked whether the view leaves them out. They count by name also where the view was gone through ([`LeftOut`])
    pub asked_if_left_out: std::collections::BTreeSet<String>,
    /// it went through the rows, or handed the table to code that may: then all that the view shows counts
    pub walked: bool,
    /// it may also have gone into the tables that the view leads to: then those count too
    pub went_on: bool,
    /// [`ModuleExports::block_in`]
    pub block_in: usize,
    /// a qualifier of the file's header stands for this view, or leads to it through rows that denote modules (`Q.AA`). What the
    /// file's reports print may be written behind it. So the display asks it for the own name of each item that they print, and which
    /// of its rows denote modules ([`Scoper::brought_for_good`])
    pub qualifies: bool,
    /// it asked for a spelling that is not there (other than for a warning), went through the table for a glob, or handed on the table or one that leads to it, where the view lacks rows ([`LeftOut::lacks_rows`]); or it asked a part that shows no rows how many levels its module takes; or a path ended with no table under a library that is not at hand
    pub in_vain: bool,
    /// why the module at which a path ended cannot be used in this run: it was stopped, its native extension is not enabled, or it is a root that cannot be had
    pub not_had: Option<Box<WhyNot>>,
}

/// What a scope check has asked of OTHER modules' tables, by module and view (the `pub` rows, all rows): what the module's cached file is
/// held to (`crate::records::ReadKind::Named`). The scope checker asks a table through this, and never by itself
/// (Clippy holds the crate to that: a table's fields and readers are on its lists), so what it learns of a table is written down as it learns it. What was looked
/// for and not found is written down too: it is asked again when the table has grown.
#[derive(Debug, Default)]
pub struct Asked {
    of: std::cell::RefCell<std::collections::BTreeMap<String, [AskedOfView; 2]>>,
    /// of the named blocks whose tables were met, [`ModuleExports::block_in`]
    blocks: std::cell::RefCell<TextMap<String, usize>>,
    /// [`Asked::for_what_only_a_refusal_tells`] is running
    for_the_help: std::cell::Cell<bool>,
    /// the items of which [`Asked::named`] has found a `pub` row
    pub(super) found_pub: std::cell::RefCell<Set<GlobalId>>,
    /// the modules that the last walk down a path has stepped into ([`Asked::steps_into`])
    trail: std::cell::RefCell<Vec<String>>,
    /// the module that it began at, if at a name of the header's ([`Asked::begins_at`])
    began_at: std::cell::RefCell<Option<String>>,
    /// the modules that the reading of names has led to, each with the place of the first name that did, and how ([`Walked`])
    led: std::cell::RefCell<std::collections::BTreeMap<String, (Span, Led)>>,
    /// the modules that the last walk down a path has asked for by their whole names ([`Asked::asks_for`]), before it went through a row
    asking: std::cell::RefCell<Vec<String>>,
    /// that walk has gone through a row that denotes a module ([`Asked::goes_through_a_row`]), and whether it has asked for a module since
    behind_a_row: std::cell::Cell<Option<bool>>,
    /// [`Asked::begins_behind_a_row`]
    route: std::cell::RefCell<Option<String>>,
    /// of each walk that was the reading of a name, the last that it asked for so ([`Asked::sought`])
    sought: std::cell::RefCell<std::collections::BTreeSet<String>>,
    /// the names that were so read ([`Asked::paths`])
    paths: std::cell::RefCell<Vec<PathRead>>,
    /// [`PathRead::after_a_refusal`] of the names that are read now
    pub(super) after_a_refusal: std::cell::Cell<bool>,
    /// the modules that the reading of a name of the text's body has stepped into, whose table a plug-in asked for, or whose table says that a
    /// member of a `pub ruleset` is `pub`, by their own names
    /// ([`Scoper::unused_leaves`]). Not what the header's own lines led into
    pub(super) stepped_into: std::cell::RefCell<std::collections::BTreeSet<String>>,
    /// the rows that were asked for and have not been looked up: then this check counts for nothing
    pub(super) missed: std::cell::RefCell<Vec<Missed>>,
}

/// A dotted name of a text whose reading asked for a module by the module's whole name ([`Asked::paths`]). Or what such a name stands for, behind `package`, where it begins at a
/// qualifier that a line took through a row: `lib.m.PP.B.x` for `PP.B.x` after `use lib.m.PP`. That is spelled nowhere in the text, and stands at the place of the name that was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathRead {
    /// its names as they are spelled, joined by dots, without the keyword `package`
    pub names: String,
    /// it is written behind `package`, or is read as if it were
    pub rooted: bool,
    pub at: Span,
    /// In a reading that goes on ([`Scoper::reading_on`]): it was read inside a use of a plug-in's syntax, after the plug-in had been told of a refusal that
    /// the reading went on past. If that refusal was for want of a module which is still to be fetched, the plug-in may never ask for
    /// this name's term again. So too below a refused `use` line, of a name whose meaning may go by it. A checked file does not state this
    pub after_a_refusal: bool,
}

/// A table of which [`Asked::all_of`] has written down that all of it counts. (But for the unfolding help, whose questions are not written
/// down: [`Asked::for_what_only_a_refusal_tells`] says why.)
#[derive(Clone, Copy)]
pub struct GoneThrough<'a, 't>(&'a Asked, &'t ModuleExports);

#[expect(
    clippy::disallowed_fields,
    reason = "only Asked::all_of makes one, and it writes down that all of the table counts"
)]
impl<'t> GoneThrough<'_, 't> {
    /// [`ModuleExports::names`].
    pub fn names(self) -> &'t [Import] {
        match self.0.misses(self.1, None) {
            true => &[],
            false => &self.1.names,
        }
    }

    /// The rows, for whoever looks for an item of `file`: of those that have not been looked up, only the ones for that file are missed.
    pub(crate) fn names_for(self, file: FileId) -> Vec<&'t Import> {
        if let Some((rows, _)) = self.1.waits() {
            let its = rows.left(None).filter(|it| it.1.of.2 == file);
            (self.0.missed.borrow_mut()).extend(its.map(|it| (Arc::clone(&rows), Some(it.0))));
        }
        self.1.names.at_hand()
    }

    /// The list of rows, for whoever does not need them all.
    pub(crate) fn some_names(self) -> &'t Exports {
        &self.1.names
    }

    /// [`ModuleExports::modules`].
    pub fn modules(self) -> &'t ModuleRows {
        &self.1.modules
    }

    /// Those that a glob brings: no named block of the table's own file, as no child.
    pub(crate) fn modules_of_a_glob(self) -> impl Iterator<Item = &'t ModuleRow> + use<'t> {
        let table = self.1;
        let own = move |it: &ModuleExports| it.block_in > 0 && it.home() == table.home();
        table.modules.iter().filter(move |row| !own(&row.table))
    }

    /// [`ModuleExports::syntax`].
    pub fn syntax(self) -> &'t [String] {
        &self.1.syntax
    }
}

impl AskedOfView {
    /// Of the views of the table `name`: the module whose file answers for them, and the path of the block there.
    pub(crate) fn at_home<'n>(name: &'n str, both: &[Self; 2]) -> (&'n str, Option<&'n str>) {
        match both[0].block_in | both[1].block_in {
            0 => (name, None),
            at => (&name[..at], Some(&name[at + 1..])),
        }
    }
}

#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_fields,
    reason = "the door itself: here each question is written down as it is put"
)]
impl Asked {
    fn of<R>(&self, t: &ModuleExports, note: impl FnOnce(&mut AskedOfView) -> R) -> R {
        if self.for_the_help.get() {
            return note(&mut AskedOfView::default());
        }
        let mut all = self.of.borrow_mut();
        if !all.contains_key(t.module.as_str()) {
            all.insert(t.module.clone(), Default::default());
        }
        let view = &mut all.get_mut(t.module.as_str()).expect("it is in")[usize::from(t.whole)];
        // (Any question put to a table that has syntax counts as going through it. One that has an identity or a reach and no syntax is
        // asked like any other, and `crate::session::entry::MayCite` records the one look at such a reach.)
        view.walked |= !t.syntax.is_empty();
        view.went_on |= !t.syntax.is_empty();
        view.block_in = t.block_in;
        note(view)
    }

    /// Whether the row `spelling` of `t`, or some row, has not been looked up. That is written down.
    fn misses(&self, t: &ModuleExports, spelling: Option<&str>) -> bool {
        let missed = t.names.waits(spelling);
        missed.map(|it| self.missed.borrow_mut().push(it)).is_some()
    }

    fn spelling(&self, t: &ModuleExports, spelling: &str) {
        self.of(t, |view| {
            view.in_vain |= t.hidden.lacks_rows()
                && t.names.named(spelling).is_empty()
                && t.modules.spelled(spelling).is_none();
            if !view.spellings.contains(spelling) {
                view.spellings.insert(spelling.to_string());
            }
        });
    }

    /// [`ModuleExports::named`].
    pub fn named<'t>(&self, t: &'t ModuleExports, spelling: &str) -> Vec<&'t Import> {
        self.spelling(t, spelling);
        if self.misses(t, Some(spelling)) {
            return Vec::new();
        }
        let rows = t.named(spelling);
        let public = (rows.iter()).filter(|i| i.public && !self.for_the_help.get());
        (self.found_pub.borrow_mut()).extend(public.map(|i| i.global));
        rows
    }

    /// Whether [`Asked::named`] gives some. None joins `found_pub`.
    pub(crate) fn has_a_row(&self, t: &ModuleExports, spelling: &str) -> bool {
        self.spelling(t, spelling);
        t.waits_for(spelling) || !t.names.named(spelling).is_empty()
    }

    /// What the row `spelling` passes, if it has not been looked up.
    pub(crate) fn passes_of_a_late_row(&self, t: &ModuleExports, spelling: &str) -> Option<Passes> {
        let late = t
            .names
            .late_row(spelling)
            .filter(|_| t.waits_for(spelling))?;
        self.spelling(t, spelling);
        Some(t.passes(&late.row))
    }

    /// The globals of those rows of the view `t` that count as looked at already: their spelling was asked for, or all of the view counts.
    pub(crate) fn has_asked_for(&self, t: &ModuleExports) -> Vec<GlobalId> {
        let of = self.of.borrow();
        let view = (of.get(t.module.as_str())).map(|views| &views[usize::from(t.whole)]);
        match view {
            Some(view) if view.walked => t.names.iter().map(|row| row.global).collect(),
            Some(view) => (view.spellings.iter())
                .flat_map(|spelling| t.names.named(spelling))
                .map(|row| row.global)
                .collect(),
            None => Vec::new(),
        }
    }

    /// Whether the rows of that spelling count as looked at already.
    pub(crate) fn has_asked(&self, t: &ModuleExports, spelling: &str) -> bool {
        let of = self.of.borrow();
        let view = (of.get(t.module.as_str())).map(|views| &views[usize::from(t.whole)]);
        view.is_some_and(|it| it.walked || it.spellings.contains(spelling))
    }

    /// [`ModuleExports::module_named`].
    pub fn module_named<'t>(
        &self,
        t: &'t ModuleExports,
        spelling: &Unmarked<'_>,
    ) -> Option<&'t ModuleRow> {
        self.spelling(t, spelling.characters());
        t.module_named(spelling)
            .inspect(|row| self.meets(&row.table))
    }

    /// [`ModuleExports::takes`], which is written down under a spelling of its own. A part that shows no rows does not say it, so to ask one is in vain.
    pub(crate) fn takes(&self, t: &ModuleExports) -> u32 {
        let spelling = crate::artifact::WHAT_IT_TAKES;
        self.of(t, |view| {
            view.in_vain |= t.hidden.1 == NotCarried::All;
            view.spellings.insert(spelling.to_string())
        });
        t.takes
    }

    /// [`Asked::named`] for a warning alone: the question is written down, but a part that lacks the row does not stop the check, and a row that is found does not join `found_pub`.
    pub(crate) fn named_for_a_warning<'t>(
        &self,
        t: &'t ModuleExports,
        spelling: &str,
    ) -> Vec<&'t Import> {
        self.of(t, |view| {
            view.spellings.contains(spelling) || view.spellings.insert(spelling.to_string())
        });
        match self.misses(t, Some(spelling)) {
            true => Vec::new(),
            false => t.named(spelling),
        }
    }

    /// [`ModuleExports::hides`].
    pub(crate) fn hides(&self, t: &ModuleExports, name: &str) -> bool {
        self.whether_left_out(t, name);
        t.hides(name)
    }

    fn whether_left_out(&self, t: &ModuleExports, name: &str) {
        self.spelling(t, name);
        self.of(t, |view| view.asked_if_left_out.insert(name.to_string()));
    }

    /// [`ModuleExports::if_hidden`].
    pub(crate) fn if_hidden(&self, t: &ModuleExports, name: &str) -> String {
        self.whether_left_out(t, name);
        t.if_hidden(name)
    }

    /// [`ModuleExports::is_namespace`]: what is written down of a spelling holds whether its rows have members
    /// (`crate::artifact::NameRow::namespace`).
    pub fn is_namespace(&self, t: &ModuleExports, i: &Import) -> bool {
        self.spelling(t, &i.spelling);
        t.is_namespace(i)
    }

    /// Whether the row `spelling` is among [`ModuleExports::beside_a_child`]. What is written down of a spelling holds that (`crate::artifact::NameRow::beside_a_child`).
    pub(crate) fn is_beside_a_child(&self, t: &ModuleExports, spelling: &str) -> bool {
        self.spelling(t, spelling);
        t.beside_a_child.iter().any(|it| it == spelling)
    }

    /// Whether [`ModuleExports::outside`] would leave `i`, a row of the view `t`, its right to unfold. What is written down of a spelling holds
    /// that (`crate::artifact::NameRow::sealed`). (A member's row is no row of `t`: the answer is then its own mark.)
    pub fn unfolds_outside(&self, t: &ModuleExports, i: &Import) -> bool {
        self.spelling(t, &i.spelling);
        #[expect(clippy::disallowed_fields, reason = "written down just above")]
        let sealed = t.sealed.contains(&i.global);
        i.unfold && !sealed
    }

    /// The table's rows and syntax, for whoever goes through them. Also called for what it writes down alone.
    pub fn all_of<'t>(&self, t: &'t ModuleExports) -> GoneThrough<'_, 't> {
        self.of(t, |view| (view.walked, view.went_on) = (true, true));
        GoneThrough(self, t)
    }

    /// Whether the table has syntax of that name. All of it counts; so does what it leads into, if a refusal `may_be_dropped` by a plug-in that goes by its words.
    pub(crate) fn has_syntax(&self, t: &ModuleExports, name: &str, may_be_dropped: bool) -> bool {
        self.has_names(t, may_be_dropped);
        t.syntax.iter().any(|it| it == name)
    }

    /// Whether the table has a name at all. As for [`Asked::has_syntax`].
    pub(crate) fn has_names(&self, t: &ModuleExports, may_be_dropped: bool) -> bool {
        self.of(t, |view| {
            (view.walked, view.went_on) = (true, view.went_on || may_be_dropped)
        });
        !t.names.is_empty()
    }

    /// [`Asked::all_of`], for a glob: a name that the table lacks is looked up elsewhere.
    pub(crate) fn globs<'t>(&self, t: &'t ModuleExports) -> GoneThrough<'_, 't> {
        self.of(t, |view| view.in_vain |= t.hidden.lacks_rows());
        t.modules.iter().for_each(|row| self.meets(&row.table));
        self.all_of(t)
    }

    /// [`Asked::all_of`], where the table goes to a plug-in or a host.
    pub(crate) fn hands_over(&self, t: &ModuleExports) {
        self.all_of(t);
        self.may_miss(t);
    }

    /// A plug-in or a host has `t`, and may go on from what it does not find there, or in a table that the rows of `t` lead to. The first of these that lacks rows counts as asked in vain.
    pub(crate) fn may_miss(&self, mut t: &ModuleExports) {
        while !t.hidden.lacks_rows() {
            let Some(at) = t.modules.2 else { return };
            t = &t.modules[at as usize].table;
        }
        self.of(t, |view| view.in_vain = true);
    }

    /// Nothing was found under `module`, a library or a module of one, of which this check has parts at most ([`AskedOfView::in_vain`]).
    pub(crate) fn finds_nothing_under(&self, module: &str) {
        if !self.for_the_help.get() {
            let mut all = self.of.borrow_mut();
            all.entry(module.to_string()).or_default()[0].in_vain = true;
        }
    }

    /// A path ended at `module`, which cannot be used in this run ([`AskedOfView::not_had`]).
    pub(crate) fn cannot_use(&self, module: &str, why: &WhyNot) {
        if !self.for_the_help.get() {
            let mut all = self.of.borrow_mut();
            all.entry(module.to_string()).or_default()[0].not_had = Some(Box::new(why.clone()));
        }
    }

    /// Whether something has been noted that stops the module ([`AskedOfView::in_vain`], [`AskedOfView::not_had`]).
    pub(crate) fn went_on_in_vain(&self) -> bool {
        (self.of.borrow().values().flatten()).any(|it| it.in_vain || it.not_had.is_some())
    }

    /// The rows of a table that a qualifier of the header stands for or leads to, for the list of what the file's reports may write behind it: those
    /// that denote items, and those that denote modules. The list holds every row. But it reaches a report only where the display asks how ONE
    /// item is written, and behind a qualifier an item is written by its own name or not at all (`Admit::brought`). So the session asks this view for the own
    /// name of each item that a report prints, and, where one prints any, which of its rows denote modules.
    pub(crate) fn behind_a_qualifier<'t>(
        &self,
        t: &'t ModuleExports,
    ) -> (&'t Exports, &'t ModuleRows) {
        self.of(t, |view| view.qualifies = true);
        self.misses(t, None);
        (&t.names, &t.modules)
    }

    /// Runs `work`, whose questions are not written down, since what it makes is told only of a declaration or a line that was refused, and a refusal is
    /// kept only while all that its module reaches is unchanged. It makes the lists that only the unfolding help reads, of what may stand on an `unfolding` line
    /// ([`Scoper::written_the_long_way`], [`Scoper::named_on_a_line`]), which go through every row of every table that the header names. Or it
    /// makes the note on a dotted name that is read as a projection ([`Scoper::projections`]), or finds out for a refusal whether something is
    /// named `package` ([`Scoper::no_path_behind_package`]), or guesses what a name that is not found was meant to be ([`Scoper::the_nearest_name`], [`Scoper::the_nearest_in`], [`Scoper::the_nearest_module_in`], [`Scoper::in_a_module`], [`Scoper::with_a_dash`]).
    pub(crate) fn for_what_only_a_refusal_tells<R>(&self, work: impl FnOnce() -> R) -> R {
        let was = self.for_the_help.replace(true);
        let made = work();
        self.for_the_help.set(was);
        made
    }

    /// Whether [`Asked::for_what_only_a_refusal_tells`] is running its work.
    pub(crate) fn is_for_what_only_a_refusal_tells(&self) -> bool {
        self.for_the_help.get()
    }

    /// A walk down a path sets out: what the last one stepped into is forgotten.
    pub(crate) fn sets_out(&self) {
        self.trail.borrow_mut().clear();
        self.began_at.borrow_mut().take();
        self.asking.borrow_mut().clear();
        self.behind_a_row.take();
        self.route.take();
    }

    /// The walk asks for the module `module`, a whole name: at the roots, or below a module by a `mod` line. Whether or not it is to be had.
    /// Behind a row it is noted only that the walk has asked.
    pub(crate) fn asks_for(&self, module: &str) {
        match self.has_gone_through_a_row() {
            true => self.behind_a_row.set(Some(true)),
            false => self.asking.borrow_mut().push(module.to_string()),
        }
    }

    /// Records a rooted path probe for the module loader when a glob row may cover a library whose
    /// list of roots was not given ahead of time (e.g. `MemoryModules`).
    pub(crate) fn probe_library_root(&self, names: String, at: Span) {
        if !self.for_the_help.get() {
            self.paths.borrow_mut().push(PathRead {
                names,
                rooted: true,
                at,
                after_a_refusal: self.after_a_refusal.get(),
            });
        }
    }

    /// The walk steps through a row that leads somewhere else than down the tree of `mod` lines: `BB` in `lib.A.BB.x`, after `pub use lib.B as BB`.
    pub(crate) fn goes_through_a_row(&self) {
        (self.behind_a_row).set(self.behind_a_row.get().or(Some(false)));
    }

    /// The walk begins at a qualifier that a `use` line took through such a row. `route`: the name, with the line's path in place of the qualifier, which is what is listed ([`PathRead`]).
    pub(crate) fn begins_behind_a_row(&self, route: String) {
        *self.route.borrow_mut() = Some(route);
    }

    /// Whether the walk has done so ([`Asked::goes_through_a_row`]).
    pub(crate) fn has_gone_through_a_row(&self) -> bool {
        self.behind_a_row.get().is_some()
    }

    /// `t` may come to be named among what was led into.
    pub(crate) fn meets(&self, t: &ModuleExports) {
        if t.block_in > 0 {
            (self.blocks.borrow_mut()).insert(t.module.clone(), t.block_in);
        }
    }

    /// The walk steps into the module `module`.
    pub(crate) fn steps_into(&self, module: &str) {
        self.trail.borrow_mut().push(module.to_string());
    }

    /// The walk begins at a name that stands for the module `module`, and not at the roots. The leaf that brought the name is then used, whether or not a table of the module is at hand
    /// ([`Scoper::unused_leaves`]). The module is not thereby one that the name led into ([`Walked`]).
    pub(crate) fn begins_at(&self, module: &str) {
        *self.began_at.borrow_mut() = Some(module.to_string());
    }

    /// The walk was the reading of the name at `at`: what it stepped into counts ([`Walked`]), and so does what it asked for ([`Asked::sought`]). Only a reader of names says this. Whoever
    /// walks a path for the words of a refusal, for a hint or for a printed spelling does not, so no module is listed that no name of the text
    /// led to.
    pub(super) fn was_the_reading_of(&self, name: means::Dotted<'_>, at: Span) {
        for module in std::mem::take(&mut *self.trail.borrow_mut()) {
            self.led_into(&module, at);
            self.stepped_into.borrow_mut().insert(module);
        }
        (self.stepped_into.borrow_mut()).extend(self.began_at.borrow_mut().take());
        // (The last alone: the walk only passed those before it. A reading that is refused may have gone one name past what the tree has. So which
        // modules a text's paths lead to is asked of the tree, by the names.)
        let read = |names: String, rooted: bool| PathRead {
            names,
            rooted,
            at,
            after_a_refusal: self.after_a_refusal.get(),
        };
        let last = std::mem::take(&mut *self.asking.borrow_mut()).pop();
        // (the loader follows a path through rows: one entry leads it to every module that was asked for behind them)
        if self.behind_a_row.take() == Some(true) || last.is_some() {
            self.paths.borrow_mut().push(match self.route.take() {
                Some(route) => read(route, true),
                None => read(name.names.to_string(), name.rooted),
            });
        }
        self.sought.borrow_mut().extend(last);
    }

    /// The reading of the name at `at` has led into the module `module` ([`Led::ByName`]).
    pub(crate) fn led_into(&self, module: &str, at: Span) {
        let module = (self.blocks.borrow().get(module)).map_or(module, |bytes| &module[..*bytes]);
        let mut led = self.led.borrow_mut();
        match led.get_mut(module) {
            Some((_, Led::ByName)) => {}
            // (what was known by an item alone is now named itself)
            Some(by_an_item) => *by_an_item = (at, Led::ByName),
            None => {
                led.insert(module.to_string(), (at, Led::ByName));
            }
        }
    }

    /// The name at `at` ends in an item that the module `module` declares ([`Led::ByAnItem`], unless a name has led into the module).
    pub(crate) fn names_an_item_of(&self, module: &str, at: Span) {
        if !self.led.borrow().contains_key(module) {
            (self.led.borrow_mut()).insert(module.to_string(), (at, Led::ByAnItem));
        }
    }

    /// The modules that the reading of names has led to, by name.
    pub fn walked(&self) -> Vec<Walked> {
        (std::mem::take(&mut *self.led.borrow_mut()).into_iter())
            .map(|(module, (at, by))| (module.into(), at, by))
            .map(|(module, at, by)| Walked { module, at, by })
            .collect()
    }

    /// Of each walk that was the reading of a name, the last module that it asked for by its whole name while it went down the tree of `mod` lines: where
    /// that way ended, failed, or went on through an alias. For a name that is read, that is the module that the loader finds for the same
    /// name, which has the tree alone to go by (`crate::session::tree::Tree::find_mentioned`). Where the walk fails it may stand a step
    /// further on, which does no harm: two readings' lists are compared only where nothing was refused, and else the list is asked only whether
    /// a module is on it that is a module by the tree. Sorted by name; the list is empty afterward. It has a module that
    /// could not be had, which [`Asked::walked`] lacks. It lacks the modules that a path only passes, and those behind an alias. Under a nearer
    /// binding of its first name a dotted name is no path, and asks for nothing.
    pub fn sought(&self) -> Vec<String> {
        std::mem::take(&mut *self.sought.borrow_mut())
            .into_iter()
            .collect()
    }

    /// The dotted names that were read as paths, as they are written, in the order in which antt read them: each name whose walk asked for a module
    /// by the module's whole name, at the roots, below `Prim`, or below a qualifier by a `mod` line, whether or not the module was to be
    /// had; or did so behind a row. Of a name that begins at a qualifier which a line took through a row, what it stands for ([`PathRead`]), and not the name as it is
    /// written. Which module such a name leads to goes by the
    /// tree of `mod` lines (`crate::session::tree::Tree::find_mentioned`). Under a
    /// nearer binding of its first name a dotted name is no path, and is not here. The list is empty afterward.
    pub fn paths(&self) -> Vec<PathRead> {
        std::mem::take(&mut *self.paths.borrow_mut())
    }

    /// All that was asked, by module; of each module the `pub` view, then the whole one.
    pub fn taken(&self) -> std::collections::BTreeMap<String, [AskedOfView; 2]> {
        std::mem::take(&mut self.of.borrow_mut())
    }

    /// Takes in what another check asked ([`Asked::taken`]): the scope check of a term that antt read for a front end's module
    /// ([`crate::session::entry::Entry::term`]).
    pub(crate) fn absorb(&self, asked: std::collections::BTreeMap<String, [AskedOfView; 2]>) {
        let mut all = self.of.borrow_mut();
        for (module, views) in asked {
            let held: &mut [AskedOfView; 2] = all.entry(module).or_default();
            for (held, view) in held.iter_mut().zip(views) {
                held.spellings.extend(view.spellings);
                held.asked_if_left_out.extend(view.asked_if_left_out);
                held.walked |= view.walked;
                held.went_on |= view.went_on;
                held.block_in |= view.block_in;
                held.qualifies |= view.qualifies;
                held.in_vain |= view.in_vain;
                held.not_had = held.not_had.take().or(view.not_had);
            }
        }
    }
}

/// What the loader has for a module: its table as the file that asks sees it, or why the file cannot have it.
pub type Loaded = Result<Arc<ModuleExports>, WhyNot>;

/// The modules a file may import, by the dotted name it writes: the loader has elaborated each
/// (or failed to, with the reason to report at the `import`).
pub type Available = TextMap<String, Result<Arc<ModuleExports>, String>>;

/// [`Available`] with each reason as data: what the session hands its scope checkers ([`Scoper::with_loaded`]).
pub type LoadedModules = TextMap<String, Loaded>;

/// `available` as a [`LoadedModules`]: of each reason no more is known than its words ([`WhyNot::InWords`]).
pub(crate) fn with_reasons_in_words(available: &Available) -> LoadedModules {
    let one = |(name, had): (&String, &Result<Arc<ModuleExports>, String>)| {
        let in_words = |words: &String| WhyNot::in_the_words_of_a_resolver(None, words.clone());
        (name.clone(), had.as_ref().map(Arc::clone).map_err(in_words))
    };
    available.sorted().map(one).collect()
}
