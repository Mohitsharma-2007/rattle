// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The surface language as a language-server front end (`antt_ide::FrontEnd`; `docs/tooling.md`,
//! "One server, two front doors"). Coloring and navigation come from what the session knows
//! *before elaboration* — the resolution table and the declared signatures (spec §3.3:
//! "available after phase 4 even when elaboration fails") — so they survive a declaration that
//! does not check; hover shows the declaration's signature, or a binder's annotation, *as
//! written*, and beneath it the elaborated type of the name at that use where elaboration
//! reached it (the type under the current substitution); diagnostics are every rejected
//! declaration's located errors and every hole's goal. A host that embeds antt gets the same analysis
//! under its own resolver, plug-ins and options ([`Surface::with_resolver`], [`Surface::under`]). Not yet: which candidate an overloaded
//! constructor name means (every candidate is offered until then).

mod helper;
mod normal;
mod recovery;
mod refine;
mod shown;
mod solve;
mod split;

pub use helper::Helper;
pub use normal::NormalForm;
pub use shown::{ItemShown, Member, NameShown};
pub use solve::Constraints;
pub(crate) use solve::is_whole;
pub use split::Edit;

use crate::hash::{Map, Set};

use antt_ide::{Analysis, DefSite, Diagnostic, FrontEnd, Hover, Severity, Token, TokenKind};

use crate::ast::GlobalId;
use crate::cst::{self, Cst, Expr, Item};
use crate::elab::{KernelRef, Named, Run};
use crate::scope::{FileId, LeadsTo, LocalKind, ResKind, Resolution, Site};
use crate::session::{self, one_line};
use crate::span::Span;
use crate::token::{Rw, TokIx, TokKind, Tokens};

/// The surface front end. Claims `.antt` files that are not the core format's (`.core.antt`) —
/// the complement of what `antt_text::ide` claims, so the order the binary asks in does not
/// matter.
pub struct Surface {
    /// the options of every analysis
    options: session::CheckOptions,
    /// [`Surface::with_resolver`]; `None`: project files say
    resolver: Option<Box<ResolverFor>>,
    /// [`Surface::with_enablers`]; `None`: `antt`'s words, or under a resolver those that name no flag and no file
    enablers: Option<session::Enablers>,
    /// [`Surface::keeping_the_session`]
    keeps: bool,
    /// [`Surface::asked_at`]
    at: Option<Span>,
    /// [`Surface::holding`]
    held: Option<std::rc::Rc<session::Held>>,
}

/// Which module the text at a path is, and how it finds its imports, as a host says it ([`Surface::with_resolver`]): the
/// module's dotted name and the resolver for a session that checks it, plug-ins and all
/// ([`crate::plugin::WithPlugins`]). An `Err` says why the text is no module, and then nothing of it is checked. It has the
/// shape of [`session::resolver_for`], which answers from project files. The second argument is the budget of the thread
/// that asks.
pub type ResolverFor = dyn Fn(
    &std::path::Path,
    antt_terms::StackBudget,
) -> Result<(String, Box<session::Resolve<'static>>), String>;

/// Whether `path` names a file in the surface language: what [`Surface`] claims, for a caller that has
/// no front end in hand. It reads the name alone.
pub fn is_surface(path: &str) -> bool {
    path.ends_with(".antt") && !path.ends_with(".core.antt")
}

impl Surface {
    /// The front end for a server or command running on a thread whose stack budget is `stack`
    /// (`antt_terms::with_large_stack` hands it over): a declaration that recurses deeper than
    /// it is reported as rejected (`ResourceLimit`) instead of overflowing the stack.
    pub fn on_stack(stack: antt_terms::StackBudget) -> Surface {
        let arena = antt_terms::syntax::ArenaCapacity::for_this_process();
        let limits = antt_terms::store::Limits::on(stack).with_arena(arena);
        Surface::under(session::CheckOptions::under(limits))
    }

    /// For a host: analyses check a text under the options of the host's own check (cache, limits, form of goals, `allow_holes`). The stack budget must be
    /// that of the thread that analyzes. An analysis records types, takes mounted interfaces as they are, carries nothing, tells no listener, and only
    /// counts the holes of imports.
    pub fn under(options: session::CheckOptions) -> Surface {
        // (every field is named: whoever adds one says whose it is)
        let options = session::CheckOptions {
            record_info: true,
            for_a_report: false,
            interfaces: crate::interface::Taken::Mounted,
            carry: None,
            session_wanted: false,
            shows_goals: |_, _| false,
            lists_tactics: |_| false,
            progress: None,
            places: None,
            computed_types: false,
            normal_form_of: None,
            folds: options.folds,
            implicits_shown: options.implicits_shown,
            no_advice: false,
            heads: options.heads,
            parts_of_the_goal: options.parts_of_the_goal,
            whole_types: options.whole_types,
            types_within: options.types_within,
            limits: options.limits,
            allow_holes: options.allow_holes,
            natives: options.natives,
            kernel: options.kernel,
            axioms: options.axioms,
            cache: options.cache,
            cache_below: options.cache_below,
            passes: options.passes,
            item_encoder: options.item_encoder,
            by_statement: options.by_statement,
            keeps_records: options.keeps_records,
            keeps_files: |_| true,
        };
        Surface {
            options,
            resolver: None,
            enablers: None,
            keeps: false,
            at: None,
            held: None,
        }
    }

    /// This front end checking in `held`'s session, where project files say which module a text is.
    pub fn holding(self, held: std::rc::Rc<session::Held>) -> Surface {
        let held = Some(held);
        Surface { held, ..self }
    }

    /// This front end checking as `antt check --allow-holes` does: a definition with a hole or a refused body mostly stands by its signature, so
    /// what uses it is analyzed too. antt's own commands ask for it.
    pub fn past_holes(mut self) -> Surface {
        self.options.allow_holes = true;
        self
    }

    /// This front end for a host that embeds antt and finds modules in its own way: `resolver` is asked at each analysis,
    /// and at each [`FrontEnd::format`], which module the text is, and no project file is. The path is whatever the host's caller hands to
    /// [`FrontEnd::analyze`], and antt passes it on unread: it need not name a file. The analysis is the one that
    /// `antt tokens`, `antt info` and `antt lsp` answer from (they add [`Surface::past_holes`]), made by the same code, with these differences.
    /// A name declared in a plug-in's module is placed where its plug-in says ([`crate::plugin::Plugin::place`]); where that is nowhere, an
    /// item of a module that the plug-in fills is given by its module and its whole name ([`DefSite::Built`]).
    /// [`Analysis::changed_files`] names the imported modules that are files, and neither a project file nor a plug-in's
    /// module: whether what those rest on still stands is the host's to know. [`FrontEnd::format`] has the
    /// resolver's plug-ins format their own syntax.
    pub fn with_resolver(self, resolver: Box<ResolverFor>) -> Surface {
        Surface {
            resolver: Some(resolver),
            ..self
        }
    }

    /// This front end for a program that reads the types as data (`antt tokens`): a hover's type is printed whole,
    /// within [`crate::report::DATA_CAP`], [`crate::report::DATA_ROOM`] and `limit` bytes a type, if the caller sets
    /// one (`antt tokens --type-limit`), where a person's display stops at its cap.
    pub fn with_whole_types(mut self, limit: Option<usize>) -> Surface {
        let room = crate::report::DATA_ROOM;
        self.options.whole_types = Some(crate::report::WholeTypes { room, limit });
        self
    }

    /// This front end with `antt info --step-limit N`'s limit; `None`: the limit stays.
    pub fn with_step_limit(mut self, max_steps: Option<u64>) -> Surface {
        let limits = self.options.limits;
        self.options.limits = max_steps.map_or(limits, |n| limits.with_max_steps(n));
        self
    }

    /// This front end checking over `cache`, as `antt check` does: a file's imports are loaded from
    /// their checked artifacts where those are still valid, and an
    /// import that is elaborated is cached. The file itself is elaborated, but under [`Surface::types_within`] and in [`Surface::normal_form`].
    pub fn with_cache(mut self, cache: Option<session::Cache>) -> Surface {
        self.options.cache = cache;
        self
    }

    /// This front end with the native extensions that `antt info` or `antt tokens --allow-native-ext EXT,…` names. The
    /// language server names none, and hands over the empty set of its registry: each document's project file says
    /// which extensions are enabled for it ([`session::natives_of`]).
    pub fn with_natives(mut self, natives: antt_terms::native::NativeSet) -> Surface {
        self.options.natives = natives;
        self
    }

    /// This front end with [`session::CheckOptions::kernel`].
    pub fn with_kernel(mut self, kernel: Option<session::kernel::Given>) -> Surface {
        self.options.kernel = kernel;
        self
    }

    /// This front end accepting `axioms` ([`session::CheckOptions::axioms`]). Without this, those that each document's project file names.
    pub fn with_axioms(mut self, axioms: session::AcceptedAxioms) -> Surface {
        self.options.axioms = axioms;
        self
    }

    /// This front end saying in `by`'s words who enabled a native extension, in the note of kind `NativeCode` at the top of a text. For
    /// a host, whose user may have no flag `--allow-native-ext` and no project file to look into. Without this the words are
    /// `antt`'s ([`session::Enablers::of_antt`]), also for a host that hands over no resolver; under a host's resolver
    /// ([`Surface::with_resolver`]) they are words that name no flag and no file ([`session::Enablers::of_a_host`]).
    pub fn with_enablers(self, by: session::Enablers) -> Surface {
        Surface {
            enablers: Some(by),
            ..self
        }
    }

    /// Analyses keep their session, so that [`SurfaceAnalysis::names_shown`] and its neighbors can answer. Such an analysis holds the session's memory until it
    /// is dropped. Use it on the thread that made it.
    pub fn keeping_the_session(self) -> Surface {
        Surface {
            keeps: true,
            ..self
        }
    }

    /// Later analyses record types only for what lies inside `within`, in a declaration, with their computed forms ([`SurfaceAnalysis::computed_type`]). Declarations that it does not touch are read from and
    /// written to the cache's records, as in a check: they have goals and errors, but no parts at holes, and their projections and labels lead nowhere. An empty stretch has none. `None`: all types.
    pub fn types_within(&mut self, within: Option<antt_ide::Span>) {
        self.options.types_within = within.map(|it| Span::new(it.start as usize, it.end as usize));
    }

    /// Later analyses are for a question about this place alone. Unless it lies in a block's header or a line that gives terms, the declarations that it does not touch have no types, and come from the cache's records where they can.
    pub fn asked_at(&mut self, at: Option<antt_ide::Span>) {
        self.at = at.map(|it| Span::new(it.start as usize, it.end as usize));
    }

    /// Whether later answers show implicit arguments ([`session::CheckOptions::implicits_shown`]).
    pub fn show_implicits(&mut self, yes: bool) {
        self.options.implicits_shown = yes;
    }

    /// Checks `text` with `edit` made, as an analysis does. `Err`: what the edit wrote does not parse, or the check could not start or finish.
    fn check(&self, text: (&str, &str), edit: &Edit) -> Result<session::Checked, String> {
        self.check_with(text, &mut vec![edit.clone()], self.options.allow_holes)
    }

    /// As [`Self::check`], and `Err` if the check refuses the edit of the hole with these `goals`, or leaves something open ([`split::left_open`]).
    fn accepted(
        &self,
        text: (&str, &str),
        (edit, goals): (&Edit, &[crate::report::Goal]),
    ) -> Result<session::Checked, String> {
        let checked = self.check(text, edit)?;
        match edit.refused(&checked) {
            Some(refusal) => Err(crate::report::abridged(&refusal.words())),
            None => split::left_open(&edit.written(), goals, &checked).map_or(Ok(checked), Err),
        }
    }

    /// [`Self::check`] with several `edits`, sorted and disjoint. An edit that does not parse in its place is removed; `Err` if none is left.
    fn check_with(
        &self,
        text: (&str, &str),
        edits: &mut Vec<Edit>,
        allow_holes: bool,
    ) -> Result<session::Checked, String> {
        self.check_under(text, edits, |opts| session::CheckOptions {
            allow_holes,
            ..opts
        })
    }

    /// [`Self::check_with`], under the options that `change` makes of [`Self::check`]'s.
    fn check_under(
        &self,
        (path, before): (&str, &str),
        edits: &mut Vec<Edit>,
        change: impl FnOnce(session::CheckOptions) -> session::CheckOptions,
    ) -> Result<session::Checked, String> {
        let (limits, resolver) = (self.options.limits, self.resolver.as_deref());
        let (project, found) = located(path.as_ref(), limits.stack, resolver);
        let (text, mended) = loop {
            let (text, written) = split::with_edits(before, edits);
            let mended = mended(&text, &found, limits.stack);
            let aside = || mended.iter().flat_map(|it| &it.aside).map(|it| it.span);
            let mut parses = (written.iter())
                .map(|new| !aside().any(|it| it.start <= new.end && new.start <= it.end));
            let had = edits.len();
            edits.retain(|_| parses.next() == Some(true));
            if edits.len() == had {
                break (text, mended);
            }
            if edits.is_empty() {
                return Err(WOULD_NOT_PARSE.to_owned());
            }
        };
        let text = mended.as_ref().map_or(&*text, |it| &it.text);
        let checked = antt_terms::store::catch_resource_limit(|| {
            // (a stretch past the end: no types, so every group goes as in a check)
            let types_within = (self.options.types_within).map(|_| Span::at(text.len() + 1));
            let opts = change(session::CheckOptions {
                types_within,
                implicits_shown: false,
                ..self.options.clone()
            });
            match found {
                Ok((module, mut found)) => {
                    let (text, held) = ((path.as_ref(), text), self.held.as_deref());
                    let asked = (opts, false, crate::elab::Gather::Nothing);
                    checked_in(
                        held.zip(project.as_ref()),
                        text,
                        (&module, &mut *found),
                        asked,
                    )
                }
                no_module @ Err(_) => session::try_check_found(text, no_module, opts),
            }
        });
        (checked.map_err(|limit| antt_text::analysis_stopped(&limit, limits.arena_capacity())))?
            .map_err(|refused| refused.to_string())
    }

    /// [`FrontEnd::analyze`] with its own type, which has [`SurfaceAnalysis::goals`].
    pub fn analysis(&self, path: &str, text: &str) -> SurfaceAnalysis {
        analyze_in(
            std::path::Path::new(path),
            text,
            self.options.clone(),
            (self.resolver.as_deref(), self.held.as_deref()),
            (
                self.enablers.as_ref(),
                self.keeps,
                self.at.map(|at| (at, true)),
            ),
        )
    }
}

const NO_HOLE: &str =
    "there's no hole here, or antt stopped at an error in this declaration. Fix that error first";

const WOULD_NOT_PARSE: &str = "antt can't make this edit because the result wouldn't parse";
const IN_A_PROBE: &str = "this hole is inside `{! … !}`. Remove the outer `{!` and `!}` first";
const A_COMMENT: &str = "a comment in this hole would be lost. Move it first";

/// The trimmed text between `{!` and `!}`; empty for any other hole.
fn in_the_hole(text: &str, hole: Span) -> &str {
    let inside = (hole.text(text).strip_prefix("{!")).and_then(|it| it.strip_suffix("!}"));
    inside.unwrap_or_default().trim()
}

/// The one file of an editor analysis.
const FILE: FileId = FileId(0);

impl FrontEnd for Surface {
    fn name(&self) -> &str {
        "surface"
    }
    fn handles(&self, path: &str, text: &str) -> bool {
        let _ = text;
        is_surface(path)
    }
    fn analyze(&self, path: &str, text: &str) -> Box<dyn Analysis> {
        Box::new(self.analysis(path, text))
    }
    fn analyze_near(&self, path: &str, text: &str, at: u32, asked: bool) -> Box<dyn Analysis> {
        // (right behind a word, the word is meant)
        let behind = (text.as_bytes().get(at as usize)).is_none_or(u8::is_ascii_whitespace);
        let at = at.saturating_sub(behind.into());
        let (at, resolver) = (
            Some((Span::at(at as usize), asked)),
            (self.resolver.as_deref(), self.held.as_deref()),
        );
        let how = (self.enablers.as_ref(), self.keeps, at);
        let opts = self.options.clone();
        Box::new(analyze_in(path.as_ref(), text, opts, resolver, how))
    }
    fn format(&self, path: &str, text: &str) -> Result<Option<String>, String> {
        // (a text that is no module is formatted with no plug-in)
        let (natives, stack) = (self.options.natives, self.options.limits.stack);
        let path = std::path::Path::new(path);
        let found = (self.resolver.as_ref()).and_then(|resolver| resolver(path, stack).ok());
        let (plugins, brought) = match found {
            Some((module, mut resolve)) => (
                resolve.plugins(),
                session::operators::brought(&module, text, &mut *resolve, natives, stack),
            ),
            None => (
                Default::default(),
                session::operators::of_file(path, text, natives, stack),
            ),
        };
        let width = crate::fmt::WIDTH;
        match crate::fmt::format_among(text, stack, &plugins, &brought?, width) {
            Ok(formatted) => Ok(Some(formatted)),
            Err(_) if crate::parse_file_with(text, stack, &plugins).is_err() => Ok(None),
            Err(refusal) => Err(refusal.render(text)),
        }
    }
}

/// Everything precomputed from one check of the file, as [`session::try_check_with`] makes it; the answers are plain data, unless the session is kept.
pub struct SurfaceAnalysis {
    tokens: Vec<Token>,
    /// the text whose types were recorded, if not all were
    typed: Option<Span>,
    /// then, all the places that have types
    untyped: Vec<Span>,
    /// [`Analysis::is_long_again`], for an edit and for a question
    long: [bool; 2],
    /// the files of the modules the analyzed file imports, by the file id their sites carry (a
    /// module read from no file has no entry, nor has a plug-in's)
    files: Map<crate::scope::FileId, String>,
    /// for each site in a plug-in's module that an answer may name and that has a place: the file and the place in it, as
    /// the plug-in said ([`crate::plugin::Plugin::place`])
    placed: Map<Site, (String, antt_ide::Span)>,
    /// the name of each module that its plug-in fills with groups, by the file id that its sites carry. No text declares such a
    /// module's items, and several of them may be declared at one site
    built_modules: Map<FileId, String>,
    /// of each item of such a module that an answer may name: its whole name, and what hover shows as declared
    built_items: Map<GlobalId, BuiltItem>,
    /// the name and the text of each enabled native extension's module, by the file id that its sites carry
    native_texts: Map<crate::scope::FileId, (&'static str, &'static str)>,
    /// the resolution table, by occurrence, with the elaborator's rows for the projections `.f` and for the labels of record terms
    refs: Vec<Resolution>,
    /// the occurrences of those projections
    projections: Set<Span>,
    /// the name on each `mod` line, and where its child lies ([`children_of`])
    children: Vec<(Span, Option<DefSite>)>,
    /// the globs of the header that were read, in the text's order
    globs: Vec<GlobSeen>,
    /// [`session::Checked::names_of_the_header`]
    names_of_the_header: Vec<(String, TokenKind)>,
    /// [`Self::computed_type`]
    computed: Vec<(Span, String)>,
    /// each name that the text binds
    bound: Vec<Bound>,
    blocks: Vec<Block>,
    /// what the lines of named blocks bring by name, each behind its block's path
    by_lines: Vec<(String, Resolution)>,
    /// what was put aside since it does not parse
    aside: Vec<Span>,
    /// the clauses, and the cases of each `elim`
    sides: Vec<Sides>,
    kept: Option<Box<shown::Kept>>,
    /// what hovering a name bound at this site shows: a declared name's signature or an
    /// annotated binder's annotation, as written
    shown: Map<Site, String>,
    /// the elaborated type of the name at this occurrence, in its context, where elaboration
    /// reached it
    types: Map<Span, Printed>,
    /// of a name that heads an application: its type at that use
    uses: Map<Span, Printed>,
    /// each `_` that binds something whose type `types` has
    blanks: Set<Span>,
    /// the info tree, flattened (spec §7.3): every elaborated node's type by span, sorted by
    /// (start, end) — the smallest enclosing span answers a hover anywhere
    nodes: Vec<(Span, Printed)>,
    /// [`smallest_nodes`] of `nodes`, made at the first question that needs it
    smallest: Stretches,
    /// matching parentheses of the text (open offset, close offset), outside comments, by either
    /// offset: a parenthesis hovers as the term it encloses (the syntax tree keeps no node for it)
    parens: Map<u32, (u32, u32)>,
    diagnostics: Vec<Diagnostic>,
    /// why the analysis could not begin or could not go on ([`Analysis::refused`])
    refused: Option<String>,
    /// each hole's span with its goals (several when it was elaborated in several branches of a
    /// disjunction and reads differently in each), sorted by (start, end): what hovering the hole shows
    goals: Vec<(Span, Vec<crate::report::Goal>)>,
    /// [`smallest_nodes`] of `goals`, made at the first question
    smallest_goal: Stretches,
    /// the caller's own bound on a type's text, if it set one ([`crate::report::WholeTypes::limit`])
    type_limit: Option<usize>,
    /// the imported modules' sources as read, each with where this file imports it
    /// ([`Analysis::changed_files`])
    read: Vec<(ReadText, Option<antt_ide::Span>)>,
    /// the interface files that antt wrote, each with its sum
    interfaces: Vec<(std::path::PathBuf, String)>,
    /// what the project file said of this file ([`Analysis::changed_files`]); `None`: a host said which module it is, and
    /// no project file was asked ([`Surface::with_resolver`])
    project: Option<Located>,
    /// [`Analysis::caught`]: what the check caught ([`session::Checked::all_caught`]). This is the road on which types are recorded for
    /// the editor, so a panic in the run that records them is heard here
    caught: Vec<antt_ide::Caught>,
}

/// A module's source as an analysis read it.
struct ReadText {
    /// the module's name
    name: String,
    path: std::path::PathBuf,
    /// `artifact::sha256` of the text
    hash: String,
}

impl ReadText {
    /// Read once per poll even when size and timestamps match. Different analyses may have read different versions.
    fn changed(&self, poll: &mut antt_ide::FilePoll) -> bool {
        let key = self.path.as_os_str();
        if let Some(hash) = poll.sha256.get(key) {
            return *hash != self.hash;
        }
        // (a read of a FIFO would wait for ever)
        if !self.path.is_file() {
            return true;
        }
        let Ok(bytes) = std::fs::read(&self.path) else {
            return true;
        };
        let hash = crate::artifact::sha256(&bytes);
        let changed = hash != self.hash;
        poll.sha256.insert(key.to_owned(), hash);
        changed
    }
}

/// What the project file says of a file. An analysis of the file takes nothing else from project files.
struct Located {
    /// the analyzed file
    file: std::path::PathBuf,
    /// less the keys that antt does not read, which change no analysis
    said: session::Located,
    /// where the analysis looked for modules' files
    looked: crate::project::Looked,
}

/// [`Located::said`]
pub(crate) fn said_of(file: &std::path::Path) -> session::Located {
    let mut said = crate::project::Project::locate(file);
    if let Ok(Some(project)) = &mut said {
        project.unread.clear();
    }
    said
}

impl Located {
    fn ask(file: &std::path::Path) -> Located {
        let said = said_of(file);
        let (file, looked) = (file.to_path_buf(), crate::project::Looked::noted());
        Located { file, said, looked }
    }

    /// `Some` when the answer is another now: the project file found now, else the one found then.
    /// It asks anew at each call. The answer turns on which project files exist and on more than one of them, so
    /// a hash of one file's bytes would not do.
    fn changed(&self) -> Option<antt_ide::ReadFile> {
        let now = Located::ask(&self.file);
        let path = |l: &Located| Some(l.said.as_ref().ok()?.as_ref()?.file.display().to_string());
        (now.said != self.said).then(|| antt_ide::ReadFile::Project {
            path: path(&now).or_else(|| path(self)),
        })
    }
}

/// An item of a module that its plug-in fills with groups.
struct BuiltItem {
    /// [`DefSite::Built`]'s
    name: String,
    /// `(Module) name : T`, from the item as it was admitted, and the bound that stopped the text, if one did
    /// ([`session::declared_as_admitted`]). `None` for what the kernel holds nothing of: an item that was not admitted, a tactic, a set
    /// of lemmas
    declared: Option<(String, Option<antt_ide::Cut>)>,
}

fn cut_by(by: crate::report::CutBy) -> antt_ide::Cut {
    match by {
        crate::report::CutBy::Display => antt_ide::Cut::Display,
        crate::report::CutBy::Type => antt_ide::Cut::Type,
        crate::report::CutBy::Answer => antt_ide::Cut::Answer,
        crate::report::CutBy::Caller => antt_ide::Cut::Caller,
    }
}

/// A glob of the header that was read: where it stands, the names that it brought and those of the file's leaves that it joined ([`names_brought`]).
struct GlobSeen {
    at: Span,
    /// where the `*` of `from a.b use *` stands
    star: Option<u32>,
    brought: Vec<NameBrought>,
    joined: Vec<NameBrought>,
}

/// A clause, or a case of an `elim`.
struct Sides {
    /// where its left side begins
    left: u32,
    right: Span,
    of: SidesOf,
}

#[derive(Clone, Copy, PartialEq)]
enum SidesOf {
    Clause,
    ClauseWithWhere,
    Case,
}

fn sides(toks: &Tokens, cst: &Cst) -> Vec<Sides> {
    let one = |left, right, of| Sides {
        left: cst.expr_span(toks, left).start,
        right: cst.expr_span(toks, right),
        of,
    };
    let clauses = cst.decls.iter().filter_map(|d| match d {
        cst::Decl::Def { lhs, body, wh, .. } => Some(match wh {
            Some(_) => one(*lhs, *body, SidesOf::ClauseWithWhere),
            None => one(*lhs, *body, SidesOf::Clause),
        }),
        _ => None,
    });
    let items = cst.exprs().iter().flat_map(|e| match e {
        Expr::Seq(items) => &items[..],
        _ => &[],
    });
    let cases = items.flat_map(|it| match it {
        Item::Elim { cases, .. } => &cases.cases[..],
        _ => &[],
    });
    (clauses.chain(cases.map(|it| one(it.lhs, it.body, SidesOf::Case)))).collect()
}

/// A binder of a term.
struct Scope {
    /// where it writes its names
    names: Span,
    /// where they can be used
    over: Span,
    /// it binds an argument in the type of a signature or of a `let`
    of_a_signature: bool,
}

/// The scopes of the text, sorted by where their names begin.
fn scopes(toks: &Tokens, cst: &Cst) -> Vec<Scope> {
    use cst::{Binder, LamBinder as L, Stmt};
    let declared = cst.decls.iter().filter_map(|d| match d {
        cst::Decl::Sig { ty, .. } => Some(*ty),
        _ => None,
    });
    let mut types = Vec::from_iter(declared);
    let mut all = Vec::new();
    // (the names lie from `first` to `last`, and are in scope from after `until` to `end`)
    let mut one = |(first, last), until, end: u32| {
        let names = toks.span(first).join(toks.span(last));
        let start = toks.span(until).end;
        let (over, of_a_signature) = (Span { start, end }, false);
        all.push(Scope {
            names,
            over,
            of_a_signature,
        });
    };
    let end = |e| cst.expr_span(toks, e).end;
    let last = |e| cst.expr_toks(e).1;
    let of_a_lambda = |it: &L| match it {
        L::Name(it) | L::Underscore(it) => ((*it, *it), *it),
        L::Implicit { open, close, .. }
        | L::Tuple { open, close, .. }
        | L::Record {
            kw: open, close, ..
        } => ((*open, *close), *close),
        L::Annotated {
            open, colon, close, ..
        } => ((*open, *colon), *close),
        L::Typed(it) => ((it.open, it.colon), it.close),
    };
    for (e, id) in cst.exprs().iter().zip((0..).map(cst::ExprId)) {
        match e {
            Expr::Lam { binders, .. } => {
                for (names, until) in binders.iter().map(of_a_lambda) {
                    one(names, until, end(id));
                }
            }
            Expr::Let {
                kw, ty, eq, in_kw, ..
            } => {
                types.extend(ty.map(|it| it.1));
                one((*kw, ty.map_or(*eq, |it| it.0)), *in_kw, end(id));
            }
            Expr::Do(block) => {
                for it in &block.items {
                    match it {
                        Stmt::Bind { binder, val, .. } => {
                            one(of_a_lambda(binder).0, last(*val), end(id));
                        }
                        Stmt::Let {
                            kw, ty, eq, val, ..
                        } => {
                            types.extend(ty.map(|it| it.1));
                            one((*kw, ty.map_or(*eq, |it| it.0)), last(*val), end(id));
                        }
                        Stmt::Expr(_) => {}
                    }
                }
            }
            Expr::Pi { binders, .. } => {
                for it in binders {
                    if let Binder::Typed(it) | Binder::Implicit(it) = it {
                        one((it.open, it.colon), it.close, end(id));
                    }
                }
            }
            Expr::Seq(_) | Expr::Arrow { .. } | Expr::Unfold { .. } => {}
        }
        let Expr::Seq(items) = e else { continue };
        for it in items {
            if let Item::Coe { line, .. } | Item::Com { line, .. } = it {
                one((line.name, line.name), line.dot, end(line.body));
            }
            match it {
                Item::SigmaBinder { binder: it, .. } => one((it.open, it.colon), it.close, end(id)),
                Item::RecTy { fields, close, .. } => {
                    for it in fields {
                        one((it.name, it.eq), last(it.val), toks.span(*close).end);
                    }
                }
                Item::Hcom { tubes, .. } | Item::Com { tubes, .. } => {
                    for it in &tubes.tubes {
                        one((it.name, it.name), it.dot, end(it.body));
                    }
                }
                Item::Elim { cases, .. } => {
                    for it in &cases.cases {
                        one(
                            (cst.expr_toks(it.lhs).0, it.mapsto),
                            it.mapsto,
                            end(it.body),
                        );
                    }
                }
                _ => {}
            }
        }
    }
    all.sort_by_key(|it| it.names.start);
    while let Some(ty) = types.pop() {
        match cst.expr(ty) {
            Expr::Pi { binders, cod, .. } => {
                for open in binders.iter().map(|it| toks.span(cst::binder_toks(it).0)) {
                    if let Ok(at) = all.binary_search_by_key(&open.start, |it| it.names.start) {
                        all[at].of_a_signature = true;
                    }
                }
                types.push(*cod);
            }
            Expr::Arrow { cod, .. } => types.push(*cod),
            Expr::Seq(items) if let [Item::Paren { inner, .. }] = items[..] => types.push(inner),
            _ => {}
        }
    }
    all
}

/// Where a named block stands, its path, `X.Y.`, and whether it is `pub`.
type Block = (std::ops::Range<u32>, String, bool);

/// The nearest of `blocks` around the byte `at`.
fn block_at(blocks: &[Block], at: u32) -> Option<&Block> {
    let around = blocks
        .iter()
        .filter(|it| (it.0.start..=it.0.end).contains(&at));
    around.max_by_key(|it| it.0.start)
}

/// A name that the text binds.
struct Bound {
    name: String,
    kind: TokenKind,
    /// where it is written
    at: u32,
    /// where it is offered: a variable in its scope, a `where` function in its whole item, a declaration to the end of the text
    holds: std::ops::Range<u32>,
    /// of a declaration: the named block in which alone it is offered, `X.Y.`
    within: Box<str>,
    is_a_variable: bool,
    /// a level parameter, or an argument in the type of a signature or of a `let`
    of_a_signature: bool,
}

/// A name that a glob brought or joined ([`antt_ide::Brought`]), with what it leads to.
struct NameBrought {
    name: String,
    kind: TokenKind,
    to: Vec<LeadsTo>,
    unfoldable: bool,
}

/// What a glob brought, or joined, name by name, from the rows that the scope checker noted as it read the glob: in the order of the names' bytes, an item before
/// a module of the same name. What one name leads to (constructors may share one) is sorted by `file`, place and item, as a written name's rows in the resolution
/// table are. A name comes unfoldable if each of its rows does.
fn names_brought<K: Ord>(
    rows: &[crate::scope::Brought],
    file: impl Fn(FileId) -> K,
) -> Vec<NameBrought> {
    let place = |r: &crate::scope::Brought| {
        let (module, at) = (r.kind == ResKind::Module, r.site.span);
        (module, file(r.site.file), at.start, at.end, r.item)
    };
    let mut rows: Vec<_> = (rows.iter())
        .map(|r| (crate::names::shown(&r.spelling), r))
        .collect();
    rows.sort_by(|(a, x), (b, y)| a.cmp(b).then_with(|| place(x).cmp(&place(y))));
    rows.dedup();
    rows.chunk_by(|(a, x), (b, y)| a == b && place(x).0 == place(y).0)
        .map(|same| NameBrought {
            name: same[0].0.to_string(),
            kind: token_kind(same[0].1.kind, false),
            to: (same.iter().map(|&(_, r)| (r.site, r.item)))
                .map(|(site, item)| LeadsTo { site, item })
                .collect(),
            unfoldable: same.iter().all(|(_, r)| r.unfold),
        })
        .collect()
}

/// A type as the elaborator printed it.
#[derive(Clone)]
struct Printed {
    text: String,
    /// where the text names something, in its order: the bytes, and what the name leads to
    names: Vec<(antt_ide::Span, LeadsTo)>,
    /// if the printer stopped at a bound, which: `text` is then the beginning alone, without the printer's marker
    cut: Option<antt_ide::Cut>,
}

/// Analyze `text`, the editor's contents of the file at `path`. Its `import`s resolve through the
/// project file governing `path` (docs/packaging.md §2.2; [`session::try_check_path`]): imported
/// modules are read from disk and checked with it, or loaded from `cache` as
/// [`Surface::with_cache`] says. `stack`: the budget of the current thread ([`Surface::on_stack`]; `UNLIMITED` in
/// tests).
pub fn analyze_path(
    path: &std::path::Path,
    text: &str,
    stack: antt_terms::StackBudget,
    cache: Option<session::Cache>,
) -> SurfaceAnalysis {
    let arena = antt_terms::syntax::ArenaCapacity::for_this_process();
    analyze_path_in(
        path,
        text,
        stack,
        cache,
        arena,
        None,
        None,
        Default::default(),
    )
}

/// [`analyze_path`] on a session whose term arena has the capacity `arena` and whose tasks may
/// take `max_steps` steps (`None`: the default); `whole_types` is [`session::CheckOptions::whole_types`]
/// and `natives` [`session::CheckOptions::natives`].
pub(crate) fn analyze_path_in(
    path: &std::path::Path,
    text: &str,
    stack: antt_terms::StackBudget,
    cache: Option<session::Cache>,
    arena: antt_terms::syntax::ArenaCapacity,
    max_steps: Option<u64>,
    whole_types: Option<crate::report::WholeTypes>,
    natives: antt_terms::native::NativeSet,
) -> SurfaceAnalysis {
    let limits = antt_terms::store::Limits::on(stack).with_arena(arena);
    let surface = Surface::under(session::CheckOptions {
        whole_types,
        ..session::CheckOptions::under(limits)
    });
    let surface = (surface.with_cache(cache).with_natives(natives)).with_step_limit(max_steps);
    analyze_in(
        path,
        text,
        surface.options,
        (None, None),
        (None, false, None),
    )
}

/// Which module the text at `path` is, and what the project file said, if it was asked.
fn located(
    path: &std::path::Path,
    stack: antt_terms::StackBudget,
    resolver: Option<&ResolverFor>,
) -> (Option<Located>, session::Found) {
    match resolver {
        Some(resolver) => {
            let found = resolver(path, stack);
            (
                None,
                found.map_err(|why| session::NoModule::by_a_host(path, why)),
            )
        }
        None => {
            let project = Located::ask(path);
            let found = session::resolver_under(
                path,
                project.said.clone(),
                (stack, &crate::interface::Taken::Mounted),
                project.looked.clone(),
            );
            (Some(project), found)
        }
    }
}

/// The check of `text`, in the session that is held if that serves.
fn checked_in(
    held: Option<(&session::Held, &Located)>,
    text: (&std::path::Path, &str),
    (module, found): (&str, &mut session::Resolve<'_>),
    asked: (session::CheckOptions, bool, crate::elab::Gather),
) -> Result<session::Checked, session::SessionRefused> {
    let by = |(held, at): (&session::Held, &Located)| {
        held.check(text, (module, &mut *found), (&at.said, &at.looked), &asked)
    };
    held.and_then(by).unwrap_or_else(|| match asked {
        (opts, keeps, crate::elab::Gather::Nothing) => {
            session::try_check_with(text, module, found, (opts, keeps))
        }
        (opts, keeps, what) => {
            session::try_check_gathering_by_need(text, module, found, (opts, what, keeps))
        }
    })
}

/// [`recovery::mended`], for a text that is a module.
fn mended(
    text: &str,
    found: &session::Found,
    stack: antt_terms::StackBudget,
) -> Option<recovery::Mended> {
    let plugins = found.as_ref().ok()?.1.plugins();
    recovery::mended(text, &|text| {
        crate::parse_file_with(text, stack, &plugins).map(drop)
    })
}

/// Analyses `text` under `opts`, which are a [`Surface`]'s. `resolver`, if one is given, is asked which module the text is, in place of the
/// project file ([`Surface::with_resolver`]); `enablers` and `keeps` are the [`Surface`]'s. `at`: as for [`FrontEnd::analyze_near`].
fn analyze_in(
    path: &std::path::Path,
    text: &str,
    opts: session::CheckOptions,
    (resolver, held): (Option<&ResolverFor>, Option<&session::Held>),
    (enablers, keeps, at): (Option<&session::Enablers>, bool, Option<(Span, bool)>),
) -> SurfaceAnalysis {
    let (stack, arena) = (opts.limits.stack, opts.limits.arena_capacity());
    let (whole_types, natives) = (opts.whole_types, opts.natives);
    let visible = |s: Span| antt_ide::Span::visible(text, s.start as usize, s.end as usize);
    let (project, found) = located(path, stack, resolver);
    let plugins = (found.as_ref()).map_or_else(|_| Default::default(), |(_, r)| r.plugins());
    let mended = mended(text, &found, stack);
    let written = text;
    let (text, unread, aside) = match &mended {
        Some(it) => (&*it.text, &it.errors[..], &it.aside[..]),
        None => (text, &[][..], &[][..]),
    };
    let put_aside = |start: u32, end: u32| {
        let holds = |it: &Span| it.start <= start && end <= it.end;
        aside.iter().map(|it| it.span).find(holds)
    };
    // (the resolver stays here: when the check is over it is asked where the text's child modules lie)
    let mut resolve = None;
    let near = at.filter(|_| found.is_ok()).and_then(|(at, asked)| {
        let (alone, all) = crate::fillings::groups_at(text, at, stack)?;
        Some((alone.or((!asked).then(|| Span::at(text.len() + 1)))?, all))
    });
    let (typed, untyped) = near.unzip();
    // ONE pass through the kernel yields everything: tokens and name resolution from its scoping,
    // signatures as written from its syntax, and every rejected declaration's errors, every hole's
    // goal and the type of each name at its use from its elaboration (the kernel needs its large
    // stack; the server and `antt info` run on it)
    let checked = match antt_terms::store::catch_resource_limit(|| match found {
        Ok((module, found)) => {
            let found = &mut **resolve.insert(found);
            let what = typed.map_or(Default::default(), crate::elab::Gather::Types);
            let held = held.zip(project.as_ref());
            checked_in(held, (path, text), (&module, found), (opts, keeps, what))
        }
        no_module @ Err(_) => session::try_check_found(text, no_module, opts),
    }) {
        Ok(Ok(checked)) => checked,
        Ok(Err(refused)) => {
            let message = match refused {
                session::SessionRefused::Arena(r) => antt_text::not_analyzed(r.arena, &r.why),
                not_apart @ session::SessionRefused::NotApart(_) => not_apart.to_string(),
            };
            return SurfaceAnalysis::only(text, message, project);
        }
        // (the arena can fill outside any declaration's elaboration, while an import's cache file
        // loads, say: that unwinds past the session, and the file's one answer is why)
        Err(limit) => {
            let message = antt_text::analysis_stopped(&limit, arena);
            return SurfaceAnalysis::only(text, message, project);
        }
    };
    #[cfg(test)]
    (session::hooks::AFTER_THE_CHECK.take().into_iter()).for_each(|it| it());
    // (before the check's answer is taken apart: the imported modules' lists, then the file's own)
    let caught = (checked.all_caught().into_iter())
        .map(|(module, c)| antt_ide::Caught {
            module: module.to_string(),
            declaration: crate::names::shown(&c.declaration).into_owned(),
            during: c.during.name().to_string(),
            what: c.what.clone(),
        })
        .collect();
    let not_accepted = crate::report::axioms_not_accepted_in(&checked);
    let session::Checked {
        info,
        decls,
        stopped,
        modules,
        headers,
        module,
        file,
        toks,
        cst,
        mut resolutions,
        globs,
        names_of_the_header,
        signatures,
        comments,
        table,
        globals,
        unused,
        header_warnings,
        ..
    } = checked;
    // (the one thing that is wanted of the session, which is then let go: its arena and tables are large)
    #[expect(
        clippy::disallowed_methods,
        reason = "read once the check is over, for a line that is shown and for places: nothing that is saved goes by it"
    )]
    let in_force = globals.natives();
    let (enabled, native_texts) = (in_force.names(), session::native_texts(in_force));
    #[expect(
        clippy::disallowed_methods,
        reason = "read when the session is over, for the editor's answers, which no cache record keeps"
    )]
    let declared_at: Map<KernelRef, LeadsTo> = (table.rows())
        .map(|(id, g)| {
            let (mut site, item) = (g.site, Some(id));
            if site.file == file {
                site.file = FILE;
            }
            (g.kernel, LeadsTo { site, item })
        })
        .collect();
    // where an item that a printed type names was declared
    let item_named = |of: KernelRef| match of {
        // (a record's field and a sealed constant are definitions to the kernel, and have rows of their own kinds)
        KernelRef::Def(d) => (declared_at.get(&KernelRef::Def(d)))
            .or_else(|| declared_at.get(&KernelRef::Field(d)))
            .or_else(|| declared_at.get(&KernelRef::Sealed(d)))
            .copied(),
        item => declared_at.get(&item).copied(),
    };
    // the items of modules that plug-ins fill, which have no text to be shown from: what is shown of each that an answer may name
    let built_modules: Map<FileId, String> = (modules.iter())
        .filter(|m| m.plugin.as_ref().is_some_and(|s| s.built.is_some()))
        .map(|m| (m.file, m.name.clone()))
        .collect();
    let in_types = (info.iter().flat_map(|i| &i.names)).filter_map(|n| match n.of {
        Named::Item(item) => item_named(item),
        Named::Variable(_) => None,
    });
    let named = resolutions.iter().map(|r| LeadsTo {
        site: r.site,
        item: r.item,
    });
    // (the numbers of files go by the order of the visit, which a held session keeps from an earlier text)
    let names: Map<FileId, &str> = modules.iter().map(|m| (m.file, &*m.name)).collect();
    let by_name = |it: FileId| (it != FILE, !names.contains_key(&it), names.get(&it), it);
    let mut globs: Vec<GlobSeen> = (globs.iter())
        .map(|glob| GlobSeen {
            at: glob.at,
            star: (text[glob.at.end as usize..]
                .trim_start()
                .strip_prefix("use"))
            .map(|it| (text.len() - it.trim_start().len()) as u32)
            .filter(|at| text[*at as usize..].starts_with('*')),
            brought: names_brought(&glob.brought, by_name),
            joined: names_brought(&glob.joined, by_name),
        })
        .collect();
    globs.sort_by_key(|glob| glob.at.start);
    let brought = || {
        (globs
            .iter()
            .flat_map(|glob| glob.brought.iter().chain(&glob.joined)))
        .flat_map(|n| n.to.iter().copied())
    };
    let mut built_items: Map<GlobalId, BuiltItem> = Map::default();
    // (so that a look at a row whose item was not loaded is noted, and is no panic)
    table.begin_a_run();
    for to in named.chain(brought()).chain(in_types) {
        if let (Some(g), Some(module)) = (to.item, built_modules.get(&to.site.file))
            && !built_items.contains_key(&g)
        {
            let module = table.home.mounts.written(module);
            let declared = session::declared_as_admitted(&globals, &table, g, stack, whole_types)
                .map(|(declared, cut)| (format!("({module}) {declared}"), cut.map(cut_by)));
            let name = session::whole_name_of(&globals, &table, g).to_string();
            built_items.insert(g, BuiltItem { name, declared });
        }
    }
    let globals = keeps.then_some(globals);
    // (a kernel rejection can quote a whole hcom system: abridged for the editor; some refusals
    // name flags the editor's commands lack: the note says what helps)
    let worded = |e: &crate::elab::error::ElabError| {
        let flags = crate::message::antt_syntax::the_commands_flags(&e.message);
        antt_text::with_editor_note(crate::report::abridged(&e.words()) + &flags, arena)
    };
    // the places a message names in prose (the report's `related`, docs/elaborator/s7 §7.2), for
    // the editor to list and link: each with words that make sense read alone
    let places = |related: &[crate::elab::error::Related]| -> Vec<antt_ide::RelatedPlace> {
        let mut out: Vec<antt_ide::RelatedPlace> = Vec::new();
        let mut push = |span: Span, message: String| {
            let p = antt_ide::RelatedPlace {
                span: visible(span),
                message,
            };
            if !out.contains(&p) {
                out.push(p);
            }
        };
        for r in related {
            match r {
                crate::elab::error::Related::Introduced { name, describe, at } => {
                    // (a written `_` and a hole are said to be that; an inferred thing is described)
                    let words = match describe.as_str() {
                        "`_`" => format!("`{name}` is this `_`"),
                        "a hole" => format!("`{name}` is this hole"),
                        _ => format!("`{name}` is {describe}, introduced here"),
                    };
                    push(*at, words);
                }
                crate::elab::error::Related::Decided { placeholder, by } => {
                    push(
                        *placeholder,
                        "this `_` was given the value the message shows".to_owned(),
                    );
                    push(
                        *by,
                        "checking this text decided the value of a `_` the message shows"
                            .to_owned(),
                    );
                }
                crate::elab::error::Related::Clause { at } => {
                    push(*at, "a clause the message names".to_owned());
                }
                crate::elab::error::Related::Pattern { at } => {
                    push(*at, "a pattern the message names".to_owned());
                }
                // (no place in the text)
                crate::elab::error::Related::Abstract { .. }
                | crate::elab::error::Related::Guessed { .. }
                | crate::elab::error::Related::Unlike { .. }
                | crate::elab::error::Related::RefusedAt { .. }
                | crate::elab::error::Related::NotInScope { .. }
                | crate::elab::error::Related::Beneath { .. }
                | crate::elab::error::Related::PartLeft(_) => {}
                // (not shown)
                crate::elab::error::Related::PartOfTheGoal(_)
                | crate::elab::error::Related::HeadOf(_) => {}
            }
        }
        out
    };
    // the syntax errors that were mended, then the error that stopped the file, if any (lexical, layout, parse, a scope error outside any
    // group, the built-in prelude failing)
    let unread = Vec::from_iter(unread.iter().cloned().map(Into::into));
    let mut diagnostics: Vec<Diagnostic> = (unread.iter().chain(&stopped))
        .map(|e| Diagnostic {
            span: visible(e.span),
            severity: Severity::Error,
            kind: e.kind.name(),
            message: worded(e),
            related: Vec::new(),
        })
        .collect();
    // What the analysis trusts beside antt: said at the top of the file, as `antt check` says it on its summary line. An
    // editor shows no command line, and the project file, which can enable an extension, is another document.
    if !enabled.is_empty() {
        let by = enablers.cloned().unwrap_or_else(|| match resolver {
            Some(_) => session::Enablers::of_a_host(),
            None => session::Enablers::of_antt(),
        });
        diagnostics.push(Diagnostic {
            span: visible(Span { start: 0, end: 0 }),
            severity: Severity::Information,
            kind: "NativeCode".to_owned(),
            message: format!(
                "native code enabled ({}): what it computes is trusted, not checked",
                session::enabled_by(&enabled, natives, &by)
            ),
            related: Vec::new(),
        });
    }
    // (a file that is no module of a library was not checked: the analysis could not begin, though the text has its colors)
    let no_module = crate::elab::error::ElabErrorKind::NoModule;
    let refused = (stopped.iter().filter(|e| e.kind == no_module))
        .map(worded)
        .next();
    // a module that the imports reach and that is not wholly admitted makes `antt check` reject this
    // file: said at the module's import (a module that stopped is already an error there)
    if let Some(cst) = &cst
        && let Some(toks) = &toks
    {
        use session::Status;
        let of = |m: &session::ModuleReport, s: &[Status]| {
            m.decls.iter().filter(|d| s.contains(&d.status)).count()
        };
        // (holes alone are work in progress, like the file's own goals)
        let kind = |errors: bool| match errors {
            true => ("ImportHasErrors".to_owned(), Severity::Error),
            false => ("ImportHasHoles".to_owned(), Severity::Information),
        };
        let in_error = |m: &session::ModuleReport| {
            of(m, &[Status::Rejected, Status::Unsolved, Status::Skipped]) > 0
        };
        let uses = paths_of(text, toks, cst);
        let mut through: Vec<&session::ModuleReport> = Vec::new();
        // (an axiom is no fault of the module's: what depends on it is usable)
        let unadmitted =
            |m: &session::ModuleReport| m.decls.len() - of(m, &[Status::Admitted, Status::Axiom]);
        for m in (modules.iter()).filter(|m| m.stopped.is_none() && unadmitted(m) > 0) {
            let Some((written, at)) = beginning_with(&uses, m, module.as_deref()) else {
                through.push(m);
                continue;
            };
            let (kind, severity) = kind(in_error(m));
            let (all, standing) = (
                unadmitted(m),
                m.decls.iter().filter(|d| d.stands_in()).count(),
            );
            let so = match standing {
                0 => "can't use what depends on them".to_owned(),
                _ if standing == all => "is analyzed against their signatures".to_owned(),
                _ => format!(
                    "is analyzed against the signatures of {standing} of them, can't use what depends on the others"
                ),
            };
            diagnostics.push(Diagnostic {
                span: visible(at),
                severity,
                kind,
                message: format!("module `{written}` has {all} declaration(s) that were not admitted. This file {so}, and is not accepted yet"),
                related: Vec::new(),
            });
        }
        // the modules that only other modules import have no import here: one entry for them all, at
        // the top of the document, naming the first few
        if !through.is_empty() {
            through.sort_by_key(|m| !in_error(m));
            let mut named: Vec<String> = (through.iter().take(3))
                .map(|m| format!("`{}`", m.name))
                .collect();
            if through.len() > named.len() {
                named.push(format!("{} more", through.len() - named.len()));
            }
            let (kind, severity) = kind(through.iter().any(|m| in_error(m)));
            diagnostics.push(Diagnostic {
                span: antt_ide::Span::visible(text, 0, 0),
                severity,
                kind,
                message: match through.len() {
                    1 => format!("module {}, which this file's imports depend on, has declarations that were not admitted, so this file is not accepted", named[0]),
                    _ => format!("modules that this file's imports depend on have declarations that were not admitted, so this file is not accepted: {}", named.join(", ")),
                },
                related: Vec::new(),
            });
        }
    }
    let mut goal_hovers: Map<Span, Vec<crate::report::Goal>> = Map::default();
    let plain = recovery::without_comments(written);
    let lines = recovery::Lines::of(&plain);
    let item_around = |at: u32| {
        let item = lines.item_around(&plain, at as usize);
        item.start as u32..item.end as u32
    };
    let lacking = Vec::from_iter(aside.iter().map(|it| item_around(it.span.start)));
    let in_what_lacks = |at: Span| lacking.iter().any(|item| item.contains(&at.start));
    // (about a second, for what no record serves; an import that was admitted whole is in the cache from now on)
    let again = |m: &&session::ModuleReport| {
        !matches!(m.checked_file, session::CheckedFile::Held(_))
            && (m.decls.iter()).any(|d| d.status != session::Status::Admitted)
    };
    let again = (decls
        .iter()
        .filter(|d| typed.is_some() || !d.errors.is_empty()))
    .chain(modules.iter().filter(again).flat_map(|m| &m.decls))
    .filter(|d| !d.reused);
    let steps = |d: &session::DeclReport| d.steps.elaboration.saturating_add(d.steps.kernel);
    let micros = |d: &session::DeclReport| d.counters.elab_micros + d.counters.kernel_micros;
    let (many, slow) = again.fold((0, 0), |sum, d| {
        (steps(d).saturating_add(sum.0), sum.1 + micros(d))
    });
    // (a tactic's steps may be slow ones: for a question by the clock too, if that is more than the records save)
    let saved = decls.iter().filter(|d| d.errors.is_empty()).map(steps);
    let saved = saved.fold(0, u64::saturating_add) / 5;
    let long = [false, slow > saved.max(1_000_000)].map(|slow| slow || many > 5_000_000);
    for (k, d) in decls.iter().enumerate() {
        // (where a part of the text was put aside, these errors may come from that alone, and are left out)
        let until = decls.get(k + 1).map_or(u32::MAX, |next| next.span.start);
        let lacks_a_clause =
            (aside.iter()).any(|it| (d.span.start..until).contains(&it.span.start));
        let of_a_lack = |e: &crate::elab::error::ElabError| {
            use crate::elab::error::ElabErrorKind::{MissingCases, Scope};
            let its = e.span.holds_in(text).then(|| e.span.text(text));
            let lost =
                |it: &recovery::Aside| it.declares.is_some() && it.declares.as_deref() == its;
            let follows = |item: &std::ops::Range<u32>| item.end == item_around(e.span.start).start;
            put_aside(e.span.start, e.span.start + 1).is_some()
                || e.kind == MissingCases && lacks_a_clause
                || e.kind == Scope
                    && (in_what_lacks(e.span)
                        || aside.iter().any(lost)
                        || lacks_a_clause && e.span.start == d.span.start
                        || e.span.start == d.span.start && lacking.iter().any(follows))
        };
        // every declaration's errors, a skipped group's scope error included
        // (what was put aside may declare the other names that are missing)
        let scope =
            |e: &&crate::elab::error::ElabError| e.kind == crate::elab::error::ElabErrorKind::Scope;
        let more = d
            .errors
            .iter()
            .skip(1)
            .filter(|e| aside.is_empty() || !scope(e));
        for e in (d.errors.first().into_iter().chain(more)).filter(|e| !of_a_lack(e)) {
            diagnostics.push(Diagnostic {
                span: visible(e.span),
                severity: Severity::Error,
                kind: e.kind.name(),
                message: worded(e),
                related: places(&e.related),
            });
        }
        for note in &d.noted {
            diagnostics.push(Diagnostic {
                span: visible(note.at),
                severity: Severity::Information,
                kind: "Note".to_owned(),
                // (a note can suggest a limit's flag too: a derived member over its limit)
                message: antt_text::with_editor_note(note.words(), arena),
                related: Vec::new(),
            });
        }
        for g in &d.goals {
            // (the reason its normal form is not shown can quote a kernel refusal: noted once,
            // here, for this line and for the hover)
            let mut noted = g.clone();
            noted.normal_note =
                (noted.normal_note.take()).map(|why| antt_text::with_editor_note(why, arena));
            // (a hole that recovery put in: hover shows its goal over the whole stretch, and it has no diagnostic)
            if let Some(whole) = put_aside(g.span.start, g.span.end) {
                noted.span = whole;
                goal_hovers.entry(whole).or_default().push(noted);
                continue;
            }
            let g = &noted;
            // the goal with what is assumed there and the boundary the filler must extend (the
            // binders are the hover's context; the diagnostic is what a reader scans)
            let mut message = String::new();
            if !g.unfolding.is_empty() {
                message.push_str(&format!("unfolding {}\n", g.unfolding.join(" ")));
            }
            if let Some(phi) = &g.cofibration {
                message.push_str(&format!("given {phi}\n"));
            }
            if !g.boundary.is_empty() {
                let faces: Vec<String> = g.boundary.iter().map(crate::report::face_text).collect();
                message.push_str(&format!("boundary {}\n", faces.join(" | ")));
            }
            message.push_str(&format!("⊢ {}", crate::report::goal_type_text_behind(g, 2)));
            message.push_str(&crate::report::line_of_names(g, &message, 2));
            if let Some(p) = &g.probe
                && let Some(e) = &p.error
            {
                message.push_str(&format!(
                    "\nthe term in the hole does not fit: {}",
                    antt_text::with_editor_note(crate::report::abridged(e), arena)
                ));
            }
            // (the blanks that wait for the hole: no obligations, so they have no diagnostic of their own)
            for line in crate::report::blanks_that_wait(g) {
                message.push_str(&format!("\n{line}"));
            }
            diagnostics.push(Diagnostic {
                span: visible(g.span),
                severity: Severity::Information,
                kind: "Goal".to_owned(),
                message,
                // (a filled hole's "does not fit" can name places as an error does)
                related: (g.probe.as_ref())
                    .and_then(|p| p.refusal.as_ref())
                    .map_or_else(Vec::new, |r| places(&r.related)),
            });
            goal_hovers.entry(noted.span).or_default().push(noted);
        }
        // an undetermined implicit, level argument or `_`: where it arose, what decides it
        for o in d.obligations.iter().filter(|o| !in_what_lacks(o.span)) {
            let mut message = format!(
                "{}: {} : {}{}",
                crate::report::not_determined_text(o),
                o.id,
                o.ty.glued,
                crate::report::closed_over_text(o)
            );
            for e in &o.decided_by {
                message.push_str(&format!(
                    "\n{} {}",
                    crate::report::TO_DECIDE_IT,
                    crate::report::edit_text(e)
                ));
            }
            for line in crate::report::tried_lines(o) {
                message.push('\n');
                message.push_str(&line);
            }
            if let Some(n) = &o.note {
                message.push_str(&format!("\nnote: {n}"));
            }
            diagnostics.push(Diagnostic {
                span: visible(o.span),
                severity: Severity::Warning,
                kind: "Unsolved".to_owned(),
                message,
                related: Vec::new(),
            });
        }
    }
    // a leaf of a `use` line that nothing uses
    for leaf in unused.into_iter().filter(|_| aside.is_empty()) {
        diagnostics.push(Diagnostic {
            span: visible(leaf),
            severity: Severity::Warning,
            kind: "UnusedUse".to_owned(),
            message: crate::report::unused_use_text(leaf.text(text)),
            related: Vec::new(),
        });
    }
    // what else the header is warned of, and the text's paths
    for w in &header_warnings {
        diagnostics.push(Diagnostic {
            span: visible(w.at()),
            severity: Severity::Warning,
            kind: w.kind().to_owned(),
            message: crate::report::header_warning_text(w),
            related: Vec::new(),
        });
    }
    // an axiom that the project does not accept
    for (at, message) in not_accepted {
        diagnostics.push(Diagnostic {
            span: visible(at),
            severity: Severity::Error,
            kind: crate::report::AXIOM_NOT_ACCEPTED.to_owned(),
            message,
            related: Vec::new(),
        });
    }
    diagnostics.sort_by_key(|d| (d.span.start, d.span.end));
    // under a cofibration split a use is elaborated once per branch: show every distinct reading
    let mut readings: Map<Span, Vec<Printed>> = Map::default();
    // the readings of a name that heads an application, at its use
    let mut at_their_use: Map<Span, Vec<Printed>> = Map::default();
    // a node recorded more than once (synthesized then checked against the expected type; checked
    // at a subtype's base then at the subtype) keeps its LAST reading in each branch
    let mut node_types: Map<Span, Vec<(Option<Run>, Printed)>> = Map::default();
    // where a tactic's account of its call stands: the type of a call that is the name alone, `cc`, does not replace it
    let mut accounts: Set<Span> = Set::default();
    // the path of each imported module that was read from a file, for DefSite::OtherFile; a built-in
    // module has none, and `def_site` places its names in the compiled-in text; a plug-in's are placed below
    let files: Map<FileId, String> = (modules.iter().filter(|m| m.plugin.is_none()))
        .filter_map(|m| m.path.as_ref().map(|p| (m.file, p.display().to_string())))
        .collect();
    // the rows of the projections `.f` and of the labels of record terms, which the scope checker cannot make: only the elaborator knows the record
    let mut projected: Vec<Resolution> = Vec::new();
    let mut labels: Set<Span> = Set::default();
    let mut computed: Vec<(Span, String)> = Vec::new();
    for i in info {
        // where a name in the printed type is bound or declared; one with no such place is left out
        let site = |of: Named| match of {
            Named::Variable(byte) => rows_at(&resolutions, byte).first().map(|r| {
                LeadsTo::from(Site {
                    file: FILE,
                    span: r.occurrence,
                })
            }),
            Named::Item(item) => item_named(item),
        };
        let names = (i.names.iter())
            .filter_map(|n| {
                let at = antt_ide::Span {
                    start: n.at.start,
                    end: n.at.end,
                };
                Some((at, site(n.of)?))
            })
            .collect::<Vec<_>>();
        if let crate::elab::InfoKind::Projection | crate::elab::InfoKind::Label = i.kind {
            projected.extend(names.first().map(|&(_, to)| Resolution {
                occurrence: i.span,
                site: to.site,
                kind: ResKind::Field,
                item: to.item,
            }));
            if i.kind == crate::elab::InfoKind::Label {
                labels.insert(i.span);
            }
            continue;
        }
        if i.kind == crate::elab::InfoKind::Computed {
            computed.push((i.span, i.ty));
            continue;
        }
        let whole = i.ty.strip_suffix(antt_text::print::CUT_MARKER);
        let printed = Printed {
            cut: i.cut.map(cut_by),
            text: whole.map_or_else(|| i.ty.clone(), str::to_owned),
            names,
        };
        match i.kind {
            kind @ (crate::elab::InfoKind::Name | crate::elab::InfoKind::HeadAtItsUse) => {
                let readings = match kind {
                    crate::elab::InfoKind::Name => &mut readings,
                    _ => &mut at_their_use,
                };
                let readings = readings.entry(i.span).or_default();
                if !(readings.iter()).any(|r| r.text == printed.text && r.cut == printed.cut) {
                    readings.push(printed);
                }
            }
            _ if matches!(i.about, crate::elab::About::Head(..)) => {
                let readings = node_types.entry(i.span).or_default();
                if accounts.insert(i.span) {
                    readings.clear();
                }
                i.add_reading(readings, printed);
            }
            _ if accounts.contains(&i.span) => {}
            _ => i.add_reading(node_types.entry(i.span).or_default(), printed),
        }
    }
    // (a name that a line of a `where` block brings may lead to its place in the list: on from there to the field)
    let fields: Map<Span, &Resolution> = projected.iter().map(|r| (r.occurrence, r)).collect();
    for r in resolutions.iter_mut().filter(|r| r.site.file == FILE) {
        if let Some(field) = fields.get(&r.site.span) {
            (r.site, r.item) = (field.site, field.item);
        }
    }
    // (a name in an `open`'s list, which each use of it projects by, has the scope checker's row already)
    projected.retain(|r| {
        !rows_at(&resolutions, r.occurrence.start)
            .iter()
            .any(|row| row.occurrence == r.occurrence)
    });
    // (a projection that was elaborated more than once has one row for each field that it named)
    projected.sort_by_key(|r| (r.occurrence.start, r.occurrence.end, r.site, r.item));
    projected.dedup();
    let projections: Set<Span> = (projected.iter().map(|r| r.occurrence))
        .filter(|at| !labels.contains(at))
        .collect();
    resolutions.extend(projected);
    resolutions.sort_by_key(|r| (r.occurrence.start, r.occurrence.end, by_name(r.site.file)));
    // a name noted at several types (a binder under several faces) shows each once, in the order met
    let each_once = |readings: Map<Span, Vec<Printed>>| -> Map<Span, Printed> {
        (readings.into_sorted())
            .map(|(span, readings)| {
                let mut readings = readings.into_iter();
                let mut all = readings
                    .next()
                    .expect("a span is entered with its first reading");
                for next in readings {
                    // (`cut` speaks of the text's end: a reading that is cut and is not the last says so in words)
                    if all.cut.is_some() {
                        all.text.push_str(antt_text::print::CUT_MARKER);
                    }
                    all.text.push_str(" ∣ ");
                    let by = all.text.len() as u32;
                    all.text.push_str(&next.text);
                    all.names.extend(next.names.iter().map(|&(mut at, site)| {
                        at.start += by;
                        at.end += by;
                        (at, site)
                    }));
                    all.cut = next.cut;
                }
                (span, all)
            })
            .collect()
    };
    let (types, uses) = (each_once(readings), each_once(at_their_use));
    let distinct = |(span, all): (Span, Vec<(Option<Run>, Printed)>)| {
        let mut kept: Vec<Printed> = Vec::new();
        for (_, it) in all {
            if !kept.iter().any(|r| r.text == it.text && r.cut == it.cut) {
                kept.push(it);
            }
        }
        (span, kept)
    };
    let nodes = each_once(node_types.into_sorted().map(distinct).collect());
    let nodes: Vec<(Span, Printed)> = nodes.into_sorted().collect();
    // (a parenthesis in a comment, a quoted text or a byte literal matches none)
    let texts = (toks.iter().flat_map(|toks| &toks.toks))
        .filter(|t| matches!(t.kind, TokKind::Text | TokKind::Numeral(_)));
    let mut passed_over: Vec<Span> = comments
        .iter()
        .copied()
        .chain(texts.map(|t| t.span))
        .collect();
    passed_over.sort_by_key(|span| span.start);
    let parens = (paren_pairs(text, &passed_over).into_iter())
        .flat_map(|(o, c)| [(o, (o, c)), (c, (o, c))])
        .collect();
    let children = match (&toks, &cst, &module, &mut resolve) {
        (Some(toks), Some(cst), Some(module), Some(resolve)) => {
            children_of(text, toks, cst, module, &mut **resolve, &plugins)
        }
        _ => Vec::new(),
    };
    // (with the texts that it has kept)
    drop(resolve);
    let blanks: Set<Span> = (toks.iter().flat_map(|toks| &toks.toks))
        .filter(|t| t.kind == TokKind::Rw(Rw::Underscore) && types.get(&t.span).is_some())
        .map(|t| t.span)
        .collect();
    let mut colored = match &toks {
        Some(toks) => tokens(text, toks, &resolutions, &comments, &children, &blanks),
        None => Vec::new(),
    };
    // (where no type was recorded, the labels of records and `open` lines go by their place)
    if let (Some(typed), Some(toks), Some(cst)) = (typed, &toks, &cst) {
        // (of each open bracket: whether it is a record's; and the depths of the `record`s whose braces are to come)
        let (mut open, mut coming, mut fields) = (Vec::new(), Vec::new(), Vec::new());
        for (k, pair) in (0..).zip(toks.toks.windows(2)) {
            match pair[0].kind {
                TokKind::Rw(Rw::Record) => coming.push(open.len()),
                TokKind::Rw(Rw::Colon | Rw::Where) => _ = coming.pop_if(|it| *it == open.len()),
                TokKind::LBrace => open.push(coming.pop_if(|it| *it == open.len()).is_some()),
                it if it.opens_bracket() => open.push(false),
                it if it.closes_bracket() => _ = open.pop(),
                _ if open.last() == Some(&true) && pair[1].kind == TokKind::Rw(Rw::Eq) => {
                    fields.push(TokIx(k));
                }
                _ => {}
            }
        }
        let had: Set<u32> = colored.iter().map(|it| it.span.start).collect();
        let lists = cst.decls.iter().flat_map(|it| match it {
            crate::cst::Decl::Open(it) => vec![&it.using],
            crate::cst::Decl::Record(it) => {
                Vec::from_iter(it.fields.items.iter().flat_map(|it| match it {
                    crate::cst::FieldDecl::Field { opened, .. } => opened.as_ref()?.list.as_ref(),
                    _ => None,
                }))
            }
            _ => Vec::new(),
        });
        let opened = (lists.flat_map(|it| &it.items))
            .flat_map(|it| it.under.iter().copied().chain([it.name, it.local()]));
        let labels: Set<_> = fields.into_iter().chain(opened).collect();
        let labels = labels.into_sorted().map(|it| toks.span(it));
        let labels = labels.filter(|it| !typed.covers(*it) && !had.contains(&it.start));
        colored.extend(labels.map(|it| Token {
            span: it.into(),
            kind: TokenKind::Field,
        }));
        colored.sort_by_key(|t| t.span.start);
    }
    // (what was put aside is colored by the lexer alone, if the written text lexes)
    if !aside.is_empty() {
        let is_aside = |t: &Token| put_aside(t.span.start, t.span.end).is_some();
        colored.retain(|t| !is_aside(t));
        let guests = crate::token::Guests::new(&plugins, stack);
        let lexed = crate::token::lex_with(written, guests)
            .or_else(|_| crate::token::lex_with(written, crate::token::Guests::none_on(stack)));
        if let Ok(raw) = lexed {
            let comments = session::comments(&raw);
            let all = tokens(written, &raw, &[], &comments, &[], &Set::default());
            colored.extend(all.into_iter().filter(is_aside));
            colored.sort_by_key(|t| t.span.start);
        }
    }
    let tokens = colored;
    let mut shown = signatures;
    if let (Some(toks), Some(cst)) = (&toks, &cst) {
        Annotations {
            src: text,
            toks,
            cst,
            comments: &comments,
            shown: &mut shown,
        }
        .collect();
    }
    // each imported module's source as the session read it, with the place in this text that imports it:
    // [`Analysis::changed_files`] compares these with the disk
    let parsed = toks.as_ref().zip(cst.as_ref());
    let use_paths = parsed.map_or_else(Vec::new, |(toks, cst)| paths_of(text, toks, cst));
    let read: Vec<_> = modules
        .iter()
        // (the text of a plug-in's module need not be its file's: [`crate::plugin::Plugin::place`])
        .filter(|m| m.plugin.is_none())
        .filter_map(|m| {
            let path = m.path.clone()?;
            let import =
                beginning_with(&use_paths, m, module.as_deref()).map(|(_, at)| visible(at));
            let source = ReadText {
                name: m.name.clone(),
                path,
                hash: crate::artifact::sha256(m.src.as_bytes()),
            };
            Some((source, import))
        })
        // (and each text that was read for its header alone: which modules there are, and who may name them, rests
        // on it. No place in this text names it)
        .chain(
            (headers.iter())
                .filter(|h| module.as_ref() != Some(&h.name))
                .filter(|h| modules.iter().all(|m| m.name != h.name))
                .filter_map(|h| {
                    let (name, path, hash) = (h.name.clone(), h.path.clone()?, h.hash.clone());
                    Some((ReadText { name, path, hash }, None))
                }),
        )
        .collect();
    // where each site in a plug-in's module that an answer may name lies, by its plug-in's word: asked here, once for a
    // site, so that the analysis needs no plug-in for it
    let supplied: Map<FileId, &session::ModuleReport> = (modules.iter())
        .filter(|m| m.plugin.is_some())
        .map(|m| (m.file, m))
        .collect();
    let mut placed: Map<Site, (String, antt_ide::Span)> = Map::default();
    let mut asked: Set<Site> = Set::default();
    let printed = (types.sorted().map(|(_, printed)| printed)).chain(nodes.iter().map(|(_, p)| p));
    let in_types = printed.flat_map(|printed| printed.names.iter().map(|&(_, to)| to.site));
    let named = resolutions.iter().map(|r| r.site);
    for site in named.chain(brought().map(|to| to.site)).chain(in_types) {
        if let Some(m) = supplied.get(&site.file)
            && asked.insert(site)
            // (a range of the text, or a ticket; a tactic's row lies past the text's end, and is no place)
            && site.span.is_a_place_of(&m.src, m.handles.len())
            && let Some(plugin) = plugins.of_module(&m.name)
            && let Some((file, at)) = plugin.place(&m.name, m.path.as_deref(), &m.placed(site.span))
        {
            placed.insert(site, (file.display().to_string(), at.into()));
        }
    }
    let binders =
        (resolutions.iter()).filter(|r| r.site.file == FILE && r.site.span == r.occurrence);
    // (the text's end belongs to its last item)
    let past = |end: u32| end + u32::from(end as usize == written.len());
    let scopes = parsed.map_or_else(Vec::new, |(toks, cst)| scopes(toks, cst));
    let as_read = mended.as_ref().map(|_| recovery::without_comments(text));
    let as_read = as_read.as_ref().unwrap_or(&plain);
    let named = |(toks, cst): (&Tokens, &Cst), d| match cst.decl(d) {
        cst::Decl::Module { kw, name, .. } => {
            let at = toks.span(*kw).start..toks.span(cst.last_of_a_decl(d)).end;
            let (_, path, of) = toks.in_a_block((*name)?)?;
            Some((at, format!("{path}."), of.1))
        }
        _ => None,
    };
    let all = |it: (_, &Cst)| (0..it.1.decls.len() as u32).map(cst::DeclId);
    let blocks = parsed.map(|it| Vec::from_iter(all(it).filter_map(|d| named(it, d))));
    let blocks = blocks.unwrap_or_default();
    let listed = |toks: &Tokens| toks.in_blocks.get().map_or(Vec::new(), |all| all.to_vec());
    let by_lines = parsed.into_iter().flat_map(|(toks, _)| {
        let rows = |at| rows_at(&resolutions, toks.span(at).end).iter().copied();
        let all = listed(toks).into_iter().filter(|it| it.1.ends_with(' '));
        all.flat_map(move |it| rows(it.0).map(move |r| (it.1.trim_end().to_string(), r)))
    });
    let by_lines = by_lines.collect();
    let bound = binders.filter_map(|r| {
        let (from, mut of_a_signature) = (r.occurrence.start, r.kind == ResKind::LevelParam);
        let mut within = "";
        let holds = match r.kind {
            ResKind::Local(_) | ResKind::LevelParam => {
                let item = item_around(from);
                let above = &scopes[..scopes.partition_point(|it| it.names.start <= from)];
                let scope = above.last().filter(|it| from < it.names.end);
                // (the scope runs on over blanks and text set aside, where the author may be typing)
                let rest =
                    scope.and_then(|it| as_read.get(it.over.end as usize..item.end as usize));
                let rest = rest.map_or(0, |it| it.trim_start().len() as u32);
                of_a_signature |= scope.is_some_and(|it| it.of_a_signature);
                scope.map_or(from, |it| it.over.start)..past(item.end).min(item.end - rest + 1)
            }
            ResKind::Lifted => item_around(from).start..past(item_around(from).end),
            ResKind::Def | ResKind::Con | ResKind::Sort | ResKind::Record | ResKind::Ruleset => {
                within = block_at(&blocks, from).map_or("", |it| &it.1);
                from..u32::MAX
            }
            _ => return None,
        };
        Some(Bound {
            name: r.occurrence.text(text).to_owned(),
            kind: token_kind(r.kind, false),
            at: from,
            holds,
            within: within.into(),
            is_a_variable: matches!(r.kind, ResKind::Local(_)),
            of_a_signature,
        })
    });
    let bound = bound.collect();
    let header = names_of_the_header;
    let names_of_the_header = (header.iter())
        .map(|it| (it.spelling.clone(), token_kind(it.kind, false)))
        .collect();
    let sides = parsed.map_or_else(Vec::new, |(toks, cst)| sides(toks, cst));
    let interfaces = table.interfaces().into_iter().flat_map(|it| &it.files);
    let antts = |it: &&(std::path::PathBuf, _)| it.0.extension().is_some_and(|it| it == "iantt");
    let interfaces = interfaces.filter(antts).cloned().collect();
    let kept = globals.map(|globals| {
        Box::new(shown::Kept {
            globals,
            table,
            modules,
            plugins,
            stack,
            file,
            header,
            rows: Default::default(),
            signatures: Default::default(),
        })
    });
    SurfaceAnalysis {
        tokens,
        typed,
        untyped: untyped.unwrap_or_default(),
        long,
        names_of_the_header,
        bound,
        blocks,
        by_lines,
        computed,
        aside: aside.iter().map(|it| it.span).collect(),
        sides,
        kept,
        files,
        placed,
        built_modules,
        built_items,
        native_texts,
        read,
        interfaces,
        project,
        refs: resolutions,
        projections,
        children,
        globs,
        shown,
        types,
        uses,
        blanks,
        nodes,
        smallest: Default::default(),
        parens,
        diagnostics,
        refused,
        goals: goal_hovers.into_sorted().collect(),
        smallest_goal: Default::default(),
        type_limit: whole_types.and_then(|whole| whole.limit),
        caught,
    }
}

impl SurfaceAnalysis {
    /// The analysis that could not begin or could not go on: one `ResourceLimit` diagnostic at the
    /// top of the text saying why, and no other answers ([`Analysis::refused`] says the same).
    fn only(text: &str, message: String, project: Option<Located>) -> SurfaceAnalysis {
        SurfaceAnalysis {
            tokens: Vec::new(),
            typed: None,
            untyped: Vec::new(),
            long: [false; 2],
            files: Map::default(),
            placed: Map::default(),
            built_modules: Map::default(),
            built_items: Map::default(),
            native_texts: Map::default(),
            read: Vec::new(),
            interfaces: Vec::new(),
            project,
            refs: Vec::new(),
            projections: Set::default(),
            children: Vec::new(),
            globs: Vec::new(),
            names_of_the_header: Vec::new(),
            bound: Vec::new(),
            blocks: Vec::new(),
            by_lines: Vec::new(),
            computed: Vec::new(),
            aside: Vec::new(),
            sides: Vec::new(),
            kept: None,
            shown: Map::default(),
            types: Map::default(),
            uses: Map::default(),
            blanks: Set::default(),
            nodes: Vec::new(),
            smallest: Default::default(),
            parens: Map::default(),
            diagnostics: vec![Diagnostic {
                span: antt_ide::Span::visible(text, 0, 0),
                severity: Severity::Error,
                kind: crate::elab::error::ElabErrorKind::ResourceLimit.name(),
                message: message.clone(),
                related: Vec::new(),
            }],
            refused: Some(message),
            goals: Vec::new(),
            smallest_goal: Default::default(),
            type_limit: None,
            caught: Vec::new(),
        }
    }
}

/// The whole path of each leaf of the text's `use` lines, with the place of each of its beginnings, the shortest first
/// ([`crate::cst::UseLeaf::places`]).
fn paths_of(text: &str, toks: &Tokens, cst: &crate::cst::Cst) -> Vec<(String, Vec<Span>)> {
    let inside = cst.blocks_of_the_header().into_iter().flat_map(|it| it.1);
    (cst.uses().into_iter())
        .chain(inside.flat_map(|it| it.2.leaves(false, false)))
        .map(|leaf| (leaf.whole(text, toks), leaf.places(text, toks)))
        .collect()
}

/// The first of `paths`, written in the module `file`, that has a beginning which names the module `m`: that
/// beginning, and its place, which is where a check reports the module.
fn beginning_with<'p>(
    paths: &'p [(String, Vec<Span>)],
    m: &session::ModuleReport,
    file: Option<&str>,
) -> Option<(&'p str, Span)> {
    paths.iter().find_map(|(path, places)| {
        (path.match_indices('.').map(|(dot, _)| &path[..dot]))
            .chain([path.as_str()])
            .zip(places)
            .find(|(beginning, _)| m.is_imported_as(file, beginning))
            .map(|(beginning, at)| (beginning, *at))
    })
}

/// For each `mod` line of `src`, the text of the module `module`, whose child can be had: the span of the name, in the text's order, and where the
/// child lies as a whole. The check reads no child, so the scope checker has no row for such a name, and `resolve` is asked here. A file's child
/// lies at the file's first byte. A plug-in's child lies where the plug-in places the whole module ([`session::Placed::Nowhere`]); if nowhere, a
/// child that it builds is given by its name. `None`: the child is there and has no place, as a text that is held in memory. A child that is
/// there and cannot be read is left out, though its line stands.
fn children_of(
    src: &str,
    toks: &Tokens,
    cst: &Cst,
    module: &str,
    resolve: &mut session::Resolve<'_>,
    plugins: &crate::plugin::Plugins,
) -> Vec<(Span, Option<DefSite>)> {
    let in_file = |path: &std::path::Path, at: Span| DefSite::OtherFile {
        path: path.display().to_string(),
        span: at.into(),
    };
    (cst.mods().into_iter())
        .filter_map(|(name, _)| {
            let child = format!("{module}.{}", toks.text(src, name));
            if resolve.no_module(&child).is_some() {
                return None;
            }
            let text = resolve.read(&child).ok()?;
            let stated = text.path.as_deref();
            let site = match &text.plugin {
                None => stated.map(|path| in_file(path, Span::default())),
                Some(supplied) => (plugins.of_module(&child))
                    .and_then(|plugin| plugin.place(&child, stated, &session::Placed::Nowhere))
                    .map(|(path, at)| in_file(&path, at))
                    .or_else(|| {
                        let (module, name) = (child.clone(), None);
                        (supplied.built.is_some()).then_some(DefSite::Built { module, name })
                    }),
            };
            Some((toks.span(name), site))
        })
        .collect()
}

/// The file's colored tokens, in source order: reserved words, numerals and holes by their
/// lexical kind, comments from the trivia, identifiers by the resolution table, the names of `children`
/// ([`children_of`]) as modules' names, each of `blanks`, the `_` that bind, as a binder, and the mark `pattern` as a keyword. An
/// identifier with no resolution row (after a scope error, or in a file that did not parse) and
/// structural punctuation get no token and keep the editor's default color, rather than a
/// color the checker did not establish. Of a dotted name that ends in projections, `r.f` or `M.r.f`, the
/// value is colored by what it resolves to, and each label with its dot as a projection.
fn tokens(
    src: &str,
    toks: &Tokens,
    resolutions: &[Resolution],
    comments: &[Span],
    children: &[(Span, Option<DefSite>)],
    blanks: &Set<Span>,
) -> Vec<Token> {
    let kind_at: Map<Span, ResKind> = resolutions.iter().map(|r| (r.occurrence, r.kind)).collect();
    let children: Set<Span> = children.iter().map(|(at, _)| *at).collect();
    let binding: Set<Span> = resolutions
        .iter()
        .filter(|r| r.site.file == FILE && r.site.span == r.occurrence)
        .map(|r| r.occurrence)
        .collect();
    let mut out: Vec<Token> = Vec::with_capacity(toks.toks.len() + comments.len());
    for c in comments {
        out.push(Token {
            span: (*c).into(),
            kind: TokenKind::Comment,
        });
    }
    for (at, t) in toks.toks.iter().enumerate() {
        if t.kind == TokKind::QName && !kind_at.contains_key(&t.span) {
            let mut segments = crate::token::segments(src, t.span);
            // (on a `use` line a path's first segments may be its module, with a row of its own: no projection follows that)
            let value = segments.by_ref().find_map(|last| {
                let at = Span::new(t.span.start as usize, last.span.end as usize);
                Some((at, kind_at.get(&at).filter(|k| **k != ResKind::Module)?))
            });
            if let Some((at, k)) = value {
                out.push(Token {
                    span: at.into(),
                    kind: token_kind(*k, false),
                });
                out.extend(segments.map(|label| Token {
                    span: Span::new(label.span.start as usize - 1, label.span.end as usize).into(),
                    kind: TokenKind::Projection,
                }));
            }
            continue;
        }
        let kind = match t.kind {
            _ if children.contains(&t.span) => Some(TokenKind::Module),
            _ if blanks.contains(&t.span) => Some(TokenKind::Binder),
            TokKind::Name
                if crate::parse::is_the_mark_pattern(src, toks, at)
                    || crate::parse::is_the_mark_instance(src, toks, at)
                    || crate::parse::is_the_word_instances(src, toks, at) =>
            {
                Some(TokenKind::Keyword)
            }
            TokKind::Name | TokKind::QName => kind_at
                .get(&t.span)
                .map(|k| token_kind(*k, binding.contains(&t.span))),
            kind => lexical_kind(kind),
        };
        if let Some(kind) = kind {
            out.push(Token {
                span: t.span.into(),
                kind,
            });
        }
    }
    out.sort_by_key(|t| t.span.start);
    out
}

/// The color that a token has by its lexical kind alone: a reserved word that is no punctuation, a numeral, a quoted text,
/// a projection, a hole.
/// `None` for a name, which is colored by what it resolves to, and for punctuation, which has no color. A text that
/// lexes but is no module of a library is colored by these and its comments alone. For a program that lexes antt's
/// text itself ([`crate::token::lex`]) and is to color it as antt does.
pub fn lexical_kind(kind: TokKind) -> Option<TokenKind> {
    match kind {
        TokKind::Rw(rw) => reserved_kind(rw),
        TokKind::Numeral(_) | TokKind::BigNumeral => Some(TokenKind::Number),
        TokKind::Text => Some(TokenKind::String),
        TokKind::ProjName | TokKind::ProjNum(_) => Some(TokenKind::Projection),
        TokKind::Hole | TokKind::NamedHole | TokKind::HoleOpen | TokKind::HoleClose => {
            Some(TokenKind::Hole)
        }
        TokKind::Name
        | TokKind::QName
        | TokKind::Dot
        | TokKind::SyntaxOpen
        | TokKind::SyntaxBody
        | TokKind::SyntaxClose
        | TokKind::LParen
        | TokKind::RParen
        | TokKind::LBrace
        | TokKind::RBrace
        | TokKind::LInstance
        | TokKind::RInstance
        | TokKind::Semi
        | TokKind::Comma
        | TokKind::VOpen
        | TokKind::VSep
        | TokKind::VClose
        | TokKind::Eof => None,
    }
}

/// Alphabetic reserved words and `λ` are keywords; `𝕀` and the cofibration connectives color
/// with their sort; structural punctuation (`: = → × ↦ | [ ] _`) gets no token, like parentheses.
fn reserved_kind(rw: Rw) -> Option<TokenKind> {
    match rw {
        Rw::I => Some(TokenKind::Dimension),
        Rw::F => Some(TokenKind::Cofibration),
        Rw::Arrow
        | Rw::Times
        | Rw::Colon
        | Rw::Eq
        | Rw::MapsTo
        | Rw::Bar
        | Rw::LBrack
        | Rw::RBrack
        | Rw::Underscore
        | Rw::Rest => None,
        Rw::Data
        | Rw::Record
        | Rw::Where
        | Rw::Module
        | Rw::Mutual
        | Rw::Deriving
        | Rw::Use
        | Rw::From
        | Rw::Mod
        | Rw::Pub
        | Rw::Package
        | Rw::Unfoldable
        | Rw::Abbreviation
        | Rw::Axiom
        | Rw::Unfold
        | Rw::Open
        | Rw::Unfolding
        | Rw::Ruleset
        | Rw::Let
        | Rw::In
        | Rw::Do
        | Rw::Elim
        | Rw::As
        | Rw::Infix
        | Rw::Infixl
        | Rw::Infixr
        | Rw::Type
        | Rw::Coe
        | Rw::Fcoe
        | Rw::Tcoe
        | Rw::Hcom
        | Rw::Com
        | Rw::Lambda => Some(TokenKind::Keyword),
    }
}

/// The color of an occurrence from its resolution row. A term variable at its binding
/// occurrence is a binder (interval and cofibration variables keep their sort's color there);
/// a global at its declaration is colored by what it declares; all name parts of one mixfix
/// application share the operator-part color whatever the operator is.
fn token_kind(k: ResKind, binding: bool) -> TokenKind {
    match k {
        ResKind::Local(LocalKind::Dim) => TokenKind::Dimension,
        ResKind::Local(LocalKind::Cof) => TokenKind::Cofibration,
        ResKind::Local(LocalKind::Term) if binding => TokenKind::Binder,
        ResKind::Local(LocalKind::Term) => TokenKind::Variable,
        ResKind::Def | ResKind::Lifted => TokenKind::Definition,
        ResKind::Con => TokenKind::Constructor,
        ResKind::Sort => TokenKind::DataType,
        ResKind::Record => TokenKind::Record,
        ResKind::Field => TokenKind::Field,
        ResKind::LevelParam => TokenKind::Level,
        ResKind::Hole => TokenKind::Hole,
        ResKind::OperatorPart => TokenKind::OperatorPart,
        ResKind::Module => TokenKind::Module,
        ResKind::Tactic => TokenKind::Keyword,
        ResKind::Ruleset => TokenKind::Ruleset,
    }
}

/// Collects what hovering a bound variable shows, from the binder as written: `x : A` for each
/// name of `(x y : A)` / `{x : A}` wherever such a binder stands (Π and Σ telescopes, annotated
/// λs, data, record and module parameters), for a field of `record { x : A }` and for an annotated `let`; `i : 𝕀` for the dimension
/// a line `(i. A)`, a tube `φ ↦ j. u` or `∀ i. φ` binds. Read off the concrete syntax, whose arenas
/// hold exactly the nodes of the tree (the parser does not backtrack), walked flat.
struct Annotations<'a> {
    src: &'a str,
    toks: &'a Tokens,
    cst: &'a Cst,
    comments: &'a [Span],
    shown: &'a mut Map<Site, String>,
}

/// For a test: where the binders of the text `src` stand that hovering shows by what is written at them ([`Annotations`]).
#[cfg(test)]
pub(crate) fn binders_shown_as_written(src: &str) -> Set<Span> {
    let unlimited = antt_terms::StackBudget::UNLIMITED;
    let (toks, cst) = crate::parse_file(src, unlimited).expect("the text parses");
    let mut shown = Map::default();
    Annotations {
        src,
        toks: &toks,
        cst: &cst,
        comments: &[],
        shown: &mut shown,
    }
    .collect();
    (shown.into_sorted()).map(|(site, _)| site.span).collect()
}

impl Annotations<'_> {
    fn collect(&mut self) {
        for e in self.cst.exprs() {
            match e {
                Expr::Pi { binders, .. } => self.binders(binders),
                Expr::Lam { binders, .. } => {
                    for b in binders {
                        if let cst::LamBinder::Typed(tb) = b {
                            self.typed(tb);
                        }
                    }
                }
                Expr::Let {
                    lhs: cst::LetLhs::Name(n) | cst::LetLhs::Instance(n),
                    ty: Some((_, ty)),
                    ..
                } => self.annotate(*n, *ty),
                Expr::Do(block) => {
                    for s in &block.items {
                        match s {
                            cst::Stmt::Bind {
                                binder: cst::LamBinder::Typed(tb),
                                ..
                            } => self.typed(tb),
                            cst::Stmt::Let {
                                lhs: cst::LetLhs::Name(n) | cst::LetLhs::Instance(n),
                                ty: Some((_, ty)),
                                ..
                            } => self.annotate(*n, *ty),
                            _ => {}
                        }
                    }
                }
                Expr::Let { .. } | Expr::Unfold { .. } | Expr::Arrow { .. } => {}
                Expr::Seq(items) => {
                    for it in items {
                        self.item(it);
                    }
                }
            }
        }
        for d in &self.cst.decls {
            match d {
                cst::Decl::Data(dd) => self.binders(&dd.params),
                cst::Decl::Record(rd) => {
                    self.binders(&rd.params);
                    for f in &rd.fields.items {
                        if let cst::FieldDecl::Field {
                            alias: Some((_, binder)),
                            ty,
                            ..
                        } = f
                        {
                            self.annotate(*binder, *ty);
                        }
                    }
                }
                cst::Decl::Module { params, .. } => self.binders(params),
                _ => {}
            }
        }
    }

    fn item(&mut self, it: &Item) {
        match it {
            Item::SigmaBinder { binder, .. } => self.typed(binder),
            // (a label of a record type with no name binds the field in the later fields' types)
            Item::RecTy { fields, .. } => {
                (fields.iter()).for_each(|f| self.annotate(f.binder(), f.val));
            }
            Item::Coe { line, .. } => self.dim(line.name),
            Item::Com { line, tubes, .. } => {
                self.dim(line.name);
                self.tubes(tubes);
            }
            Item::Hcom { tubes, .. } => self.tubes(tubes),
            Item::CofParen { cof, .. } | Item::CofBrack { cof, .. } => self.cof(cof),
            Item::Sys(sys) => {
                for f in &sys.faces {
                    self.cof(&f.cof);
                }
            }
            _ => {}
        }
    }

    fn tubes(&mut self, tubes: &cst::Tubes) {
        for t in &tubes.tubes {
            self.dim(t.name);
            self.cof(&t.cof);
        }
    }

    fn binders(&mut self, bs: &[cst::Binder]) {
        for b in bs {
            match b {
                cst::Binder::Typed(tb) | cst::Binder::Implicit(tb) => self.typed(tb),
                cst::Binder::Cof { cof, .. } => self.cof(cof),
            }
        }
    }

    fn cof(&mut self, c: &cst::Cof) {
        let mut work = vec![c];
        while let Some(c) = work.pop() {
            match c {
                cst::Cof::Forall { name, body, .. } => {
                    self.dim(*name);
                    work.push(body);
                }
                cst::Cof::Joined(a, _, b) => work.extend([&**b, &**a]),
                cst::Cof::Paren { inner, .. } => work.push(inner),
                cst::Cof::Eq(..) | cst::Cof::Var(_) => {}
            }
        }
    }

    fn typed(&mut self, tb: &cst::TypedBinder) {
        for &n in &tb.names {
            self.annotate(n, tb.ty);
        }
    }

    /// `x : <the type as written>` for a named (not `_`) binder.
    fn annotate(&mut self, name: TokIx, ty: cst::ExprId) {
        if self.toks.kind(name) == TokKind::Name {
            let at = self.cst.expr_span(self.toks, ty);
            let marks = self.toks.layout_on_one_line(at);
            let ty = one_line(self.src, self.comments, &marks, at);
            let text = format!("{} : {ty}", self.toks.written(self.src, name));
            self.shown.insert(self.site(name), text);
        }
    }

    fn dim(&mut self, name: TokIx) {
        if self.toks.kind(name) == TokKind::Name {
            let text = format!("{} : 𝕀", self.toks.written(self.src, name));
            self.shown.insert(self.site(name), text);
        }
    }

    fn site(&self, t: TokIx) -> Site {
        Site {
            file: FILE,
            span: self.toks.span(t),
        }
    }
}

impl SurfaceAnalysis {
    /// The goals of the text's holes, in the text's order ([`crate::report::goal_json`] writes one as `antt report` does). A hole under a
    /// disjunction has several if it reads differently in the branches. A stretch that does not parse may have one.
    pub fn goals(&self) -> impl Iterator<Item = &crate::report::Goal> {
        self.goals.iter().flat_map(|(_, goals)| goals)
    }

    /// The computed form of `ty`, a type that a hover with the span `at` shows, if it reads otherwise. Only under [`Surface::types_within`].
    pub fn computed_type(&self, at: antt_ide::Span, ty: &str) -> Option<&str> {
        (self.computed.iter())
            .filter(|(it, _)| at.start <= it.start && it.end <= at.end)
            .filter_map(|(it, both)| Some((*it, both.strip_prefix(ty)?.strip_prefix('\n')?)))
            .find(|(it, _)| at == (*it).into() || at == self.whole(*it).into())
            .map(|it| it.1)
    }

    /// `span` with the parentheses that it lacks: a node ends at a token of its own, so `f (g x)` ends before its last parenthesis.
    fn whole(&self, span: Span) -> Span {
        let mut whole = span;
        for (_, &(open, close)) in self.parens.sorted() {
            if span.start <= open && open < span.end && span.end <= close {
                whole.end = whole.end.max(close + 1);
            }
            if open < span.start && span.start <= close && close < span.end {
                whole.start = whole.start.min(open);
            }
        }
        whole
    }

    /// The names to offer at `offset`, the nearest first; a module's items come as `M.x`. At a hole the variables are its goal's; elsewhere some may
    /// be out of scope.
    pub fn names_at(&self, offset: u32) -> Vec<(String, TokenKind)> {
        let hole = self.hole_at(offset);
        let in_the_goal = (hole.iter().flat_map(|(_, goals)| goals))
            .flat_map(|g| g.context.iter().rev().chain(&g.opened))
            .filter(|e| e.in_scope && e.name != "_")
            .map(|e| {
                let name = crate::names::shown(&e.name).into_owned();
                (name, TokenKind::Variable)
            });
        // (a term in the hole may bind variables of its own)
        let not_told =
            |it: &Bound| !it.is_a_variable || hole.is_none_or(|(at, _)| at.start <= it.at);
        let around = block_at(&self.blocks, offset).map_or("", |it| &it.1);
        let in_the_text = (self.bound.iter().rev())
            .filter(|it| it.holds.contains(&offset) && not_told(it))
            .filter(|it| around.starts_with(&*it.within))
            .map(|it| (it.name.clone(), it.kind));
        let mut met = std::collections::BTreeSet::new();
        (in_the_goal.chain(in_the_text))
            .chain(self.names_of_the_header.iter().cloned())
            .filter(|(name, _)| met.insert(name.clone()))
            .collect()
    }

    /// The innermost hole that touches `offset`, with its goals.
    fn hole_at(&self, offset: u32) -> Option<&(Span, Vec<crate::report::Goal>)> {
        (self.goals.iter()).rfind(|(at, _)| at.start <= offset && offset <= at.end)
    }

    /// [`Self::hole_at`], if the author wrote it.
    fn written_hole_at(&self, offset: u32) -> Result<&(Span, Vec<crate::report::Goal>), String> {
        let hole = self.hole_at(offset).ok_or(NO_HOLE)?;
        match self.aside.contains(&hole.0) {
            true => Err("this part doesn't parse. Fix the syntax error first".to_owned()),
            false => Ok(hole),
        }
    }

    /// The hole at `offset`, its goals, and its text on one line. `Err` also if it is inside another hole or has a comment.
    fn hole_to_fill(
        &self,
        text: &str,
        offset: u32,
    ) -> Result<(Span, &[crate::report::Goal], String), String> {
        let (hole, goals) = self.written_hole_at(offset)?;
        if self.is_in_a_probe(*hole) {
            return Err(IN_A_PROBE.to_owned());
        }
        if hole.text(text) != hole.text(&recovery::without_comments(text)) {
            return Err(A_COMMENT.to_owned());
        }
        let lines = in_the_hole(text, *hole).split(['\n', '\t']).map(str::trim);
        Ok((*hole, goals, Vec::from_iter(lines).join(" ")))
    }

    /// Whether `hole` is inside another hole's `{! … !}`.
    fn is_in_a_probe(&self, hole: Span) -> bool {
        (self.goals.iter()).any(|(at, _)| at.start < hole.start && hole.end < at.end)
    }

    /// The clause or case whose right side is `hole`, but for parentheses. `plain`: the text without its comments.
    fn sides_of(&self, plain: &str, hole: Span) -> Option<&Sides> {
        let round = |c: char| c.is_whitespace() || c == '(' || c == ')';
        self.sides.iter().find(|it| {
            let (from, to) = (it.right.start as usize, it.right.end as usize);
            (it.right.start <= hole.start && hole.end <= it.right.end)
                && plain[from..hole.start as usize].chars().all(round)
                && plain[hole.end as usize..to].chars().all(round)
        })
    }

    /// How many node types the info tree holds (tests).
    #[cfg(test)]
    pub(crate) fn info_count(&self) -> usize {
        self.nodes.len()
    }

    /// The resolution rows for the identifier at `offset` — one, or several for an overloaded
    /// constructor name: the rows of the last occurrence starting at or before the offset that
    /// still covers it, the caret just past a name's last character counting as on the name, unless a projection's dot stands there.
    fn refs_at(&self, offset: u32) -> &[Resolution] {
        let rows = rows_at(&self.refs, offset);
        let next = self.tokens.partition_point(|t| t.span.start < offset);
        let a_dot = (self.tokens.get(next))
            .is_some_and(|t| t.span.start == offset && t.kind == TokenKind::Projection);
        match rows.first() {
            Some(row) if a_dot && row.occurrence.end == offset => &[],
            _ => rows,
        }
    }

    /// Where the child lies whose name on its `mod` line holds `offset`, the caret just past the name counting as on it.
    fn child_at(&self, offset: u32) -> Option<&DefSite> {
        let next = (self.children).partition_point(|(at, _)| at.start <= offset);
        let (at, site) = self.children[..next].last()?;
        site.as_ref().filter(|_| offset <= at.end)
    }

    /// The glob whose token holds `offset`. (A token that stands right behind the glob, such as a comment, is asked about at the glob's end.)
    fn glob_at(&self, offset: u32) -> Option<&GlobSeen> {
        let next = (self.globs).partition_point(|glob| glob.at.start <= offset);
        self.globs[..next]
            .last()
            .filter(|glob| offset < glob.at.end || glob.star == Some(offset))
    }

    /// The names `names` of a glob, as an answer gives them.
    fn names_of_a_glob(&self, names: &[NameBrought]) -> Vec<antt_ide::Brought> {
        let told = |n: &NameBrought| antt_ide::Brought {
            name: n.name.clone(),
            kind: n.kind,
            sites: (n.to.iter().filter_map(|to| self.def_site(*to))).collect(),
            unfoldable: n.unfoldable,
        };
        names.iter().map(told).collect()
    }
}

/// [`SurfaceAnalysis::refs_at`] on the resolution table `refs`.
fn rows_at(refs: &[Resolution], offset: u32) -> &[Resolution] {
    let hi = refs.partition_point(|r| r.occurrence.start <= offset);
    let Some(last) = hi.checked_sub(1).map(|k| refs[k]) else {
        return &[];
    };
    if offset > last.occurrence.end {
        return &[];
    }
    // rows are sorted by (start, end): those sharing `last`'s occurrence sit just below `hi`
    let key = |r: &Resolution| (r.occurrence.start, r.occurrence.end);
    let lo = refs[..hi].partition_point(|r| key(r) < key(&last));
    &refs[lo..hi]
}

impl SurfaceAnalysis {
    /// What a name leads to, for the editor: a place in the analyzed file, in an imported module's file, or where its plug-in
    /// places it; for an item of a module that its plug-in fills and gives no place for, the module and the item's whole name; for a
    /// name of the prelude or of a native extension's module, a place in the compiled-in text.
    fn def_site(&self, LeadsTo { site, item }: LeadsTo) -> Option<DefSite> {
        let span = site.span.into();
        if site.file == FILE {
            return Some(DefSite::ThisFile(span));
        }
        if let Some(path) = self.files.get(&site.file).cloned() {
            return Some(DefSite::OtherFile { path, span });
        }
        if let Some((path, span)) = self.placed.get(&site).cloned() {
            return Some(DefSite::OtherFile { path, span });
        }
        if let Some(module) = self.built_modules.get(&site.file).cloned() {
            let name = item.and_then(|g| Some(self.built_items.get(&g)?.name.clone()));
            return Some(DefSite::Built { module, name });
        }
        let native = || {
            let within = |(_, text): &(_, &str)| site.span.end as usize <= text.len();
            self.native_texts.get(&site.file).copied().filter(within)
        };
        let (name, text) = session::builtin_text(site).or_else(native)?;
        Some(DefSite::BuiltIn { name, text, span })
    }
}

/// The matching parentheses of `text` outside `comments`, the lexer's comments and quoted texts (given sorted), as
/// (open, close) byte offsets.
fn paren_pairs(text: &str, comments: &[Span]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut stack = Vec::new();
    let mut next_comment = 0;
    for (i, b) in text.bytes().enumerate() {
        let i = i as u32;
        while next_comment < comments.len() && comments[next_comment].end <= i {
            next_comment += 1;
        }
        if comments
            .get(next_comment)
            .is_some_and(|c| c.start <= i && i < c.end)
        {
            continue;
        }
        match b {
            b'(' => stack.push(i),
            b')' => {
                if let Some(o) = stack.pop() {
                    out.push((o, i));
                }
            }
            _ => {}
        }
    }
    out.sort_unstable();
    out
}

impl SurfaceAnalysis {
    /// `printed` within the caller's own bound on a type's text, if it set one. No one printing passes that bound, but
    /// a signature as written can, and so can a text that joins several readings.
    fn within_the_limit(&self, mut printed: Printed) -> Printed {
        let Some(limit) = self.type_limit.filter(|limit| printed.text.len() > *limit) else {
            return printed;
        };
        let end = (0..=limit)
            .rev()
            .find(|end| printed.text.is_char_boundary(*end))
            .unwrap_or(0);
        printed.text.truncate(end);
        printed.names.retain(|(at, _)| at.end as usize <= end);
        printed.cut = Some(antt_ide::Cut::Caller);
        printed
    }

    /// The names in `printed` for a hover. One whose site the editor has no place for is left out.
    fn names_in(&self, printed: &Printed) -> Vec<antt_ide::NameInText> {
        (printed.names.iter())
            .filter_map(|&(span, site)| {
                let site = self.def_site(site)?;
                Some(antt_ide::NameInText { span, site })
            })
            .collect()
    }

    /// The smallest elaborated node whose span holds `offset` (an empty span holds its start);
    /// on a parenthesis, the node that spans the pair when a tuple or a nested action has one, and
    /// else the largest node the pair encloses — the parenthesized term, which has no node of its own.
    fn node_at(&self, offset: u32) -> Option<(Span, &Printed)> {
        if let Some(&(o, c)) = self.parens.get(&offset) {
            // a tuple literal and a nested action record a node that takes in both delimiters;
            // grouping parentheses record none of their own
            let pair = Span::new(o as usize, c as usize + 1);
            if let Some(ty) = self.node_of(pair) {
                return Some((pair, ty));
            }
            // (the nodes are sorted by where they start)
            let from = self.nodes.partition_point(|(s, _)| s.start <= o);
            let to = self.nodes.partition_point(|(s, _)| s.start <= c);
            if let Some((s, t)) = (self.nodes[from..to].iter())
                .filter(|(s, _)| s.end <= c)
                .max_by_key(|(s, _)| s.end - s.start)
            {
                return Some((*s, t));
            }
        }
        smallest_at(&self.nodes, &self.smallest, offset).map(|(s, t)| (*s, t))
    }

    /// The comment that `offset` lies in.
    fn comment_at(&self, offset: u32) -> Option<antt_ide::Span> {
        let next = self.tokens.partition_point(|t| t.span.start <= offset);
        let before = self.tokens[..next].last()?;
        (before.kind == TokenKind::Comment && offset < before.span.end).then_some(before.span)
    }

    /// The `_` at `offset` that binds something, with the type of what it binds. (A `_` is one byte, and no table of names has it.)
    fn blank_at(&self, offset: u32) -> Option<(Span, &Printed)> {
        let span = Span {
            start: offset,
            end: offset + 1,
        };
        let blank = self.blanks.contains(&span);
        Some((span, self.types.get(&span).filter(|_| blank)?))
    }

    /// The type recorded for the node that stands at exactly `span`.
    fn node_of(&self, span: Span) -> Option<&Printed> {
        let key = |s: &Span| (s.start, s.end);
        let k = self
            .nodes
            .binary_search_by_key(&key(&span), |(s, _)| key(s));
        Some(&self.nodes[k.ok()?].1)
    }
}

/// [`smallest_nodes`]' table, once it is made.
type Stretches = std::sync::OnceLock<Vec<(u32, Option<u32>)>>;

/// The smallest of `nodes` that holds `offset`. The first call fills `table` from `nodes` ([`smallest_nodes`]), so a
/// table goes with one list of nodes and no other.
fn smallest_at<'n, T>(
    nodes: &'n [(Span, T)],
    table: &Stretches,
    offset: u32,
) -> Option<&'n (Span, T)> {
    let table = table.get_or_init(|| smallest_nodes(nodes));
    let stretch = table.partition_point(|(from, _)| *from <= offset);
    Some(&nodes[table[stretch.checked_sub(1)?].1? as usize])
}

/// For each stretch of the text, which of `nodes` is the smallest that holds its offsets: the stretch's first
/// offset and the node's index (`None` where no node holds them), in the text's order; a stretch ends where the
/// next begins. `nodes` are sorted by start, then end. An empty span holds its start, and of two nodes as small
/// the earlier is taken.
fn smallest_nodes<T>(nodes: &[(Span, T)]) -> Vec<(u32, Option<u32>)> {
    let size = |k: u32| nodes[k as usize].0.end - nodes[k as usize].0.start;
    // where each node stops holding offsets, soonest first
    let mut stops: Vec<(u32, u32)> = (nodes.iter().zip(0..))
        .map(|((s, _), k)| (s.end.max(s.start + 1), k))
        .collect();
    stops.sort_unstable();
    let (mut starts, mut stops) = (
        (nodes.iter().zip(0..)).peekable(),
        stops.into_iter().peekable(),
    );
    // the nodes that hold the offset that the walk has come to
    let mut holding = std::collections::BTreeSet::new();
    let mut out: Vec<(u32, Option<u32>)> = Vec::new();
    while let Some(&(stop, _)) = stops.peek() {
        let at = starts.peek().map_or(stop, |((s, _), _)| s.start.min(stop));
        while let Some((_, k)) = stops.next_if(|(stop, _)| *stop == at) {
            holding.remove(&(size(k), k));
        }
        while let Some((_, k)) = starts.next_if(|((s, _), _)| s.start == at) {
            holding.insert((size(k), k));
        }
        let smallest = holding.first().map(|&(_, k)| k);
        if out.last().is_none_or(|(_, was)| *was != smallest) {
            out.push((at, smallest));
        }
    }
    out
}

impl Analysis for SurfaceAnalysis {
    fn diagnostics(&self) -> Vec<Diagnostic> {
        self.diagnostics.clone()
    }
    fn refused(&self) -> Option<String> {
        self.refused.clone()
    }
    fn caught(&self) -> Vec<antt_ide::Caught> {
        self.caught.clone()
    }
    fn answers_at(&self, offset: u32) -> bool {
        let before = self.tokens.partition_point(|it| it.span.start <= offset);
        let a_comment = |it: &Token| it.kind == TokenKind::Comment && offset < it.span.end;
        let holds = |it: &Span| it.start <= offset && offset <= it.end;
        self.typed.as_ref().is_none_or(holds)
            || !self.untyped.iter().any(holds)
            || self.tokens[..before].last().is_some_and(a_comment)
    }
    fn is_long_again(&self, asked: bool) -> bool {
        self.long[usize::from(asked)]
    }
    fn changed_files(&mut self) -> Vec<antt_ide::ReadFile> {
        self.changed_files_in(&mut antt_ide::FilePoll::default())
    }
    fn changed_files_in(&mut self, poll: &mut antt_ide::FilePoll) -> Vec<antt_ide::ReadFile> {
        let read = Vec::from_iter(self.read.iter().filter(|(source, _)| source.changed(poll)));
        let places = (self.project.iter()).flat_map(|project| {
            let all = project
                .looked
                .changed_with(|path| {
                    let key = path.as_os_str();
                    if let Some(kind) = poll.file_types.get(key) {
                        return *kind;
                    }
                    let kind = crate::project::what_is_at(path);
                    poll.file_types.insert(key.to_owned(), kind);
                    kind
                })
                .into_iter();
            all.filter(|(path, _)| *path != project.file)
        });
        (read.iter())
            .map(|(source, import)| antt_ide::ReadFile::Module {
                path: source.path.display().to_string(),
                name: source.name.clone(),
                import: *import,
            })
            .chain(
                (places.filter(|(path, _)| read.iter().all(|it| it.0.path != *path))).map(
                    |(path, name)| antt_ide::ReadFile::Module {
                        path: path.display().to_string(),
                        name,
                        import: None,
                    },
                ),
            )
            .chain(
                (self.interfaces.iter())
                    .filter(|(path, sum)| !crate::interface::still_has(path, sum))
                    .map(|(path, _)| antt_ide::ReadFile::Module {
                        path: path.display().to_string(),
                        name: path.display().to_string(),
                        import: None,
                    }),
            )
            .chain(self.project.as_ref().and_then(Located::changed))
            .collect()
    }
    fn tokens(&self) -> Vec<Token> {
        self.tokens.clone()
    }
    fn other_files(&self) -> Vec<String> {
        let placed = self.placed.sorted().map(|(_, (path, _))| path);
        let children = self.children.iter().filter_map(|(_, site)| match site {
            Some(DefSite::OtherFile { path, .. }) => Some(path),
            _ => None,
        });
        let all: std::collections::BTreeSet<&String> = (self.files.sorted().map(|(_, path)| path))
            .chain(placed)
            .chain(children)
            .collect();
        all.into_iter().cloned().collect()
    }
    fn definition(&self, offset: u32) -> Vec<DefSite> {
        self.refs_at(offset)
            .iter()
            // a hole's row points at itself: there is nowhere to go
            .filter(|r| r.kind != ResKind::Hole)
            .filter_map(|r| {
                self.def_site(LeadsTo {
                    site: r.site,
                    item: r.item,
                })
            })
            // (a name on a `mod` line has no row)
            .chain(self.child_at(offset).cloned())
            .collect()
    }
    fn brings(&self, offset: u32) -> Option<Vec<antt_ide::Brought>> {
        Some(self.names_of_a_glob(&self.glob_at(offset)?.brought))
    }
    fn joins(&self, offset: u32) -> Option<Vec<antt_ide::Brought>> {
        Some(self.names_of_a_glob(&self.glob_at(offset)?.joined))
    }
    fn type_of(&self, chosen: antt_ide::Span) -> Option<Hover> {
        // (a stretch that ends before it begins is none)
        if chosen.end < chosen.start {
            return None;
        }
        // a stretch of a comment is no term
        if (self.comment_at(chosen.start)).is_some_and(|comment| chosen.end <= comment.end) {
            return None;
        }
        // a name alone, or a part of one, answers as it does at a position: as declared, and at this use
        let name = self.refs_at(chosen.start).first().map(|r| r.occurrence);
        if name.is_some_and(|name| chosen.end <= name.end) {
            return self.hover(chosen.start);
        }
        let within = |s: &Span| chosen.start <= s.start && s.end <= chosen.end;
        // (the nodes are sorted by where they start)
        let from = self.nodes.partition_point(|(s, _)| s.start < chosen.start);
        let to = self.nodes.partition_point(|(s, _)| s.start < chosen.end);
        // the stretch's tokens (comments apart, which belong to no term)
        let first = self.tokens.partition_point(|t| t.span.end <= chosen.start);
        let tokens = || {
            (self.tokens[first..].iter())
                .take_while(|t| t.span.start < chosen.end)
                .filter(|t| t.kind != TokenKind::Comment)
        };
        let held = (self.nodes[from..to].iter())
            .filter(|(s, _)| within(s))
            .max_by_key(|(s, _)| s.end - s.start)
            .filter(|(held, _)| {
                tokens().all(|t| held.start <= t.span.start && t.span.end <= held.end)
            });
        // (A node begins and ends at a token of its own. So what must lie in it is the stretch from its first token to its last: a parenthesis at
        // either end, as in `(f a)` of `(f a) b`, is outside every node.)
        let inner = match (tokens().next(), tokens().last()) {
            (Some(first), Some(last)) => (
                first.span.start.max(chosen.start),
                last.span.end.min(chosen.end),
            ),
            _ => (chosen.start, chosen.end),
        };
        let around = || {
            (self.nodes[..to].iter())
                .filter(|(s, _)| s.start <= inner.0 && inner.1 <= s.end)
                .min_by_key(|(s, _)| s.end - s.start)
        };
        let (span, ty) = held.or_else(around)?;
        // (so does a name that was chosen with what stands around it, as in parentheses)
        if self.refs_at(span.start).first().map(|r| r.occurrence) == Some(*span) {
            return self.hover(span.start);
        }
        let ty = self.within_the_limit(ty.clone());
        Some(Hover {
            span: self.whole(*span).into(),
            declared_names: self.names_in(&ty),
            declared: ty.text,
            instantiated: None,
            context: None,
            doc: None,
            instantiated_names: Vec::new(),
            declared_cut: ty.cut,
            instantiated_cut: None,
        })
    }
    fn hover(&self, offset: u32) -> Option<Hover> {
        // a comment starts no term, so it shows nothing, whatever term stands around it
        if self.comment_at(offset).is_some() {
            return None;
        }
        // a hole: its goal — the type (with what is assumed and the boundary to extend) over its
        // context, as the report has it (spec §7.2); inside a probe's CONTENTS (`{! e !}`) a name
        // or subterm of `e` answers for itself, the braces and the rest for the goal
        if let Some((span, gs)) = smallest_at(&self.goals, &self.smallest_goal, offset)
            && !self
                .refs_at(offset)
                .first()
                .is_some_and(|r| r.occurrence.start > span.start && r.occurrence.end < span.end)
            && !self
                .node_at(offset)
                .is_some_and(|(s, _)| s.start > span.start && s.end < span.end)
        {
            // one section per goal (a hole under a disjunction may read differently per branch). A goal's texts are read under its own
            // lines: where the branches' contexts differ, each section begins with its own.
            let lines_of = |g: &crate::report::Goal| -> Vec<String> {
                (g.context.iter().map(crate::report::entry_text))
                    .chain(crate::report::lines_beside_the_context(g))
                    .collect()
            };
            let one_context = gs.iter().all(|g| lines_of(g) == lines_of(&gs[0]));
            let declared = gs
                .iter()
                .map(|g| {
                    let mut d = String::new();
                    if !one_context {
                        lines_of(g)
                            .iter()
                            .for_each(|line| d.push_str(&format!("{line}\n")));
                    }
                    if !g.unfolding.is_empty() {
                        d.push_str(&format!("unfolding {}\n", g.unfolding.join(" ")));
                    }
                    if let Some(phi) = &g.cofibration {
                        d.push_str(&format!("given {phi}\n"));
                    }
                    if !g.boundary.is_empty() {
                        let faces: Vec<String> =
                            g.boundary.iter().map(crate::report::face_text).collect();
                        d.push_str(&format!("boundary {}\n", faces.join(" | ")));
                    }
                    d.push_str(&format!("⊢ {}", crate::report::goal_type_text_behind(g, 2)));
                    let shown = lines_of(g).join("\n") + "\n" + &d;
                    d + &crate::report::line_of_names(g, &shown, 2)
                })
                .collect::<Vec<_>>()
                .join("\n");
            let context = match one_context {
                true => lines_of(&gs[0]),
                false => Vec::new(),
            };
            return Some(Hover {
                span: (*span).into(),
                declared,
                instantiated: None,
                context: (!context.is_empty()).then(|| context.join("\n")),
                doc: None,
                declared_names: Vec::new(),
                instantiated_names: Vec::new(),
                declared_cut: None,
                instantiated_cut: None,
            });
        }
        // a parenthesis answers the term it encloses, even flush against a name (the name
        // table counts the position just past a name as the name's)
        let on_paren = self.parens.contains_key(&offset);
        let refs = if on_paren { &[] } else { self.refs_at(offset) };
        let Some(first) = refs.first() else {
            // not on a name: a `_` that binds answers with the type of what it binds; else the smallest elaborated node
            // around the position (spec §7.3)
            let (span, ty) = self.blank_at(offset).or_else(|| self.node_at(offset))?;
            // (most such texts are one printing, but a `rw`'s is put together)
            let ty = self.within_the_limit(ty.clone());
            return Some(Hover {
                span: span.into(),
                declared_names: self.names_in(&ty),
                declared: ty.text,
                instantiated: None,
                context: None,
                doc: None,
                instantiated_names: Vec::new(),
                declared_cut: ty.cut,
                instantiated_cut: None,
            });
        };
        // every candidate's signature, one per line, while the name is not disambiguated
        let shown: Vec<(&str, Option<antt_ide::Cut>)> = refs
            .iter()
            .filter_map(|r| {
                let built = r
                    .item
                    .and_then(|g| self.built_items.get(&g)?.declared.as_ref());
                match built {
                    Some((declared, cut)) => Some((declared.as_str(), *cut)),
                    // (also what a built module declares and the kernel holds nothing of, such as a tactic)
                    None => Some((self.shown.get(&r.site)?.as_str(), None)),
                }
            })
            .collect();
        // the type at this use: the node recorded at exactly this occurrence (a bare name or
        // constructor checked here — its type with this use's implicits and levels filled in),
        // else, of a name that heads an application, its type at that use, else the name's own entry (a head whose
        // use was not noted, a binder or pattern variable at the place that binds it)
        let at_its_use = self.uses.get(&first.occurrence);
        let instantiated = (self.node_of(first.occurrence))
            .or(at_its_use)
            .or_else(|| self.types.get(&first.occurrence))
            // (a projection `.f` has no node of its own: the smallest around its first character is `t.f`)
            .or_else(|| {
                let projection = self.projections.contains(&first.occurrence);
                let around = self.node_at(first.occurrence.start);
                Some(around.filter(|_| projection)?.1)
            })
            // (a module that is given terms stands for a function of antt's making)
            .filter(|_| first.kind != ResKind::Module)
            .cloned();
        if shown.is_empty() && instantiated.is_none() {
            return None;
        }
        // a variable with no written annotation: its elaborated type is all there is
        let as_written = || {
            // (`cut` speaks of the text's end: a line that is cut and is not the last says so in words)
            let lines = shown.iter().enumerate().map(|(k, (line, cut))| {
                match cut.is_some() && k + 1 < shown.len() {
                    true => format!("{line}{}", antt_text::print::CUT_MARKER),
                    false => line.to_string(),
                }
            });
            Printed {
                text: lines.collect::<Vec<_>>().join("\n"),
                names: Vec::new(),
                cut: shown.last().and_then(|(_, cut)| *cut),
            }
        };
        let (declared, instantiated) = match (shown.is_empty(), instantiated) {
            // (its own type, as its context has it. Beneath it, if that reads otherwise: what its place expects, or, where the variable
            // heads an application, its type at that use)
            (true, Some(t)) => match self.types.get(&first.occurrence) {
                Some(own) => {
                    let there = at_its_use.cloned().unwrap_or(t);
                    (own.clone(), Some(there).filter(|t| t.text != own.text))
                }
                None => (t, None),
            },
            (_, inst) => (as_written(), inst),
        };
        let declared = self.within_the_limit(declared);
        let instantiated = instantiated.map(|t| self.within_the_limit(t));
        Some(Hover {
            span: first.occurrence.into(),
            declared_names: self.names_in(&declared),
            declared_cut: declared.cut,
            instantiated_cut: instantiated.as_ref().and_then(|t| t.cut),
            declared: declared.text,
            instantiated_names: instantiated
                .as_ref()
                .map_or_else(Vec::new, |t| self.names_in(t)),
            instantiated: instantiated.map(|t| t.text),
            context: None,
            doc: None,
        })
    }
}

#[cfg(test)]
mod smallest_nodes_tests {
    use super::{Span, Stretches, smallest_at};

    /// At every offset the table names the node that a pass over all the nodes finds, for spans that nest,
    /// overlap, are empty, and are of one size.
    #[test]
    fn the_table_answers_as_a_pass_over_the_nodes_does() {
        // (a fixed run of small numbers)
        let mut seed = 12345u32;
        let mut below = |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) % n
        };
        for _ in 0..500 {
            let mut nodes: Vec<(Span, ())> = (0..below(12))
                .map(|_| {
                    let start = below(20);
                    let end = start + below(6);
                    (Span { start, end }, ())
                })
                .collect();
            nodes.sort_by_key(|(s, _)| (s.start, s.end));
            nodes.dedup();
            let table = Stretches::new();
            for offset in 0..30 {
                let by_a_pass = (nodes.iter())
                    .filter(|(s, _)| s.start <= offset && offset < s.end.max(s.start + 1))
                    .min_by_key(|(s, _)| s.end - s.start);
                let by_the_table = smallest_at(&nodes, &table, offset);
                assert_eq!(by_the_table, by_a_pass, "at {offset} of {nodes:?}");
            }
        }
    }
}
