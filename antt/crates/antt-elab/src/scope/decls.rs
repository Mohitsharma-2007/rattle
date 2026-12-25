// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Fixities, `module _` blocks, functions, rulesets, data types, records and `mutual` blocks.

use super::*;
use crate::token;

impl<'a, 't> Scoper<'a, 't> {
    /// A `module _` block's header group closed by the builder's public closer. Never inlined: its
    /// locals must not be in the frame that every level of nested blocks pays.
    #[inline(never)]
    fn header_closed(
        &self,
        header: crate::build::Group<'t>,
        params: Vec<Bind<'t>>,
        written: &[cst::Binder],
    ) -> crate::build::Module<'t> {
        // (where a misuse of the builder in the header would be said: at its first parameter)
        let at = match written.first() {
            Some(cst::Binder::Typed(tb) | cst::Binder::Implicit(tb)) => {
                (tb.names.first()).map_or(Span::default(), |&t| self.span(t))
            }
            Some(cst::Binder::Cof { open, .. }) => self.span(*open),
            None => Span::default(),
        };
        header
            .module_header(params, at)
            .unwrap_or_else(|m| crate::build::scope_checker_misused_the_builder(&m))
    }

    pub(super) fn collect_fixities(&mut self, d: DeclId) -> SResult<()> {
        self.collect_fixities_in(d, None)
    }

    fn collect_fixities_in(&mut self, d: DeclId, mutual_pend: Option<usize>) -> SResult<()> {
        let cst = self.cst;
        match cst.decl(self.unwrap_private(d).1) {
            cst::Decl::Fixity(f) => self.add_fixity_in(f, mutual_pend),
            cst::Decl::Data(dd) => {
                for c in &dd.cons.items {
                    if let cst::ConDecl::Fixity(f) = c {
                        self.add_fixity_in(f, mutual_pend)?;
                    }
                }
                Ok(())
            }
            // a record's field fixities are declared in its body and recorded with the fields
            // (`record_decl`; an `open` hands them on); a mutual block collects its own when its
            // members are walked as a block
            _ => Ok(()),
        }
    }

    pub(super) fn add_fixity(&mut self, f: &cst::Fixity) -> SResult<()> {
        self.add_fixity_in(f, None)
    }

    fn add_fixity_in(&mut self, f: &cst::Fixity, mutual_pend: Option<usize>) -> SResult<()> {
        let level = match self.toks.kind(f.level) {
            TokKind::Numeral(n) => n,
            _ => unreachable!("the parser admits only a numeral as a fixity level"),
        };
        for &n in &f.names {
            let name = self.text(n).to_string();
            self.check_usable(n)?;
            if !fixity::is_operator_name(&name) {
                return self.finds_cold(self.span(n), |s| {
                    crate::matter::scope::Finding::FixityOfNoOperator {
                        name: s.named_at(n),
                    }
                });
            }
            // a parameter of an ENCLOSING `module _` block takes its fixity in the block that
            // binds it, among that block's declarations — a block nested inside (an inner
            // `module _`, a `where` block, a record body) may use the operator but not declare
            // its fixity: one place per name (s2 refinement (6)); said where it is written
            let locals_base = self.frames.last().expect("a frame").locals_base;
            let is_param = |ls: &[Local<'t>]| {
                ls.iter()
                    .any(|l| l.op_fixity && l.name.as_deref() == Some(name.as_str()))
            };
            // (an operator parameter below this frame's base belongs to an enclosing block — or, under
            // a `where` or record frame, to the block that frame stands in, which counts as enclosing
            // here — and is never one this block re-bound: `check_not_module_param`, `where_block`)
            if is_param(&self.locals[..locals_base]) {
                return self.finds_cold(self.span(n), |s| {
                    crate::matter::scope::Finding::FixityOfAParameterOfAnEnclosingBlock {
                        parameter: s.named_at(n),
                    }
                });
            }
            // a fixity line inside a `mutual` block cannot re-declare fixity for an operator
            // already brought by a late `use` line unless the block itself re-declares it:
            // the late `use` has already run and `check_fixities_bound` allows `brought_late`
            // names, so without this the line would be dropped in silence (R89)
            if let Some(pend) = mutual_pend
                && self.brought_late(&name)
                && !self.pending[pend..].iter().any(|p| p.name == name)
            {
                return self.finds_cold(self.span(n), |s| {
                    crate::matter::scope::Finding::FixityOfWhatIsNotDeclaredHere {
                        name: s.named_at(n),
                    }
                });
            }
            let fixity = Fixity {
                assoc: f.assoc,
                level,
            };
            if let Some((_, first)) = (self.frames.last().expect("a frame").fixities).get(&name) {
                // (it may be the one that the header brought, which a line may repeat)
                if let Some(brought) = self.shared_fixity(&name)
                    && self.frames.join_the_file()
                {
                    self.restates(brought, (fixity, n))?;
                    continue;
                }
                return self.finds_cold(self.span(n), |s| {
                    crate::matter::scope::Finding::FixityTwiceInABlock {
                        name: s.named_at(n),
                        first_at: s.span(*first),
                    }
                });
            }
            self.frames.declare_fixity(name, fixity, n, &mut self.ops);
        }
        Ok(())
    }

    /// At the end of a block, every fixity declared in it names something declared in it or a
    /// parameter of the `module _` whose body it is (spec §3.1; s2 refinement (6)). A fixity
    /// naming an ENCLOSING module's parameter was refused when written (`add_fixity`); record
    /// bodies check their field fixities themselves (`record_decl`).
    pub(super) fn check_fixities_bound(&self) -> SResult<()> {
        let frame = self.frames.last().expect("a frame");
        let mut fixities: Vec<(&String, &(Fixity, TokIx))> = frame.fixities.sorted().collect();
        fixities.sort_by_key(|(_, (_, t))| *t);
        for (name, (_, tok)) in fixities {
            let declared = frame.names.contains_key(name)
                || self.pending.named(name).next().is_some()
                || self.brought_late(name)
                || self.is_no_line(*tok);
            let param = self.locals[frame.locals_base..]
                .iter()
                .any(|l| l.op_fixity && l.name.as_deref() == Some(name));
            if !declared && !param {
                return self.finds_cold(self.span(*tok), |s| {
                    crate::matter::scope::Finding::FixityOfWhatIsNotDeclaredHere {
                        name: s.named_at(*tok),
                    }
                });
            }
        }
        Ok(())
    }

    /// Whether a fixity stands at `tok` for no line: a constructor has it from those with which it shares its name.
    fn is_no_line(&self, tok: TokIx) -> bool {
        let all = self.frames[self.frames.scope()].below.get(self.text(tok));
        all.is_some_and(|it| it.iter().any(|it| it.0 == tok))
    }

    /// Whether a line of the innermost block has brought `name`; for the file, also one of its header that was read late.
    fn brought_late(&self, name: &str) -> bool {
        let top = self.frames.top();
        let any = top == FILE || self.frames[top].module == Some(ModuleId::OF_THE_LINE);
        (self.frames.outward().filter(|it| any || it.0 == top))
            .any(|it| Self::came_late(&self.frames, it.0, name))
    }

    /// The fixities of a group's names, to travel with them.
    fn fixities_for(&self, names: &[TokIx]) -> Vec<(TokIx, Fixity)> {
        let here = self.frames.len() - 1;
        names
            .iter()
            .filter_map(|&t| self.frames.fixity(here, self.text(t)).map(|f| (t, f)))
            .collect()
    }

    /// [`Self::fixities_for`] filed into the current group, for a public closer to read.
    fn file_fixities(&mut self, names: &[TokIx]) {
        for (t, f) in self.fixities_for(names) {
            grp!(self).fixity(crate::names::NameRef::of_name_tok(t), f);
        }
    }

    /// What a public closer of the builder gave; its misuse is reported as antt's internal error.
    fn closed(built: Result<crate::session::entry::Built<'t>, crate::build::Misuse>) -> Scoped {
        match built {
            Ok(b) => b.into_scoped(),
            Err(m) => crate::build::scope_checker_misused_the_builder(&m),
        }
    }

    // ---- modules

    pub(super) fn module(
        &mut self,
        (levels, params, the_files): (Option<&cst::LevelParams>, &'a [cst::Binder], Option<Span>),
        (named, body): (Option<TokIx>, &'a [DeclId]),
        admit: &mut dyn Admit,
    ) -> SResult<Vec<Scoped>> {
        if let Some(Err(e)) = named.map(|it| self.check_the_name_of_a_block(it)) {
            self.uses.unread.set(true);
            self.refused_a_line = true;
            self.errors.push(e);
            named.inspect(|it| self.first_line_is_refused(*it));
            return Ok(Vec::new());
        }
        let place = self.modules.len() as u32;
        self.instances_above.retain(|it| it.0 < place);
        (self.instances_above).extend(self.instances_told(place));
        // the block takes its number here, whether or not its header is then made (the builder
        // gives it as the header's group is begun)
        let header_names = self.level_names(levels, false);
        let (id, mut header_group) = match the_files {
            Some(_) => (
                ModuleId::OF_THE_LINE,
                self.builder.module_line(&header_names),
            ),
            None => {
                self.next_module += 1;
                let id = ModuleId(self.next_module - 1);
                match named {
                    Some(_) => (
                        ModuleId(id.0 + antt_tree::rows::Block::NAMED),
                        self.builder.named_group(&header_names),
                    ),
                    None => (id, self.builder.module_group(&header_names)),
                }
            }
        };
        let (locals_base, levels_base) = (self.locals.len(), self.levels.len());
        // the block's frame opens, and the body's fixity declarations are collected into it, BEFORE
        // the telescope is read: a fixity the block declares for an operator-named parameter holds
        // inside the block — the telescope's later parameters included — and none further out answers
        let frame = Frame {
            locals_base,
            module: Some(id),
            ..named.map_or_else(Frame::default, |it| self.frame_of_a_named_block(it))
        };
        self.frames.push(frame, &mut self.ops);
        let recorded = self.written_so_far();
        let (unfolded_around, mut below) = (self.blocks_unfold.0.len(), body);
        let header = (|| -> SResult<(crate::build::Group<'t>, Vec<Bind<'t>>)> {
            self.check_params_not_module_params(
                params,
                &crate::matter::scope::SharesTheTelescope::ParameterOfAnInnerBlock,
            )?;
            let outer = self.begin_group(header_group);
            let pushed = self.push_levels(levels);
            header_group = self.end_group(outer);
            pushed?;
            // (a bad fixity line is recorded and skipped, as `block` does)
            for d in named.map_or_else(|| body.to_vec(), |it| self.all_the_parts(it)) {
                if let Err(e) = self.collect_fixities(d) {
                    self.errors.push(e);
                }
            }
            // the telescope is scoped here, once, into an arena of its own (the header's group):
            // its parameters enter scope for the body, and each group below is begun with a copy of
            // it grafted ([`Self::new_group`]) — so its names mean what they meant at the header,
            // whatever the body goes on to declare
            let outer = self.begin_group(header_group);
            let tele = self.telescope_as(params, true);
            let header_group = self.end_group(outer);
            let tele = tele?;
            if named.is_none() {
                let at = the_files.map_or(self.frames.top(), |_| FILE);
                self.frames.cover(at, self.opened_by(body));
            }
            if the_files.is_none() && named.is_none() {
                below = self.line_of_a_block(body)?;
            }
            Ok((header_group, tele))
        })();
        // a header that names a definition which a block around it declares twice: every declaration of the block
        // would hold a copy of it, so none of them is checked, and the block around it goes on
        if header.is_ok()
            && !self.in_mutual
            && let Some(first) = self.names_one_declared_twice(recorded)
        {
            self.frames.pop(&mut self.ops);
            self.truncate_locals(locals_base);
            self.levels.truncate(levels_base);
            self.blocks_unfold.0.truncate(unfolded_around);
            let because = self.not_checked_for(
                "the header of a `mod _` block around it",
                first,
                "is declared twice above that header",
            );
            let body = (named, body);
            let _ = self.skip_module_body(admit, &mut vec![params], body, None, &because)?;
            return Ok(Vec::new());
        }
        let (header_group, binds) = match header {
            Ok(h) => h,
            Err(e) => {
                self.frames.pop(&mut self.ops);
                self.truncate_locals(locals_base);
                self.levels.truncate(levels_base);
                // (lines of the header wait for it)
                if self.in_mutual || !self.waiting_lines.is_empty() {
                    return Err(e);
                }
                // the block cannot be scoped: its first declaration carries the error, the others
                // a note naming it, and the enclosing block goes on
                let because = match body.iter().find_map(|&d| self.first_named(d)) {
                    _ if let Some(name) = named => format!(
                        "refused with its block `{}`, whose first line was refused",
                        crate::names::shown(&self.text(name))
                    ),
                    Some(first) => format!(
                        "refused with its `mod _` block, whose header was refused: see `{}`",
                        crate::names::shown(&self.text(first))
                    ),
                    None => "refused with its `mod _` block, whose header was refused".to_string(),
                };
                // (a note, and no error: the header writes an operator that a refused `open` would have brought)
                if e.kind != ScopeErrorKind::NotChecked {
                    self.errors.push(e.clone());
                }
                // (handed back if no declaration took it: then it stays the loose error just
                // recorded, reported on its own; a note goes, and the block that declares nothing has an error
                // of its own for that)
                let body = (named, body);
                let _ = self.skip_module_body(admit, &mut vec![params], body, Some(e), &because)?;
                return Ok(Vec::new());
            }
        };
        let noted_around = self.noted_by_a_telescope.len();
        for noted in self.patterns_read.drain(..).filter(|p| p.always) {
            if !(self.noted_by_a_telescope.iter()).any(|p| p.said == noted.said) {
                self.noted_by_a_telescope.push(noted);
            }
        }
        let module = self.header_closed(header_group, binds, params);
        debug_assert_eq!(
            module.id(),
            id,
            "the builder counts blocks as this pass does"
        );
        let bases = [locals_base, levels_base, unfolded_around, noted_around];
        let bodies = (named, body, below);
        self.body_of_a_block(module, (params, the_files), bodies, bases, admit)
    }

    /// The block whose header is `module`, and whose frame is open. `below`: its body below the `unfolding` line, if that has been read.
    pub(super) fn body_of_a_block(
        &mut self,
        module: crate::build::Module<'t>,
        (params, the_files): (&'a [cst::Binder], Option<Span>),
        (named, body, mut below): (Option<TokIx>, &'a [DeclId], &'a [DeclId]),
        [locals_base, levels_base, unfolded_around, noted_around]: [usize; 4],
        admit: &mut dyn Admit,
    ) -> SResult<Vec<Scoped>> {
        self.modules.push(module);
        self.in_force = Default::default();
        let (mut goes_on, first) = (named, named.is_some_and(|it| !self.is_a_later_part(it)));
        let inner = (|| -> SResult<_> {
            let mut inner = Vec::new();
            if named.is_some() {
                self.named_block_begins();
                let line = self.line_of_a_block(body);
                if let Err(e) = line.map(|it| below = it) {
                    let because = "refused with its block's `unfolding` line";
                    self.errors.push(e.clone());
                    // (the parts below would lack its lines)
                    goes_on = None;
                    let body = (None, body);
                    self.skip_module_body(admit, &mut vec![], body, Some(e), because)?;
                    return Ok(inner);
                }
            }
            if first {
                inner.extend(self.parameters_of_the_block(body, admit)?);
            }
            if let Some(at) = the_files {
                self.in_the_body = true;
                if !params.is_empty() {
                    let (group, row) = self.make_the_parameters(admit, ("module", true), at)?;
                    inner.extend(group);
                    self.made_rows.push(row);
                }
                inner.extend(self.read_the_lines_that_waited(admit)?);
            }
            inner.extend(self.block_decls(below, admit, false)?);
            Ok(inner)
        })();
        // (if no group under it was offered, nobody is told of its own: the group after the block has nothing to do with that)
        self.noted_by_a_telescope.truncate(noted_around);
        let inner = match named {
            Some(_) => {
                self.named_block_ends(true);
                inner
            }
            None => self.section_ends(inner.is_ok()).and(inner),
        };
        let module = self.modules.pop().expect("pushed");
        if let Some(name) = goes_on {
            self.keep_the_header(name, module, [locals_base, levels_base, unfolded_around]);
        }
        self.blocks_unfold.0.truncate(unfolded_around);
        self.blocks_unfold.1 = self.blocks_unfold.1.min(unfolded_around);
        self.truncate_locals(locals_base);
        self.levels.truncate(levels_base);
        inner
    }

    /// The body of a `mod _` block has been read, to its end if `whole`: then the fixities of what it declares join the block around. What its `open` and `use` lines brought leaves with it,
    /// and so do the fixities of that and of its parameters.
    fn section_ends(&mut self, whole: bool) -> SResult<()> {
        use crate::matter::scope::Finding;
        let top = self.frames.last().expect("pushed");
        let dies = |name: &String| {
            let its = |l: &Local<'t>| l.module_param && l.name.as_ref() == Some(name);
            self.locals[top.locals_base..].iter().any(its)
                || !top.operators.contains(name)
                    && (top.names.contains_key(name) || self.brought_late(name))
        };
        let left = (top.fixities.sorted()).filter(|it| whole && !dies(it.0));
        let mut left = Vec::from_iter(left.map(|it| (*it.1, top.operators.contains(it.0))));
        left.sort_by_key(|it| it.0.1);
        self.frames.pop(&mut self.ops);
        self.in_force = Default::default();
        for (line, declared) in left {
            let (text, at) = (self.text(line.1), self.span(line.1));
            let name = || Self::name_spelling(text);
            let mut further = self.frames[self.frames.scope()..].iter();
            let handed_on = further.any(|it| it.fixities.get(text) == Some(&line));
            let around = self.frames[self.frames.top()].fixities.get(text).copied();
            let shared = match self.frames.scope() {
                FILE => self.shared_fixity(text),
                at => (around.map(|it| it.0)).filter(|_| self.frames[at].shared.contains_key(text)),
            };
            let refused = match shared {
                _ if handed_on => Ok(()),
                _ if !declared && self.is_no_line(line.1) => continue,
                _ if !declared => self.finds(
                    at,
                    Finding::FixityOfWhatTheBlockDoesNotDeclare { name: name() },
                ),
                Some(brought) => self.restates(brought, line),
                None if around.is_some() => {
                    let name = name();
                    return self.finds(at, Finding::FixityOfAModuleBlockDeclaredOutside { name });
                }
                None => Ok(()),
            };
            match (refused, around) {
                (Err(e), _) => self.errors.push(e),
                (_, None) => {
                    (self.frames).declare_fixity(text.into(), line.0, line.1, &mut self.ops)
                }
                _ => {}
            }
        }
        Ok(())
    }

    // ---- functions

    pub(super) fn function(
        &mut self,
        (name, levels, ty): (TokIx, Option<&cst::LevelParams>, ExprId),
        clauses: &[DeclId],
        (axiom, may_stand): (bool, bool),
        admit: &mut dyn Admit,
    ) -> SResult<Scoped> {
        if clauses.is_empty() && !axiom {
            return self.finds_cold(self.span(name), |s| {
                crate::matter::scope::Finding::DeclaredButNotDefined {
                    name: s.named_at(name),
                    in_a_where_block: false,
                }
            });
        }
        let g = self.new_group(levels, true);
        let outer = self.begin_group(g);
        let levels_base = self.levels.len();
        let pend = self.pending.len();
        let r = (|| -> SResult<TmRef> {
            self.push_levels(levels)?;
            self.record_binding(name, ResKind::Def);
            let ty_t =
                self.before_in_scope(&[name], crate::matter::scope::OwnPart::Signature, |s| {
                    s.expr_scoped(ty)
                })?;
            // the function is visible (pending) in its own clauses, not in its signature
            self.push_pending(name, ResKind::Def);
            self.signatures.push(InHand {
                name,
                ty,
                labels: Vec::new(),
            });
            let before = (self.frames.len(), self.locals.len(), self.pending.len());
            let modes = (self.levels.len(), self.pattern_mode, self.skip_fresh);
            let from = grp!(self).nodes();
            let read = self.clauses((name, ty_t, from), clauses, admit);
            let read = read.map_err(|e| self.or_for_a_refused_leaf(e));
            self.signatures.pop();
            match read {
                Err(refusal)
                    if may_stand
                        && refusal.kind == ScopeErrorKind::Scope
                        && !self.a_plugin_was_at_fault
                        && self.use_at_fault.is_none() =>
                {
                    self.frames.truncate(before.0, &mut self.ops);
                    self.truncate_locals(before.1);
                    self.truncate_pending(before.2);
                    self.levels.truncate(modes.0);
                    (self.pattern_mode, self.skip_fresh) = (modes.1, modes.2);
                    // (what stands behind the refusal was not read)
                    self.uses.unread.set(true);
                    self.may_miss_more(Some(name), clauses, &refusal);
                    grp!(self).refused_for_a_body(from, refusal);
                }
                read => read?,
            }
            self.file_fixities(&[name]);
            Ok(ty_t)
        })();
        let mut g = self.end_group(outer);
        let r = r.map(|ty| {
            assert_eq!(
                g.raw_levels(),
                self.levels.as_slice(),
                "a group's level names are not the ones in scope where it closes"
            );
            let ty = g.raw_node(ty);
            let name = crate::names::NameRef::of_name_tok(name);
            Self::closed(match axiom {
                true => g.axiom(name, ty),
                false => g.function(name, ty),
            })
        });
        self.truncate_pending(pend);
        self.levels.truncate(levels_base);
        r
    }

    /// How the telescope of a signature, `(x y : A) → {B : T} → C → …`, binds `name`, if it does (the last
    /// binder of that name, which shadows the others).
    pub(super) fn bound_by_telescope(&self, mut ty: ExprId, name: &str) -> Option<BoundSo> {
        let (mut found, mut explicit_before) = (None, false);
        loop {
            match self.cst.expr(ty) {
                cst::Expr::Pi { binders, cod, .. } => {
                    for b in binders {
                        let (cst::Binder::Typed(typed) | cst::Binder::Implicit(typed)) = b else {
                            continue;
                        };
                        let kind = self.kind_opened_by(typed.open);
                        for &n in &typed.names {
                            if self.text(n) == name {
                                let again = found.is_some();
                                found = Some(BoundSo {
                                    kind,
                                    explicit_before,
                                    again,
                                });
                            }
                            explicit_before |= !kind.is_implicit();
                        }
                    }
                    ty = *cod;
                }
                cst::Expr::Arrow { cod, .. } => {
                    explicit_before = true;
                    ty = *cod;
                }
                cst::Expr::Seq(items) if let [cst::Item::Paren { inner, .. }] = items[..] => {
                    ty = inner;
                }
                _ => return found,
            }
        }
    }

    /// The clauses of the function [`Around::of`].
    fn clauses(
        &mut self,
        of: (TokIx, TmRef, u32),
        clauses: &[DeclId],
        admit: &mut dyn Admit,
    ) -> SResult<()> {
        let left_sides = self.left_sides(of.0, clauses);
        self.left_sides.push(left_sides);
        let read = clauses.iter().try_for_each(|&c| self.clause(of, c, admit));
        self.left_sides.pop();
        read
    }

    /// The left sides of several `clauses`, read ahead of their turn, if [`Self::fields_in_a_clause`] may want them. What that reading notes is dropped.
    #[inline(never)]
    pub(super) fn left_sides(
        &mut self,
        name: TokIx,
        clauses: &[DeclId],
    ) -> Option<SResult<LeftSides>> {
        let cst = self.cst;
        let opens = |d: &cst::Decl| match d {
            cst::Decl::Def { wh: Some(b), .. } => {
                (b.items.iter()).any(|d| matches!(cst.decl(*d), cst::Decl::Open(_)))
            }
            _ => false,
        };
        let in_the_text = || cst.decls.iter().any(opens);
        if clauses.len() < 2 || self.reads_on || !self.opens_in_a_clause.get_or_init(in_the_text) {
            return None;
        }
        let noted = (self.resolutions.len(), self.if_unused.len());
        let (patterns_read, rebound) = (self.patterns_read.clone(), self.rebound.len());
        let read = clauses.iter().map(|&c| {
            let cst::Decl::Def { lhs, body, .. } = cst.decl(self.unwrap_private(c).1) else {
                unreachable!("a clause is a Def")
            };
            let span = (cst.expr_span(self.toks, *lhs)).join(cst.expr_span(self.toks, *body));
            Ok((self.scoped(|s| s.clause_lhs(name, *lhs))?, span))
        });
        let read = read.collect();
        self.resolutions.truncate(noted.0);
        self.if_unused.truncate(noted.1);
        self.rebound.truncate(rebound);
        self.patterns_read = patterns_read;
        Some(read)
    }

    /// One clause, filed into the current group (its function's) by the builder's `clause`.
    fn clause(&mut self, of: (TokIx, TmRef, u32), d: DeclId, admit: &mut dyn Admit) -> SResult<()> {
        let (cst, fname) = (self.cst, of.0);
        let cst::Decl::Def { lhs, body, wh, .. } = cst.decl(self.unwrap_private(d).1) else {
            unreachable!("a clause is a Def")
        };
        let span = cst
            .expr_span(self.toks, *lhs)
            .join(cst.expr_span(self.toks, *body));
        // `where` blocks nest clause → where_block → where_function → clause without `term`
        self.probe(span)?;
        self.scoped(|s| {
            let lhs = match s.clause_lhs(fname, *lhs) {
                // (the variables that it has bound stay in scope for the right side)
                Err(refusal) if s.goes_on_past(&refusal) => ClauseLhs::Alias,
                lhs => lhs?,
            };
            let pats = match &lhs {
                ClauseLhs::Patterns { pats, .. } => &pats[..],
                ClauseLhs::Alias => &[],
            };
            let label = |p: &ArgPat| match p {
                ArgPat::Explicit(_) | ArgPat::Named(_, Pat::Anon(_)) => None,
                ArgPat::Named(label, _) => Some(label.tok),
            };
            if let Some(its) = s.signatures.last_mut() {
                its.labels = pats.iter().filter_map(label).collect();
            }
            let pattern_top = s.locals.len();
            let (lhs, where_) = match wh {
                Some(b) => {
                    let above = Vec::new();
                    s.around.push(Around {
                        of,
                        lhs,
                        span,
                        above,
                    });
                    let read = s.where_block(fname, &b.items, pattern_top, admit);
                    let Around { lhs, above, .. } = s.around.pop().expect("pushed");
                    read.map(|()| (lhs, above))?
                }
                None => (lhs, Vec::new()),
            };
            let body_t = match s.known.is_some() && wh.is_none() && s.around.is_empty() {
                true => s.right_side(*body),
                false => s.expr(*body),
            };
            if wh.is_some() {
                self_pop_where_frame(s);
            }
            s.file_clause(lhs, body_t?, where_, span)
        })
    }

    /// The words of `e` whose reading can lead somewhere: its names but for labels, and the brackets of lists. `None`: a token that may bind a name or open other syntax, or a name with an escape.
    fn words_that_lead(&self, e: ExprId) -> impl Iterator<Item = Option<&'a str>> + use<'a, 't> {
        use TokKind::*;
        let (toks, src, (first, last)) = (self.toks, self.src, self.cst.expr_toks(e));
        (first.0..=last.0)
            .map(TokIx)
            .filter_map(move |t| match toks.kind(t) {
                Name if toks.kind(TokIx(t.0 + 1)) == Rw(token::Rw::Eq) => None,
                Name | QName | Rw(token::Rw::LBrack) => {
                    let word = toks.text(src, t);
                    Some(Some(word).filter(|it| *it == toks.span(t).text(src)))
                }
                Numeral(_) | BigNumeral | Text => None,
                ProjName | ProjNum(_) | LParen | RParen | LBrace | RBrace | LInstance
                | RInstance => None,
                Semi | Comma | VOpen | VSep | VClose => None,
                Rw(
                    token::Rw::Eq | token::Rw::Record | token::Rw::RBrack | token::Rw::Underscore,
                ) => None,
                _ => Some(None),
            })
    }

    /// Whether reading `word` here would note nothing new ([`Self::passing_over_what_is_known`]).
    fn is_known(&self, word: &str) -> bool {
        let read = || self.known.as_ref().is_some_and(|it| it.contains(word));
        if let Some((first, _)) = word.split_once('.') {
            let root = first == antt_text::show::ROOT_WORD;
            return read() || !root && self.lookup_local(first).is_some();
        }
        if word == "[" {
            let known = |it| self.is_used(it) != Some(false);
            return known(LIST_NIL) && known(LIST_CONS);
        }
        let a_part = self.operator_parts.binary_search_by(|it| (**it).cmp(word));
        (a_part.is_err() || self.uses.parts.borrow().contains(word))
            && (self.is_used(word)).unwrap_or_else(|| !atoms::has_a_hole(word) || read())
    }

    /// Whether the name and what a line brings under it are noted as used. Never of a tactic: a call reads the path of its own set. `None`: no line brings it.
    #[expect(
        clippy::disallowed_methods,
        reason = "the reading ahead keeps no marks, and the check looks at the same row"
    )]
    fn is_used(&self, name: &str) -> Option<bool> {
        let all = self.globals.looks().for_words_and_the_editor();
        let brought = (self.frames.lines().rev()).find_map(|it| it.imports.denotes(name));
        let brought = match brought? {
            Visible::Global(g) if matches!(all.get(*g).kind, GlobalKind::Tactic(..)) => &[],
            Visible::Global(g) => std::slice::from_ref(g),
            Visible::Cons(all) | Visible::Ambiguous(all) => all,
            Visible::Where(_) | Visible::Opened(_) => &[],
        };
        let (items, spellings) = (self.uses.items.borrow(), self.uses.spellings.borrow());
        let used = !brought.is_empty() && brought.iter().all(|g| items.contains(g));
        Some(used && spellings.contains(name))
    }

    /// [`Self::expr`], or a placeholder for a right side that binds nothing and has only words that are known. A dotted name and a section are known once they have been read in such a
    /// right side, with no refusal and no call of a tactic, and with nothing in their way that may go out of scope.
    /// A short one is just read, which costs less than these tests. (The unit tests' texts are short.)
    #[inline(never)]
    fn right_side(&mut self, e: ExprId) -> SResult<TmRef> {
        let (first, last) = self.cst.expr_toks(e);
        let plain = (cfg!(test) || last.0 - first.0 >= 48)
            && self.refusals_are_untold()
            && self.names_may_be_lent.is_none()
            && self.words_that_lead(e).all(|word| word.is_some());
        if plain
            && self
                .words_that_lead(e)
                .flatten()
                .all(|it| self.is_known(it))
        {
            self.passed_over = true;
            let span = self.cst.expr_span(self.toks, e);
            let n = self.group_mut().placeholder(span);
            return Ok(self.placed(n, span));
        }
        let before = (self.refusals_passed.len(), self.calls_read);
        let read = self.expr(e)?;
        if plain && before == (self.refusals_passed.len(), self.calls_read) {
            let stays = |word: &&str| match word.split_once('.') {
                None => {
                    (self.locals.len(), self.levels.len(), self.frames.len()) == (0, 0, FILE + 1)
                }
                Some((first, _)) => {
                    self.lookup_local(first).is_none()
                        && self.lookup_pending(first).is_none()
                        && (self.frames.innermost(first).is_none()
                            || self.frames.nearest_is_of_the_module(first))
                }
            };
            let words = Vec::from_iter(self.words_that_lead(e).flatten().filter(stays));
            self.known.as_mut().expect("asked").extend(words);
        }
        Ok(read)
    }

    /// The clause from parts already scoped: its patterns, already read back, are made again by
    /// the builder's pattern formers. Its one error is the deep-nesting refusal of a pattern.
    /// Never inlined: `clause`'s frame is paid once per level of nested `where` blocks.
    #[inline(never)]
    fn file_clause(
        &mut self,
        lhs: ClauseLhs,
        body: TmRef,
        wheres: Vec<b::WhereFunction<'t>>,
        at: Span,
    ) -> SResult<()> {
        let lhs = match lhs {
            ClauseLhs::Alias => b::Lhs::Alias,
            ClauseLhs::Patterns { pats, head_parts } => {
                let mut out = Vec::with_capacity(pats.len());
                for p in pats {
                    out.push(self.built_arg_pat(p, at)?);
                }
                b::Lhs::Patterns {
                    pats: out,
                    head_parts,
                }
            }
        };
        let g = grp!(self);
        let body = g.raw_node(body);
        g.clause(lhs, body, wheres, at);
        Ok(())
    }

    /// A clause's `where` block: fixities, `open` lines, signatures and clauses only. Each function group is
    /// scoped over the clause's pattern variables and becomes visible — as `Head::Where` — to the
    /// groups after it and to the right-hand side; the enclosing function is not visible in the
    /// block (D10), nor is a group in its own signature. Leaves the block's frame pushed (the
    /// right-hand side is scoped under it); the caller pops it. The members go to [`Around::above`].
    fn where_block(
        &mut self,
        outer: TokIx,
        decls: &'a [DeclId],
        locals_base: usize,
        admit: &mut dyn Admit,
    ) -> SResult<()> {
        let cst = self.cst;
        self.frames.push(
            Frame {
                locals_base,
                module: None,
                ..Frame::default()
            },
            &mut self.ops,
        );
        // hide the enclosing function, and the other functions of its `mutual` block, while its where block is scoped (D10)
        let hidden =
            (self.pending).remove_if(|p| p.tok == outer || p.kind == ResKind::Def, &mut self.ops);
        let hidden_before = self.hidden.len();
        for p in &hidden {
            let why = match p.tok == outer {
                true => Hidden::OwnWhere,
                false => Hidden::SiblingsWhere,
            };
            self.hidden.push(p.name.clone(), why);
        }
        (self.frames).cover(self.frames.top(), self.opened_by(decls));
        let r = (|| -> SResult<()> {
            // a local (a pattern variable of this or an enclosing clause, a module parameter)
            // would shadow the where-bound name everywhere it could be used — said before the
            // block's fixity lines are read, so that a fixity for it is not answered instead
            for &d in decls {
                if let cst::Decl::Sig { name, .. } = cst.decl(self.marks(d).1)
                    && let Some((_, l)) = self.lookup_local(self.text(*name))
                {
                    return self.finds_cold(self.span(*name), |s| {
                        crate::matter::scope::Finding::WhereFunctionNamedLikeAVariable {
                            function: s.named_at(*name),
                            of_a_module: l.module_param,
                        }
                    });
                }
            }
            for &d in decls {
                self.collect_fixities(d)?;
            }
            let mut k = 0;
            while k < decls.len() {
                let (marks, inner) = self.marks(decls[k]);
                let signature = matches!(cst.decl(inner), cst::Decl::Sig { .. });
                match cst.decl(if signature { inner } else { decls[k] }) {
                    cst::Decl::Fixity(_) => k += 1,
                    cst::Decl::Open(o) => {
                        let OpenLine::OfAClause(mut line, value) = self.open_line(o, true)? else {
                            unreachable!("not asked for")
                        };
                        let fields = self.fields_in_a_clause(admit, o, line.scoped())?;
                        let told = self.told_ahead(&o.using, &fields);
                        (line.listed().iter_mut().zip(told)).for_each(|(n, told)| n.ahead = told);
                        self.bind_opened(&o.using, &value, fields);
                        let names: Vec<_> = o.using.items.iter().map(|it| it.local()).collect();
                        let line = line.with_fixities(self.fixities_for(&names));
                        (self.around.last_mut().expect("its clause").above).push(line);
                        k += 1;
                    }
                    cst::Decl::Sig {
                        name, levels, ty, ..
                    } => {
                        let mut j = k + 1;
                        let mut clauses = Vec::new();
                        while j < decls.len() {
                            match cst.decl(decls[j]) {
                                cst::Decl::Def { .. } => clauses.push(decls[j]),
                                cst::Decl::Fixity(_) => {}
                                _ => break,
                            }
                            j += 1;
                        }
                        if levels.is_some() {
                            return self.finds_cold(self.span(*name), |s| {
                                crate::matter::scope::Finding::WhereFunctionDeclaresLevels {
                                    function: s.named_at(*name),
                                }
                            });
                        }
                        self.check_fresh(*name, false)?;
                        // (the name of what is hidden here, by this block or by one it stands in, stays taken)
                        let hidden = self.hidden.why(self.text(*name));
                        if hidden == Some(Hidden::OwnWhere) {
                            return self.finds_cold(self.span(*name), |s| crate::matter::scope::Finding::WhereFunctionNamedLikeTheFunctionAbove {
                                    function: s.named_at(*name),
                                });
                        }
                        if hidden.is_some() || self.lookup_pending(self.text(*name)).is_some() {
                            return self.finds_cold(self.span(*name), |s| crate::matter::scope::Finding::WhereFunctionNamedLikeAMemberOfTheGroup {
                                    function: s.named_at(*name),
                                });
                        }
                        let header = (*name, *ty, marks.instance.is_some());
                        let g = self.where_function(header, &clauses, admit)?;
                        let spelled = self.text(*name).to_string();
                        // fresh in the block (`check_fresh` above), so never refused
                        if (self.frames)
                            .bind_top(spelled, Visible::Where(*name), &mut self.ops)
                            .is_err()
                        {
                            return self.finds_cold(self.span(*name), |s| {
                                crate::matter::scope::Finding::DeclaredAlreadyInThisBlock {
                                    name: s.named_at(*name),
                                }
                            });
                        }
                        (self.around.last_mut().expect("its clause").above).push(g);
                        k = j;
                    }
                    cst::Decl::Def { lhs, .. } => {
                        let t = cst.expr_toks(*lhs).0;
                        return self.finds_cold(self.span(t), |_| {
                            crate::matter::scope::Finding::ClauseOfAWhereBlockBeforeItsSignature
                        });
                    }
                    _ => {
                        let t = self.cst_decl_tok(decls[k]);
                        return self.finds_cold(self.span(t), |_| {
                            crate::matter::scope::Finding::NotForAWhereBlock
                        });
                    }
                }
            }
            self.check_fixities_bound()
        })();
        self.pending.extend(hidden, &mut self.ops);
        self.hidden.truncate(hidden_before);
        if r.is_err() {
            self.frames.pop(&mut self.ops);
        }
        r
    }

    /// A where-bound function: scoped like a top-level one, into its own arena, with the
    /// clause's pattern variables (and the module telescopes below them) as its leading locals.
    fn where_function(
        &mut self,
        (name, ty, instance): (TokIx, ExprId, bool),
        clauses: &[DeclId],
        admit: &mut dyn Admit,
    ) -> SResult<b::WhereFunction<'t>> {
        if clauses.is_empty() {
            return self.finds_cold(self.span(name), |s| {
                crate::matter::scope::Finding::DeclaredButNotDefined {
                    name: s.named_at(name),
                    in_a_where_block: true,
                }
            });
        }
        let g = self.new_group(None, false);
        let outer = self.begin_group(g);
        self.aside.push(outer);
        let pend = self.pending.len();
        let r = (|| -> SResult<TmRef> {
            self.record_binding(name, ResKind::Lifted);
            let ty_t =
                self.before_in_scope(&[name], crate::matter::scope::OwnPart::Signature, |s| {
                    s.expr_scoped(ty)
                })?;
            self.push_pending(name, ResKind::Lifted);
            self.signatures.push(InHand {
                name,
                ty,
                labels: Vec::new(),
            });
            let of = (name, ty_t, grp!(self).nodes());
            let read = self.clauses(of, clauses, admit);
            self.signatures.pop();
            read?;
            self.file_fixities(&[name]);
            Ok(ty_t)
        })();
        let outer = self.aside.pop().expect("pushed");
        let mut g = self.end_group(outer);
        let r = r.map(|ty| {
            assert_eq!(
                g.raw_levels(),
                self.levels.as_slice(),
                "a group's level names are not the ones in scope where it closes"
            );
            let ty = g.raw_node(ty);
            if instance {
                g.set_instance();
            }
            match g.where_function(crate::names::NameRef::of_name_tok(name), ty) {
                Ok(w) => w,
                Err(m) => crate::build::scope_checker_misused_the_builder(&m),
            }
        });
        self.truncate_pending(pend);
        r
    }

    pub(super) fn cst_decl_tok(&self, d: DeclId) -> TokIx {
        match self.cst.decl(d) {
            cst::Decl::Fixity(f) => f.kw,
            cst::Decl::Sig { name, .. } => *name,
            cst::Decl::Def { lhs, .. } => self.cst.expr_toks(*lhs).0,
            cst::Decl::Data(dd) => dd.kw,
            cst::Decl::Record(rd) => rd.kw,
            cst::Decl::Mutual(b) => b.kw,
            cst::Decl::Module { kw, .. }
            | cst::Decl::Marked { kw, .. }
            | cst::Decl::Unfolding { kw, .. }
            | cst::Decl::Bundle { kw, .. }
            | cst::Decl::Ruleset { kw, .. } => *kw,
            cst::Decl::Use(u) => u.kw,
            cst::Decl::Mod { kw, .. } => *kw,
            cst::Decl::Open(o) => o.kw,
        }
    }

    /// Whether `g` is `pub`, as `pub use` asks it of a name that it hands on. A name that this file declares: it is marked so. A
    /// name of another module's file: some module that this file may name, or that one passes on, lists it as `pub`. Any other name (a built-in
    /// module's, which has no file among the session's) is. Whether that module can itself be named from outside, by its
    /// `mod` line, is not asked, as `pub use` does not ask it of a name.
    fn is_pub(&self, g: GlobalId) -> bool {
        let file = self.globals.file_of(g);
        if file == self.file {
            return !self.private_globals.contains(&g);
        }
        if !self.homes.contains_key(&file) {
            return true;
        }
        // (It goes through the rows of all the tables, and all of them are written down as gone through: in what order it comes to them is
        // nothing that a cached file may turn on.)
        let tables: Vec<(&str, GoneThrough<'_, '_>)> = (self.available.sorted())
            .filter_map(|(_, table)| {
                let table = table.as_ref().ok()?;
                Some((table.module.as_str(), self.asked.all_of(table)))
            })
            .collect();
        // (each table that says so is at hand because a line names its module: a use of that line, [`Scoper::unused_leaves`])
        let mut listed = false;
        for (module, table) in &tables {
            if (table.names_for(file).iter()).any(|i| i.global == g && i.public) {
                self.asked
                    .stepped_into
                    .borrow_mut()
                    .insert(module.to_string());
                listed = true;
            }
        }
        // (or the table in which its name was found, to which rows that denote modules may have led)
        listed || self.asked.found_pub.borrow().contains(&g)
    }

    /// `ruleset S = L` or `instances S = L`, at the top level of a file or of a `module _` block: the list is scoped like any expression, in a
    /// group of its own. A `module _` block's set is bound in the block around, as a definition is. (In a
    /// `where` block the parser reads neither, and in a `mutual` block [`Self::mutual`] refuses both.)
    pub(super) fn ruleset(&mut self, name: TokIx, list: ExprId, private: bool) -> SResult<Scoped> {
        self.check_fresh(name, false)?;
        self.record_binding(name, ResKind::Ruleset);
        let g = self.new_group(None, true);
        let outer = self.begin_group(g);
        let list = self.before_in_scope(&[name], crate::matter::scope::OwnPart::List, |s| match s
            .cst
            .expr(list)
        {
            // (the parser reads one atom)
            cst::Expr::Seq(items) if items.len() == 1 => s.tactic_list(&items[0], &mut [].iter()),
            _ => s.scoped(|s| s.term(list)),
        });
        let g = self.end_group(outer);
        let built = g
            .ruleset(crate::names::NameRef::of_name_tok(name), list?)
            .unwrap_or_else(|m| crate::build::scope_checker_misused_the_builder(&m));
        let scoped = built.into_scoped();
        if let ScopedKind::Ruleset { list, .. } = &scoped.kind
            && let Tm::Head(head) = scoped.ast.get(*list)
        {
            self.last_listed = Some((scoped.ast.span(*list), head.clone()));
        }
        // A `pub` set has only `pub` members: whoever can name the set can then write its list in its place, and no note
        // names a lemma that they cannot write.
        if let (false, ScopedKind::Ruleset { list, .. }) = (private, &scoped.kind) {
            let entries = match scoped.ast.get(*list) {
                Tm::Tuple(entries) => entries.clone(),
                _ => vec![*list],
            };
            for entry in entries {
                let entry = match scoped.ast.get(entry) {
                    Tm::Back(e) => *e,
                    _ => entry,
                };
                // (a constructor is `pub` as its data type is, and has no mark of its own)
                use crate::matter::scope::ToMarkPublic;
                let (named, to_mark): (&[GlobalId], _) = match scoped.ast.get(entry) {
                    Tm::Head(Head::Con(sharing)) => (sharing, ToMarkPublic::ItsDataType),
                    Tm::Head(Head::Global(g, _)) => {
                        (std::slice::from_ref(g), ToMarkPublic::TheMember)
                    }
                    _ => (&[], ToMarkPublic::TheMember),
                };
                #[expect(
                    clippy::disallowed_methods,
                    reason = "the id is of a row that the scope check of the list has looked at"
                )]
                let said = self.globals.looks().as_its_table_says();
                let by_its_type = |g| said.data_type_of(g).is_some_and(|it| self.is_pub(it));
                if let Some(g) = (named.iter()).find(|g| !self.is_pub(**g) && !by_its_type(**g)) {
                    return self.finds_cold(scoped.ast.span(entry), |s| {
                        crate::matter::scope::Finding::PublicRulesetWithAPrivateMember {
                            set: s.named_at(name),
                            member: s.item_by_its_own_name(*g),
                            to_mark,
                        }
                    });
                }
                if let Tm::Head(Head::Global(_, passes)) = scoped.ast.get(entry) {
                    for line in passes.rows().map(GlobalId) {
                        self.arguments_show_nothing_private((scoped.ast.span(entry), line), name)?;
                    }
                }
            }
        }
        Ok(scoped)
    }

    // ---- data and records

    pub(super) fn join_those_of_their_names(&mut self, dd: &cst::DataDecl) {
        for c in &dd.cons.items {
            if let cst::ConDecl::Con { names, .. } = c {
                (names.iter()).for_each(|at| self.joins_those_of_its_name(*at));
            }
        }
    }

    /// The constructor at `at` is about to be declared. Constructors that share a name have one fixity; two lines of one scope are held to each other where a `mod _` block ends.
    pub(super) fn joins_those_of_its_name(&mut self, at: TokIx) {
        let name = self.text(at);
        let (scope, top) = (self.frames.scope(), self.frames.top());
        let here = self.frames.constructors(name);
        let (f, named) = (&self.frames[scope], scope > FILE);
        let first = !f.names.contains_key(name) && !f.lines.bring(name) && named;
        let around = first.then(|| self.frames.constructors_around(scope, name));
        let from = match &here {
            Some(it) if it.own && it.at == scope => self.frames.holder(scope, name),
            _ => top,
        };
        let mut lines = self.frames[scope..=from].iter().rev();
        let mut own = lines.find_map(|it| it.fixities.get(name).copied());
        let all =
            (here.into_iter().chain(around.flatten())).filter(|_| layers::takes_a_fixity(name));
        for it in Vec::from_iter(all.filter_map(|it| self.frames.fixity_of(&it, name))) {
            let (own, at) = *own.get_or_insert((it, at));
            let told = |e: &ScopeError| self.errors.iter().any(|it| it.span == e.span);
            let refused = self.restates(it, (own, at)).err().filter(|e| !told(e));
            self.errors.extend(refused);
            if self.frames.fixity(top, name).is_none() {
                (self.frames).declare_fixity(name.into(), own, at, &mut self.ops);
            }
        }
        if first {
            let fixity = (own.map(|it| it.0), [true, false]);
            (self.frames).share((scope, name), fixity, &mut self.ops);
            self.frames.is_declared_in_the_sections(name);
        }
    }

    // (Out of line because the frame of `block_decls` is what one more `module _` block costs. Inlined into the closure that calls it, this function keeps that closure out of
    // `block_decls`, whose frame then grows by 64 bytes: docs/elaborator/messages-as-data.md, section 6.)
    #[inline(never)]
    pub(super) fn data(&mut self, dd: &'a cst::DataDecl) -> SResult<Scoped> {
        self.check_fresh(dd.name, false)?;
        self.join_those_of_their_names(dd);
        let g = self.new_group(dd.levels.as_ref(), true);
        let outer = self.begin_group(g);
        let levels_base = self.levels.len();
        let pend = self.pending.len();
        let r = self.scoped(|s| {
            s.push_levels(dd.levels.as_ref())?;
            s.record_binding(dd.name, ResKind::Sort);
            s.check_params_not_module_params(
                &dd.params,
                &crate::matter::scope::SharesTheTelescope::ParameterOfADataDeclaration,
            )?;
            let (params, ty) =
                s.before_in_scope(&[dd.name], crate::matter::scope::OwnPart::Header, |s| {
                    Ok((s.telescope(&dd.params)?, s.scoped(|s| s.term(dd.ty))?))
                })?;
            // the sort is in scope in its constructors' types (in a mutual block it already is)
            if s.lookup_pending(s.text(dd.name)).is_none() {
                s.push_pending(dd.name, ResKind::Sort);
            }
            let mut con_names = Vec::new();
            let mut spelled: TextSet<&str> = TextSet::default();
            for c in &dd.cons.items {
                if let cst::ConDecl::Con { names, ty, .. } = c {
                    let rows = s.resolutions.len();
                    let ty =
                        s.before_in_scope(names, crate::matter::scope::OwnPart::Type, |s| {
                            s.scoped(|s| s.term(*ty))
                        })?;
                    s.shares_names_outside_the_boundary(&ty, rows);
                    for &n in names {
                        if !spelled.insert(s.text(n)) {
                            return s.finds_cold(s.span(n), |s| {
                                crate::matter::scope::Finding::ConstructorDeclaredTwice {
                                    constructor: s.named_at(n),
                                }
                            });
                        }
                        s.record_binding(n, ResKind::Con);
                        if !s.in_mutual {
                            s.check_fresh(n, true)?;
                            s.push_pending(n, ResKind::Con);
                        }
                        con_names.push(n);
                    }
                    let names: Vec<_> = (names.iter())
                        .map(|&n| crate::names::NameRef::of_name_tok(n))
                        .collect();
                    grp!(s).constructor_decl(&names, ty);
                }
            }
            let mut named = vec![dd.name];
            named.extend(&con_names);
            s.file_fixities(&named);
            Ok((params, ty))
        });
        let g = self.end_group(outer);
        let r = r.map(|(params, ty)| {
            assert_eq!(
                g.raw_levels(),
                self.levels.as_slice(),
                "a group's level names are not the ones in scope where it closes"
            );
            Self::closed(g.data(crate::names::NameRef::of_name_tok(dd.name), params, ty))
        });
        // inside a mutual block the sort and constructors stay pending for the siblings
        if !self.in_mutual {
            self.truncate_pending(pend);
        }
        self.levels.truncate(levels_base);
        r
    }

    /// In the fields and indices of `ty`, a constructor's type, no constructor of this declaration or its `mutual` block can stand. So such a name means the
    /// constructors that the nearest block binding it holds under it, if it holds constructors. Boundaries and patterns keep it. `rows`: where the resolution table's rows for `ty` begin.
    fn shares_names_outside_the_boundary(&mut self, ty: &Node, rows: usize) {
        let (mut ends_in, mut todo) = (grp!(self).raw_ref(ty), Vec::new());
        let is_a = |s: &Self, kind, head: &Head| {
            let Head::Sibling(tok) = head else {
                return None;
            };
            let name = s.text(*tok);
            (s.lookup_pending(name)?.kind == kind).then_some(name)
        };
        let mut indices = Vec::new();
        loop {
            ends_in = match ast!(self).get(ends_in) {
                Tm::Pi(binders, then) => {
                    todo.extend(binders.iter().map(|b| b.ty));
                    *then
                }
                Tm::Ext(_, of, _) | Tm::Sub(of, _) => *of,
                Tm::App(f, arg) => {
                    if let Arg::Explicit(a) | Arg::Named(_, a) = arg {
                        indices.push(*a);
                    }
                    *f
                }
                Tm::OpApp { op, args, .. } if is_a(self, ResKind::Sort, op).is_some() => {
                    todo.extend(args.iter().flatten().chain(&indices));
                    break;
                }
                Tm::Head(head) if is_a(self, ResKind::Sort, head).is_some() => {
                    todo.extend(indices);
                    break;
                }
                _ => break,
            };
        }
        let mut seen = crate::hash::Set::new();
        while let Some(node) = todo.pop() {
            if !seen.insert(node) {
                continue;
            }
            ast!(self).children(node, &mut todo);
            let mut tm = ast!(self).get(node).clone();
            let (head, places, kind) = match &mut tm {
                Tm::Head(head) => (head, vec![ast!(self).span(node)], ResKind::Con),
                Tm::OpApp { op, parts, .. } => (op, parts.clone(), ResKind::OperatorPart),
                _ => continue,
            };
            let others = is_a(self, ResKind::Con, head).and_then(|it| self.frames.constructors(it));
            let Some(Visible::Cons(others)) = others.map(|it| it.it.into_owned()) else {
                continue;
            };
            let sites = self.con_sites(&others);
            *head = Head::Con(others);
            (self.resolutions)
                .extract_if(rows.., |row| places.contains(&row.occurrence))
                .for_each(drop);
            for (at, site) in places
                .iter()
                .flat_map(|at| sites.iter().map(move |it| (at, it)))
            {
                self.record(*at, *site, kind);
            }
            self.group_mut().raw_ast().replace(node, tm);
        }
    }

    /// The `open` line under the field `field`, which has just been given to the group and bound. `head`: the record's name, parameters and type. `below`: the types of the
    /// fields after the line, each with its name; `words`: [`Self::words_of`], once it is made. The names that it brings are bound for those: a list's as those of any `open`, and those of `*` where nothing else has them.
    fn field_open(
        &mut self,
        admit: &mut dyn Admit,
        (line, field, public): (&cst::FieldOpen, TokIx, bool),
        head: (TokIx, &b::RecordHead),
        (below, words): (&[FieldBelow<'_>], &mut Option<WordsBelow>),
    ) -> SResult<()> {
        use crate::matter::scope::Finding;
        let at = self.span(line.field);
        self.record(at, self.site(self.span(field)), ResKind::Field);
        if let (Some(mark), false) = (line.public, public) {
            return self.finds_cold(self.span(mark), |s| Finding::PublicOpenOfAPrivateField {
                field: s.named_at(field),
            });
        }
        if let Some(list) = &line.list {
            Self::list_for(grp!(self), list);
        }
        grp!(self).last_field_is_opened(line.public.is_some());
        for name in line.list.iter().flat_map(|list| &list.items) {
            let name = name.local();
            if let Some(own) = self.frames.fixity(self.frames.len() - 1, self.text(name)) {
                grp!(self).listed_name_has(crate::names::NameRef::of_name_tok(name), own);
            }
        }
        let value = (OpenedHead::Local(self.locals.len() - 1), Vec::new());
        let Some(list) = &line.list else {
            self.bound.by_a_star = true;
            if words.is_none() {
                // (each of these paths is walked again where it is read, and what it finds missing is noted then)
                let in_a_probe = std::mem::replace(&mut self.in_a_probe, true);
                let found = self.words_of(below);
                self.in_a_probe = in_a_probe;
                *words = Some(found?);
            }
            let words = words.as_mut().expect("found");
            words.left = below.len();
            let is_free = |word: &str| words.lent.contains(word) || !self.is_taken(word);
            (words.unknown).retain(|(word, last)| *last <= below.len() && is_free(word));
            if words.is_below(words.syntax.as_ref()) || !words.unknown.is_empty() {
                let fields = self.fields_behind(admit, head, line.last);
                let first = |all: &FieldsOpened| all.first().and_then(|f| f.row);
                let told = (fields.as_ref()).map(|all| (self.span(line.last), first(all)));
                grp!(self).last_line().ahead = told;
                let fields = fields.into_iter().flatten();
                let lent = fields.filter(|f| self.may_be_lent(&f.labels.concat(), words));
                let lent: Vec<_> = lent.collect();
                for field in lent {
                    let name = field.labels.concat();
                    (words.lent).extend(parts_of(&name).chain([&*name]).map(String::from));
                    self.lend(field, value.0, line.last);
                }
            }
            return Ok(());
        };
        self.may_be_opened(list, true)?;
        let fields = match self.operator_with_no_fixity(list) {
            Some(operator) if !below.is_empty() => {
                let fields = self.fields_behind(admit, head, operator);
                let told = self.told_ahead(list, &fields);
                let names = grp!(self).last_line().names.iter_mut();
                names.zip(told).for_each(|(n, told)| n.ahead = told);
                fields
            }
            _ => Some(vec![FieldOpened::default(); list.items.len()]),
        };
        let (rows, first) = (self.resolutions.len(), self.opened.len());
        self.bind_opened(list, &value, fields);
        (self.opened[first..].iter_mut()).for_each(|name| name.of_a_clause = true);
        // (the elaborator tells an editor which fields the list names, whether or not the session was asked)
        self.resolutions.truncate(rows);
        Ok(())
    }

    /// The fields that the `open` line under the last field so far brings, asked of the session, which is given the record up to there. `at`: the `*`, or a listed operator.
    #[inline(never)]
    fn fields_behind(
        &mut self,
        admit: &mut dyn Admit,
        (name, head): (TokIx, &b::RecordHead),
        at: TokIx,
    ) -> Option<FieldsOpened> {
        let star = self.text(at) == "*";
        let not_told = self.finds_cold::<()>(self.span(at), |_| {
            crate::matter::scope::Finding::RecordOfAnOpenedFieldIsNotTold
        });
        let not_told = not_told.expect_err("a refusal");
        let last = self.given_for_an_open("ahead", self.span(at));
        let mut so_far = grp!(self).record_so_far(name, head, (last, &not_told));
        so_far.private = self.in_private;
        let (toks, globals) = (self.toks_view(), self.globals.for_the_session());
        let fields = admit.fields_ahead(toks, globals, &so_far);
        self.a_star_was_told |= star && fields.is_some();
        if fields.is_none() {
            let before = self.names_may_be_lent.take();
            self.names_may_be_lent = before.or(star.then_some(not_told));
        }
        fields
    }

    /// [`Self::is_named`], or an operator in scope has `word` for a part.
    fn is_taken(&self, word: &str) -> bool {
        self.is_named(word) || self.ops_at(self.locals.len()).is_part(word)
    }

    /// Whether something in scope, or being declared, is called `word`, or a line or a declaration further down takes it, so that it is refused here.
    fn is_named(&self, word: &str) -> bool {
        self.lookup_local(word).is_some()
            || self.lookup_pending(word).is_some()
            || self.hidden.why(word).is_some()
            || self.frames.means(word).is_some()
            || self.covered_below(word).is_some()
            || self.level_index(word).is_some()
    }

    /// What the fields `below` the first `open f use *` write. It serves the later lines too, since what is in scope here stays so.
    #[inline(never)]
    fn words_of(&self, below: &[FieldBelow<'_>]) -> SResult<WordsBelow> {
        let (mut words, mut met) = (WordsBelow::default(), TextSet::default());
        let listed = (below.iter().filter_map(|it| it.2)).flat_map(|list| &list.items);
        let bound = (below.iter().map(|it| it.0)).chain(listed.map(cst::UsingItem::local));
        let bound: TextSet<&str> = bound.map(|name| self.text(name)).collect();
        for (&(field, ty, list), last) in below.iter().rev().zip(1..) {
            let (from, to) = self.cst.expr_toks(ty);
            if (from.0..=to.0).any(|t| self.toks.kind(TokIx(t)) == TokKind::SyntaxOpen) {
                words.syntax.get_or_insert(last);
            }
            let listed = list.iter().flat_map(|list| &list.items);
            for name in listed.map(cst::UsingItem::local).chain([field]) {
                words.binds(self.text(name), last);
            }
            let text = (self.src, self.toks, self.cst);
            let names = term_names::names_in_expr(text, ty, self.stack);
            let names = names.ok_or_else(|| self.too_deep(self.span(field)))?;
            for b in names.bound {
                words.binds(&b.name, last);
            }
            let rooted = term_names::MentionKind::Path { rooted: true };
            for m in (names.mentioned.iter()).filter(|m| m.binder.is_none() && m.kind != rooted) {
                let word = m.head();
                if !(bound.contains(word) || self.is_taken(word))
                    && matches!(self.path_begins(Dotted::plain(&m.name)), Begins::Nothing)
                    && met.insert(word.to_string())
                {
                    words.unknown.push((word.into(), last));
                }
            }
        }
        Ok(words)
    }

    /// Whether `*` brings `name`: the text below may write it, and it moves the reading of no word that is in scope or bound below, but for what another `*` has brought.
    fn may_be_lent(&self, name: &str, words: &WordsBelow) -> bool {
        let meant = |(word, _): &(String, _)| {
            word == name || atoms::atoms(word).any(|w| parts_of(name).any(|part| part == w))
        };
        let meets = |word: &str| {
            !words.lent.contains(word) && self.is_taken(word)
                || words.is_below(words.parts.get(word))
        };
        (words.is_below(words.syntax.as_ref()) || words.unknown.iter().any(meant))
            && !self.is_named(name)
            && !meets(name)
            && !parts_of(name).any(|part| meets(part) || words.is_below(words.bound.get(part)))
    }

    /// Binds the name under which `found` comes, a field behind the opened field `head`.
    fn lend(&mut self, found: FieldOpened, head: OpenedHead, star: TokIx) {
        let (name, field, fixity) = (found.labels.concat(), found.row, self.fixity_of(&found));
        let label = self.given_for_an_open(&name, self.span(star));
        let k = self.opened.len() as u32;
        self.opened.push(Opened {
            field,
            name: label,
            head,
            projs: Vec::new(),
            labels: Vec::new(),
            written: None,
            untyped: false,
            of_a_clause: false,
        });
        (self
            .frames
            .bind_top(name.clone(), Visible::Opened(k), &mut self.ops))
        .expect("not taken");
        self.bring_fixity(fixity, name, label);
    }

    pub(super) fn record_decl(
        &mut self,
        rd: &'a cst::RecordDecl,
        admit: &mut dyn Admit,
    ) -> SResult<Scoped> {
        self.check_fresh(rd.name, false)?;
        let g = self.new_group(rd.levels.as_ref(), true);
        let outer = self.begin_group(g);
        let levels_base = self.levels.len();
        let r = self.scoped(|s| {
            s.push_levels(rd.levels.as_ref())?;
            s.record_binding(rd.name, ResKind::Record);
            s.check_params_not_module_params(
                &rd.params,
                &crate::matter::scope::SharesTheTelescope::ParameterOfARecord,
            )?;
            for fl in &rd.fields.items {
                if let cst::FieldDecl::Field { name, .. } = fl {
                    s.check_not_module_param(
                        *name,
                        &crate::matter::scope::SharesTheTelescope::FieldOfARecord,
                    )?;
                    // (nor like the record's own parameter: one telescope, distinct names)
                    if rd.params.iter().any(|b| match b {
                        cst::Binder::Typed(tb) | cst::Binder::Implicit(tb) => {
                            tb.names.iter().any(|&t| s.text(t) == s.text(*name))
                        }
                        cst::Binder::Cof { .. } => false,
                    }) {
                        return s.finds_cold(s.span(*name), |s| {
                            crate::matter::scope::Finding::FieldNamedLikeAParameterOfItsRecord {
                                name: s.named_at(*name),
                            }
                        });
                    }
                }
            }
            let (params, ty) =
                s.before_in_scope(&[rd.name], crate::matter::scope::OwnPart::Header, |s| {
                    Ok((s.telescope(&rd.params)?, s.scoped(|s| s.term(rd.ty))?))
                })?;
            let head = grp!(s).record_head(params, ty);
            // each field's type binds the earlier fields; the record itself is not in scope
            // (records are not recursive); fixities among the fields hold for the body
            s.frames.push(
                Frame {
                    locals_base: s.locals.len(),
                    module: None,
                    ..Frame::default()
                },
                &mut s.ops,
            );
            for fl in &rd.fields.items {
                if let cst::FieldDecl::Fixity(f) = fl
                    && let Err(e) = s.add_fixity(f)
                {
                    s.frames.pop(&mut s.ops);
                    return Err(e);
                }
            }
            s.hidden.push(s.text(rd.name).to_string(), Hidden::Fields);
            let r = (|| {
                let base = s.locals.len();
                let frame = s.frames.len() - 1;
                let (mut fields, mut words) = (Vec::new(), None);
                let all: Vec<_> = (rd.fields.items.iter())
                    .filter_map(|f| match f {
                        cst::FieldDecl::Field {
                            name,
                            alias,
                            ty,
                            opened,
                            ..
                        } => {
                            let list = opened.as_ref().and_then(|o| o.list.as_ref());
                            Some((alias.map_or(*name, |(_, name)| name), *ty, list))
                        }
                        _ => None,
                    })
                    .collect();
                for f in &rd.fields.items {
                    if let cst::FieldDecl::Field {
                        opened,
                        public,
                        name,
                        alias,
                        ty,
                        ..
                    } = f
                    {
                        let t = s.term(*ty)?;
                        s.check_usable(*name)?;
                        s.record_binding(*name, ResKind::Field);
                        let x = match alias {
                            Some((_, binder)) => {
                                s.labels_before_as.push((*name, *binder));
                                s.bind_tok(*binder, LocalKind::Term)?
                            }
                            // the binding occurrence was recorded as Field; bind without a second row, with
                            // the field-block fixity (if any) in force for the later fields
                            None => {
                                s.check_no_name_part(*name)?;
                                let (text, at) = (Some(s.text(*name)), s.span(*name));
                                let x = s.push_local(text, *name, at, LocalKind::Term, false);
                                s.locals.last_takes_fixity();
                                x
                            }
                        };
                        let fixity = s.frames.fixity(frame, s.text(*name));
                        let label = crate::names::NameRef::of_name_tok(*name);
                        grp!(s).field_decl_as(label, x, t, fixity);
                        if public.is_none() {
                            grp!(s).last_field_is_private();
                        }
                        if let Some(line) = opened {
                            let below = (&all[fields.len() + 1..], &mut words);
                            let line = (line, *name, public.is_some());
                            s.field_open(admit, line, (rd.name, &head), below)?;
                        }
                        fields.push(*name);
                    }
                }
                s.check_distinct(base, &crate::matter::scope::BindsTogether::Record)?;
                let mut labels: TextSet<&str> = TextSet::default();
                if let Some(twice) = fields.iter().find(|f| !labels.insert(s.text(**f))) {
                    return s.finds_cold(s.span(*twice), |s| {
                        crate::matter::scope::Finding::FieldStandsTwiceInARecordType {
                            field: s.named_at(*twice),
                        }
                    });
                }
                let mut ffx: Vec<(&String, &(Fixity, TokIx))> =
                    s.frames.last().expect("frame").fixities.sorted().collect();
                ffx.sort_by_key(|(_, (_, t))| *t);
                for (name, (_, tok)) in ffx {
                    // (a listed name may have its line; what `*` brings has the fixity that it came with)
                    let opened = s.toks.generated(*tok).is_some()
                        || grp!(s).lists(|listed| s.toks.text(s.src, listed) == name);
                    if !opened && !fields.iter().any(|f| s.text(*f) == name) {
                        return s.finds_cold(s.span(*tok), |_| {
                            crate::matter::scope::Finding::FixityOfNoFieldOfTheRecord {
                                name: Self::name_spelling(name),
                            }
                        });
                    }
                }
                Ok(())
            })();
            s.names_may_be_lent = None;
            if r.is_err() {
                s.uses.unread.set(true);
            }
            s.hidden.truncate(s.hidden.len() - 1);
            let fields_base = s.frames.last().expect("frame").locals_base;
            s.frames.pop(&mut s.ops);
            // (the fields were bound for one another's types only)
            s.truncate_locals(fields_base);
            r?;
            // the record's own fixity (if its name is an operator) lives in the enclosing block;
            // the fields' went in with the fields above (an `open` gives them to its names)
            s.file_fixities(&[rd.name]);
            Ok(head)
        });
        let g = self.end_group(outer);
        let r = r.map(|head| {
            assert_eq!(
                g.raw_levels(),
                self.levels.as_slice(),
                "a group's level names are not the ones in scope where it closes"
            );
            Self::closed(g.record_under(crate::names::NameRef::of_name_tok(rd.name), head))
        });
        self.levels.truncate(levels_base);
        r
    }

    /// A `mutual` block: its signatures, sorts and (as they are reached) constructors are visible
    /// to every member as `Head::Sibling`; nothing in it is admitted until the whole block is.
    pub(super) fn mutual(&mut self, decls: &'a [DeclId], admit: &mut dyn Admit) -> SResult<Scoped> {
        let cst = self.cst;
        let pend = self.pending.len();
        for &d in decls {
            let (_, inner) = self.unwrap_private(d);
            match cst.decl(inner) {
                cst::Decl::Sig { name, .. } => {
                    self.check_fresh_definition(*name)?;
                    self.push_pending(*name, ResKind::Def);
                }
                cst::Decl::Data(dd) => {
                    self.check_fresh(dd.name, false)?;
                    self.push_pending(dd.name, ResKind::Sort);
                    // its constructors too: every member sees all of the block's constructors
                    for c in &dd.cons.items {
                        if let cst::ConDecl::Con { names, .. } = c {
                            for &n in names {
                                self.check_fresh(n, true)?;
                                if self.lookup_pending(self.text(n)).is_some() {
                                    return self.finds_cold(self.span(n), |s| {
                                        crate::matter::scope::Finding::DeclaredTwiceInAMutualBlock {
                                            constructor: s.named_at(n),
                                        }
                                    });
                                }
                                self.push_pending(n, ResKind::Con);
                            }
                        }
                    }
                }
                cst::Decl::Mod { .. } => {
                    unreachable!("the parser takes it in the file's header only")
                }
                cst::Decl::Use(u) => {
                    return self.finds_cold(self.span(u.kw), |_| {
                        crate::matter::scope::Finding::NotForAMutualBlock {
                            what: crate::matter::scope::NotInAMutualBlock::Use,
                        }
                    });
                }
                cst::Decl::Open(o) => {
                    return self.finds_cold(self.span(o.kw), |_| {
                        crate::matter::scope::Finding::NotForAMutualBlock {
                            what: crate::matter::scope::NotInAMutualBlock::Open,
                        }
                    });
                }
                cst::Decl::Ruleset { kw, .. } => {
                    return self.finds_cold(self.span(*kw), |_| {
                        crate::matter::scope::Finding::NotForAMutualBlock {
                            what: crate::matter::scope::NotInAMutualBlock::Ruleset,
                        }
                    });
                }
                cst::Decl::Bundle { kw, .. } => {
                    return self.finds_cold(self.span(*kw), |_| {
                        crate::matter::scope::Finding::NotForAMutualBlock {
                            what: crate::matter::scope::NotInAMutualBlock::Bundle,
                        }
                    });
                }
                cst::Decl::Record(rd) => {
                    return self.finds_cold(self.span(rd.kw), |_| {
                        crate::matter::scope::Finding::NotForAMutualBlock {
                            what: crate::matter::scope::NotInAMutualBlock::Record,
                        }
                    });
                }
                cst::Decl::Mutual(b) => {
                    return self.finds_cold(self.span(b.kw), |_| {
                        crate::matter::scope::Finding::NotForAMutualBlock {
                            what: crate::matter::scope::NotInAMutualBlock::Mutual,
                        }
                    });
                }
                cst::Decl::Module { kw, .. } => {
                    return self.finds_cold(self.span(*kw), |_| {
                        crate::matter::scope::Finding::NotForAMutualBlock {
                            what: crate::matter::scope::NotInAMutualBlock::Module,
                        }
                    });
                }
                _ => {}
            }
        }
        struct Defer<'s>(&'s mut dyn Admit);
        impl Admit for Defer<'_> {
            fn fields_ahead(
                &mut self,
                toks: Toks<'_>,
                globals: &mut GlobalTable,
                so_far: &Scoped,
            ) -> Option<FieldsOpened> {
                self.0.fields_ahead(toks, globals, so_far)
            }

            fn admit(
                &mut self,
                _: Toks<'_>,
                _: &mut GlobalTable,
                _: &Scoped,
            ) -> Result<Vec<(TokIx, GlobalId)>, ScopeError> {
                Ok(Vec::new())
            }
        }
        let was = std::mem::replace(&mut self.in_mutual, true);
        let members = (|| -> SResult<Vec<Scoped>> {
            for &d in decls {
                self.collect_fixities_in(d, Some(pend))?;
            }
            self.block_members(decls, &mut Defer(admit))
        })();
        self.in_mutual = was;
        self.truncate_pending(pend);
        let members = members?;
        // each member carries its own fixities and module blocks; the wrapper has none of its own
        let names = self.level_names(None, true);
        let entry = self.builder.entry();
        let members = (members.into_iter())
            .map(|m| crate::session::entry::Built::from_builder(m, Some(entry.clone())))
            .collect();
        let wrapper = crate::build::mutual(&names, members, false).expect(
            "the members of one block were given the same module blocks, and none is a block",
        );
        Ok(wrapper.into_scoped())
    }

    /// `block` without the freshness checks that `mutual` already made for its signatures/sorts
    /// and without re-collecting fixities that `mutual` already validated and collected.
    fn block_members(
        &mut self,
        decls: &'a [DeclId],
        admit: &mut dyn Admit,
    ) -> SResult<Vec<Scoped>> {
        let was = std::mem::replace(&mut self.skip_fresh, true);
        let r = self.block_decls(decls, admit, false);
        self.skip_fresh = was;
        r
    }
}
