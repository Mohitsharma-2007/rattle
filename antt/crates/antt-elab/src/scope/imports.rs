// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! `use` and `mod` lines (docs/packaging.md §1).

use super::*;

impl<'a, 't> Scoper<'a, 't> {
    /// `mod B`: the child's name is a row of this module's table, so nothing else here may have its spelling.
    /// (That the child's file is there is the session's to see.)
    /// Never inlined: its one caller is [`Self::block_decls`], whose frame is on the stack once for each level of a nest of blocks, and what this function's refusals are made of would lie
    /// in that frame.
    #[inline(never)]
    pub(super) fn mod_decl(&mut self, name: TokIx, public: bool) -> SResult<()> {
        let child = Unmarked::of(self.text(name));
        let text = child.characters();
        // (a segment of a module's name, which is held to less than a name that stands in a term: it is written
        // before a dot alone)
        if let Err(why) = crate::project::check_module_segment(text) {
            return self.err(self.span(name), why);
        }
        if self.children_named.contains(text) {
            return self.err(
                self.span(name),
                format!("`mod {}` is written twice", crate::names::written(text)),
            );
        }
        // (a `use` line above that brings this very child under its own name is the same thing under the same name)
        let own = self.module_name.as_deref().map(|m| format!("{m}.{text}"));
        let own = own.map(|own| self.mounted_as(&own).map_or(own, |it| it.1.clone()));
        if let Some(made_by) = self.row_spelled_for(RowFor::ModLine(&child), own.as_deref()) {
            return self.finds_cold(self.span(name), |_| {
                crate::matter::scope::Finding::AlreadyANameOfThisModule {
                    name: Self::name_spelling(text),
                    made_by,
                    wanted_for: crate::matter::scope::WantedFor::AModLine,
                }
            });
        }
        if let Some((_, why)) = self.absent.iter().find(|(a, _)| a == text) {
            let here = self.module_name.as_deref().unwrap_or("…");
            return self.err(
                self.span(name),
                // (the two names as a text writes them; the file's as the folder has it)
                format!(
                    "module `{}`: {why}. `mod {}` declares the child whose text stands in this module's folder, as `{text}.antt` or `{text}/Lib.antt` (the folder is named after this file; a `Lib.antt` lies in it)",
                    crate::names::written(&self.mounts.written(&format!("{here}.{text}"))),
                    crate::names::written(text)
                ),
            );
        }
        self.children.push((name, public));
        self.children_named.insert(text.to_string());
        Ok(())
    }

    /// What makes `name` a row of this module's table already, if something in the header does: a `use` line or a
    /// `mod` line. A `use` of the module `but` under its own child's name is passed over: it is the same thing
    /// under the same name.
    pub(super) fn row_spelled(
        &self,
        name: &str,
        but: Option<&str>,
    ) -> Option<crate::matter::scope::MadeARow> {
        self.row_spelled_for(RowFor::Declaration(name), but)
    }

    /// The children that the `mod` lines read so far declare.
    pub(super) fn declared_children(&self) -> impl Iterator<Item = Unmarked<'_>> {
        (self.children.iter()).map(|(c, _)| Unmarked::of(self.text(*c)))
    }

    /// [`Self::row_spelled`], by what the row is to be made for ([`RowFor`]).
    pub(super) fn row_spelled_for(
        &self,
        row_for: RowFor<'_>,
        but: Option<&str>,
    ) -> Option<crate::matter::scope::MadeARow> {
        use crate::matter::scope::MadeARow;
        let an_item_has_it = |item: &str| match row_for {
            RowFor::Declaration(name) | RowFor::Definition(name) => item == name,
            RowFor::ModLine(name) => takes_the_name(item, name),
            RowFor::ModuleBrought(_) => false,
        };
        let a_module_has_it = |module: &Unmarked<'_>| match row_for {
            RowFor::Declaration(name) | RowFor::Definition(name) => takes_the_name(name, module),
            RowFor::ModLine(name) | RowFor::ModuleBrought(name) => name == module,
        };
        if self.rows().any(|r| an_item_has_it(&r.spelling)) {
            return Some(MadeARow::AUseLineBringsIt);
        }
        let at_the_top = self.frames.join_the_file();
        // (a line can bring no other module under a child's name; a child that is given can come with the text as it was, and stays refused)
        if matches!(row_for, RowFor::Definition(_))
            && at_the_top
            && self.declared_children().any(|c| a_module_has_it(&c))
            && !self.some_given_child(a_module_has_it)
        {
            return None;
        }
        if let Some(row) = (self.module_rows()).find(|r| a_module_has_it(&r.spelling))
            && but != Some(row.table.module.as_str())
        {
            return Some(match self.holds_the_block(&row.table) {
                true => MadeARow::ANamedBlock,
                false => MadeARow::AUseLineBringsAModuleUnderIt,
            });
        }
        if self.in_a_named_block() {
            return None;
        }
        if let RowFor::ModuleBrought(name) = row_for {
            self.a_line_brings(name);
        }
        let own_child = |c: &Unmarked<'_>| {
            (self.module_name.as_deref()).is_some_and(|m| {
                but.and_then(|b| b.strip_prefix(m)?.strip_prefix('.')) == Some(c.characters())
                    || (self.mounted_as(&format!("{m}.{c}"))).is_some_and(|it| Some(&*it.1) == but)
            })
        };
        // (a `mod` line that is written twice is told so by [`Self::mod_decl`])
        if matches!(row_for, RowFor::ModLine(_)) {
            return None;
        }
        // TODO: a type beside a child of its name
        if !matches!(row_for, RowFor::Definition(_))
            && (self.declared_children()).any(|c| a_module_has_it(&c) && !own_child(&c))
        {
            return Some(MadeARow::AModLineDeclaresAChild);
        }
        if self.some_given_child(|c| a_module_has_it(c) && !own_child(c)) {
            return Some(MadeARow::TheLibraryHasAChild);
        }
        None
    }

    /// Whether the loader has made a module available under `path`, a beginning of the path of `leaf`. That is a module's own name, or a way that goes down by `mod` lines from a row which
    /// denotes a module. The loader found such a way in the modules' headers: it counts only if their tables lead to the same module.
    fn leads_to_a_module(&self, path: &str, leaf: &Leaf<'_>) -> bool {
        let module = match self.available.get(path) {
            None => return false,
            Some(Ok(table)) if table.module == path => return true,
            Some(found) => found.as_ref().ok().map(|table| &table.module),
        };
        let (mut here, mut table): (String, Option<Arc<ModuleExports>>) = Default::default();
        let (mut end, mut by_a_row, mut by_rows) = (0, [false; 2], false);
        for name in path.split('.') {
            end += name.len();
            let row =
                (table.as_ref()).and_then(|t| self.asked.module_named(t, &Unmarked::of(name)));
            by_a_row = [by_a_row[1], row.is_some()];
            by_rows |= row.is_some();
            (here, table) = match row {
                Some(row) => (
                    row.table.module.clone(),
                    Some(self.as_this_file_sees(&row.table)),
                ),
                None => {
                    let below = format!("{here}{}{name}", if here.is_empty() { "" } else { "." });
                    let below = self.mounted_as(&below).map_or(below, |it| it.1.clone());
                    let had = self
                        .available
                        .get(&path[..end])
                        .and_then(|had| had.clone().ok());
                    let had = had.filter(|table| table.module == below);
                    (below, had)
                }
            };
            if table.is_some() {
                self.asked.led_into(&here, leaf.at);
            }
            end += 1;
        }
        // (Syntax is not taken through a row. Right behind a row the last name may be a member of an item of the row's spelling.)
        let all = path == Unmarked::of(leaf.whole).characters();
        let held_back = all && by_a_row[0] && leaf.form != Some(LeafForm::Module);
        // (a host may hand a table over under a name of its own)
        let by_itself =
            || !(path.match_indices('.')).any(|(dot, _)| self.available.contains_key(&path[..dot]));
        match module {
            _ if here == path => module.is_none() || by_itself(),
            _ => {
                !(held_back || leaf.syntax && by_rows)
                    && module.is_none_or(|module| here == *module)
            }
        }
    }

    /// The table of the module of which a row shows `shown`, as this file sees it: who may see a name goes by where the reader stands, whatever the path.
    pub(super) fn as_this_file_sees(&self, shown: &Arc<ModuleExports>) -> Arc<ModuleExports> {
        if let Some(here) = self.view_of_a_block(shown) {
            return here;
        }
        match self.available.get(shown.home()) {
            Some(Ok(own_view)) if self.sees_the_whole_of(shown.home()) => {
                match shown.block_path() {
                    Some(path) => Arc::clone(own_view.block(path, true).unwrap_or(shown)),
                    None => Arc::clone(own_view),
                }
            }
            _ => Arc::clone(shown),
        }
    }

    /// What a name that is taken from `row` of `table` passes. A constructor gets its arguments from its type.
    pub(super) fn levels_passed(&self, table: &ModuleExports, row: &Import) -> Passes {
        match self.is_a_constructor(row.global) {
            true => Passes::default(),
            false => table.passes(row),
        }
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the id is of a row that a line asked a table for"
    )]
    pub(super) fn is_a_constructor(&self, g: GlobalId) -> bool {
        let said = self.globals.looks().as_its_table_says();
        said.data_type_of(g).is_some()
    }

    /// `passes`, unless it needs the parameters of a module on the way to `name`, at `at`, which was not applied.
    pub(super) fn all_given(&self, passes: Passes, (name, at): (&str, Span)) -> SResult<Passes> {
        match passes.all_given() || self.brings_nothing {
            true => Ok(passes),
            false => self.finds_cold(at, |_| {
                crate::matter::scope::Finding::PassedOnAtLevelsThatAreNotGiven {
                    name: Self::as_it_is_kept(name),
                }
            }),
        }
    }

    /// `table`, taken at `levels`.
    pub(super) fn taken_at(&self, table: Arc<ModuleExports>, levels: Passes) -> Arc<ModuleExports> {
        // (a row for a block hands on what its table is given, and has not marked the block's own rows)
        if table.taken_at == levels && (table.block_in == 0 || !levels.is_same()) {
            return table;
        }
        let table = self.view_of_a_block(&table).unwrap_or(table);
        if self.holds_the_block(&table) && table.taken_at == levels {
            return table;
        }
        let mut views = self.views.borrow_mut();
        let made = |(of, view): &&(Arc<ModuleExports>, Arc<ModuleExports>)| {
            Arc::ptr_eq(of, &table) && view.taken_at == levels
        };
        if let Some((_, view)) = views.iter().find(made) {
            return Arc::clone(view);
        }
        let own = |g| self.globals.file_of(g) == table.file;
        // (`==` passes over `Passes::fewest`, which only steps that give terms have)
        let kept = levels.rows().next().is_none();
        let view = match kept {
            true => table.kept_at(levels, &own),
            false => Arc::new(table.at(levels, &own)),
        };
        views.push((table, Arc::clone(&view)));
        view
    }

    /// `seen`, the table of the module that `row` of `from` denotes, at the levels at which that row takes it.
    pub(super) fn behind_the_row(
        &self,
        from: &ModuleExports,
        row: &ModuleRow,
        seen: Arc<ModuleExports>,
    ) -> Arc<ModuleExports> {
        self.behind_the_terms_of(from, self.taken_at(seen, from.takes_the_module_at(row)))
    }

    /// `table`, to which a path goes on from the table `from`. If that was given terms, and this one takes terms and gets none, its names want them.
    pub(super) fn behind_the_terms_of(
        &self,
        from: &ModuleExports,
        table: Arc<ModuleExports>,
    ) -> Arc<ModuleExports> {
        let given = from.taken_at.rows().next().is_some() || from.wants_its_terms();
        match given && table.taken_at.is_empty() && self.asked.has_a_row(&table, PARAMETERS) {
            true => self.taken_at(table, Passes::wanting()),
            false => table,
        }
    }

    /// `table`, to which the first `names` names of the line's path lead: taken at the line's levels, if it is the module that the line applies.
    fn as_applied(
        &self,
        i: &ImportWords<'_>,
        names: usize,
        table: Arc<ModuleExports>,
    ) -> SResult<Arc<ModuleExports>> {
        let mut here = i.applied.iter().filter(|it| it.names == names);
        let Some(applied) = here.next() else {
            return Ok(table);
        };
        applied.owed.set(false);
        let table = (here.next().into_iter()).try_fold(table, |table, it| {
            self.applied_to(table, it.levels.clone(), it.at)
        })?;
        self.applied_to(table, applied.levels.clone(), applied.at)
    }

    /// `table`, to which the line whose path stands at `at` gives `passes`.
    pub(super) fn applied_to(
        &self,
        table: Arc<ModuleExports>,
        passes: Passes,
        at: Span,
    ) -> SResult<Arc<ModuleExports>> {
        use crate::matter::scope::Finding;
        use antt_terms::level::{Level, LevelParam};
        // (what the place shares with a block comes first)
        let shared = self.shared_with_a_block(&table, passes.gives_terms(), at)?;
        let takes = self.asked.takes(&table) - shared.unwrap_or(0);
        let (given, module) = (passes.levels().len(), || self.module_had(&table));
        if shared.is_none() && !table.taken_at.is_empty() && !table.wants_its_terms() {
            let module = module();
            return self.finds(at, Finding::ModuleIsAppliedAlready { module });
        }
        if passes.is_same() {
            let line = |table: &ModuleExports| {
                let terms = self.asked.named(table, PARAMETERS);
                (self.asked.takes(table), terms.first().map(|it| it.global))
            };
            let first = self.parameters_of.get_or_init(|| Arc::clone(&table));
            if line(first) != line(&table) {
                let (module, first) = (module(), self.module_had(first));
                return self.finds(at, Finding::TwoDotsForOtherParameters { module, first });
            }
        } else if takes as usize != given && !passes.gives_terms() {
            let module = module();
            let finding = Finding::WrongNumberOfLevelsForAModule {
                module,
                takes: takes as usize,
                given,
            };
            return self.finds(at, finding);
        }
        let before = (0..shared.unwrap_or(0)).map(|k| Some(Level::param(LevelParam(k), 0)));
        Ok(match (shared, passes.gives_terms()) {
            (Some(_), false) if given == 0 => table,
            (Some(_), false) => {
                let all = before.chain(passes.levels().iter().cloned());
                self.taken_at(table, Passes::new(all.collect()))
            }
            _ => self.taken_at(table, passes),
        })
    }

    /// The modules that are applied on the path of `leaf`, of the line `u`: by that line, and by the lines that bring the name with which the path begins. `None`: one of them gives terms.
    fn applied_on_the_way(
        &mut self,
        u: &cst::UseDecl,
        leaf: &cst::UseLeaf,
    ) -> SResult<Option<Vec<Applied>>> {
        let leaves = Arc::clone(self.leaves_by_name.get_or_init(|| {
            let mut by_name = LeavesByName::default();
            let any = self.whole.use_lines().any(|line| line.applied.is_some());
            for line in self.whole.use_lines().filter(|_| any) {
                for it in line.leaves(false, false) {
                    let name = self.text(it.local()).rsplit('.').next().unwrap_or_default();
                    by_name.entry(name).or_default().push((line, it));
                }
            }
            by_name.into()
        }));
        let (own, mut u, mut leaf, mut applied) = (u, u, leaf, Vec::new());
        // (the bound ends a circle of lines; a name may be passed twice, as an item's and as a module's)
        let mut crossed_mount = false;
        for _ in 0..=2 * leaves.len() {
            let first = u.tree.span_tokens().0;
            let (whole, _, _, a_module, mounted) = self.resolve_leaf_path(leaf);
            if let Some(it) = &u.applied {
                let Some(levels) = &it.levels else {
                    return Ok(None);
                };
                if !crossed_mount {
                    let names = |path: &str| path.split('.').count();
                    let behind = names(&leaf.whole(self.src, self.toks)) - names(self.text(first));
                    let levels = levels.iter().map(|l| self.level_to_pass(l).map(Some));
                    let levels = Passes::new(levels.collect::<SResult<_>>()?);
                    applied.push(Applied {
                        names: names(&whole).saturating_sub(behind),
                        levels: it.rest.map_or(levels, |_| Passes::same()),
                        at: self.span(first),
                        owed: std::ptr::eq(u, own).into(),
                    });
                }
            }
            if !self.heads.contains_key(&self.span(leaf.path)) {
                break;
            }
            crossed_mount |= mounted;
            // (a module and an item may share the name: the path goes through one of them)
            let brings = |(_, it): &&(_, cst::UseLeaf)| {
                it.path != leaf.path && it.groups.is_empty() == a_module
            };
            let named = leaves.get(antt_text::show::first_name(self.text(first)));
            let Some((line, it)) = named.into_iter().flatten().find(brings) else {
                break;
            };
            (u, leaf) = (line, it);
        }
        Ok(Some(applied))
    }

    /// A level of `(a.b {ℓ̄})`, over the level parameters of the file's `module` line, or among declarations of the blocks around.
    pub(super) fn level_to_pass(&mut self, l: &cst::Level) -> SResult<antt_terms::level::Level> {
        self.level_over(l, usize::MAX)
    }

    /// [`Self::level_to_pass`], over the first `most` parameters. One with a bound stands for its join with it.
    fn level_over(&mut self, l: &cst::Level, most: usize) -> SResult<antt_terms::level::Level> {
        use crate::matter::scope::Finding;
        use antt_terms::level::Level;
        let number = |t: TokIx| match self.toks.kind(t) {
            TokKind::Numeral(n) => n,
            _ => unreachable!("the parser admits only numerals here"),
        };
        // (`ℓ + m + n …` may be longer than the stack is deep)
        let (mut base, mut up) = (l, Some(0u32));
        while let cst::Level::Plus(a, _, n) = base {
            (base, up) = (a, up.and_then(|up| up.checked_add(number(*n))));
        }
        let at = self.span(cst::level_toks(base).0);
        self.probe(at)?;
        let level = match base {
            cst::Level::Num(t) => Level::constant(number(*t)),
            cst::Level::Var(t) if !self.is_name_tok(*t) => {
                return self.finds(at, Finding::BlankLevelForAModule);
            }
            cst::Level::Var(t) => {
                let declared = match self.in_the_body {
                    true => &self.levels[..],
                    false => self.levels_of_the_module_line(),
                };
                let Some(k) =
                    (declared.iter().take(most)).position(|it| self.text(*it) == self.text(*t))
                else {
                    let name = self.named_at(*t);
                    return self.finds(at, Finding::NoLevelOfTheModuleLine { name });
                };
                let site = self.site(self.span(declared[k]));
                let its = declared[k];
                self.record(at, site, ResKind::LevelParam);
                self.with_its_bound(its, k)?
            }
            cst::Level::Max(a, _, b) => self.level_over(a, most)?.max(&self.level_over(b, most)?),
            cst::Level::Paren { inner, .. } => self.level_over(inner, most)?,
            cst::Level::Plus(..) => unreachable!("gone through above"),
        };
        match up.and_then(|up| level.plus(up)).filter(Level::is_small) {
            Some(level) => Ok(level),
            None => self.finds(at, Finding::LevelForAModuleIsTooLarge),
        }
    }

    /// The level parameter number `k`, which `its` declares, joined with its bound.
    fn with_its_bound(&mut self, its: TokIx, k: usize) -> SResult<antt_terms::level::Level> {
        use antt_terms::level::{Level, LevelParam};
        let own = Level::param(LevelParam(k as u32), 0);
        let bound = (self.cst.bounds).binary_search_by_key(&its, |it| it.0);
        Ok(match (bound, self.bounds_read.get(&its)) {
            (Ok(_), Some(least)) => own.max(least),
            (Ok(at), None) => {
                let least = self.level_over(&self.cst.bounds[at].1, k)?;
                own.max(self.bounds_read.entry(its).or_insert(least))
            }
            (Err(_), _) => own,
        })
    }

    /// What [`Self::import_line`] is to read for one leaf of a `use` line, written or given as data. The longest beginning of the leaf's
    /// path that the loader made available is the module (but see below, of an item beside a child); what is left is the item, and where nothing is left the leaf brings the
    /// module itself. `module_at`: where the beginning of so many segments stands.
    pub(super) fn words_of_a_leaf<'l>(
        &self,
        leaf: &Leaf<'l>,
        module_at: impl Fn(usize) -> Span,
    ) -> SResult<ImportWords<'l>> {
        let (whole, at) = (leaf.whole, leaf.at);
        let mut cut = leaf.within;
        // (a leaf that brings an item goes past a child of its spelling, if the module above has such an item)
        if let (Some(LeafForm::Item), false) = (leaf.form, leaf.syntax)
            && let Some((above, last)) = whole.rsplit_once('.')
            && self
                .available
                .contains_key(Unmarked::of(whole).characters())
            && let Some(Ok(table)) = self.available.get(Unmarked::of(above).characters())
            && (self.asked.has_a_row(table, last) || self.asked.hides(table, last))
        {
            cut = above.len();
        }
        let module = loop {
            if self.leads_to_a_module(&whole[..cut], leaf) {
                break &whole[..cut];
            }
            match whole[..cut].rfind('.') {
                Some(dot) => cut = dot,
                None => {
                    let first = whole.split('.').next().expect("a path has a segment");
                    return self.err(
                        at,
                        format!("module `{}` not found", crate::names::written(first)),
                    );
                }
            }
        };
        if module == crate::session::PRIM_MODULE_NAME
            && whole.starts_with(crate::session::NATIVE_MODULE_PREFIX)
        {
            return self.err(
                at,
                format!(
                    "`{}`: {NO_EXTENSION_SHIPS_IT}",
                    crate::names::written(whole)
                ),
            );
        }
        let module = ImportWord::given(module, module_at(module.split('.').count()));
        let (qualifier, using) = match whole[cut..].strip_prefix('.') {
            // the module itself, under its last segment or the alias
            None => {
                if leaf.syntax {
                    return self.err(
                        at,
                        format!("`{}` is a module, not syntax", crate::names::written(whole)),
                    );
                }
                if let Some(y) = &leaf.alias {
                    self.check_usable_word(y.text, y.at)?;
                    if atoms::has_a_hole(y.text) {
                        let why = "`◌` cannot stand in a module's name: it marks an operator's argument place";
                        return self.err(y.at, why);
                    }
                }
                let last = whole.rsplit('.').next().expect("a path has a segment");
                let qualifier = leaf.alias.unwrap_or(ImportWord::given(last, at));
                (Some(qualifier), Vec::new())
            }
            Some(rest) => {
                let item = ImportItem {
                    syntax: leaf.syntax,
                    name: ImportWord { text: rest, at },
                    rename: leaf.alias,
                };
                (None, vec![item])
            }
        };
        Ok(ImportWords {
            module: ModuleWord::of(module),
            settled: leaf.settled,
            qualifier: qualifier.map(ModuleWord::of),
            using,
            public: leaf.public,
            unfoldable: leaf.unfoldable,
            form: leaf.form,
            written: leaf.written,
            applied: leaf.applied.clone(),
        })
    }

    /// `use tree`: each leaf's path begins with a module that the loader made available, the longest such
    /// beginning, and goes on with a row of that module's table (or ends there: the module itself). The leaf makes
    /// one row of this module's table, under the path's last segment or the alias. A glob is kept for the header's end ([`Self::read_the_globs`]).
    pub(super) fn use_decl(&mut self, u: &'a cst::UseDecl, marks: &Marks) -> SResult<()> {
        let (public, unfoldable) = (marks.public.is_some(), marks.unfoldable.is_some());
        let leaves = u.leaves(public, unfoldable);
        // (such a line gives the file its parameters, whether or not its names are used)
        let two_dots = u.applied.as_ref().is_some_and(|it| it.rest.is_some());
        self.keep_the_empty_groups(u);
        // (a line that brings no name still has its arguments checked)
        if leaves.is_empty() && u.applied.is_some() && !two_dots {
            self.waiting_lines.push((u, (public, unfoldable)));
        }
        // (what this line has been refused for already: a module, and its missing child if that was the cause)
        let mut told_of = Vec::new();
        for (k, leaf) in leaves.iter().enumerate() {
            let applied = self.applied_on_the_way(u, leaf)?;
            let (waits, applied) = (applied.is_none(), applied.unwrap_or_default());
            if waits && k == 0 {
                self.waiting_lines.push((u, (public, unfoldable)));
            }
            let (mut whole, more, settled) = self.path_from_a_library_on(leaf);
            let mounted = self.by_its_mount(leaf);
            let fewer = mounted.as_ref().map_or(0, |(_, names)| names - 1);
            // (a hidden name leads nowhere, though another line has its module at hand)
            let first = antt_text::show::first_name(&whole);
            if more.is_none() && mounted.is_none() && self.mounts.hide(first) {
                let at = leaf.place_of(self.src, self.toks, 1);
                return self.err(at, self.leads_nowhere(first));
            }
            if more.is_none()
                && let written = leaf.whole(self.src, self.toks)
                && let Some(first) = written.split('.').next()
                && first != crate::session::PRIM_MODULE_NAME
            {
                let first = Unmarked::of(first).kept();
                match leaf.rooted(self.src, self.toks) {
                    true => self.behind_package.push(first),
                    false => self.read_as_libraries.push(first),
                }
            }
            let (read_in_scope, more) = (more.is_some(), more.unwrap_or(0));
            let through = read_in_scope.then(|| {
                let begins = self.text(*leaf.groups.first().unwrap_or(&leaf.path));
                Unmarked::of(begins.split('.').next().unwrap_or(begins)).kept()
            });
            let at = self.span(leaf.path);
            // (of a glob, `a.b.*`, the path is what stands before the `.*`)
            let glob = leaf.glob(self.src, self.toks);
            if glob {
                whole.truncate(whole.len() - ".*".len());
            }
            if let (true, Some(alias)) = (glob, leaf.alias) {
                return self.err(self.span(alias), format!("the glob of `{whole}` brings each name under its own spelling, so it takes no `as`: remove `as {}`, or name the one thing that is to be renamed, `from {} use … as …`", self.toks.written(self.src, alias), self.on_a_line(&whole), whole = crate::names::shown(&whole)));
            }
            if leaf.syntax && (public || unfoldable) {
                return self.err(at, "syntax is not passed on: a module's table holds names, and only a plug-in's module has syntax to give. Bring it in by a `use` line of its own, without `pub` or `unfoldable`");
            }
            // (A path of one name that stands for a longer one brings what it names under the name as it is written: `use Q` beside `use c.M as Q`.)
            let one_name = leaf.groups.is_empty() && !self.text(leaf.path).contains('.');
            let named_by = (leaf.alias).or((read_in_scope && one_name).then_some(leaf.path));
            let alias = named_by.map(|a| ImportWord {
                text: self.text(a),
                at: self.span(a),
            });
            // (a library that is named by its mount is brought under the last name of that path)
            let last = self.text(leaf.path).rsplit('.').next().unwrap_or_default();
            let by_its_mount = leaf.groups.is_empty() && !glob && !whole.contains('.');
            let alias = alias.or(by_its_mount.then(|| ImportWord::given(last, at)));
            if glob && (waits || !applied.is_empty()) {
                return self.finds(at, crate::matter::scope::Finding::LevelsReachNoModule);
            }
            let mut line = self.words_of_a_leaf(
                &Leaf {
                    whole: &whole,
                    within: match leaf.syntax {
                        true => whole.len() - self.text(leaf.path).len() - 1,
                        false => whole.len(),
                    },
                    settled,
                    syntax: leaf.syntax,
                    alias,
                    at,
                    public,
                    unfoldable,
                    form: match leaf.groups.is_empty() || glob {
                        true => Some(LeafForm::Module),
                        false => Some(LeafForm::Item),
                    },
                    written: Some(match leaf.rooted(self.src, self.toks) {
                        true => "package.",
                        false => "",
                    }),
                    applied,
                },
                |names| {
                    let written = names.saturating_sub(more).max(1) + fewer;
                    leaf.place_of(self.src, self.toks, written)
                },
            )?;
            let module = line.module.clone();
            let rest = line.using.first().map(|it| it.name.text);
            // (what is named covers what a glob brings, whichever stands first: so the globs are read when the header has ended)
            if glob {
                self.globs.push(glob::Glob {
                    mounts: self.mounts.clone(),
                    module: module.name.to_string(),
                    module_at: module.at,
                    rest: rest.map(str::to_string),
                    at,
                    public,
                    unfoldable,
                });
                continue;
            }
            self.leaves.push(HeaderLeaf {
                at: match u.applied.as_ref().filter(|_| leaf.groups.is_empty()) {
                    Some(it) => self.span(it.open).join(self.span(u.span_tokens().1)),
                    None => alias.map_or(at, |alias| at.join(alias.at)),
                },
                name: match (&line.qualifier, line.using.first()) {
                    (Some(qualifier), _) => qualifier.name.to_string(),
                    (None, Some(item)) => item.local().text.to_string(),
                    (None, None) => String::new(),
                },
                module: String::new(),
                items: Vec::new(),
                brought: None,
                counts: public || leaf.syntax || waits || two_dots,
                unfolds: false,
                through,
            });
            // (load the module now; bind the names later)
            if waits {
                (line.qualifier, line.using, line.form) = (None, Vec::new(), None);
                self.import_line(&line)?;
                continue;
            }
            if let Err(mut refusal) = self.import_line(&line) {
                let of = module.name.kept();
                let lacking = rest.filter(|name| {
                    !name.contains('.')
                        && !leaf.syntax
                        && self.not_to_be_had(of.characters(), name).is_some()
                });
                let in_braces = !leaf.groups.is_empty();
                // (a missing module: `M.Gone` or `M.Gone.Sub` with no braces, or `M.Gone.{x}`. What the leaf was to bring is the path's last name.)
                let gone = (rest.filter(|rest| !leaf.syntax && (!in_braces || rest.contains('.'))))
                    .map(antt_text::show::first_name)
                    .filter(|child| self.has_no_such_module(of.characters(), child));
                let gone_past = (gone.map(|child| (child, last)))
                    .or(lacking.filter(|_| in_braces).map(|name| (name, name)))
                    .map(|(name, local)| (name, alias.map_or(local, |alias| alias.text)))
                    .filter(|(name, local)| {
                        !(public || unfoldable || in_braces && self.text(leaf.path).contains('.'))
                            && self.may_be_gone_past(of.characters(), name, local, gone.is_some())
                    });
                // (such a leaf has a refusal of its own, so that a tool can take it out)
                let built_in = gone_past.is_some_and(|(name, local)| {
                    self.is_built_in_alone(of.characters(), name, local)
                });
                // (the refusal goes on with the line's later plain names that the module does not offer)
                if lacking.is_some() && !built_in {
                    let named = |l: &&cst::UseLeaf| !l.syntax && !l.glob(self.src, self.toks);
                    let by_itself = |l: &&cst::UseLeaf| {
                        let name = self.text(l.path);
                        (gone_past.is_some() && l.alias.is_none())
                            && self.is_built_in_alone(of.characters(), name, name)
                    };
                    let later: Vec<String> = (leaves[k + 1..].iter().filter(named))
                        .filter(|l| !by_itself(l))
                        .map(|l| self.path_from_a_library_on(l).0)
                        .collect();
                    let others = self.others_not_to_be_had(of.characters(), &later);
                    if !others.is_empty() {
                        refusal.message.append(others);
                    }
                }
                let begins = self.text(*leaf.groups.first().unwrap_or(&leaf.path));
                if let Some(covered) = self.of_a_covered_library(at, begins) {
                    refusal.message.append(covered);
                }
                if let Some((_, local)) = gone_past {
                    self.leaves.pop();
                    // (what is built in means in the file what it will mean once the leaf is gone)
                    if built_in {
                        self.errors.push(refusal);
                        continue;
                    }
                    let of = (of, gone.map(str::to_string));
                    if !told_of.contains(&of) {
                        told_of.push(of);
                        self.errors.push(refusal.clone());
                    }
                    let named_by = leaf.alias.unwrap_or(leaf.path);
                    (self.refused_leaves).push((named_by, local.to_string(), refusal));
                    continue;
                }
                return Err(refusal);
            }
        }
        Ok(())
    }

    /// Whether the file can be read on without the item `name`, which `module` does not offer and a leaf asks for as `local`. Not without an operator that is not built in, whose fixity
    /// the parser wants (`_+_` is a common way to write one); not if `name` is a child module, or `*`, by which a glob may be meant; and not if the module shows nothing at all, as one that comes as a part does,
    /// unless `gone`: `name` is a missing module.
    fn may_be_gone_past(&self, module: &str, name: &str, local: &str, gone: bool) -> bool {
        let Some(Ok(exports)) = self.available.get(module) else {
            return false;
        };
        let operator = atoms::has_a_hole(local) || local.starts_with('_') || local.ends_with('_');
        (!operator || self.is_built_in_alone(module, name, local))
            && name != "*"
            && self.a_child_to_be_named(module, name).is_none()
            && (gone
                || self.asked.hides(exports, name)
                || self.asked.has_names(exports, self.header_told))
    }

    /// Whether `module` has no name and no child called `name`, private or not. False where parts give its children.
    fn has_no_such_module(&self, module: &str, name: &str) -> bool {
        let lines = self.mod_lines_for_the_leaves.as_ref();
        lines.is_some_and(|it| it.lacks_the_child(module, Unmarked::of(name).characters()))
            && self.not_to_be_had(module, name) == Some(false)
    }

    /// What `name` spells, if that needs no `use` line: a name of the prelude that is open here, or a symbol of the syntax, as `×` for `◌×◌`.
    fn built_in<'n>(&self, name: &'n str) -> Option<&'n str> {
        if (self.header().imports.members(name)).any(|m| m.came == Came::Unasked) {
            return Some(name);
        }
        let symbol = name.trim_matches([atoms::HOLE, '_']);
        let word = crate::token::Rw::lookup(symbol).filter(|_| symbol != name);
        word.filter(|word| !word.is_wordlike()).map(|_| symbol)
    }

    /// Whether a leaf asks `module`, which has no such name at all, for what is built in, under its own name.
    fn is_built_in_alone(&self, module: &str, name: &str, local: &str) -> bool {
        local == name
            && self.built_in(name).is_some()
            && self.not_to_be_had(module, name) == Some(false)
    }

    /// The header has ended: the name of each of [`Self::refused_leaves`] is brought in as a definition that was not admitted, so that its users are skipped. The row is
    /// marked `pattern`, since the name may have been meant for a constructor. A name that another leaf brings, or that the file declares, keeps that meaning.
    pub(super) fn enter_refused_leaves(&mut self, decls: &[DeclId], admit: &mut dyn Admit) {
        if self.refused_leaves.is_empty() {
            return;
        }
        let declared = self.declared_anywhere(decls);
        for (tok, name, e) in std::mem::take(&mut self.refused_leaves) {
            if declared.contains(&name.as_str())
                || self.header().qualifiers.has(&Unmarked::of(&name))
                    && (self.module_rows()).any(|row| row.spelling == Unmarked::of(&name))
                || self.header().imports.is_asked_for(&name, false)
            {
                continue;
            }
            let table = self.globals.for_the_session();
            table.mark_pattern(GlobalId(table.len() as u32));
            let row = [(tok, GlobalKind::Def, None)];
            let entered = admit.unscoped(
                self.toks_view(),
                self.globals.for_the_session(),
                self.file,
                None,
                &row,
                &e,
            );
            for (_, g) in entered {
                self.may_unfold.insert(g);
                self.names_of_refused_leaves.push(g);
                let row = Import::lent_as(name.clone(), g, None);
                let header = &mut self.frames.lines_mut(HEADER).imports;
                header.enter(row, Came::Asked, &|_| None, &mut self.ops);
            }
        }
    }

    /// `e`, or a note in its place if it stands at the name of a refused leaf, or at a path that begins with one: what the name is cannot be told yet.
    pub(super) fn or_for_a_refused_leaf(&self, e: ScopeError) -> ScopeError {
        if self.names_of_refused_leaves.is_empty() {
            return e;
        }
        let first = e.span.text(self.src).split('.').next().unwrap_or_default();
        match self.lookup_frames(first.trim_matches(['«', '»'])) {
            Some(Visible::Global(g)) if self.names_of_refused_leaves.contains(&g) => ScopeError {
                message: format!(
                    "not checked: a `use` line that is refused asks for `{first}`. Once that line is accepted, this is checked"
                )
                .into(),
                kind: ScopeErrorKind::NotChecked,
                ..e
            },
            _ => e,
        }
    }

    /// For the refusal of the path `path` at `at`, in a `use` line or in a term, whose first name the loader read in this module's own scope. If that name is also a library's that the
    /// file may name: what it stands for here, and how the library is written. The author may have meant the library.
    pub(super) fn of_a_covered_library(&self, at: Span, path: &str) -> Option<String> {
        let nearer = self.heads.get(&at).filter(|n| n.covers_a_library)?;
        Some(format!(
            ". Here `{first}` stands for `{}`, which is nearer than the library `{first}`: the library is written `package.{first}`",
            crate::names::shown(&self.mounts.written(&nearer.path)),
            first = crate::names::shown(path.split('.').next().unwrap_or(path))
        ))
    }

    /// If `leaf`'s path begins with a mount: the path from the library's name on, and how many of its names the mount's path has.
    fn by_its_mount(&self, leaf: &cst::UseLeaf) -> Option<(String, usize)> {
        let written = leaf.whole(self.src, self.toks);
        let module = match leaf.groups.is_empty() {
            true => &written,
            false => written.rsplit_once('.').map_or("", |(before, _)| before),
        };
        let at_the_top = !self.heads.contains_key(&self.span(leaf.path));
        let (whole, names) = at_the_top.then(|| self.by_the_mounts(module))??;
        Some((format!("{whole}{}", &written[module.len()..]), names))
    }

    /// The whole path of `leaf`, a leaf of a `use` line of this text, from a library's name on. Where the loader read the path's first name in this module's own scope, what the name
    /// stands for there is put in its place ([`Self::with_heads`]), and the number says how many names that adds. The loader knows the modules on the way by such paths. Last: [`ImportWords::settled`].
    pub(super) fn path_from_a_library_on(
        &self,
        leaf: &cst::UseLeaf,
    ) -> (String, Option<usize>, usize) {
        let (whole, more, settled, _, _) = self.resolve_leaf_path(leaf);
        (whole, more, settled)
    }

    fn resolve_leaf_path(&self, leaf: &cst::UseLeaf) -> (String, Option<usize>, usize, bool, bool) {
        let written = leaf.whole(self.src, self.toks);
        let Some(nearer) = self.heads.get(&self.span(leaf.path)) else {
            let mounted = self.by_its_mount(leaf);
            let is_mounted = mounted.is_some();
            return (
                mounted.map_or(written, |(whole, _)| whole),
                None,
                0,
                false,
                is_mounted,
            );
        };
        let rest = written.split_once('.').map(|(_, rest)| rest);
        // (an item and a module under one name)
        let (through, a_module) = match (&nearer.item, rest) {
            (Some(item), Some(rest)) if self.is_read_behind_the_item(item, &nearer.path, rest) => {
                (item, false)
            }
            _ => (&nearer.path, nearer.a_module),
        };
        let more = through.split('.').count() - 1;
        let settled = if a_module { more + 1 } else { 0 };
        let whole = rest.map_or(through.clone(), |rest| format!("{through}.{rest}"));
        let module = match leaf.groups.is_empty() {
            true => &whole,
            false => whole.rsplit_once('.').map_or("", |(before, _)| before),
        };
        match self.below_a_mount(module) {
            Some((below, _)) => (
                format!("{below}{}", &whole[module.len()..]),
                Some(0),
                0,
                a_module,
                true,
            ),
            None => (whole, Some(more), settled, a_module, false),
        }
    }

    /// Whether `rest`, behind a first name that means both the item at the path `item` and the module `module`, is read among the item's members: it is one name, the item has a
    /// member of that name, and the module does not have that very thing under the name. So [`Self::a_use_path_goes_into`] has it for a table that has both under one spelling.
    fn is_read_behind_the_item(&self, item: &str, module: &str, rest: &str) -> bool {
        // the module in whose table the item's path ends, through rows that denote modules, and the item's name there
        let mut cut = item.len();
        let table = loop {
            match self.available.get(Unmarked::of(&item[..cut]).characters()) {
                Some(Ok(table)) => break table,
                Some(Err(_)) => return false,
                None => match item[..cut].rfind('.') {
                    Some(dot) => cut = dot,
                    None => return false,
                },
            }
        };
        let (mut table, Some(mut name)) = (Arc::clone(table), item[cut..].strip_prefix('.')) else {
            return false;
        };
        while let Some((head, further)) = name.split_once('.') {
            let Some(row) = self.asked.module_named(&table, &Unmarked::of(head)) else {
                return false;
            };
            (table, name) = (self.as_this_file_sees(&row.table), further);
        }
        if !self.is_a_member_behind_a_row(&table, name, rest) {
            return false;
        }
        let named = self.asked.named(&table, name);
        let module = self.available.get(Unmarked::of(module).characters());
        let ([item], Some(Ok(module))) = (&named[..], module) else {
            return true;
        };
        let there = self.asked.named(module, rest);
        there.is_empty() || there.iter().any(|r| self.covers(item.global, r))
    }

    /// If the module `module` offers this file nothing under the plain name `name`: whether it has that name and keeps it private.
    fn not_to_be_had(&self, module: &str, name: &str) -> Option<bool> {
        let Some(Ok(exports)) = self.available.get(module) else {
            return None;
        };
        let there = self.asked.has_a_row(exports, name)
            || (self.asked.module_named(exports, &Unmarked::of(name))).is_some()
            || self.asked.has_syntax(exports, name, self.header_told);
        (!there).then(|| self.asked.hides(exports, name))
    }

    /// For the end of the refusal of a name that `module` does not offer: those of `later`, the whole paths of the leaves further on in the
    /// `use` line, that are plain names of that module and are not offered either.
    #[cold]
    #[inline(never)]
    fn others_not_to_be_had(&self, module: &str, later: &[String]) -> String {
        let (mut private, mut absent, mut built_in) = (Vec::new(), Vec::new(), Vec::new());
        let names = (later.iter())
            // (a path that is itself a module, a child of this one, asks nothing of this one's table)
            .filter(|whole| self.available.get(whole.as_str()).is_none())
            .filter_map(|whole| whole.strip_prefix(module)?.strip_prefix('.'))
            .filter(|name| !name.contains('.'));
        for name in names {
            let mut shown = format!("`{}`", crate::names::shown(&name));
            let list = match self.not_to_be_had(module, name) {
                Some(true) => &mut private,
                Some(false) if self.a_child_to_be_named(module, name).is_some() => continue,
                Some(false) if self.built_in(name).is_some() => &mut built_in,
                Some(false) => {
                    if let Some(Ok(table)) = self.available.get(module)
                        && let Some(crate::matter::scope::Hint::DidYouMean { name }) =
                            self.the_nearest_in(table, name)
                    {
                        shown += &format!(" (did you mean `{}`?)", name.spelled());
                    }
                    &mut absent
                }
                None => continue,
            };
            if !list.contains(&shown) {
                list.push(shown);
            }
        }
        let told = |what: &str, names: Vec<String>| {
            (!names.is_empty()).then(|| format!("{what}: {}", names.join(", ")))
        };
        let parts = [
            told("private", private),
            told("not found", absent),
            told("built in", built_in),
        ];
        let parts: Vec<String> = parts.into_iter().flatten().collect();
        match parts.is_empty() {
            true => String::new(),
            false => format!(". Further on in this line, {}", parts.join("; ")),
        }
    }

    /// One module's part of a `use` line, written or given as data.
    ///
    /// The module must be one that the loader made available. Its `qualifier`, if the line gives it one, must be new here
    /// ([`Self::qualifier_is_new`]). Each item must be a row of the module's table as this file
    /// sees it (all constructors of that spelling come together), and enters under its own name or its alias.
    pub(super) fn import_line(&mut self, i: &ImportWords<'_>) -> SResult<()> {
        // (no check of an operator's name here: a module's name is one atom for each segment)
        let mname = i.module.name.to_string();
        let refused = |why: WhyNot| crate::message::ImportRefused {
            mounts: self.mounts.clone(),
            written: mname.clone(),
            from: self.module_name.clone(),
            why,
        };
        if i.using.iter().any(|it| it.syntax) && self.plugins.of_module(&mname).is_none() {
            return self.err(
                i.module.at,
                refused(crate::plugin::not_registered(&mname).why),
            );
        }
        let exports = match self.available.get(&mname) {
            Some(Ok(e)) => Arc::clone(e),
            Some(Err(
                WhyNot::NoSuchBeginning { .. }
                | WhyNot::InWords { .. }
                | WhyNot::NeitherChildNorName { .. },
            )) if i.written == Some("")
                && let Some(line) = self.line_of_the_block(antt_text::show::first_name(&mname)) =>
            {
                let finding = crate::matter::scope::Finding::LineBeginsAtABlockBelow { line };
                return self.finds(i.module.at, finding);
            }
            Some(Err(why)) => {
                let by_a_glob = match why {
                    WhyNot::NoSuchBeginning { first, .. } => {
                        self.begins_with_what_a_glob_brings(first)
                    }
                    _ => None,
                };
                let finding = crate::matter::scope::Finding::ImportRefused {
                    refused: Box::new(refused(why.clone())),
                    by_a_glob,
                };
                let mut told = ScopeError::of(i.module.at, finding);
                // (a child of that name may have been meant, which this file can have without the module above it, where the file may name that module)
                if let (Some(LeafForm::Item), Some(rooted), [it]) =
                    (i.form, i.written, &i.using[..])
                    && matches!(
                        why,
                        WhyNot::Cycle { .. }
                            | WhyNot::Stopped { .. }
                            | WhyNot::AtALimit { .. }
                            | WhyNot::InWords {
                                module: Some(_),
                                ..
                            }
                    )
                    && let Some(child) = self.a_child_to_be_named(&mname, it.name.text)
                    && !self.sees_the_whole_of(&child)
                {
                    let rename = it.rename.map(|rename| rename.text);
                    let line = self.on_a_line_of_its_own(i, &child, rename, rooted, &child);
                    let shown = crate::names::written(&self.mounts.written(&child)).into_owned();
                    told.message.append(crate::m![
                        format!(". If the child module `{shown}` is meant, write `"),
                        *line,
                        "`"
                    ]);
                }
                // (a next name with no `mod` line is looked for among this module's own items, and to wait for those may close a cycle)
                let a_cycle = |why: &WhyNot| matches!(why, WhyNot::Cycle { .. });
                let by_a_cycle = match why {
                    WhyNot::Stopped { bottom, .. } => (bottom.error().message.found().iter()).any(
                        |it| matches!(it, crate::message::Part::ImportRefused(it) if a_cycle(&it.why)),
                    ),
                    _ => a_cycle(why),
                };
                if let (true, [it]) = (by_a_cycle, &i.using[..])
                    && self.module_name.as_deref() != Some(&mname)
                    && let Some(lines) = &self.mod_lines_for_the_leaves
                    && (it.name.text.contains('.') || i.form == Some(LeafForm::Module))
                    && let next = antt_text::show::first_name(it.name.text)
                    && lines.states_no_child(&mname, Unmarked::of(next).characters())
                {
                    let (module, next) = (self.on_a_line(&mname), crate::names::written(next));
                    told.message.append(format!(
                        ". `{module}` has no `mod {next}` line: if `{next}` is a module, add that line, or correct the name"
                    ));
                }
                self.waits_on = Some(mname);
                return Err(told);
            }
            None if mname.starts_with(crate::session::NATIVE_MODULE_PREFIX) => {
                return self.err(
                    i.module.at,
                    format!(
                        "module `{}` not found: {NO_EXTENSION_SHIPS_IT}",
                        crate::names::written(&mname)
                    ),
                );
            }
            None => {
                return self.err(
                    i.module.at,
                    format!("module `{}` not found", self.on_a_line(&mname)),
                );
            }
        };
        self.taken_from.enter(&i.module.name, Arc::clone(&exports));
        let mut exports = self.as_applied(i, mname.split('.').count(), exports)?;
        // (the loader has come to a child through rows, which may give terms)
        if let Some((above, _)) = mname.rsplit_once('.').filter(|_| exports.module != mname) {
            let by_rows = |(dot, _)| {
                let holder = Arc::clone(self.available.get(&above[..dot])?.as_ref().ok()?);
                above[dot + 1..].split('.').try_fold(holder, |from, name| {
                    let row = self.asked.module_named(&from, &Unmarked::of(name))?;
                    Some(self.behind_the_row(&from, row, Arc::clone(&row.table)))
                })
            };
            if let Some(from) = above.match_indices('.').find_map(by_rows) {
                exports = self.behind_the_terms_of(&from, exports);
            }
        }
        self.import_from(i, exports)
    }

    /// [`Self::import_line`], given the table of the line's module as the line takes it.
    pub(super) fn import_from(
        &mut self,
        i: &ImportWords<'_>,
        exports: Arc<ModuleExports>,
    ) -> SResult<()> {
        let mname = i.module.name.to_string();
        let refused = |why: WhyNot| crate::message::ImportRefused {
            mounts: self.mounts.clone(),
            written: mname.clone(),
            from: self.module_name.clone(),
            why,
        };
        if let Some(q) = (i.qualifier.as_ref()).filter(|_| exports.wants_its_terms()) {
            self.all_given(Passes::wanting(), (q.name.characters(), q.at))?;
        }
        // (other modules read the name as the child itself)
        if let Some(q) = (i.qualifier.as_ref()).filter(|_| !exports.taken_at.is_empty())
            && self.own_child_named(q.name.characters()).is_some()
            && self.meets_the_children(q.name.characters())
        {
            return self.finds(
                q.at,
                crate::matter::scope::Finding::ChildAppliedUnderItsName,
            );
        }
        if i.unfoldable && i.qualifier.is_some() {
            return self.err(i.module.at, format!("`{}` is a module: only a definition has a body to unfold, so `unfoldable` has nothing to pass on here; remove the word", crate::names::written(&self.mounts.written(&mname))));
        }
        if i.public && i.qualifier.is_some() && self.private_links.contains(&mname) {
            // (behind a row the path does not say which child it is)
            let alike = |(child, library): &&(String, String)| {
                *library == exports.module && child.rsplit('.').next() == mname.rsplit('.').next()
            };
            let mounted =
                (self.mounts.child(&mname)).or_else(|| self.mounts.children.iter().find(alike));
            let module = mounted.map_or(&exports.module, |(child, _)| child);
            let (parent, child) = module.rsplit_once('.').unwrap_or(("", module));
            let why = WhyNot::NotPassedOn {
                module: module.clone(),
                parent: parent.to_string(),
                child: child.to_string(),
            };
            return self.err(i.module.at, refused(why));
        }
        if i.qualifier.is_some() {
            self.may_pass_on(i, &exports, i.module.at)?;
        }
        let requalify = match &i.qualifier {
            None => false,
            Some(y) => self.qualifier_is_new(y, &mname, &exports)?,
        };
        // (Asked last of what the line's own words can fail by, so that the line that it says to write is not refused for its marks or its new name.)
        if let (Some(LeafForm::Item), Some(y)) = (i.form, &i.qualifier) {
            let rename = (y.name != i.module.name.last()).then(|| y.name.characters());
            let why = self.a_module_and_no_item(i, (&mname, None), rename, (&exports.module, None));
            return self.err(i.module.at, why);
        }
        let top = Site {
            file: exports.file,
            span: Span { start: 0, end: 0 },
        };
        self.record(i.module.at, top, ResKind::Module);
        // (the name behind `as` leads where the module's own name leads)
        if let Some(alias) = (i.qualifier.as_ref()).filter(|q| q.at != i.module.at) {
            self.record(alias.at, top, ResKind::Module);
        }
        *self.no_module_has.get_mut() = Default::default();
        self.asked.led_into(&exports.module, i.module.at);
        if let Some(leaf) = self.leaves.last_mut() {
            leaf.module = exports.module.clone();
            leaf.brought = (i.qualifier.is_some()).then(|| exports.module.clone());
        }
        for it in &i.using {
            self.import_item(i, it, &exports)?;
        }
        if let Some(owed) = i.applied.iter().find(|it| it.owed.get()) {
            return self.finds(owed.at, crate::matter::scope::Finding::LevelsReachNoModule);
        }
        if let Some(q) = (i.qualifier.as_ref()).filter(|_| mname != exports.module) {
            (self.frames.lines_mut(self.lines_of).through_rows).push((q.name.kept(), mname));
        }
        if let Some(q) = &i.qualifier {
            // (whoever reaches it through this row sees what any module sees. This file was handed the whole
            // table if it stands below the module, and else that view already)
            let below = |here| ModuleExports::seen_whole_from(exports.home(), here);
            match requalify {
                true => {
                    let row = match self.module_name.as_deref().is_some_and(below) {
                        true => Arc::new(exports.outside()),
                        false => Arc::clone(&exports),
                    };
                    self.enter_a_module((&q.name, q.at), &exports, row, i.public);
                }
                false => self.marks_the_row(&q.name, i.public),
            }
        }
        Ok(())
    }

    /// The line in hand brings the module of `table` under `name`, written at `at`; `row` is what its row shows.
    pub(super) fn enter_a_module(
        &mut self,
        (name, at): (&Unmarked<'_>, Span),
        table: &Arc<ModuleExports>,
        row: Arc<ModuleExports>,
        public: bool,
    ) {
        let lines = self.frames.lines_mut(self.lines_of);
        lines.qualifiers.enter(name, Arc::clone(table));
        lines.used_modules.push(ModuleRow {
            spelling: name.kept(),
            table: row,
            public,
        });
        self.settle_what_is_shared(name.characters(), at, self.lines_of);
    }

    /// Whether no named block has `name`, or gets it by the line in hand.
    fn meets_the_children(&self, name: &str) -> bool {
        self.frames[self.lines_of].block.is_none() && !self.frames.a_table_has(name)
    }

    /// The same module under the same name by two lines is one row, `pub` if either line is.
    fn marks_the_row(&mut self, name: &Unmarked<'_>, public: bool) {
        let rows = self.frames.lines_mut(self.lines_of).used_modules.iter_mut();
        (rows.filter(|r| r.spelling == *name)).for_each(|row| row.public |= public);
    }

    /// Refuses a `pub` line for a named block inside another, which may be private.
    fn may_pass_on(&self, i: &ImportWords<'_>, table: &ModuleExports, at: Span) -> SResult<()> {
        match i.public && table.block_path().is_some_and(|it| it.contains('.')) {
            true => self.err(at, "a block inside another block cannot be passed on by itself: pass on the outer block, or names of this one"),
            false => Ok(()),
        }
    }

    /// The type that a line brings under `name`, or the prelude's, if a module has the name too. Before a dot its members come first.
    pub(super) fn shared(&self, name: &str) -> Option<GlobalId> {
        self.frames.qualifier(name)?;
        (name != crate::session::PRIM_MODULE_NAME).then_some(())?;
        let it = self.frames.brought(name)?;
        self.type_of(&it)
    }

    /// A module or an item has come under `name`, written at `at`, in the block `frame`: if the name now means both, that is noted for the warning.
    pub(super) fn settle_what_is_shared(&mut self, name: &str, at: Span, frame: usize) {
        let Some(item) = self.shared(name) else {
            return;
        };
        let shared = &mut self.frames.lines_mut(frame).shared;
        // (a line that only brings the same thing again moves nothing)
        if shared.get(name).is_none_or(|had| had.0 != item) {
            shared.insert(name.to_string(), (item, at));
        }
        // (its block may have ended when the warnings are asked for)
        if frame > FILE {
            let covered = self.covered_under(name, &(item, at));
            self.covered_on_the_way.borrow_mut().extend(covered);
        }
    }

    /// Whether `y`, under which a line brings the module `mname` whose table is `exports`, is a new qualifier here:
    /// `false` if the same line was read before, and a refusal if the name is taken.
    pub(super) fn qualifier_is_new(
        &self,
        y: &ModuleWord<'_>,
        mname: &str,
        exports: &Arc<ModuleExports>,
    ) -> SResult<bool> {
        use crate::matter::scope::Finding;
        let (q_at, q) = (y.at, &y.name);
        let line = || self.module_brought(&ImportWord::given(q.characters(), q_at), exports);
        // (the line as it is, under a name of the author's choice)
        let under_another_name = || {
            crate::message::Import::module(&exports.module)
                .by_the_path(mname)
                .renamed("…")
        };
        // one qualifier per module per file; the same line twice changes nothing
        let prim = q.characters() == crate::session::PRIM_MODULE_NAME;
        let own = &self.frames[if prim { HEADER } else { self.lines_of }].lines;
        let requalify = match own.qualifiers.get(q) {
            Some(prev) if prev.module == exports.module && prev.taken_at == exports.taken_at => {
                false
            }
            Some(prev) => {
                return self.finds(
                    q_at,
                    Finding::ModulesNameNamesAnother {
                        line: line(),
                        holds: self.module_had(prev),
                        write: Box::new(under_another_name()),
                    },
                );
            }
            None => {
                // (at other levels it is another view of the module)
                let alike = |t: &Arc<ModuleExports>| {
                    t.module == exports.module && t.taken_at == exports.taken_at
                };
                let has = |it: &Lines<'_>| it.qualifiers.of_module(&exports.module).is_some();
                if self.frames.lines().any(has)
                    && !(self.in_the_body && self.in_a_named_block())
                    && !self.holds_the_block(exports)
                    && let Some((other, _)) = (own.qualifiers.in_words())
                        .chain(self.frames.qualifiers())
                        .find(|it| alike(it.1) && it.0 != q.characters())
                {
                    return self.finds(
                        q_at,
                        Finding::ModuleHasAnotherName {
                            line: line(),
                            already_as: self.named_by(other, &[]),
                        },
                    );
                }
                true
            }
        };
        // (a module may share its spelling with an item)
        if requalify
            && let Some(made_by) =
                self.row_spelled_for(RowFor::ModuleBrought(q), Some(&exports.module))
        {
            return self.finds_cold(q_at, |_| Finding::AlreadyANameOfThisModule {
                name: Self::name_spelling(q.characters()),
                made_by,
                wanted_for: crate::matter::scope::WantedFor::AModuleBrought {
                    write: Box::new(under_another_name()),
                },
            });
        }
        Ok(requalify)
    }

    /// The path `path`, from a library's name on, as a `use` line that a refusal shows for this file writes it ([`OwnScope::written`]). It is for a line with a stand-in in it,
    /// `from a.b use …`. A line that can be added as it is shown is a part of its own ([`crate::message::Import`]), which [`Self::file`] spells.
    #[cold]
    #[inline(never)]
    pub(super) fn on_a_line(&self, path: &str) -> String {
        match self.mentioned {
            Some(_) => self.own_scope().written(path),
            None => crate::names::written(&self.mounts.written(path)).into_owned(),
        }
    }

    /// What this text's own scope has at its top ([`OwnScope::of_a_text`]). Beside what the text shows: the children that are given, and what the lines read so far have brought,
    /// which tells what a glob brings; and the whole names of its outermost named blocks.
    #[cold]
    #[inline(never)]
    pub(super) fn own_scope(&self) -> OwnScope {
        let items = (self.frames.lines().flat_map(|it| it.imports.asked()))
            .map(|name| Unmarked::of(name).to_string());
        let modules = self.module_rows().map(|row| row.spelling.to_string());
        let here = self.module_name.as_deref().unwrap_or_default();
        let blocks = self.frames[FILE].blocks.sorted();
        let beside: Vec<String> = (self.given_children.iter().map(Unmarked::to_string))
            .chain(items)
            .chain(modules)
            .chain(blocks.map(|it| format!("{here}.{}", it.0)))
            .collect();
        OwnScope::of_a_text(self.src, self.toks, self.whole, &beside).among(&self.mounts)
    }

    /// The refusal of a leaf of the line `i` that is to bring an item, and whose path `whole` ends at a module and at no item. Of a written leaf it says what to write: the path
    /// with no braces, on a line of its own, with the line's `pub` and the leaf's new name `rename`. `table`: the module whose table
    /// has the module's row and no item's, where the path ends at a row. `module`: the module at which the path ends. `item`: also advise the line for an item of this name in the module.
    fn a_module_and_no_item(
        &self,
        i: &ImportWords<'_>,
        (whole, item): (&str, Option<&str>),
        rename: Option<&str>,
        (module, table): (&str, Option<&ModuleExports>),
    ) -> crate::message::Message {
        use crate::matter::scope::{Finding, ToBringTheModule};
        let instead = match i.written {
            Some(rooted) => ToBringTheModule::Write {
                write: self.on_a_line_of_its_own(i, whole, rename, rooted, module),
                item: item.map(|it| self.its_namesake(i, (whole, it), rename, rooted, module)),
            },
            None => ToBringTheModule::GiveItAsAModule,
        };
        let finding = Finding::EndsAtAModule {
            path: Box::new(self.module_named_so(module, whole)),
            table: table.map(|table| Box::new(self.module_had(table))),
            instead,
        };
        crate::message::Message::of(finding)
    }

    /// The whole name of the child `name` of the module `parent`, if there is one that this file may name.
    pub(super) fn a_child_to_be_named(&self, parent: &str, name: &str) -> Option<String> {
        let (child, here) = (Unmarked::of(name), self.module_name.as_deref()?);
        let lines = self.mod_lines_for_the_leaves.as_ref()?;
        let line = lines.child(parent, child.characters(), here)?;
        line.ok()?.map(|_| format!("{parent}.{child}"))
    }

    /// The refusal of the item `it` of the line `i`, whose path has come to the module of `exports` and ends in `name`, if that is a child of the module.
    #[cold]
    fn a_child_in_braces(
        &self,
        i: &ImportWords<'_>,
        it: &ImportItem<'_>,
        exports: &ModuleExports,
        name: &str,
    ) -> Option<crate::message::Message> {
        let parent = &*exports.module;
        let (child, here) = (Unmarked::of(name).to_string(), self.module_name.as_deref()?);
        let (module, whole) = (
            format!("{parent}.{child}"),
            format!("{}.{}", i.module.name, it.name.text),
        );
        let lines = self.mod_lines_for_the_leaves.as_ref()?;
        let why = match lines.child(parent, &child, here)? {
            Ok(None) => return None,
            Ok(Some(public)) if public || !i.public => {
                let rename = it.rename.map(|rename| rename.text);
                // (No item line in the parent, where the name is the child's, or where the parent has a private item of it.)
                let item = (parent != here && !self.asked.hides(exports, name)).then_some(&*child);
                let at = (&*module, None);
                return Some(self.a_module_and_no_item(i, (&whole, item), rename, at));
            }
            Ok(Some(_)) => WhyNot::NotPassedOn {
                module,
                parent: parent.to_string(),
                child,
            },
            Err(why) => why,
        };
        let by_a_mod_line = matches!(
            why,
            WhyNot::Private {
                children_given: false,
                ..
            }
        );
        let from = Some(here.to_string());
        let refused = crate::message::ImportRefused {
            mounts: self.mounts.clone(),
            written: whole,
            from,
            why,
        };
        let mut told = crate::message::Message::from(refused);
        // (a `mod` line covers a glob's item of the child's name)
        if by_a_mod_line && i.form == Some(LeafForm::Item) && !self.asked.hides(exports, name) {
            told.append(format!(
                ". If you mean an item `{}` inside the child: a `use` line of `{}` cannot bring it under the child's name, and a glob leaves it out. Rename the child, and pass the item on by a `pub` line",
                crate::names::shown(&name),
                self.on_a_line(parent)
            ));
        }
        Some(told)
    }

    /// One item `it` of the line `i`, which takes it from the module whose table, as this file sees it, is `exports`.
    pub(super) fn import_item(
        &mut self,
        i: &ImportWords<'_>,
        it: &ImportItem<'_>,
        exports: &Arc<ModuleExports>,
    ) -> SResult<()> {
        use crate::matter::scope::{Finding, Hint};
        if it.syntax {
            return self.import_syntax(i, it, exports);
        }
        let taken_from = exports;
        // a path may go on through rows that denote modules: `lib.Nat.add`, where `lib` says `pub use lib.Data.Nat`
        let (mut exports, mut name) = (Arc::clone(exports), it.name.text);
        // and end in a member of a record or of a data type, which is an item like any other
        let mut member: Option<Import> = None;
        let mut taken = i.module.name.characters().split('.').count();
        while let Some((head, rest)) = name.split_once('.') {
            taken += 1;
            // (Where the table has an item and a module under one spelling, the item's members come first, as in a term.)
            // (a row that denotes a module is spelled plainly: a module's name has no holes)
            let row = self.asked.module_named(&exports, &Unmarked::of(head));
            match row.map(|row| (row, self.as_this_file_sees(&row.table))) {
                Some((row, seen))
                    if taken <= i.settled
                        || self.a_use_path_goes_into(&seen, &exports, head, rest) =>
                {
                    self.asked.led_into(&seen.module, it.name.at);
                    let seen = self.behind_the_row(&exports, row, seen);
                    (exports, name) = (self.as_applied(i, taken, seen)?, rest)
                }
                _ if !self.asked.has_a_row(&exports, head) => break,
                row => {
                    // (the table has a module under that spelling too, and the path stops at the item's member)
                    if let Some((row, seen)) = row {
                        let gone = &it.name.text[..it.name.text.len() - name.len()];
                        let path = format!("{}.{gone}{head}", i.module.name);
                        let path = self.mounts.written(&path).into_owned();
                        let path = (path, i.written.is_some_and(|rooted| !rooted.is_empty()));
                        let tables = (&*exports, row, &*seen);
                        let covered = self.covered_behind(tables, (head, rest), path, it.name.at);
                        self.covered_on_the_way.borrow_mut().extend(covered);
                    }
                    let found = self.member_row((i, it, &**taken_from), &exports, head, rest);
                    member = Some(found.map_err(|mut refusal| {
                        if let Some(dashed) = self.dashed_in(&exports, name) {
                            let shown = crate::names::shown(&dashed);
                            (refusal.message).advise_perhaps(format!("did you mean `{shown}`?"));
                        }
                        refusal
                    })?);
                    name = rest;
                    break;
                }
            }
        }
        // (unless a member was found, the path may end at a row that denotes a module)
        let module_row = match member {
            Some(_) => None,
            None => self.asked.module_named(&exports, &Unmarked::of(name)),
        };
        // (a leaf that brings an item goes past a module of its spelling)
        // (an item that is there and private is told as ever, further down)
        if i.form == Some(LeafForm::Item)
            && let Some(row) = module_row
            && !self.asked.has_a_row(&exports, name)
            && !self.asked.hides(&exports, name)
        {
            // (what the line with no braces would be refused for comes first, so that no line is advised that would be refused)
            if i.public && !row.public {
                let asked = self.named_by(name, &[]);
                return self.finds(
                    it.name.at,
                    Finding::PrivateIsNotPassedOn {
                        leaf: self.leaf_read(i, it, taken_from, &exports, asked),
                        module: Some(self.module_spelled(&row.table, name)),
                        a_block: exports.block_in > 0,
                    },
                );
            }
            if i.unfoldable {
                let asked = self.named_by(name, &[]);
                return self.finds(
                    it.name.at,
                    Finding::UnfoldableModule {
                        leaf: self.leaf_read(i, it, taken_from, &exports, asked),
                        module: self.module_spelled(&row.table, name),
                    },
                );
            }
            let (y, table) = (ModuleWord::of(it.local()), Arc::clone(&row.table));
            self.qualifier_is_new(&y.last(), &table.module, &table)?;
            let whole = format!("{}.{}", i.module.name, it.name.text);
            let rename = it.rename.map(|rename| rename.text);
            let at = (&*table.module, Some(&*exports));
            let why = self.a_module_and_no_item(i, (&whole, None), rename, at);
            return self.err(it.name.at, why);
        }
        if let Some(row) = module_row.filter(|_| i.form != Some(LeafForm::Item)) {
            let table = self.behind_the_row(&exports, row, Arc::clone(&row.table));
            let (table, public) = (self.as_applied(i, taken + 1, table)?, row.public);
            if table.wants_its_terms() {
                self.all_given(Passes::wanting(), (it.name.text, it.name.at))?;
            }
            // (a table may have an item under the module's spelling: a leaf that does not say which it brings then brings both)
            let an_item_too = i.form.is_none() && self.asked.has_a_row(&exports, name);
            self.asked.led_into(&table.module, it.name.at);
            if i.public && !public {
                let asked = self.named_by(name, &[]);
                return self.finds(
                    it.name.at,
                    Finding::PrivateIsNotPassedOn {
                        leaf: self.leaf_read(i, it, taken_from, &exports, asked),
                        module: Some(self.module_spelled(&table, name)),
                        a_block: exports.block_in > 0,
                    },
                );
            }
            self.may_pass_on(i, &table, it.name.at)?;
            // (With no braces the module alone is meant. An item of that spelling stands in braces, and is spoken of only if the line in braces would be admitted: if it is
            // a definition whose body this line may pass on.)
            if let (Some(LeafForm::Module), Some(rooted)) = (i.form, i.written)
                && i.unfoldable
            {
                let items = self.asked.named(&exports, name);
                let has_a_body_to_pass_on = !items.is_empty()
                    && items.iter().all(|h| {
                        self.globals.get(h.global).kind.may_be_unfolded()
                            && h.unfold
                            && (h.public || !i.public)
                            && self.asked.unfolds_outside(&exports, h)
                    });
                if has_a_body_to_pass_on {
                    let asked = self.named_by(name, &items);
                    return self.finds(
                        it.name.at,
                        Finding::UnfoldableModuleBesideAnItem {
                            leaf: self.leaf_read(i, it, taken_from, &exports, asked),
                            module: self.module_spelled(&table, name),
                            write: self.with_what_it_brings_in_braces(
                                i,
                                it,
                                rooted,
                                &exports,
                                (name, false),
                            ),
                        },
                    );
                }
            }
            if i.unfoldable && !an_item_too {
                let asked = self.named_by(name, &[]);
                return self.finds(
                    it.name.at,
                    Finding::UnfoldableModule {
                        leaf: self.leaf_read(i, it, taken_from, &exports, asked),
                        module: self.module_spelled(&table, name),
                    },
                );
            }
            self.leaf_brought.0 = true;
            let y = ModuleWord::of(it.local());
            let y = y.last();
            if let Some(leaf) = self.leaves.last_mut() {
                leaf.brought = Some(table.module.clone());
                leaf.name = y.name.to_string();
            }
            // (also where another line has given the module this name by its own path: the loader goes by the last line for a name)
            let as_written = format!("{}.{}", i.module.name, it.name.text);
            (self.frames.lines_mut(self.lines_of).through_rows).push((y.name.kept(), as_written));
            (self.from_private_rows).extend((!public).then(|| y.name.kept()));
            match self.qualifier_is_new(&y, &table.module, &table)? {
                true => self.enter_a_module((&y.name, y.at), &table, Arc::clone(&table), i.public),
                false => self.marks_the_row(&y.name, i.public),
            }
            if !an_item_too {
                return Ok(());
            }
        }
        self.leaf_brought.1 = true;
        let hits = match &member {
            Some(row) => vec![row],
            None => self.asked.named(&exports, name),
        };
        if hits.is_empty() && self.asked.has_syntax(&exports, name, self.header_told) {
            let asked = Self::name_of_syntax(name);
            return self.finds(
                it.name.at,
                Finding::SyntaxAsAName {
                    leaf: self.leaf_read(i, it, taken_from, &exports, asked),
                },
            );
        }
        if hits.is_empty()
            && let Some(mut why) = self.a_child_in_braces(i, it, &exports, name)
        {
            if self.asked.hides(&exports, name) {
                let module = self.on_a_line(&exports.module);
                why.append(format!(
                    " (`{module}` also has a name `{}`, which is private)",
                    crate::names::shown(&name)
                ));
            }
            return self.err(it.name.at, why);
        }
        if hits.is_empty() {
            // (of a path that goes on, the step that is missing)
            let of_a_file = self.plugins.leave_to_a_file(&exports.module) && exports.block_in == 0;
            let ends = !name.contains('.');
            let goes_on = !ends && self.mod_lines.is_some() && of_a_file;
            // (the line's path up to this table, through the rows that denote modules)
            let gone = &it.name.text[..it.name.text.len() - name.len()];
            let led_to = format!("{}.{gone}", i.module.name);
            let led_to = Unmarked::of(led_to.trim_end_matches('.')).to_string();
            let path = format!("{}.{name}", self.mounts.written(&led_to));
            let dashed = self.dashed_in(&exports, name);
            let name = name.split('.').next().unwrap_or(name);
            // (a folder on the way to a mount, which the path names or leaves)
            if (self.mounts).lie_below(&format!("{}.{name}", self.mounts.written(&led_to))) {
                let (past, _) = self.mounts.past_the_folders(&path);
                return self.err(it.name.at, self.leads_nowhere(past));
            }
            let known = match self.why_it_is_left_out(&exports, name, it.name.at) {
                None => (self.of_prim(None, &exports.module, name))
                    .map(|hint| Hint::OfPrim { hint })
                    .or(
                        (self.built_in(name).filter(|_| ends && it.rename.is_none())).map(|word| {
                            Hint::BuiltIn {
                                word: Self::word_of_antts(word),
                            }
                        }),
                    )
                    .or(dashed.map(|name| Hint::DidYouMean {
                        name: Self::name_spelling(&name),
                    }))
                    .or_else(|| self.the_nearest_in(&exports, name).filter(|_| ends))
                    .or_else(|| {
                        // (in the file's own library a sibling's name must not hide that a `mod` line may be missing)
                        let library = |module: &str| module.split('.').next().map(str::to_string);
                        let own = self.module_name.as_deref().and_then(library);
                        let a_line = of_a_file && own == library(&exports.module);
                        self.the_nearest_module_in(&exports, name, if a_line { 0 } else { 2 })
                    })
                    .or(goes_on.then(|| Hint::NoModLine {
                        module: self.module_had(&exports),
                        name: self.named_by(name, &[]),
                    })),
                known => known,
            };
            // (spelled as a line of this file writes it: [`Self::on_a_line`])
            let glob = (name == "*")
                .then(|| Self::module_in_text(&exports, self.on_a_line(&exports.module)));
            let refused = crate::message::ImportRefused {
                mounts: self.mounts.clone(),
                written: led_to,
                from: self.module_name.clone(),
                why: WhyNot::NoSuchName {
                    module: exports.module.clone(),
                    name: name.to_string(),
                },
            };
            let asked = self.named_by(name, &[]);
            return self.finds(
                it.name.at,
                Finding::NoSuchName {
                    leaf: self.leaf_read(i, it, taken_from, &exports, asked),
                    refused: Box::new(refused),
                    hint: known.map(Box::new),
                    glob: glob.map(Box::new),
                },
            );
        }
        // (what each finding below holds of the line and of the rows that answered)
        let leaf = |s: &Self| {
            let asked = s.named_by(name, &hits);
            s.leaf_read(i, it, taken_from, &exports, asked)
        };
        if i.public && hits.iter().any(|h| !h.public) {
            return self.finds(
                it.name.at,
                Finding::PrivateIsNotPassedOn {
                    leaf: leaf(self),
                    module: None,
                    a_block: exports.block_in > 0,
                },
            );
        }
        // (a type, a constructor, a record or a field has no body, whoever asks)
        if i.unfoldable && (hits.iter()).any(|h| !self.globals.get(h.global).kind.may_be_unfolded())
        {
            return self.finds(
                it.name.at,
                Finding::UnfoldableNoDefinition { leaf: leaf(self) },
            );
        }
        if i.unfoldable && hits.iter().any(|h| !h.unfold) {
            return self.finds(
                it.name.at,
                Finding::UnfoldableNotFromHere { leaf: leaf(self) },
            );
        }
        // (Refuses the word on a row that only a module below may unfold. A line without `pub` too: beside a plain `pub use` of the name
        // it would make one row with both marks, and that row would claim the right for everyone.)
        if i.unfoldable && (hits.iter()).any(|h| !self.asked.unfolds_outside(&exports, h)) {
            return self.finds(
                it.name.at,
                Finding::UnfoldableOnlyBelow { leaf: leaf(self) },
            );
        }
        if let Some(b) = it.rename {
            self.check_usable_word(b.text, b.at)?;
        }
        // (Asked last of what the line's own words can fail by, so that the line that it says to write is not refused for its marks or its new name.)
        if i.form == Some(LeafForm::Module) {
            let left = (name, member.is_some());
            return self.finds(
                it.name.at,
                Finding::EndsAtNoModule {
                    leaf: leaf(self),
                    write: (i.written).map(|rooted| {
                        self.with_what_it_brings_in_braces(i, it, rooted, &exports, left)
                    }),
                },
            );
        }
        let local = match it.rename {
            Some(b) => b.text.to_string(),
            None => name.to_string(),
        };
        // (an item may share its spelling with a module that a line brings, but not with a child)
        // ([`takes_the_name`], with the item's marks dropped once)
        let unmarked = Unmarked::of(&local);
        let is_a_childs = |c: &Unmarked<'_>| unmarked == *c;
        let declared_child = self.declared_children().any(|c| is_a_childs(&c));
        self.a_line_brings(&unmarked);
        let given_child = self.some_given_child(is_a_childs);
        if (declared_child || given_child) && self.meets_the_children(&local) {
            return self.finds(
                it.local().at,
                Finding::UnderAChildsName {
                    leaf: leaf(self),
                    local: self.named_by(&local, &[]),
                    given: !declared_child,
                },
            );
        }
        // (of what a line brings, the table's row says whether it is a constructor, and of which type)
        #[expect(
            clippy::disallowed_methods,
            reason = "the ids are of rows that this line, or a line before it, asked a table for"
        )]
        let said = self.globals.looks().as_its_table_says();
        let is_con = |g: GlobalId| said.data_type_of(g).is_some();
        // two different rows under one name: an error here, not on use
        // (constructors of one spelling may share it: they overload)
        let imports = &self.lines_in_hand().imports;
        if let Some(taken_by) = imports.held_against(&local).find(|m| {
            // neither the same row again nor one more constructor of the spelling
            let again = |one: &&Import| {
                one.global == m.global
                    && self.levels_passed(&exports, one) == imports.passes(&local, m.global)
            };
            !(hits.iter().any(again)
                || (is_con(m.global) && hits.iter().all(|one| is_con(one.global))))
        }) {
            return self.finds(
                it.local().at,
                Finding::UnderATakenName {
                    leaf: leaf(self),
                    local: self.named_by(&local, &[]),
                    taken_by: self.item(taken_by.global, crate::names::shown(&local).into_owned()),
                },
            );
        }
        let hits: Vec<Import> = hits.into_iter().cloned().collect();
        for h in hits {
            if let Some(leaf) = self.leaves.last_mut() {
                leaf.items.push(h.global);
                leaf.name.clone_from(&local);
                leaf.unfolds |= h.unfold;
            }
            self.notes_the_home_of(h.global, it.name.at);
            let site = self.globals.for_the_editor(h.global);
            let kind = self.res_kind_for_the_editor(h.global);
            self.record(it.name.at, site, kind);
            if let Some(b) = it.rename {
                self.record(b.at, site, kind);
            }
            // (whichever line brings the right to unfold it: the file has it from then on)
            if h.unfold {
                self.may_unfold.insert(h.global);
            }
            let joining = Import {
                spelling: local.clone(),
                global: h.global,
                // (a line that is read among declarations is in a block, whose fixity lines may name what it brings)
                fixity: (self.frames.fixity(self.frames.len() - 1, &local))
                    .filter(|_| self.in_the_body)
                    .or(h.fixity),
                public: i.public,
                // (what the line passes on to whoever holds THIS module's row)
                unfold: i.unfoldable,
                passes: self
                    .all_given(self.levels_passed(&exports, &h), (it.name.text, it.name.at))?,
                own: false,
            };
            // (two constructors may share a spelling only if the order of the lines decides
            // nothing between them; one operator brought twice must keep one fixity, E172)
            #[expect(
                clippy::disallowed_methods,
                reason = "the ids are of rows that this line, or a line before it, asked a table for"
            )]
            let said = self.globals.looks().as_its_table_says();
            let imports = &self.lines_in_hand().imports;
            if let Some(clash) = imports.clash(&joining, &|g| said.data_type_of(g)) {
                let asked = self.named_by(name, &[&h]);
                return self.finds(
                    it.local().at,
                    Finding::ImportsClash {
                        leaf: self.leaf_read(i, it, taken_from, &exports, asked),
                        clash: self.clash_found(&joining, &clash),
                    },
                );
            }
            // the same row listed twice (or by two lines) is one, with the marks of both
            let a_type = matches!(kind, ResKind::Sort | ResKind::Record);
            let lines = self.frames.lines_mut(self.lines_of);
            if a_type && self.toks.in_blocks.get().is_some() {
                let from = (Arc::clone(&exports), h.spelling.clone());
                lines.types.entry(local.clone()).or_default().push(from);
            }
            if (lines.imports.held_against(&local)).any(|m| m.global == h.global) {
                for row in
                    (lines.used.iter_mut()).filter(|r| r.global == h.global && r.spelling == local)
                {
                    row.public |= i.public;
                    row.unfold |= i.unfoldable;
                }
                continue;
            }
            #[expect(
                clippy::disallowed_methods,
                reason = "the ids are of rows that this line, or a line before it, asked a table for"
            )]
            let said = self.globals.looks().as_its_table_says();
            (self.frames.sorts).extend(said.data_type_of(h.global).map(|it| (h.global, it)));
            let lines = self.frames.lines_mut(self.lines_of);
            lines.used.push(joining.clone());
            if said.is_a_pattern(h.global) {
                lines.marked.push((local.clone(), h.global));
                if !self.marked.iter().any(|t| t.module == exports.module) {
                    self.marked.push(Arc::clone(&exports));
                }
            }
            let data_type_of = |g: GlobalId| said.data_type_of(g);
            (lines.imports).enter(joining, Came::Asked, &data_type_of, &mut self.ops);
        }
        self.settle_what_is_shared(&local, it.local().at, self.lines_of);
        // (Not under a new name: the line that brings the module would have to give it that name too, and an advised line's `as` is a stand-in, [`crate::message::Import::renamed`].)
        if let (Some(LeafForm::Item), Some(row), None) = (i.form, module_row, it.rename) {
            let path = format!("{}.{}", i.module.name, it.name.text);
            self.passed_by.push((local, Arc::clone(&row.table), path));
        } else if let (Some(LeafForm::Item), None) = (i.form, it.rename)
            && self.a_child_to_be_named(&exports.module, name).is_some()
        {
            let path = format!("{}.{}", i.module.name, it.name.text);
            self.children_passed_by.push((local, path));
        }
        Ok(())
    }

    /// Whether a `use` path that has come to the table `exports` and goes on `head.rest` steps into the module that the table's row `head` denotes, whose table is
    /// `seen`. Not where `rest` is a member of an item that the table has under `head` too. Unless the module has that very thing under the name, as a data
    /// type's own module has its constructors: then the module's row brings it, with the fixity and the marks that it has there.
    fn a_use_path_goes_into(
        &self,
        seen: &ModuleExports,
        exports: &ModuleExports,
        head: &str,
        rest: &str,
    ) -> bool {
        if !self.is_a_member_behind_a_row(exports, head, rest) {
            return true;
        }
        let [item] = self.asked.named(exports, head)[..] else {
            return true;
        };
        let there = self.asked.named(seen, rest);
        !there.is_empty() && there.iter().all(|r| !self.covers(item.global, r))
    }

    /// Whether `head.member`, read in the table `exports`, is a member of the item that the table has under `head`: the table has one item of that
    /// spelling, it has members, and `member` is the name of one. (A dotted path is no member's name: no member has members.)
    pub(super) fn is_a_member_behind_a_row(
        &self,
        exports: &ModuleExports,
        head: &str,
        member: &str,
    ) -> bool {
        match self.asked.named(exports, head)[..] {
            [item] if self.asked.is_namespace(exports, item) => {
                self.has_member(item.global, member)
            }
            _ => false,
        }
    }

    /// `head.member` at the end of a `use` path, where `head` is a row of `exports` that denotes no module: the row for the member.
    /// - A data type's constructor is a row of the table already. Of the rows that the bare `member` would bring, it is the one that is
    ///   a constructor of `head`, as it stands there, with its own marks and fixity.
    /// - A record's field (its projection function) is a row of no table. The row is made
    ///   here, with `head`'s `pub` and `unfoldable` marks.
    ///
    /// What else a data type's name is followed by in a term (`ℕ.NoConfusion`, `ℕ.Below`) is made where it is written and is no item, so no
    /// row can denote it.
    ///
    /// `(i, it, taken_from)`: the line, its item whose path this is, and the table that the line takes it from, for a finding ([`Self::leaf_read`]).
    pub(super) fn member_row(
        &mut self,
        (i, it, taken_from): (&ImportWords<'_>, &ImportItem<'_>, &ModuleExports),
        exports: &ModuleExports,
        head: &str,
        member: &str,
    ) -> SResult<Import> {
        use crate::matter::scope::{Finding, NoItem};
        let at = it.name.at;
        let shown = |n: &str| crate::names::shown(&n).into_owned();
        let rows = self.asked.named(exports, head);
        // (what a finding here holds of the line, and of the rows that answered to `head`)
        let leaf = |s: &Self| {
            let asked = s.named_by(head, &rows);
            s.leaf_read(i, it, taken_from, exports, asked)
        };
        let [row] = rows[..] else {
            return self.finds(
                at,
                Finding::ThroughAConstructor {
                    leaf: leaf(self),
                    member: self.named_by(member, &[]),
                },
            );
        };
        let kind = self.globals.get(row.global).kind;
        if kind == GlobalKind::Sort
            && let Some(con) = self.globals.looks().con_of(row.global, member)
            && let Some(own) = (self.asked.named(exports, member).iter()).find(|r| r.global == con)
        {
            return Ok((*own).clone());
        }
        let found = match kind {
            GlobalKind::Record => self.globals.looks().field_of(row.global, member),
            _ => None,
        };
        let Some(global) = found else {
            let derived =
                kind == GlobalKind::Sort && self.derived_named(row.global, member).is_some();
            let constructor = (kind == GlobalKind::Sort)
                .then(|| self.globals.looks().con_of(row.global, member))
                .flatten();
            let elsewhere = constructor.is_some();
            let finding = Finding::EndsInNoItem {
                leaf: leaf(self),
                member: match constructor {
                    Some(constructor) => self.item(constructor, shown(member)),
                    None if kind == GlobalKind::Record => Self::label_spelling(member),
                    None => self.named_by(member, &[]),
                },
                why: match kind {
                    _ if derived => NoItem::Derived,
                    _ if elsewhere => NoItem::ConstructorNotPassedOn,
                    GlobalKind::Sort => NoItem::NoConstructor,
                    GlobalKind::Record => NoItem::NoField,
                    _ => NoItem::NoMember,
                },
            };
            return self.finds(at, finding);
        };
        self.field_refused(global, crate::names::shown(&head), at)?;
        let (fixity, field_public) = match self.globals.get(global).kind {
            GlobalKind::Field { fixity, public, .. } => (fixity, public),
            _ => (None, true),
        };
        Ok(Import {
            spelling: member.to_string(),
            global,
            fixity,
            public: row.public && field_public,
            unfold: row.unfold,
            passes: row.passes.clone(),
            own: row.own,
        })
    }
}
