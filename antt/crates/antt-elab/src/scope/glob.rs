// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The glob, `use a.b.*` (docs/packaging.md §1.1): every name that the file may see of a module below its own.
//!
//! A glob makes the rows that a list of leaves would make, one for each row of the other module's table. What sets it apart is that it yields. A spelling that
//! the file names itself, by a declaration, a leaf that names it or a `mod` line, is not taken from a glob, whichever of the two is written first. So the globs
//! of a header are kept aside while its lines are read ([`Scoper::use_decl`]) and are read when the header has ended ([`Scoper::read_the_globs`]).

use super::*;

/// A glob of the header, as [`Scoper::use_decl`] keeps it.
pub(super) struct Glob {
    /// the longest beginning of its path that the loader made available, and where that stands
    pub(super) module: String,
    pub(super) module_at: Span,
    /// what stands between that module and the `.*`: names of rows that denote modules
    pub(super) rest: Option<String>,
    /// where the leaf's own part stands: a refusal of what the glob brings is reported there
    pub(super) at: Span,
    /// its line is marked `pub`, `unfoldable`
    pub(super) public: bool,
    pub(super) unfoldable: bool,
    /// by which a message states its path
    pub(super) mounts: antt_text::show::Mounts,
}

impl Glob {
    /// The path before the `.*`, for the words of a message: the module, and what stands behind it.
    fn spelled(&self) -> String {
        match &self.rest {
            Some(rest) => format!("{}.{rest}", self.module),
            None => self.module.clone(),
        }
    }

    /// That path as a message states it.
    fn path(&self) -> String {
        crate::names::shown(&self.mounts.written(&self.spelled())).into_owned()
    }
}

/// What a glob that was read to its end has brought into the file, for an editor: the resolution table has a row for each name that is written, and a glob
/// writes none.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GlobRead {
    /// where the glob's leaf stands: the occurrence of its own row of the resolution table
    pub at: Span,
    /// in the order in which it brought them
    pub brought: Vec<Brought>,
    /// the rows that it did not bring, since a leaf of the file names the very thing under that spelling: its marks have joined the leaf's, on the one row that
    /// the two lines make. (What else covers a glob's row is in neither list)
    pub joined: Vec<Brought>,
}

/// A row of another module's table that a glob or the header has brought, or whose like in this file a glob has joined. Its `site`, `kind` and `item` are those of the row that
/// the resolution table has for a leaf which names the same thing ([`Resolution`]).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Brought {
    pub spelling: String,
    pub site: Site,
    pub kind: ResKind,
    pub item: Option<GlobalId>,
    /// what the glob gives this file's row of the right to unfold ([`Import::unfold`]): its own part, whatever another line gives. A module's row has no such mark
    pub unfold: bool,
}

impl Brought {
    fn new(spelling: &str, to: impl Into<LeadsTo>, kind: ResKind, unfold: bool) -> Brought {
        let LeadsTo { site, item } = to.into();
        Brought {
            spelling: spelling.to_string(),
            site,
            kind,
            item,
            unfold,
        }
    }

    /// A row that denotes a module, which leads to the module's file as a whole.
    fn module(row: &ModuleRow) -> Brought {
        let top = Site {
            file: row.table.file,
            span: Span::new(0, 0),
        };
        Brought::new(row.spelling.characters(), top, ResKind::Module, false)
    }
}

/// The spellings that a file names itself, which no glob brings ([`Scoper::named_here`]). An item and a module may share a spelling,
/// so a leaf that names the one does not cover the other.
struct Named {
    /// what the file declares, and the items that its leaves bring, by their spellings
    items: TextSet<String>,
    /// the file's child modules, which cover an item of their characters too
    children: TextSet<Unmarked<'static>>,
    /// what covers a module: what the file declares, its child modules, and the modules that its leaves bring
    modules: TextSet<Unmarked<'static>>,
    /// the modules that the file's leaves bring, by their whole names. A module has one name in a file: the one that a leaf gives it
    brought: TextSet<String>,
}

/// For each spelling that a glob has brought, the path of the first glob that brought it: for the refusal of a second that brings something else.
#[derive(Default)]
struct CameBy {
    items: TextMap<String, String>,
    modules: TextMap<String, String>,
}

/// The module that `row` denotes, with the levels at which it takes it.
fn view_of(row: &ModuleRow) -> String {
    format!(
        "{} {}",
        row.table.module,
        row.table.taken_at.text(&|row| row.to_string())
    )
}

impl<'a, 't> Scoper<'a, 't> {
    /// A name that a refused leaf asks for, and no other leaf brings, is not to be read as the module that a glob has brought under it. The row stays, since the loader reads it off the header.
    fn shut_what_refused_leaves_ask_for(&mut self) {
        let brought = self.globs_read.iter().flat_map(|glob| &glob.brought);
        let modules = brought.filter(|row| row.kind == ResKind::Module);
        let modules = TextSet::from_iter(modules.map(|row| &*row.spelling));
        let header = self.frames.lines_mut(HEADER);
        for (_, asked, _) in &self.refused_leaves {
            let name = Unmarked::of(asked);
            if modules.contains(name.characters()) && !header.imports.asked().any(|it| it == asked)
            {
                header.qualifiers.remove(&name);
                header.through_rows.retain(|it| it.0 != name);
            }
        }
    }

    /// The header has ended: its globs are read, in written order. `decls` are the file's declarations. The order decides nothing. What the file names covers what
    /// any glob brings, two globs that bring one thing make one row, and two that bring different things under one spelling are refused.
    pub(super) fn read_the_globs(&mut self, decls: &[DeclId]) -> SResult<()> {
        if self.globs.is_empty() {
            return Ok(());
        }
        let named = self.named_here(decls);
        let mut came_by = CameBy::default();
        for glob in std::mem::take(&mut self.globs) {
            self.globs_read.push(GlobRead {
                at: glob.at,
                brought: Vec::new(),
                joined: Vec::new(),
            });
            // (an editor is told nothing of a glob that is refused, nor of those behind it, which are not read)
            self.read_a_glob(&glob, &named, &mut came_by)
                .inspect_err(|_| _ = self.globs_read.pop())?;
        }
        self.shut_what_refused_leaves_ask_for();
        Ok(())
    }

    /// What each glob of the header that was read to its end has brought, in written order; the list is empty afterward.
    pub fn globs_read(&mut self) -> Vec<GlobRead> {
        std::mem::take(&mut self.globs_read)
    }

    /// For an editor, each as a text writes it: the names that the header and the prelude bring, the names that stand for modules, and the names in each
    /// such module's table, as `M.x`.
    pub(crate) fn names_of_the_header(&self) -> Vec<Brought> {
        use crate::names::shown;
        let item = |name: &str, g| {
            let (site, kind) = (
                self.globals.for_the_editor(g),
                self.res_kind_for_the_editor(g),
            );
            Brought::new(name, site, kind, false)
        };
        let module = |name: &str, table: &ModuleExports| {
            let (file, span) = (table.file, Span::new(0, 0));
            Brought::new(name, Site { file, span }, ResKind::Module, false)
        };
        let holds = |at, name| (self.frames.means(name)).is_some_and(|it| it.own || it.at == at);
        let lines = Vec::from_iter(self.frames.outward()).into_iter().rev();
        let names = lines.flat_map(|(at, f)| {
            let names = f.lines.imports.spellings().filter(move |it| holds(at, it));
            names.map(move |name| (name, f.lines.imports.denotes(name)))
        });
        let items = (names.filter(|it| !self.the_host_refuses(it.0))).flat_map(|(name, meant)| {
            let meant = match meant {
                Some(Visible::Global(g)) => std::slice::from_ref(g),
                Some(Visible::Cons(all) | Visible::Ambiguous(all)) => all,
                _ => &[],
            };
            meant.iter().map(move |g| item(&shown(name), *g))
        });
        let mut all = Vec::from_iter(items);
        self.asked.for_what_only_a_refusal_tells(|| {
            for (name, table) in self.frames.qualifiers() {
                let (name, rows) = (shown(name), self.asked.all_of(table));
                let behind = |last: &str| format!("{name}.{}", shown(last));
                all.push(module(&name, table));
                all.extend((rows.names().iter()).map(|i| item(&behind(&i.spelling), i.global)));
                let modules = rows.modules().iter();
                all.extend(modules.map(|m| module(&behind(m.spelling.characters()), &m.table)));
            }
        });
        all
    }

    /// The glob that is being read brings `row`.
    fn has_brought(&mut self, row: Brought) {
        let glob = self.globs_read.last_mut().expect("a glob is being read");
        glob.brought.push(row);
    }

    /// The marks of the glob that is being read have joined those of this file's row for `row`, which a leaf made.
    fn has_joined(&mut self, row: Brought) {
        let glob = self.globs_read.last_mut().expect("a glob is being read");
        glob.joined.push(row);
    }

    /// What the file names itself, now that every other line of the header has been read: what it declares, further down too, its child modules, and what its
    /// leaves name. Not what an `open` line brings, which is no name of the module and hides a glob's name as it hides a leaf's. (A child covers an item as well: the loader takes the longest beginning of a path that
    /// is a module, so no path from outside would reach the item's row.)
    fn named_here(&self, decls: &[DeclId]) -> Named {
        let mut declared = self.declared_anywhere(decls);
        let line = self.whole.module_line().and_then(|it| match it {
            cst::Decl::Module { body, .. } => Some(&body.items[..]),
            _ => None,
        });
        let late = self.opened_by(line.unwrap_or(decls)).into_sorted();
        let public = |it: &(_, layers::Takes)| matches!(it.1, layers::Takes::Line(true, _));
        declared.extend(late.filter(|it| it.1.iter().any(public)).map(|it| it.0));
        let children: TextSet<Unmarked<'static>> = (self.declared_children().map(|c| c.kept()))
            .chain(self.given_children.iter().cloned())
            .collect();
        let items = (declared.iter().map(|name| name.to_string()))
            .chain(self.header().used.iter().map(|row| row.spelling.clone()))
            .chain(self.refused_leaves.iter().map(|leaf| leaf.1.clone()))
            .collect();
        // (a declaration covers a module of its name: [`takes_the_name`])
        let blocks = self.frames[FILE].blocks.sorted().map(|it| *it.0);
        let modules = (declared.iter().copied().chain(blocks))
            .map(|name| Unmarked::of(name).kept())
            .chain(children.sorted().cloned())
            .chain(
                self.header()
                    .used_modules
                    .iter()
                    .map(|row| row.spelling.clone()),
            )
            .collect();
        let brought = self.header().used_modules.iter().map(view_of).collect();
        Named {
            items,
            children,
            modules,
            brought,
        }
    }

    /// One glob: its module is found and held to stand below the file's own, and each row of its table makes a row here unless `named` has the spelling.
    fn read_a_glob(&mut self, glob: &Glob, named: &Named, came_by: &mut CameBy) -> SResult<()> {
        // (a glob stands in a module that has a child, of which no leaf is called unused: [`Self::unused_leaves`])
        self.leaves.push(HeaderLeaf {
            at: glob.at,
            name: String::new(),
            module: String::new(),
            items: Vec::new(),
            brought: None,
            counts: true,
            unfolds: false,
            through: None,
        });
        // the module that the path begins with is had, or not, as for a leaf that takes nothing from it
        self.import_line(&ImportWords {
            module: ModuleWord::of(ImportWord::given(&glob.module, glob.module_at)),
            settled: 0,
            qualifier: None,
            using: Vec::new(),
            public: glob.public,
            unfoldable: glob.unfoldable,
            form: None,
            written: None,
            applied: Vec::new(),
        })?;
        let table = self.table_of_a_glob(&glob.module, glob.rest.as_deref(), Some(glob.at));
        let table = table
            .or_else(|why| self.err(glob.at, format!("the glob of `{}`: {why}", glob.path())))?;
        let here = self.module_name.as_deref();
        if !here.is_some_and(|here| {
            table.module != here && ModuleExports::seen_whole_from(here, &table.module)
        }) {
            let not_below = match here {
                Some(here) => format!(
                    "`{}` does not stand below `{}`",
                    crate::names::written(&self.mounts.written(&table.module)),
                    crate::names::written(&self.mounts.written(here))
                ),
                None => "this text is no module, so none stands below it".to_string(),
            };
            return self.err(
                glob.at,
                crate::m![
                    format!(
                        "the glob of `{path}` is refused: `*` brings every name of a module below the file's own, and {not_below}. Name what is wanted, `from {line} use …`, or bring the module in, `",
                        path = glob.path(),
                        line = self.on_a_line(&glob.spelled()),
                    ),
                    crate::message::Import::module(&table.module).by_the_path(&glob.spelled()),
                    "`"
                ],
            );
        }
        // (for an editor the leaf's whole token, `a.b.*`, is the module's)
        let top = Site {
            file: table.file,
            span: Span::new(0, 0),
        };
        self.record(glob.at, top, ResKind::Module);
        // (from here on all that this view of the table says counts: the file's checked file is held to the whole of it)
        let rows = self.asked.globs(&table);
        let (names, modules) = (rows.names(), rows.modules_of_a_glob());
        let names = names.chunk_by(|a, b| a.spelling == b.spelling);
        for same in names.filter(|same| !is_made(&same[0])) {
            let spelling = &same[0].spelling;
            _ = self.some_given_child(|child| takes_the_name(spelling, child));
            // (a child covers an item of its name: [`takes_the_name`])
            match named.items.contains(spelling) || named.children.contains(&Unmarked::of(spelling))
            {
                true => self.joins_the_named_item(glob, &table, same),
                false => self.brings_an_item(glob, &table, same, &mut came_by.items)?,
            }
        }
        for row in modules {
            // (the loader goes by headers, which do not show that a leaf brings a block)
            let leaf = |it: &ModuleRow| it.spelling == row.spelling && it.table.block_in > 0;
            let covered = named.modules.contains(&row.spelling) && row.table.block_in == 0;
            if covered && self.header().used_modules.iter().any(leaf) {
                let name = crate::names::shown(row.spelling.characters());
                return self.err(glob.at, format!("this glob brings the module `{name}`, and a line brings a block under that name: bring the block in `as` another name"));
            }
            let row = &ModuleRow {
                table: self.taken_at(Arc::clone(&row.table), table.takes_the_module_at(row)),
                ..row.clone()
            };
            _ = self.some_given_child(|child| *child == row.spelling);
            match named.modules.contains(&row.spelling) {
                true => {
                    if self.joins_the_module(glob, row) {
                        self.has_joined(Brought::module(row));
                    }
                }
                false if named.brought.contains(&view_of(row)) => {}
                false => self.brings_a_module(glob, row, &mut came_by.modules)?,
            }
        }
        // (Syntax is not passed on, as by a leaf, and is left out in silence: a refusal would close every glob of a plug-in's module.)
        Ok(())
    }

    /// The table that a glob goes through: that of the module `module`, which the loader made available, or of the module that `rest` leads to from there, through
    /// rows that denote modules. `at`: where the glob stands, if this is the reading of it, which leads into those modules ([`Asked::led_into`]). `Err`: why
    /// there is no such table, in words that go on from the glob's text.
    fn table_of_a_glob(
        &self,
        module: &str,
        rest: Option<&str>,
        at: Option<Span>,
    ) -> Result<Arc<ModuleExports>, String> {
        let Some(Ok(table)) = self.available.get(Unmarked::of(module).characters()) else {
            return Err(format!(
                "module `{}` cannot be had",
                crate::names::written(&self.mounts.written(module))
            ));
        };
        let mut table = Arc::clone(table);
        for name in rest.into_iter().flat_map(|rest| rest.split('.')) {
            let Some(row) = self.asked.module_named(&table, &Unmarked::of(name)) else {
                let shown = crate::names::shown(&name);
                let what = match !self.asked.has_a_row(&table, name) {
                    true => format!("has no `{shown}` that can be named from here"),
                    false => format!("has `{shown}`, which is no module"),
                };
                // (the module's name as a text writes it)
                return Err(format!(
                    "`*` brings the names of a module, and module `{}` {what}{}",
                    crate::names::written(&self.mounts.written(&table.module)),
                    self.asked.if_hidden(&table, name)
                ));
            };
            if let Some(at) = at {
                self.asked.led_into(&row.table.module, at);
            }
            table = self.behind_the_row(&table, row, self.as_this_file_sees(&row.table));
        }
        match table.wants_its_terms() {
            true => Err("this module has parameters, and the arguments on this path don't reach it: list the names on a line that applies it".into()),
            false => Ok(table),
        }
    }

    /// What the glob passes on of the right to unfold the row `row` of `table`. A leaf marked `unfoldable` is refused if its row has no such right to
    /// pass on. A glob passes the right on where a row has it: one type in the module would else refuse the line.
    fn unfolds_through(&self, glob: &Glob, table: &ModuleExports, row: &Import) -> bool {
        glob.unfoldable && self.asked.unfolds_outside(table, row)
    }

    /// The rows `same` of `table`, all of one spelling, which the file names itself: they are not brought. But where a leaf names the very thing, the two
    /// lines make one row with the marks of both, as two leaves do, and the file may unfold the item if either line's row lets it.
    fn joins_the_named_item(&mut self, glob: &Glob, table: &ModuleExports, same: &[Import]) {
        for row in same {
            let unfold = self.unfolds_through(glob, table, row);
            let passes = self.levels_passed(table, row);
            let mine = |r: &&mut Import| {
                r.global == row.global && r.spelling == row.spelling && r.passes == passes
            };
            let mut joined = false;
            for mine in self.frames.lines_mut(HEADER).used.iter_mut().filter(mine) {
                mine.public |= glob.public;
                mine.unfold |= unfold;
                if row.unfold {
                    self.may_unfold.insert(row.global);
                }
                joined = true;
            }
            if joined {
                self.has_joined(self.row_for_the_editor(row, unfold));
            }
        }
    }

    /// What an editor is told of `row`, a row of another module's table, where the glob gives this file's row for the same thing `unfold`. Asking leaves no mark
    /// on what the cache holds the file to.
    fn row_for_the_editor(&self, row: &Import, unfold: bool) -> Brought {
        let (site, kind) = (
            self.globals.for_the_editor(row.global),
            self.res_kind_for_the_editor(row.global),
        );
        Brought::new(&row.spelling, site, kind, unfold)
    }

    /// The rows `same` of `table`, all of one spelling, which the file does not name itself: each makes a row here, as a leaf's would ([`Self::import_item`]).
    fn brings_an_item(
        &mut self,
        glob: &Glob,
        table: &ModuleExports,
        same: &[Import],
        came_by: &mut TextMap<String, String>,
    ) -> SResult<()> {
        let spelling = same[0].spelling.as_str();
        self.covers_no_library(glob, spelling)?;
        for row in same {
            // (one that wants the module's arguments cannot be named so)
            let passes = self.levels_passed(table, row);
            if !passes.all_given() {
                continue;
            }
            let unfold = self.unfolds_through(glob, table, row);
            self.notes_the_home_of(row.global, glob.at);
            self.has_brought(self.row_for_the_editor(row, unfold));
            if row.unfold {
                self.may_unfold.insert(row.global);
            }
            let joining = Import {
                spelling: spelling.to_string(),
                global: row.global,
                fixity: row.fixity,
                public: glob.public,
                unfold,
                passes,
                own: false,
            };
            #[expect(
                clippy::disallowed_methods,
                reason = "the ids are of rows of tables that this glob, or one before it, has gone through"
            )]
            let said = self.globals.looks().as_its_table_says();
            let data_type_of = |g: GlobalId| said.data_type_of(g);
            let clash = self.header().imports.clash(&joining, &data_type_of);
            // one thing by two globs is one row, with the marks of both (unless their fixities clash, E172)
            if clash.is_none()
                && (self.header().imports.held_against(spelling)).any(|m| m.global == row.global)
                && self.header().imports.passes(spelling, row.global) == joining.passes
            {
                let mine = |r: &&mut Import| r.global == row.global && r.spelling == spelling;
                for mine in self.frames.lines_mut(HEADER).used.iter_mut().filter(mine) {
                    mine.public |= glob.public;
                    mine.unfold |= unfold;
                }
                continue;
            }
            // (Nothing but an earlier glob has brought this spelling. Only constructors share one, and only where the order of the lines decides
            // nothing between them: [`Imports::clash`].)
            let both_constructors = |m: &layers::Member| {
                data_type_of(m.global).is_some() && data_type_of(row.global).is_some()
            };
            if !self
                .header()
                .imports
                .held_against(spelling)
                .all(both_constructors)
                || clash.is_some()
            {
                let name = crate::names::shown(&spelling);
                let first = came_by
                    .get(spelling)
                    .cloned()
                    .unwrap_or_else(|| glob.path());
                let message = if matches!(
                    clash,
                    Some((earlier, layers::Clash::Fixity(_))) if earlier == row.global
                ) {
                    format!(
                        "`{name}` comes by two globs with two fixities: the glob of `{first}` and that of `{}` bring it differently. Name the one that is meant, which covers both: `",
                        glob.path()
                    )
                } else {
                    format!(
                        "`{name}` comes by two globs and means two things: the glob of `{first}` brings one and that of `{}` another. Name the one that is meant, which covers both: `",
                        glob.path()
                    )
                };
                return self.err(
                    glob.at,
                    crate::m![
                        message,
                        crate::message::Import::of(&table.module, spelling)
                            .by_the_path(&glob.spelled()),
                        "`"
                    ],
                );
            }
            (self.frames.sorts).extend(data_type_of(row.global).map(|it| (row.global, it)));
            let header = self.frames.lines_mut(HEADER);
            header.used.push(joining.clone());
            (header.imports).enter(joining, Came::Asked, &data_type_of, &mut self.ops);
        }
        came_by
            .entry(spelling.to_string())
            .or_insert_with(|| glob.path());
        self.glob_items
            .entry(Unmarked::of(spelling).characters().to_string())
            .or_insert_with(|| glob.path());
        self.settle_what_is_shared(spelling, glob.at, HEADER);
        Ok(())
    }

    /// The row `row`, which denotes a module, under a spelling that this file has for a module already. Where that is the same module by a `use` line, the
    /// two lines make one row, `pub` if either is. Returns whether it is so.
    fn joins_the_module(&mut self, glob: &Glob, row: &ModuleRow) -> bool {
        let mine = |r: &&mut ModuleRow| r.spelling == row.spelling && view_of(r) == view_of(row);
        let mut joined = false;
        for mine in (self.frames.lines_mut(HEADER).used_modules.iter_mut()).filter(mine) {
            mine.public |= glob.public;
            joined = true;
        }
        joined
    }

    /// The row `row` of `table`, which denotes a module, under a spelling that the file does not name itself: it makes a row here, as a leaf that ends at it would.
    fn brings_a_module(
        &mut self,
        glob: &Glob,
        row: &ModuleRow,
        came_by: &mut TextMap<String, String>,
    ) -> SResult<()> {
        let (spelling, module) = (row.spelling.characters(), row.table.module.as_str());
        // (as a text writes it: a module may be brought under a reserved word, `«in»`)
        let shown = crate::names::shown(spelling);
        self.covers_no_library(glob, spelling)?;
        self.asked.led_into(module, glob.at);
        if let Some(first) = came_by.get(spelling) {
            if self
                .header()
                .qualifiers
                .get(&row.spelling)
                .is_some_and(|t| t.module == module && t.taken_at == row.table.taken_at)
            {
                // (where the name meant the module before any glob was read, no glob has made a row)
                if self.joins_the_module(glob, row) {
                    self.has_brought(Brought::module(row));
                }
                return Ok(());
            }
            return self.err(
                glob.at,
                format!(
                    "`{shown}` comes by two globs and means two modules: the glob of `{first}` brings one and that of `{path}` brings `{module}`. Name the one that is meant, which covers both: `use {line}.{shown}`",
                    path = glob.path(),
                    module = crate::names::written(module),
                    line = self.on_a_line(&glob.spelled()),
                ),
            );
        }
        // (the loader goes by the header's text, which does not show this name: it is told what a path that goes down from it stands for)
        let as_written = format!("{}.{spelling}", glob.spelled());
        (self.frames.lines_mut(HEADER).through_rows).push((row.spelling.clone(), as_written));
        let word = ModuleWord {
            name: row.spelling.clone(),
            at: glob.at,
        };
        let new = self
            .qualifier_is_new(&word, module, &row.table)
            .map_err(|mut refusal| {
                let path = glob.path();
                let whose = format!(
                    "the glob of `{path}` brings the module `{}` as `{shown}`: ",
                    crate::names::shown(&self.mounts.written(module))
                );
                refusal.message.prepend(whose);
                refusal.message.append(format!(
                    ". A line that names the module covers what the globs bring: `use {}.{shown}`",
                    self.on_a_line(&glob.spelled())
                ));
                refusal
            })?;
        if new {
            let (name, table) = (&row.spelling, &row.table);
            self.enter_a_module((name, glob.at), table, Arc::clone(table), glob.public);
            self.has_brought(Brought::module(row));
            self.glob_modules
                .entry(row.spelling.characters().to_string())
                .or_insert_with(|| glob.path());
        }
        came_by.insert(spelling.to_string(), glob.path());
        Ok(())
    }

    /// `Err` if `spelling`, which `glob` would bring, is the first name of a `use` line of this header that was read among the libraries. What a glob brings is in the module's scope,
    /// and so nearer than a library. But which modules a file needs is read off its header with nothing checked, and the header does not show what a glob brings.
    /// So a declaration of that spelling is told ([`Self::check_fresh`]).
    fn covers_no_library(&self, glob: &Glob, spelling: &str) -> SResult<()> {
        if !self.read_as_libraries.contains(&Unmarked::of(spelling)) {
            return Ok(());
        }
        self.finds(
            glob.at,
            crate::matter::scope::Finding::GlobCoversALibrary {
                glob: Self::as_it_is_kept(&glob.path()),
                name: Self::as_it_is_kept(&crate::names::shown(spelling)),
            },
        )
    }

    /// For the refusal of a `use` path whose first name `first` is nothing that such a path begins with: if a glob of this header brings that name, how the path is
    /// to begin instead. Which modules a file needs is read off its header with nothing checked, and the header does not show what a glob brings.
    #[cold]
    #[inline(never)]
    pub(super) fn begins_with_what_a_glob_brings(
        &self,
        first: &str,
    ) -> Option<Box<crate::matter::scope::BroughtByAGlobAlone>> {
        let brought_by = |leaf: &cst::UseLeaf| {
            let mut whole = self.path_from_a_library_on(leaf).0;
            whole.truncate(whole.len() - ".*".len());
            let leaf = Leaf {
                whole: &whole,
                within: whole.len(),
                settled: 0,
                syntax: false,
                alias: None,
                at: self.span(leaf.path),
                public: false,
                unfoldable: false,
                form: Some(LeafForm::Module),
                applied: Vec::new(),
                written: None,
            };
            let line = self.words_of_a_leaf(&leaf, |_| leaf.at).ok()?;
            let rest = line.using.first().map(|item| item.name.text);
            let table = (self.table_of_a_glob(line.module.name.characters(), rest, None)).ok()?;
            let plain = Unmarked::of(first);
            let brings = self.asked.has_a_row(&table, first)
                || self.asked.module_named(&table, &plain).is_some();
            brings.then(|| self.brought_by_a_glob_alone(&whole, &table, first))
        };
        let leaves = self.cst.uses();
        let mut globs = leaves.iter().filter(|leaf| leaf.glob(self.src, self.toks));
        (self.asked).for_what_only_a_refusal_tells(|| globs.find_map(brought_by))
    }
}
