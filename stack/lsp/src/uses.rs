// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Every place that means the same thing as one name, and renaming it there.
//!
//! References may show a place too many, as `lookup` goes by names. A rename
//! must not, so it is refused as soon as one place is unsure, and says which.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::lexer::{is_word, Kind};
use crate::lookup::{choose, declared, definitions, first_of_path, named, own_name, shown, token_at, Declared, Found, Key, Named, Reach};
use crate::source::{Decl, Source, What, KEYWORDS};
use crate::workspace::{is_source, Missed, Workspace};

/// One place where a name is written.
#[derive(Clone, Debug, PartialEq)]
pub struct Use {
    pub path: PathBuf,
    pub at: Range<usize>,
    pub is_declaration: bool,
}

/// The new text goes at each of these places, by file.
pub type Edits = Vec<(PathBuf, Vec<Range<usize>>)>;

/// What a name of some file means, with what was read once for all of them.
struct Finder<'a> {
    workspace: &'a mut Workspace,
    name: String,
    /// The declarations of the name in each crate, by its folder.
    near: HashMap<PathBuf, Rc<Vec<Declared>>>,
    far: Option<Rc<Vec<Declared>>>,
}

impl Finder<'_> {
    fn definitions(&mut self, path: &Path, key: &Key) -> Vec<Found> {
        let folder = self.workspace.crate_folder(path);
        let near = match self.near.get(&folder) {
            Some(near) => Rc::clone(near),
            None => {
                let files = self.workspace.crate_of(path);
                let near = Rc::new(declared(self.workspace, files, &self.name));
                self.near.insert(folder, Rc::clone(&near));
                near
            }
        };
        let found = choose(&near, path, key);
        if !found.is_empty() {
            return found;
        }
        let far = match &self.far {
            Some(far) => Rc::clone(far),
            None => {
                let files = self.workspace.files();
                let far = Rc::new(declared(self.workspace, files, &self.name));
                self.far = Some(Rc::clone(&far));
                far
            }
        };
        choose(&far, path, key)
    }
}

/// The places of the name at a place, in the order of the files.
pub fn references(workspace: &mut Workspace, path: &Path, offset: usize) -> Vec<Use> {
    let Some(source) = workspace.source(path) else {
        return Vec::new();
    };
    let Some((token, name)) = token_at(&source, offset) else {
        return Vec::new();
    };
    if let Some(Named::Variable(bind)) = named(&source, token) {
        let same = tokens(&source, name).filter(|&t| matches!(named(&source, t), Some(Named::Variable(b)) if b == bind));
        let start = source.binds[bind].at.start;
        return same.map(|t| place(path, &source, t, source.tokens[t].start == start)).collect();
    }
    let targets = definitions(workspace, path, offset);
    let name = own_name(&source, token, name).to_owned();
    let files = scope(workspace, &targets, &name);
    let mut finder = Finder { workspace, name: name.clone(), near: HashMap::new(), far: None };
    let mut uses = Vec::new();
    for file in files {
        let Some(source) = finder.workspace.source(&file) else {
            continue;
        };
        for token in tokens(&source, &name) {
            let (found, is_declaration) = match named(&source, token) {
                Some(Named::Declared(decl)) => (vec![shown(finder.workspace, &file, &source, &source.decls[decl])], true),
                Some(Named::Other(key)) => (finder.definitions(&file, &key), false),
                Some(Named::Variable(_)) | None => continue,
            };
            if found.iter().any(|f| targets.iter().any(|t| (&t.path, &t.at) == (&f.path, &f.at))) {
                uses.push(place(&file, &source, token, is_declaration));
            }
        }
    }
    uses
}

fn is_public(t: &Found) -> bool {
    t.at.is_empty() || (t.code.starts_with("pub") && !t.code.starts_with("pub("))
}

/// The files that can name one of these: their crates, or all if one is public.
fn scope(workspace: &mut Workspace, targets: &[Found], name: &str) -> Vec<PathBuf> {
    let mut files = if targets.iter().any(is_public) {
        workspace.files()
    } else {
        targets.iter().flat_map(|t| workspace.crate_of(&t.path)).collect()
    };
    files.sort();
    files.dedup();
    files.retain(|file| workspace.has_text(file, name));
    files
}

fn tokens<'a>(source: &'a Source, name: &'a str) -> impl Iterator<Item = usize> + 'a {
    (0..source.tokens.len()).filter(move |&t| source.word(t) == Some(name))
}

fn place(path: &Path, source: &Source, token: usize, is_declaration: bool) -> Use {
    Use { path: path.to_owned(), at: source.tokens[token].start..source.tokens[token].end, is_declaration }
}

/// Where the name at a place would be changed, or why it is not.
pub fn rename(workspace: &mut Workspace, path: &Path, offset: usize, new: Option<&str>) -> Result<Edits, String> {
    if let Some(new) = new {
        let is_name = new.chars().all(is_word) && !new.starts_with(|c: char| c.is_numeric()) && !new.is_empty() && new != "_";
        if !is_name || KEYWORDS.contains(&new) {
            return Err(format!("`{new}` can't be a name"));
        }
    }
    let source = workspace.source(path).ok_or("the file can't be read")?;
    let (token, name) = token_at(&source, offset).ok_or("there is no name here")?;
    if KEYWORDS.contains(&name) {
        return Err(format!("`{name}` is a word of the language"));
    }
    let name = name.to_owned();
    let edits = match named(&source, token) {
        None => return Err(format!("`{name}` is not a name of the program here")),
        Some(Named::Variable(bind)) => variable(workspace, path, &source, bind, new)?,
        Some(_) => item(workspace, path, offset, &name, new)?,
    };
    match workspace.stray(edits.iter().map(|(path, _)| path.as_path()), &name) {
        Some(stray) => Err(format!("`{name}` is not renamed: {} {STRAY}", inside(workspace, &stray).display())),
        None => Ok(edits),
    }
}

const STRAY: &str = "is not a file of the workspace: it is outside, or was reached by a link or by a name in other letters";

/// A file's path from the workspace's folder, to show it.
fn inside<'a>(workspace: &Workspace, path: &'a Path) -> &'a Path {
    path.strip_prefix(&workspace.root).unwrap_or(path)
}

/// "`x` is at src/lib.rt:3, REASON".
fn unsure(workspace: &Workspace, path: &Path, source: &Source, at: usize, name: &str, why: &str) -> String {
    let line = source.lines.place(&source.text, at).0 + 1;
    format!("`{name}` is not renamed: at {}:{line} {why}", inside(workspace, path).display())
}

/// The same for a file that could not be looked at, so that it may have the name.
fn missed(workspace: &Workspace, name: &str, (path, why): &Missed) -> String {
    format!("`{name}` is not renamed: {} may have it, and can't be looked at: {why}", inside(workspace, path).display())
}

const FIELD_TOO: &str = "it is a field's name and a variable's at once; write `field: variable` there first";
const TAKEN: &str = "the new name is already used";
const TYPE_PARAMETER: &str = "a type parameter has this name";
const OTHER_NAME: &str = "a contract, a macro or an `as` has a name like it";
const IN_TEXT: &str = "a string has it in braces, which may print it";

fn variable(workspace: &mut Workspace, path: &Path, source: &Source, bind: usize, new: Option<&str>) -> Result<Edits, String> {
    let own = &source.binds[bind];
    let name = own.name.as_str();
    let refuse = |workspace: &Workspace, at: usize, why: &str| Err(unsure(workspace, path, source, at, name, why));
    if let Some(param) = source.binds.iter().find(|b| b.is_type && b.name == name && b.live.contains(&own.at.start)) {
        return refuse(workspace, param.at.start, TYPE_PARAMETER);
    }
    // The outermost function around it: nothing outside can name it.
    let around = source.decls.iter().filter(|d| d.what == What::Fn && d.whole.contains(&own.at.start));
    let around = around.map(|d| d.whole.clone()).max_by_key(|r| r.len()).unwrap_or(0..source.text.len());
    if let Some(twin) = source.binds.iter().find(|b| b.name == name && b.at != own.at && b.live == own.live) {
        return refuse(workspace, twin.at.start, "a second pattern has it for the same code");
    }
    let mut edits = Vec::new();
    for token in (0..source.tokens.len()).filter(|&t| around.contains(&source.tokens[t].start)) {
        let at = source.tokens[token].start;
        if source.tokens[token].kind == Kind::Literal && prints(&source.text[at..source.tokens[token].end], name) {
            return refuse(workspace, at, IN_TEXT);
        }
        if new.is_some() && source.word(token) == new {
            return refuse(workspace, at, TAKEN);
        }
        if source.word(token) != Some(name) {
            continue;
        }
        match named(source, token) {
            Some(Named::Variable(of)) if of == bind => {
                if is_shorthand(source, token) {
                    return refuse(workspace, at, FIELD_TOO);
                }
                if source.in_clause(at) && is_bound_by_antt(source, token) {
                    return refuse(workspace, at, "a contract has a variable of its own with this name");
                }
                edits.push(at..source.tokens[token].end);
            }
            None => return refuse(workspace, at, OTHER_NAME),
            Some(Named::Other(key)) if key.reach == Reach::Plain && !key.is_macro && !source.is(token + 1, "::") && !source.in_attribute(at) => {
                if definitions(workspace, path, at).is_empty() {
                    return refuse(workspace, at, "it is not clear what it means");
                }
            }
            _ => {}
        }
    }
    no_proof_has(workspace, path, name, true)?;
    Ok(vec![(path.to_owned(), edits)])
}

const IN_PROOF: &str = "a proof or spec has it, and those are not renamed";

fn item(workspace: &mut Workspace, path: &Path, offset: usize, name: &str, new: Option<&str>) -> Result<Edits, String> {
    let targets = definitions(workspace, path, offset);
    let target = match targets.as_slice() {
        [one] => one.clone(),
        [] => return Err(format!("`{name}` is not declared in this workspace, or not in a way that can be read")),
        more => return Err(format!("`{name}` is declared in {} places, and it is not clear which one is meant", more.len())),
    };
    let home = workspace.source(&target.path).ok_or("the file can't be read")?;
    let Some(decl) = home.decls.iter().find(|d| d.at == target.at) else {
        return Err(format!("`{name}` is a module with a file of its own, which would need a new name too"));
    };
    let refuse = |workspace: &Workspace, path: &Path, source: &Source, at: usize, why: &str| {
        Err(unsure(workspace, path, source, at, name, why))
    };
    if home.is_of_trait(decl) {
        return refuse(workspace, &target.path, &home, decl.at.start, "it belongs to a trait, whose other places are not known here");
    }
    let near = workspace.crate_of(&target.path);
    let folder = if is_public(&target) { workspace.root.clone() } else { workspace.crate_folder(&target.path) };
    let files = workspace.all_with(&folder, is_source, &|text| text.contains(name)).map_err(|e| missed(workspace, name, &e))?;
    let mut finder = Finder { workspace, name: name.to_owned(), near: HashMap::new(), far: None };
    let mut edits: Edits = Vec::new();
    for file in files {
        let source = finder.workspace.source(&file).ok_or("a file can't be read")?;
        let imports = |finder: &mut Finder| {
            tokens(&source, name).any(|t| match named(&source, t) {
                Some(Named::Other(key)) if source.in_import(source.tokens[t].start) => finder.definitions(&file, &key).contains(&target),
                _ => false,
            })
        };
        let mut places = Vec::new();
        for token in tokens(&source, name) {
            let at = source.tokens[token].start;
            if decl.what == What::Field && is_shorthand(&source, token) {
                return refuse(finder.workspace, &file, &source, at, FIELD_TOO);
            }
            let key = match named(&source, token) {
                Some(Named::Declared(_)) if file == target.path && at == decl.at.start => {
                    places.push(at..source.tokens[token].end);
                    continue;
                }
                // In fn make<T>() -> crate::T { T }, the last T can be a constructor.
                Some(Named::Variable(b)) if source.binds[b].is_type && source.binds[b].at.start != at => {
                    return refuse(finder.workspace, &file, &source, at, TYPE_PARAMETER);
                }
                Some(Named::Variable(_) | Named::Declared(_)) => continue,
                None => return refuse(finder.workspace, &file, &source, at, OTHER_NAME),
                Some(Named::Other(key)) => key,
            };
            if source.in_attribute(at) {
                return refuse(finder.workspace, &file, &source, at, "an attribute has it");
            }
            let found = finder.definitions(&file, &key);
            if !found.contains(&target) {
                if found.is_empty() && !is_elsewhere(&source, token, &key, decl) {
                    return refuse(finder.workspace, &file, &source, at, "it is not clear what it means");
                }
                continue;
            }
            if found.len() > 1 {
                return refuse(finder.workspace, &file, &source, at, "it may mean something else with this name");
            }
            if !near.contains(&file) {
                return refuse(finder.workspace, &file, &source, at, "another crate has it");
            }
            let is_sure = match &key.reach {
                Reach::Dot(Some(_)) | Reach::Path(_) | Reach::Item => true,
                // `Point { x: 1 }` says the type, and `p.x` does not.
                Reach::Dot(None) => match label_owner(&source, token) {
                    Some(owner) if Some(owner) == decl.owner.as_deref() => true,
                    Some(owner) if declares(finder.workspace, &near, owner) => continue,
                    _ => false,
                },
                Reach::Plain => file == target.path || imports(&mut finder),
            };
            if !is_sure {
                return refuse(finder.workspace, &file, &source, at, "it may mean something else, which only the types can tell");
            }
            places.push(at..source.tokens[token].end);
        }
        if places.is_empty() {
            continue;
        }
        for (token, about) in source.tokens.iter().enumerate() {
            if new.is_some() && source.word(token) == new {
                return refuse(finder.workspace, &file, &source, about.start, TAKEN);
            }
            let is_value = matches!(decl.what, What::Const | What::Static);
            if is_value && about.kind == Kind::Literal && prints(&source.text[about.start..about.end], name) {
                return refuse(finder.workspace, &file, &source, about.start, IN_TEXT);
            }
        }
        edits.push((file, places));
    }
    no_proof_has(workspace, &target.path, name, false)?;
    Ok(edits)
}

/// Whether one of these files declares a type of this name.
fn declares(workspace: &mut Workspace, files: &[PathBuf], name: &str) -> bool {
    let is_it = |d: &Decl| d.name == name && matches!(d.what, What::Struct | What::Union | What::Variant);
    files.iter().any(|file| workspace.source(file).is_some_and(|s| s.decls.iter().any(is_it)))
}

/// Fails if a proof or spec of the crate has a name that comes from this one.
fn no_proof_has(workspace: &mut Workspace, path: &Path, name: &str, is_variable: bool) -> Result<(), String> {
    let has = |text: &str| in_proof(text, name, is_variable);
    let is_proof = |path: &Path| path.extension().is_some_and(|e| e == "antt");
    let files = workspace.all_with(&workspace.proof_folder(path), is_proof, &|text| has(text).is_some());
    for file in files.map_err(|e| missed(workspace, name, &e))? {
        let source = workspace.source(&file).ok_or("a proof can't be read")?;
        if let Some(at) = has(&source.text) {
            return Err(unsure(workspace, &file, &source, at, name, IN_PROOF));
        }
    }
    Ok(())
}

/// Where a proof has a name that comes from this one. Proofs write `-` for `_`
/// and start some names with a capital, as in `File-ghosts`. A variable is only
/// ever a part of a longer name there.
fn in_proof(text: &str, name: &str, is_variable: bool) -> Option<usize> {
    let plain = |text: &str| text.to_ascii_lowercase().replace('_', "-");
    let name = plain(name);
    let same = plain(text);
    let mut places = same.match_indices(&name).map(|(at, _)| at);
    places.find(|&at| {
        let (before, after) = (text[..at].chars().next_back(), text[at + name.len()..].chars().next());
        let is_whole = !before.is_some_and(is_word) && !after.is_some_and(is_word);
        is_whole && (!is_variable || matches!(before, Some('.' | '-')) || after == Some('-'))
    })
}

/// Whether a name that nothing here declares can't be another way to say `decl`.
fn is_elsewhere(source: &Source, token: usize, key: &Key, decl: &Decl) -> bool {
    let of_std = matches!(first_of_path(source, token), Some("std" | "core" | "alloc"));
    match &key.reach {
        Reach::Path(_) if of_std => true,
        // Of a value whose type is another one, or `of::name` where `of` is one.
        Reach::Dot(_) => true,
        Reach::Path(of) if decl.member => {
            let is_alias = source.decls.iter().any(|d| d.what == What::Type && d.name == *of);
            let is_import = (1..source.tokens.len()).any(|t| source.word(t) == Some(of) && source.in_import(source.tokens[t].start));
            !of.is_empty() && !is_alias && !is_import
        }
        Reach::Path(_) => false,
        Reach::Item => false,
        Reach::Plain => decl.member && decl.what != What::Variant && !in_macro(source, token),
    }
}

/// Whether a macro gets the word, which can make any name of it.
fn in_macro(source: &Source, token: usize) -> bool {
    let mut at = token;
    while let Some(open) = source.opening(at) {
        if open > 0 && source.is(open - 1, "!") {
            return true;
        }
        at = open;
    }
    false
}

/// `Point` of `Point { name: 1 }`, or `None` if this is no label.
fn label_owner(source: &Source, token: usize) -> Option<&str> {
    if !source.is(token + 1, ":") || (token > 0 && source.is(token - 1, ".")) {
        return None;
    }
    let owner = source.word(source.opening(token)?.checked_sub(1)?)?;
    if owner == "Self" { source.owner_at(source.tokens[token].start) } else { Some(owner) }
}

/// Whether it is the `x` of `Point { x, y }`.
fn is_shorthand(source: &Source, token: usize) -> bool {
    let starts = token > 0 && (source.is(token - 1, "{") || source.is(token - 1, ",") || matches!(source.word(token - 1), Some("ref" | "mut")));
    if !starts || !(source.is(token + 1, ",") || source.is(token + 1, "}")) {
        return false;
    }
    let Some(open) = source.opening(token).filter(|&open| source.is(open, "{")) else {
        return false;
    };
    // Not the braces of a block, as in `if a { x }`.
    let of = open.checked_sub(1).and_then(|before| source.word(before));
    of.is_some_and(|of| of.starts_with(char::is_uppercase)) || (open > 0 && source.is(open - 1, ">"))
}

/// Whether a contract declares it there: `(x : T) → ..` or `λ x. ..`.
fn is_bound_by_antt(source: &Source, token: usize) -> bool {
    let before = token.checked_sub(1).map_or(0, |t| source.tokens[t].end);
    source.is(token + 1, ":") || source.text[before..source.tokens[token].start].contains('λ')
}

/// Whether a string's text has `{name}` or `{name:..}`.
fn prints(text: &str, name: &str) -> bool {
    text.split('{').skip(1).any(|part| part.strip_prefix(name).is_some_and(|rest| rest.starts_with(['}', ':', '.'])))
}
