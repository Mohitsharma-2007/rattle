// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The core text format as a language-server front end (`antt_ide::FrontEnd`; `docs/tooling.md`).
//! What it knows: every token the lexer sees, classified by how the scopes resolved the
//! identifiers; for a top-level name — definition, sort, constructor (known by its sort, `X.c`:
//! the spelling that is unique, `docs/kernel/signatures.md` "Names"), record — where it is
//! declared and its declared type; the first error of the file, at the offending term. What it
//! does not: binding sites and types of LOCAL variables, and types "under the current
//! substitution" — those are the elaborator's resolution table and info tree
//! (`docs/elaborator` §3.3, §7.3) and arrive with its front end.

use crate::hashed::{Map, TextMap};
use crate::lexer::{Piece, Tok, blocks, lex_with_comments, piece};
use crate::pool::{Pool, Schedule};
use crate::scope::RefKind;
use crate::{FrontErrorKind, Session};
use antt_ide::{Analysis, DefSite, Diagnostic, FrontEnd, Hover, Severity, Span, Token, TokenKind};
use std::collections::BTreeMap;

/// The core text front end. Handles `.core.antt` files — the core format's extension (kernel
/// fixtures included), the surface language owning plain `.antt` (`docs/elaborator` §7.4 names
/// `antt explain`'s loadable output so). The extension alone decides; a fixture's `-- expect:`
/// header pins its verdict and says nothing about the file type. The two front ends' claims are
/// disjoint, so the order the binary asks in does not matter. Files are checked on `pool`: the
/// language server is the one long-lived process, so its pool's threads serve every analysis of
/// every document for the editor session's whole life.
pub struct CoreText {
    pool: Pool,
    /// the stack budget of the thread analyses run on (the pool's helpers take their own)
    stack: antt_terms::StackBudget,
    open: Box<Opens>,
}

/// Makes the session of one analysis out of fresh tables, with the kernel that decides behind them.
pub type Opens = dyn Fn(antt_terms::Globals) -> Session;

impl CoreText {
    /// The front end, checking on `pool`'s threads as well as the caller's (`Pool::new(0)`: the
    /// caller's alone), the caller's checks probing `stack` — its thread's budget, which
    /// `antt_terms::with_large_stack` hands over (`StackBudget::UNLIMITED` to probe nothing).
    pub fn on(pool: Pool, stack: antt_terms::StackBudget, open: Box<Opens>) -> CoreText {
        CoreText { pool, stack, open }
    }
}

impl FrontEnd for CoreText {
    fn name(&self) -> &str {
        "core"
    }
    fn handles(&self, path: &str, text: &str) -> bool {
        let _ = text;
        path.ends_with(".core.antt")
    }
    fn analyze(&self, _path: &str, text: &str) -> Box<dyn Analysis> {
        Box::new(analyze(text, &self.pool, self.stack, &self.open))
    }
}

/// Everything precomputed: the session is dropped, the answers are plain data.
pub struct CoreAnalysis {
    tokens: Vec<Token>,
    /// Declarations and uses of top-level names, in source order.
    names: Vec<(Span, String)>,
    /// name → declaration site, and name → declared type (printed)
    sites: TextMap<String, Span>,
    types: TextMap<String, String>,
    diagnostics: Vec<Diagnostic>,
    /// why the analysis could not begin or could not go on ([`Analysis::refused`])
    refused: Option<String>,
}

pub fn analyze(
    text: &str,
    pool: &Pool,
    stack: antt_terms::StackBudget,
    open: &Opens,
) -> CoreAnalysis {
    let arena = antt_terms::syntax::ArenaCapacity::for_this_process();
    analyze_in(text, pool, stack, arena, open)
}

impl CoreAnalysis {
    /// The analysis that could not begin or could not go on: one `ResourceLimit` diagnostic at the
    /// top of the text saying why, and no other answer ([`Analysis::refused`] says the same).
    fn only(text: &str, message: String) -> CoreAnalysis {
        CoreAnalysis {
            tokens: Vec::new(),
            names: Vec::new(),
            sites: TextMap::default(),
            types: TextMap::default(),
            diagnostics: vec![Diagnostic {
                span: Span::visible(text, 0, 0),
                severity: Severity::Error,
                kind: FrontErrorKind::ResourceLimit.name(),
                message: message.clone(),
                related: Vec::new(),
            }],
            refused: Some(message),
        }
    }
}

/// [`analyze`] on a session whose term arena has the capacity `arena`.
pub fn analyze_in(
    text: &str,
    pool: &Pool,
    stack: antt_terms::StackBudget,
    arena: antt_terms::syntax::ArenaCapacity,
    open: &Opens,
) -> CoreAnalysis {
    // Check the file on a fresh session, on `pool` and this thread. The kernel needs its large
    // stack; the language server already runs us on it (antt's `lsp` subcommand), and so does
    // every test through `with_large_stack`; the pool's threads have their own. `stack` is this
    // thread's budget: a definition too deep for it is a diagnostic, not a dead server.
    let limits = antt_terms::store::Limits::on(stack).with_arena(arena);
    let mut session = match antt_terms::Globals::try_with_limits(limits) {
        Ok(globals) => open(globals),
        // nothing was checked: the one thing to show is why
        Err(why) => return CoreAnalysis::only(text, crate::not_analyzed(arena, &why)),
    };
    // (the arena can fill outside any item's check, while the text is loaded: that unwinds past
    // the session, which is not read again, and the file's one answer is why)
    let loaded =
        antt_terms::store::catch_resource_limit(|| session.load_on(text, pool, Schedule::Fifo));
    let outcome = match loaded {
        Ok(outcome) => outcome,
        Err(limit) => return CoreAnalysis::only(text, crate::analysis_stopped(&limit, arena)),
    };
    let diagnostics = match &outcome {
        Ok(_) => Vec::new(),
        Err(e) => {
            let (s, en) = e.span.unwrap_or((0, 0));
            vec![Diagnostic {
                span: Span::visible(text, s, en),
                severity: Severity::Error,
                kind: match e.kind {
                    FrontErrorKind::Kernel(k) => format!("{k:?}"),
                    k => k.name().to_owned(),
                },
                message: crate::with_editor_note(
                    crate::names::one_line(&e.message).into_owned(),
                    arena,
                ),
                related: Vec::new(),
            }]
        }
    };
    // resolved occurrences (also those of a rejected item, up to the error)
    let mut kinds: BTreeMap<(u32, u32), RefKind> = BTreeMap::new();
    let mut names = Vec::new();
    for r in session.refs() {
        let span = Span::new(r.span.start, r.span.end);
        kinds.insert((span.start, span.end), r.kind);
        if let Some(t) = r.target {
            names.push((span, t));
        }
    }
    // declaration sites and types of every admitted top-level name
    let mut sites = TextMap::default();
    let mut types = TextMap::default();
    let mut site_kind: Map<(u32, u32), TokenKind> = Map::new();
    // (one type too deep to print costs that name's hover its type, and the analysis nothing else)
    let type_of = |name: &str| match session.type_of_name(name, stack) {
        Ok(t) => Some(t),
        Err(e) if e.kind == antt_terms::ErrorKind::ResourceLimit => {
            Some(crate::session::TOO_DEEP.to_string())
        }
        Err(_) => None,
    };
    for name in names
        .iter()
        .map(|(_, n)| n.clone())
        .collect::<std::collections::BTreeSet<_>>()
    {
        if let Some(s) = session.site(&name) {
            sites.insert(name.clone(), Span::new(s.start, s.end));
        }
        if let Some(t) = type_of(&name) {
            types.insert(name.clone(), t);
        }
    }
    // every declared name gets its site recorded even if nothing refers to it yet, so that the
    // declaration itself is colored by what it declares
    for (name, kind) in declared_names(&session) {
        if let Some(s) = session.site(&name) {
            let span = Span::new(s.start, s.end);
            sites.entry(name.clone()).or_insert(span);
            site_kind.insert((span.start, span.end), kind);
            types
                .entry(name.clone())
                .or_insert_with(|| type_of(&name).unwrap_or_default());
            names.push((span, name));
        }
    }
    // `antt tokens` asks for a hover and a definition at every token. Index declarations
    // alongside uses so a miss (e.g. a keyword) never scans all the declarations.
    names.sort_by_key(|(s, _)| s.start);
    names.dedup_by_key(|(s, _)| s.start);
    // record fields are colored where they are declared but enter no name-keyed map: two
    // records, or a record and a definition, may use the same field name
    for s in session.field_sites() {
        site_kind.insert((s.start as u32, s.end as u32), TokenKind::Field);
    }
    // tokens, block by block from the lexer, comments included (a block that fails to lex falls
    // back to a comment-only scan, so that at least its comments stay gray); identifiers
    // classified by the resolution recorded for their span. Text before the first block is
    // comment or blank, or the load was refused for it.
    let blks = blocks(text);
    let mut tokens = comment_tokens(text, 0, blks.first().map_or(text.len(), |b| b.0));
    for (start, block) in blks {
        let end = start + block.len();
        let toks = match lex_with_comments(text, start, end) {
            Ok(lexed) => {
                tokens.extend(
                    lexed
                        .comments
                        .into_iter()
                        .map(|c| comment_token(text, c.start, c.end)),
                );
                lexed.tokens
            }
            Err(_) => {
                tokens.extend(comment_tokens(text, start, end));
                continue;
            }
        };
        for (tok, sp) in toks {
            let span = Span::new(sp.start, sp.end);
            let kind = match tok {
                // (a marked global's reference is noted at the name alone, without `@k`)
                Tok::Ident(_) | Tok::Marked(..) => match (kinds.get(&(span.start, span.end)))
                    .or_else(|| {
                        kinds.get(&(
                            span.start,
                            (sp.start + text[sp.start..sp.end].rfind('@')?) as u32,
                        ))
                    }) {
                    Some(RefKind::Local) => TokenKind::Variable,
                    Some(RefKind::Def) => TokenKind::Definition,
                    Some(RefKind::Con) => TokenKind::Constructor,
                    Some(RefKind::Sort) => TokenKind::DataType,
                    Some(RefKind::Record) => TokenKind::Record,
                    Some(RefKind::Proj) => TokenKind::Projection,
                    Some(RefKind::LevelParam) => TokenKind::Level,
                    Some(RefKind::Hole) => TokenKind::Hole,
                    None => match site_kind.get(&(span.start, span.end)) {
                        Some(k) => *k,
                        // binders, field names in telescopes, names past the first error
                        None => TokenKind::Variable,
                    },
                },
                // `.c` of `X.c`, a constructor written by its sort, and `.X` of `Prim.X`, a
                // builtin by its module, resolved as what they are
                Tok::Proj(_) => match kinds.get(&(span.start, span.end)) {
                    Some(RefKind::Con) => TokenKind::Constructor,
                    Some(RefKind::Def) => TokenKind::Definition,
                    _ => TokenKind::Projection,
                },
                Tok::Num(_) | Tok::Lit(..) => TokenKind::Number,
                Tok::Hole => TokenKind::Hole,
                Tok::Reserved(_)
                | Tok::KwI
                | Tok::KwCof
                | Tok::KwSym
                | Tok::KwSealed
                | Tok::KwSymbol
                | Tok::KwAxiom
                | Tok::KwExt
                | Tok::KwPathP
                | Tok::KwPath
                | Tok::KwCoe
                | Tok::KwFCoe
                | Tok::KwTCoe
                | Tok::KwHCom
                | Tok::KwInS
                | Tok::KwOutS
                | Tok::KwSub
                | Tok::KwType
                | Tok::KwLet
                | Tok::KwIn
                | Tok::KwThe
                | Tok::KwRecord
                | Tok::KwV
                | Tok::KwVIn
                | Tok::KwVProj
                | Tok::KwBox
                | Tok::KwCap
                | Tok::Lambda => TokenKind::Keyword,
                Tok::Top | Tok::Bot => TokenKind::Cofibration,
                // punctuation and operators: left to the editor's grammar
                _ => continue,
            };
            tokens.push(Token { span, kind });
        }
    }
    tokens.sort_by_key(|t| t.span.start);
    CoreAnalysis {
        tokens,
        names,
        sites,
        types,
        diagnostics,
        refused: None,
    }
}

/// Every top-level name the session admitted, with the color of its kind.
fn declared_names(session: &Session) -> Vec<(String, TokenKind)> {
    let g = session.globals();
    let mut out = Vec::new();
    for d in g.defs().iter().flatten() {
        out.push((d.name.to_string(), TokenKind::Definition));
    }
    for d in g.datas().iter().flatten() {
        for s in &d.sorts {
            out.push((s.name.to_string(), TokenKind::DataType));
        }
        // a constructor by its sort, `X.c` — the key its site and its references carry
        // (`Session::site`): unique, which its bare name need not be
        for c in &d.cons {
            let q = format!("{}.{}", d.sorts[c.sort as usize].name, c.name);
            out.push((q, TokenKind::Constructor));
        }
    }
    for r in g.records().iter().flatten() {
        out.push((r.name.to_string(), TokenKind::Record));
    }
    out
}

/// The fallback for text the lexer did not tokenize (before the first block; a block with a
/// lexical error): the comments within `lo..hi`, found by the lexer's own walk, which goes on past
/// what the lexer stops at. `lo` is where a piece starts. Only comments come out of it, so nothing
/// it emits can overlap a real token.
fn comment_tokens(text: &str, lo: usize, hi: usize) -> Vec<Token> {
    let mut out = Vec::new();
    let mut i = lo;
    while i < hi {
        let (piece, end) = piece(&text[..hi], i);
        if matches!(piece, Piece::Comment | Piece::UnclosedComment) {
            out.push(comment_token(text, i, end));
        }
        i = end;
    }
    out
}

/// A comment token over `start..end`, less a trailing carriage return (a CRLF file's line
/// comment ends before the `\r`, which the editor counts as part of the line break).
fn comment_token(text: &str, start: usize, mut end: usize) -> Token {
    if end > start && text.as_bytes()[end - 1] == b'\r' {
        end -= 1;
    }
    Token {
        span: Span::new(start, end),
        kind: TokenKind::Comment,
    }
}

impl CoreAnalysis {
    fn name_at(&self, offset: u32) -> Option<(Span, &str)> {
        // The spans are disjoint. A caret just past a name still counts as on it.
        let k = self.names.partition_point(|(s, _)| s.start <= offset);
        let (span, name) = self.names.get(k.checked_sub(1)?)?;
        (offset <= span.end).then_some((*span, name))
    }
}

impl Analysis for CoreAnalysis {
    fn diagnostics(&self) -> Vec<Diagnostic> {
        self.diagnostics.clone()
    }
    fn refused(&self) -> Option<String> {
        self.refused.clone()
    }
    fn tokens(&self) -> Vec<Token> {
        self.tokens.clone()
    }
    fn definition(&self, offset: u32) -> Vec<DefSite> {
        self.name_at(offset)
            .and_then(|(_, name)| self.sites.get(name))
            .map(|s| DefSite::ThisFile(*s))
            .into_iter()
            .collect()
    }
    fn hover(&self, offset: u32) -> Option<Hover> {
        let (span, name) = self.name_at(offset)?;
        let ty = self.types.get(name).filter(|t| !t.is_empty())?;
        Some(Hover {
            span,
            declared: format!("{} : {ty}", crate::names::stated(name)),
            instantiated: None,
            context: None,
            doc: None,
            declared_names: Vec::new(),
            instantiated_names: Vec::new(),
            // (this front end prints a type under no cap)
            declared_cut: None,
            instantiated_cut: None,
        })
    }
}
