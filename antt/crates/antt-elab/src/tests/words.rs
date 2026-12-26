// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Checks tools/words/words.json against the lexer. The tools and the editor's grammar go by that file, because they read antt's text without running antt.

use crate::cst::{Decl, Mark};
use crate::ide::lexical_kind;
use crate::parse::{is_the_mark_instance, is_the_mark_pattern, is_the_word_instances};
use crate::token::{RESERVED, Rw, TokKind, Trivium, is_name_char, segments};
use antt_ide::TokenKind;
use antt_terms::StackBudget;
use serde_json::json;

/// Texts on which a copy of a lexical rule is likely to go wrong. The table has each with what antt makes of it.
const SAMPLES: &[&str] = &[
    "x=--y a--b →--c [--d :--e",
    "\"x\"-- c",
    "«in» -- c",
    "(-- c",
    "⦄-- c",
    "f x -- \"c\" in 0",
    "\"-- in 0 \\\" λ\" 1",
    "b'\"' b'(' b' ' b'\\'' b'\\\\' b'\\n' b'\\x7F' b'a'.x (b'-')",
    "b'ab' b'a'c xb'a' p.b'a' b'λ' b''",
    "0 31 1_000 0x1f 0o37 0b1_1111 0≤n 3kg p.0 (p).1 1.x x_1 -1",
    "in in' M.in in.M (x).in «in» ◌«in»◌ let_ λx λ x. Type",
    "package.lib.x «package».x lib.package",
    "→ a→b × ◌×◌ : :: = == ↦ | || [ [] [a] ] _ _a",
    "𝕀 𝔽 ∀ ∧ ∨ 𝕀' a∧b",
    "? ?h ?12 ?ℓ3 a? (?)",
    "{! a !} {!!} {!(a)!} {x = n!} 99999999999",
    "use M.{!}",
    "the rw simp Path V syntax ← ⊔",
    "pattern abbrev f : T",
    "pattern unfoldable abbrev f : T",
    "«pattern» abbrev pattern : pattern",
    "instance f : T",
    "instance pub f {ℓ} : T",
    "instance «in» : T",
    "instance pattern abbrev f : T",
    "instance : instance",
    "f = let instance x = y in let instance = y in instance",
    "f = let   instance x = y in let   instance = y in instance",
    "f = violet instance x (M.let instance y)",
    "pub instances S = (a, b)",
    "pub   instances S = (a, b)",
    "xpub instances S = a",
    "M.pub instances S = a",
    "pub from M {x = from} use from, a",
    "from x = from where open x use a",
];

fn color(word: Rw) -> &'static str {
    match lexical_kind(TokKind::Rw(word)) {
        Some(TokenKind::Keyword) => "keyword",
        Some(_) => "sort",
        None => "sign",
    }
}

/// The tokens of `text` that an editor colors, in order, each with its kind. Names and brackets are left out.
fn read(text: &str) -> Vec<(&'static str, &str)> {
    let toks = crate::token::lex(text).and_then(|toks| crate::layout::layout(text, toks));
    let toks = toks.unwrap_or_else(|e| panic!("{}", e.render(text)));
    let mut found = Vec::new();
    for (at, t) in toks.toks.iter().enumerate() {
        let first = segments(text, t.span).next().expect("a first segment");
        let (what, span) = match t.kind {
            TokKind::Rw(Rw::LBrack | Rw::RBrack) => continue,
            TokKind::Rw(word) => (color(word), t.span),
            TokKind::QName if first.kind == TokKind::Rw(Rw::Package) => ("keyword", first.span),
            TokKind::Name if is_the_mark_pattern(text, &toks, at) => ("keyword", t.span),
            TokKind::Name if is_the_mark_instance(text, &toks, at) => ("keyword", t.span),
            TokKind::Name if is_the_word_instances(text, &toks, at) => ("keyword", t.span),
            kind => match lexical_kind(kind) {
                Some(TokenKind::Number) => ("numeral", t.span),
                Some(TokenKind::String) => ("text", t.span),
                Some(TokenKind::Hole) => ("hole", t.span),
                _ => continue,
            },
        };
        found.push((what, span));
    }
    found.extend(toks.trivia.iter().filter_map(|t| match t {
        Trivium::Comment(span) => Some(("comment", *span)),
        Trivium::Blank(_) => None,
    }));
    found.sort_by_key(|(_, span)| span.start);
    (found.into_iter())
        .map(|(what, span)| (what, span.text(text)))
        .collect()
}

/// The words that may stand before a declaration (`pub`, `abbrev` and so on), in the order in which they are written. (A new `Mark` does not compile until it has a place here.)
fn marks() -> [&'static str; 6] {
    let mut words = [""; 6];
    for text in [
        "instance axiom pub f : T\n",
        "pattern unfoldable abbrev f : T\n",
    ] {
        let (toks, cst) = crate::parse_file(text, StackBudget::UNLIMITED).expect(text);
        let mut marked = cst.file[0];
        while let Decl::Marked { kw, mark, inner } = cst.decl(marked) {
            let place = match mark {
                Mark::Instance => 0,
                Mark::Pattern => 1,
                Mark::Unfoldable => 2,
                Mark::Abbreviation => 3,
                Mark::Axiom => 4,
                Mark::Pub => 5,
            };
            words[place] = toks.span(*kw).text(text);
            marked = *inner;
        }
    }
    assert!(!words.contains(&""), "a mark stands in neither text");
    words
}

fn table() -> String {
    let reserved = |wanted: &str| {
        let words = RESERVED.iter().filter(|(_, word)| color(*word) == wanted);
        json!(words.map(|(spelled, _)| *spelled).collect::<Vec<_>>())
    };
    let begins_a_use_line =
        |mark: &&str| crate::parse_file(&format!("{mark} use a\n"), StackBudget::UNLIMITED).is_ok();
    let of_a_use_line: Vec<_> = marks().into_iter().filter(begins_a_use_line).collect();
    let parts_names =
        |c: &char| !is_name_char(*c) && !c.is_whitespace() && !antt_text::lexer::is_forbidden(*c);
    let delimiters: String = (char::MIN..=char::MAX).filter(parts_names).collect();
    let rows = [
        ("keywords", reserved("keyword")),
        ("sorts", reserved("sort")),
        ("signs", reserved("sign")),
        ("marks", json!(marks())),
        ("marks_of_a_use_line", json!(of_a_use_line)),
        ("delimiters", json!(delimiters)),
    ];
    let rows = rows.map(|(name, value)| format!("  \"{name}\": {value},\n"));
    let samples = SAMPLES.iter().map(|text| json!([text, read(text)]));
    let samples: Vec<String> = samples.map(|row| format!("    {row}")).collect();
    format!(
        "{{\n{}  \"samples\": [\n{}\n  ]\n}}\n",
        rows.concat(),
        samples.join(",\n")
    )
}

#[test]
fn the_table_of_words_is_the_lexers() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/words/words.json");
    let made = table();
    if std::env::var_os("ANTT_WRITE_WORDS").is_some() {
        std::fs::write(&path, &made).expect("writable");
    }
    let kept = std::fs::read_to_string(&path).expect("readable");
    assert!(
        kept == made,
        "tools/words/words.json differs from the lexer. Run this test with ANTT_WRITE_WORDS=1, or paste the text below into that file. Then run python3 tools/words/words.py --write.\n{made}"
    );
}
