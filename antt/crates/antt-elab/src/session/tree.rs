// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The tree of modules (docs/packaging.md §1): which beginning of a `use` path is a module, and
//! who may name it.
//!
//! A module exists because its parent's header says `mod B` or `pub mod B`; a library's root module is named as the
//! library. So the tree is read off headers, with nothing checked, and what a file needs is read off its own
//! header and the tree: of each path, the longest beginning that is a module (as a rule less the last name, if that is to be an item's). The rest of the path is looked up in
//! that module's table by the scope checker.

pub(crate) mod afar;

use super::below::lines_not_pub;
use super::entry::LeafForm;
use super::{ModuleText, Resolve, is_builtin_module};
use crate::artifact::AskedOutside;
use crate::carried::shelf::UNREAD;
use crate::cst::Cst;
use crate::hash::Map;
use crate::message::{OwnScope, PathCame, WhyNot};
use crate::scope::ModuleExports;
use crate::span::Span;
use crate::token::Tokens;
use antt_text::{atoms, show::first_name};
use std::borrow::Cow;

/// One leaf of a `use` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UsePath {
    /// the whole path as written: the paths of the groups around the leaf and its own, joined by dots
    pub whole: String,
    /// how many bytes of `whole` the groups' paths take, the dots between them included (0: no group)
    pub groups: usize,
    /// marked `syntax`: what stands around it is then the module
    pub syntax: bool,
    /// its line is marked `pub`, `unfoldable`
    pub public: bool,
    pub unfoldable: bool,
    /// for each beginning of `whole`, by its number of segments less one, where it ends
    /// ([`crate::cst::UseLeaf::place_of`])
    pub places: Vec<Span>,
    /// the name that the leaf brings: its `as` name, or else the path's last segment. If the whole path is a module, that is the
    /// module's qualifier. (Of a dotted name of the text, [`UsePath::read_as_a_path`]: empty. So too of a glob, which brings no one name.)
    pub local: String,
    /// the text has `package.` before it, which is left out of `whole`: it begins at the libraries. Nothing that the header brings hides its first segment, and that segment is
    /// no module of the file's own library
    pub rooted: bool,
    /// it is a leaf of a `use` line that stands in a text: not a line that is given as data, and not a dotted name of a term
    pub leaf_of_a_text: bool,
    /// It is stated for the terms of a module that is filled ([`crate::plugin::BuiltModule::reads`]): it makes an edge, and brings no name. Its first name is a library's, `rooted`
    /// or not: it is not read in the module's own scope
    pub for_a_term: bool,
    /// It is a dotted name of a declaration ([`UsePath::read_as_a_path`]). Its last name is an item's, whatever the tree has so spelled: a module cannot stand where an item is wanted. So the
    /// module that it leads to is sought among the names before the last. (Not below `Prim`, where a name that is all a native extension's module is told of the extension.)
    pub ends_in_an_item: bool,
    /// what its last name is to be, if it says so. (Of a glob: the name before the `.*`.) An item's name is no step behind a row ([`Tree::find`])
    pub form: Option<LeafForm>,
    /// the name that it brings may pass levels ([`Cst::leaves_that_may_pass`])
    pub may_pass: bool,
    /// the named block in which its line stands ([`Cst::blocks_of_the_header`])
    pub block: Option<String>,
}

/// What antt asked of `mounts` to write the whole name `whole`. A checked file that keeps it goes when that path moves.
pub(crate) fn asked_to_write(
    mounts: &antt_text::show::Mounts,
    whole: &str,
) -> Option<AskedOutside> {
    (!mounts.is_empty()).then(|| AskedOutside::Written(whole.into(), mounts.written(whole).into()))
}

/// What the graph knows an edge by. (A large check holds millions of these, so copies of one share its names.)
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Link(std::sync::Arc<Linked>);

impl std::ops::Deref for Link {
    type Target = Linked;
    fn deref(&self) -> &Linked {
        &self.0
    }
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Linked {
    /// a path that the file may write, from a library on
    pub written: String,
    /// The module to which it leads, if it goes through rows. (And of a part's import, which nobody wrote.)
    pub behind: Option<String>,
}

impl Link {
    pub(crate) fn new(written: String, behind: Option<String>) -> Link {
        Link(Linked { written, behind }.into())
    }

    pub(crate) fn written(module: &str) -> Link {
        Link::new(module.to_string(), None)
    }

    /// The whole name of the module to which it leads, or was to lead.
    pub(crate) fn module(&self) -> &String {
        self.behind.as_ref().unwrap_or(&self.written)
    }

    /// Equal for the copies of one link; while it lives, no other link has it.
    pub(crate) fn address(&self) -> usize {
        std::sync::Arc::as_ptr(&self.0) as usize
    }

    pub(crate) fn lent(&self) -> (&str, &str) {
        (&self.written, self.module())
    }

    /// The path and the module of a word of a checked file's `imports-written` line, as `Display` writes it.
    pub(crate) fn read(word: &str) -> (&str, &str) {
        word.split_once("..").unwrap_or((word, word))
    }
}

/// The path, and behind two dots the module if that is another: no name is empty.
impl std::fmt::Display for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.behind {
            Some(module) => write!(f, "{}..{module}", self.written),
            None => f.write_str(&self.written),
        }
    }
}

impl UsePath {
    /// A dotted name of the text `src` that the scope checker read as a path (`crate::scope::Asked::paths`). A term may name an item by the whole
    /// path of its module, with no `use` line, or by a path that goes down from a module's qualifier to a module below it:
    /// so such a name may begin with a module that the file needs ([`Tree::find_mentioned`]). `None`: it has no dot.
    pub(crate) fn read_as_a_path(src: &str, read: &crate::scope::PathRead) -> Option<UsePath> {
        let count = read.names.split('.').count();
        // (Where each beginning of it ends. A name that a plug-in made stands nowhere in the text as it is spelled: then the place that it
        // was read at stands for each.)
        let names: Vec<_> = match read.at.holds_in(src) {
            true => (crate::token::segments(src, read.at))
                .skip(read.rooted as usize)
                .collect(),
            false => Vec::new(),
        };
        let as_written =
            names.len() == count && (names.iter().map(|n| &*n.text)).eq(read.names.split('.'));
        (count > 1).then(|| UsePath {
            may_pass: false,
            block: None,
            whole: atoms::canonical(&read.names).into_owned(),
            groups: 0,
            syntax: false,
            public: false,
            unfoldable: false,
            places: match as_written {
                true => (names.iter().map(|n| names[0].span.join(n.span))).collect(),
                false => vec![read.at; count],
            },
            local: String::new(),
            rooted: read.rooted,
            leaf_of_a_text: false,
            for_a_term: false,
            ends_in_an_item: true,
            form: Some(LeafForm::Item),
        })
    }

    /// [`UsePath::read_as_a_path`] of each of `read`, each spelling once.
    pub(crate) fn all_read_as_paths(src: &str, read: &[crate::scope::PathRead]) -> Vec<UsePath> {
        let mut seen: crate::hash::TextSet<(bool, &str)> = Default::default();
        (read.iter())
            .filter(|path| seen.insert((path.rooted, path.names.as_str())))
            .filter_map(|path| UsePath::read_as_a_path(src, path))
            .collect()
    }

    /// How the path came to antt.
    fn came(&self) -> PathCame {
        match (self.rooted, self.leaf_of_a_text || self.local.is_empty()) {
            (true, true) => PathCame::BehindPackage,
            (true, false) => PathCame::AsData,
            (false, _) => PathCame::Plain,
        }
    }

    fn place_of(&self, name: usize) -> Span {
        (self.places.get(name).or(self.places.last()).copied()).unwrap_or_default()
    }

    /// What the walk found for this path.
    fn found(&self, written: String, module: Result<String, WhyNot>, public: bool) -> Found {
        let last = written.split('.').count() - 1;
        Found {
            at: self.place_of(last),
            names: last + 1,
            all: module.is_ok() && written == self.whole,
            written,
            module,
            public,
            behind_a_row: false,
            holders: Vec::new(),
            from_below: Vec::new(),
            denotes: None,
            unseen: false,
            ends_in: None,
        }
    }
}

/// A child of a module, as its parent declares it: what a `mod` line says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Child {
    /// its name under the parent: the last segment of the child's own name
    pub name: String,
    /// the line is marked `pub`: whoever can name the parent can name the child. Else only the parent can, and the modules
    /// below the parent
    pub public: bool,
}

impl Child {
    /// A child with these fields. Unlike a struct literal, this call goes on compiling when `Child` gains a field.
    pub fn new(name: impl Into<String>, public: bool) -> Child {
        Child {
            name: name.into(),
            public,
        }
    }

    /// The children of the module `parent` in the tree that holds the modules `modules`, each given by its whole name, and a
    /// node above each of them, with every child `pub`: for whoever holds a plain list of modules that are open to all.
    pub fn among<'m>(modules: impl IntoIterator<Item = &'m str>, parent: &str) -> Vec<Child> {
        let below = |module: &'m str| module.strip_prefix(parent)?.strip_prefix('.');
        let mut names: Vec<&str> = (modules.into_iter().filter_map(below))
            .map(|rest| rest.split('.').next().unwrap_or(rest))
            .collect();
        names.sort_unstable();
        names.dedup();
        let child = |name: &str| Child {
            name: name.to_string(),
            public: true,
        };
        names.into_iter().map(child).collect()
    }
}

impl OwnScope {
    /// Of the parsed text: its children, what the leaves of its header bring, as the loader itself has that ([`Header::bringing`]), and what it declares. `given`: what the scope has
    /// that the text does not show, as far as the caller knows it: the module's children that are given and not declared by `mod` lines, and what its globs bring.
    pub(crate) fn of_a_text(src: &str, toks: &Tokens, cst: &Cst, given: &[String]) -> OwnScope {
        let header = Header::of_cst(src, toks, cst);
        let declared = cst.declares().into_iter().map(|name| toks.text(src, name));
        OwnScope::of(
            (header.mods.iter().map(|child| child.name.clone()))
                .chain(given.iter().cloned())
                .chain(
                    (header.bringing(|_| true).into_sorted())
                        .filter(|it| it.0.0.is_none())
                        .map(|it| it.0.1.to_string()),
                )
                .chain(declared.map(str::to_string)),
        )
    }
}

/// What a file's header says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Header {
    pub paths: Vec<UsePath>,
    /// the `mod` lines
    pub mods: Vec<Child>,
    /// the text holds nothing else: it declares nothing
    pub alone: bool,
    /// it was read off a text, and is not made of lines that are given as data. Only a text's own paths are read in the module's scope
    pub of_a_text: bool,
}

impl Header {
    /// The header of a module that is filled: its `use` lines, and then the leaves that are stated for its terms.
    fn of_what_is_stated(stated: &crate::plugin::Stated) -> Header {
        use super::entry::GuestBrings;
        let for_a_term = |whole: String, module: usize, syntax: bool, rooted: bool| UsePath {
            may_pass: false,
            block: None,
            whole,
            groups: module,
            syntax,
            public: false,
            unfoldable: false,
            places: Vec::new(),
            // (it brings no name: [`Header::bringing`])
            local: String::new(),
            rooted,
            leaf_of_a_text: false,
            for_a_term: true,
            ends_in_an_item: false,
            form: Some(LeafForm::Item),
        };
        let reads = stated.reads.iter().map(|leaf| {
            let names: Vec<_> = leaf.path.iter().map(|n| n.canonical()).collect();
            let path = names.join(".");
            match &leaf.brings {
                GuestBrings::Syntax { name, .. } => {
                    for_a_term(format!("{path}.{name}"), path.len(), true, leaf.rooted)
                }
                GuestBrings::Module { .. } => UsePath {
                    form: Some(LeafForm::Module),
                    ..for_a_term(path, 0, false, leaf.rooted)
                },
                _ => for_a_term(path, 0, false, leaf.rooted),
            }
        });
        let mut header = Header::of_lines(&stated.uses);
        header.paths.extend(reads);
        header
    }

    /// The header that has the leaves `uses` and nothing else.
    fn of_lines(uses: &[super::entry::UseLine]) -> Header {
        let path = |u: &super::entry::UseLine| UsePath {
            // (a path that is given as a string may have the marks of an escape)
            whole: atoms::canonical(&u.path).into_owned(),
            groups: 0,
            syntax: false,
            public: u.public,
            unfoldable: u.unfoldable,
            places: vec![u.at; u.path.split('.').count()],
            local: match &u.rename {
                Some(rename) => rename.canonical().to_string(),
                None => atoms::canonical(u.path.rsplit('.').next().expect("a path has a segment"))
                    .into_owned(),
            },
            // (what is handed over as data meets no scope)
            rooted: true,
            leaf_of_a_text: false,
            for_a_term: false,
            ends_in_an_item: false,
            form: u.form,
            block: None,
            may_pass: u.applied.as_ref().is_some_and(|(names, it)| {
                let item = usize::from(u.form == Some(LeafForm::Item));
                let behind = u.path.split('.').count().saturating_sub(*names);
                !it.is_empty() && (!it.is_same() || behind > item)
            }),
        };
        Header {
            paths: uses.iter().map(path).collect(),
            ..Header::default()
        }
    }

    /// The header that has those of a host's leaves which bring items. Their paths meet no scope.
    pub(crate) fn of_items_among(leaves: &[super::entry::GuestUse]) -> Header {
        let path = |leaf: &super::entry::GuestUse| {
            let super::entry::GuestBrings::Item { rename } = &leaf.brings else {
                return None;
            };
            let plain = |name: &crate::names::Name| atoms::plain(name.canonical()).into_owned();
            Some(UsePath {
                may_pass: false,
                block: None,
                whole: Vec::from_iter(leaf.path.iter().map(plain)).join("."),
                groups: 0,
                syntax: false,
                public: false,
                unfoldable: false,
                places: leaf.places.clone(),
                local: plain(rename.as_ref().or(leaf.path.last())?),
                rooted: true,
                leaf_of_a_text: !leaf.places.is_empty(),
                for_a_term: false,
                ends_in_an_item: false,
                form: Some(LeafForm::Item),
            })
        };
        Header {
            paths: leaves.iter().filter_map(path).collect(),
            ..Header::default()
        }
    }

    /// The leaves that bring a name, by their block and that name, each by its place in `paths`. Not a leaf marked `syntax`, which brings no name. Nor a glob: the header does not show what it brings. Only names for which `such` holds.
    fn bringing(&self, such: impl Fn(&str) -> bool) -> Map<(Option<&str>, &str), Vec<usize>> {
        let mut bringing: Map<_, Vec<usize>> = Map::default();
        for (k, path) in self.paths.iter().enumerate() {
            if !path.syntax && !path.local.is_empty() && such(&path.local) {
                let key = (path.block.as_deref(), path.local.as_str());
                bringing.entry(key).or_default().push(k);
            }
        }
        bringing
    }

    /// From the parsed text.
    pub(crate) fn of_cst(src: &str, toks: &Tokens, cst: &Cst) -> Header {
        Header::with_the_leaves(src, toks, cst, &cst.uses())
    }

    /// [`Header::of_cst`], with these leaves for its `use` lines'.
    pub(crate) fn with_the_leaves(
        src: &str,
        toks: &Tokens,
        cst: &Cst,
        leaves: &[crate::cst::UseLeaf],
    ) -> Header {
        let may_pass = cst.leaves_that_may_pass(src, toks);
        // (and the lines of the blocks below the header, but for those that begin at such a block)
        let blocks = cst.blocks_of_the_header();
        let names = crate::hash::TextSet::from_iter(blocks.iter().map(|it| toks.text(src, it.0)));
        let inside = blocks.iter().flat_map(|(name, lines)| {
            let leaves = lines.iter().flat_map(|it| it.2.leaves(false, false));
            leaves.map(|leaf| (leaf, Some(toks.text(src, *name).to_string())))
        });
        let inside = inside.filter(|(it, _)| {
            it.rooted(src, toks)
                || !names.contains(antt_text::show::first_name(&it.whole(src, toks)))
        });
        let paths: Vec<UsePath> = (leaves.iter().map(|leaf| (leaf.clone(), None)).chain(inside))
            .map(|(leaf, block)| {
                let whole = leaf.whole(src, toks);
                let own = toks.text(src, leaf.path).len();
                UsePath {
                    groups: (whole.len() - own).saturating_sub(1),
                    whole,
                    syntax: leaf.syntax,
                    public: leaf.public,
                    unfoldable: leaf.unfoldable,
                    places: leaf.places(src, toks),
                    local: match leaf.glob(src, toks) {
                        true => String::new(),
                        false => (toks.text(src, leaf.local()).rsplit('.').next())
                            .expect("a path has a segment")
                            .to_string(),
                    },
                    rooted: leaf.rooted(src, toks),
                    leaf_of_a_text: true,
                    for_a_term: false,
                    ends_in_an_item: false,
                    form: Some(match leaf.groups.is_empty() || leaf.glob(src, toks) {
                        true => LeafForm::Module,
                        false => LeafForm::Item,
                    }),
                    may_pass: may_pass.binary_search(&leaf.path).is_ok(),
                    block,
                }
            })
            .collect();
        let mods = (cst.mods().into_iter())
            .map(|(name, public)| Child {
                name: toks.text(src, name).to_string(),
                public,
            })
            .collect();
        let alone = (cst.file.iter()).all(|d| {
            let mut d = *d;
            while let crate::cst::Decl::Marked { inner, .. } = cst.decl(d) {
                d = *inner;
            }
            match cst.decl(d) {
                line if line.is_of_the_header() || cst.is_scanned(d) => true,
                crate::cst::Decl::Module { body, .. } => {
                    cst.module_line().is_some() && body.items.iter().all(|d| cst.is_scanned(*d))
                }
                _ => false,
            }
        });
        Header {
            paths,
            mods,
            alone,
            of_a_text: true,
        }
    }

    /// From the text's header alone, read by the lexer and the parser that read the whole text: what
    /// [`Header::of_cst`] gives for a text that parses, since the parser takes a `use` or a `mod` only there. `Err`: the header
    /// itself cannot be read, or there was no stack left to read it with.
    pub(crate) fn scanned(src: &str, stack: antt_terms::StackBudget) -> Result<Header, Unread> {
        let said = |e: crate::error::SyntaxError| match e.kind {
            crate::error::SyntaxErrorKind::ResourceLimit => Unread::NoStack,
            _ => Unread::Said(e.render(src)),
        };
        // (no use of imported syntax stands in a header, so no plug-in is asked anything)
        let guests = crate::token::Guests::none_on(stack);
        let toks = crate::token::lex_header(src, guests).map_err(said)?;
        let toks = crate::layout::layout(src, toks).map_err(said)?;
        let cst = crate::parse::parse(src, &toks, stack).map_err(said)?;
        // (the header's tokens end where the text does only if nothing but the header is there)
        let to_the_end = toks
            .toks
            .last()
            .is_some_and(|eof| eof.span.start as usize == src.len());
        Ok(Header {
            alone: to_the_end,
            ..Header::of_cst(src, &toks, &cst)
        })
    }
}

/// Why a header was not read ([`Header::scanned`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Unread {
    /// the text's own fault, in the words that a check of it would print
    Said(String),
    /// the reader ran out of stack, because the caller stood deep in a chain of modules, which says nothing of the text
    NoStack,
}

/// [`Unread::NoStack`].
#[derive(Debug)]
pub(crate) struct NoStack;

/// The beginning of a path that is a module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    /// What the file's edge and the scope checker know the module by: the beginning as it is written, which starts at a library. Where the path's first name is read in the
    /// writer's own scope, what it stands for there is put in its place: `kid.a` in `c.M` is `c.M.kid.a` ([`Nearer`]). So one key never means two
    /// modules. Where no beginning is a module, the beginning at which the walk failed
    pub written: String,
    /// how many names of the path as it is written that beginning takes. (One, where it ends inside what the first name stands for.)
    pub names: usize,
    /// the beginning is all of the path: the leaf brings the module itself
    pub all: bool,
    /// where `written` ends in the text ([`UsePath::places`]): where the scope checker reports the module
    pub at: Span,
    /// the module's name, or why the path names none that the file may name
    pub module: Result<String, WhyNot>,
    /// whether everybody who can name the module's parent can name the module: its `mod` line is marked `pub`. So it
    /// is for a module that has no such line: a library's root, a built-in module. `pub use` passes on no other
    pub public: bool,
    /// The beginning goes through a row that denotes a module, and down from there by a `mod` line: `lib.m.PP.B` is `lib.p.B`, where `lib.m` says `pub use lib.p as PP`. The file may be
    /// unable to write the module's own name: its library need not declare `lib`, and a module above `lib.p` may be private
    pub behind_a_row: bool,
    /// the modules that have those rows, each with the mark of its `mod` line; and where the path is told to lead ([`Tree::is_told`])
    pub holders: Vec<(Link, bool)>,
    /// the modules that rows denote and that the file stands below, so that it sees more of them than the rows show
    pub from_below: Vec<String>,
    /// the module that the last row denotes, if the path ends at a row and that was asked ([`Tree::rows_of`]). Of a glob: the module before the `.*`
    pub denotes: Option<String>,
    /// the path goes on behind a part, which shows no rows: where it ends cannot be seen
    pub unseen: bool,
    /// the last module that has no child of the path's next name, which may be a named block's
    pub ends_in: Option<String>,
}

impl Found {
    /// The paths of its edges, each with the mark of the module's `mod` line, and with what makes the edge: its link, and why it fails if it does.
    pub(crate) fn links(
        &self,
    ) -> impl Iterator<Item = (&String, bool, impl FnOnce() -> (Link, Result<(), WhyNot>))> {
        let behind = self.module.as_ref().ok().filter(|_| self.behind_a_row);
        let holders = (self.holders.iter())
            .map(|(link, public)| (&link.written, link.behind.as_ref(), None, *public));
        let it = (
            &self.written,
            behind,
            self.module.as_ref().err(),
            self.public,
        );
        let above = (self.from_below.iter()).map(|module| (module, None, None, true));
        (holders.chain([it]).chain(above)).map(|(written, behind, why, public)| {
            (written, public, move || {
                let link = Link::new(written.clone(), behind.cloned());
                (link, why.cloned().map_or(Ok(()), Err))
            })
        })
    }
}

/// The rows of a module that denote modules, as its header shows them: by the row's name, the module, and whether the row is `pub`.
/// `None` for the module: it is [`Found::unseen`].
type Rows = std::sync::Arc<Map<String, (Option<String>, bool)>>;

/// What the first name of a `use` path stands for, where it is read in the scope of the module that writes the path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Nearer {
    /// A path from a library's name on: the whole name of a child of the module, or the path of the leaf that brings the name, with that leaf's own first name read in the same
    /// way. So `use Q.{x}` beside `use c.M as Q` is read as `use c.M.{x}` is.
    pub path: String,
    /// where `path` is a module, and another leaf brings an item under the same name: the item's path
    pub item: Option<String>,
    /// `path` is a module's
    pub a_module: bool,
    /// the name is also that of a library which the module may name, and which is covered here: a refusal of the path says so
    pub covers_a_library: bool,
}

/// For each leaf of a header whose first name is read in the module's own scope, by the place of the leaf's own part of the path (the last of [`UsePath::places`]): what that name
/// stands for. It goes by the leaf and not by the spelling: in `use c.M as c` the first name is the library's, and in a line `use c.{x}` beside it the first name is that alias.
/// And, by its place, for each dotted name of the text whose first name is read so and is a library's too ([`Tree::find_mentioned`]), for the words of a refusal.
pub(crate) type Heads = Map<Span, Nearer>;

/// What a first name stands for that the leaves `leaves` bring: each given by what the walk found for it, its path from a library's name on, and whether it stands in no braces. `None`:
/// no leaf brings it. As a rule there is one. An item and a module may share a name, and then a path goes on from the module, unless the scope checker finds that
/// the item has the next name for a member. A leaf in no braces names a module, also one that is no module by `mod` lines and is passed on by a row. Of other
/// leaves that share a name the scope checker refuses all but the first. `Err`: a leaf that brings it is refused, and why.
fn brought_by<'f>(
    leaves: impl Iterator<Item = (&'f Found, &'f str, bool)>,
) -> Option<Result<Nearer, WhyNot>> {
    let (mut module, mut item) = (None, None);
    for (found, whole, bare) in leaves {
        match &found.module {
            Err(why) => return Some(Err(why.clone())),
            Ok(_) if found.all || bare => module = module.or(Some(whole)),
            Ok(_) => item = item.or(Some(whole)),
        }
    }
    let nearer = |path: &str, item: Option<&str>| Nearer {
        path: path.to_string(),
        item: item.map(str::to_string),
        a_module: module.is_some(),
        covers_a_library: false,
    };
    match (module, item) {
        (Some(module), item) => Some(Ok(nearer(module, item))),
        (None, Some(item)) => Some(Ok(nearer(item, None))),
        (None, None) => None,
    }
}

/// A text whose header the tree was read from. A verdict rests on it as it rests on the texts of the modules that
/// were checked, so a session that stays, an editor's, holds the file on disk to it in the same way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderRead {
    /// the module's name
    pub name: String,
    /// the file that holds the text. `None` for a text that is held in memory, and for a plug-in's, which need not be its
    /// file's own ([`crate::plugin::Plugin::place`]): no file is held to it
    pub path: Option<std::path::PathBuf>,
    /// [`ModuleText::source_hash`]
    pub hash: String,
}

impl HeaderRead {
    /// That the header of `text` was read, of which `look` was made.
    fn of(text: &ModuleText, look: &Look) -> HeaderRead {
        HeaderRead {
            name: text.name.clone(),
            path: text.path.clone().filter(|_| text.plugin.is_none()),
            hash: look.hash.clone(),
        }
    }
}

/// The entry of [`crate::interface::Texts`] for `module`, or `None` if it has no text and nothing is mounted in it. `hash`: of its text, if it has one.
pub(super) fn as_listed(
    module: &str,
    hash: Option<String>,
    resolve: &mut Resolve<'_>,
) -> Option<String> {
    // (so that the resolver knows its library)
    _ = resolve.named_whole(module);
    let (names, mounts) = (resolve.may_begin_with(module), resolve.mounts(module));
    let below = (mounts.children.iter()).filter(|it| first_name(&it.0) == module);
    let below = std::collections::BTreeSet::from_iter(below);
    let all = format!("{hash:?} {names:?} {:?} {below:?}", &*mounts.top);
    (hash.is_some() || !below.is_empty()).then(|| crate::artifact::sha256(all.as_bytes()))
}

/// A module's children, or why they cannot be seen. They stand in the order of their names ([`by_name`]), so that one is
/// found ([`line_of`]) without a walk of them all: a library's root may list thousands.
type Children = Result<std::sync::Arc<[Child]>, String>;

/// [`super::Modules::mounts`] and [`super::Modules::may_begin_with`]
type OfTheWriter = (
    std::sync::Arc<antt_text::show::Mounts>,
    Option<std::sync::Arc<[String]>>,
);

/// The text of the module `module`. A `use` line may name a built-in module, and a resolver is asked only for names that it gave out ([`super::Modules::read`]).
fn text_of(module: &str, resolve: &mut Resolve<'_>) -> Result<ModuleText, String> {
    match antt_text::show::first_name(module) == super::PRIM_MODULE_NAME {
        true => Err("it is one of antt's built-in modules, which have no file".to_string()),
        false => resolve.read(module),
    }
}

/// `mods` in the order of the names; of two lines for one name the one written first stands first.
fn by_name(mut mods: Vec<Child>) -> Vec<Child> {
    mods.sort_by(|a, b| a.name.cmp(&b.name));
    mods
}

/// That the header of the module `parent` cannot be read, so that nobody can tell whether it has the child `child`. The names as a text must write them.
fn cannot_be_seen(parent: &str, child: &str, why: &dyn std::fmt::Display) -> String {
    let (parent, child) = (crate::names::written(parent), crate::names::written(child));
    format!(
        "whether `{parent}` has a child module `{child}` cannot be seen: module `{parent}`: {why}"
    )
}

/// The first line written for `child` among `children`, which are [`by_name`].
fn line_of<'c>(children: &'c [Child], child: &str) -> Option<&'c Child> {
    let at = children.partition_point(|c| c.name.as_str() < child);
    children.get(at).filter(|c| c.name == child)
}

/// What has been seen through one resolver ([`crate::session::Modules::kept`]): of files, and of what plug-ins answered. Every
/// [`Tree`] that asks through that resolver is answered from here, so each thing is found out once for a resolver and not once for each tree.
/// It is as good as the files were when they were read: whoever keeps it after they may have changed empties it
/// first ([`Kept::forget`]). A copy of a resolver has a copy of it.
/// The files' texts are kept by one made for a run ([`Kept::for_a_run`]; [`crate::session::check_project`]), and by any other during
/// a check ([`Kept::keeps_texts`]). Else each text is read when asked for.
#[derive(Clone, Default)]
pub struct Kept {
    /// by module: its children or why they cannot be seen, and the text that they were read from, if from one
    children: Map<String, Seen>,
    /// by name: what its plug-in answered when it was asked for the module ([`crate::plugin::Plugin::module`]), so that the
    /// thread that checks asks once; with the text that the host's resolver gave for a module that is not built, or its refusal
    supplied: Map<String, Box<Result<ModuleText, crate::plugin::NotSupplied>>>,
    /// by module: its file's text as it was first read, and what was made of it. `None`: texts are not kept
    sources: Option<Map<String, Source>>,
    /// `sources` are another resolver's, and none is added ([`Kept::lent`])
    lent: bool,
    /// by path: what was read ahead ([`ReaderAhead`])
    ahead: OfThisCheck,
    /// while texts are kept: why a module's file could not be read (`true`), or why it is no module, as that was first found
    missing: Map<(String, bool), String>,
    /// while texts are kept: what stood at a path when it was first looked at
    paths: Map<std::path::PathBuf, Option<std::fs::FileType>>,
    pub(super) looked: crate::project::Looked,
    /// by the library that a path is written in, then by the path: what it names
    /// ([`crate::session::ProjectModules`]'s `resolve`)
    named: Map<usize, Map<String, Named>>,
}

/// A text, its hash, and its header if that was scanned. `None`: the resolver has the text.
type Read = Option<(std::sync::Arc<str>, String, Option<std::sync::Arc<Header>>)>;
type Ahead = std::sync::Mutex<Map<std::path::PathBuf, Read>>;

/// A copy has none of it, since a file may be another by the time that the copy is asked.
#[derive(Default)]
struct OfThisCheck(std::sync::Arc<Ahead>);

impl Clone for OfThisCheck {
    fn clone(&self) -> OfThisCheck {
        OfThisCheck::default()
    }
}

fn held<T>(it: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    it.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A file's text as it was first read.
#[derive(Clone)]
struct Source {
    path: std::path::PathBuf,
    src: std::sync::Arc<str>,
    /// made when first asked for ([`Look::of`]), unless it was read ahead
    look: Option<Look>,
    /// likewise ([`hash_of`])
    hash: Option<String>,
}

/// What is made of a module's text before anything of it is checked.
#[derive(Clone, Debug)]
pub(crate) struct Look {
    /// [`ModuleText::source_hash`]
    pub hash: String,
    /// what its header says, or why that cannot be read, in the words that a check of the text would print
    pub header: Result<std::sync::Arc<Header>, String>,
}

/// What a path names: the module's name and the module, or why it names none.
pub(crate) type Named = Result<(String, crate::project::ModuleRef), WhyNot>;

/// A module's children or why they cannot be seen, and the text that they were read from, if from one.
type Seen = (Result<Vec<Child>, String>, Option<Box<HeaderRead>>);

/// What the header of a text says of the module's children, or why it cannot be read, and which text that was
/// ([`Tree::seen`]).
type Handed = (Result<Vec<Child>, String>, HeaderRead);

impl Kept {
    /// For one run, in which each file is to be read once and seen in one state: it keeps the files' texts too.
    pub(crate) fn for_a_run() -> Kept {
        Kept {
            sources: Some(Map::default()),
            ..Kept::default()
        }
    }

    /// For another resolver of the same project: the texts that are kept so far, so that it need not read them again.
    pub(crate) fn lent(&self) -> Kept {
        Kept {
            sources: self.sources.clone(),
            lent: true,
            ..Kept::default()
        }
    }

    /// Says whether texts are kept from here on, and gives what held until now. What was kept goes with a no. At any change only the children stay that were given, and not read off a text: a file may be another when it is next read.
    pub(crate) fn keeps_texts(&mut self, keeps: bool) -> bool {
        let kept = self.sources.take();
        let did = kept.is_some();
        self.sources = keeps.then(|| kept.unwrap_or_default());
        (self.children).retain(|_, (seen, from)| did == keeps || seen.is_ok() && from.is_none());
        self.missing.retain(|_, _| keeps);
        self.paths.retain(|_, _| keeps);
        if !keeps {
            self.forget_what_was_read_ahead();
        }
        did
    }

    pub(crate) fn missing(&self, module: &str, to_read: bool) -> Option<String> {
        let none = self.missing.is_empty();
        (!none).then(|| self.missing.get(&(module.to_string(), to_read)).cloned())?
    }

    pub(crate) fn keep_missing(&mut self, module: &str, to_read: bool, why: &str) {
        if self.sources.is_some() {
            (self.missing).insert((module.to_string(), to_read), why.to_string());
        }
    }

    pub(crate) fn what_is_at(
        &mut self,
        module: &str,
        path: &std::path::Path,
    ) -> Option<std::fs::FileType> {
        if let Some(known) = self.paths.get(path) {
            return *known;
        }
        let now = self.looked.at(module, path);
        if self.sources.is_some() {
            self.paths.insert(path.to_path_buf(), now);
        }
        now
    }

    pub fn forget(&mut self) {
        *self = match self.sources {
            Some(_) => Kept::for_a_run(),
            None => Kept::default(),
        };
    }

    /// The text of the module `module`'s file and where it lies, if it is kept.
    pub(crate) fn text(&self, module: &str) -> Option<(&std::path::Path, &std::sync::Arc<str>)> {
        (self.sources.as_ref()?.get(module)).map(|s| (s.path.as_path(), &s.src))
    }

    /// The file of the module `module`, at `path`, has been read.
    pub(crate) fn keep_text(
        &mut self,
        module: &str,
        path: &std::path::Path,
        src: &std::sync::Arc<str>,
    ) {
        if let Some(sources) = self.sources.as_mut().filter(|_| !self.lent) {
            let ahead = held(&self.ahead.0)
                .insert(path.to_path_buf(), None)
                .flatten();
            let ahead = ahead.filter(|it| std::sync::Arc::ptr_eq(&it.0, src));
            let source = Source {
                path: path.to_path_buf(),
                src: std::sync::Arc::clone(src),
                look: ahead.clone().and_then(|(_, hash, header)| {
                    let header = Ok(header?);
                    Some(Look { hash, header })
                }),
                hash: ahead.map(|it| it.1),
            };
            sources.insert(module.to_string(), source);
        }
    }

    /// What was kept of the text of `module` goes.
    pub(super) fn forget_the_text(&mut self, module: &str) {
        self.children.remove(module);
        self.supplied.remove(module);
        (self.sources.iter_mut()).for_each(|all| _ = all.remove(module));
    }

    /// Whether a file that was read or looked for is another now, but for the one at `but`, or could not be read.
    pub(super) fn has_changed(&self, but: &std::path::Path, helpers: usize) -> bool {
        let all = self.sources.iter().flat_map(|all| all.sorted());
        let all = Vec::from_iter(all.map(|it| it.1).filter(|it| it.path != but));
        // (a read of a FIFO would wait for ever)
        let same = |it: &Source| {
            it.path.is_file() && std::fs::read(&it.path).is_ok_and(|now| now == it.src.as_bytes())
        };
        self.looked.changed().iter().any(|it| it.0 != but)
            || self.missing.sorted().any(|it| it.0.1)
            || super::side_by_side(helpers, all, same).contains(&false)
    }

    /// Drops what was read ahead so far and not asked for.
    pub(super) fn let_go_of_what_was_read_ahead(&mut self) {
        *held(&self.ahead.0) = Map::default();
    }

    /// The same, and what jobs that still run will read is not seen.
    pub(super) fn forget_what_was_read_ahead(&mut self) {
        self.ahead = Default::default();
    }

    /// The text of the file at `path`: as it was read ahead, or else as it is now.
    pub(crate) fn read(&self, path: &std::path::Path) -> std::io::Result<std::sync::Arc<str>> {
        let ahead = (held(&self.ahead.0).get(path)).and_then(|it| Some(it.as_ref()?.0.clone()));
        ahead.map_or_else(|| std::fs::read_to_string(path).map(Into::into), Ok)
    }

    /// What its plug-in answered when it was asked for the module `name`, if it has been asked.
    pub(crate) fn supplied(
        &self,
        name: &str,
    ) -> Option<&Result<ModuleText, crate::plugin::NotSupplied>> {
        self.supplied.get(name).map(|it| &**it)
    }

    /// Remember that its plug-in answered `said` when it was asked for the module `name`.
    pub(crate) fn keep_supplied(
        &mut self,
        name: &str,
        said: &Result<ModuleText, crate::plugin::NotSupplied>,
    ) {
        self.supplied.insert(name.to_string(), said.clone().into());
    }

    /// What the path `written` in a module of the library `from` names, if that has been worked out.
    pub(crate) fn named(&self, from: usize, written: &str) -> Option<&Named> {
        self.named.get(&from)?.get(written)
    }

    /// Remember that the path `written` in a module of the library `from` names `named`.
    pub(crate) fn keep_named(&mut self, from: usize, written: &str, named: &Named) {
        let of_library = self.named.entry(from).or_default();
        of_library.insert(written.to_string(), named.clone());
    }
}

/// What reads ahead, on any thread, for a check through `resolve`. Whether a name is a module's is still decided when it is asked for.
pub(super) struct ReaderAhead {
    project: crate::project::Indexed,
    had: crate::hash::TextSet<String>,
    ahead: std::sync::Arc<Ahead>,
}

pub(super) fn reader_ahead(resolve: &mut Resolve<'_>) -> Option<ReaderAhead> {
    let project = crate::project::Indexed::new(resolve.project()?.0.clone());
    let kept = resolve.kept()?;
    let had = kept.sources.as_ref()?.sorted().map(|it| it.0.clone());
    let (had, ahead) = (had.collect(), kept.ahead.0.clone());
    Some(ReaderAhead {
        project,
        had,
        ahead,
    })
}

impl ReaderAhead {
    /// Reads and hashes the file of the module `name`, unless that is done, and with a `stack` scans its header: how long the file is, and the header.
    pub(super) fn read(
        &self,
        name: &str,
        stack: Option<antt_terms::StackBudget>,
    ) -> Option<(usize, Option<std::sync::Arc<Header>>)> {
        let module = (self.project.module_named(name)).filter(|_| !self.had.contains(name))?;
        self.project.usable_module(&module).ok()?;
        let path = self.project.path_of(&module).filter(|it| it.is_file())?;
        if held(&self.ahead).contains_key(&path) {
            return None;
        }
        let src = std::fs::read_to_string(&path).ok()?;
        let (bytes, hash) = (src.len(), crate::artifact::sha256(src.as_bytes()));
        // (a header that cannot be read is left to whoever asks for it)
        let header = stack.and_then(|stack| Some(Header::scanned(&src, stack).ok()?.into()));
        let read = Some((src.into(), hash, header.clone()));
        held(&self.ahead).entry(path).or_insert(read);
        Some((bytes, header))
    }

    /// A guess at the modules to which the `use` lines of the module `name` lead: of each path the longest beginning that has a file.
    pub(super) fn led_to(&self, name: &str, header: &Header) -> Vec<String> {
        let Some(from) = self.project.module_named(name) else {
            return Vec::new();
        };
        // (of a beginning: the module if it has a file; `None` if there is no folder either, so that nothing lies below)
        let look = |beginning: &str| {
            let module = self.project.resolve(from.library, beginning).ok()??;
            let path = self.project.path_of(&module)?;
            match path.is_file() {
                true => Some(Some(self.project.name_of(&module))),
                false => path.with_extension("").is_dir().then_some(None),
            }
        };
        let mut looked = crate::hash::TextMap::default();
        let (mut met, mut all) = (crate::hash::TextSet::default(), Vec::new());
        for path in header.paths.iter().map(|it| &it.whole) {
            let ends = path.match_indices('.').map(|it| it.0).chain([path.len()]);
            let beginnings = ends.map(|end| &path[..end]);
            let there = |it| looked.entry(it).or_insert_with(|| look(it)).clone();
            let longest = beginnings.map_while(there).flatten().last();
            all.extend(longest.filter(|it| met.insert(it.clone())));
        }
        all
    }
}

/// [`ReaderAhead::read`] of each of `names`, on this thread and up to seven of `helpers` more.
pub(super) fn read_ahead<'n>(
    names: impl Iterator<Item = &'n str>,
    resolve: &mut Resolve<'_>,
    helpers: usize,
) {
    let Some(reader) = (helpers > 0).then(|| reader_ahead(resolve)).flatten() else {
        return;
    };
    let plugins = resolve.plugins();
    let names = names.filter(|it| plugins.leave_to_a_file(it) && resolve.mark(it).is_none());
    let names = Vec::from_iter(names);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let next = || names.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let work = || std::iter::from_fn(next).for_each(|name| _ = reader.read(name, None));
    std::thread::scope(|scope| {
        let mut begun = super::Helpers::default();
        for _ in 0..helpers.min(7).min(names.len() / 8) {
            (begun.0).extend(std::thread::Builder::new().spawn_scoped(scope, work));
        }
        work();
    });
}

/// What `resolve` keeps of `text`, if it is a file's. (Only for the same bytes in memory: a resolver may hand out a newer text than it first read.)
fn kept_of<'r>(text: &ModuleText, resolve: &'r mut Resolve<'_>) -> Option<&'r mut Source> {
    (resolve.kept()?.sources.as_mut()?.get_mut(&text.name))
        .filter(|source| text.plugin.is_none() && std::sync::Arc::ptr_eq(&source.src, &text.src))
}

/// [`ModuleText::source_hash`], made once of a file's text that `resolve` keeps.
pub(crate) fn hash_of(text: &ModuleText, resolve: &mut Resolve<'_>) -> String {
    match kept_of(text, resolve) {
        Some(source) => (source.hash.get_or_insert_with(|| text.source_hash())).clone(),
        None => text.source_hash(),
    }
}

impl Look {
    /// [`Look::of`] the text of a module that its plug-in fills.
    pub(super) fn of_what_is_built(text: &ModuleText) -> Option<Look> {
        let header = Header::of_what_is_stated(text.plugin.as_ref()?.built.as_ref()?);
        let (hash, header) = (text.source_hash(), Ok(header.into()));
        Some(Look { hash, header })
    }

    /// The look of `text`: the one that `resolve` keeps for this very text, or one made now, and kept if `resolve` keeps the
    /// text. `Err`: there was no stack left to read the header with. That says where the caller stands and nothing of
    /// the text, so it is not kept.
    pub(crate) fn of(
        text: &ModuleText,
        stack: antt_terms::StackBudget,
        resolve: &mut Resolve<'_>,
    ) -> Result<Look, NoStack> {
        if let Some(look) = kept_of(text, resolve).and_then(|source| source.look.clone()) {
            return Ok(look);
        }
        // (the text of a module that its plug-in fills is for places, and is not read as a file's is: its `use` lines are stated
        // with the module)
        if let Some(look) = Look::of_what_is_built(text) {
            return Ok(look);
        }
        let header = match Header::scanned(&text.src, stack) {
            Ok(header) => Ok(std::sync::Arc::new(header)),
            Err(Unread::Said(why)) => Err(why),
            Err(Unread::NoStack) => return Err(NoStack),
        };
        let look = Look {
            hash: hash_of(text, resolve),
            header,
        };
        if let Some(source) = kept_of(text, resolve) {
            source.look = Some(look.clone());
        }
        Ok(look)
    }
}

/// The bit that stands for the `mod` line of a child of `parent` ([`Tree::lines_not_pub`]). From 64 modules down the lines share the last.
fn bit_of_a_child(parent: &str) -> u64 {
    1 << parent.matches('.').count().min(63)
}

/// A part of a module as a session holds it ([`crate::carried::as_one`]): its bytes, and its header parsed.
pub(crate) type Part = std::sync::Arc<(super::Lent, crate::artifact::Header)>;

/// The `mod` lines read so far, by module: what a [`Tree`] knows of who is whose child. A scope check is handed them as they stand when it begins ([`Tree::mod_lines`]), and asks them at each step
/// down a dotted name ([`ModLines::child`]).
#[derive(Clone, Default)]
pub(crate) struct ModLines {
    mods: Map<String, Children>,
    /// those of `mods` whose children were given and not read off a header ([`crate::session::Modules::children_given`])
    given: crate::hash::Set<String>,
    /// [`Tree::children`]'s answer for a module under a root whose library is not at hand: kept, once it is no refusal
    with_parts: Map<String, Children>,
}

impl ModLines {
    /// [`Tree::child`] by the lines read so far. `None`: nobody has asked for the children of `parent`, so its lines have not been read. (A module whose header cannot be read has no child,
    /// as for [`Tree::find`]: it is that module which cannot be had.)
    pub(crate) fn child(
        &self,
        parent: &str,
        child: &str,
        from: &str,
    ) -> Option<Result<Option<bool>, WhyNot>> {
        let children = (self.with_parts.get(parent)).or_else(|| self.mods.get(parent))?;
        Some(match children {
            Ok(children) => self.child_among(children, parent, child, from),
            Err(_) => Ok(None),
        })
    }

    /// Whether the children of `parent` are read off its own `mod` lines, with none given by a host or a part, and none is `child`.
    pub(crate) fn states_no_child(&self, parent: &str, child: &str) -> bool {
        !self.given.contains(parent) && self.lacks_the_child(parent, child)
    }

    /// Whether the children of `parent` are known from its `mod` lines or its host, not from parts, and none is `child`.
    pub(crate) fn lacks_the_child(&self, parent: &str, child: &str) -> bool {
        !self.with_parts.contains_key(parent)
            && matches!(self.mods.get(parent), Some(Ok(all)) if line_of(all, child).is_none())
    }

    /// The mounts by which paths are written for a reader of the module `from`: the children that it can name come first, since one library may be mounted as several children.
    pub(crate) fn mounts_for(
        &self,
        from: &str,
        resolve: &mut Resolve<'_>,
    ) -> antt_text::show::Mounts {
        let mut mounts = resolve.mounts(from);
        let shut = |(child, _): &(String, String)| {
            child.match_indices('.').any(|(dot, _)| {
                let next = antt_text::show::first_name(&child[dot + 1..]);
                !matches!(self.child(&child[..dot], next, from), Some(Ok(Some(_))))
            })
        };
        if mounts.a_library_is_several_children() {
            let mut all = mounts.children.to_vec();
            all.sort_by_cached_key(shut);
            mounts.children = all.into();
        }
        mounts
    }

    /// The names of the children of `parent`, by the lines read so far.
    pub(crate) fn children(&self, parent: &str) -> impl Iterator<Item = &str> {
        let children = (self.with_parts.get(parent)).or_else(|| self.mods.get(parent));
        (children.into_iter().flatten())
            .flat_map(|children| children.iter())
            .map(|child| child.name.as_str())
    }

    /// [`Tree::child`], given the children of `parent` ([`Tree::children`]).
    fn child_among(
        &self,
        children: &[Child],
        parent: &str,
        child: &str,
        from: &str,
    ) -> Result<Option<bool>, WhyNot> {
        match line_of(children, child) {
            None => Ok(None),
            Some(line) if line.public || ModuleExports::seen_whole_from(parent, from) => {
                Ok(Some(line.public))
            }
            Some(_) => Err(WhyNot::Private {
                parent: parent.to_string(),
                child: child.to_string(),
                named_from: Some(from.to_string()),
                children_given: self.given.contains(parent),
            }),
        }
    }
}

/// `whole`, which is what `path` says from a library's name on, from the name of the library that is mounted on its way, if one is; and how many names
/// fewer that has.
fn below_a_mount(
    path: &UsePath,
    whole: &str,
    from: &str,
    resolve: &mut Resolve<'_>,
) -> (String, usize) {
    let module = match path.ends_in_an_item || path.form == Some(LeafForm::Item) {
        true => whole.rsplit_once('.').map_or("", |(before, _)| before),
        false => whole,
    };
    match resolve.mounts(from).whole_below(module) {
        Some((below, names)) => (format!("{below}{}", &whole[module.len()..]), names - 1),
        None => (whole.to_string(), 0),
    }
}

/// Whether a path that is written in `from` can begin at the top with the name `first`.
fn begins_a_path(first: &str, from: &str, resolve: &mut Resolve<'_>) -> bool {
    let mounts = resolve.mounts(from);
    (!mounts.hide(first)
        && resolve
            .resolve(Some(from), first)
            .is_ok_and(|name| name == first))
        || mounts.lie_below(first)
        || mounts.whole(first).is_some()
}

/// The parts that the session was handed, each read when it is first asked for, or ahead of that.
#[derive(Default)]
pub(crate) struct Parts {
    below: super::Lower,
    names: std::sync::OnceLock<(super::below::PartNames, Option<String>)>,
    read: std::sync::Mutex<Map<String, Option<Result<Part, String>>>>,
    /// [`Parts::read_ahead`]. `None`: [`Parts::of`] reads it itself: it asked first, no usable part was read, or the part was let go.
    ahead: std::sync::Mutex<Map<String, std::sync::Arc<std::sync::OnceLock<Option<Part>>>>>,
    /// [`Parts::read_marks_ahead`]: the modules for which it was done, and what it read, by the row of `names`
    marks: std::sync::Mutex<(crate::hash::TextSet<String>, Map<usize, u64>)>,
}

/// A row of [`Parts::names`], with its number.
type Row<'n> = (usize, &'n (Box<str>, u32));

/// Of the rows `under` a module, the first part of each child in each directory, which [`Tree::marks_by_parts`] always asks about. (From 64 modules down, all of them.)
fn firsts<'n>(module: &str, under: impl Iterator<Item = Row<'n>>) -> impl Iterator<Item = Row<'n>> {
    let (bit, mut met) = (bit_of_a_child(module), crate::hash::Set::new());
    let from = module.len() + 1;
    under
        .filter(move |(_, it)| met.insert((it.0[from..].split('.').next(), it.1)) || bit == 1 << 63)
}

/// The rows of the names that begin with `prefix`, which stand together.
fn under<'n>(
    names: &'n [(Box<str>, u32)],
    prefix: &'n str,
) -> impl Iterator<Item = Row<'n>> + Clone {
    let from = names.partition_point(|it| *it.0 < *prefix);
    let rows = (from..).zip(&names[from..]);
    rows.take_while(move |(_, it)| it.0.starts_with(prefix))
}

/// [`lines_not_pub`] of each.
fn marks_of(below: &super::Lower, rows: &[Row<'_>]) -> Vec<(usize, Option<u64>)> {
    let read = |rows: &[Row<'_>]| {
        let stated = |it: &(Box<str>, u32)| lines_not_pub(&below[it.1 as usize], &it.0);
        Vec::from_iter(rows.iter().map(|(row, it)| (*row, stated(it))))
    };
    below.in_shares((rows, rows.len()), read).concat()
}

impl Parts {
    /// The names of the modules of which the directories below hold a part.
    fn names(&self) -> &super::below::PartNames {
        let (names, unread) = self.names_untold();
        (unread.iter()).for_each(|what| self.below.could_not_read(what));
        names
    }

    fn names_untold(&self) -> &(super::below::PartNames, Option<String>) {
        (self.names).get_or_init(|| super::below::names_of_parts(&self.below))
    }

    /// What a thread that reads ahead goes by: the directories with no further threads, and the names. `None`: a folder could not be listed, which it is not for that thread to tell.
    fn for_reading_ahead(&self) -> Option<(super::Lower, &super::below::PartNames)> {
        let (names, unread) = self.names_untold();
        let mut alone = self.below.clone();
        alone.helpers = 0;
        unread.is_none().then_some((alone, names))
    }

    /// The part of the module `name` ([`crate::carried`]): all that the directories below hold
    /// of it, joined. `None`: they hold none. `Err`: why what they hold cannot be used.
    pub(crate) fn of(&self, name: &str) -> Option<Result<Part, String>> {
        let mut read = (self.read.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(known) = read.get(name) {
            return known.clone();
        }
        let ahead = self.cell(name).get_or_init(|| None).clone();
        let part = match ahead.filter(|_| self.below.unread().is_none()) {
            Some(part) => Some(Ok(part)),
            None => self.joined(
                name,
                super::below::parts_of(&self.below, self.listed(), name),
            ),
        };
        match &part {
            Some(Ok(it)) => it.0.2.iter().for_each(|afar| afar.tells_from_now_on()),
            Some(Err(why)) if why.contains(UNREAD) => {
                (self.below).could_not_read(&format_args!("a part of module {name}"))
            }
            _ => {}
        }
        read.insert(name.to_string(), part.clone());
        part
    }

    /// The copies of that part, each by itself.
    fn apart(&self, name: &str) -> Vec<Part> {
        let all = super::below::parts_of(&self.below, self.listed(), name).into_iter();
        Vec::from_iter(all.filter_map(|it| self.joined(name, vec![it])?.ok()))
    }

    /// Reads what [`Parts::of`] will be asked for, on any thread. It gives the part, if that can be used.
    pub(super) fn read_ahead(&self, name: &str) -> Option<Part> {
        let read = || {
            let (alone, _) = self.for_reading_ahead()?;
            match super::below::copies_of(&alone, self.listed(), name) {
                (found, None) => self.joined(name, found)?.ok(),
                (_, Some(_)) => None,
            }
        };
        self.cell(name).get_or_init(read).clone()
    }

    /// Reads what [`Tree::marks_by_parts`] will want for the children of `module`, on any thread, once.
    pub(super) fn read_marks_ahead(&self, module: &str) {
        let marks = || (self.marks.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        let is_new = marks().0.insert(module.to_string());
        if let Some((alone, names)) = is_new.then(|| self.for_reading_ahead()).flatten() {
            let prefix = format!("{module}.");
            let rows = Vec::from_iter(firsts(module, under(names, &prefix)));
            let read = marks_of(&alone, &rows).into_iter();
            (marks().1).extend(read.filter_map(|(row, it)| Some((row, it?))));
            self.read_ahead(module);
        }
    }

    /// Lets go of what was read ahead. No part is read ahead twice.
    pub(super) fn forget_what_was_read_ahead(&self) {
        use std::sync::PoisonError;
        let none = std::sync::Arc::new(None.into());
        let mut ahead = self.ahead.lock().unwrap_or_else(PoisonError::into_inner);
        ahead.for_each_value_mut(|_, it| *it = std::sync::Arc::clone(&none));
        (self.marks.lock().unwrap_or_else(PoisonError::into_inner)).1 = Map::default();
    }

    fn cell(&self, name: &str) -> std::sync::Arc<std::sync::OnceLock<Option<Part>>> {
        let mut all = (self.ahead.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        all.entry(name.to_string()).or_default().clone()
    }

    /// [`Parts::names`], if an archive is to be asked by them.
    fn listed(&self) -> &[(Box<str>, u32)] {
        match self.below.iter().any(|b| b.archive.is_some()) {
            true => self.names(),
            false => &[],
        }
    }

    fn joined(
        &self,
        name: &str,
        mut found: Vec<crate::carried::Met>,
    ) -> Option<Result<Part, String>> {
        // (A module's parts are used only if each fits this check's limits. One that does not fit replaces them all, so that the check reports that limit for the module.)
        if let Some(limits) = self.below.limits.filter(|_| found.len() > 1) {
            let unfit = |(part, _): &crate::carried::Met| {
                let header = crate::artifact::Header::but_the_interface(part);
                header.is_ok_and(|it| it.not_for(&limits).is_some())
            };
            if let Some(at) = found.iter().position(unfit) {
                found = vec![found.swap_remove(at)];
            }
        }
        (!found.is_empty()).then(move || {
            // (a module that an unread folder would have listed has had no line to be held to)
            self.below.unread().map_or(Ok(()), Err)?;
            let (bytes, header) = crate::carried::as_one(found).inspect_err(|why| {
                if !(why.starts_with(crate::carried::DISAGREE) || why.contains(UNREAD)) {
                    _ = self.below.damaged.set(());
                }
            })?;
            let of_an_interface = header.source == crate::carried::OF_AN_INTERFACE;
            match of_an_interface == self.below.over_interfaces || self.below.limits.is_none() {
                _ if header.module != name => {
                    Err(format!("it is a part of module {}", header.module))
                }
                true => Ok(std::sync::Arc::new((bytes, header))),
                false if of_an_interface => Err(crate::carried::UNTOLD.into()),
                false => Err(crate::carried::PLAIN.into()),
            }
        })
    }
}

/// What the parts say of the `mod` lines: the modules whose children they tell, and of those children the ones that are not `pub`, by their whole names. It follows from the parts alone.
#[derive(Default)]
pub(super) struct LinesByParts {
    pub of: crate::hash::TextSet<String>,
    pub not_pub: crate::hash::TextSet<String>,
}

/// The tree of modules, as far as its `mod` lines have been read.
pub(crate) struct Tree {
    /// the budget of the thread that reads the headers
    stack: antt_terms::StackBudget,
    /// (shared with the scope checks that were handed them; none of those is at work while the tree reads on, so nothing is copied)
    lines: std::sync::Arc<ModLines>,
    /// the texts whose headers were read for that, in the order read ([`Tree::read`])
    read: Vec<HeaderRead>,
    /// those of them that nobody has taken yet, each with what was made of it: a graph that this tree belongs to takes
    /// them from here when it comes to the module ([`Tree::taken`]), so that a text is read, hashed and scanned once
    texts: Map<String, (ModuleText, Look)>,
    /// the other way about: of a text that the graph read first ([`Tree::seen`]), what its header says, for whoever asks
    /// for the module's children later. Nobody has asked yet, so no verdict rests on it and it is not among `read`
    handed: Map<String, Handed>,
    /// the directories in which parts of modules are looked for ([`Tree::part`]); none in a session without a cache
    pub(crate) below: super::Lower,
    /// what those directories hold
    parts: Option<std::sync::Arc<Parts>>,
    /// [`super::below::lines_not_pub`], by the row of [`Parts::names`], which are never replaced: read once
    not_pub_by_parts: Map<usize, Option<u64>>,
    /// [`Parts::apart`], once asked
    apart: Map<String, Vec<Part>>,
    /// [`LinesByParts`], as the record has them, and those that this run has found
    pub(super) by_parts: [LinesByParts; 2],
    /// the modules for which [`Tree::text_of_a_part`] answered with a part, the plug-in having none
    as_parts: crate::hash::Set<String>,
    /// for the header that [`Tree::find_all`] is at work on: the path in front of the braces of each leaf marked `syntax`, if
    /// no plug-in is registered for that path
    by_syntax: Vec<String>,
    /// by module, once [`Tree::find_all`] has read its header: [`Tree::heads`]
    scopes: Map<String, std::sync::Arc<Heads>>,
    /// the header of each module whose text the tree or the graph has read
    headers: Map<String, std::sync::Arc<Header>>,
    /// [`Tree::rows_of`], once asked. `None`: the module's header is being read for them
    rows: Map<String, Option<Rows>>,
    /// modules that are known to have no `pub` row among [`Tree::rows_of`]
    show_no_row: crate::hash::TextSet<String>,
    /// [`Tree::shows_no_row`] learns nothing new
    asks_for_all_rows: bool,
    /// [`Tree::rows_of`] was asked for a module whose header it was reading
    met_a_circle: bool,
    /// [`Tree::find_all`] is at work on a header for [`Tree::rows_of`]
    for_its_rows: bool,
    /// [`Tree::is_told`]
    told: Vec<Link>,
    /// Where [`Tree::find`] last came by `mod` lines alone, one name before its path's end: the writer, that beginning, the module, and whether its line is `pub`. The leaves of one
    /// line begin alike.
    came_to: (String, String, String, bool),
    /// [`Tree::children`] of modules that are at hand
    children_at_hand: Map<String, std::sync::Arc<[Child]>>,
    /// [`Tree::of_the_writer`], of the last one
    last_writer: Option<(String, OfTheWriter)>,
    /// By beginning: the module to which `pub` lines alone led, for each list of [`super::Modules::may_begin_with`].
    #[allow(clippy::type_complexity)]
    came_in_public: crate::hash::TextMap<String, Vec<(std::sync::Arc<[String]>, String)>>,
    /// The modules that [`Tree::out_of_reach`] has let someone name, each with the length in bytes of the name of the lowest module above it whose line on the way is not `pub`. 0: every line is `pub`.
    reached: Map<String, usize>,
}

impl Tree {
    pub(crate) fn new(stack: antt_terms::StackBudget) -> Tree {
        Tree {
            stack,
            lines: Default::default(),
            read: Vec::new(),
            texts: Map::default(),
            handed: Map::default(),
            below: Default::default(),
            parts: None,
            not_pub_by_parts: Map::default(),
            apart: Map::default(),
            by_parts: Default::default(),
            as_parts: Default::default(),
            by_syntax: Vec::new(),
            scopes: Map::default(),
            headers: Map::default(),
            rows: Map::default(),
            show_no_row: Default::default(),
            asks_for_all_rows: false,
            met_a_circle: false,
            for_its_rows: false,
            told: Vec::new(),
            came_to: Default::default(),
            children_at_hand: Default::default(),
            last_writer: None,
            came_in_public: Default::default(),
            reached: Map::default(),
        }
    }

    /// The `mod` lines read so far, as they stand now: what the tree reads after this is not seen through them.
    pub(crate) fn mod_lines(&self) -> std::sync::Arc<ModLines> {
        std::sync::Arc::clone(&self.lines)
    }

    /// Whether the lines of `module` have been read, and give it no child.
    pub(crate) fn has_no_child(&self, module: &str) -> bool {
        matches!(self.lines.mods.get(module), Some(Ok(children)) if children.is_empty())
    }

    fn lines_mut(&mut self) -> &mut ModLines {
        std::sync::Arc::make_mut(&mut self.lines)
    }

    /// Has the `mod` lines of the module `module` and of the modules above it read, if they have not been. The graph calls this for each module that enters it, also one to which no path
    /// has led. So whoever comes to hold a module's table has been handed that module's lines too ([`ModLines::child`]), and it is known who may name the module ([`Tree::private_to`]).
    pub(crate) fn read_the_lines_down_to(&mut self, module: &str, resolve: &mut Resolve<'_>) {
        let above = module.match_indices('.').map(|(dot, _)| &module[..dot]);
        for it in above.chain([module]) {
            _ = self.children(it, resolve);
        }
    }

    /// The text of the module `module` is known to have no `mod` line, so its header need not be read for them.
    pub(crate) fn knows_of_no_line(&mut self, module: &str) {
        if !self.lines.mods.contains_key(module) {
            (self.lines_mut().mods).insert(module.to_string(), Ok(Default::default()));
        }
    }

    /// Reads the lines on the way to each child at which a library is mounted. Of each line, from the root down: whether it is `pub`, if it could be read.
    pub(crate) fn lines_above_the_mounted(
        &mut self,
        resolve: &mut Resolve<'_>,
    ) -> Vec<Vec<Option<bool>>> {
        let mounts = resolve.mounts("");
        (mounts.children.iter())
            .map(|(child, _)| {
                let public = |(dot, _)| {
                    let (parent, next) = (&child[..dot], child[dot + 1..].split('.').next()?);
                    Some(line_of(&self.children(parent, resolve).ok()?, next)?.public)
                };
                child.match_indices('.').map(public).collect()
            })
            .collect()
    }

    /// The part that stands for the module `name` in this session, if its plug-in had no such module ([`Tree::text_of_a_part`]).
    pub(crate) fn stands_as_a_part(&mut self, name: &str) -> Option<Part> {
        match self.as_parts.contains(name) {
            true => self.part(name)?.ok(),
            false => None,
        }
    }

    /// [`crate::carried::shown_by`] the part that can stand for the module `name`.
    fn shown_by_its_part(
        &mut self,
        name: &str,
        resolve: &mut Resolve<'_>,
    ) -> Option<crate::carried::RowsAndChildren> {
        resolve.plugins().lack(name).then_some(())?;
        let shown = crate::carried::shown_by(&self.part(name)?.ok()?.1)?;
        (self.as_parts.contains(name) || resolve.no_module(name).is_some()).then_some(shown)
    }

    pub(super) fn is_a_part_that_shows_nothing(&mut self, name: &str) -> bool {
        (self.stands_as_a_part(name)).is_some_and(|it| crate::carried::shown_by(&it.1).is_none())
    }

    /// The children of `module` that are named like an item of it, each with whether it is `pub`. Before a dot such a name means the child, also where that is barred.
    /// `by_lines`: its text has `mod` lines. (A child that a plug-in gives has no item beside it.)
    pub(super) fn children_beside_an_item(
        &mut self,
        (module, by_lines): (&str, bool),
        resolve: &mut Resolve<'_>,
    ) -> Vec<(String, bool)> {
        if let Some(part) = self.stands_as_a_part(module) {
            return crate::carried::beside_an_item(&part.1);
        }
        let declared = by_lines
            .then(|| self.declared_in(module, resolve))
            .flatten();
        let children = self.children_of(module, resolve).unwrap_or_default();
        let takes = |item: &String, child: &Child| {
            crate::scope::takes_the_name(item, &atoms::Unmarked::of(&child.name))
        };
        (children.iter())
            .filter(|child| declared.iter().flatten().any(|item| takes(item, child)))
            .map(|child| (child.name.clone(), child.public))
            .collect()
    }

    /// The modules that the `pub` rows of the module `module` denote, or whose named blocks they may.
    pub(super) fn passed_on_by(&mut self, module: &str, resolve: &mut Resolve<'_>) -> Vec<String> {
        let rows = self.rows_of(module, resolve).ok().flatten();
        let rows = rows.iter().flat_map(|rows| rows.sorted());
        let mut all =
            Vec::from_iter(rows.filter_map(|(_, (of, public))| of.clone().filter(|_| *public)));
        // (no header shows a named block: a line or a glob that ends short of its last name may lead to one, also through further such lines)
        let named = |d: &_| matches!(d, crate::cst::Decl::Module { name: Some(_), .. });
        let short = |it: &(&UsePath, Found)| {
            it.0.public && it.0.form == Some(LeafForm::Module) && !it.1.all
        };
        let (plugins, mut met) = (resolve.plugins(), crate::hash::TextSet::default());
        let mut todo = vec![module.to_string()];
        while let Some(it) = todo.pop() {
            if !met.insert(it.clone()) {
                continue;
            }
            let part = plugins.lack(&it).then(|| self.part(&it)?.ok()).flatten();
            let has_blocks = match &part {
                Some(part) => antt_formats::parts::its_line_has(&part.1, "\"blocks\""),
                None => {
                    (it != module && plugins.of_module(&it).is_none())
                        && (self.parsed(&it, resolve))
                            .is_some_and(|it| it.2.decls.iter().any(named))
                }
            };
            all.extend((part.iter()).flat_map(|it| crate::carried::homes_of_blocks(&it.1)));
            if let (None, Ok(Some(header))) = (part, self.header_of(&it, resolve)) {
                let found = header
                    .paths
                    .iter()
                    .zip(self.find_all(&header, &it, resolve));
                todo.extend((found.filter(short)).filter_map(|(_, it)| it.denotes.or(it.ends_in)));
            }
            all.extend((has_blocks && it != module).then_some(it));
        }
        all
    }

    /// The module `name` stands as a part, which has not been read.
    pub(super) fn is_a_part(&mut self, name: &str) -> std::sync::Arc<Parts> {
        self.as_parts.insert(name.to_string());
        self.parts()
    }

    /// [`Tree::parts`], once one has been asked for.
    pub(super) fn parts_found(&self) -> Option<std::sync::Arc<Parts>> {
        self.parts.clone()
    }

    pub(super) fn parts(&mut self) -> std::sync::Arc<Parts> {
        let over = || Parts {
            below: self.below.clone(),
            ..Default::default()
        };
        std::sync::Arc::clone(self.parts.get_or_insert_with(|| over().into()))
    }

    /// [`Parts::of`]
    pub(super) fn part(&mut self, name: &str) -> Option<Result<Part, String>> {
        self.parts().of(name)
    }

    /// ONE NAME, ONE OWNER: why the module `name` may not enter the graph, whoever names it. A whole name does not say where its module ends, so no module may have names under a child's.
    /// A module above that has a text or a list must list the child, and then the scope check keeps that name free. A part is asked by its index, also of the children that it lists.
    pub(super) fn has_no_place(&mut self, name: &str, resolve: &mut Resolve<'_>) -> Option<String> {
        let plugins = resolve.plugins();
        let own = plugins.lack(name).then(|| self.part(name)?.ok()).flatten();
        let mut own = (own.iter()).flat_map(|it| crate::carried::children_listed(&it.1));
        let below = own.find_map(|child| self.its_part_has_names_under(name, &child.0));
        let on_the_way = |(dot, _)| {
            let (above, next) = (&name[..dot], antt_text::show::first_name(&name[dot + 1..]));
            let lacks = plugins.lack(above);
            let both = lacks.then(|| self.its_part_has_names_under(above, next));
            both.flatten().or_else(|| match self.children_stated(above, resolve) {
                Ok(all) if line_of(&all, next).is_some() => None,
                it if (lacks || it.is_err()) && text_of(above, resolve).is_err() => None,
                Ok(_) => {
                    let [of, it] = [above, next].map(crate::names::written);
                    Some(format!(
                        "`{of}` has no child module `{it}` in this check: run that step again, or give `{of}` that child"
                    ))
                }
                Err(why) => Some(cannot_be_seen(above, next, &why)),
            })
        };
        below.or_else(|| name.match_indices('.').find_map(on_the_way))
    }

    /// Whether each module above `name` whose children can be told lists the one on the way.
    pub(super) fn is_named(&mut self, name: &str, resolve: &mut Resolve<'_>) -> bool {
        name.match_indices('.').all(|(dot, _)| {
            let next = antt_text::show::first_name(&name[dot + 1..]);
            let all = self.children_stated(&name[..dot], resolve);
            all.ok().is_none_or(|all| line_of(&all, next).is_some())
        })
    }

    /// The lines that were read in the modules `checked`, the `pub` ones of `shown`, and those on the way to `checked` and to `parts`.
    pub(super) fn lines_to<'n>(
        &'n self,
        (checked, parts): (&'n std::collections::BTreeSet<String>, &'n [String]),
        shown: impl Iterator<Item = &'n String>,
        resolve: &mut Resolve<'_>,
    ) -> crate::interface::Lines {
        let mounts = resolve.mounts("");
        let read = |it: &str| self.lines.mods.get(it)?.as_deref().ok();
        let on_the_way = checked.iter().chain(parts).flat_map(|name| {
            name.match_indices('.').filter_map(|(dot, _)| {
                let next = antt_text::show::first_name(&name[dot + 1..]);
                Some((&name[..dot], line_of(read(&name[..dot])?, next)?))
            })
        });
        let within = |name: &'n String| read(name).into_iter().flatten().map(|it| (&**name, it));
        let shown = shown.flat_map(within).filter(|it| it.1.public);
        // (a mount below a checked module is at hand also where its line is a part's)
        let by_parts = mounts.children.iter().filter_map(|(it, _)| {
            let (above, next) = it.rsplit_once('.')?;
            let all = self.lines.with_parts.get(above)?.as_deref().ok()?;
            let below = (it.match_indices('.')).any(|(dot, _)| checked.contains(&it[..dot]));
            Some((above, line_of(all, next).filter(|_| below)?))
        });
        let lines = on_the_way.chain(checked.iter().flat_map(within));
        let lines = lines.chain(shown).chain(by_parts);
        let line = |(above, it): (&str, &Child)| {
            let name = format!("{above}.{}", it.name);
            let mounted = mounts.child(&name).map(|it| it.1.clone());
            (name, (it.public, mounted))
        };
        lines.map(line).collect()
    }

    /// Whether what is at hand, a mount or the lines of the parent, says otherwise of `child`. `None`: it does not say.
    pub(super) fn has_another_line(
        &mut self,
        child: &str,
        (public, mounted): &(bool, Option<String>),
        resolve: &mut Resolve<'_>,
    ) -> Option<bool> {
        self.forget_texts();
        let (above, next) = child.rsplit_once('.')?;
        let mounts = resolve.mounts("");
        let here = mounts.child(child).map(|it| &it.1);
        let moved = here != mounted.as_ref();
        if moved && here.is_some() {
            return Some(true);
        }
        (!resolve.plugins().lack(above) && resolve.named_whole(above).is_ok()).then_some(())?;
        let all = self.children_stated(above, resolve).ok()?;
        // (a host may make its list from what it hands to this check)
        (!self.lines.given.contains(above)).then_some(())?;
        Some(line_of(&all, next).is_none_or(|it| moved || it.public != *public))
    }

    /// In words, if it has; or, where its copies cannot be joined, one of them.
    fn its_part_has_names_under(&mut self, module: &str, child: &str) -> Option<String> {
        let under = format!("{module}.{child}.");
        let (joined, parts) = (self.part(module)?, self.parts());
        let copies = match &joined {
            Ok(it) => std::slice::from_ref(it),
            Err(_) => (self.apart.entry(module.into())).or_insert_with(|| parts.apart(module)),
        };
        let its =
            |it: &str| antt_text::show::may_be_its_module(it).any(|of| of.len() + 1 == under.len());
        let [of, it] = [module, child].map(crate::names::written);
        let has = |part: &Part| {
            let index = crate::carried::shelf::Index::of(&part.0, &part.1);
            index.has_rows_alone(&under) || index.items(&under).any(|it| its(&it.0))
        };
        copies.iter().any(has).then(|| format!(
            "one lower step has `{it}` as a child module of `{of}`, and another as a block or type in it: run those steps again"
        ))
    }

    /// The graph has read the text of the module `module`, and `look` is what was made of it. What its header says of the
    /// module's children is noted, so that whoever asks for them later reads no file.
    pub(crate) fn seen(&mut self, module: &str, text: &ModuleText, look: &Look) {
        let mods = look.header.clone().map(|header| header.mods.clone());
        let from = HeaderRead::of(text, look);
        self.handed.insert(module.to_string(), (mods, from));
        self.keeps_the_header(module, look);
    }

    /// `words`: the `imports-written` line of a lower step's file for the module whose paths are walked next. A path that goes on behind a module of a library that is not at hand, whose rows
    /// cannot be seen, is taken to lead where the line says.
    pub(crate) fn is_told(&mut self, words: &[String]) {
        let behind = (words.iter().map(|word| Link::read(word))).filter(|(path, to)| path != to);
        let link = |(path, to): (&str, &str)| Link::new(path.to_string(), Some(to.to_string()));
        self.told = behind.map(link).collect();
    }

    fn keeps_the_header(&mut self, module: &str, look: &Look) {
        if let Ok(header) = &look.header {
            self.show_no_row.remove(module);
            (self.headers).insert(module.to_string(), std::sync::Arc::clone(header));
        }
    }

    /// The text of the module `module` with what was made of it, if the tree has read it and nobody has taken it.
    pub(crate) fn taken(&mut self, module: &str) -> Option<(ModuleText, Look)> {
        self.texts.remove(module)
    }

    /// Drop the texts and headers that are kept for the graph's building. The graph calls this when it has been built:
    /// what is wanted later is asked of the resolver again.
    pub(crate) fn forget_texts(&mut self) {
        (self.texts, self.handed) = Default::default();
    }

    /// The children of the module `module`: those that its header or its plug-in states, and, where it is not at hand, those of which
    /// the session was handed a part, or a part of something below them ([`crate::plugin::Plugins::absent`]), and those that its own part lists ([`crate::carried::children_listed`]). Such a child is `pub`, unless
    /// a part at or beneath it states that its line is not, or the module's own part shows its names, and so says which children are, or a part could not be read.
    fn children(&mut self, module: &str, resolve: &mut Resolve<'_>) -> Children {
        if let Some(known) = self.children_at_hand.get(module) {
            return Ok(known.clone());
        }
        if let Some(known) = self.lines.with_parts.get(module) {
            return known.clone();
        }
        let stated = self.children_stated(module, resolve);
        if self.below.is_empty() || !resolve.plugins().lack(module) {
            let known = stated.clone().map(|it| (module.to_string(), it));
            self.children_at_hand.extend(known);
            return stated;
        }
        let parts = self.parts();
        let (names, prefix) = (parts.names(), format!("{module}."));
        let under = under(names, &prefix);
        let mut carried = Child::among(under.clone().map(|(_, it)| &*it.0), module);
        let has_a_part = (names.binary_search_by(|it| (*it.0).cmp(module))).is_ok();
        // (the module's own part counts only if the module cannot be had)
        let by_parts = !carried.is_empty() && (!has_a_part || resolve.no_module(module).is_some());
        if by_parts && self.by_parts[0].of.contains(module) {
            let not_pub = &self.by_parts[0].not_pub;
            for child in &mut carried {
                child.public = !not_pub.contains(&format!("{prefix}{}", child.name));
            }
        } else if !carried.is_empty() {
            self.marks_by_parts((module, &prefix), under, &mut carried, resolve);
            if by_parts {
                let found = &mut self.by_parts[1];
                found.of.insert(module.to_string());
                let not_pub = carried.iter().filter(|child| !child.public);
                (found.not_pub).extend(not_pub.map(|child| format!("{prefix}{}", child.name)));
            }
        }
        // (and children with no part of their own that the module's part lists)
        if has_a_part && resolve.no_module(module).is_some() {
            let part = self.part(module).and_then(Result::ok);
            let listed = (part.iter()).flat_map(|it| crate::carried::children_listed(&it.1));
            let listed = listed.map(|(name, public)| Child { name, public });
            let new = Vec::from_iter(listed.filter(|c| line_of(&carried, &c.name).is_none()));
            carried.extend(new);
        }
        if self.below.unread().is_some() {
            carried.iter_mut().for_each(|child| child.public = false);
        }
        let all = match stated {
            Err(why) if carried.is_empty() && !has_a_part => Err(why),
            Err(_) => Ok(std::sync::Arc::from(by_name(carried))),
            Ok(stated) if carried.is_empty() => Ok(stated),
            Ok(stated) => {
                let new = carried
                    .into_iter()
                    .filter(|c| line_of(&stated, &c.name).is_none());
                Ok(std::sync::Arc::from(by_name(
                    stated.iter().cloned().chain(new).collect(),
                )))
            }
        };
        // (a refusal may only say where the caller stood, so it is not kept: [`Tree::children_stated`])
        if all.is_ok() {
            (self.lines_mut().with_parts).insert(module.to_string(), all.clone());
        }
        all
    }

    /// Which of `carried`, the children of `module` that parts give it, are `pub`. `under`: the names of the parts beneath it, each with its row.
    fn marks_by_parts<'n>(
        &mut self,
        (module, prefix): (&str, &str),
        under: impl Iterator<Item = Row<'n>> + Clone,
        carried: &mut [Child],
        resolve: &mut Resolve<'_>,
    ) {
        if let Some((_, public)) = self.shown_by_its_part(module, resolve) {
            (carried.iter_mut()).for_each(|child| child.public = public.contains(&child.name));
        }
        let parts = self.parts();
        // (where its copies cannot be joined, a child is `pub` only if each copy with a list says so)
        let apart = matches!(self.part(module), Some(Err(_))).then(|| parts.apart(module));
        let shown = |it: &Part| crate::carried::shown_by(&it.1);
        for (_, public) in apart.iter().flatten().filter_map(shown) {
            (carried.iter_mut()).for_each(|child| child.public &= public.contains(&child.name));
        }
        let (below, known) = (&self.below, &mut self.not_pub_by_parts);
        // (One check wrote all the parts of a directory, and had read every line above them. So one part beneath a child is enough for each directory, but from 64 modules down.)
        let (bit, mut told) = (bit_of_a_child(module), crate::hash::Set::new());
        let child_of = |name: &'n str| name[prefix.len()..].split('.').next();
        let stated = |(name, place): &(Box<str>, u32)| lines_not_pub(&below[*place as usize], name);
        if below.helpers > 0 {
            // (read first, on threads, but for what has been read ahead)
            let mut ahead = (parts.marks.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
            let unread = firsts(module, under.clone()).filter(|(row, _)| {
                if let Some(lines) = ahead.1.remove(row) {
                    known.entry(*row).or_insert(Some(lines));
                }
                !known.contains_key(row)
            });
            let unread = Vec::from_iter(unread);
            drop(ahead);
            known.extend(marks_of(below, &unread));
        }
        let mut silent = Vec::new();
        let private = under.filter(|&(row, it)| {
            let ((name, place), child) = (it, child_of(&it.0));
            if told.contains(&(child, *place)) {
                return false;
            }
            let not_pub = *known.entry(row).or_insert_with(|| stated(it));
            if not_pub.is_none() {
                silent.push((child, *place, name));
            } else if bit != 1 << 63 {
                told.insert((child, *place));
            }
            not_pub.is_some_and(|lines| lines & bit != 0)
        });
        let private = Child::among(private.map(|(_, it)| &*it.0), module);
        if let Some((.., name)) = silent.iter().find(|it| !told.contains(&(it.0, it.1))) {
            below.could_not_read(&format_args!("a part of module {name}"));
        }
        for child in carried {
            child.public &= line_of(&private, &child.name).is_none();
        }
    }

    /// [`Tree::children`], for `super::standing`.
    pub(super) fn children_of(
        &mut self,
        module: &str,
        resolve: &mut Resolve<'_>,
    ) -> Option<std::sync::Arc<[Child]>> {
        self.children(module, resolve).ok()
    }

    /// The children of the module `module`, by its header.
    fn children_stated(&mut self, module: &str, resolve: &mut Resolve<'_>) -> Children {
        if let Some(known) = self.lines.mods.get(module) {
            return known.clone();
        }
        // (seen before through this resolver, by another tree: this one rests on the same text)
        if let Some((seen, from)) =
            (resolve.kept()).and_then(|kept| kept.children.get(module).cloned())
        {
            if from.is_none() && seen.is_ok() {
                self.lines_mut().given.insert(module.to_string());
            }
            self.read.extend(from.map(|it| *it));
            let seen: Children = seen.map(std::sync::Arc::from);
            (self.lines_mut().mods).insert(module.to_string(), seen.clone());
            return seen;
        }
        // (an answer that only says where the caller stood is not kept: one who asks from less deep may be answered)
        let mut keep = true;
        let mut from = None;
        let read = match resolve.children_given(module) {
            Some(given) => {
                self.lines_mut().given.insert(module.to_string());
                Ok(given)
            }
            None if self.handed.contains_key(module) => {
                let (mods, read_from) = self.handed.remove(module).expect("held");
                self.read.push(read_from.clone());
                from = Some(read_from);
                mods
            }
            None => text_of(module, resolve).and_then(|text| {
                let Ok(look) = Look::of(&text, self.stack, resolve) else {
                    keep = false;
                    return Err(format!(
                        "there is no room left to read its header in the {} MiB of stack the checker runs with (a limit of this build of the checker, not a judgment about the input)",
                        self.stack.bytes() >> 20
                    ));
                };
                from = Some(HeaderRead::of(&text, &look));
                self.read.extend(from.clone());
                let mods = look.header.clone().map(|header| header.mods.clone());
                self.keeps_the_header(module, &look);
                self.texts.insert(module.to_string(), (text, look));
                mods
            }),
        };
        let read = read.map(by_name);
        if keep && let Some(kept) = resolve.kept() {
            kept.children
                .insert(module.to_string(), (read.clone(), from.map(Box::new)));
        }
        let read: Children = read.map(std::sync::Arc::from);
        if keep {
            (self.lines_mut().mods).insert(module.to_string(), read.clone());
        }
        read
    }

    /// Take `mods` for the children of the module `module`, whose text is in hand: what its header says, which may be newer
    /// than the file's (an editor's), or else what is given ([`crate::session::Modules::children_given`]). Either way it is
    /// a module with a text, so what is no child of it may be a name of it ([`Tree::find`]).
    pub(crate) fn seed(&mut self, module: &str, mods: &[Child]) {
        (self.came_to, self.reached) = Default::default();
        (self.children_at_hand, self.last_writer, self.came_in_public) = Default::default();
        self.lines_mut().mods.insert(
            module.to_string(),
            Ok(std::sync::Arc::from(by_name(mods.to_vec()))),
        );
    }

    /// The module at and below which alone the module `name` can be named: the lowest one above it whose `mod` line on the way down to it is not
    /// `pub`. `None`: every such line is `pub`, of those that have been read. (Of a module in the graph, or one that was found by its path, all have been.)
    pub(crate) fn private_to<'n>(&self, name: &'n str) -> Option<&'n str> {
        let not_pub = self.lines_not_pub(name);
        (name.rmatch_indices('.').map(|(dot, _)| &name[..dot]))
            .find(|parent| not_pub & bit_of_a_child(parent) != 0)
    }

    /// Whether a line has been read for each step down to the module `name`.
    pub(crate) fn is_declared(&self, name: &str) -> bool {
        name.match_indices('.').all(|(dot, _)| {
            let (parent, child) = (&name[..dot], antt_text::show::first_name(&name[dot + 1..]));
            matches!(self.lines.child(parent, child, parent), Some(Ok(Some(_))))
        })
    }

    /// The first module above the module `name` whose `mod` lines have not been read.
    pub(crate) fn unread_above<'n>(&self, name: &'n str) -> Option<&'n str> {
        let lines = &self.lines;
        (name.match_indices('.').map(|(dot, _)| &name[..dot])).find(|it| {
            let children = (lines.with_parts.get(*it)).or_else(|| lines.mods.get(*it));
            !matches!(children, Some(Ok(_)))
        })
    }

    /// Which `mod` lines on the way down to the module `name` are not `pub`, of those that have been read, each by [`bit_of_a_child`].
    pub(crate) fn lines_not_pub(&self, name: &str) -> u64 {
        let read = name.match_indices('.').filter_map(|(dot, _)| {
            let child = name[dot + 1..].split('.').next()?;
            let (lines, parent) = (&self.lines, &name[..dot]);
            let children = (lines.with_parts.get(parent)).or_else(|| lines.mods.get(parent))?;
            let line = line_of(children.as_ref().ok()?, child)?;
            (!line.public).then(|| bit_of_a_child(parent))
        });
        read.fold(0, |all, bit| all | bit)
    }

    /// Frees what only the reading of paths asks for.
    pub(crate) fn keep_the_lines_alone(&mut self) {
        (self.scopes, self.headers, self.rows, self.reached) = Default::default();
        self.came_in_public = Default::default();
    }

    pub(super) fn keep_no_rows(&mut self) {
        (self.rows, self.met_a_circle) = Default::default();
    }

    /// The texts whose headers have been read so far.
    pub(crate) fn read(&self) -> &[HeaderRead] {
        &self.read
    }

    /// The text that stands in the graph for the module `name`, which the resolver cannot
    /// read, if it is not at hand ([`crate::plugin::Plugins::absent`]) and the session was handed a part of it. It enters the graph as a module of the kind that a plug-in fills, so that its
    /// imports are stated and not parsed. Nothing fills it: the part is its checked file. `Err`: why the module cannot be had, given `unread`, why the resolver cannot read it.
    pub(crate) fn text_of_a_part(
        &mut self,
        (name, unread): (&str, String),
        resolve: &mut Resolve<'_>,
    ) -> Result<ModuleText, String> {
        let plugins = resolve.plugins();
        if !plugins.lack(name) {
            return Err(unread);
        }
        let by = plugins.of_module(name).map(|it| it.describe());
        let part = match self.part(name) {
            Some(Ok(part)) => part,
            Some(Err(why)) => {
                let then = match &*why {
                    crate::carried::UNTOLD => "Give it the records of all steps",
                    crate::carried::PLAIN => "Have that step write an interface",
                    _ => "Run that step again with this build of antt",
                };
                return Err(format!(
                    "it is not at hand, and the part of it from a lower step of the build cannot be used: {why}. {then}"
                ));
            }
            None if by.is_none() => return Err(unread),
            None => {
                return Err(format!(
                    "its library was not handed to this check, and no lower step of the build carried what is named here (its plug-in says: {unread})"
                ));
            }
        };
        self.as_parts.insert(name.to_string());
        Ok(ModuleText {
            name: name.to_string(),
            path: None,
            library: Some(antt_text::show::first_name(name).to_string()),
            src: "".into(),
            plugin: Some(crate::plugin::Supplied {
                by,
                // (a part's imports are what its items mention: no idle line is among them)
                keeps_its_imports: false,
                built: Some(std::sync::Arc::new(crate::plugin::Stated {
                    imports: (part.1.imports.iter())
                        .map(|line| (line.module.as_str().into(), Default::default()))
                        .collect(),
                    uses: Vec::new(),
                    reads: Vec::new(),
                    ahead: Vec::new(),
                    stretches: Vec::new(),
                    work: 0,
                })),
                ..Default::default()
            }),
        })
    }

    fn of_the_writer(&mut self, from: &str, resolve: &mut Resolve<'_>) -> &OfTheWriter {
        self.last_writer.take_if(|it| it.0 != from);
        let asked = || {
            let it = (resolve.mounts(from).into(), resolve.may_begin_with(from));
            (from.to_string(), it)
        };
        &self.last_writer.get_or_insert_with(asked).1
    }

    fn mounts(
        &mut self,
        from: &str,
        resolve: &mut Resolve<'_>,
    ) -> std::sync::Arc<antt_text::show::Mounts> {
        self.of_the_writer(from, resolve).0.clone()
    }

    /// [`Tree::find`] for each path of `header`, in order.
    pub(crate) fn find_all(
        &mut self,
        header: &Header,
        from: &str,
        resolve: &mut Resolve<'_>,
    ) -> Vec<Found> {
        // In `use P.{syntax ⟦◌⟧, f}` the mark says that `P` is a module. It says so for every path of the header that begins
        // with `P`, so for `P.f` too, on whichever side of the marked leaf it is written
        let plugins = resolve.plugins();
        self.by_syntax = (header.paths.iter().filter(|p| p.syntax))
            .map(|p| p.whole[..p.groups].to_string())
            .filter(|module| plugins.of_module(module).is_none())
            .collect();
        // A first name is read in the module's own scope first: among its children, and among the names that the other leaves bring. A leaf may go through a name that a later
        // leaf brings, so a leaf waits for those that it may go through (by a worklist: a header may chain as many leaves as it likes).
        let children: Vec<Child> =
            (resolve.children_given(from)).unwrap_or_else(|| header.mods.clone());
        let mut firsts = Vec::from_iter(header.paths.iter().map(|it| first_name(&it.whole)));
        firsts.dedup();
        firsts.sort_unstable();
        let bringing = header.bringing(|name| firsts.binary_search(&name).is_ok());
        let mut found: Vec<Option<Found>> = vec![None; header.paths.len()];
        // each leaf's path from a library's name on, once the leaf has been read
        let mut wholes = vec![Cow::from(""); header.paths.len()];
        // the last leaf that was read from the top with no other leaf to go by
        let mut before: Option<usize> = None;
        let mut waiting = vec![false; header.paths.len()];
        let mut heads = Heads::default();
        let mut work = Vec::new();
        for start in 0..header.paths.len() {
            let path = &header.paths[start];
            if let Some(j) = before.filter(|_| found[start].is_none())
                && let Some(led) = found[j].as_ref()
                && let Some(led) = self.beside((&header.paths[j], led), path, from, resolve)
            {
                (found[start], wholes[start]) = (Some(led), path.whole.as_str().into());
                continue;
            }
            work.push(start);
            while let Some(&k) = work.last() {
                let path = &header.paths[k];
                let first = path.whole.split('.').next().expect("a path has a segment");
                // (A leaf's own name is no candidate for its own first name: `use store` and `use store.X as store` read the library. Nor is that of a second leaf of the very same
                // path and name, which can say no more: `use store` written twice makes one row.)
                let brought_in = |block| {
                    let all = bringing.get(&(block, first)).into_iter().flatten().copied();
                    all.filter(|j| {
                        let other = &header.paths[*j];
                        let twin = other.whole == path.whole && other.local == path.local;
                        !twin && !path.rooted && !path.for_a_term
                    })
                };
                // (in a named block its own names come first)
                let block =
                    (path.block.as_deref()).filter(|it| brought_in(Some(it)).next().is_some());
                let is_a_child =
                    !path.for_a_term && block.is_none() && children.iter().any(|c| c.name == first);
                let others = || brought_in(block).filter(|_| !is_a_child);
                if found[k].is_none()
                    && !path.syntax
                    && let Some(j) = others().find(|j| found[*j].is_none())
                {
                    match waiting[j] {
                        true => {
                            let why = format!(
                                "`{first}` is what another `use` line of this header brings, and that line goes through a name that this one brings: the lines go round in a circle. Begin the path of one of them at a library, `package.…`"
                            );
                            found[k] =
                                Some(path.found(first.to_string(), Err(WhyNot::whole(why)), true));
                        }
                        false => {
                            waiting[k] = true;
                            work.push(j);
                        }
                    }
                    continue;
                }
                if found[k].is_none() {
                    let nearer = match path.rooted {
                        true => None,
                        // (The lexer finds the plug-in of a line that brings syntax by the line's first name as it is written, before any header is read.)
                        false if path.syntax => {
                            let nearer = is_a_child || others().next().is_some();
                            nearer.then(|| {
                                Err(WhyNot::whole(format!(
                                    "a line that brings syntax begins at a library, and `{first}` is something nearer here, a child of this module or what another `use` line brings: write `from package.{}…`",
                                    crate::names::written(first)
                                )))
                            })
                        }
                        false if is_a_child => Some(Ok(Nearer {
                            path: format!("{from}.{first}"),
                            item: None,
                            a_module: true,
                            covers_a_library: false,
                        })),
                        false => brought_by(others().map(|j| {
                            let led = found[j].as_ref().expect("waited for");
                            (led, &*wholes[j], header.paths[j].groups == 0)
                        })),
                    };
                    found[k] = Some(match nearer {
                        None => {
                            let (whole, led) = self.find_from_the_top(path, from, resolve);
                            let alone = [None, path.block.as_deref()]
                                .iter()
                                .all(|block| !bringing.contains_key(&(*block, first)));
                            before = (alone && whole == path.whole).then_some(k);
                            wholes[k] = whole.into();
                            led
                        }
                        Some(Ok(mut nearer)) => {
                            nearer.covers_a_library = begins_a_path(first, from, resolve);
                            let whole = match path.whole.split_once('.') {
                                Some((_, rest)) => format!("{}.{rest}", nearer.path),
                                None => nearer.path.clone(),
                            };
                            let (whole, fewer) = below_a_mount(path, &whole, from, resolve);
                            wholes[k] = whole.into();
                            let through = (&*nearer.path, fewer);
                            let led = self.find_below(path, through, &wholes[k], from, resolve);
                            if let Some(place) = path.places.last() {
                                heads.insert(*place, nearer);
                            }
                            led
                        }
                        // (as a rule: the line that brings the name is refused, and this one is told the same)
                        Some(Err(why)) => path.found(first.to_string(), Err(why), true),
                    });
                }
                waiting[k] = false;
                work.pop();
            }
        }
        self.scopes
            .insert(from.to_string(), std::sync::Arc::new(heads));
        (found.into_iter())
            .map(|f| f.expect("each leaf has had its turn"))
            .collect()
    }

    /// [`Tree::find_from_the_top`], read off `other`: both bring items and differ in the last name alone, `other` ended at the module before it, and the new name is no child, mount or glob. `None`: go the long way.
    fn beside(
        &mut self,
        (other, led): (&UsePath, &Found),
        path: &UsePath,
        from: &str,
        resolve: &mut Resolve<'_>,
    ) -> Option<Found> {
        let how = |it: &UsePath| {
            let item = it.form == Some(LeafForm::Item) && !it.syntax;
            let marks = (
                it.rooted,
                it.for_a_term,
                it.leaf_of_a_text,
                it.ends_in_an_item,
            );
            item.then_some((marks, it.came()))
        };
        let (before, last) = path.whole.rsplit_once('.')?;
        let module = led.module.as_ref().ok()?;
        let alike = (how(path)?, &path.block, &*led.written) == (how(other)?, &other.block, before)
            && other.whole.rsplit_once('.')?.0 == before
            && (led.ends_in.as_ref() == Some(module) && !led.behind_a_row && last != "*")
            && (led.denotes.is_none() && !self.by_syntax.contains(&path.whole));
        let mut is_a_child = |tree: &mut Tree| {
            let children = tree.children(module, resolve).ok()?;
            let mounted = tree.mounts(from, resolve).child_of(module, last).is_some();
            Some(mounted || line_of(&children, last).is_some())
        };
        (alike && !is_a_child(self)?).then(|| Found {
            at: path.place_of(led.names - 1),
            ..led.clone()
        })
    }

    /// What the first names of the `use` paths of the module `module` stand for in its own scope, by the header that [`Tree::find_all`] last read for it.
    pub(crate) fn heads(&self, module: &str) -> std::sync::Arc<Heads> {
        self.scopes.get(module).cloned().unwrap_or_default()
    }

    /// Why a session cannot go by the project's mounts, if it cannot: one is ill made, or a library that the session can reach has one that meets another module. It is
    /// asked as every session opens, since no checked file and no line of the record holds it.
    pub(crate) fn a_mount_is_refused(&mut self, resolve: &mut Resolve<'_>) -> Option<String> {
        let (project, root) = resolve.project().filter(|(it, _)| !it.mounts.is_empty())?;
        if let Some(why) = project.ill_mounted() {
            return Some(why);
        }
        let reached = root.map(|root| project.reachable(root));
        let reached = reached.map(std::collections::BTreeSet::from_iter);
        let all: Vec<_> = (project.mounts.iter().zip(project.mounted_children()))
            .filter(|(it, _)| reached.as_ref().is_none_or(|all| all.contains(&it.by)))
            .map(|(it, child)| (project.libraries[it.by].name.clone(), it.at.clone(), child))
            .collect();
        let mut offered = Map::default();
        let refused = all.iter().find_map(|(by, at, child)| {
            resolve.named_whole(by).ok()?;
            let why = match child {
                None => (self.meets_a_child(at, by, resolve).map(str::to_string))
                    .or_else(|| self.meets_a_name((at, by), &mut offered, resolve))?,
                Some(child) => Self::meets_a_module(child, resolve)?,
            };
            Some(format!(
                "library `{by}` has a library mounted at `{at}`, {why}"
            ))
        });
        // (a text that was asked above, lies here and can't be read may declare what a mount stands on)
        let looked = (resolve.kept()).map_or_else(Default::default, |it| it.looked.clone());
        let mut unseen = self.lines.mods.sorted().filter(|it| it.1.is_err());
        refused.or_else(|| {
            unseen.find_map(|(it, err)| {
                let err = err.as_ref().err()?;
                if resolve.plugins().lack(it) {
                    return None;
                }
                match looked.a_file_of(it, resolve.project()?.0)? {
                    Ok(true) => Some(format!(
                        "antt cannot see whether a library is mounted on a name of module `{it}`: {err}"
                    )),
                    Err(why) => Some(format!(
                        "antt cannot see whether a library is mounted on a name of module `{it}`: {why}"
                    )),
                    Ok(false) => None,
                }
            })
        })
    }

    /// Of the mount `at` at the top of the tree of `by`: that a module declares a child there too, or that it lies in a library which is mounted as a child.
    fn meets_a_child(
        &mut self,
        at: &str,
        by: &str,
        resolve: &mut Resolve<'_>,
    ) -> Option<&'static str> {
        let (parent, child) = at.rsplit_once('.')?;
        let mounts = resolve.mounts(by);
        let above = (resolve.resolve_or_why(Some(by), &mounts.meant(parent)?)).ok()?;
        let in_it = |(child, _): &(String, String)| ModuleExports::seen_whole_from(child, &above);
        if mounts.children.iter().any(in_it) {
            return Some("below a child that is itself a mounted library: mount it elsewhere");
        }
        // (the child may be the very library that is mounted here)
        let there = mounts.child(&format!("{above}.{child}"));
        if there.is_some_and(|(_, library)| mounts.meant(at).as_ref() == Some(library)) {
            return None;
        }
        let (plugins, whole) = (resolve.plugins(), format!("{above}.{child}"));
        let mut files = (plugins.interfaces().iter()).filter_map(|it| it.archive.as_ref());
        let is_in = |it: &String| ModuleExports::seen_whole_from(&whole, it);
        let declared = matches!(self.child(&above, child, &above, resolve), Ok(Some(_)))
            || files.any(|it| it.parts().iter().any(is_in));
        declared.then_some(
            "where the module above declares a child too: a module comes from one place, so move one of the two",
        )
    }

    /// Of that mount: that a module on its way offers the next name of `at` and has no child of that name. Such a name may not stand beside a child either:
    /// a path through a row would read it, and the direct path the mounted library. `known`: [`Tree::offered_by`] of the modules that were asked about.
    fn meets_a_name(
        &mut self,
        (at, by): (&str, &str),
        known: &mut Map<String, Vec<String>>,
        resolve: &mut Resolve<'_>,
    ) -> Option<String> {
        let mounts = resolve.mounts(by);
        let meets = |(dot, _): (usize, &str)| {
            let next = antt_text::show::first_name(&at[dot + 1..]);
            let above = (resolve.resolve_or_why(Some(by), &mounts.meant(&at[..dot])?)).ok()?;
            // (a folder on the way is no module)
            if let Some((parent, child)) = above.rsplit_once('.') {
                self.child(parent, child, &above, resolve).ok()??;
            }
            let no_child = matches!(self.child(&above, next, &above, resolve), Ok(None));
            let offered =
                (known.entry(above)).or_insert_with_key(|above| self.offered_by(above, resolve));
            (no_child && offered.iter().any(|it| it == next)).then(|| format!(
                "and module `{}` has a type, a constructor, a rule set, a block or a `pub` import named `{next}`: move the mount, or rename that item",
                &at[..dot]
            ))
        };
        at.match_indices('.').find_map(meets)
    }

    /// The names that the text of `of` passes on, or declares `pub` as anything but a definition. (What a plug-in fills a module with is not known here, nor is a module of which there is only a part.)
    fn offered_by(&mut self, of: &str, resolve: &mut Resolve<'_>) -> Vec<String> {
        use crate::exports::What;
        let (mut work, mut met) = (vec![of.to_string()], std::collections::BTreeSet::new());
        let mut offered = Vec::new();
        while let Some(module) = work.pop() {
            let Ok(Some(header)) = self.header_of(&module, resolve) else {
                continue;
            };
            let parsed = header.of_a_text.then(|| self.parsed(&module, resolve));
            if let Some((src, toks, cst)) = parsed.flatten() {
                let declared = crate::exports::list(&module, &src, &toks, &cst).into_iter();
                let declared = declared
                    .filter(|it| module != of || !matches!(it.what, What::Def | What::Unfolding));
                // (and what blocks may pass on: the names in them, and those of lines among the declarations)
                let named = |d: &_| matches!(d, crate::cst::Decl::Module { name: Some(_), .. });
                let has_blocks = cst.decls.iter().any(named);
                let last =
                    |it: &str| Some(it.rsplit('.').next().filter(|_| has_blocks)?.to_string());
                let late = cst.uses_in_the_body().into_iter();
                offered.extend(late.filter_map(|it| last(toks.text(&src, it.local()))));
                offered.extend(
                    declared
                        .flat_map(|row| [last(&row.name), Some(row.name)])
                        .flatten(),
                );
                offered.extend(cst.decls.iter().filter_map(|d| match d {
                    crate::cst::Decl::Module { name, .. } => {
                        Some(toks.text(&src, (*name)?).to_string())
                    }
                    _ => None,
                }));
            }
            let found = self.find_all(&header, &module, resolve);
            for (path, found) in header.paths.iter().zip(found) {
                // (a glob, and a line that ends short of its last name, at what may be a block)
                let short = path.form == Some(LeafForm::Module) && !found.all;
                if short && (path.local.is_empty() || found.denotes.is_none() && module != of) {
                    let below = found.denotes.or(found.ends_in);
                    let below = below.filter(|_| path.public);
                    work.extend(below.filter(|below| met.insert(below.clone())));
                }
                offered.extend((path.public && !path.local.is_empty()).then(|| path.local.clone()));
            }
        }
        offered
    }

    /// Of a mount that is the child `whole` in its library's own tree: that something else lies there. (Not of a library that is not at hand. One that no line declares leads nowhere, and harms nothing.)
    fn meets_a_module(whole: &str, resolve: &mut Resolve<'_>) -> Option<String> {
        if resolve.plugins().lack(whole) {
            return None;
        }
        let looked = (resolve.kept()).map_or_else(Default::default, |it| it.looked.clone());
        let has_a_file = |(project, _)| looked.a_file_of(whole, project);
        let taken = match resolve.project().and_then(has_a_file) {
            Some(Ok(yes)) => yes,
            Some(Err(why)) => {
                return Some(format!(
                    "where antt cannot see whether a module lies too: {why}"
                ));
            }
            None => {
                resolve.no_module(whole).is_none()
                    || resolve.wants_its_text(whole)
                    || resolve
                        .children_given(whole)
                        .is_some_and(|all| !all.is_empty())
            }
        };
        taken.then(|| {
            "where a module lies too: a module comes from one place, so move one of the two"
                .to_string()
        })
    }

    /// [`Tree::find`] for `path`, whose first name nothing in the scope of `from` hides; with the path from a library's name on. A path that an author wrote goes by the mounts
    /// ([`crate::project::Mount`]).
    fn find_from_the_top(
        &mut self,
        path: &UsePath,
        from: &str,
        resolve: &mut Resolve<'_>,
    ) -> (String, Found) {
        let mounts = match path.came() {
            PathCame::AsData if !path.for_a_term => Default::default(),
            _ => self.mounts(from, resolve),
        };
        let module = match path.ends_in_an_item || path.form == Some(LeafForm::Item) {
            true => path.whole.rsplit_once('.').map_or("", |(before, _)| before),
            false => &path.whole,
        };
        if let Some((library, names)) = mounts.whole(module) {
            let read = UsePath {
                whole: format!("{library}{}", &path.whole[module.len()..]),
                groups: (path.groups + library.len()).saturating_sub(module.len()),
                places: path.places.iter().skip(names - 1).copied().collect(),
                ..path.clone()
            };
            let mut led = self.find(&read, from, resolve);
            led.names += names - 1;
            return (read.whole, led);
        }
        let named = path.whole.strip_suffix(".*").unwrap_or(&path.whole);
        let (b, folder) = mounts.past_the_folders(named);
        let hidden = !path.for_a_term && mounts.hide(antt_text::show::first_name(b));
        let led = (!hidden).then(|| self.find(path, from, resolve));
        // (a library with no text may stand where the folder is: what is no child of it is no mount either)
        let past = |led: &Found| match &led.module {
            Ok(_) => true,
            Err(WhyNot::NeitherChildNorName { parent, .. }) => parent.len() > folder.len(),
            Err(_) => led.written.len() > folder.len(),
        };
        let led = led.filter(|led| folder.is_empty() || past(led));
        let led = led.unwrap_or_else(|| {
            let why = WhyNot::no_such_beginning(b, antt_text::show::first_name(from), true);
            path.found(b.to_string(), Err(why), true)
        });
        (path.whole.clone(), led)
    }

    /// [`Tree::find`] for `path`, written in the module `from`, whose first name stands for the path `through` there: so that `whole` is what it says, from a library's name on. `fewer`: [`below_a_mount`].
    fn find_below(
        &mut self,
        path: &UsePath,
        (through, fewer): (&str, usize),
        whole: &str,
        from: &str,
        resolve: &mut Resolve<'_>,
    ) -> Found {
        let read = UsePath {
            whole: whole.to_string(),
            groups: 0,
            places: Vec::new(),
            rooted: true,
            ..path.clone()
        };
        let led = self.find(&read, from, resolve);
        // (of the path as it is written, the first name stands for all of `through`)
        let names = (led.names + 1 + fewer)
            .saturating_sub(through.split('.').count())
            .max(1);
        Found {
            at: (path.places.get(names - 1).or(path.places.last()).copied()).unwrap_or_default(),
            names,
            ..led
        }
    }

    /// The modules that the dotted names `mentioned` of the text begin with, read as the reader of names reads them
    /// (`Scoper::module_path`): those that the scope checker read as paths ([`UsePath::read_as_a_path`]). `found` is what [`Tree::find_all`] gave for `header`, path by path.
    /// - A name whose first segment is a module's qualifier, `Q.B.x` after `use lib.A as Q`: the path goes down from that module, and
    ///   is looked up as `lib.A.B.x`. It counts if it leads below the module, which the file needs already.
    /// - A name whose first segment is a child of `from`, in a text: `kid.x` is looked up as `from.kid.x`, and counts.
    /// - `Prim.Native.X.a` counts for the native extension's module `Prim.Native.X`, unless a line brings something
    ///   else under the name `Prim`. It is no file: whoever loads modules passes it over. It is told so that the file is known to lean
    ///   on the extension, and the reader goes down that path only if it was told.
    /// - A name whose first segment a line brings otherwise, and no line as a module's qualifier, is no path.
    /// - `package.lib.M.x` is the whole path `lib.M.x`, whatever the header brings under `lib` ([`UsePath::rooted`]).
    /// - Any other counts if it begins with the name of a library: `from`'s own, or one that it declares as a dependency.
    ///
    /// A plug-in's module is found as a file's is. `Prim.Axiom` is never listed: the scope checker has it in every file.
    pub(crate) fn find_mentioned(
        &mut self,
        header: &Header,
        mentioned: &[UsePath],
        found: &[Found],
        from: &str,
        resolve: &mut Resolve<'_>,
    ) -> Vec<Found> {
        let not_built_in = |module: &str| module.split('.').next() != Some(super::PRIM_MODULE_NAME);
        // what each name that the header brings stands for: a module's name if its whole path is one
        let mut brought: Map<&str, Option<&str>> = Map::default();
        for (path, found) in header
            .paths
            .iter()
            .zip(found)
            .filter(|it| it.0.block.is_none())
        {
            let module =
                (found.module.as_deref().ok()).filter(|_| found.all && !found.behind_a_row);
            // (An item and a module may share a spelling. A path goes down from the module, in whichever order the two lines stand.)
            let stands_for = brought.entry(path.local.as_str()).or_insert(module);
            *stands_for = stands_for.or(module);
        }
        // (And each child of the module, which its `mod` line puts in scope. Not for a module that a plug-in fills: a term that a host hands over sees no
        // child of the module that it is filled into.)
        let children = match header.of_a_text {
            true => (resolve.children_given(from)).unwrap_or_else(|| header.mods.clone()),
            false => Vec::new(),
        };
        let children: Vec<(String, String)> = children
            .into_iter()
            .map(|c| (format!("{from}.{}", c.name), c.name))
            .collect();
        // (It comes before whatever else the header brings under its spelling, as the reader of names has it.)
        for (whole, name) in &children {
            brought.insert(name.as_str(), Some(whole.as_str()));
        }
        let mut libraries: Map<String, bool> = Map::default();
        let mut names_a_library = |first: &str, resolve: &mut Resolve<'_>| {
            *(libraries.entry(first.to_string()))
                .or_insert_with(|| not_built_in(first) && begins_a_path(first, from, resolve))
        };
        // (the paths whose first name is read in the module's own scope and is a library's too: a refusal of such a path says so)
        let mut covering: Vec<(Span, Nearer)> = Vec::new();
        let mut out = Vec::new();
        for path in mentioned {
            let (first, rest) = path.whole.split_once('.').expect("a dotted name");
            // (`Prim` is a qualifier in every file, with or without a line `use Prim`, and a path goes down from it to a native
            // extension's module)
            let prim = super::PRIM_MODULE_NAME;
            if first == prim && (path.rooted || brought.get(first).is_none_or(|m| *m == Some(prim)))
            {
                let led = self.find(path, from, resolve);
                if led.written.starts_with(super::NATIVE_MODULE_PREFIX) {
                    out.push(led);
                }
                continue;
            }
            match brought.get(first).filter(|_| !path.rooted) {
                Some(Some(module)) if not_built_in(module) => {
                    let below = UsePath {
                        whole: below_a_mount(path, &format!("{module}.{rest}"), from, resolve).0,
                        places: Vec::new(),
                        ..path.clone()
                    };
                    let mut led = self.find(&below, from, resolve);
                    led.at = path.places.last().copied().unwrap_or_default();
                    if names_a_library(first, resolve) {
                        let nearer = Nearer {
                            path: module.to_string(),
                            item: None,
                            a_module: true,
                            covers_a_library: true,
                        };
                        covering.push((led.at, nearer));
                    }
                    // (A module that a line brings is needed already. A child is not, unless a line names it too: whoever calls this passes over what the lines gave.)
                    if led.written != **module
                        || !led.from_below.is_empty()
                        || children.iter().any(|(whole, _)| whole == module)
                    {
                        out.push(led);
                    }
                }
                Some(_) => {}
                None => {
                    if names_a_library(first, resolve) {
                        out.push(self.find_from_the_top(path, from, resolve).1);
                    }
                }
            }
        }
        if !covering.is_empty() {
            let heads = self.scopes.entry(from.to_string()).or_default();
            std::sync::Arc::make_mut(heads).extend(covering);
        }
        out
    }

    /// The longest beginning of `path`, written in the module `from`, that is a module. A last name that is to be an item's is no part of it, with two exceptions that are noted below.
    fn find(&mut self, path: &UsePath, from: &str, resolve: &mut Resolve<'_>) -> Found {
        let whole = path.whole.as_str();
        // (what may be a module: all of the path, or for syntax what stands around it)
        let within = if path.syntax {
            &whole[..path.groups]
        } else {
            whole
        };
        let beginnings = || {
            (within
                .char_indices()
                .filter(|(_, c)| *c == '.')
                .map(|(i, _)| i))
            .chain([within.len()])
            .map(|end| &within[..end])
        };
        // the built-in modules are no files and have no tree
        if within.split('.').next() == Some(super::PRIM_MODULE_NAME) {
            let longest = beginnings().rfind(|b| super::is_handed_to_every_file(b));
            let written = longest.unwrap_or(super::PRIM_MODULE_NAME).to_string();
            return path.found(written.clone(), Ok(written), true);
        }
        // (only a plug-in's module has syntax to give. Where none is registered for it, the module is what stands round
        // the leaf, whatever the tree holds: the scope checker says of that name that no plug-in is registered)
        let by_syntax = (self.by_syntax.iter()).find(|m| {
            within
                .strip_prefix(m.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        });
        if let Some(module) = by_syntax {
            // (walks follow a row to its module's text, so a row holds only a name that the resolver gives out)
            let named = match self.for_its_rows {
                true => resolve.resolve_or_why(Some(from), module),
                false => Ok(module.clone()),
            };
            return path.found(module.clone(), named, true);
        }
        let named =
            |resolve: &mut Resolve<'_>, written: &str| resolve.resolve_or_why(Some(from), written);
        // (the beginning, the module's name, and whether its `mod` line is marked `pub`)
        let mut found: Option<(&str, String, bool)> = None;
        // The module to which rows have led from there. A row brings its table with it, so nothing is fetched for it unless the path goes on down by a `mod` line.
        let mut by_rows: Option<String> = None;
        let (mut behind_a_row, mut unseen, mut ends_in) = (false, false, None);
        let (mut holders, mut from_below) = (Vec::new(), Vec::new());
        let link = |(written, module, public): &(&str, String, bool), behind_a_row: bool| {
            let behind = behind_a_row.then(|| module.clone());
            (Link::new(written.to_string(), behind), *public)
        };
        // (a text below the module that a row denotes sees more of it than the row shows)
        let of_a_text = path.leaf_of_a_text || path.ends_in_an_item;
        let own_view = |module: &String| {
            (of_a_text && module != from && ModuleExports::seen_whole_from(module, from))
                .then(|| module.clone())
        };
        let (mut refused, a_module) = (None, path.form == Some(LeafForm::Module));
        let before_the_last = within.rsplit_once('.').map_or("", |(before, _)| before);
        let (writer, beginning, module, public) = &self.came_to;
        // (`None` once a line on the way is not `pub`)
        let mut library = None;
        if !beginning.is_empty() && (from, before_the_last) == (writer, beginning) {
            found = Some((before_the_last, module.clone(), *public));
        } else if let Some(of) = self.of_the_writer(from, resolve).1.clone() {
            let all = self
                .came_in_public
                .get(before_the_last)
                .into_iter()
                .flatten();
            let mut all = all.filter(|it| std::sync::Arc::ptr_eq(&it.0, &of));
            found = (all.next()).map(|it| (before_the_last, it.1.clone(), true));
            library = Some(of);
        }
        let walked = found.as_ref().map(|(b, ..)| b.len());
        let mounts = self.mounts(from, resolve);
        for b in beginnings().skip_while(|b| Some(b.len()) <= walked) {
            let last = b.rsplit('.').next().expect("a path has a segment");
            let parent = (by_rows.as_ref()).or(found.as_ref().map(|(_, name, _)| name));
            let mounted = parent.and_then(|parent| mounts.child_of(parent, last));
            let behind = behind_a_row || by_rows.is_some() || mounted.is_some();
            let step = match parent {
                // the first segment: a library's name, so its root module
                None => match named(resolve, b) {
                    Ok(name) => Ok(Some((name, true))),
                    Err(why) => Err(self.no_such_beginning(why, b, path.came(), from, resolve)),
                },
                // (right behind a row the last name is a child's only if the leaf says that it brings a module: see below)
                Some(_) if by_rows.is_some() && b == whole && !a_module => Ok(None),
                Some(parent) => match self.children(parent, resolve) {
                    // (a module whose own header cannot be read is where the walk ends: it is that module which cannot be
                    // had, and loading it says why)
                    Err(_) => Ok(None),
                    Ok(children) => (self.lines.child_among(&children, parent, last, from))
                        .and_then(|c| match c {
                            Some(public) if behind => (resolve.named_whole(
                                &mounted.map_or(format!("{parent}.{last}"), |it| it.1.clone()),
                            ))
                            .map(|name| Some((name, public)))
                            .map_err(|why| WhyNot::in_the_words_of_a_resolver(None, why)),
                            Some(public) => named(resolve, b).map(|name| Some((name, public))),
                            None => Ok(None),
                        }),
                },
            };
            match step {
                // (the last name is an item's, though the module before it has a child so spelled, which the file may name or may not)
                Ok(Some(_)) | Err(_) if path.ends_in_an_item && found.is_some() && b == whole => {
                    break;
                }
                // (So for a leaf that brings an item. Not where no item can stand beside the child, or the table is the file's own: there the scope checker says that it is a module.)
                Ok(Some(_)) | Err(_)
                    if path.form == Some(LeafForm::Item)
                        && b == whole
                        && parent.is_some_and(|p| p != from && !self.lines.given.contains(p)) =>
                {
                    break;
                }
                Ok(Some((name, public))) => {
                    if by_rows.take().is_some() {
                        holders.extend(found.as_ref().map(|holder| link(holder, behind_a_row)));
                    }
                    library.take_if(|_| !public);
                    if b.len() == before_the_last.len() && !behind {
                        self.came_to = (from.into(), b.into(), name.clone(), public);
                        if let Some(library) = library.take() {
                            let all = self.came_in_public.entry(b.into()).or_default();
                            all.push((library, name.clone()));
                        }
                    }
                    (found, behind_a_row) = (Some((b, name, public)), behind);
                }
                // (a module that has children and no text, as a plug-in's may be, has no names but
                // its children: so what is not among them was meant for a module, and is told as one, in the resolver's words.
                // Why the parent has no text is told too: a plug-in may have failed to make it, and that is then the fault)
                Ok(None) => {
                    let parent = parent.expect("some beginning is a module");
                    // (a library's root, or a module that has children: one with neither text nor children is not there)
                    // (its children have been asked for on the way here, so nothing is asked again for each leaf of a line)
                    let a_node = self.lines.given.contains(parent)
                        && (!parent.contains('.')
                            || (self.lines.mods.get(parent))
                                .is_some_and(|c| c.as_ref().is_ok_and(|c| !c.is_empty())));
                    // (one whose text is only wanting is no node: the walk ends, and the refusal of its text is told)
                    if a_node
                        && let Some(no_text) = resolve.no_module(parent)
                        && !resolve.wants_its_text(parent)
                    {
                        let why = WhyNot::NeitherChildNorName {
                            of_the_child: resolve.read(&format!("{parent}.{last}")).err(),
                            parent: parent.clone(),
                            child: last.to_string(),
                            of_the_parent: no_text,
                        };
                        refused = Some((b, why));
                        break;
                    }
                    // (the path does not go on down from the module that the row before denotes)
                    from_below.extend(by_rows.as_ref().and_then(own_view));
                    // A row of that name that denotes a module. This finds what is to be fetched, and judges nothing: the scope checker goes through each row by its table. The file's own
                    // rows are no table's yet.
                    let a_glob = last == "*" && b == whole && path.local.is_empty();
                    // (a module above the file is in the file's own library, and so is a module that passes it on to the file)
                    let for_its_view =
                        of_a_text && parent.split('.').next() == from.split('.').next();
                    let asked = match whole[b.len()..].strip_prefix('.') {
                        // (Right behind a row the last name may be a member of an item of the row's spelling, which no header shows.)
                        None if path.form.is_none() => self.for_its_rows && by_rows.is_none(),
                        None => a_module && (self.for_its_rows || for_its_view),
                        Some(rest) => a_module || for_its_view || rest.contains('.'),
                    };
                    ends_in = Some(parent.clone());
                    if !asked || path.syntax || parent == from {
                        by_rows = a_glob.then(|| parent.clone());
                        break;
                    }
                    let sees_it_whole = ModuleExports::seen_whole_from(parent, from);
                    let rows = match sees_it_whole || !self.shows_no_row(parent, resolve) {
                        true => self.rows_of(parent, resolve),
                        false => Ok(None),
                    };
                    let rows = match rows {
                        Ok(rows) => rows.unwrap_or_default(),
                        Err(why) => {
                            refused = Some((b, why));
                            break;
                        }
                    };
                    let shown = |row: &&(Option<String>, bool)| row.1 || sees_it_whole;
                    if a_glob {
                        let all = rows.sorted().map(|(_, row)| row).filter(shown);
                        from_below.extend(all.filter_map(|row| own_view(row.0.as_ref()?)));
                        by_rows = Some(parent.clone());
                        break;
                    }
                    let row = rows.get(last).filter(shown).map(|(module, _)| module);
                    unseen = match row {
                        Some(row) => row.is_none(),
                        None => {
                            !self.below.is_empty()
                                && resolve.plugins().lack(parent)
                                && self.shown_by_its_part(parent, resolve).is_none()
                        }
                    };
                    if unseen {
                        let to_here = |told: &&Link| {
                            let left = whole.strip_prefix(&told.written);
                            left.is_some_and(|left| left.is_empty() || left.starts_with('.'))
                                && told.written.len() > b.len()
                        };
                        let told: Vec<Link> = self.told.iter().filter(to_here).cloned().collect();
                        for link in told {
                            if self.still_goes_down(&link, b.len(), from, resolve) {
                                holders.push((link, true));
                            }
                        }
                    }
                    by_rows = (row.cloned().flatten()).filter(|module| !is_builtin_module(module));
                    from_below.extend(by_rows.as_ref().filter(|_| b == whole).and_then(own_view));
                    if by_rows.is_none() {
                        break;
                    }
                }
                Err(why) => {
                    refused = Some((b, why));
                    break;
                }
            }
        }
        if let Some((b, why)) = refused {
            // (the scope checker comes there through the module that has the row)
            let holder = found.as_ref().filter(|_| by_rows.is_some());
            holders.extend(holder.map(|holder| link(holder, behind_a_row)));
            return Found {
                holders,
                from_below,
                ..path.found(b.to_string(), Err(why), true)
            };
        }
        let (written, name, public) = found.expect("a path has a segment");
        // (what stands round a leaf marked `syntax` is a module, all of it)
        if path.syntax
            && let Some(rest) = within[written.len()..].strip_prefix('.')
            && self.children(&name, resolve).is_ok()
        {
            let next = rest.split('.').next().expect("a path has a segment");
            let why = WhyNot::NoChildToGiveSyntax {
                parent: name,
                child: next.to_string(),
            };
            return path.found(format!("{written}.{next}"), Err(why), true);
        }
        Found {
            behind_a_row,
            holders,
            from_below,
            denotes: by_rows,
            unseen,
            ends_in,
            ..path.found(written.to_string(), Ok(name), public)
        }
    }

    /// Whether `from` may still step to each child at the end of a path that it was told ([`Tree::is_told`]): the last names that the path and the module's own name share, behind the first
    /// `seen` bytes of the path.
    fn still_goes_down(
        &mut self,
        told: &Link,
        seen: usize,
        from: &str,
        resolve: &mut Resolve<'_>,
    ) -> bool {
        let (mut path, mut module) = told.lent();
        while path.len() > seen
            && let Some(((above, name), (parent, child))) =
                path.rsplit_once('.').zip(module.rsplit_once('.'))
            && name == child
        {
            let children = self.children(parent, resolve);
            let step = children.map(|all| self.lines.child_among(&all, parent, child, from));
            if !matches!(step, Ok(Ok(Some(_)))) {
                return false;
            }
            (path, module) = (above, parent);
        }
        true
    }

    /// The rows of the module `module` that denote modules, by its header: each leaf that brings a module, and what its globs bring of that kind. They are the rows of its
    /// table. ([`Tree::holds_its_rows_to`].) `None`: it has none, its header cannot be had, or the rows go round in a circle, in which
    /// case the modules import one another and are refused for that. `Err`: there was no stack left.
    fn rows_of(&mut self, module: &str, resolve: &mut Resolve<'_>) -> Result<Option<Rows>, WhyNot> {
        if let Some(known) = self.rows.get(module) {
            self.met_a_circle |= known.is_none();
            return Ok(known.clone());
        }
        let no_stack = |stack: antt_terms::StackBudget| WhyNot::AtALimit {
            module: module.to_string(),
            limit: crate::elab::error::Limit::Stack,
            words: format!(
                "the chain of modules that pass one another on is too long for the {} MiB of stack the checker runs with (a limit of this build of the checker, not a judgment about the input)",
                stack.bytes() >> 20
            ),
        };
        if self.stack.exhausted() {
            return Err(no_stack(self.stack));
        }
        if let Some((rows, _)) = self.shown_by_its_part(module, resolve) {
            // (so that the resolver knows their libraries)
            let rows = (rows.into_iter()).inspect(|it| _ = resolve.named_whole(&it.1));
            let rows = rows.map(|(row, of)| (row, (Some(of), true)));
            let rows: Rows = rows.collect::<Map<_, _>>().into();
            (self.rows).insert(module.to_string(), Some(rows.clone()));
            return Ok(Some(rows));
        }
        let header = (self.header_of(module, resolve)).map_err(|_| no_stack(self.stack))?;
        let Some(header) = header else {
            return Ok(None);
        };
        if (header.paths.iter()).all(|path| path.for_a_term || path.form == Some(LeafForm::Item)) {
            return Ok(None);
        }
        self.rows.insert(module.to_string(), None);
        let at_work = (
            std::mem::take(&mut self.by_syntax),
            std::mem::replace(&mut self.for_its_rows, true),
            self.scopes.remove(module),
            std::mem::take(&mut self.told),
        );
        let found = self.find_all(&header, module, resolve);
        (self.by_syntax, self.for_its_rows, self.told) = (at_work.0, at_work.1, at_work.3);
        (self.scopes).extend(at_work.2.map(|heads| (module.to_string(), heads)));
        let rows = (self.rows_among(module, &header, &found, resolve))
            .map(|rows| self.as_a_lower_step_saw(module, rows));
        match &rows {
            Ok(rows) => self.rows.insert(module.to_string(), Some(rows.clone())),
            Err(_) => self.rows.remove(module),
        };
        rows.map(Some)
    }

    /// Whether no `pub` line of the module's header brings a module, so that nobody but those below it need ask for its rows.
    fn shows_no_row(&mut self, module: &str, resolve: &mut Resolve<'_>) -> bool {
        if self.show_no_row.contains(module) {
            return true;
        }
        let asked = self.asks_for_all_rows || self.rows.contains_key(module);
        if asked || resolve.plugins().lack(module) {
            return false;
        }
        let Ok(Some(header)) = self.header_of(module, resolve) else {
            return false;
        };
        let mut shown = (header.paths.iter()).filter(|it| it.public && it.block.is_none());
        let none = shown.all(|it| it.form == Some(LeafForm::Item));
        self.show_no_row.extend(none.then(|| module.to_string()));
        none
    }

    /// The header of the module `module`, if it can be had.
    pub(super) fn header_of(
        &mut self,
        module: &str,
        resolve: &mut Resolve<'_>,
    ) -> Result<Option<std::sync::Arc<Header>>, NoStack> {
        if !self.headers.contains_key(module) {
            let Ok(text) = text_of(module, resolve) else {
                return Ok(None);
            };
            // (its header is stated and costs no scan, so neither text nor hash is kept: the visit reads the module again)
            if let Some(stated) = text.plugin.as_ref().and_then(|it| it.built.as_ref()) {
                let header = std::sync::Arc::new(Header::of_what_is_stated(stated));
                self.headers.insert(module.to_string(), header.clone());
                return Ok(Some(header));
            }
            let look = Look::of(&text, self.stack, resolve)?;
            self.keeps_the_header(module, &look);
            self.texts.insert(module.to_string(), (text, look));
        }
        Ok(self.headers.get(module).cloned())
    }

    /// `rows`, and for each that is unseen the module which the checked file of a lower step has for it.
    fn as_a_lower_step_saw(&self, module: &str, rows: Rows) -> Rows {
        if !rows.any(|_, (of, _)| of.is_none()) {
            return rows;
        }
        let file = super::below::read_below(&self.below, module, false, false);
        let file = file.and_then(|(_, read)| read.ok());
        let table = (file.as_ref().and_then(|file| file.whole()?.1.interface()))
            .and_then(|table| serde_json::from_value(table["modules"].clone()).ok());
        let (mut rows, saw): (_, Vec<(String, String, bool)>) =
            ((*rows).clone(), table.unwrap_or_default());
        for (row, of, _) in saw {
            if let Some((unseen @ None, _)) = rows.get_mut(&row) {
                match antt_formats::rows::at_the_blank(&of) {
                    // (a named block is no module)
                    Some(_) => _ = rows.remove(&row),
                    None => *unseen = Some(of),
                }
            }
        }
        rows.into()
    }

    /// [`Tree::rows_of`] the module `holder`, whose header is `header`, given what [`Tree::find_all`] found for it.
    fn rows_among(
        &mut self,
        holder: &str,
        header: &Header,
        found: &[Found],
        resolve: &mut Resolve<'_>,
    ) -> Result<Rows, WhyNot> {
        type Made = Map<String, (Option<String>, bool)>;
        let mut rows = Made::default();
        let add = |rows: &mut Made, name: &str, module: Option<&String>, public: bool| {
            let row = (rows.entry(name.to_string())).or_insert_with(|| (module.cloned(), false));
            // (the same module under the same name by two lines is one row, `pub` if either line is; of one line the module may be unseen)
            if row.0.is_none() {
                row.0 = module.cloned();
            }
            row.1 |= public && module.is_none_or(|module| row.0.as_ref() == Some(module));
        };
        let mut globs = Vec::new();
        for (path, found) in header
            .paths
            .iter()
            .zip(found)
            .filter(|it| it.0.block.is_none())
        {
            let module = match &found.module {
                Err(why @ WhyNot::AtALimit { .. }) => return Err(why.clone()),
                Ok(_) if path.for_a_term || path.form == Some(LeafForm::Item) => continue,
                Ok(module) if found.all => Some(module),
                _ if found.denotes.is_none() && !found.unseen => continue,
                _ => found.denotes.as_ref(),
            };
            match path.local.is_empty() {
                true => globs.extend(module.map(|module| (module, path.public))),
                false => add(&mut rows, &path.local, module, path.public),
            }
        }
        // (What the file names covers what a glob brings, as in `Scoper::read_a_glob`: a child, a name that it declares, and a module that a leaf brings, under whatever name.)
        let named = rows.clone();
        let mut declared = None;
        globs.retain(|(below, _)| !self.shows_no_row(below, resolve));
        for (below, public) in globs {
            let Some(theirs) = self.rows_of(below, resolve)? else {
                continue;
            };
            for (name, (module, _)) in theirs.sorted().filter(|(_, (_, shown))| *shown) {
                let declared = declared.get_or_insert_with(|| self.declared_in(holder, resolve));
                let covered = declared.as_ref().is_none_or(|names| names.contains(name))
                    || (self.children(holder, resolve))
                        .is_ok_and(|all| line_of(&all, name).is_some())
                    || !named.contains_key(name)
                        && named.any(|_, (by, _)| by == module && by.is_some());
                if !covered {
                    add(&mut rows, name, module.as_ref(), public);
                }
            }
        }
        Ok(rows.into())
    }

    /// # Panics
    /// If [`Tree::rows_of`] has a row that the module's whole table `table` has not; or lacks one, of a text in a check that holds no part.
    #[cfg(debug_assertions)]
    #[expect(clippy::disallowed_fields, reason = "an assertion")]
    pub(crate) fn holds_its_rows_to(&mut self, table: &ModuleExports, resolve: &mut Resolve<'_>) {
        let Some(header) = self.headers.get(&table.module).cloned() else {
            return;
        };
        let Ok(rows) = self.rows_of(&table.module, resolve) else {
            return;
        };
        let mut made: Vec<_> = (table.modules.iter().filter(|row| row.table.block_in == 0))
            .map(|row| {
                (
                    row.spelling.to_string(),
                    (row.table.module.clone(), row.public),
                )
            })
            .collect();
        made.sort();
        let rows = (*rows.unwrap_or_default()).clone().into_sorted();
        let mut read: Vec<_> =
            (rows.filter_map(|(name, (module, public))| Some((name, (module?, public))))).collect();
        // (no walk goes through a row that denotes a built-in module)
        read.retain(|(_, (module, _))| !is_builtin_module(module));
        made.retain(|(_, (module, _))| !is_builtin_module(module));
        // (a part shows no rows: over parts a row may be missing here, and an unseen line may have lent it its mark)
        let no_part = self.below.is_empty() || resolve.plugins().absent().is_empty();
        (read.iter_mut().chain(&mut made)).for_each(|(_, (_, public))| *public &= no_part);
        made.retain(|row| header.of_a_text && no_part || read.contains(row));
        assert_eq!(read, made, "the rows of module `{}`", table.module);
    }

    /// The names that the text of the module `module` declares, by their characters. `None`: it does not parse.
    fn declared_in(&self, module: &str, resolve: &mut Resolve<'_>) -> Option<Vec<String>> {
        let (src, toks, cst) = self.parsed(module, resolve)?;
        let names = cst.declares().into_iter();
        Some((names.map(|name| toks.text(&src, name).to_string())).collect())
    }

    /// The text of the module `module`, parsed. `None`: it does not parse.
    fn parsed(
        &self,
        module: &str,
        resolve: &mut Resolve<'_>,
    ) -> Option<(std::sync::Arc<str>, Tokens, Cst)> {
        let (src, plugins) = (text_of(module, resolve).ok()?.src, resolve.plugins());
        let guests = crate::token::Guests::new(&plugins, self.stack);
        let (toks, cst) = super::parse_module(&src, guests).ok()?;
        Some((src, toks, cst))
    }

    /// `why`, the resolver's refusal of a path of the module `from` that begins with `first`, as the loader tells it. Of a first name that is no library's
    /// ([`WhyNot::NoSuchBeginning`]) the resolver does not know what the tree knows: whether it is a module at the top of `from`'s own library, which is told how it is written from
    /// there ([`WhyNot::AtTheTop`]; `came`: how the path came), and whether the host gives the children of that library's root. Both are data, so that a host can put them in its own
    /// words: Rattle does. So too for a library of the project that the writer's own reaches and does not declare, under a plug-in's root. For a library of files the resolver tells
    /// that in words, with the remedy: those stand, unless a module at the top has the name.
    pub(crate) fn no_such_beginning(
        &mut self,
        why: WhyNot,
        first: &str,
        came: PathCame,
        from: &str,
        resolve: &mut Resolve<'_>,
    ) -> WhyNot {
        let library = match &why {
            WhyNot::NoSuchBeginning { library, .. } => library.clone(),
            WhyNot::InWords { .. } => from.split('.').next().unwrap_or(from).to_string(),
            _ => return why,
        };
        match (self.child(&library, first, from, resolve), why) {
            (Ok(Some(_)), _) => WhyNot::at_the_top(first, &library, came),
            (Ok(None), WhyNot::NoSuchBeginning { first, library, .. }) => WhyNot::NoSuchBeginning {
                children_given: resolve.children_given(&library).is_some(),
                first,
                library,
                behind_package: came == PathCame::BehindPackage,
            },
            (Err(why), WhyNot::NoSuchBeginning { .. }) => why,
            (_, why) => why,
        }
    }

    /// Whether the module `parent` has a child `child`, and if so whether its `mod` line is marked `pub`. `Err`: it has one
    /// that the module `from` may not name, or its header cannot be read.
    fn child(
        &mut self,
        parent: &str,
        child: &str,
        from: &str,
        resolve: &mut Resolve<'_>,
    ) -> Result<Option<bool>, WhyNot> {
        let children = (self.children(parent, resolve))
            .map_err(|why| WhyNot::whole(cannot_be_seen(parent, child, &why)))?;
        self.lines.child_among(&children, parent, child, from)
    }

    /// Why the module `name` is no module, if no chain of `mod` lines leads to it from its library's root. The words speak of
    /// "this file": `with_its_path` has them give its path too, for a caller whose reader is not shown it.
    pub(crate) fn unlisted(
        &mut self,
        name: &str,
        with_its_path: bool,
        resolve: &mut Resolve<'_>,
    ) -> Option<String> {
        let mut parent = name.split('.').next()?.to_string();
        for child in name.split('.').skip(1) {
            let children = self.children(&parent, resolve);
            if matches!(&children, Ok(children) if line_of(children, child).is_some()) {
                parent = format!("{parent}.{child}");
                continue;
            }
            // (only now, where something is refused, are the files' paths asked for)
            let mut path_of = |module: &str| {
                let path = resolve.read(module).ok()?.path?;
                Some(format!(" ({})", path.display()))
            };
            let this = (with_its_path.then(|| path_of(name)).flatten()).unwrap_or_default();
            let (missing, unnamed) = match format!("{parent}.{child}") {
                whole if whole == name => (
                    format!("no `mod` line names this file{this}, so it is no module"),
                    "it".to_string(),
                ),
                above => {
                    let above = crate::names::written(&above);
                    (
                        format!(
                            "no chain of `mod` lines leads to this file{this}, so it is no module: none names module `{above}`, which lies above it"
                        ),
                        format!("module `{above}`"),
                    )
                }
            };
            let header = path_of(&parent).unwrap_or_default();
            // (the line is there to be pasted: a child `in` is written `mod «in»`)
            let line = crate::names::written(child);
            let given = self.lines.given.contains(&parent);
            let there = resolve.read(&parent).is_ok();
            // (each module's name too, as a text must write it)
            let wants = crate::message::wants_pub(&parent, child, true);
            let parent = crate::names::written(&parent);
            return Some(match children {
                Ok(_) if given => format!(
                    "module `{parent}` has no child `{line}`, so `{}` is no module: {wants}",
                    crate::names::written(name)
                ),
                Ok(_) => format!(
                    "{missing}: add `mod {line}` (or `pub mod {line}`) to the header of module `{parent}`{header}"
                ),
                Err(why) if there => format!(
                    "the header of module `{parent}`{header} cannot be read, so it is not known whether this file{this} is a module: {why}"
                ),
                Err(why) => format!(
                    "{missing}: {unnamed} wants `mod {line}` (or `pub mod {line}`) in the header of module `{parent}`{header}, and module `{parent}`: {why}"
                ),
            });
        }
        None
    }

    /// [`Tree::out_of_reach`] for a text, which comes to a library that is only a child in its own tree through that child.
    pub(crate) fn out_of_a_texts_reach(
        &mut self,
        name: &str,
        from: &str,
        resolve: &mut Resolve<'_>,
    ) -> Option<WhyNot> {
        let mounts = self.lines.mounts_for(from, resolve);
        let child = mounts.only_a_child(antt_text::show::first_name(name));
        (child.and_then(|child| self.out_of_reach(child, from, resolve)))
            .or_else(|| self.out_of_reach(name, from, resolve))
    }

    pub(crate) fn reached(&self, name: &str) -> Option<usize> {
        self.reached.get(name).copied()
    }

    /// Why the module `from` may not name the module `name`, if it may not: what a `use` path that leads to `name` is held
    /// to step by step ([`Tree::child`]), for a module that is named whole, by its name, and not by a path in a text. The
    /// words leave `from` out: it may be a module that a plug-in makes, whose name no author wrote, and several such
    /// modules that state one import are then told the same.
    pub(crate) fn out_of_reach(
        &mut self,
        name: &str,
        from: &str,
        resolve: &mut Resolve<'_>,
    ) -> Option<WhyNot> {
        // (who stands below the lowest line that is not `pub` stands below the others too)
        let passes = |to: &usize| *to == 0 || ModuleExports::seen_whole_from(&name[..*to], from);
        if self.reached.get(name).is_some_and(passes) {
            return None;
        }
        let (mut parent, mut private_to) = (name.split('.').next()?.to_string(), 0);
        for child in name.split('.').skip(1) {
            let children = match self.children(&parent, resolve) {
                Ok(children) => children,
                Err(why) => {
                    return Some(WhyNot::whole(cannot_be_seen(&parent, child, &why)));
                }
            };
            let (children_given, child) = (self.lines.given.contains(&parent), child.to_string());
            match line_of(&children, &child) {
                Some(line) if line.public => {}
                Some(_) if ModuleExports::seen_whole_from(&parent, from) => {
                    private_to = parent.len()
                }
                Some(_) => {
                    return Some(WhyNot::Private {
                        parent,
                        child,
                        named_from: None,
                        children_given,
                    });
                }
                None => {
                    return Some(WhyNot::NoSuchChild {
                        parent,
                        child,
                        children_given,
                    });
                }
            }
            parent = format!("{parent}.{child}");
        }
        self.reached.insert(parent, private_to);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_has_nothing_of_what_was_read_ahead() {
        let (kept, path) = (Kept::default(), std::path::Path::new("/nowhere/A.antt"));
        let copy = kept.clone();
        held(&kept.ahead.0).insert(path.into(), Some(("old".into(), String::new(), None)));
        assert!(kept.read(path).is_ok() && copy.read(path).is_err());
    }

    /// That one module has come to a private one does not let another come there.
    #[test]
    fn who_may_name_a_module_is_asked_of_each() {
        let texts = [("L", "mod P\npub mod Q\n"), ("L.P", "mod X\npub mod Y\n")];
        let texts = texts.map(|(name, text)| (name.to_string(), text.to_string()));
        let mut modules = crate::session::MemoryModules(texts.into_iter().collect());
        let mut tree = Tree::new(antt_terms::StackBudget::UNLIMITED);
        let mut may = |name, from| tree.out_of_reach(name, from, &mut modules).is_none();
        for _ in 0..2 {
            assert!(may("L.P.X", "L.P.Y") && !may("L.P.X", "L.Q") && !may("L.P.X", "M"));
            assert!(may("L.P.Y", "L.Q") && !may("L.P.Y", "Lo") && may("L.Q", "M"));
        }
        let mut newer = Child::among(["L.Q"], "L");
        newer[0].public = false;
        tree.seed("L", &newer);
        assert!(tree.out_of_reach("L.Q", "M", &mut modules).is_some());
    }
}
