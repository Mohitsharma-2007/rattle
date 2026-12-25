// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Where a dotted name begins, and the way down from there: one walk over the graph of names (docs/elaborator/s3-scope-and-resolution.md, §3.5).
//!
//! Names form one graph. At the top stand the libraries and `Prim`; under a library its modules; under a module its items; under a data
//! type or a record its members. A `use` leaf adds one edge, from the module that writes it to what it names.
//! A place sees frames, nearest first: binders; the file's own blocks around it; the module's top level with what its header brings;
//! `Prim` and its `pub` names; the libraries. Before a dot a name means the nearest binding of its spelling, as anywhere else, and each further
//! name follows the edge of that name out of the node reached. From what has no members no edge leads: in a term the further names are
//! projections from it, be it the first name's binding or a definition at the end of a path, and elsewhere the name is an error.
//!
//! This file holds the way as far as it leads through modules, and the first step where it begins at a type. What a module's table or a type
//! has under the last names is read by [`Scoper::module_member`] and [`Scoper::dotted_member`].

use super::*;

/// A node that has members.
enum At {
    /// a module, by its whole name. Of a module that only leads on to one that the place's context holds, no table is at hand
    Module {
        name: String,
        table: Option<Arc<ModuleExports>>,
    },
    /// a record or a data type
    Type(GlobalId),
}

/// What the first name of a dotted name means ([`Scoper::head`]).
enum Head {
    /// a node that has members, and whether it stands at the roots, so that the names are a module's whole path
    At(At, bool),
    /// the library that is mounted at the path which so many names spell ([`crate::project::Mount`])
    Mounted(String, usize),
    /// two nodes under one name: an item that has members, and the module that a `use` line brings under the item's spelling, with its table.
    /// The next name is looked for among the item's members first ([`Scoper::path_begins`])
    Shared(GlobalId, Arc<ModuleExports>),
    /// something that has no members, or several things that `use` lines or the prelude bring, which the first name's own reading refuses:
    /// what it is, in words
    NoMembers(&'static str),
    /// nothing, or several things of the file's own, of which none can be chosen
    Nothing,
}

/// What the tree of modules says of the next name at a module that the walk has reached ([`Scoper::by_the_tree`]).
pub(super) enum ByTheTree {
    /// the module has a child of that name, which this file may name
    AChild,
    /// it has one, which this file may not name: why not
    Barred(WhyNot),
    /// it has none
    NoChild,
    /// its `mod` lines have not been read
    NotRead,
}

/// A step of the walk down a dotted name ([`Scoper::module_below`]).
enum Step {
    /// to a module: its whole name, and its table if that is at hand
    To(String, Option<Arc<ModuleExports>>),
    /// nowhere, and what is left of the name is not for the table either: the next name is a child that this file may not name, or the module's `mod` lines have not been read, or
    /// [`Scoper::sees_one_of_two`] holds
    Short,
    /// the next name is no module's: what is left of the name is for the table of the module reached
    NoModule,
}

/// A dotted name as the walk reads it ([`Scoper::dotted`]).
#[derive(Clone, Copy)]
pub(super) struct Dotted<'x> {
    /// it is written behind the keyword `package`: its first name is read among the libraries and `Prim` alone, whatever the text binds
    pub(super) rooted: bool,
    /// its names as they are spelled, joined by dots. The keyword is none of them
    pub(super) names: &'x str,
}

impl<'x> Dotted<'x> {
    /// `names` with no keyword before them.
    pub(super) fn plain(names: &'x str) -> Dotted<'x> {
        let rooted = false;
        Dotted { rooted, names }
    }

    /// The name at token `t` of `toks`, dotted or not. Here the lexer is asked what a dotted name begins with
    /// ([`crate::token::segments`]). Past this nothing looks for the keyword in a spelling, where `«package».x` and `package.x` are alike.
    pub(super) fn at(src: &'x str, toks: &'x Tokens, t: TokIx) -> Dotted<'x> {
        let names = toks.text(src, t);
        // (only the lexer makes a dotted token, so one stands in the text)
        let first = (toks.kind(t) == TokKind::QName)
            .then(|| crate::token::segments(src, toks.span(t)).next())
            .flatten();
        match first {
            Some(first) if first.kind == TokKind::Rw(crate::token::Rw::Package) => Dotted {
                rooted: true,
                names: &names[first.text.len() + 1..],
            },
            _ => Dotted::plain(names),
        }
    }
}

/// The name as a message states it, so that it reads back: the keyword as it is, and each name escaped where it must be.
impl std::fmt::Display for Dotted<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.rooted {
            true => f.write_str(&crate::names::written_behind_package(self.names)),
            false => f.write_str(&crate::names::shown(self.names)),
        }
    }
}

/// What a dotted name begins with ([`Scoper::path_begins`]).
pub(super) enum Begins<'x> {
    /// modules: the table of the last of them, as this file sees it, and what is left of the name
    Modules(Arc<ModuleExports>, &'x str),
    /// modules, of which one is not to be had: the whole name of the module at which the walk stopped, and what is left of the name. That module's table is not at hand, or the next name is a
    /// child of it that this file may not name ([`Scoper::not_had`])
    NotHad(String, &'x str),
    /// a record or a data type: that, its name as written, and what is left of the name
    Type(GlobalId, &'x str, &'x str),
    /// a path that leads to the file's own module: what is left of the name ([`Scoper::own_member`])
    Own(&'x str),
    Nothing,
}

use antt_text::show::first_name;

impl<'a, 't> Scoper<'a, 't> {
    /// [`Dotted::at`] of this text's token `t`.
    pub(super) fn dotted(&self, t: TokIx) -> Dotted<'a> {
        Dotted::at(self.src, self.toks, t)
    }

    /// The table of the module `name`, a whole name, as this file sees it, if the place's context holds the module: a line of the header names
    /// it, the loader fetched it for a path of the text ([`Self::with_mentioned`]), or it is `Prim.Axiom`, `Prim.Derive` or `Prim.Cof`. Or why the loader could not fetch it. A term that a
    /// front end hands over has only what its lines name, and the last two, which antt's prints name.
    pub(super) fn held(&self, name: &str) -> Option<Result<&Arc<ModuleExports>, &WhyNot>> {
        let unmarked = Unmarked::of(name);
        let name = unmarked.characters();
        if let Some(table) = self.taken_from.get(&unmarked) {
            return Some(Ok(table));
        }
        // (`Prim`, or a library's root that no line has applied)
        let plain = |t: &&Arc<ModuleExports>| t.module == name && t.taken_at.is_empty();
        if let Some(table) =
            (self.frames.lines()).find_map(|it| it.qualifiers.get(&unmarked).filter(plain))
        {
            return Some(Ok(table));
        }
        // (these go with the build, so the loader has nothing to fetch or to note for them)
        let fetched = |all: &[String]| {
            name == crate::session::AXIOM_MODULE_NAME
                || all.binary_search_by(|m| (**m).cmp(name)).is_ok()
        };
        let printed = [
            crate::session::DERIVE_MODULE_NAME,
            crate::session::COF_MODULE_NAME,
        ];
        (printed.contains(&name) || fetched(self.mentioned.as_ref()?))
            .then(|| Some(self.available.get(name)?.as_ref()))?
    }

    /// Whether `name`, a module's whole name, is that of the file's own module, in a text whose own path is read: a file's. (A term that a front end hands
    /// over names only the modules that its import lines name.)
    pub(super) fn is_the_own_module(&self, name: &str) -> bool {
        self.mentioned.is_some() && self.module_name.as_deref() == Some(name)
    }

    /// Whether the module `name`, a plain whole name, leads on to a module that the place's context holds: the loader was asked for a module below it, or a line names one. So do the file's
    /// own module, and each module above it.
    pub(super) fn leads_on(&self, name: &str) -> bool {
        let below = |m: &str| m.strip_prefix(name).is_some_and(|r| r.starts_with('.'));
        let own = || (self.module_name.as_deref()).filter(|_| self.mentioned.is_some());
        let first_below = |all: &Vec<String>| {
            let before = |m: &String| m.bytes().lt(name.bytes().chain(*b"."));
            all.get(all.partition_point(before))
                .is_some_and(|m| below(m))
        };
        self.mentioned.iter().any(first_below)
            || own().is_some_and(|m| m == name || below(m))
            || self.taken_from.any(|path, _| below(path))
    }

    /// The module `name` at the roots as a node, if its table is at hand or it leads on ([`Self::leads_on`]), then with no table. It is asked for.
    fn module_at(&self, name: String) -> Option<At> {
        let name = Unmarked::of(&name).to_string();
        self.asked.asks_for(&name);
        let table = match self.held(&name) {
            Some(Ok(table)) => Some(Arc::clone(table)),
            // (one that could not be fetched may still lead on to one that was)
            _ if self.leads_on(&name) => None,
            _ => return None,
        };
        Some(At::Module { name, table })
    }

    /// Notes that a walk ended at `module`, reached by `route`, with no table, if another check could read on: the loader's reason is one to which no file is held ([`WhyNot::a_file_is_held_to_it`]), its native extension is not enabled, or its library is not at hand.
    /// Not for a host's term, which reaches only what its lines name, nor in a probe, on which no result rests.
    fn finds_nothing_at(&self, module: &str, route: &str) {
        if self.mentioned.is_none() || self.in_a_probe {
            return;
        }
        for path in [module, route] {
            if let Some(Err(why)) = self.held(path)
                && !why.a_file_is_held_to_it()
            {
                return self.asked.cannot_use(module, why);
            }
        }
        if module.starts_with(crate::session::NATIVE_MODULE_PREFIX) {
            let unknown = WhyNot::whole("no native extension of that name is enabled");
            if let Err(why) = self.held(module).unwrap_or(Err(&unknown)) {
                self.asked.cannot_use(module, why);
            }
        }
        if self.plugins.lack(module) {
            self.asked.finds_nothing_under(module);
        }
    }

    /// The module `name`, a plain whole name, which is a module by the tree: it is asked for, so that the loader fetches it, and its table is given if that is at hand. `route`: the way by which
    /// the walk has come there, from a library's name on. Behind a row the loader has the module under that.
    fn child_at(&self, name: String, route: &str) -> (String, Option<Arc<ModuleExports>>) {
        // (a child at which a library is mounted is that library's root, as behind a row)
        let mounted = self.mounted_as(&name).map(|(_, library)| library.clone());
        if mounted.is_some() {
            self.asked.goes_through_a_row();
        }
        let name = mounted.unwrap_or(name);
        self.asked.asks_for(&name);
        let by = |path: &str| self.held(path)?.ok().filter(|t| t.module == name);
        // (for a print that is read back nothing is fetched: the table may lie under another way to the module)
        let elsewhere = || {
            let mut all = self.read_once.then(|| self.available.sorted())?;
            all.find_map(|(_, it)| it.as_ref().ok().filter(|t| t.module == name))
        };
        let table = (by(route).or_else(|| by(&name)).or_else(elsewhere)).map(Arc::clone);
        (name, table)
    }

    /// Whether the module `module` has a child `name`. Of the file's own module its header tells, and of any other the `mod` lines that the session has read
    /// ([`Self::with_mod_lines`]). A text with no tree has the modules that its lines state, and so has every text below `Prim`: there a module has a child if such a module is among those, or
    /// leads on to one. `whole`: the way began at the roots. From a name that the header brings, no way leads down in a term that a front end hands over.
    pub(super) fn by_the_tree(&self, module: &str, name: &str, whole: bool) -> ByTheTree {
        if self.is_the_own_module(module) {
            return match self.own_child_named(name) {
                Some(_) => ByTheTree::AChild,
                None => ByTheTree::NoChild,
            };
        }
        // (where the file itself stands is known by its name, whoever has read the lines above it)
        let below = format!("{module}.{name}");
        if self.sees_the_whole_of(&below) {
            return ByTheTree::AChild;
        }
        let built_in = module.split('.').next() == Some(crate::session::PRIM_MODULE_NAME);
        if let Some(lines) = self.mod_lines.as_ref().filter(|_| !built_in) {
            let here = self.module_name.as_deref().unwrap_or_default();
            match lines.child(module, name, here) {
                None if self.read_once => {}
                None => return ByTheTree::NotRead,
                Some(Ok(Some(_))) => return ByTheTree::AChild,
                Some(Ok(None)) => return ByTheTree::NoChild,
                Some(Err(why)) => return ByTheTree::Barred(why),
            }
        }
        // (A term that a front end hands over reaches the built-in module that a line of its scope names: no name for the module comes with a leaf that brings an item of it.)
        let goes_down = whole || built_in || self.mentioned.is_some();
        if !goes_down {
            return ByTheTree::NoChild;
        }
        match self.held(&below) {
            Some(Ok(_)) => ByTheTree::AChild,
            // (one that could not be fetched may still lead on to one that was)
            _ if self.leads_on(&below) => ByTheTree::AChild,
            Some(Err(why)) => ByTheTree::Barred(why.clone()),
            None => ByTheTree::NoChild,
        }
    }

    /// The whole name of the child `name` of the text's own module, if it has one: by a `mod` line, or given ([`Scoper::with_given_children`]). Only in a text whose own path is
    /// read, a file's.
    pub(super) fn own_child_named(&self, name: &str) -> Option<String> {
        let own = (self.module_name.as_deref()).filter(|_| self.mentioned.is_some())?;
        let name = Unmarked::of(name);
        (self.declared_children().any(|c| c == name) || self.is_a_given_child(&name))
            .then(|| format!("{own}.{name}"))
    }

    /// Whether `name` is a given child. The answer is noted for the checked file, if the text is a plug-in's or has such children.
    pub(super) fn is_a_given_child(&self, name: &Unmarked<'_>) -> bool {
        let is_one = self.given_children.contains(name);
        if !self.given_children.is_empty() || self.is_a_plugins() {
            let asked = AskedOutside::Given(name.characters().to_string(), is_one);
            self.asked_outside.borrow_mut().insert(asked);
        }
        is_one
    }

    /// Whether a given child takes the name of a row that is to be made. A yes is noted. (After a no the row is in the checked file, which goes when a child takes its name.)
    pub(super) fn some_given_child(&self, takes_it: impl Fn(&Unmarked<'_>) -> bool) -> bool {
        let child = self.given_children.iter().find(|child| takes_it(child));
        child.is_some_and(|child| self.is_a_given_child(child))
    }

    /// A line brings `name`. Below the header or in a named block that makes no such row, so a no is noted too.
    pub(super) fn a_line_brings(&self, name: &Unmarked<'_>) {
        if self.mentioned.is_some() && (self.header_told || self.in_a_named_block()) {
            self.is_a_given_child(name);
        }
    }

    /// What the innermost of the file's own blocks that bind `name` binds it to, if that has members: a record or a data type.
    fn own_with_members(&self, name: &str) -> Option<GlobalId> {
        match self.lookup_blocks(name) {
            Some(Visible::Global(r)) if self.globals.looks().is_namespace(r) => Some(r),
            _ => None,
        }
    }

    /// Whether there is such a thing ([`Self::own_with_members`]): it hides a module's path that begins like it.
    pub(super) fn has_members_here(&self, name: &str) -> bool {
        self.own_with_members(name).is_some()
    }

    /// Whether the name that `item` of an `open` would bind means something here already ([`crate::session::entry::GuestScope::opened_outermost`]). It goes by what the
    /// host has stated, and by what the leaves found when they were read.
    pub(crate) fn is_spoken_for(&self, item: &crate::session::entry::GuestItem) -> bool {
        let crate::session::entry::Brings::Item { path, rename } = &item.brought;
        (rename.as_ref().or(path.last())).is_some_and(|name| self.spoken_for(name))
    }

    pub(crate) fn spoken_for(&self, name: &crate::names::Name) -> bool {
        let name = name.canonical();
        // (an operator's part is read as no name: so it would hide what is so spelled)
        let parts = crate::elab::parts_of(name);
        std::iter::once(name)
            .chain(parts)
            .any(|word| self.means_something(word))
    }

    pub(super) fn means_something(&self, name: &str) -> bool {
        self.lookup_frames(name).is_some()
            || self.ops_at(usize::MAX).is_part(name)
            || self.lookup_local(name).is_some()
            || self.frames.qualifier(name).is_some()
            || self.held(name).is_some()
            || self.leads_on(Unmarked::of(name).characters())
            || self.mounts.lie_below(Unmarked::of(name).characters())
            || self.mounts.whole(name).is_some()
            || self.is_lent_alone(name)
            || (self
                .names_alone
                .iter()
                .filter(|it| self.the_host_refuses(it)))
            .any(|it| crate::elab::parts_of(it).any(|part| part == name))
    }

    /// Whether a host lends names behind `name` alone ([`crate::session::entry::LentPath::behind`]), or refuses `name`. It hides what the header and the prelude bring.
    pub(crate) fn is_lent_alone(&self, name: &str) -> bool {
        self.names_alone.iter().any(|alone| alone == name)
    }

    /// What a dotted name begins at: the nearest binding of its first name, whatever that is. `rooted`: it is written behind `package` ([`Dotted::rooted`]).
    /// A binding that has no members hides what stands further out, as it does for a bare name. Such a binding is a
    /// binder, a `where`-bound function, an opened field, a constructor or a plain definition, of the file's, of a `use` line's or of the
    /// prelude's. So under a variable `r` the name `r.f` is never a path. ([`Scoper::refuse_behind_a_name_that_is_being_declared`] sees to a name that is being declared, which stands
    /// in no frame yet.)
    ///
    /// `past`: for the words of a refusal alone. What has no members is passed over, so that the refusal can say what it hides.
    fn head(&self, rooted: bool, names: &[&str], past: bool) -> Head {
        let first = names[0];
        let with_members = |g: GlobalId| self.globals.looks().is_namespace(g);
        let prim = crate::session::PRIM_MODULE_NAME;
        let module = |t: &Arc<ModuleExports>| At::Module {
            name: t.module.clone(),
            table: Some(Arc::clone(t)),
        };
        // (In a term that a front end hands over it leads only where a whole path leads there, into the modules that the term's lines name.)
        if rooted {
            let at = match first == prim {
                true => self
                    .header()
                    .qualifiers
                    .get(&Unmarked::of(prim))
                    .map(module),
                false => return self.at_the_roots(names, false),
            };
            return at.map_or(Head::Nothing, |at| Head::At(at, true));
        }
        // a binder; then what the innermost of the file's own blocks that bind the name binds it to
        if self.lookup_local(first).is_some() && !past {
            return Head::NoMembers("a local variable");
        }
        if let Some((block, beside)) = self.block_named(first) {
            match (self.table_of_a_block(block, &names[1..], false), beside) {
                (Some(table), Some(item)) => return Head::Shared(item, table),
                (Some(table), None) if names.len() > 1 => return Head::At(module(&table), false),
                (None, Some(item)) if names.len() == 2 && self.has_member(item, names[1]) => {
                    return Head::At(At::Type(item), false);
                }
                (None, _) if names.len() > 1 => return Head::Nothing,
                _ => {}
            }
        }
        // (A child of this module comes before what the module's table has under that spelling, as at any later step: [`Self::module_below`]. So before a declaration of the module's own. What
        // is no name of the module hides the child: a nearer block's name, and one that an `open` line brings.)
        let child = (self.own_child_named(first)).filter(|_| !self.frames.a_table_has(first));
        let gives_way = child.is_some() && self.frames.nearest_is_of_the_module(first);
        const OPENED: &str = "a field that an `open` line brings";
        let mut by_a_star = false;
        match self.lookup_blocks(first).filter(|_| !gives_way) {
            Some(Visible::Global(r)) if with_members(r) => return Head::At(At::Type(r), false),
            Some(_) if past => {}
            // (It yields to a path. So the walk is that of a reading which elaborates nothing, and does not know the name.)
            Some(Visible::Opened(k)) if self.opened[k as usize].came_by_a_star(self.toks) => {
                by_a_star = true;
            }
            Some(Visible::Opened(k)) if self.opened[k as usize].untyped => {
                return Head::NoMembers("a name whose line was refused");
            }
            Some(Visible::Opened(_)) => return Head::NoMembers(OPENED),
            Some(Visible::Where(_)) => return Head::NoMembers("a `where`-bound function"),
            Some(Visible::Global(g))
                if !matches!(self.globals.get(g).kind, GlobalKind::Con { .. }) =>
            {
                return Head::NoMembers("a definition of this file");
            }
            Some(Visible::Global(_) | Visible::Cons(_)) => {
                return Head::NoMembers("a constructor of this file");
            }
            Some(Visible::Ambiguous(_)) => return Head::Nothing,
            None if self.is_lent_alone(first) => return Head::Nothing,
            None => {}
        }
        // a child of this module: its `mod` line puts it in the module's scope. (The one name is not the child's whole path, so it does not stand at the roots.)
        if let Some(child) = child {
            // (a line of a named block may bring a type under its name)
            if let (Some(item), [_, member]) = (self.type_named(first), names)
                && (self.frames.means(first)).is_some_and(|it| !it.own && it.at > HEADER)
                && self.has_member(item, member)
            {
                return Head::At(At::Type(item), false);
            }
            // (a line of the header may bring the child itself under its name: then it is at hand with the header, and is not asked for)
            let brought = self.frames.qualifier(first);
            let is = (self.mounted_as(&child)).map_or(&child, |(_, library)| library);
            return match brought.filter(|t| t.module == *is) {
                Some(t) => Head::At(module(t), false),
                None => {
                    let (name, table) = self.child_at(child.clone(), &child);
                    Head::At(At::Module { name, table }, false)
                }
            };
        }
        // what the header brings
        self.uses_the_spelling(first);
        // (A module comes before an item of its spelling that has no members. `Prim` by itself comes with the prelude, further out.)
        let brought = self.frames.qualifier(first).filter(|_| first != prim);
        match (brought, brought.and_then(|_| self.shared(first))) {
            (Some(t), Some(item)) => return Head::Shared(item, Arc::clone(t)),
            (Some(t), None) if names.len() > 1 => return Head::At(module(t), false),
            _ => {}
        }
        let brings = |it: &(_, &Frame<'_>)| it.1.lines.imports.denotes(first).is_some();
        let at = self.frames.outward().find(brings).map_or(HEADER, |it| it.0);
        let imports = &self.frames[at].lines.imports;
        let came = |how: Came| -> Vec<GlobalId> {
            (imports.members(first).filter(|m| m.came == how))
                .map(|m| m.global)
                .collect()
        };
        // (Whatever a line brings under the first name decides how the whole name is read, also where it only stands in a path's way: so the
        // line is used, [`Scoper::unused_leaves`]. A walk for the words of a refusal marks it too. That costs a warning at most, in a text that is refused anyway.)
        self.uses.items.borrow_mut().extend(came(Came::Asked));
        match came(Came::Asked).as_slice() {
            [] => {}
            [g] if with_members(*g) => return Head::At(At::Type(*g), false),
            _ if !past => return Head::NoMembers("a name that a `use` line brings"),
            _ => {}
        }
        // the prelude
        match came(Came::Unasked).as_slice() {
            [] => {}
            [g] if with_members(*g) => return Head::At(At::Type(*g), false),
            _ if !past => return Head::NoMembers("a name of the prelude's"),
            _ => {}
        }
        if let Some(t) =
            (self.header().qualifiers.get(&Unmarked::of(prim))).filter(|_| first == prim)
        {
            return Head::At(module(t), false);
        }
        // (its line was refused, or waits for its module)
        if self.frames.a_table_has(first) && !past {
            return Head::Nothing;
        }
        // the roots: a library
        match self.at_the_roots(names, by_a_star) {
            Head::Nothing if by_a_star => Head::NoMembers(OPENED),
            head => head,
        }
    }

    /// [`Self::head`], where the first name is a library's or begins the path of a mount.
    fn at_the_roots(&self, names: &[&str], by_a_star: bool) -> Head {
        let before_the_last = names[..names.len() - 1].join(".");
        match self.by_the_mounts(&before_the_last) {
            Some((whole, names)) => Head::Mounted(first_name(&whole).to_string(), names),
            None if self.mounts.hide(names[0]) => Head::Nothing,
            None => match self.module_at(names[0].to_string()) {
                Some(at) => Head::At(at, true),
                None => {
                    let first = Unmarked::of(names[0]);
                    let first = first.characters();
                    // (a library that the text may not name cannot begin a path, at hand or not)
                    let missed = self.not_at_hand.iter().any(|it| it == first)
                        || matches!(self.held(first), Some(Err(why)) if !why.a_file_is_held_to_it());
                    if missed {
                        self.finds_nothing_at(first, first);
                    }
                    let missed = self.finds_no_root(first, by_a_star) || missed;
                    // (nothing was fetched if the reading that finds the paths was cut short)
                    let missed = missed || self.is_a_library(first, by_a_star);
                    // (the field does not stand in for it: the name is refused at its place)
                    if missed && by_a_star && self.mentioned.is_some() && !self.in_a_probe {
                        let (name, table) = (first.to_string(), None);
                        return Head::At(At::Module { name, table }, false);
                    }
                    Head::Nothing
                }
            },
        }
    }

    /// Notes that a path began at `first` with no table, if something is so named: a library that the text may name, whose root cannot be had for any reason, or, where
    /// a `*` brings a field of that name, a plug-in's root or a module whose import would close a cycle. The module is then stopped, unless a declaration was refused. Returns whether it did.
    /// (A library that is not at hand is told by [`Self::finds_nothing_at`].)
    fn finds_no_root(&self, first: &str, by_a_star: bool) -> bool {
        if let (Some(_), false, Some(Err(why))) =
            (&self.mentioned, self.in_a_probe, self.held(first))
            && !self.plugins.lack(first)
            && (by_a_star && matches!(why, WhyNot::Cycle { .. })
                || self.is_a_library(first, by_a_star))
        {
            self.asked.cannot_use(first, why);
            return true;
        }
        false
    }

    /// Whether `first` is a library that the text may name. With no list of them, a plug-in's root counts where a `*` brings a field of that name.
    pub(super) fn is_a_library(&self, first: &str, by_a_star: bool) -> bool {
        match &self.libraries {
            Some(all) => all.iter().any(|it| it == first),
            None => by_a_star && self.plugins.of_root(first).is_some(),
        }
    }

    /// [`Self::head`], with a first name that means both an item and a module settled by the name that follows it. This is the one
    /// place that settles it, for terms, patterns and `unfolding` lines alike. `List.x` is the item's member `x` if the item has one, and else is
    /// looked for in the module. A longer name, `List.Sub.f`, goes to the module: no member has members. It never gives [`Head::Shared`].
    fn head_settled(&self, rooted: bool, names: &[&str], past: bool) -> Head {
        match self.head(rooted, names, past) {
            Head::Shared(item, _) if names.len() == 2 && self.has_member(item, names[1]) => {
                // (The line that brought the item is used: [`Scoper::unused_leaves`]. Not by what only a refusal tells.)
                if !self.asked.is_for_what_only_a_refusal_tells() {
                    self.uses.items.borrow_mut().insert(item);
                }
                Head::At(At::Type(item), false)
            }
            Head::Shared(_, table) => {
                let (name, table) = (table.module.clone(), Some(table));
                Head::At(At::Module { name, table }, false)
            }
            head => head,
        }
    }

    /// If the nearest binding of the dotted `name`'s first name has no members: what that binding is, in words.
    pub(super) fn nearest_has_no_members(&self, name: Dotted<'_>) -> Option<&'static str> {
        let names: Vec<&str> = name.names.split('.').collect();
        match self.head(name.rooted, &names, false) {
            Head::NoMembers(what) => Some(what),
            _ => None,
        }
    }

    /// One step of the walk: from the module `module`, whose table is `table` if that is at hand, by the name `left[0]`, with which the way `route` ends. `left`: the names that are still to be read, two or more. `whole`: the
    /// way began at the roots.
    ///
    /// The tree is asked first. If `module` has a child of that name the step is the child's, and the table is not asked, whatever it has so spelled and whether or not it is at hand. Only if
    /// the tree has none is the table asked, for a row that denotes a module. So a step does not hang on which tables the file's other names have had fetched.
    ///
    /// The table may have an item under the spelling of a module that it brought. The way then stops at the item if the one
    /// name behind it is a member of the item, as [`Self::head_settled`] has it for the file's own header, and else goes on into the module.
    fn module_below(
        &self,
        (module, route): (&str, &str),
        table: Option<&Arc<ModuleExports>>,
        left: &[&str],
        whole: bool,
    ) -> Step {
        let plain = Unmarked::of(left[0]);
        let name = plain.characters();
        let below = format!("{module}.{name}");
        // (A term that a front end hands over has the modules that its lines name, by the paths that they write.)
        if let (None, true, Some(Ok(named))) = (&self.mentioned, whole, self.held(route)) {
            return Step::To(named.module.clone(), Some(Arc::clone(named)));
        }
        if table.is_none_or(|it| it.file == self.file)
            && let Some(it) = self.block_below(module, left)
        {
            return Step::To(it.module.clone(), Some(it));
        }
        let a_block = table.is_some_and(|it| it.block_in > 0);
        match if a_block {
            ByTheTree::NoChild
        } else {
            self.by_the_tree(module, name, whole)
        } {
            ByTheTree::AChild => {
                self.came_by_a_private_row.set(false);
                self.named.came_by_a_row.set(false);
                let (name, mut child) = self.child_at(below, route);
                if let Some(from) = table {
                    child = child.map(|it| self.behind_the_terms_of(from, it));
                }
                return Step::To(name, child);
            }
            // (It is asked for all the same: the loader then has the reason, or reads the lines.)
            ByTheTree::Barred(_) | ByTheTree::NotRead => {
                self.asked.asks_for(&below);
                return Step::Short;
            }
            ByTheTree::NoChild => {}
        }
        // (With no table at hand the walk ends here. The module is the lowest on a path that the walk has asked for, so the loader fetches it for this very name.)
        let Some(t) = table else {
            return Step::NoModule;
        };
        if self.sees_one_of_two(t, left[0]) {
            self.stopped_at_one_of_two.set(true);
            return Step::Short;
        }
        let items = self.asked.named(t, left[0]);
        let an_item = !items.is_empty();
        match self.asked.module_named(t, &plain) {
            Some(row)
                if an_item && self.is_a_member_behind_a_row(t, left[0], &left[1..].join(".")) =>
            {
                // (A file that sees the whole of the row's module may lose a private name of it to the member. So its own view is asked for here too, as where the walk goes on into the
                // module: else whether it is warned would hang on what else it names.)
                if self.sees_the_whole_of(&row.table.module) {
                    self.goes_through_a_row(&row.table.module);
                }
                // (the path and its place are still to be said: [`Self::path_begins_by`], [`Self::what_the_walk_met_covered_stands_at`])
                // (by the module as this walk would go on by it; where that view is not at hand yet, by what the row shows)
                let seen = self.as_seen_behind_a_row(&row.table);
                let seen = seen.as_ref().unwrap_or(&row.table);
                *self.covered_by_the_walk.borrow_mut() = self.covered_behind(
                    (t, row, seen),
                    (left[0], left[1]),
                    (String::new(), false),
                    Span::default(),
                );
                Step::NoModule
            }
            Some(row) => {
                self.goes_through_a_row(&row.table.module);
                self.came_by_a_private_row.set(!row.public);
                self.named.came_by_a_row.set(true);
                let seen = self.as_seen_behind_a_row(&row.table);
                let seen = seen.map(|seen| self.behind_the_row(t, row, seen));
                Step::To(row.table.module.clone(), seen)
            }
            // (The table has nothing so spelled: the name was meant for a module below, and the loader is asked, for its reason. Not in a term that a front end hands over, behind a name
            // that its header brings: no way leads down there. So too if the item has no members: a child may come beside it, and the table stay as it is.)
            None if !items.iter().any(|i| self.asked.is_namespace(t, i))
                && (whole || self.mentioned.is_some())
                && !a_block =>
            {
                self.asked.asks_for(&below);
                Step::NoModule
            }
            None => Step::NoModule,
        }
    }

    /// Whether `table` is that of a named block of this text.
    pub(super) fn holds_the_block(&self, table: &ModuleExports) -> bool {
        table.block_in > 0
            && table.file == self.file
            && self.module_name.as_deref().unwrap_or("_") == table.home()
    }

    /// Whether this text, one for whose paths modules are fetched, is the module `module` or stands below it: it then sees every row of that module's table.
    pub(super) fn sees_the_whole_of(&self, module: &str) -> bool {
        let here = (self.module_name.as_deref()).filter(|_| self.mentioned.is_some());
        here.is_some_and(|here| ModuleExports::seen_whole_from(module, here))
    }

    /// Whether `t` shows a row `name` and leaves out another of that spelling, which this text would see if a line named the module: it stands below the module, and has the view from
    /// outside. That is a host's term behind a row, for which no view is fetched. The row that is left out could take the names behind `name`, or be one more constructor.
    pub(super) fn sees_one_of_two(&self, t: &ModuleExports, name: &str) -> bool {
        let below = |here| ModuleExports::seen_whole_from(&t.module, here);
        !t.whole
            && self.module_name.as_deref().is_some_and(below)
            && self.asked.hides(t, name)
            && (self.asked.has_a_row(t, name)
                || (self.asked.module_named(t, &Unmarked::of(name))).is_some())
    }

    /// The refusal's words: the path `written` meets `name` in the table of `module`.
    #[cold]
    pub(super) fn one_of_two(&self, written: &str, module: &str, name: &str) -> String {
        let module = crate::names::written(&self.mounts.written(module)).into_owned();
        format!(
            "`{written}`: `{module}` has a private `{name}` beside the `pub` one, and antt can't tell by this path which is meant here: add a `use` line that names `{module}` by its own path",
            name = crate::names::shown(&name)
        )
    }

    /// [`Asked::goes_through_a_row`]. A row shows what any module sees of `module`. A file that sees the whole of `module` does so by whatever path it comes there:
    /// so there the walk asks for `module` itself, and the file's own view of it is fetched. (That edge closes no new cycle: the file needs the module that
    /// has the row, which needs `module`.)
    fn goes_through_a_row(&self, module: &str) {
        self.asked.goes_through_a_row();
        if self.sees_the_whole_of(module) {
            self.asked.asks_for(module);
        }
    }

    /// The table by which a walk goes on behind a row that denotes a module and shows `shown` of it: the module's table as this file sees it, by whatever road it came to it.
    /// `None`: the file sees more of the module than the row shows, and its own view is not at hand. The walk then goes on as through a module that a path only passes, with no look
    /// at a table, as it does by the module's own path. So no reading goes by one view of a table and the next by another, and what a text's readings ask for only grows.
    fn as_seen_behind_a_row(&self, shown: &Arc<ModuleExports>) -> Option<Arc<ModuleExports>> {
        match self.held(&shown.module) {
            _ if shown.block_in > 0 => Some(self.as_this_file_sees(shown)),
            Some(Ok(own_view)) => Some(Arc::clone(own_view)),
            _ if self.sees_the_whole_of(&shown.module) => None,
            _ => Some(Arc::clone(shown)),
        }
    }

    /// If `name` is a qualifier of the header whose line, or whose glob, came to its module through a row of another module: the line's path, from a library's name on.
    fn path_of_a_qualifier_through_a_row(&self, name: &str) -> Option<&str> {
        let child = (self.own_child_named(name)).and_then(|child| self.mounted_as(&child));
        if let Some((path, _)) = child {
            return Some(path);
        }
        let (table, name) = (self.frames.qualifier(name)?, Unmarked::of(name));
        let its =
            |it: &&Lines<'_>| (it.qualifiers.get(&name)).is_some_and(|it| Arc::ptr_eq(it, table));
        (self.frames.lines().rfind(its)?.through_rows.iter().rev())
            .find(|(through, _)| *through == name)
            .map(|(_, as_written)| as_written.as_str())
    }

    /// If the first of `names` means a module, the path by which this file reaches it, from a library's name on: the name itself at the roots, and for a qualifier the path that its `use`
    /// line writes. `rooted`, `past`: as for [`Self::head`].
    fn path_of_the_first_name(&self, rooted: bool, names: &[&str], past: bool) -> Option<String> {
        match self.head_settled(rooted, names, past) {
            Head::At(At::Module { .. }, true) | Head::Mounted(..) => Some(names[0].to_string()),
            Head::At(At::Module { name, .. }, false) => Some(
                (self.path_of_a_qualifier_through_a_row(names[0])).map_or(name, str::to_string),
            ),
            _ => None,
        }
    }

    /// For the words of a refusal: the module whose table is `table`, to which the dotted `name` has led with `rest` left ([`Begins::Modules`]), spelled by the path that led there. Behind a
    /// row that denotes a module this is not the module's own path, which the file may be unable to write.
    #[cold]
    #[inline(never)]
    pub(super) fn module_led_to(
        &self,
        table: &ModuleExports,
        name: Dotted<'_>,
        rest: &str,
    ) -> crate::matter::NamedModule {
        let names: Vec<&str> = name.names.split('.').collect();
        let begins = (self.asked).for_what_only_a_refusal_tells(|| {
            self.path_of_the_first_name(name.rooted, &names, false)
        });
        let between = &name.names[names[0].len()..name.names.len() - rest.len() - 1];
        match begins {
            Some(begins) => {
                let path = format!("{begins}{between}");
                self.module_spelled(table, Unmarked::of(&path).characters())
            }
            None => self.module_had(table),
        }
    }

    /// What the dotted name `name` begins with here. The way goes on through modules as long as a name leads to one and another name is left.
    /// It leaves a trail of the modules that it steps into, which a reader of names takes up ([`Asked::was_the_reading_of`]).
    pub(super) fn path_begins<'x>(&self, name: Dotted<'x>) -> Begins<'x> {
        self.path_begins_by(name, false)
    }

    /// For the words of a refusal, behind "what `x` hides": how the item is written that the dotted name `text` would mean if the nearer name that hides its first name
    /// were not there. Behind `package.`, which nothing hides, by a whole path: the first names of `text` where they stand at the roots, and for a qualifier the path that
    /// its `use` line writes; then the names of `text` that follow. Not by the whole name of the module where the way ends: it may go there through a row that denotes a
    /// module, `pub use lib.Hid.K` in `lib.Open`, and to that module itself no path may lead.
    pub(super) fn written_past_what_hides_it(&self, text: &str) -> Option<String> {
        let written = |path: &str| {
            let path = crate::names::written_behind_package(path);
            format!("is written `{path}`")
        };
        match self.path_begins_by(Dotted::plain(text), true) {
            Begins::Modules(table, rest) => {
                let there = rest.split('.').next().unwrap_or(rest);
                if !self.asked.has_a_row(&table, there) {
                    return None;
                }
                let names: Vec<&str> = text.split('.').collect();
                let begins = self.path_of_the_first_name(false, &names, true)?;
                // (a whole path passes nothing: not what this file's line gives, nor a block's parameters)
                let first = self.frames.qualifier(names[0]).unwrap_or(&table);
                let passes = match first.taken_at.is_same() && self.holds_the_block(first) {
                    true => self.shares_parameters_with(&table),
                    false => !first.taken_at.is_empty() && first.module == begins,
                };
                if passes && begins != names[0] {
                    let why = "has arguments here that no path passes: rename one of the two";
                    return Some(why.into());
                }
                let path = format!("{begins}.{}", names[1..].join("."));
                Some(written(&path))
            }
            Begins::Own(rest) => {
                let there = rest.split('.').next().unwrap_or(rest);
                let own = self.module_name.as_deref()?;
                (self.frames.of_the_module(there).is_some())
                    .then(|| written(&format!("{own}.{rest}")))
            }
            _ => None,
        }
    }

    pub(super) fn path_begins_by<'x>(&self, name: Dotted<'x>, past: bool) -> Begins<'x> {
        let (text, name_is_rooted) = (name.names, name.rooted);
        let names: Vec<&str> = text.split('.').collect();
        self.asked.sets_out();
        self.covered_by_the_walk.take();
        self.stopped_at_one_of_two.take();
        self.came_by_a_private_row.take();
        self.named.by_the_own_path.take();
        self.named.came_by_a_row.take();
        // (a name with no dot is no path)
        if names.len() < 2 {
            return Begins::Nothing;
        }
        let from = |taken: usize| names[..taken].iter().map(|n| n.len() + 1).sum::<usize>();
        let (head, first_taken) = match self.head_settled(name.rooted, &names, past) {
            Head::Mounted(library, taken) => {
                let at = self.module_at(library.clone());
                if at.is_none() {
                    self.finds_nothing_at(&library, &library);
                    self.finds_no_root(&library, false);
                }
                (at.map_or(Head::Nothing, |at| Head::At(at, true)), taken)
            }
            head => (head, 1),
        };
        match head {
            Head::NoMembers(_) | Head::Nothing | Head::Shared(..) | Head::Mounted(..) => {
                Begins::Nothing
            }
            Head::At(At::Type(g), _) => Begins::Type(g, names[0], &text[from(1)..]),
            Head::At(
                At::Module {
                    mut name,
                    mut table,
                },
                whole,
            ) => {
                if !whole {
                    let private = self.from_private_rows.contains(&Unmarked::of(names[0]));
                    self.came_by_a_private_row.set(private);
                    self.asked.begins_at(&name);
                }
                // (`Prim`'s table, which every text has, if the way begins there)
                let prim = (table.clone()).filter(|t| t.module == crate::session::PRIM_MODULE_NAME);
                let mut route = name.clone();
                if !whole && let Some(line) = self.path_of_a_qualifier_through_a_row(names[0]) {
                    let way = format!("{line}.{}", &text[from(1)..]);
                    (self.asked).begins_behind_a_row(self.mounts.written(&way).into_owned());
                    route = Unmarked::of(line).to_string();
                    self.goes_through_a_row(&name);
                    // (the qualifier stands for what the row shows)
                    if !matches!(self.held(&route), Some(Ok(_))) {
                        table = table.and_then(|shown| {
                            let seen = self.as_seen_behind_a_row(&shown)?;
                            Some(self.taken_at(seen, shown.taken_at.clone()))
                        });
                    }
                }
                // (a module that the way only passes, with no table at hand, leaves no mark: the name of the next one tells of it)
                if let Some(it) = &table {
                    self.asked.meets(it);
                    self.asked.steps_into(&name);
                }
                let (mut taken, mut short) = (first_taken, false);
                // (a name for a module leads to what is mounted below that module, as its path does)
                if !whole
                    && names.len() > 2
                    && !self.mounts.top.is_empty()
                    && let way = [&[&*route], &names[1..names.len() - 1]].concat().join(".")
                    && let Some((below, more)) = self.below_a_mount(&way)
                    && let Some(more) = more.checked_sub(route.split('.').count())
                {
                    (name, taken) = (first_name(&below).to_string(), 1 + more);
                    self.asked.asks_for(&name);
                    let from = table;
                    table = self.held(&name).and_then(Result::ok).map(Arc::clone);
                    if let Some(from) = &from {
                        table = table.map(|it| self.behind_the_terms_of(from, it));
                    }
                    route = name.clone();
                }
                while taken + 1 < names.len() {
                    let next = format!("{route}.{}", Unmarked::of(names[taken]));
                    let at = (name.as_str(), next.as_str());
                    match self.module_below(at, table.as_ref(), &names[taken..], whole) {
                        Step::To(n, t) => {
                            (name, table, taken, route) = (n, t, taken + 1, next);
                            if table.is_some() {
                                self.asked.steps_into(&name);
                            }
                        }
                        Step::Short => {
                            short = true;
                            break;
                        }
                        Step::NoModule => break,
                    }
                }
                if let Some(covered) = &mut *self.covered_by_the_walk.borrow_mut() {
                    covered.spelling = text[..from(taken + 1) - 1].to_string();
                    covered.rooted = name_is_rooted;
                }
                // (a path below `Prim.Native` that did not reach the extension's module)
                if prim.is_some()
                    && let [_, "Native", extension, _, ..] = names[..]
                    && !name.starts_with(crate::session::NATIVE_MODULE_PREFIX)
                {
                    let module = format!("{}{extension}", crate::session::NATIVE_MODULE_PREFIX);
                    self.finds_nothing_at(&module, &module);
                }
                // (The file's own module has no table yet: what it has declared so far stands in the blocks. So by whatever road the walk came there.)
                let a_file = table.as_ref().is_none_or(|it| it.block_in == 0);
                if a_file && self.is_the_own_module(&name) {
                    return Begins::Own(&text[from(taken)..]);
                }
                // (a host's term may have that table, for the module's syntax, but no path leads there)
                if a_file && table.is_some() && self.module_name.as_deref() == Some(&name) {
                    return Begins::NotHad(name, &text[from(taken)..]);
                }
                // (Behind a row the names as they are written are no module's path, though they began at the roots: a refusal that goes by them would find no reason.)
                let as_written = whole && !self.asked.has_gone_through_a_row();
                // (The refusal of a whole path goes by the names as they are written. Of a built-in module that is not to be had, the refusal behind `Prim` says more: [`Scoper::of_prim`].)
                let not_had = |module: String, taken: usize| match (as_written, &prim) {
                    // (the loader has its reason under the way that led there)
                    (false, None) if matches!(self.held(&route), Some(Err(_))) => {
                        Begins::NotHad(route.clone(), &text[from(taken)..])
                    }
                    (true, _) => Begins::Nothing,
                    (false, Some(prim)) => Begins::Modules(Arc::clone(prim), &text[from(1)..]),
                    (false, None) => Begins::NotHad(module, &text[from(taken)..]),
                };
                // (Where the way stops short, or ends at a module whose table is not at hand, nothing is to be had.)
                let Some(table) = table.filter(|_| !short) else {
                    self.finds_nothing_at(&name, &route);
                    return not_had(name, taken);
                };
                // (For the words of the refusal. Where a whole path goes on by two names or more and the module has nothing under the first of
                // them, not even something hidden from this file, that name was meant for a module below it, which is not to be had.)
                let has = |next: &str| {
                    self.asked.has_a_row(&table, next)
                        || self
                            .asked
                            .module_named(&table, &Unmarked::of(next))
                            .is_some()
                        || !self.asked.if_hidden(&table, next).is_empty()
                };
                if as_written && taken + 1 < names.len() && !has(names[taken]) {
                    return Begins::Nothing;
                }
                // (The last name is no step: it is read in this table, whatever the tree has so spelled, since a module cannot stand where an item is wanted. For the words alone: where
                // the table has nothing under it, the tree is asked whether it is the name of a module below. Nothing is fetched for that.)
                if taken + 1 == names.len()
                    && !has(names[taken])
                    && prim.is_none()
                    && table.block_in == 0
                {
                    let last = Unmarked::of(names[taken]);
                    let says = self.by_the_tree(&name, last.characters(), whole);
                    if matches!(says, ByTheTree::AChild | ByTheTree::Barred(_)) {
                        return Begins::NotHad(name, &text[from(taken)..]);
                    }
                }
                Begins::Modules(table, &text[from(taken)..])
            }
        }
    }

    /// `Q.rest`, where the dotted `name` begins with modules ([`Self::path_begins`]): the table of the last of them, as this file sees it, and what
    /// is left of the name (`f`, or `R.f` for a member of a record or a data type of that table).
    pub(super) fn module_path<'x>(
        &self,
        name: Dotted<'x>,
    ) -> Option<(Arc<ModuleExports>, &'x str)> {
        match self.path_begins(name) {
            Begins::Modules(table, rest) => Some((table, rest)),
            _ => None,
        }
    }

    /// [`Self::module_path`] for a reader of names: `name` stands at `at`, and what the walk stepped into is noted ([`Walked`]).
    pub(super) fn module_path_read<'x>(
        &self,
        name: Dotted<'x>,
        at: Span,
    ) -> Option<(Arc<ModuleExports>, &'x str)> {
        let begins = self.module_path(name);
        self.asked.was_the_reading_of(name, at);
        self.what_the_walk_met_covered_stands_at(at);
        begins
    }
}
