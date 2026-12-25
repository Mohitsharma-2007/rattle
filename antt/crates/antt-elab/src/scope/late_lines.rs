// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! `use` lines that are read where declarations are: those among the declarations, and those of the header that give terms to a module or go through a name that such a line brings.

use super::*;
use crate::matter::scope::Finding;
use antt_text::show::Step;
use layers::{Module, Takes};

/// A name that such a line has brought, or such a name of the header's, if it passes terms or leads to names that do.
pub(super) struct UsedHere {
    name: String,
    /// [`OpenedFrom::Used`] or [`OpenedFrom::UsedBehind`]
    means: OpenedFrom,
    fixity: Option<Fixity>,
    /// its line was read here, and not with the header
    late: bool,
    /// it is told with the others of its kind ([`Scoper::plain_names_in_force`])
    plain: bool,
}

/// What is told with each group, until a block or a line begins or ends, or a name is bound that a line brings.
#[derive(Default)]
pub(super) struct InForce {
    /// [`Scoper::used_in_force`]
    used: std::cell::OnceCell<Vec<OpenedHere>>,
    /// [`Scoper::covered_for_good`]
    covered: std::cell::OnceCell<Vec<String>>,
}

/// Whether it is a block's table behind a name that has arguments, so that a line gives it the rest of its terms.
fn takes_the_rest(table: &ModuleExports) -> bool {
    let given = &table.taken_at;
    table.block_in > 0 && !given.is_empty() && !given.is_same() && given.all_given()
}

impl<'a, 't> Scoper<'a, 't> {
    /// The definition [`PARAMETERS`] of the block that is named at `at`, under the name that is made of `hint`.
    pub(super) fn make_the_parameters(
        &mut self,
        admit: &mut dyn Admit,
        (hint, public): (&str, bool),
        at: Span,
    ) -> SResult<(Option<Scoped>, Import)> {
        let mut g = self.new_group(None, true);
        let from = g.nodes();
        let nothing = g.record_lit(Vec::new(), at);
        g.made_for_no_text(from);
        let name = self.generated_for_an_open(hint, at);
        let name = crate::names::NameRef::of_name_tok(name);
        self.admit_made(admit, g.arguments(nothing, name), public)
    }

    fn admit_made(
        &mut self,
        admit: &mut dyn Admit,
        built: Result<crate::session::entry::Built<'t>, b::Misuse>,
        public: bool,
    ) -> SResult<(Option<Scoped>, Import)> {
        let built = built.unwrap_or_else(|m| crate::build::scope_checker_misused_the_builder(&m));
        let mut g = built.into_scoped();
        g.private = !public;
        let (tok, names) = (g.declared_names()[0], shown::bodies_of(&g, true));
        let name = self.text(tok).to_string();
        let (back, made) = self.admit_unnamed(admit, g)?;
        self.note_definitions(&[(tok, made)], &Sealing::default(), false, names);
        // (both answers are dropped: the session reports the refusal)
        _ = (admit.fields_of_the_open(), admit.refused_the_open());
        Ok((back, Import::lent_as(name, made, None)))
    }

    /// The header's lines that waited for the file's parameters.
    // TODO: they should cover what a glob brings, as other lines do
    pub(super) fn read_the_lines_that_waited(
        &mut self,
        admit: &mut dyn Admit,
    ) -> SResult<Vec<Scoped>> {
        let mut waiting = std::mem::take(&mut self.waiting_lines);
        let names = (waiting.iter().flat_map(|it| it.0.leaves(false, false)))
            .map(|it| (it.local(), Takes::Applied(false, false)));
        (self.frames).cover(self.frames.top(), self.by_name(names));
        let mut out = Vec::new();
        while !waiting.is_empty() {
            // (a line whose path begins with a name of a later one comes after that)
            let free = |it: &(&cst::UseDecl, _)| {
                let path = self.text(it.0.tree.span_tokens().0);
                (self.covered_below(antt_text::show::first_name(path))).is_none_or(|by| {
                    let (first, last) = it.0.span_tokens();
                    (first..=last).contains(&by.0)
                })
            };
            let (line, marks) = waiting.remove(waiting.iter().position(free).unwrap_or(0));
            out.extend(self.late_line(line, marks, admit)?);
        }
        self.share_constructors_with_the_header();
        self.read_the_empty_groups();
        Ok(out)
    }

    /// Keeps `u`'s empty groups for [`Self::read_the_empty_groups`], but for a path that is given arguments, which is read with them.
    pub(super) fn keep_the_empty_groups(&mut self, u: &cst::UseDecl) {
        let given = u.applied.as_ref().is_some_and(|it| it.rest.is_none());
        let groups = u.empty_groups().into_iter();
        (self.empty_groups).extend(groups.filter(|it| !given || !it.groups.is_empty()));
    }

    /// Refuses each empty group whose path leads to no module. The path is read like a path in a term. A path that begins with a name from a waiting line is kept for later.
    pub(super) fn read_the_empty_groups(&mut self) {
        if self.empty_groups.is_empty() {
            return;
        }
        let waiting = (self.waiting_lines.iter()).flat_map(|it| it.0.leaves(false, false));
        let later =
            TextSet::from_iter(waiting.filter_map(|it| self.text(it.local()).rsplit('.').next()));
        for group in std::mem::take(&mut self.empty_groups) {
            let (path, at) = (group.whole(self.src, self.toks), self.span(group.path));
            let rooted = group.rooted(self.src, self.toks);
            if !rooted && later.contains(antt_text::show::first_name(&path)) {
                self.empty_groups.push(group);
            } else if let Err(e) = self.module_at_the_end_of(&path, rooted, at) {
                let e = self.or_for_a_refused_leaf(e);
                if e.kind != ScopeErrorKind::NotChecked {
                    self.empty_groups_refused.push(e);
                }
            }
        }
    }

    /// Whether `first` (the leading segment of `path`) names a library or mount visible at the roots.
    fn is_a_library_at_the_roots(&self, path: &str, first: &str) -> bool {
        let plain = Unmarked::of(first);
        let first = plain.characters();
        if self.mounts.whole(path).is_some() || self.mounts.lie_below(first) {
            return true;
        }
        if self.mounts.hide(first) {
            return false;
        }
        let is_real_module = |entry: Result<&Arc<ModuleExports>, &crate::message::WhyNot>| {
            matches!(
                entry,
                Ok(_)
                    | Err(crate::message::WhyNot::Stopped { .. }
                        | crate::message::WhyNot::Cycle { .. }
                        | crate::message::WhyNot::Private { .. }
                        | crate::message::WhyNot::AtALimit { .. })
            )
        };
        let below = |m: &str| m.strip_prefix(first).is_some_and(|r| r.starts_with('.'));
        let has_real_below = self.mentioned.as_ref().is_some_and(|all| {
            let before = |m: &String| m.bytes().lt(first.bytes().chain(*b"."));
            all[all.partition_point(before)..]
                .iter()
                .take_while(|m| below(m))
                .any(|m| {
                    self.available
                        .get(m.as_str())
                        .is_some_and(|r| is_real_module(r.as_ref()))
                })
        });
        let taken_below = self.taken_from.any(|p, _| p == first || below(p));
        let held_library = self.held(first).is_some_and(is_real_module);
        self.is_a_library(first, false)
            || self
                .module_name
                .as_deref()
                .is_some_and(|m| antt_text::show::first_name(m) == first)
            || taken_below
            || held_library
            || has_real_below
            || self.not_at_hand.iter().any(|it| it == first)
    }

    /// Refuses an unrooted `use` path whose first name was brought into the header by a glob alone
    /// when it also names a library or mount at the roots.
    fn glob_covers_library(&self, path: &str, rooted: bool, at: Span) -> SResult<()> {
        if rooted {
            return Ok(());
        }
        let first = antt_text::show::first_name(path);
        if first == crate::session::PRIM_MODULE_NAME {
            return Ok(());
        }
        let plain = Unmarked::of(first);
        let key = plain.characters();
        let glob_path = self.glob_modules.get(key).or_else(|| {
            (!self.header().qualifiers.has(&plain))
                .then(|| self.glob_items.get(key))
                .flatten()
        });
        let Some(glob_path) = glob_path else {
            return Ok(());
        };
        // If a nearer binding hides what the header glob brought, the glob does not cover this path.
        if self.lookup_local(first).is_some()
            || self.block_named(first).is_some()
            || self.own_child_named(first).is_some()
            || self.lookup_blocks(first).is_some()
            || self.is_lent_alone(first)
            || self.frames.outward().any(|(frame, f)| {
                frame > HEADER
                    && (f.lines.qualifiers.has(&plain) || f.lines.imports.denotes(first).is_some())
            })
        {
            return Ok(());
        }
        if self.libraries.is_none() && self.mentioned.is_some() {
            self.asked.probe_library_root(format!("{path}._"), at);
        }
        if !self.is_a_library_at_the_roots(path, first) {
            return Ok(());
        }
        self.finds(
            at,
            Finding::GlobCoversALibrary {
                glob: Self::as_it_is_kept(glob_path),
                name: Self::as_it_is_kept(&crate::names::shown(first)),
            },
        )
    }

    /// The table of the module to which `path`, at `at`, leads.
    pub(super) fn module_at_the_end_of(
        &self,
        path: &str,
        rooted: bool,
        at: Span,
    ) -> SResult<Arc<ModuleExports>> {
        // (`_` is no item's name, so the walk ends at the module)
        let names = &format!("{path}._");
        if let Some((table, "_")) = self.module_path_read(Dotted { rooted, names }, at)
            && let Some(table) = self.for_a_line(table)
        {
            return Ok(table);
        }
        let first = antt_text::show::first_name(path);
        let past = |e| self.or_past_what_hides(e, (first, rooted));
        let block = self.block_named(first).filter(|_| !rooted);
        if let Some((k, _)) = block.filter(|it| self.is_below(it.0).is_some()) {
            let line = self.line_below(k, at)?;
            return (self.finds(at, Finding::LineBeginsAtABlockBelow { line })).map_err(past);
        }
        let begins = || self.path_begins(Dotted { rooted, names });
        let bars = match self.asked.for_what_only_a_refusal_tells(begins) {
            it if matches!(it, Begins::Own(_)) || self.named.by_the_own_path.get() => {
                return self.finds(at, Finding::UseOfTheFilesOwnPath);
            }
            means::Begins::NotHad(module, rest) => {
                let whole = format!("{module}.{rest}");
                self.not_had_on_the_way(whole.trim_end_matches("._"), "_", true)
            }
            _ => self.not_had_on_the_way(path, "_", rooted),
        };
        let names = path;
        match bars {
            Some(bars) => self.err(at, Self::barred(Dotted { rooted, names }, bars)),
            None => {
                let path = Self::dotted_name(Dotted { rooted, names });
                (self.finds(at, Finding::PathOfAUseLeadsToNoModule { path })).map_err(past)
            }
        }
    }

    /// `e`, with the way to the child or library `first`, if a name of a named block hides it.
    fn or_past_what_hides(&self, mut e: ScopeError, (first, rooted): (&str, bool)) -> ScopeError {
        let library = || self.leads_on(first).then(|| first.to_string());
        let hidden = (!rooted && self.frames.a_table_has(first))
            .then(|| self.own_child_named(first).or_else(library));
        if let Some(it) = hidden.flatten() {
            let it = crate::names::written_behind_package(&self.mounts.written(&it));
            let first = crate::names::shown(first);
            (e.message).advise(format!("what `{first}` hides is written `{it}`"));
        }
        e
    }

    /// Reads `u`. `marks`: `pub` and `unfoldable`. A refused line of the header that is `pub` or brings a module stops the file, but not a reading of the names alone; of another, the names are entered as not admitted.
    pub(super) fn late_line(
        &mut self,
        u: &'a cst::UseDecl,
        marks: (bool, bool),
        admit: &mut dyn Admit,
    ) -> SResult<Vec<Scoped>> {
        self.known = None;
        let leaves = u.leaves(marks.0, marks.1);
        let (in_the_body, top) = (u.in_the_body, self.frames.top());
        self.lines_of = match self.frames[top].module {
            _ if !in_the_body => HEADER,
            Some(ModuleId::OF_THE_LINE) => FILE,
            _ => top,
        };
        self.uncover(leaves.iter().map(cst::UseLeaf::local));
        let lines = self.lines_in_hand();
        let had = (
            lines.used.len(),
            lines.used_modules.len(),
            self.leaves.len(),
        );
        let rows = lines.used.iter().take_while(|_| marks.0 && in_the_body);
        let public = Vec::from_iter(rows.map(|it| it.public));
        let mut back = Vec::new();
        let read = (self.late_leaves((u, marks), &leaves, (&mut back, admit)))
            .and_then(|()| self.pass_nothing_private(&leaves))
            .and_then(|()| self.in_one_step(&leaves, (&mut back, admit)));
        #[expect(
            clippy::disallowed_methods,
            reason = "the ids are of rows that the line asked a table for"
        )]
        let said = self.globals.looks().as_its_table_says();
        let lines = self.lines_in_hand();
        let brought = (lines.used[had.0..].iter()).map(|row| UsedHere {
            plain: in_the_body
                && u.applied.is_none()
                && row.passes.is_empty()
                && !atoms::has_a_hole(&row.spelling)
                && said.data_type_of(row.global).is_none()
                && !said.is_an_instance(row.global),
            name: row.spelling.clone(),
            means: OpenedFrom::Used(row.global, row.passes.clone()),
            fixity: row.fixity,
            late: true,
        });
        let mut here = Vec::from_iter(brought);
        // (a type that has come beside a module's name covers some of what was told)
        let told = |name: &&str| {
            let behind = |it: &UsedHere| matches!(it.means, OpenedFrom::UsedBehind(_));
            lines.shared.contains_key(*name)
                && (lines.told.iter()).any(|it| it.name == *name && behind(it))
        };
        let shared = here.iter().map(|it| &*it.name).filter(told);
        let modules = lines.used_modules[had.1..].iter();
        let modules = (modules.map(|it| it.spelling.characters()).chain(shared))
            .filter_map(|it| self.told_behind(it));
        let mut modules = Vec::from_iter(modules);
        self.leaves.truncate(had.2);
        let lines = self.frames.lines_mut(self.lines_of);
        let anew = |it: &UsedHere| modules.iter().any(|new| new.name == it.name);
        if !modules.is_empty() {
            (lines.told).retain(|it| matches!(it.means, OpenedFrom::Used(..)) || !anew(it));
        }
        lines.told.append(&mut here);
        lines.told.append(&mut modules);
        if in_the_body {
            let rows = (lines.used.iter_mut()).take_while(|_| marks.0 && read.is_err());
            let was = public.into_iter().chain(std::iter::repeat(false));
            rows.zip(was).for_each(|(row, was)| row.public = was);
            lines.used_modules.truncate(had.1);
        }
        self.lines_of = HEADER;
        self.in_force = Default::default();
        match read {
            // (other modules are found by the header's rows for modules)
            // (if that reading stopped, no module would be fetched for the paths in the file's terms)
            Err(e)
                if !in_the_body
                    && leaves.iter().any(|it| it.public || it.groups.is_empty())
                    && !self.goes_on_past(&e) =>
            {
                return Err(e);
            }
            Err(e) => self.refuse_leaves(admit, &leaves, e),
            Ok(()) => {}
        }
        if in_the_body {
            self.keep_the_empty_groups(u);
            self.read_the_empty_groups();
        }
        Ok(back)
    }

    /// What the rows pass that `leaves` have made or marked.
    fn passed_by_the_rows_of(&self, leaves: &[cst::UseLeaf]) -> impl Iterator<Item = &Passes> {
        let named = move |row: &str, module: bool| {
            (leaves.iter().filter(|it| it.groups.is_empty() == module))
                .any(|it| self.last_name(it.local()) == row)
        };
        let lines = self.lines_in_hand();
        let modules =
            (lines.used_modules.iter()).filter(move |row| named(row.spelling.characters(), true));
        (lines
            .used
            .iter()
            .filter(move |row| named(&row.spelling, false)))
        .map(|row| &row.passes)
        .chain(modules.map(|row| &row.table.taken_at))
    }

    /// Refuses the rows of a `pub` line, if they pass the arguments of a line of this file that name something private.
    fn pass_nothing_private(&self, leaves: &[cst::UseLeaf]) -> SResult<()> {
        let Some(leaf) = leaves.first().filter(|leaf| leaf.public) else {
            return Ok(());
        };
        (self.passed_by_the_rows_of(leaves))
            .flat_map(|passes| passes.rows().map(GlobalId))
            .try_for_each(|line| {
                self.arguments_show_nothing_private((self.span(leaf.local()), line), leaf.local())
            })
    }

    /// Where the rows of a `pub` line give terms to a line that gives terms, a definition is made that lists what that comes to. So terms do not double from one module that passes them on to the next.
    fn in_one_step(
        &mut self,
        leaves: &[cst::UseLeaf],
        (back, admit): (&mut Vec<Scoped>, &mut dyn Admit),
    ) -> SResult<()> {
        let Some(leaf) = (leaves.first()).filter(|it| it.public && !self.in_a_named_block()) else {
            return Ok(());
        };
        let (at, mut made) = (self.span(leaf.local()), Vec::<Passes>::new());
        for passes in Vec::from_iter(self.passed_by_the_rows_of(leaves).cloned()) {
            // (Only where they begin at a line of this file: the definition takes its parameters, and so must the steps that it stands for.)
            if let [Step::Terms(_), ..] = passes.steps()
                && passes.all_given()
                && let [.., Step::Terms(_), Step::Terms(last)] = passes.fewest()
                && !made.contains(&passes)
            {
                let before = passes.fewest().split_last().expect("two").1;
                let mut g = self.new_group(None, true);
                let from = g.nodes();
                let listed = g.global_at(GlobalId(*last), Passes::by(before.to_vec()), at);
                g.made_for_no_text(from);
                let hint = self.text(leaf.local()).rsplit('.').next();
                let name = self.name_for_a_value(hint.unwrap_or_default(), at);
                let (group, row) = self.admit_made(admit, g.arguments(listed, name), true)?;
                back.extend(group);
                made.push(passes.by_way_of(&[Step::Terms(row.global.0)]));
                self.made_rows.push(row);
            }
        }
        let one = |passes: &Passes| made.iter().find(|it| *it == passes).cloned();
        let lines = self.frames.lines_mut(self.lines_of);
        for row in &mut lines.used {
            row.passes = one(&row.passes).unwrap_or(row.passes.clone());
        }
        for row in &mut lines.used_modules {
            if let Some(one) = one(&row.table.taken_at) {
                Arc::make_mut(&mut row.table).taken_at = one;
            }
        }
        Ok(())
    }

    fn refuse_leaves(&mut self, admit: &mut dyn Admit, leaves: &[cst::UseLeaf], e: ScopeError) {
        let named = leaves.iter().filter(|it| !it.glob(self.src, self.toks));
        let list = named.map(|leaf| cst::UsingItem {
            under: [].into(),
            name: match self.text(leaf.local()).rsplit_once('.') {
                Some((_, last)) => self.given_for_an_open(last, self.span(leaf.local())),
                None => leaf.local(),
            },
            alias: None,
        });
        let list = Vec::from_iter(list);
        self.enter_failed_names(admit, &list, &e);
        if e.kind != ScopeErrorKind::NotChecked {
            self.errors.push(e);
        }
    }

    fn late_leaves(
        &mut self,
        (u, marks): (&'a cst::UseDecl, (bool, bool)),
        leaves: &[cst::UseLeaf],
        (back, admit): (&mut Vec<Scoped>, &mut dyn Admit),
    ) -> SResult<()> {
        let empty = u.empty_groups();
        let (first, Some(some)) = (u.tree.span_tokens().0, leaves.first().or(empty.first())) else {
            return Ok(());
        };
        let (path, at) = (self.text(first), self.span(first));
        let in_the_body = u.in_the_body;
        if in_the_body && u.applied.as_ref().is_some_and(|it| it.rest.is_some()) {
            return self.finds(at, Finding::TwoDotsBelowTheHeader);
        }
        let plain = in_the_body && u.applied.is_none();
        if let Some(it) = (leaves.iter()).find(|it| plain && it.glob(self.src, self.toks)) {
            return self.finds(self.span(it.path), Finding::GlobAmongDeclarations);
        }
        if in_the_body && (marks.0 || marks.1) {
            let named = self.frames[self.lines_of].block.is_some();
            if !(marks.0 && (named || self.lines_of == FILE && u.applied.is_none())) {
                return self.finds(self.span(u.kw), Finding::MarkOnAUseAmongDeclarations);
            }
            if u.applied.as_ref().is_some_and(|it| it.levels.is_none()) {
                return self.finds(self.span(u.kw), Finding::PubLineInABlockGivesArguments);
            }
            if leaves.iter().any(|it| it.groups.is_empty()) {
                return self.finds(at, Finding::ModulePassedOnAmongDeclarations);
            }
        }
        let (rooted, first) = (
            some.rooted(self.src, self.toks),
            antt_text::show::first_name(path),
        );
        // (`use T.{T}` further down leaves the module in sight, if `T` is a type)
        let held = (plain || self.in_a_named_block()) && !rooted;
        let taken = self.covered_before_a_dot(path).filter(|_| held);
        let itself =
            |it: &(_, Takes)| matches!(it.1, Takes::Line(_, true) | Takes::Applied(_, true));
        let below = self.frames.uncover(first, itself);
        let read = (|| {
            if taken.is_some() && self.covered_before_a_dot(path).is_some() {
                (self.refuse_hidden_as((first, path, at), false, taken))
                    .map_err(|e| self.or_past_what_hides(e, (first, rooted)))?;
            }
            let brought = (self.frames.qualifier(first)).is_some_and(|it| self.holds_the_block(it));
            let a_block = !rooted && (brought || self.block_named(first).is_some());
            if plain && self.lines_of == FILE && !a_block {
                if !rooted && self.a_block_that_has(first, false).is_some() {
                    return self.err(at, self.is_not_in_scope(first));
                }
                return self.err(
                    at,
                    "no block of this name is in scope here, so move this line to the header",
                );
            }
            if (leaves.iter()).any(|it| !plain && (it.syntax || it.glob(self.src, self.toks))) {
                return self.finds(at, Finding::LevelsReachNoModule);
            }
            // (all paths are read before a leaf hides their first name)
            Ok(match plain {
                true => {
                    Vec::from_iter(leaves.iter().map(|it| self.path_of_a_late_leaf(it, rooted)))
                }
                false => {
                    // (the path before an empty list goes by the glob's name)
                    if !leaves.is_empty() {
                        self.glob_covers_library(path, rooted, at)?;
                    }
                    vec![Ok((self.module_at_the_end_of(path, rooted, at)?, None, at))]
                }
            })
        })();
        (below.into_iter()).for_each(|(at, it)| self.frames.cover(at, it));
        let mut read = read?;
        if let (Some(_), Some(Ok((table, ..)))) = (taken, read.first()) {
            let rows = |it: &cst::UseLeaf| self.asked.named(table, self.last_name(it.path));
            if !matches!(self.asked.named(table, first)[..], [of] if self.asked.is_namespace(table, of)
                && !leaves.iter().flat_map(rows).any(|it| self.covers(of.global, it)))
            {
                self.refuse_hidden_as((first, path, at), false, taken)?;
            }
        }
        if plain {
            for (leaf, from) in leaves.iter().zip(read) {
                match from.and_then(|it| self.plain_late_leaf((u, leaf), it, rooted, admit)) {
                    Err(e) if !leaf.public => {
                        self.refuse_leaves(admit, std::slice::from_ref(leaf), e);
                    }
                    read => read?,
                }
            }
            return Ok(());
        }
        let mut table = read.remove(0)?.0;
        if some.groups.is_empty() && self.came_by_a_private_row.get() {
            if some.public {
                let module = self.module_had(&table);
                return self.finds(at, Finding::PrivateModuleIsNotPassedOn { module });
            }
            let name = Unmarked::of(self.last_name(some.local())).kept();
            self.from_private_rows.push(name);
        }
        if let Some(applied) = &u.applied {
            let passes = match &applied.levels {
                Some(levels) => {
                    let levels = levels.iter().map(|l| self.level_to_pass(l).map(Some));
                    Passes::new(levels.collect::<SResult<_>>()?)
                }
                None => {
                    let (group, made) = self.arguments(applied, (&table, some), admit)?;
                    back.extend(group);
                    Passes::by([Step::Terms(made.0)])
                }
            };
            if marks.0 && in_the_body && !passes.begins_below(0) {
                return self.finds(at, Finding::PubLineInABlockGivesArguments);
            }
            table = match applied.levels.is_none() && takes_the_rest(&table) {
                true => self.taken_at(table, passes),
                false => self.applied_to(table, passes, at)?,
            };
        }
        (self.frames.lines_mut(self.lines_of).read).push((u, Arc::clone(&table)));
        let item = |it| {
            let whole = cst::UseLeaf::whole(it, self.src, self.toks);
            (it, whole.get(path.len() + 1..).map(String::from))
        };
        let leaves = Vec::from_iter(leaves.iter().map(item));
        self.late_leaves_from((table, at), (&leaves, [in_the_body, false, rooted]), admit)
    }

    /// The table from which a leaf of a line among declarations takes, if the line applies nothing; with what is taken, and the place of the path to it, which is read as a term's is.
    fn path_of_a_late_leaf(
        &self,
        leaf: &cst::UseLeaf,
        rooted: bool,
    ) -> SResult<(Arc<ModuleExports>, Option<String>, Span)> {
        let whole = leaf.whole(self.src, self.toks);
        let path = match whole.rsplit_once('.') {
            Some((before, _)) if !leaf.groups.is_empty() => before,
            _ => &whole,
        };
        let at = leaf.place_of(self.src, self.toks, path.split('.').count());
        self.glob_covers_library(path, rooted, at)?;
        let mut from = (self.module_at_the_end_of(path, rooted, at), path);
        let an_item = whole.len() > path.len();
        // (the last name may be a type's, whose members come first; or its module is still to be fetched)
        if let (true, Some((before, last))) = (an_item, path.rsplit_once('.'))
            && (from.0.is_err() || self.named.came_by_a_row.get())
            && let was = (self.asked.after_a_refusal).replace(from.0.is_err())
            && let above = self.module_at_the_end_of(before, rooted, at)
            && let (Ok(above), ()) = (above, self.asked.after_a_refusal.set(was))
            && match from.0 {
                Ok(_) => self.is_a_member_behind_a_row(&above, last, &whole[path.len() + 1..]),
                Err(_) => self.asked.has_a_row(&above, last),
            }
        {
            from = (Ok(above), before);
        }
        // (or the first, if a line has brought it)
        if let (Err(_), true, false) = (&from.0, an_item, rooted)
            && let (Some(of), None) = (self.type_named(path), self.lookup_local(path))
            && let member = &whole[path.len() + 1..]
            && (self.block_named(path).is_none() || self.has_member(of, member))
            && let Some(it) = self.frames.means(path)
        {
            // (a member alone, from a table that shows it under its own name)
            let con = self.globals.looks().con_of(of, member);
            let shows = |(table, spelling): &(Arc<ModuleExports>, String)| {
                let rows = self.asked.named(table, con.map_or(spelling, |_| member));
                Some(
                    rows.iter()
                        .find(|it| it.global == con.unwrap_or(of))?
                        .public,
                )
            };
            let all = self.frames[it.at].lines.types.get(path);
            let all = all.filter(|_| !it.own && self.has_member(of, member));
            let from = (all.into_iter().flatten()).filter_map(|it| Some((shows(it)?, it)));
            let Some((_, (table, spelling))) = from.max_by_key(|it| it.0) else {
                let (name, member) = (crate::names::shown(path), crate::names::shown(member));
                return self.err(at, format!("`{name}` is a type here, and no line has brought it from a module that shows a member `{member}` of it: write the member behind the type's name, or begin at its module"));
            };
            self.lookup_frames(path);
            return Ok((Arc::clone(table), Some(format!("{spelling}.{member}")), at));
        }
        let table = from.0?;
        if an_item && !rooted && !path.contains('.') {
            self.is_not_covered(path, &whole[path.len() + 1..], &table, self.span(leaf.path))?;
        }
        Ok((table, whole.get(from.1.len() + 1..).map(String::from), at))
    }

    fn plain_late_leaf(
        &mut self,
        (u, leaf): (&'a cst::UseDecl, &cst::UseLeaf),
        (table, item, at): (Arc<ModuleExports>, Option<String>, Span),
        rooted: bool,
        admit: &mut dyn Admit,
    ) -> SResult<()> {
        // (not one that begins at a type: its path does not name the module)
        let names = |it: &str| it.split('.').count();
        if item.as_deref().map_or(0, names) < names(&leaf.whole(self.src, self.toks)) {
            (self.frames.lines_mut(self.lines_of).read).push((u, Arc::clone(&table)));
        }
        let (from, leaves) = ((table, at), [(leaf, item)]);
        self.late_leaves_from(from, (&leaves, [true, true, rooted]), admit)
    }

    /// `leaves`, each with the item that it takes from `table`, to which the path at `at` leads.
    fn late_leaves_from(
        &mut self,
        (table, at): (Arc<ModuleExports>, Span),
        (leaves, [in_the_body, plain, rooted]): (&[(&cst::UseLeaf, Option<String>)], [bool; 3]),
        admit: &mut dyn Admit,
    ) -> SResult<()> {
        let module = table.module.clone();
        for &(leaf, ref item) in leaves {
            let local = self.last_name(leaf.local());
            let named = ImportWord::given(local, self.span(leaf.local()));
            let item = item.as_ref().map(|rest| ImportItem {
                syntax: false,
                name: ImportWord::given(rest, self.span(leaf.path)),
                rename: leaf.alias.map(|_| named),
            });
            let line = ImportWords {
                module: ModuleWord::of(ImportWord::given(&module, at)),
                settled: 0,
                qualifier: item.is_none().then(|| ModuleWord::of(named)),
                using: Vec::from_iter(item),
                public: leaf.public,
                unfoldable: leaf.unfoldable,
                form: Some(match leaf.groups.is_empty() {
                    true => LeafForm::Module,
                    false => LeafForm::Item,
                }),
                written: Some(if rooted { "package." } else { "" }),
                applied: Vec::new(),
            };
            if item.is_none() && self.is_open(&table) {
                return self.err(
                    at,
                    "this block is open here: write its names bare, or behind its own name",
                );
            }
            // (a block under its own name is there already)
            let top = self.frames.last().expect("a frame");
            if (self.frames.qualifier(local)).is_some_and(|it| Arc::ptr_eq(it, &table))
                && item.is_none()
                && self.holds_the_block(&table)
                && (top.block.is_none() || top.blocks.contains_key(local))
            {
                continue;
            }
            // (the loader goes by the header's text, which does not show this name)
            if in_the_body && line.qualifier.is_some() {
                let through = (Unmarked::of(local).kept(), module.clone());
                (self.frames.lines_mut(self.lines_of).through_rows).push(through);
            }
            self.leaves.push(HeaderLeaf::default());
            let (mut fixity, first) = (None, !self.lines_in_hand().bring(local));
            let hidden = if in_the_body {
                let own = self.last_name(leaf.path);
                let mut rows = self.asked.named(&table, own);
                // (behind a type only its constructors are rows of the table)
                let behind = item.map(|it| it.name.text.len() > own.len());
                let of = item.map_or("", |it| antt_text::show::first_name(it.name.text));
                let of = self.asked.named(&table, of).first().map(|it| it.global);
                let con = |it: &&Import| {
                    of.and_then(|sort| self.globals.looks().con_of(sort, own)) == Some(it.global)
                };
                rows.retain(|it| behind == Some(false) || behind.is_some() && (!plain || con(it)));
                fixity = rows.first().and_then(|it| it.fixity);
                self.may_bring(named, (&table, &rows), [plain, leaf.public])
            } else {
                Ok(())
            };
            match hidden.and_then(|()| self.import_late(&line, &table, in_the_body)) {
                Err(e) if !leaf.public && (in_the_body || !leaf.groups.is_empty()) => {
                    self.refuse_leaves(admit, std::slice::from_ref(leaf), e);
                }
                read => read?,
            }
            let brought = self.lines_in_hand().imports.denotes(local);
            if let (true, Some(Visible::Cons(_))) = (in_the_body, brought) {
                self.frames.constructors_came(self.lines_of, local);
                if first {
                    let how = (fixity, [false, !plain]);
                    (self.frames).share((self.lines_of, local), how, &mut self.ops);
                }
            }
            let a_type = self.type_named(local);
            let through = item.map_or(local.into(), |it| format!("{local}.{}", it.name.text));
            if (leaf.whole(self.src, self.toks) == through && !rooted && self.in_a_named_block())
                && (plain && item.is_some() || a_type.is_some())
            {
                (self.frames.lines_mut(self.lines_of).itself).insert(local.to_string());
                let covered = a_type.and_then(|it| self.covered_in(&table, local, &(it, named.at)));
                self.covered_on_the_way.borrow_mut().extend(covered);
            }
        }
        Ok(())
    }

    /// The definition that lists the arguments of `applied`, given to the module of `table`. It is named after `leaf`.
    fn arguments(
        &mut self,
        applied: &cst::Applied,
        (table, leaf): (&ModuleExports, &cst::UseLeaf),
        admit: &mut dyn Admit,
    ) -> SResult<(Option<Scoped>, GlobalId)> {
        let at = self.cst.expr_span(self.toks, applied.whole);
        let head = applied.head(self.cst);
        if !takes_the_rest(table) {
            self.shared_with_a_block(table, true, self.span(head))?;
        }
        if table.block_in == 0 && !table.taken_at.is_empty() && !table.wants_its_terms() {
            let module = self.module_had(table);
            return self.finds(self.span(head), Finding::ModuleIsAppliedAlready { module });
        }
        let [parameters] = self.asked.named(table, PARAMETERS)[..] else {
            let module = self.module_had(table);
            return match table.block_in {
                0 => self.finds(at, Finding::ModuleTakesNoTerms { module }),
                _ if self.asked.all_of(table).names().iter().next().is_none() => {
                    self.finds(at, Finding::BlockShowsNothingToApply { module })
                }
                _ => self.finds(at, Finding::BlockTakesNoTerms { module }),
            };
        };
        let before = match takes_the_rest(table) {
            true => table.passes(parameters),
            false => Passes::default(),
        };
        self.head_of_a_line = Some((head, parameters.global, before.clone()));
        let g = self.new_group(None, true);
        let (g, term) = self.guest_term(applied.whole, g);
        self.head_of_a_line = None;
        let term = term?;
        let (ast, mut t) = (g.raw_ast_ref(), g.raw_ref(&term));
        while let Tm::App(f, _) = ast.get(t) {
            t = *f;
        }
        if *ast.get(t) != Tm::Head(Head::Global(parameters.global, before)) {
            return self.finds(at, Finding::ArgumentsOfAModuleAreNoList);
        }
        let name = self.name_for_a_value(self.last_name(leaf.local()), at);
        let (back, made) = self.admit_made(admit, g.arguments(term, name), leaf.public)?;
        let global = made.global;
        self.made_rows.extend(leaf.public.then_some(made));
        Ok((back, global))
    }

    /// Refuses a line among declarations that may not bring `rows`, or a module, under `name`. A named block's own line hides what is further out. Another hides no block and nothing that the text binds,
    /// and if it is `plain`, applies nothing, it brings new names alone. Constructors share a name, and an item may stand beside a block.
    fn may_bring(
        &mut self,
        name: ImportWord<'_>,
        (table, rows): (&ModuleExports, &[&Import]),
        [plain, public]: [bool; 2],
    ) -> SResult<()> {
        let (text, top, scope) = (name.text, self.frames.top(), self.frames.scope());
        let named = self.frames[top].block.is_some();
        let line = self.frames[top].fixities.get(text).copied();
        let constructors =
            !rows.is_empty() && rows.iter().all(|it| self.is_a_constructor(it.global));
        if public {
            self.is_no_member_beside(text, name.at, rows)?;
        }
        match (line, rows) {
            (Some(_), _) if public => {
                let (at, name) = (name.at, Self::name_spelling(text));
                return self.finds(at, Finding::FixityOfWhatTheBlockDoesNotDeclare { name });
            }
            (Some(own), [row, ..]) if plain && constructors => {
                (row.fixity).map_or(Ok(()), |it| self.restates(it, own))?
            }
            _ => {}
        }
        let beside = self.frames[scope].blocks.get(text).copied();
        if beside.is_some_and(|k| !matches!(rows, [it] if self.may_come_beside(k, it.global))) {
            let (at, name) = (name.at, Self::name_spelling(text));
            return self.finds(at, Finding::NameOfAUseIsABlocks { name });
        }
        let fixity = |it: &Import| line.map(|it| it.0).or(it.fixity);
        #[expect(
            clippy::disallowed_methods,
            reason = "the ids are of the file's own rows, or of rows that a line asked a table for"
        )]
        let said = self.globals.looks().as_its_table_says();
        // (a table between may declare the name further down)
        let between = |it: &(_, Takes, usize)| it.1 == Takes::Declaration && it.2 < scope;
        let below = self.frames.below(text).filter(between);
        let meant = (self.frames.means(text)).filter(|it| below.is_none_or(|by| by.2 <= it.at));
        // (an item and a module that the lines of one block bring share a name that nothing around has)
        let has = |(at, f): (usize, &Frame<'_>)| {
            f.names.contains_key(text) || at < self.lines_of && f.lines.bring(text)
        };
        let alone = !self.frames.outward().any(has);
        let taken = match &meant {
            Some(it) if let (Visible::Cons(all), true) = (&*it.it, constructors) => {
                let theirs = self.frames.fixity_of(it, text);
                let kind = |g| said.data_type_of(g);
                let alike = |row: &&Import| {
                    (all.iter()).any(|it| *it != row.global && kind(*it) == kind(row.global))
                };
                let shared = self.header().imports.is_asked_for(text, it.at > HEADER);
                let again = it.at == self.lines_of;
                let new = again || plain && !named;
                let outer = |row: &Import| !(named || again || all.contains(&row.global));
                let parts = |row: &&Import| {
                    let shares = all.iter().any(|it| kind(*it) != kind(row.global));
                    layers::takes_a_fixity(text)
                        && (plain && (it.bound || outer(row)) && row.fixity != theirs
                            || fixity(row) != theirs && (new || shares && row.fixity == theirs))
                };
                it.bound && (!plain || public && it.own && it.at >= scope)
                    || shared && rows.iter().any(|it| new && alike(it) || parts(it))
            }
            Some(it) if it.bound => !named || it.at >= scope,
            Some(it) if rows.is_empty() && alone && matches!(*it.it, Visible::Global(_)) => false,
            Some(it) if plain && !named => {
                let imports = &self.frames[it.at].lines.imports;
                let same = |m: &layers::Member| {
                    rows.iter().any(|row| {
                        (row.global, fixity(row)) == (m.global, m.fixity)
                            && self.levels_passed(table, row) == imports.passes(text, m.global)
                    })
                };
                !imports.held_against(text).all(same)
            }
            _ => false,
        };
        let further_out = || match self.frames.module(text) {
            _ if beside.is_some() => false,
            Some((_, Module::Block(_))) => true,
            Some(_) if alone && !(rows.is_empty() || constructors) => false,
            it => plain && it.is_some(),
        };
        let below = |it: (_, Takes, usize)| {
            it.1.declares() || it.2 < self.lines_of && self.in_a_named_block()
        };
        let spoken_for = || {
            let all = self.frames.outward();
            let mut all = all.flat_map(|(at, f)| Some((at, f.below.get(text)?)));
            self.own_child_named(text).is_some()
                || !constructors && all.any(|(at, it)| it.iter().any(|it| below((it.0, it.1, at))))
        };
        let again = |it: &Import| !constructors || rows.iter().any(|row| row.global == it.global);
        let a_row = || (self.header().used.iter()).any(|it| it.spelling == text && again(it));
        if taken
            || self.lookup_local(text).is_some()
            || !named && (further_out() || plain && spoken_for() || public && a_row())
        {
            let taken = Self::name_spelling(text);
            return self.finds(name.at, Finding::NameOfAUseIsBoundHere { name: taken });
        }
        (self.frames.lines_mut(self.lines_of).hide).extend((!plain).then(|| text.to_string()));
        Ok(())
    }

    fn import_late(
        &mut self,
        line: &ImportWords<'_>,
        table: &Arc<ModuleExports>,
        in_the_body: bool,
    ) -> SResult<()> {
        self.import_from(line, Arc::clone(table))?;
        let item = line.using.first().filter(|_| in_the_body && line.public);
        let Some(local) = item.and_then(|it| it.local().text.rsplit('.').next()) else {
            return Ok(());
        };
        let mut rows = (self.lines_in_hand().used.iter()).filter(|it| it.spelling == local);
        rows.try_for_each(|row| self.may_be_passed_on(row, table, line.module.at))
    }

    /// What the named block `name`, which has ended, passes on may be printed behind its name in the block `scope`.
    pub(super) fn tell_of_the_block(&mut self, name: &str, scope: usize) {
        let some = |told: &UsedHere| matches!(&told.means, OpenedFrom::UsedBehind(it) if !it.paths.is_empty());
        let told = self.told_behind(name).filter(some);
        let all = &mut self.frames.lines_mut(scope).told;
        all.retain(|it| it.name != name || matches!(it.means, OpenedFrom::Used(..)));
        all.extend(told);
    }

    /// What can be written behind `name`, if a module has it.
    fn told_behind(&self, name: &str) -> Option<UsedHere> {
        let table = self.frames.qualifier(name)?;
        let behind = self.behind_a_qualifier(name, table, None);
        let paths = behind.into_iter().map(|it| (it.item, it.path, it.passes));
        Some(self.used_behind(name, paths.collect(), true))
    }

    /// What the lines of each block have to tell, with that block.
    fn told(&self) -> impl Iterator<Item = (usize, &UsedHere)> {
        let all = Vec::from_iter(self.frames.outward()).into_iter().rev();
        all.flat_map(|(at, f)| f.lines.told.iter().map(move |it| (at, it)))
    }

    /// Whether a line that was read among declarations has brought what `name` means.
    pub(super) fn came_late(frames: &Frames<'_>, at: usize, name: &str) -> bool {
        (frames[at].lines.told.iter()).any(|it| it.late && it.name == name)
    }

    /// The instances that lines which are read here have brought or hidden so far, for [`Ast::instances_told`]. `at`: the place that it says.
    pub(super) fn instances_told(&self, at: u32) -> Vec<InstanceTold> {
        #[expect(
            clippy::disallowed_methods,
            reason = "the ids are of rows that a line asked a table for"
        )]
        let said = self.globals.looks().as_its_table_says();
        let hide = (self.frames.outward()).filter(|it| self.frames.scope_of(it.0) == FILE);
        let is_hidden = |from: usize, name: &str| {
            let mut nearer = hide.clone().take_while(|it| it.0 > from);
            nearer.any(|it| it.1.lines.hide.iter().any(|it| it == name))
        };
        let brought = |(from, it): (_, &UsedHere)| match &it.means {
            OpenedFrom::Used(g, passes) if it.late && !it.plain && said.is_an_instance(*g) => {
                (!is_hidden(from, &it.name)).then(|| (at, *g, passes.clone(), false))
            }
            _ => None,
        };
        // (not one that another name still means)
        let rows = &self.header().used;
        let names = hide.clone().flat_map(|it| &it.1.lines.hide);
        let hidden = names.flat_map(|name| rows.iter().filter(move |it| it.spelling == *name));
        let meant = |it: &&Import| {
            (rows.iter().filter(|row| row.global == it.global))
                .any(|row| row.passes == it.passes && !is_hidden(HEADER, &row.spelling))
        };
        (hidden.filter(|it| said.is_an_instance(it.global) && !meant(it)))
            .map(|it| (at, it.global, it.passes.clone(), true))
            .chain(self.told().filter_map(brought))
            .collect()
    }

    pub(super) fn a_block_or_a_line_is_read(&mut self) {
        (self.known.iter_mut()).for_each(|words| *words = Default::default());
        self.in_force = Default::default();
    }

    /// Takes the names that pass terms out of `names`, which the header brings: they are told with each group.
    pub(super) fn those_that_pass_terms_apart(
        &mut self,
        names: &mut Vec<(String, GlobalId)>,
        passes: &mut Vec<(String, Passes)>,
    ) {
        let apart = passes.extract_if(.., |it| it.1.rows().next().is_some());
        let apart: TextMap<String, Passes> = apart.collect();
        let mut behind: TextMap<String, Vec<_>> = TextMap::default();
        for (name, item) in names.extract_if(.., |it| apart.contains_key(&it.0)) {
            let passes = apart[&name].clone();
            match name.split_once('.') {
                Some((first, _)) => {
                    (behind.entry(first.to_string()).or_default()).push((item, name, passes))
                }
                None => {
                    let lines = self.frames.lines_mut(HEADER);
                    lines.told.push(UsedHere {
                        fixity: lines.imports.fixity(&name),
                        means: OpenedFrom::Used(item, passes),
                        late: false,
                        plain: false,
                        name,
                    })
                }
            }
        }
        for (name, paths) in behind.into_sorted() {
            let told = self.used_behind(&name, paths, false);
            self.frames.lines_mut(HEADER).told.push(told);
        }
    }

    /// The module's name `name`, with those of `paths` by which an item may be printed.
    fn used_behind(
        &self,
        name: &str,
        mut paths: Vec<(GlobalId, String, Passes)>,
        late: bool,
    ) -> UsedHere {
        #[expect(
            clippy::disallowed_methods,
            reason = "the ids are of rows that a line asked a table for"
        )]
        let said = self.globals.looks().as_its_table_says();
        // (by its own name alone, as behind the header's qualifiers: `Admit::brought`)
        // (behind a block of this file: every path, except one that ends the name of this file's item and passes nothing)
        let table = self.frames.qualifier(name).expect("a qualifier");
        let by_its_name = |it: &(GlobalId, String, Passes)| match self.holds_the_block(table) {
            true => {
                said.file_of(it.0) != self.file
                    || !said.name(it.0).ends_with(&it.1)
                    || !it.2.is_empty()
            }
            false => it.1.rsplit('.').next() == Some(antt_text::names::bare(said.name(it.0))),
        };
        paths.retain(|it| by_its_name(it) && it.2.all_given());
        paths.sort_by_key(|it| it.0);
        let lines = paths.iter().flat_map(|it| it.2.rows().map(GlobalId));
        let lines = std::collections::BTreeSet::from_iter(lines);
        let behind = UsedBehind {
            lines: lines.into_iter().collect(),
            paths,
            of_the_header: !late || self.block_named(name).is_some(),
            in_a_key: Default::default(),
        };
        UsedHere {
            name: name.to_string(),
            means: OpenedFrom::UsedBehind(Arc::new(behind)),
            fixity: None,
            late,
            plain: false,
        }
    }

    /// Whether the name that a line of the block `at` has brought still means that; with `waits`, also if constructors share it, or if it is a module's and an item is to come under it.
    fn holds(&self, (at, it): &(usize, &UsedHere), waits: bool) -> bool {
        let means = self.frames.means(&it.name);
        let nearest = match it.means {
            OpenedFrom::Used(..) => means.as_ref().filter(|it| !it.own).map(|it| it.at),
            _ if means.as_ref().is_some_and(|it| it.own || it.at > *at) => None,
            _ => self.frames.module(&it.name).map(|it| it.0),
        };
        nearest == Some(*at)
            && self.lookup_local(&it.name).is_none()
            && (self.frames.below(&it.name)).is_none_or(|it| it.2 < *at || waits && it.2 == *at)
            && (waits
                || !matches!(means.as_ref().map(|it| &*it.it), Some(Visible::Cons(all)) if all.len() > 1))
    }

    /// What lines have brought and can be written here, for [`Scoped::opened`].
    // TODO: each group pays for every name that such lines list in braces
    pub(super) fn used_in_force(&self) -> Vec<OpenedHere> {
        let closed =
            |name: &str| !atoms::begins_with_a_hole(name) && !atoms::ends_with_a_hole(name);
        // (a line may repeat one that stands further out)
        let mut outermost = TextMap::default();
        for it in self.told().filter(|it| !it.1.plain) {
            outermost.entry(&*it.1.name).or_insert(it);
        }
        let under = |at, it: &UsedHere| {
            let (at, it) = match outermost[&*it.name] {
                first if first.1.means == it.means => first,
                _ => (at, it),
            };
            self.blocks_around(at, it.late)
        };
        // (such a name is taken, and nothing is written behind it)
        let told = |(at, it): (_, &UsedHere)| OpenedHere {
            name: it.name.clone(),
            head: match self.holds(&(at, it), false) {
                true => it.means.clone(),
                false => OpenedFrom::UsedBehind(Default::default()),
            },
            labels: Vec::new(),
            field: None,
            operator: fixity::is_operator_name(&it.name)
                && matches!(it.means, OpenedFrom::Used(..))
                && (it.fixity.is_some() || closed(&it.name))
                && self.opened_alone.binary_search(&it.name).is_ok(),
            fixity: it.fixity,
            through: None,
            bound_in_the_group: false,
            lent: false,
            under: under(at, it),
        };
        let all = (self.told()).filter(|it| !it.1.plain && self.holds(it, true));
        let all = || all.map(told).chain(self.plain_names_in_force()).collect();
        self.in_force.used.get_or_init(all).clone()
    }

    pub(super) fn covered_here(&self) -> &[String] {
        (self.in_force.covered).get_or_init(|| self.covered_for_good())
    }

    /// [`OpenedHere::under`] of a line of the block `at`. One that is read `late` stands below the file's `mod … where` line.
    pub(super) fn blocks_around(&self, at: usize, late: bool) -> u32 {
        let of_the_line = |it: &Frame<'_>| late && it.module == Some(ModuleId::OF_THE_LINE);
        let around =
            |(k, it): &(usize, &Frame<'_>)| *k <= at && it.module.is_some() || of_the_line(it);
        self.frames.iter().enumerate().filter(around).count() as u32
    }

    /// The plain names that can be written here, as entries with no name: one for those under as many blocks.
    fn plain_names_in_force(&self) -> Vec<OpenedHere> {
        let in_force = |it: (_, &UsedHere)| match it.1.means {
            OpenedFrom::Used(item, _) if it.1.plain && self.holds(&it, false) => {
                let path = (item, it.1.name.clone(), Passes::default());
                Some((self.blocks_around(it.0, true), path))
            }
            _ => None,
        };
        let mut all = Vec::from_iter(self.told().filter_map(in_force));
        all.sort_by_key(|it| (it.0, it.1.0));
        let entry = |some: &[(u32, _)]| OpenedHere {
            name: String::new(),
            head: OpenedFrom::UsedBehind(Arc::new(UsedBehind {
                paths: some.iter().map(|it| Clone::clone(&it.1)).collect(),
                ..Default::default()
            })),
            under: some[0].0,
            labels: Vec::new(),
            field: None,
            operator: false,
            fixity: None,
            through: None,
            bound_in_the_group: false,
            lent: false,
        };
        all.chunk_by(|a, b| a.0 == b.0).map(entry).collect()
    }
}
