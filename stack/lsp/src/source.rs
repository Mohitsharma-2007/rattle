// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! What one file declares, read from its text alone: items, fields, variants
//! and variables, each with where it can be named. Nothing here knows types,
//! and a file that does not parse still gives what can be read.

use std::ops::Range;

use crate::lexer::{lex, Kind, Lexed, Token};
use crate::place::Lines;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Fn,
    Struct,
    Enum,
    Union,
    Trait,
    Type,
    Const,
    Static,
    Mod,
    Macro,
    Field,
    Variant,
}

#[derive(Debug)]
pub struct Decl {
    pub name: String,
    pub what: What,
    /// The name's place.
    pub at: Range<usize>,
    /// The part that hover shows.
    pub shown: Range<usize>,
    /// All of it, from its attributes to its last brace.
    pub whole: Range<usize>,
    pub docs: String,
    /// The type, trait or module whose braces it is in.
    pub owner: Option<String>,
    /// Whether that owner is a type or trait, so that it is named through one.
    pub member: bool,
    /// Whether it is a `mod NAME;`, whose items are in another file.
    pub elsewhere: bool,
}

/// A variable or type parameter, and where its name means it.
#[derive(Debug)]
pub struct Bind {
    pub name: String,
    pub at: Range<usize>,
    pub live: Range<usize>,
    pub is_type: bool,
}

/// An `impl` with braces.
#[derive(Debug)]
pub struct Impl {
    /// Its text before the braces.
    pub head: Range<usize>,
    pub whole: Range<usize>,
    pub is_of_trait: bool,
}

#[derive(Debug)]
pub struct Source {
    pub text: String,
    pub lines: Lines,
    pub tokens: Vec<Token>,
    pub comments: Vec<Range<usize>>,
    pub decls: Vec<Decl>,
    pub binds: Vec<Bind>,
    /// The braces of each impl, trait and module, with its name.
    pub owners: Vec<(String, Range<usize>)>,
    pub impls: Vec<Impl>,
    imports: Vec<Range<usize>>,
    attributes: Vec<Range<usize>>,
    clauses: Vec<Range<usize>>,
    pairs: Vec<usize>,
}

/// How deeply modules and impls are read inside one another.
const MAX_DEPTH: usize = 32;

/// The most lines of a declaration that hover shows whole.
const MAX_SHOWN: usize = 40;

pub const KEYWORDS: [&str; 38] = [
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn",
    "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self",
    "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while",
];

impl Source {
    pub fn new(text: String) -> Source {
        let lexed = lex(&text);
        let pairs = pairs(&lexed.tokens);
        let clauses = clauses(&text, &lexed.tokens, &pairs);
        let mut reader = Reader {
            text: &text,
            tokens: &lexed.tokens,
            pairs: &pairs,
            clauses: &clauses,
            docs: &lexed.docs,
            decls: Vec::new(),
            owners: Vec::new(),
            binds: Vec::new(),
            impls: Vec::new(),
            imports: Vec::new(),
            attributes: Vec::new(),
        };
        reader.items(0, lexed.tokens.len(), None, 0);
        reader.variables();
        let Reader { decls, owners, binds, impls, imports, attributes, .. } = reader;
        let places = |tokens: (usize, &usize)| lexed.tokens[tokens.0].start..lexed.tokens[*tokens.1].end;
        let clauses = clauses.iter().enumerate().filter(|(from, to)| from < to).map(places).collect();
        let lines = Lines::new(&text);
        let Lexed { tokens, comments, .. } = lexed;
        Source { text, lines, tokens, comments, decls, binds, owners, impls, imports, attributes, clauses, pairs }
    }

    /// Whether a place is in a contract, a ghost or a `prove!`, which hold AnTT.
    pub fn in_clause(&self, offset: usize) -> bool {
        self.clauses.iter().any(|r| r.contains(&offset))
    }

    pub fn in_import(&self, offset: usize) -> bool {
        self.imports.iter().any(|r| r.contains(&offset))
    }

    pub fn in_attribute(&self, offset: usize) -> bool {
        self.attributes.iter().any(|r| r.contains(&offset))
    }

    /// Whether a trait has it, or an `impl` of one.
    pub fn is_of_trait(&self, decl: &Decl) -> bool {
        let at = decl.at.start;
        let is_member = decl.member && matches!(decl.what, What::Fn | What::Const | What::Type);
        let in_trait = self.decls.iter().any(|d| d.what == What::Trait && d.at != decl.at && d.whole.contains(&at));
        is_member && (in_trait || self.impls.iter().any(|i| i.is_of_trait && i.whole.contains(&at)))
    }

    /// The closest bracket that is open where a token starts.
    pub fn opening(&self, token: usize) -> Option<usize> {
        let mut at = token;
        while let Some(before) = at.checked_sub(1) {
            if self.pairs[before] > before {
                return Some(before);
            }
            at = self.pairs[before];
        }
        None
    }

    pub fn word(&self, token: usize) -> Option<&str> {
        word(&self.text, &self.tokens, token)
    }

    pub fn is(&self, token: usize, marks: &str) -> bool {
        is(&self.tokens, token, marks)
    }

    /// The type, trait or module whose braces are the closest around a place.
    pub fn owner_at(&self, offset: usize) -> Option<&str> {
        let around = self.owners.iter().filter(|(_, r)| r.contains(&offset));
        around.min_by_key(|(_, r)| r.len()).map(|(name, _)| name.as_str())
    }
}

fn word<'a>(text: &'a str, tokens: &[Token], at: usize) -> Option<&'a str> {
    let token = tokens.get(at)?;
    (token.kind == Kind::Word).then(|| &text[token.start..token.end])
}

/// Whether these marks are here, with nothing between them.
fn is(tokens: &[Token], at: usize, marks: &str) -> bool {
    marks.bytes().enumerate().all(|(i, mark)| match tokens.get(at + i) {
        Some(token) => token.kind == Kind::Mark(mark) && (i == 0 || tokens[at + i - 1].end == token.start),
        None => false,
    })
}

/// For each bracket, the other one of its pair. An opening bracket without one
/// reaches the end of the file, and any other token is its own.
fn pairs(tokens: &[Token]) -> Vec<usize> {
    let mut pairs: Vec<usize> = (0..tokens.len()).collect();
    let mut open: Vec<(usize, u8)> = Vec::new();
    // How many of each kind are open, so that a stray one costs no search.
    let mut count = [0usize; 256];
    for (at, token) in tokens.iter().enumerate() {
        let Kind::Mark(mark) = token.kind else {
            continue;
        };
        match mark {
            b'(' => open.push((at, b')')),
            b'[' => open.push((at, b']')),
            b'{' => open.push((at, b'}')),
            b')' | b']' | b'}' if count[usize::from(mark)] > 0 => {
                while let Some((start, close)) = open.pop() {
                    count[usize::from(close)] -= 1;
                    pairs[start] = at;
                    if close == mark {
                        pairs[at] = start;
                        break;
                    }
                }
                continue;
            }
            _ => continue,
        }
        if let Some(&(_, close)) = open.last() {
            count[usize::from(close)] += 1;
        }
    }
    for (start, _) in open {
        pairs[start] = tokens.len();
    }
    pairs
}

/// For each token that starts a clause, such as `ensures same { .. }`, its last
/// one, and for any other the token itself. As the compiler's own search
/// (compiler/syntax/expand/src/antt_text.rt), it goes by the tokens alone.
fn clauses(text: &str, tokens: &[Token], pairs: &[usize]) -> Vec<usize> {
    let mut ends: Vec<usize> = (0..tokens.len()).collect();
    let word = |at| word(text, tokens, at);
    let is = |at, marks: &str| is(tokens, at, marks);
    let clause = |at: usize, in_header: bool| {
        let mut open = at + 1;
        match word(at)? {
            "ensures" | "requires" => {}
            "always" | "canceled" | "panics_only_if" | "spec" | "total_if" if in_header => {}
            "for" if in_header && tokens.get(open).is_some_and(|t| t.kind == Kind::Literal) => open += 1,
            "logic" if in_header && word(open).is_some() => return Some(open),
            "prove" if is(open, "!") => open += 1,
            "ghost" if word(open).is_some() && (is(open + 1, ":") || is(open + 1, "=")) => open += 2,
            "ghost" => {}
            _ => return None,
        }
        if is(open, "*") {
            open += 1;
        }
        if word(open).is_some() {
            open += 1;
        }
        if !is(open, "{") {
            return None;
        }
        // `ghost x: { TYPE } = { VALUE }`.
        while is(pairs[open] + 1, "=") && is(pairs[open] + 2, "{") {
            open = pairs[open] + 2;
        }
        Some(pairs[open].min(tokens.len() - 1))
    };
    let mut at = 0;
    while at < tokens.len() {
        if let Some(end) = clause(at, false) {
            ends[at] = end;
            at = end;
        } else if word(at) == Some("fn") && word(at + 1).is_some() {
            // Its header, up to its body.
            let mut next = at + 2;
            while next < tokens.len() && !["{", ";", "}", ")", "]"].iter().any(|m| is(next, m)) {
                if let Some(end) = clause(next, true) {
                    ends[next] = end;
                    next = end;
                } else {
                    next = pairs[next].max(next);
                }
                next += 1;
            }
        }
        // A clause of the header is known by now.
        at = ends[at].max(at) + 1;
        while at < tokens.len() && ends[at] > at {
            at = ends[at] + 1;
        }
    }
    ends
}

struct Reader<'a> {
    text: &'a str,
    tokens: &'a [Token],
    pairs: &'a [usize],
    clauses: &'a [usize],
    docs: &'a [(usize, String)],
    decls: Vec<Decl>,
    owners: Vec<(String, Range<usize>)>,
    binds: Vec<Bind>,
    impls: Vec<Impl>,
    imports: Vec<Range<usize>>,
    attributes: Vec<Range<usize>>,
}

/// The owner of the items that are being read, and whether it is a type or trait.
type Owner<'a> = Option<(&'a str, bool)>;

impl<'a> Reader<'a> {
    fn word(&self, at: usize) -> Option<&'a str> {
        word(self.text, self.tokens, at)
    }

    fn is(&self, at: usize, marks: &str) -> bool {
        is(self.tokens, at, marks)
    }

    /// The token after this one, or after its group or clause if it starts one.
    fn after(&self, at: usize) -> usize {
        if let Some(&end) = self.clauses.get(at).filter(|&&end| end > at) {
            return end + 1;
        }
        if self.is(at, "(") || self.is(at, "[") || self.is(at, "{") { self.pairs[at].max(at) + 1 } else { at + 1 }
    }

    /// The first token of `at..end`, outside groups, that starts one of these.
    fn find(&self, mut at: usize, end: usize, marks: &[&str]) -> usize {
        while at < end && !marks.iter().any(|m| self.is(at, m)) {
            at = self.after(at);
        }
        at.min(end)
    }

    /// Where a token starts, or the end of the file.
    fn start(&self, at: usize) -> usize {
        self.tokens.get(at).map_or(self.text.len(), |t| t.start)
    }

    fn end(&self, at: usize) -> usize {
        self.tokens.get(at).map_or(self.text.len(), |t| t.end)
    }

    /// The declaration whose attributes start at `first`, whose own text starts
    /// at `start` and ends before the token `end`, and whose name is at `name`.
    /// Its last brace, if it has more than that, is before `all`.
    fn declare(&mut self, what: What, [first, start, name, end, all]: [usize; 5], owner: Owner) {
        let Some(token) = self.tokens.get(name).filter(|t| t.kind == Kind::Word) else {
            return;
        };
        if matches!(what, What::Fn | What::Struct | What::Union | What::Enum | What::Trait | What::Type) {
            self.type_parameters(name + 1, all - 1);
        }
        let above = if first == 0 { 0 } else { self.end(first - 1) };
        let from = self.docs.partition_point(|(at, _)| *at < above);
        let to = self.docs.partition_point(|(at, _)| *at < token.start);
        let docs: Vec<&str> = self.docs[from..to].iter().map(|(_, line)| line.as_str()).collect();
        let last = self.end(end.saturating_sub(1).max(name));
        self.decls.push(Decl {
            name: self.text[token.start..token.end].to_owned(),
            what,
            at: token.start..token.end,
            shown: self.start(start)..last,
            whole: self.start(first)..self.end(all.saturating_sub(1).max(name)).max(last),
            docs: docs.join("\n"),
            owner: owner.map(|(name, _)| name.to_owned()),
            member: owner.is_some_and(|(_, member)| member),
            elsewhere: what == What::Mod && self.is(end, ";"),
        });
    }

    /// Only the first word of each parameter can declare a type. Commas in
    /// bounds and defaults belong to the nested list, and -> closes no list.
    fn type_parameters(&mut self, open: usize, end: usize) {
        if !self.is(open, "<") {
            return;
        }
        let mut at = open;
        let mut depth = 0;
        while at < end {
            if at == open || (depth == 0 && self.is(at, ",")) {
                let param = self.after_attributes(at + 1, end);
                let next = param + 1;
                if param < end && let Some(name) = self.word(param)
                    && (self.is(next, ",") || self.is(next, ">") || self.is(next, "=")
                        || (self.is(next, ":") && !self.is(next, "::")))
                {
                    self.binds.push(Bind {
                        name: name.to_owned(),
                        at: self.start(param)..self.end(param),
                        live: self.start(open)..self.start(end),
                        is_type: true,
                    });
                }
            } else if self.is(at, "<") {
                depth += 1;
            } else if self.is(at, ">") && !self.is(at - 1, "->") {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
            at = self.after(at);
        }
    }

    /// Reads the items of `at..end`, which can also be statements.
    fn items(&mut self, mut at: usize, end: usize, owner: Owner, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        while at < end {
            at = self.item(at, end, owner, depth).max(at + 1);
        }
    }

    /// Reads one item, and gives the token after it.
    fn item(&mut self, first: usize, end: usize, owner: Owner, depth: usize) -> usize {
        let start = self.attributes(first, end);
        let mut at = start;
        if self.word(at) == Some("pub") {
            at += 1;
            if self.is(at, "(") {
                at = self.after(at);
            }
        }
        loop {
            at = match self.word(at) {
                Some("async" | "unsafe" | "default" | "safe") => at + 1,
                Some("const") if matches!(self.word(at + 1), Some("fn" | "unsafe" | "async" | "extern")) => at + 1,
                Some("extern") if self.tokens.get(at + 1).is_some_and(|t| t.kind == Kind::Literal) => at + 2,
                Some("extern") => at + 1,
                _ => break,
            };
        }
        let name = at + 1;
        let what = match self.word(at) {
            Some("fn") => What::Fn,
            Some("struct") => What::Struct,
            Some("enum") => What::Enum,
            Some("union") if self.word(name).is_some() => What::Union,
            Some("trait") => What::Trait,
            Some("type") => What::Type,
            Some("const") => What::Const,
            Some("static") => {
                let name = if self.word(name) == Some("mut") { name + 1 } else { name };
                let stop = self.find(name, end, &[";"]);
                self.declare(What::Static, [first, start, name, stop, stop + 1], owner);
                return stop + 1;
            }
            Some("mod") => What::Mod,
            Some("macro_rules") if self.is(name, "!") => {
                let end = self.after(name + 2);
                self.declare(What::Macro, [first, start, name + 1, name + 2, end], None);
                return end;
            }
            Some("use") => {
                let stop = self.find(name, end, &[";"]);
                self.imports.push(self.start(at)..self.start(stop));
                return stop + 1;
            }
            Some("impl") => return self.implementation([first, start, name], end, depth),
            // The items of `extern "C" { }`.
            _ if at > start && self.is(at, "{") => {
                self.items(at + 1, self.pairs[at].min(end), owner, depth + 1);
                return self.after(at);
            }
            _ => return if at > start { at } else { self.after(at) },
        };
        if self.word(name).is_none() {
            return name;
        }
        if matches!(what, What::Type | What::Const) {
            let stop = self.find(name, end, &[";"]);
            self.declare(what, [first, start, name, stop, stop + 1], owner);
            return stop + 1;
        }
        let stop = self.find(name, end, &["{", ";"]);
        let close = if self.is(stop, "{") { self.pairs[stop].min(end) } else { stop };
        let whole = matches!(what, What::Struct | What::Enum | What::Union)
            && self.text[self.start(start)..self.end(close)].lines().count() <= MAX_SHOWN;
        let shown_to = if whole && close > stop { close + 1 } else { stop };
        self.declare(what, [first, start, name, shown_to, close + 1], owner);
        let of = self.word(name).unwrap_or("");
        match what {
            What::Fn if close > stop => self.items(stop + 1, close, None, depth + 1),
            What::Struct | What::Union if close > stop => self.fields(stop + 1, close, of),
            What::Enum if close > stop => self.variants(stop + 1, close, of),
            What::Trait | What::Mod if close > stop => {
                self.owners.push((of.to_owned(), self.start(stop)..self.start(close)));
                self.items(stop + 1, close, Some((of, what == What::Trait)), depth + 1);
            }
            _ => {}
        }
        close + 1
    }

    /// Steps over the attributes at `at`, and notes where they are.
    fn attributes(&mut self, at: usize, end: usize) -> usize {
        let after = self.after_attributes(at, end);
        if after > at {
            self.attributes.push(self.start(at)..self.end(after - 1));
        }
        after
    }

    fn after_attributes(&self, mut at: usize, end: usize) -> usize {
        while at < end && self.is(at, "#") {
            let open = if self.is(at + 1, "!") { at + 2 } else { at + 1 };
            if !self.is(open, "[") {
                break;
            }
            at = self.after(open);
        }
        at
    }

    /// `impl<T> Trait for some::Type<T> where .. { .. }`, from after the first word.
    fn implementation(&mut self, [first, start, at]: [usize; 3], end: usize, depth: usize) -> usize {
        let open = self.find(at, end, &["{", ";"]);
        let close = if self.is(open, "{") { self.pairs[open].min(end) } else { open };
        self.type_parameters(at, close);
        if !self.is(open, "{") {
            return open + 1;
        }
        // The last name outside `<>`, starting again at each `for`.
        let (mut angles, mut of, mut is_of_trait) = (0usize, None, false);
        for i in at..open {
            if self.is(i, "<") {
                angles += 1;
            } else if self.is(i, ">") && !(i > 0 && self.is(i - 1, "->")) {
                angles = angles.saturating_sub(1);
            } else if angles == 0 {
                match self.word(i) {
                    Some("for") => (of, is_of_trait) = (None, true),
                    Some("where") => break,
                    Some("dyn" | "mut" | "const") | None => {}
                    name => of = name,
                }
            }
        }
        self.impls.push(Impl {
            head: self.start(start)..self.end(open - 1),
            whole: self.start(first)..self.end(close),
            is_of_trait,
        });
        if let Some(of) = of {
            self.owners.push((of.to_owned(), self.start(open)..self.start(close)));
        }
        // Of `impl T for ()`, the owner has no name.
        self.items(open + 1, close, Some((of.unwrap_or(""), true)), depth + 1);
        close + 1
    }

    fn fields(&mut self, mut at: usize, end: usize, of: &str) {
        while at < end {
            let start = self.attributes(at, end);
            let mut name = start;
            if self.word(name) == Some("pub") {
                name += 1;
                if self.is(name, "(") {
                    name = self.after(name);
                }
            }
            // A comma in `<>` does not end the field, so the next one is after a name and `:`.
            let mut stop = self.find(name, end, &[","]);
            while stop < end && !self.starts_field(stop + 1, end) {
                stop = self.find(stop + 1, end, &[","]);
            }
            if self.is(name + 1, ":") {
                self.declare(What::Field, [at, start, name, stop, stop], Some((of, true)));
            }
            at = stop + 1;
        }
    }

    fn starts_field(&self, at: usize, end: usize) -> bool {
        let at = self.after_attributes(at, end);
        let is_ghost = self.clauses.get(at).is_some_and(|&last| last > at);
        at >= end || is_ghost || self.word(at) == Some("pub") || (self.word(at).is_some() && self.is(at + 1, ":") && !self.is(at + 1, "::"))
    }

    fn variants(&mut self, mut at: usize, end: usize, of: &str) {
        while at < end {
            let start = self.attributes(at, end);
            let stop = self.find(start, end, &[","]);
            self.declare(What::Variant, [at, start, start, stop, stop], Some((of, true)));
            if self.is(start + 1, "{") {
                self.fields(start + 2, self.pairs[start + 1].min(end), of);
            }
            at = stop + 1;
        }
    }

    /// Finds every variable of the file, in one pass over its tokens.
    fn variables(&mut self) {
        let mut open: Vec<usize> = Vec::new();
        let mut next = 0;
        while next < self.tokens.len() {
            let at = next;
            next += 1;
            if self.clauses[at] > at {
                next = self.clauses[at] + 1;
                continue;
            }
            while open.last().is_some_and(|&o| self.pairs[o] <= at) {
                open.pop();
            }
            let block = open.last().map_or(self.tokens.len(), |&o| self.pairs[o]);
            match self.word(at) {
                Some("let") => self.let_binding(at, block),
                Some("for") => {
                    let stop = self.find(at + 1, block, &["{", ";"]);
                    if let Some(inside) = (at + 1..stop).find(|&i| self.word(i) == Some("in"))
                        && self.is(stop, "{")
                    {
                        self.pattern(at + 1..inside, stop..self.pairs[stop]);
                    }
                }
                Some("fn") => self.parameters(at + 1, block),
                Some(_) => {}
                None if self.is(at, "=>") => self.arm(at, open.last().map_or(0, |&o| o + 1), block),
                None if self.is(at, "|") && self.starts_closure(at) => {
                    let close = self.find(at + 1, block, &["|"]);
                    let body = close + 1;
                    let end = if self.is(body, "{") { self.pairs[body] } else { self.find(body, block, &[",", ";"]) };
                    self.typed_patterns(at + 1..close, true, body..end);
                }
                None => {}
            }
            if self.pairs[at] > at {
                open.push(at);
            }
        }
    }

    fn starts_closure(&self, at: usize) -> bool {
        let Some(before) = at.checked_sub(1) else {
            return false;
        };
        match self.tokens[before].kind {
            // Not the `>` of a type, as in `|x: Vec<u8>|`.
            Kind::Mark(b'>') => before > 0 && self.is(before - 1, "=>"),
            Kind::Mark(mark) => b"(,={;[}".contains(&mark),
            Kind::Word => matches!(self.word(before), Some("move" | "return" | "async" | "static" | "else")),
            _ => false,
        }
    }

    /// `let PATTERN: TYPE = VALUE;`, or the `let` of an `if` or `while`.
    fn let_binding(&mut self, at: usize, block: usize) {
        let mut stop = at + 1;
        while stop < block && !self.is(stop, "=") && !self.is(stop, ";") {
            if self.is(stop, "::") {
                stop += 2;
            } else if self.is(stop, ":") {
                break;
            } else {
                stop = self.after(stop);
            }
        }
        let before = at.checked_sub(1);
        let in_condition =
            before.is_some_and(|b| matches!(self.word(b), Some("if" | "while")) || (self.is(b, "&") && b > 0 && self.is(b - 1, "&&")));
        let live = if in_condition {
            let body = self.find(stop, block, &["{"]);
            let end = if body < block { self.pairs[body] } else { block };
            self.find(stop, body, &["&&"])..end
        } else {
            self.find(stop, block, &[";"]) + 1..block
        };
        self.pattern(at + 1..stop, live);
    }

    /// The parameters of a function whose name is at `at`, live in its contract
    /// and its body.
    fn parameters(&mut self, at: usize, block: usize) {
        let list = self.find(at, block, &["(", "{", ";"]);
        let body = self.find(list, block, &["{", ";"]);
        if self.is(list, "(") {
            let end = if self.is(body, "{") { self.pairs[body] } else { body };
            self.typed_patterns(list + 1..self.pairs[list], false, self.pairs[list] + 1..end);
        }
    }

    /// `PATTERN: TYPE, ..`. A part without a type is a pattern only if `untyped`.
    fn typed_patterns(&mut self, list: Range<usize>, untyped: bool, live: Range<usize>) {
        let mut at = list.start;
        while at < list.end {
            let stop = self.find(at, list.end, &[","]);
            let mut colon = at;
            while colon < stop && (self.is(colon, "::") || !self.is(colon, ":")) {
                colon = if self.is(colon, "::") { colon + 2 } else { self.after(colon) };
            }
            if colon < stop || untyped {
                self.pattern(at..colon.min(stop), live.clone());
            }
            at = stop + 1;
        }
    }

    /// One arm of a `match`, from its `=>`.
    fn arm(&mut self, arrow: usize, from: usize, block: usize) {
        let mut start = arrow;
        // The start of the last braces that were stepped over, which can be the arm before.
        let mut braces = None;
        while start > from {
            let before = start - 1;
            if self.is(before, ",") {
                break;
            }
            if before > 0 && self.is(before - 1, "=>") {
                start = braces.unwrap_or(start);
                break;
            }
            if self.is(before, "}") {
                braces = Some(start);
            }
            start = self.pairs[before].min(before).max(from);
        }
        let guard = (start..arrow).find(|&i| self.word(i) == Some("if")).unwrap_or(arrow);
        let body = arrow + 2;
        let end = if self.is(body, "{") { self.pairs[body] } else { self.find(body, block, &[","]) };
        self.pattern(start..guard, guard..end);
    }

    /// Declares each variable of a pattern, live in the tokens `live`.
    fn pattern(&mut self, tokens: Range<usize>, live: Range<usize>) {
        for at in tokens.clone() {
            let Some(name) = self.word(at) else {
                continue;
            };
            let small = name.starts_with(|c: char| c == '_' || c.is_lowercase());
            let next = at + 1;
            let is_path = self.is(next, "::") || (at >= 2 && self.is(at - 2, "::"));
            let is_call = next < tokens.end && (self.is(next, "(") || self.is(next, "{") || self.is(next, "!"));
            // Of `Point { x: across }`, only `across`.
            let is_field = next < tokens.end && self.is(next, ":");
            if !small || name == "_" || KEYWORDS.contains(&name) || is_path || is_call || is_field {
                continue;
            }
            let place = self.tokens[at].start..self.tokens[at].end;
            // From the token before, so that the space after it counts too.
            let from = self.end(live.start.saturating_sub(1));
            let live = from..self.start(live.end).max(from);
            self.binds.push(Bind { name: name.to_owned(), at: place, live, is_type: false });
        }
    }
}
