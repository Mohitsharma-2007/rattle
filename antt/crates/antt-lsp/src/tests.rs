// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0
// Modified by the Open Rattle contributors, 2026.

//! A scripted editor session against a stub front end: framing, the request loop, position
//! and token encoding, and the protocol shapes the editor relies on.

use crate::{LineIndex, Server, read_message, run, write_message};
use antt_ide::{
    Analysis, DefSite, Diagnostic, FrontEnd, Hover, ReadFile, Severity, Span, Token, TokenKind,
};
use serde_json::{Value, json};

/// Reports what it is told to: one diagnostic on "bad" (and a panic, when asked for them, at "explode"), tokens for every word, hover and
/// definition for the word "use" pointing at the word "def"; the words "far", "odd", "sham" and "twin" are declared in other files ([`FAR`], [`ODD`], [`SHAM`], [`TWIN`]), and
/// "woven" was made from a place in the first; a line `reads PATH` makes PATH a
/// file the analysis read for an import on that line, `reaches PATH` one it read through another,
/// `governed PATH` its project file.
struct Stub;
/// A path at which no file lies.
const FAR: &str = "/no/such/folder/Far.rt";
/// A path that reads as an answer's `file` does for the stub's compiled-in text. No file lies there either.
const ODD: &str = "prelude:Stub.antt";
/// A path that reads as an answer's `file` does for the module that the stub's host built. No file lies there either.
const SHAM: &str = "built:Stub.M";
/// A path that is the bare name of the stub's compiled-in text. No file lies there either.
const TWIN: &str = "Stub.antt";
struct StubAnalysis {
    text: String,
    /// each file a `reads PATH` or `reaches PATH` line names: its path, the span of PATH on a
    /// `reads` line, and the file's length when analyzed (`None` if it was missing)
    read: Vec<(String, Option<Span>, Option<u64>)>,
    /// the file that a `governed PATH` line names, with its length likewise
    project: Option<(String, Option<u64>)>,
}
impl FrontEnd for Stub {
    fn name(&self) -> &str {
        "stub"
    }
    fn handles(&self, path: &str, _text: &str) -> bool {
        path.ends_with(".antt")
    }
    fn analyze(&self, _path: &str, text: &str) -> Box<dyn Analysis> {
        let (mut read, mut project) = (Vec::new(), None);
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            let len_of = |path: &str| std::fs::metadata(path).ok().map(|m| m.len());
            if let Some(path) = line.trim_end().strip_prefix("reads ") {
                let start = at + "reads ".len();
                let span = Span::new(start, start + path.len());
                read.push((path.to_owned(), Some(span), len_of(path)));
            } else if let Some(path) = line.trim_end().strip_prefix("reaches ") {
                read.push((path.to_owned(), None, len_of(path)));
            } else if let Some(path) = line.trim_end().strip_prefix("governed ") {
                project = Some((path.to_owned(), len_of(path)));
            }
            at += line.len();
        }
        Box::new(StubAnalysis {
            text: text.to_owned(),
            read,
            project,
        })
    }
    /// The canonical form: no trailing spaces on any line; a text with a tab "does not parse", and one with a `?` is refused.
    fn format(&self, _path: &str, text: &str) -> Result<Option<String>, String> {
        if text.contains('?') {
            return Err("it asks".to_owned());
        }
        let lines = text.lines().map(|l| format!("{}\n", l.trim_end()));
        Ok((!text.contains('\t')).then(|| lines.collect()))
    }
}
impl StubAnalysis {
    fn words(&self) -> Vec<(Span, &str)> {
        let mut out = Vec::new();
        let mut start = None;
        for (i, c) in self.text.char_indices() {
            match (c.is_alphanumeric(), start) {
                (true, None) => start = Some(i),
                (false, Some(s)) => {
                    out.push((Span::new(s, i), &self.text[s..i]));
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(s) = start {
            out.push((Span::new(s, self.text.len()), &self.text[s..]));
        }
        out
    }
}
impl Analysis for StubAnalysis {
    /// (one for each word `caught`)
    fn caught(&self) -> Vec<antt_ide::Caught> {
        (self.words().into_iter())
            .filter(|(_, w)| *w == "caught")
            .map(|_| antt_ide::Caught {
                module: "Stub.M".into(),
                declaration: "f".into(),
                during: "recording".into(),
                what: "an invariant broke".into(),
            })
            .collect()
    }
    fn diagnostics(&self) -> Vec<Diagnostic> {
        assert!(
            self.words().iter().all(|(_, w)| *w != "explode"),
            "the stub exploded"
        );
        self.words()
            .into_iter()
            .filter(|(_, w)| *w == "bad")
            .map(|(span, _)| Diagnostic {
                span,
                severity: Severity::Error,
                kind: "Stub".into(),
                message: "bad word".into(),
                // (every `def` in the file, as a place the message speaks of)
                related: (self.words().into_iter())
                    .filter(|(_, w)| *w == "def")
                    .map(|(span, _)| antt_ide::RelatedPlace {
                        span,
                        message: "a def".into(),
                    })
                    .collect(),
            })
            .collect()
    }
    fn tokens(&self) -> Vec<Token> {
        self.words()
            .into_iter()
            .map(|(span, w)| Token {
                span,
                kind: match w {
                    "def" => TokenKind::Definition,
                    "lemmas" => TokenKind::Ruleset,
                    _ => TokenKind::Variable,
                },
            })
            .collect()
    }
    fn definition(&self, offset: u32) -> Vec<DefSite> {
        let words = self.words();
        match words.iter().find(|(s, _)| s.contains(offset)) {
            Some((_, "use")) => words
                .iter()
                .filter(|(_, w)| *w == "def")
                .map(|(s, _)| DefSite::ThisFile(*s))
                .collect(),
            // (a word of the stub's own "prelude": declared at its second line's fifth column)
            Some((_, "given")) => vec![DefSite::BuiltIn {
                name: "Stub.antt",
                text: "-- the stub's\ndef given\n",
                span: Span::new(18, 23),
            }],
            // (an item of a module that a host built, and such a module as a whole)
            Some((_, "made")) => vec![DefSite::Built {
                module: "Stub.M".into(),
                name: Some("Stub.M.made".into()),
            }],
            Some((_, "maker")) => vec![DefSite::Built {
                module: "Stub.M".into(),
                name: None,
            }],
            // (a site that runs over the two lines)
            Some((_, "wide")) => vec![DefSite::BuiltIn {
                name: "Stub.antt",
                text: "-- the stub's\ndef given\n",
                span: Span::new(3, 23),
            }],
            Some((_, "far")) => vec![DefSite::OtherFile {
                path: FAR.into(),
                span: Span::new(8, 11),
            }],
            Some((_, "odd")) => vec![DefSite::OtherFile {
                path: ODD.into(),
                span: Span::new(0, 0),
            }],
            Some((_, "sham")) => vec![DefSite::OtherFile {
                path: SHAM.into(),
                span: Span::new(0, 0),
            }],
            Some((_, "twin")) => vec![DefSite::OtherFile {
                path: TWIN.into(),
                span: Span::new(0, 0),
            }],
            // (it declares itself)
            Some((s, "woven")) => vec![DefSite::ThisFile(*s)],
            _ => Vec::new(),
        }
    }
    fn made_from(&self, offset: u32) -> Option<DefSite> {
        let words = self.words();
        let (_, word) = words.iter().find(|(s, _)| s.contains(offset))?;
        // (from the first file of a `reads PATH` line, if there is one)
        let path = (self.read.first()).map_or_else(|| FAR.to_string(), |(path, ..)| path.clone());
        (*word == "woven").then(|| DefSite::OtherFile {
            path,
            span: Span::new(0, 2),
        })
    }
    /// (The word `glob` brings three names, the second of them unfoldable, and the word `idle` none.)
    fn brings(&self, offset: u32) -> Option<Vec<antt_ide::Brought>> {
        let words = self.words();
        let (at, word) = words.iter().find(|(s, _)| s.contains(offset))?;
        let name = |name: &str, kind: TokenKind, sites: Vec<DefSite>| antt_ide::Brought {
            unfoldable: name == "made",
            ..antt_ide::Brought::new(name.into(), kind, sites)
        };
        let far = DefSite::OtherFile {
            path: FAR.into(),
            span: Span::new(8, 11),
        };
        let made = DefSite::Built {
            module: "Stub.M".into(),
            name: Some("Stub.M.made".into()),
        };
        match *word {
            "glob" => Some(vec![
                name(
                    "far",
                    TokenKind::Constructor,
                    vec![far, DefSite::ThisFile(*at)],
                ),
                name("made", TokenKind::Definition, vec![made]),
                name("nowhere", TokenKind::Module, Vec::new()),
            ]),
            "idle" => Some(Vec::new()),
            _ => None,
        }
    }
    /// (The word `glob` joins two names, the first of them unfoldable, and the word `idle` none.)
    fn joins(&self, offset: u32) -> Option<Vec<antt_ide::Brought>> {
        let words = self.words();
        let (at, word) = words.iter().find(|(s, _)| s.contains(offset))?;
        let far = DefSite::OtherFile {
            path: FAR.into(),
            span: Span::new(8, 11),
        };
        let here = vec![DefSite::ThisFile(*at)];
        match *word {
            "glob" => Some(vec![
                antt_ide::Brought {
                    unfoldable: true,
                    ..antt_ide::Brought::new("routed".into(), TokenKind::Definition, vec![far])
                },
                antt_ide::Brought::new("kept".into(), TokenKind::Module, here),
            ]),
            "idle" => Some(Vec::new()),
            _ => None,
        }
    }
    /// (One path is listed twice, as an analysis may.)
    fn other_files(&self) -> Vec<String> {
        vec![FAR.into(), ODD.into(), FAR.into()]
    }
    fn hover(&self, offset: u32) -> Option<Hover> {
        let words = self.words();
        let (span, w) = words.into_iter().find(|(s, _)| s.contains(offset))?;
        // (`Word` counts as declared where the stub's "prelude" declares `given`)
        let mut declared_names = vec![antt_ide::NameInText {
            span: Span::new(w.len() + 3, w.len() + 7),
            site: DefSite::BuiltIn {
                name: "Stub.antt",
                text: "-- the stub's\ndef given\n",
                // (for the word `wide`, a site that runs over the two lines)
                span: Span::new(if w == "wide" { 3 } else { 18 }, 23),
            },
        }];
        // (the words `odd` and `twin` are themselves names in their hovers' texts)
        if w == "odd" || w == "twin" {
            let (span, site) = (Span::new(0, w.len()), self.definition(offset).remove(0));
            declared_names.insert(0, antt_ide::NameInText { span, site });
        }
        let details = w == "detail";
        Some(Hover {
            span,
            declared: format!("{w} : Word"),
            instantiated: details.then(|| "A → B".into()),
            context: details.then(|| "x : A\ny : B".into()),
            doc: details.then(|| "A short note.".into()),
            declared_names,
            instantiated_names: Vec::new(),
            // (a word of the stub's that begins with `long` counts as cut, by the bound that its next letter names)
            declared_cut: w.strip_prefix("long").map(|by| match by.chars().next() {
                Some('t') => antt_ide::Cut::Type,
                Some('a') => antt_ide::Cut::Answer,
                Some('c') => antt_ide::Cut::Caller,
                _ => antt_ide::Cut::Display,
            }),
            instantiated_cut: None,
        })
    }
    /// A file counts as changed when its length differs from its length when the text was analyzed.
    fn changed_files(&mut self) -> Vec<ReadFile> {
        let changed =
            |path: &str, len: Option<u64>| std::fs::metadata(path).ok().map(|m| m.len()) != len;
        (self.read.iter())
            .filter(|(path, _, len)| changed(path, *len))
            .map(|(path, span, _)| ReadFile::Module {
                path: path.clone(),
                name: (std::path::Path::new(path).file_stem())
                    .map_or_else(String::new, |s| s.to_string_lossy().into_owned()),
                import: *span,
            })
            .chain(
                (self.project.iter())
                    .filter(|(path, len)| changed(path, *len))
                    .map(|(path, _)| ReadFile::Project {
                        path: Some(path.clone()),
                    }),
            )
            .collect()
    }
}

fn frame(msgs: &[Value]) -> Vec<u8> {
    let mut out = Vec::new();
    for m in msgs {
        write_message(&mut out, m).unwrap();
    }
    out
}

fn unframe(mut bytes: &[u8]) -> Vec<Value> {
    let mut out = Vec::new();
    while let Some(body) = read_message(&mut bytes).unwrap() {
        out.push(serde_json::from_slice(&body).unwrap());
    }
    out
}

fn session(msgs: &[Value]) -> (Vec<Value>, bool) {
    let input = frame(msgs);
    let mut output = Vec::new();
    let clean = run(&mut input.as_slice(), &mut output, &[&Stub]).unwrap();
    (unframe(&output), clean)
}

const URI: &str = "file:///tmp/t.antt";

#[test]
fn framing_round_trips_and_skips_other_headers() {
    let m = json!({"jsonrpc": "2.0", "method": "x", "params": {"s": "ünïcødé ⟨i⟩"}});
    let mut bytes = b"Content-Type: application/vscode-jsonrpc; charset=utf-8\r\n".to_vec();
    bytes.extend(frame(std::slice::from_ref(&m))); // Content-Type first, then the framed message's own headers
    // (the frame starts with Content-Length, so the combined header block has both fields)
    let got = unframe(&bytes);
    assert_eq!(got, vec![m]);
    assert!(read_message(&mut &b""[..]).unwrap().is_none());
    assert!(read_message(&mut &b"Content-Length: nope\r\n\r\n"[..]).is_err());
}

#[test]
fn framing_rejects_an_overlong_header_line_and_a_duplicate_content_length() {
    // A header line far past the 8 KiB bound is an error, not an allocation: before this
    // bound, such a line was read whole before `Content-Length` was ever checked.
    let long = format!("X-Pad: {}\r\n\r\n", "a".repeat(9000));
    assert!(read_message(&mut long.as_bytes()).is_err());
    // The same with no newline at all (the input ends inside the line).
    let unterminated = "a".repeat(9000);
    assert!(read_message(&mut unterminated.as_bytes()).is_err());
    // A line exactly at the bound (8192 bytes including the CRLF) is still accepted.
    let at_limit = format!(
        "X-Pad: {}\r\nContent-Length: 2\r\n\r\n{{}}",
        "a".repeat(8192 - "X-Pad: ".len() - 2)
    );
    assert_eq!(
        read_message(&mut at_limit.as_bytes()).unwrap(),
        Some(b"{}".to_vec())
    );
    // One byte past it is not.
    let past_limit = format!(
        "X-Pad: {}\r\nContent-Length: 2\r\n\r\n{{}}",
        "a".repeat(8193 - "X-Pad: ".len() - 2)
    );
    assert!(read_message(&mut past_limit.as_bytes()).is_err());
    // Two Content-Length headers, even agreeing ones, leave the body length ambiguous.
    assert!(read_message(&mut &b"Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}"[..]).is_err());
    assert!(read_message(&mut &b"Content-Length: 2\r\ncontent-length: 99\r\n\r\n{}"[..]).is_err());
}

#[test]
fn positions_convert_both_ways_in_utf16_units() {
    let text = "ab\nλ x. 𝕀y\n";
    let idx = LineIndex::new(text);
    // '𝕀' is 4 bytes and 2 UTF-16 units; 'λ' 2 bytes, 1 unit
    let y = text.find('y').unwrap();
    assert_eq!(idx.position(y), (1, 7));
    assert_eq!(idx.offset(1, 7), y);
    assert_eq!(idx.offset(1, 99), text.len() - 1); // clamped to the line's end (before \n)
    assert_eq!(idx.offset(9, 0), text.len());
    assert_eq!(idx.position(0), (0, 0));
    assert_eq!(idx.line_span(1), (3, text.len() - 1));
}

#[test]
fn editor_ranges_follow_mixed_line_endings() {
    let (out, clean) = session(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": URI, "languageId": "antt", "version": 1, "text": "def\r\nλ\rbad use\n"}}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "textDocument/definition", "params": {
            "textDocument": {"uri": URI}, "position": {"line": 2, "character": 4}}}),
        json!({"jsonrpc": "2.0", "id": 3, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ]);
    assert!(clean);
    let published = out
        .iter()
        .find(|m| m["method"] == "textDocument/publishDiagnostics")
        .expect("didOpen publishes");
    assert_eq!(
        published["params"]["diagnostics"][0]["range"],
        json!({"start": {"line": 2, "character": 0}, "end": {"line": 2, "character": 3}})
    );
    let answer = out.iter().find(|m| m["id"] == 2).unwrap();
    assert_eq!(
        answer["result"][0]["range"],
        json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 3}})
    );
}

#[test]
fn long_lines_match_a_utf16_walk_in_both_directions() {
    let long = "λ𝕀x".repeat(600);
    let text = format!("{long}\r\n\nshort\n{long}𝕀");
    let idx = LineIndex::new(&text);
    let (mut line, mut col) = (0, 0);
    for (at, c) in text.char_indices() {
        let within_crlf = c == '\n' && text.as_bytes()[..at].ends_with(b"\r");
        for byte in at..at + c.len_utf8() {
            assert_eq!(idx.position(byte), (line, col - u32::from(within_crlf)));
        }
        let line_end = at - usize::from(within_crlf);
        assert_eq!(idx.offset(line, col), line_end);
        if c.len_utf16() == 2 {
            assert_eq!(idx.offset(line, col + 1), at + c.len_utf8());
        }
        if c == '\n' {
            assert_eq!(idx.offset(line, u32::MAX), line_end);
            line += 1;
            col = 0;
        } else {
            col += c.len_utf16() as u32;
        }
    }
    assert_eq!(idx.position(usize::MAX), (line, col));
    assert_eq!(idx.offset(line, u32::MAX), text.len());
}

#[test]
fn positions_follow_the_replacement_text() {
    let mut server = Server::new(&[&Stub]);
    let uri = "file:///t.antt";
    server.handle(json!({"method":"initialize","id":1}));
    let first = format!("{}use", " ".repeat(3000));
    server.handle(json!({"method":"textDocument/didOpen",
        "params":{"textDocument":{"uri":uri,"text":first}}}));
    let hover = |line, character| {
        json!({"method":"textDocument/hover","id":2,
        "params":{"textDocument":{"uri":uri},"position":{"line":line,"character":character}}})
    };
    let first = server.handle(hover(0, 3001));
    assert_eq!(first[0]["result"]["range"]["start"]["character"], 3000);
    let next = format!("a\n{} use", "𝕀".repeat(600));
    server.handle(json!({"method":"textDocument/didChange",
        "params":{"textDocument":{"uri":uri},"contentChanges":[{"text":next}]}}));
    let changed = server.handle(hover(1, 1202));
    assert_eq!(
        changed[0]["result"]["range"]["start"],
        json!({"line":1,"character":1201})
    );
}

/// A name declared in a text that is compiled into the front end: the command line says where in that
/// text, and the server, which has no file to send an editor to, answers as for a name with no place.
#[test]
fn a_built_in_names_place_is_for_the_command_line_alone() {
    fn lc(text: &str) -> Box<dyn Fn(usize) -> crate::info::Pos + '_> {
        Box::new(move |off| {
            let line = text[..off].matches('\n').count() + 1;
            (
                line,
                text[..off].rsplit('\n').next().unwrap().chars().count() + 1,
            )
        })
    }
    let i = crate::info::info(&[&Stub], "/t.antt", "given", 0, &lc).expect("handled");
    assert_eq!(
        i.json()["definitions"],
        json!([{"file": "prelude:Stub.antt", "in": "prelude", "name": "Stub.antt", "line": 2, "column": 5, "end_column": 10}])
    );
    assert!(
        i.render()
            .contains("  defined at:  prelude:Stub.antt:2:5\n")
    );
    let (out, _) = session(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": URI, "languageId": "antt", "version": 1, "text": "given"}}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "textDocument/definition",
               "params": {"textDocument": {"uri": URI}, "position": {"line": 0, "character": 1}}}),
        json!({"jsonrpc": "2.0", "id": 3, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ]);
    let answer = out.iter().find(|m| m["id"] == 2).expect("a response");
    assert_eq!(answer["result"], Value::Null, "{answer}");
    // an item of a module that a host built has no place in any text: it is given by its module and its whole name
    let i = crate::info::info(&[&Stub], "/t.antt", "made", 0, &lc).expect("handled");
    assert_eq!(
        i.json()["definitions"],
        json!([{"file": "built:Stub.M", "in": "built", "name": "Stub.M", "line": null, "column": null, "end_column": null, "item": "Stub.M.made"}])
    );
    assert!(
        i.render()
            .contains("  defined at:  Stub.M.made, in the built module Stub.M\n")
    );
    // (the module as a whole has no such key)
    let i = crate::info::info(&[&Stub], "/t.antt", "maker", 0, &lc).expect("handled");
    assert_eq!(
        i.json()["definitions"],
        json!([{"file": "built:Stub.M", "in": "built", "name": "Stub.M", "line": null, "column": null, "end_column": null}])
    );
    assert!(
        i.render()
            .contains("  defined at:  the built module Stub.M\n")
    );
}

/// A diagnostic that speaks of no place has no `relatedInformation` key at all.
#[test]
fn a_diagnostic_without_places_has_no_related_information() {
    let (out, _) = session(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": URI, "languageId": "antt", "version": 1, "text": "use bad"}}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ]);
    let published = out
        .iter()
        .find(|m| m["method"] == "textDocument/publishDiagnostics")
        .expect("didOpen publishes");
    let d = &published["params"]["diagnostics"][0];
    assert_eq!(d["code"], "Stub");
    assert!(d.get("relatedInformation").is_none(), "{d}");
}

/// What the front end caught and went on from is shown in the editor: a warning for each, at the top of the document. (The server
/// published the front end's diagnostics alone, so a person at an editor saw nothing of it.)
#[test]
fn what_the_front_end_caught_is_a_diagnostic() {
    let published = |text: &str| -> Vec<Value> {
        let (out, _) = session(&[
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}}),
            json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
                "textDocument": {"uri": URI, "languageId": "antt", "version": 1, "text": text}}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}),
            json!({"jsonrpc": "2.0", "method": "exit"}),
        ]);
        let published = (out.iter())
            .find(|m| m["method"] == "textDocument/publishDiagnostics")
            .expect("didOpen publishes");
        (published["params"]["diagnostics"].as_array())
            .expect("an array")
            .clone()
    };
    assert_eq!(published("def"), Vec::<Value>::new());
    let told = published("def\nbad caught caught");
    let codes: Vec<&Value> = told.iter().map(|d| &d["code"]).collect();
    assert_eq!(codes, ["Stub", "Caught", "Caught"]);
    for d in &told[1..] {
        assert_eq!(d["severity"], 2, "{d}");
        assert_eq!(
            d["range"]["start"],
            json!({"line": 0, "character": 0}),
            "{d}"
        );
        let said = d["message"].as_str().expect("words");
        assert!(
            said.contains("a bug in the tool, not a mistake in your source"),
            "{said}"
        );
        assert!(
            said.ends_with("In `f` of module `Stub.M`, during `recording`: an invariant broke"),
            "{said}"
        );
    }
}

/// A panic while a message is handled costs that message alone. A request is answered with an error. A notification has nothing to
/// answer, so the editor is asked to show the words. (They went to standard error alone.)
#[test]
fn a_panic_while_a_notification_is_handled_is_shown() {
    let (out, clean) = session(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": URI, "languageId": "antt", "version": 1, "text": "explode"}}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ]);
    let shown = (out.iter())
        .find(|m| m["method"] == "window/showMessage")
        .expect("the editor is told");
    assert_eq!(shown["params"]["type"], 1, "{shown}");
    let said = shown["params"]["message"].as_str().expect("words");
    assert!(
        said.starts_with("antt lsp: internal error: the stub exploded"),
        "{said}"
    );
    // the session goes on
    assert!(
        out.iter().any(|m| m["id"] == 2 && m.get("error").is_none()),
        "{out:?}"
    );
    assert!(clean);
}

#[test]
fn a_scripted_session() {
    let text = "def x\nuse bad\n  use";
    let (out, clean) = session(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}}),
        json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": URI, "languageId": "antt", "version": 1, "text": text}}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "textDocument/semanticTokens/full",
               "params": {"textDocument": {"uri": URI}}}),
        json!({"jsonrpc": "2.0", "id": 3, "method": "textDocument/hover",
               "params": {"textDocument": {"uri": URI}, "position": {"line": 1, "character": 1}}}),
        json!({"jsonrpc": "2.0", "id": 4, "method": "textDocument/definition",
               "params": {"textDocument": {"uri": URI}, "position": {"line": 2, "character": 3}}}),
        json!({"jsonrpc": "2.0", "id": 5, "method": "textDocument/nope", "params": {}}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didChange", "params": {
            "textDocument": {"uri": URI, "version": 2}, "contentChanges": [{"text": "def only"}]}}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didClose",
               "params": {"textDocument": {"uri": URI}}}),
        json!({"jsonrpc": "2.0", "id": 6, "method": "shutdown"}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ]);
    assert!(clean, "shutdown before exit");
    let by_id = |id: i64| {
        out.iter()
            .find(|m| m["id"] == id)
            .expect("a response per request")
    };
    // initialize: the capabilities the extension relies on
    let caps = &by_id(1)["result"]["capabilities"];
    assert_eq!(caps["hoverProvider"], true);
    assert_eq!(caps["definitionProvider"], true);
    assert_eq!(caps["textDocumentSync"]["change"], 1);
    assert_eq!(caps["textDocumentSync"]["save"], true);
    let legend = caps["semanticTokensProvider"]["legend"]["tokenTypes"]
        .as_array()
        .unwrap();
    assert_eq!(legend.len(), TokenKind::ALL.len());
    assert_eq!(legend[TokenKind::Definition.index() as usize], "function");
    assert_eq!(legend[TokenKind::Ruleset.index() as usize], "macro");
    // didOpen published one diagnostic at "bad" (line 1, cols 4–7)
    let diags: Vec<&Value> = out
        .iter()
        .filter(|m| m["method"] == "textDocument/publishDiagnostics")
        .collect();
    assert_eq!(diags.len(), 3, "open, change, close each publish");
    assert_eq!(
        diags[0]["params"]["diagnostics"][0]["range"],
        json!({"start": {"line": 1, "character": 4}, "end": {"line": 1, "character": 7}})
    );
    assert_eq!(diags[0]["params"]["diagnostics"][0]["code"], "Stub");
    // (the places a diagnostic speaks of travel as LSP's relatedInformation, in this document)
    assert_eq!(
        diags[0]["params"]["diagnostics"][0]["relatedInformation"],
        json!([{
            "location": {"uri": URI, "range":
                {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 3}}},
            "message": "a def",
        }])
    );
    assert_eq!(
        diags[1]["params"]["diagnostics"],
        json!([]),
        "after the change: no bad word"
    );
    assert_eq!(
        diags[2]["params"]["diagnostics"],
        json!([]),
        "closing clears"
    );
    // tokens: def(0:0,3) x(0:4,1) use(1:0,3) bad(1:4,3) use(2:2,3), relative encoding
    let def = TokenKind::Definition.index();
    let var = TokenKind::Variable.index();
    assert_eq!(
        by_id(2)["result"]["data"],
        json!([
            0, 0, 3, def, 0, 0, 4, 1, var, 0, 1, 0, 3, var, 0, 0, 4, 3, var, 0, 1, 2, 3, var, 0
        ])
    );
    // hover on "use" (line 1): markdown with the declared type, and the word's range
    let h = &by_id(3)["result"];
    assert!(
        h["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("use : Word")
    );
    assert_eq!(h["range"]["start"], json!({"line": 1, "character": 0}));
    // definition from the second "use" lands on "def": a one-element Location[]
    assert_eq!(
        by_id(4)["result"],
        json!([{"uri": URI, "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 3}}}])
    );
    // unknown method
    assert_eq!(by_id(5)["error"]["code"], -32601);
    assert_eq!(by_id(6)["result"], Value::Null);
}

/// A server over the stub that checks the read files no more often than `every`; a fresh temporary
/// directory (named after `name`) holding `A.antt`, `B.antt` and `C.antt`, each containing "one";
/// and the text of a document, already opened, that has one diagnostic of its own, imports A, and
/// reaches B and C through other modules.
fn importing_session(
    name: &str,
    every: std::time::Duration,
) -> (Server<'static>, std::path::PathBuf, String) {
    // (leaked: the server borrows its front ends for as long as it lives)
    let front_ends: &'static [&'static dyn FrontEnd] =
        Box::leak(Box::new([&Stub as &dyn FrontEnd]));
    let dir = std::env::temp_dir().join(format!("antt-lsp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["A", "B", "C", "project"] {
        std::fs::write(dir.join(format!("{f}.antt")), "one").unwrap();
    }
    let at = |f: &str| dir.join(format!("{f}.antt")).display().to_string();
    let text = format!(
        "def bad\nreads {}\nreaches {}\nreaches {}\ngoverned {}\n",
        at("A"),
        at("B"),
        at("C"),
        at("project")
    );
    let mut server = Server::new(front_ends).looking_every(every);
    server.handle(
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}}),
    );
    let opened = server.handle(
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
        "textDocument": {"uri": URI, "languageId": "antt", "version": 1, "text": text}}}),
    );
    assert_eq!(opened.len(), 1, "the open publishes once: {opened:?}");
    let own = &opened[0]["params"]["diagnostics"];
    assert_eq!(
        (own.as_array().map(Vec::len), &own[0]["code"]),
        (Some(1), &json!("Stub")),
        "the text's one diagnostic of its own: {opened:?}"
    );
    (server, dir, text)
}

fn hover_request() -> Value {
    json!({"jsonrpc": "2.0", "id": 2, "method": "textDocument/hover",
        "params": {"textDocument": {"uri": URI}, "position": {"line": 0, "character": 1}}})
}

#[test]
fn hover_uses_the_first_format_the_client_and_server_share() {
    let plain = json!({"kind": "plaintext",
        "value": "detail : Word\n\nat this use:\nA → B\n\ncontext:\nx : A\ny : B\n\nA short note."});
    let md = json!({"kind": "markdown", "value": concat!(
        "```antt\ndetail : Word\n```\n\nat this use:\n```antt\nA → B\n```",
        "\n\ncontext:\n```antt\nx : A\ny : B\n```\n\nA short note."
    )});
    for (hover, expected) in [
        (json!({"contentFormat": ["plaintext"]}), &plain),
        (json!({"contentFormat": ["plaintext", "markdown"]}), &plain),
        (json!({"contentFormat": ["markdown", "plaintext"]}), &md),
        (json!({"contentFormat": ["other", "plaintext"]}), &plain),
        (json!({"contentFormat": ["other"]}), &md),
        (json!({"contentFormat": []}), &md),
        (json!({}), &md),
    ] {
        let (out, _) = session(&[
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "capabilities": {"textDocument": {"hover": hover}}}}),
            json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
                "textDocument": {"uri": URI, "languageId": "antt", "version": 1, "text": "detail"}}}),
            hover_request(),
        ]);
        let reply = out.iter().find(|m| m["id"] == 2).expect("a hover response");
        assert_eq!(&reply["result"]["contents"], expected, "{hover}");
    }
}

#[test]
fn a_position_that_the_text_does_not_have_has_no_answer() {
    let mut server = Server::new(&[&Stub]);
    server.handle(
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}}),
    );
    // (the text ends in the word, so an offset clamped to its end would still find it)
    server.handle(
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
        "textDocument": {"uri": URI, "languageId": "antt", "version": 1, "text": "def\nuse"}}}),
    );
    let mut ask = |method: &str, line: u64, character: u64| {
        let out = server.handle(json!({"jsonrpc": "2.0", "id": 2, "method": method,
            "params": {"textDocument": {"uri": URI}, "position": {"line": line, "character": character}}}));
        let answer = out.into_iter().find(|m| m["id"] == 2).expect("an answer");
        assert!(answer.get("error").is_none(), "{answer}");
        answer["result"].clone()
    };
    let past = 1 << 32;
    for method in ["textDocument/hover", "textDocument/definition"] {
        assert_ne!(ask(method, 1, 1), Value::Null, "{method} on the word");
        // the protocol takes a character past the line's end as that end
        assert_eq!(ask(method, 1, 99), ask(method, 1, 3), "{method}");
        for (line, character) in [(past + 1, 1), (1, past + 1), (2, 0), (2, 1)] {
            let answer = ask(method, line, character);
            assert_eq!(answer, Value::Null, "{method} at {line}:{character}");
        }
    }
}

fn save_notification() -> Value {
    json!({"jsonrpc": "2.0", "method": "textDocument/didSave",
        "params": {"textDocument": {"uri": URI}}})
}

/// The `ImportChanged` entries of the one `publishDiagnostics` among `out`.
fn import_changed(out: &[Value]) -> Vec<Value> {
    entries_coded("ImportChanged", out)
}

/// The entries with the code `code` of the one `publishDiagnostics` among `out`.
fn entries_coded(code: &str, out: &[Value]) -> Vec<Value> {
    let published: Vec<&Value> = (out.iter())
        .filter(|m| m["method"] == "textDocument/publishDiagnostics")
        .collect();
    assert_eq!(published.len(), 1, "one publish: {out:?}");
    (published[0]["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter())
    .filter(|d| d["code"] == code)
    .cloned()
    .collect()
}

#[test]
fn a_project_file_that_has_changed_has_an_entry_of_its_own_until_the_document_is_saved() {
    let (mut server, dir, _) = importing_session("project-file", std::time::Duration::ZERO);
    let project = dir.join("project.antt");
    std::fs::write(&project, "one more line").unwrap();
    let told = server.handle(hover_request());
    let entries = entries_coded("ProjectChanged", &told);
    let [entry] = entries.as_slice() else {
        panic!("one entry for the project file: {told:?}");
    };
    assert_eq!(import_changed(&told), Vec::<Value>::new(), "no import has");
    assert_eq!(entry["severity"], 3, "informational: {entry}");
    assert_eq!(
        entry["range"],
        json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}),
        "at the top of the document, one character wide: {entry}"
    );
    assert_eq!(
        entry["message"].as_str().unwrap(),
        format!(
            "the project file (now {}), or one that it mounts, has changed since this document was analyzed, so the errors, hovers and definitions shown here may be out of date: save the document, even unchanged, to analyze it again",
            project.display()
        )
    );
    let once = server.handle(hover_request());
    assert_eq!(once.len(), 1, "told once, not at every message: {once:?}");
    std::fs::remove_file(&project).unwrap();
    let gone = entries_coded("ProjectChanged", &server.handle(hover_request()));
    assert!(
        (gone[0]["message"].as_str().unwrap())
            .contains("project.antt, no longer on disk) has changed since"),
        "told again, in the new words: {gone:?}"
    );
    let saved = server.handle(save_notification());
    assert_eq!(
        entries_coded("ProjectChanged", &saved),
        Vec::<Value>::new(),
        "the save analyzed the text again, and the entry is gone: {saved:?}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_import_changed_on_disk_is_reported_once_and_withdrawn_when_it_changes_back() {
    let (mut server, dir, _) = importing_session("reported-once", std::time::Duration::ZERO);
    let quiet = server.handle(hover_request());
    assert_eq!(
        quiet.len(),
        1,
        "nothing has changed on disk, only the response: {quiet:?}"
    );
    // (another length, so the stub sees it whatever the grain of the file system's clock)
    std::fs::write(dir.join("A.antt"), "one more line").unwrap();
    let told = server.handle(hover_request());
    assert_eq!(
        told.len(),
        2,
        "the response, then the document's diagnostics again: {told:?}"
    );
    assert_eq!(
        told[1]["params"]["diagnostics"][0]["code"], "Stub",
        "the document's own diagnostic is still there: {told:?}"
    );
    let entries = import_changed(&told);
    let [entry] = entries.as_slice() else {
        panic!("one entry for the one changed file: {entries:?}");
    };
    assert_eq!(entry["severity"], 3, "informational: {entry}");
    assert_eq!(
        entry["range"]["start"],
        json!({"line": 1, "character": 6}),
        "at the import: {entry}"
    );
    let message = entry["message"].as_str().unwrap();
    assert!(
        message.starts_with("module `A` (")
            && message.contains("save the document, even unchanged"),
        "it names the module and says what to do: {message}"
    );
    let once = server.handle(hover_request());
    assert_eq!(
        once.len(),
        1,
        "reported once, not at every message: {once:?}"
    );
    std::fs::write(dir.join("A.antt"), "one").unwrap();
    let withdrawn = server.handle(hover_request());
    assert_eq!(
        import_changed(&withdrawn),
        Vec::<Value>::new(),
        "changed back: the entry goes"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn modules_reached_through_others_share_one_entry_and_a_vanished_file_is_said_to_be_gone() {
    let (mut server, dir, _) = importing_session("through-others", std::time::Duration::ZERO);
    std::fs::write(dir.join("B.antt"), "one more line").unwrap();
    std::fs::remove_file(dir.join("C.antt")).unwrap();
    let told = server.handle(hover_request());
    let entries = import_changed(&told);
    let [entry] = entries.as_slice() else {
        panic!("one entry for both: {entries:?}");
    };
    assert_eq!(
        entry["range"],
        json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}),
        "at the top of the document, one character wide: {entry}"
    );
    let message = entry["message"].as_str().unwrap();
    assert!(
        message.starts_with("modules that this document depends on, `B` (")
            && message.contains("`C` (")
            && message.contains("C.antt, no longer on disk), have changed on disk"),
        "it names both and says which is gone: {message}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_save_of_an_unedited_document_analyses_it_again_and_the_save_of_an_edited_one_does_not() {
    let (mut server, dir, text) = importing_session("save-reloads", std::time::Duration::ZERO);
    std::fs::write(dir.join("A.antt"), "one more line").unwrap();
    let out = server.handle(hover_request());
    assert_eq!(
        import_changed(&out).len(),
        1,
        "the changed import is reported before the save: {out:?}"
    );
    let saved = server.handle(save_notification());
    assert_eq!(
        import_changed(&saved),
        Vec::<Value>::new(),
        "the save analyzed the same text again, and the entry is gone: {saved:?}"
    );
    let again = server.handle(save_notification());
    assert_eq!(
        again.len(),
        1,
        "every save of an unedited document analyzes it: {again:?}"
    );
    // an edit is analyzed when it arrives, so the save that follows it is not
    let edited = format!("{text}def y\n");
    let changed = server.handle(
        json!({"jsonrpc": "2.0", "method": "textDocument/didChange", "params": {
        "textDocument": {"uri": URI, "version": 2}, "contentChanges": [{"text": edited}]}}),
    );
    assert_eq!(changed.len(), 1, "the edit is analyzed: {changed:?}");
    let dropped = server.handle(save_notification());
    assert_eq!(
        dropped,
        Vec::<Value>::new(),
        "the save of the edited text does nothing"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_save_of_an_edited_document_analyses_it_again_only_if_a_file_it_read_has_changed() {
    let (mut server, dir, text) = importing_session("edited-save", std::time::Duration::ZERO);
    let edited = format!("{text}def y\n");
    server.handle(
        json!({"jsonrpc": "2.0", "method": "textDocument/didChange", "params": {
        "textDocument": {"uri": URI, "version": 2}, "contentChanges": [{"text": edited}]}}),
    );
    std::fs::write(dir.join("A.antt"), "one more line").unwrap();
    let out = server.handle(hover_request());
    assert_eq!(
        import_changed(&out).len(),
        1,
        "the changed import is reported before the save: {out:?}"
    );
    let saved = server.handle(save_notification());
    assert_eq!(
        import_changed(&saved),
        Vec::<Value>::new(),
        "the one save analyzes the edited text again, and the entry is gone: {saved:?}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_files_are_checked_no_more_often_than_asked_except_after_a_save() {
    let hour = std::time::Duration::from_secs(3600);
    let (mut server, dir, _) = importing_session("interval", hour);
    // another document, with an edit of its own
    const OTHER: &str = "file:///tmp/other.antt";
    server.handle(
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
        "textDocument": {"uri": OTHER, "languageId": "antt", "version": 1, "text": "def z"}}}),
    );
    server.handle(
        json!({"jsonrpc": "2.0", "method": "textDocument/didChange", "params": {
        "textDocument": {"uri": OTHER, "version": 2}, "contentChanges": [{"text": "def zz"}]}}),
    );
    std::fs::write(dir.join("A.antt"), "one more line").unwrap();
    let unseen = server.handle(hover_request());
    assert_eq!(
        unseen.len(),
        1,
        "within the interval nothing is looked at: {unseen:?}"
    );
    // the save of the other, edited, document analyzes nothing, and still makes the server look
    let seen = server.handle(json!({"jsonrpc": "2.0", "method": "textDocument/didSave",
        "params": {"textDocument": {"uri": OTHER}}}));
    let entries = import_changed(&seen);
    assert_eq!(entries.len(), 1, "a save is followed by a look: {seen:?}");
    assert_eq!(
        seen[0]["params"]["uri"], URI,
        "the importing document is the one told: {seen:?}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn formatting_replaces_the_whole_document_or_does_nothing() {
    let fmt = |id: i64, uri: &str| {
        json!({"jsonrpc": "2.0", "id": id, "method": "textDocument/formatting",
        "params": {"textDocument": {"uri": uri}, "options": {"tabSize": 8, "insertSpaces": true}}})
    };
    let open = |uri: &str, text: &str| {
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
        "textDocument": {"uri": uri, "languageId": "antt", "version": 1, "text": text}}})
    };
    let (out, _) = session(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
        open(URI, "def x  \nuse\n"),
        fmt(2, URI),
        open("file:///tmp/canonical.antt", "def x\n"),
        fmt(3, "file:///tmp/canonical.antt"),
        open("file:///tmp/broken.antt", "def\tx\n"),
        fmt(4, "file:///tmp/broken.antt"),
        open("file:///tmp/notes.txt", "def x  \n"),
        fmt(5, "file:///tmp/notes.txt"),
        fmt(6, "file:///tmp/never-opened.antt"),
        open("file:///tmp/refused.antt", "def x?\n"),
        fmt(7, "file:///tmp/refused.antt"),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ]);
    let by_id = |id: i64| {
        out.iter()
            .find(|m| m["id"] == id)
            .expect("a response per request")
    };
    assert_eq!(
        by_id(1)["result"]["capabilities"]["documentFormattingProvider"],
        true
    );
    // one edit over the whole text (two lines and the final line break: 0:0 to 2:0), options ignored
    assert_eq!(
        by_id(2)["result"],
        json!([{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 2, "character": 0}},
                "newText": "def x\nuse\n"}])
    );
    // already canonical: no edits; does not parse, or no front end: null; not open: an error
    assert_eq!(by_id(3)["result"], json!([]));
    assert_eq!(by_id(4)["result"], Value::Null);
    assert_eq!(by_id(5)["result"], Value::Null);
    assert_eq!(by_id(6)["error"]["code"], -32600);
    assert_eq!(
        by_id(7)["error"],
        json!({"code": -32803, "message": "not formatted: it asks"})
    );
}

#[test]
fn requests_before_initialize_and_on_unknown_documents() {
    let (out, clean) = session(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "textDocument/hover",
               "params": {"textDocument": {"uri": URI}, "position": {"line": 0, "character": 0}}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {}}),
        json!({"jsonrpc": "2.0", "id": 3, "method": "textDocument/hover",
               "params": {"textDocument": {"uri": URI}, "position": {"line": 0, "character": 0}}}),
        // a file no front end handles: opened, no diagnostics, empty tokens, hover is an error
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": "file:///tmp/notes.txt", "languageId": "text", "version": 1, "text": "def"}}}),
        json!({"jsonrpc": "2.0", "id": 4, "method": "textDocument/semanticTokens/full",
               "params": {"textDocument": {"uri": "file:///tmp/notes.txt"}}}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ]);
    assert!(!clean, "exit without shutdown");
    assert_eq!(out[0]["error"]["code"], -32002);
    assert!(out[1]["result"]["capabilities"].is_object());
    assert_eq!(
        out[2]["error"]["code"], -32600,
        "hover on a document that was never opened"
    );
    assert_eq!(out[3]["result"]["data"], json!([]));
    assert_eq!(out.len(), 4, "the unhandled didOpen published nothing");
}

#[test]
fn semantic_tokens_rejects_unknown_document() {
    let (out, _) = session(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "textDocument/semanticTokens/full",
               "params": {"textDocument": {"uri": URI}}}),
    ]);
    assert_eq!(out[1]["error"]["code"], -32600);
    assert_eq!(
        out[1]["error"]["message"],
        json!(format!("{URI} is not open"))
    );
}

#[test]
fn multi_line_tokens_are_split_per_line() {
    struct Block;
    struct BlockA(usize);
    impl FrontEnd for Block {
        fn name(&self) -> &str {
            "block"
        }
        fn handles(&self, _: &str, _: &str) -> bool {
            true
        }
        fn analyze(&self, _: &str, text: &str) -> Box<dyn Analysis> {
            Box::new(BlockA(text.len()))
        }
    }
    impl Analysis for BlockA {
        fn diagnostics(&self) -> Vec<Diagnostic> {
            Vec::new()
        }
        fn tokens(&self) -> Vec<Token> {
            vec![Token {
                span: Span::new(0, self.0),
                kind: TokenKind::Comment,
            }]
        }
        fn definition(&self, _: u32) -> Vec<DefSite> {
            Vec::new()
        }
        fn hover(&self, _: u32) -> Option<Hover> {
            None
        }
    }
    let input = frame(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": URI, "languageId": "antt", "version": 1, "text": "{- ab\n\ncd -}"}}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "textDocument/semanticTokens/full",
               "params": {"textDocument": {"uri": URI}}}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ]);
    let mut output = Vec::new();
    run(&mut input.as_slice(), &mut output, &[&Block]).unwrap();
    let out = unframe(&output);
    let c = TokenKind::Comment.index();
    // line 0: "{- ab" (5), line 1 empty (skipped), line 2: "cd -}" (5)
    assert_eq!(
        out.iter().find(|m| m["id"] == 2).unwrap()["result"]["data"],
        json!([0, 0, 5, c, 0, 2, 0, 5, c, 0])
    );
}

/// A front end that answers on one line alone is asked again for another line, once.
#[test]
fn a_place_far_from_the_edit_is_analyzed_when_it_is_asked_about() {
    #[derive(Default)]
    struct Lines(std::cell::RefCell<Vec<(u32, bool)>>);
    struct Near(u32);
    impl FrontEnd for Lines {
        fn name(&self) -> &str {
            "lines"
        }
        fn handles(&self, _: &str, _: &str) -> bool {
            true
        }
        fn analyze(&self, _: &str, _: &str) -> Box<dyn Analysis> {
            unreachable!("the server says where it asks")
        }
        fn analyze_near(&self, _: &str, _: &str, at: u32, asked: bool) -> Box<dyn Analysis> {
            self.0.borrow_mut().push((at, asked));
            Box::new(Near(at / 3))
        }
    }
    impl Analysis for Near {
        fn diagnostics(&self) -> Vec<Diagnostic> {
            Vec::new()
        }
        fn tokens(&self) -> Vec<Token> {
            Vec::new()
        }
        fn definition(&self, at: u32) -> Vec<DefSite> {
            assert!(self.answers_at(at));
            Vec::new()
        }
        fn hover(&self, at: u32) -> Option<Hover> {
            assert!(self.answers_at(at));
            None
        }
        fn answers_at(&self, at: u32) -> bool {
            at / 3 == self.0
        }
    }
    let ask = |what: &str, line: u32| {
        json!({"jsonrpc": "2.0", "id": 2, "method": format!("textDocument/{what}"),
            "params": {"textDocument": {"uri": URI}, "position": {"line": line, "character": 1}}})
    };
    let input = frame(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": URI, "languageId": "antt", "version": 1, "text": "aa\nbb\ncc\n"}}}),
        ask("hover", 0),
        ask("hover", 2),
        ask("definition", 2),
        json!({"jsonrpc": "2.0", "method": "textDocument/didChange", "params": {
            "textDocument": {"uri": URI, "version": 2}, "contentChanges": [{"text": "aa\nbd\ncc\n"}]}}),
        ask("hover", 1),
        ask("hover", 2),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ]);
    let lines = Lines::default();
    run(&mut input.as_slice(), &mut Vec::new(), &[&lines]).unwrap();
    let asked = [(0, false), (7, true), (4, false), (7, true)];
    assert_eq!(*lines.0.borrow(), asked);
}

#[test]
fn a_position_past_a_crlf_lines_end_clamps_before_the_break() {
    struct EndOfFirstLine;
    struct AtTheEnd;
    impl FrontEnd for EndOfFirstLine {
        fn name(&self) -> &str {
            "line-end"
        }
        fn handles(&self, _: &str, _: &str) -> bool {
            true
        }
        fn analyze(&self, _: &str, _: &str) -> Box<dyn Analysis> {
            Box::new(AtTheEnd)
        }
    }
    impl Analysis for AtTheEnd {
        fn diagnostics(&self) -> Vec<Diagnostic> {
            Vec::new()
        }
        fn tokens(&self) -> Vec<Token> {
            Vec::new()
        }
        fn definition(&self, at: u32) -> Vec<DefSite> {
            // "ab" is 0..2 and its CRLF starts at 2
            (at == 2)
                .then(|| DefSite::ThisFile(Span::new(0, 2)))
                .into_iter()
                .collect()
        }
        fn hover(&self, _: u32) -> Option<Hover> {
            None
        }
    }
    let input = frame(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": URI, "languageId": "antt", "version": 1, "text": "ab\r\ncd"}}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "textDocument/definition",
               "params": {"textDocument": {"uri": URI}, "position": {"line": 0, "character": 99}}}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ]);
    let mut output = Vec::new();
    run(&mut input.as_slice(), &mut output, &[&EndOfFirstLine]).unwrap();
    let out = unframe(&output);
    let answer = out.iter().find(|m| m["id"] == 2).unwrap();
    assert!(
        answer["result"].is_array(),
        "a column past a CRLF line's end is the end: {answer}"
    );
}

#[test]
fn lifecycle_after_shutdown_and_crlf_lines() {
    let (out, clean) = session(&[
        // dropped: a notification before initialize
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": URI, "languageId": "antt", "version": 1, "text": "bad"}}}),
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {}}),
        json!({"jsonrpc": "2.0", "id": 3, "method": "shutdown"}),
        // A late notification must not restart analysis or publish diagnostics.
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": URI, "languageId": "antt", "version": 1, "text": "bad"}}}),
        json!({"jsonrpc": "2.0", "id": "four", "method": "textDocument/hover",
               "params": {"textDocument": {"uri": URI}, "position": {"line": 0, "character": 0}}}),
        json!({"jsonrpc": "2.0", "method": "exit"}),
    ]);
    assert!(clean);
    assert_eq!(out.len(), 4, "unexpected diagnostics: {out:?}");
    assert!(out[0]["result"]["capabilities"].is_object());
    assert_eq!(out[1]["error"]["code"], -32600, "second initialize");
    assert_eq!(out[2]["result"], Value::Null);
    assert_eq!(out[3]["id"], "four");
    assert_eq!(out[3]["error"]["code"], -32600, "request after shutdown");
    // CRLF: the carriage return belongs to the line break
    let idx = LineIndex::new("ab\r\ncd");
    assert_eq!(idx.line_span(0), (0, 2));
    assert_eq!(idx.line_span(1), (4, 6));
}

/// A text that is cut says so beside it for a program, in the JSON, and after it for a person, in `antt info`'s
/// text form and in the editor's hover.
#[test]
fn a_cut_text_says_so_beside_it_for_a_program_and_after_it_for_a_person() {
    let text = "longish";
    fn lc(_: &str) -> Box<dyn Fn(usize) -> crate::info::Pos + '_> {
        Box::new(|off| (1, off + 1))
    }
    let i = crate::info::info(&[&Stub], "/t.antt", text, 0, &lc).expect("handled");
    let hover = &i.json()["hover"];
    assert_eq!(
        (&hover["declared"], &hover["cut"]),
        (
            &json!("longish : Word"),
            &json!({"declared": "display", "instantiated": null})
        )
    );
    for (word, by) in [("longt", "type"), ("longa", "answer"), ("longc", "caller")] {
        let i = crate::info::info(&[&Stub], "/t.antt", word, 0, &lc).expect("handled");
        assert_eq!(i.json()["hover"]["cut"]["declared"], by);
    }
    let marked = format!("longish : Word{}", antt_ide::CUT_MARKER);
    assert!(i.render().contains(&marked), "{}", i.render());
    let (out, _) = session(&[
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}}),
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
            "textDocument": {"uri": URI, "languageId": "antt", "version": 1, "text": text}}}),
        hover_request(),
    ]);
    let shown = (out.iter().find(|m| m["id"] == 2)).expect("the hover's answer");
    let shown = shown["result"]["contents"]["value"].as_str().expect("text");
    assert!(shown.contains(&marked), "{shown}");
}

/// What the front end caught ([`Analysis::caught`]) stands in both forms for a program, always, and in the text where there is any.
#[test]
fn what_the_front_end_caught_is_told_by_info_and_tokens() {
    fn lc(text: &str) -> Box<dyn Fn(usize) -> crate::info::Pos + '_> {
        Box::new(move |off| (1, text[..off].chars().count() + 1))
    }
    let tokens = |text: &str| -> serde_json::Value {
        let mut out = Vec::new();
        (crate::info::write_tokens(&[&Stub], "/t.antt", text, &lc, &mut out).expect("handled"))
            .expect("written");
        serde_json::from_slice(&out).expect("JSON")
    };
    let info = |text: &str| crate::info::info(&[&Stub], "/t.antt", text, 0, &lc).expect("handled");
    let none = serde_json::json!([]);
    assert_eq!(
        (&info("def").json()["caught"], &tokens("def")["caught"]),
        (&none, &none)
    );
    assert!(
        !info("def").render().contains("internal checks"),
        "{}",
        info("def").render()
    );
    let one = serde_json::json!([{"module": "Stub.M", "declaration": "f", "during": "recording", "what": "an invariant broke"}]);
    let i = info("def caught");
    assert_eq!(
        (&i.json()["caught"], &tokens("def caught")["caught"]),
        (&one, &one)
    );
    let said = i.render();
    assert!(
        said.ends_with(
            "/t.antt: internal checks of the tool failed while this file was analyzed, 1 time(s), and the analysis went on: some of its answers may be missing. That is a bug in the tool, not a mistake in your source. Please report the lines below, with the file, to the tool's owners.\n/t.antt:   in `f` of module `Stub.M` (recording): an invariant broke\n"
        ),
        "{said}"
    );
}

#[test]
fn info_renders_the_same_answers_for_the_command_line() {
    let text = "def x\nuse bad";
    fn lc(text: &str) -> Box<dyn Fn(usize) -> crate::info::Pos + '_> {
        Box::new(move |off| {
            let line = text[..off].matches('\n').count() + 1;
            (
                line,
                text[..off].rsplit('\n').next().unwrap().chars().count() + 1,
            )
        })
    }
    let use_at = text.find("use").unwrap();
    let i = crate::info::info(&[&Stub], "/t.antt", text, use_at, &lc).expect("handled");
    let r = i.render();
    assert!(r.starts_with("/t.antt:2:1: variable `use`\n"), "{r}");
    assert!(r.contains("  type:        use : Word\n"), "{r}");
    assert!(r.contains("  defined at:  /t.antt:1:1\n"), "{r}");
    assert!(r.contains("/t.antt:2:5: Stub: bad word\n"), "{r}");
    assert!(!r.contains("elsewhere in the file"), "{r}");
    let j = i.json();
    assert_eq!(j["token"]["kind"], "variable");
    assert_eq!(
        j["definitions"],
        json!([{"file": "/t.antt", "in": "file", "line": 1, "column": 1, "end_column": 4}])
    );
    assert_eq!(j["diagnostics"][0]["kind"], "Stub");
    assert_eq!(j["diagnostics"][0]["end"], json!({"line": 2, "column": 8}));
    // (the places a diagnostic's message speaks of, with the words the editor shows for each;
    // absent when none)
    assert_eq!(
        j["diagnostics"][0]["related"],
        json!([{"start": {"line": 1, "column": 1}, "end": {"line": 1, "column": 4}, "message": "a def"}])
    );
    let none = crate::info::info(&[&Stub], "/t.antt", "use bad", 0, &lc).unwrap();
    assert_eq!(
        none.json()["diagnostics"],
        json!([{"start": {"line": 1, "column": 5}, "end": {"line": 1, "column": 8},
                "severity": "error", "kind": "Stub", "message": "bad word"}])
    );
    assert_eq!(j["hover"]["declared"], "use : Word");
    // (a name inside the hover's text. It is declared in the stub's "prelude", so `files` holds that text
    // alone, and not /t.antt, which only the token's own definition names.)
    assert_eq!(
        (&j["hover"]["names"], &j["files"], &j["files_in"]),
        (
            &json!({"declared": [[6, 10, 0, 2, 5, 10]], "instantiated": []}),
            &json!(["prelude:Stub.antt"]),
            &json!([{"in": "prelude", "name": "Stub.antt"}])
        )
    );
    assert!(j["refused"].is_null(), "the file was analyzed: {j}");
    // the definition itself: antt's word, not the editor legend's ("function")
    let d = crate::info::info(&[&Stub], "/t.antt", text, 0, &lc).unwrap();
    assert_eq!(d.json()["token"]["kind"], "definition");
    assert!(d.render().starts_with("/t.antt:1:1: definition `def`"));
    // a set of lemmas has no type: the line for what hover shows says so
    let set = crate::info::info(&[&Stub], "/t.antt", "lemmas", 0, &lc).unwrap();
    assert_eq!(set.json()["token"]["kind"], "ruleset");
    let shown = set.render();
    assert!(
        shown.starts_with("/t.antt:1:1: ruleset `lemmas`\n  declared:    lemmas : Word\n"),
        "{shown}"
    );
    // between tokens: no token, maybe no hover; a file no front end reads: None
    let sp = crate::info::info(&[&Stub], "/t.antt", text, 3, &lc).unwrap();
    assert!(sp.place.token.is_none() && sp.render().contains("no token here"));
    assert!(crate::info::info(&[&Stub], "/t.txt", text, 0, &lc).is_none());
    // the whole file: at each token what the question at its first byte answers, and once what
    // belongs to the file
    let whole = |path| {
        let mut written = Vec::new();
        let refused = crate::info::write_tokens(&[&Stub], path, text, &lc, &mut written)?;
        assert_eq!(refused.expect("a vector takes every write"), None);
        Some(serde_json::from_slice::<Value>(&written).expect("JSON"))
    };
    let all = whole("/t.antt").expect("handled");
    let listed = all["tokens"].as_array().expect("a list");
    assert_eq!(listed.len(), 4, "{all}");
    for t in listed {
        let at = t["token"]["span"][0].as_u64().expect("an offset") as usize;
        let mut asked = crate::info::info(&[&Stub], "/t.antt", text, at, &lc)
            .unwrap()
            .json();
        // (every hover of the stub names the one file, so the two lists of files are the same)
        for of_the_file in [
            "version",
            "file",
            "files",
            "files_in",
            "diagnostics",
            "refused",
            "caught",
        ] {
            let here = asked.as_object_mut().unwrap().remove(of_the_file);
            assert_eq!(here.as_ref(), Some(&all[of_the_file]));
        }
        assert_eq!(*t, asked);
    }
    assert!(whole("/t.txt").is_none());
    // a site that ends on a later line than it starts on has no end column
    let wide = crate::info::info(&[&Stub], "/t.antt", "wide", 0, &lc)
        .unwrap()
        .json();
    assert_eq!(
        wide["definitions"],
        json!([{"file": "prelude:Stub.antt", "in": "prelude", "name": "Stub.antt", "line": 1, "column": 4, "end_column": null}])
    );
    assert_eq!(
        wide["hover"]["names"]["declared"],
        json!([[7, 11, 0, 1, 4, null]])
    );
    // from an analysis that is already made: the same bytes
    let (mut asked, mut made) = (Vec::new(), Vec::new());
    let a = Stub.analyze("/t.antt", text);
    let of = crate::info::write_tokens_of(&*a, "/t.antt", text, &lc, &mut made);
    assert_eq!(of.expect("a vector takes every write"), None);
    let _ = crate::info::write_tokens(&[&Stub], "/t.antt", text, &lc, &mut asked);
    assert_eq!(made, asked);
}

/// antt's lines and columns, near enough for the stub's texts.
fn lines_and_columns(text: &str) -> Box<dyn Fn(usize) -> crate::info::Pos + '_> {
    Box::new(move |off| {
        let line = text[..off].matches('\n').count() + 1;
        let column = text[..off].rsplit('\n').next().unwrap().chars().count() + 1;
        (line, column)
    })
}

#[test]
fn diagnostics_share_the_texts_line_map_with_the_answer() {
    use crate::info::{LineCol, info, info_of_a_stretch, write_tokens};

    let text = "def\nuse bad";
    let maps = std::cell::Cell::new(0);
    let count: LineCol<'_> = &|src| {
        if src == text {
            maps.set(maps.get() + 1);
        }
        lines_and_columns(src)
    };
    info(&[&Stub], "/t.antt", text, 4, count).unwrap();
    assert_eq!(maps.replace(0), 1);
    info_of_a_stretch(&[&Stub], "/t.antt", text, (4, 7), count).unwrap();
    assert_eq!(maps.replace(0), 1);
    write_tokens(&[&Stub], "/t.antt", text, count, &mut Vec::new())
        .unwrap()
        .unwrap();
    assert_eq!(maps.get(), 1);
}

/// Each closed set of words that an answer writes has a reader beside its writer: every value's word reads back as that value, no two values
/// share a word, and a word that no answer writes is none.
#[test]
fn each_word_of_an_answer_reads_back_as_what_it_was_written_for() {
    use crate::info::{cut_name, cut_named, kind_name, kind_named, severity_name, severity_named};
    use antt_ide::Cut;
    for kind in TokenKind::ALL {
        assert_eq!(kind_named(kind_name(kind)), Some(kind));
    }
    for by in [Cut::Display, Cut::Type, Cut::Answer, Cut::Caller] {
        assert_eq!(cut_named(cut_name(by)), Some(by));
    }
    for severity in [Severity::Error, Severity::Warning, Severity::Information] {
        assert_eq!(severity_named(severity_name(severity)), Some(severity));
    }
    // (A new bound or severity stops this from compiling. It then goes into the list above, and into its reader's.)
    let _every_value_is_listed = |by: Cut, severity: Severity| match (by, severity) {
        (
            Cut::Display | Cut::Type | Cut::Answer | Cut::Caller,
            Severity::Error | Severity::Warning | Severity::Information,
        ) => (),
    };
    // (the words are antt's, not Rust's and not the editor legend's)
    assert_eq!(kind_named("data-type"), Some(TokenKind::DataType));
    assert_eq!(
        (
            kind_named("DataType"),
            kind_named("function"),
            kind_named("")
        ),
        (None, None, None)
    );
    assert_eq!((cut_named("Display"), cut_named("")), (None, None));
    assert_eq!(
        (
            severity_named("Error"),
            severity_named("hint"),
            severity_named("")
        ),
        (None, None, None)
    );
}

/// What a site lies in is said as data, beside the one string that a person reads: `in`, and the bare `name` of what is no file. What the keys
/// state reads back as the [`crate::info::Home`] that the answer was written from. A file whose path begins `prelude:` is a file.
#[test]
fn a_site_says_what_it_lies_in_and_the_keys_read_back() {
    use crate::info::Home;
    let read = |site: &Value| {
        let (within, file) = (site["in"].as_str()?, site["file"].as_str()?);
        Home::read(within, file, site["name"].as_str()).map(Home::kept)
    };
    for (word, home, file) in [
        ("use", Home::File("/t.antt".to_string()), "/t.antt"),
        ("far", Home::File(FAR.to_string()), FAR),
        ("odd", Home::File(ODD.to_string()), ODD),
        ("sham", Home::File(SHAM.to_string()), SHAM),
        (
            "given",
            Home::Prelude("Stub.antt".to_string()),
            "prelude:Stub.antt",
        ),
        ("made", Home::Built("Stub.M".to_string()), "built:Stub.M"),
    ] {
        let text = format!("{word} def");
        let i = crate::info::info(&[&Stub], "/t.antt", &text, 0, &lines_and_columns).unwrap();
        assert_eq!(i.place.homes, std::slice::from_ref(&home), "{word}");
        assert_eq!(home.lent().file(), file);
        let j = i.json();
        let [site] = j["definitions"].as_array().expect("a list").as_slice() else {
            panic!("one site: {j}")
        };
        assert_eq!(site["file"], file);
        assert_eq!(read(site), Some(home.clone()), "{site}");
        // (a file's path is `file` itself, and is not written twice)
        assert_eq!(
            site.get("name").is_some(),
            !matches!(home, Home::File(_)),
            "{site}"
        );
        // the list of files that the names in a hover are bound in says the same of each entry
        let (files, files_in) = (j["files"].as_array().unwrap(), &j["files_in"]);
        assert_eq!(i.files.len(), i.homes.len());
        for (k, file) in files.iter().enumerate() {
            let mut entry = files_in[k].clone();
            entry["file"] = file.clone();
            assert_eq!(read(&entry).as_ref(), Some(&i.homes[k]), "{j}");
            assert_eq!(i.homes[k].lent().file(), file.as_str().unwrap());
        }
        assert_eq!(files.len(), files_in.as_array().unwrap().len());
    }
    // the text form goes by the same data: a file that cannot be read is no built module, whatever its path begins with
    let i = crate::info::info(&[&Stub], "/t.antt", "sham", 0, &lines_and_columns).unwrap();
    let shown = i.render();
    assert!(
        shown.contains("  defined at:  built:Stub.M (position unavailable)\n"),
        "{shown}"
    );
    // a file and a compiled-in text whose one string is the same have a place each in `files`, and `files_in` tells them apart
    let j = crate::info::info(&[&Stub], "/t.antt", "odd", 0, &lines_and_columns)
        .unwrap()
        .json();
    assert_eq!(
        (
            &j["files"],
            &j["files_in"],
            &j["hover"]["names"]["declared"]
        ),
        (
            &json!([ODD, "prelude:Stub.antt"]),
            &json!([{"in": "file"}, {"in": "prelude", "name": "Stub.antt"}]),
            &json!([[0, 3, 0, null, null, null], [6, 10, 1, 2, 5, 10]])
        )
    );
    // and so have a file and a compiled-in text of one name
    let j = crate::info::info(&[&Stub], "/t.antt", "twin", 0, &lines_and_columns)
        .unwrap()
        .json();
    assert_eq!(
        (
            &j["files"],
            &j["files_in"],
            &j["hover"]["names"]["declared"]
        ),
        (
            &json!([TWIN, "prelude:Stub.antt"]),
            &json!([{"in": "file"}, {"in": "prelude", "name": "Stub.antt"}]),
            &json!([[0, 4, 0, null, null, null], [7, 11, 1, 2, 5, 10]])
        )
    );
    // what no answer writes is not read in part: another word; a name too few or too many; a `file` that says something else than the name
    assert_eq!(
        Home::read("prelude", "prelude:x", Some("x")),
        Some(Home::Prelude("x"))
    );
    for (within, file, name) in [
        ("module", "x", Some("x")),
        ("", "x", None),
        ("File", "x", None),
        ("prelude", "prelude:x", None),
        ("built", "built:x", None),
        ("file", "x", Some("x")),
        ("prelude", "prelude:y", Some("x")),
        ("prelude", "x", Some("x")),
        ("prelude", "built:x", Some("x")),
        ("built", "prelude:x", Some("x")),
    ] {
        assert_eq!(
            Home::read(within, file, name),
            None,
            "{within} {file} {name:?}"
        );
    }
}

/// A host whose texts are no files hands the writer their texts ([`crate::info::write_tokens_reading`]): a place in one then has its line and
/// columns, which it has not where the disk is asked for a file that is not there. Each path is asked for once, and the disk is not asked.
#[test]
fn a_host_gives_the_texts_in_which_places_are_counted() {
    let text = "far odd";
    let a = Stub.analyze("/t.antt", text);
    let written = |read: Option<crate::info::TextAt<'_>>| -> Value {
        let mut out = Vec::new();
        let lc = &lines_and_columns;
        let refused = match read {
            Some(read) => {
                crate::info::write_tokens_reading(&*a, "/t.antt", text, lc, read, &mut out)
            }
            None => crate::info::write_tokens_of(&*a, "/t.antt", text, lc, &mut out),
        };
        assert_eq!(refused.expect("a vector takes every write"), None);
        serde_json::from_slice(&out).expect("JSON")
    };
    let site = |answer: &Value, k: usize| answer["tokens"][k]["definitions"][0].clone();
    let from_disk = written(None);
    assert_eq!(
        site(&from_disk, 0),
        json!({"file": FAR, "in": "file", "line": null, "column": null, "end_column": null})
    );
    let asked = std::cell::RefCell::new(Vec::new());
    let held = |path: &str| {
        asked.borrow_mut().push(path.to_string());
        (path == FAR).then(|| "fn a\nfn far\n".to_string())
    };
    let from_the_host = written(Some(&held));
    assert_eq!(
        site(&from_the_host, 0),
        json!({"file": FAR, "in": "file", "line": 2, "column": 4, "end_column": 7})
    );
    // (a path for which the host has no text)
    assert_eq!(
        site(&from_the_host, 1),
        json!({"file": ODD, "in": "file", "line": null, "column": null, "end_column": null})
    );
    // (the analysis lists one of the two paths twice)
    assert_eq!(*asked.borrow(), [FAR, ODD]);
    // the list of files and what each of them is, in one order: the compiled-in text that the first hover names, then the file that the second does
    assert_eq!(
        (&from_the_host["files"], &from_the_host["files_in"]),
        (
            &json!(["prelude:Stub.antt", ODD]),
            &json!([{"in": "prelude", "name": "Stub.antt"}, {"in": "file"}])
        )
    );
    // with the disk's own reader it is `write_tokens_of`
    let disk = |path: &str| std::fs::read_to_string(path).ok();
    assert_eq!(written(Some(&disk)), from_disk);
}

/// What a declaration was made from ([`Analysis::made_from`]) has a key of its own, in the form of a definition's site, and is not one of the
/// definitions. The key stands only where the front end says so.
#[test]
fn what_a_declaration_was_made_from_has_a_key_of_its_own() {
    let text = "woven def";
    let a = Stub.analyze("/t.antt", text);
    let mut out = Vec::new();
    let held = |path: &str| (path == FAR).then(|| "fn a\nfn far\n".to_string());
    let lc = &lines_and_columns;
    crate::info::write_tokens_reading(&*a, "/t.antt", text, lc, &held, &mut out)
        .expect("a vector takes every write");
    let answer: Value = serde_json::from_slice(&out).expect("JSON");
    let [woven, def] = answer["tokens"].as_array().expect("a list").as_slice() else {
        panic!("two tokens: {answer}")
    };
    assert_eq!(
        woven["definitions"],
        json!([{"file": "/t.antt", "in": "file", "line": 1, "column": 1, "end_column": 6}])
    );
    assert_eq!(
        woven["made_from"],
        json!({"file": FAR, "in": "file", "line": 1, "column": 1, "end_column": 3})
    );
    let keys = |row: &Value| -> std::collections::BTreeSet<String> {
        row.as_object().unwrap().keys().cloned().collect()
    };
    let these = |keys: &[&str]| keys.iter().map(|key| key.to_string()).collect();
    let every_row_has = ["line", "column", "token", "definitions", "hover"];
    assert_eq!(keys(def), these(&every_row_has), "{def}");
    assert_eq!(
        keys(woven),
        these(&[&every_row_has[..], &["made_from"]].concat())
    );
    // asked at one position, where the disk is read: the same key, and no position in a file that is not there
    let i = crate::info::info(&[&Stub], "/t.antt", text, 0, lc).unwrap();
    assert_eq!(
        i.json()["made_from"],
        json!({"file": FAR, "in": "file", "line": null, "column": null, "end_column": null})
    );
    let i = crate::info::info(&[&Stub], "/t.antt", text, 6, lc).unwrap();
    assert_eq!(
        (i.json().get("made_from"), &i.place.made_from),
        (None, &None)
    );
    // and its position in a file that is there
    let file = std::env::temp_dir().join(format!("antt-lsp-made-from-{}", std::process::id()));
    std::fs::write(&file, "fn a\nfn far\n").expect("written");
    let file = file.display().to_string();
    let text = format!("woven def\nreads {file}");
    let i = crate::info::info(&[&Stub], "/t.antt", &text, 0, lc).unwrap();
    assert_eq!(
        i.json()["made_from"],
        json!({"file": file, "in": "file", "line": 1, "column": 1, "end_column": 3})
    );
    let _ = std::fs::remove_file(&file);
}

/// What a glob brings ([`Analysis::brings`]) has a key of its own: a list with, for each name, the name, its kind in an answer's word, its sites in the form
/// of a definition's, and whether it comes unfoldable. A glob that brings nothing has the empty list, and the key stands only where the front end says so. For a
/// terminal each name has a line, which says so if the name is passed on unfoldable. What a glob joins ([`Analysis::joins`]) has a key of the same form, and a
/// terminal has no line where that list is empty.
#[test]
fn what_a_glob_brings_has_a_key_of_its_own() {
    let text = "glob idle def";
    let a = Stub.analyze("/t.antt", text);
    let mut out = Vec::new();
    let held = |path: &str| (path == FAR).then(|| "fn a\nfn far\n".to_string());
    let lc = &lines_and_columns;
    crate::info::write_tokens_reading(&*a, "/t.antt", text, lc, &held, &mut out)
        .expect("a vector takes every write");
    let answer: Value = serde_json::from_slice(&out).expect("JSON");
    let [glob, idle, def] = answer["tokens"].as_array().expect("a list").as_slice() else {
        panic!("three tokens: {answer}")
    };
    let brings = |far: Value| {
        json!([
            {"name": "far", "kind": "constructor", "unfoldable": false, "definitions": [
                far,
                {"file": "/t.antt", "in": "file", "line": 1, "column": 1, "end_column": 5},
            ]},
            {"name": "made", "kind": "definition", "unfoldable": true, "definitions": [
                {"file": "built:Stub.M", "in": "built", "name": "Stub.M", "item": "Stub.M.made", "line": null, "column": null, "end_column": null},
            ]},
            {"name": "nowhere", "kind": "module", "unfoldable": false, "definitions": []},
        ])
    };
    let joins = |far: Value| {
        json!([
            {"name": "routed", "kind": "definition", "unfoldable": true, "definitions": [far]},
            {"name": "kept", "kind": "module", "unfoldable": false, "definitions": [
                {"file": "/t.antt", "in": "file", "line": 1, "column": 1, "end_column": 5},
            ]},
        ])
    };
    let far_read = || json!({"file": FAR, "in": "file", "line": 2, "column": 4, "end_column": 7});
    let far_unread =
        || json!({"file": FAR, "in": "file", "line": null, "column": null, "end_column": null});
    assert_eq!(glob["brings"], brings(far_read()));
    assert_eq!(glob["joins"], joins(far_read()));
    for key in ["brings", "joins"] {
        assert_eq!(idle[key], json!([]));
        assert_eq!(def.get(key), None);
    }
    assert_eq!(answer["version"], 3);
    // (what a glob brings is no name in a hover's text: it adds nothing to the list of those names' files)
    assert!(!answer["files"].as_array().unwrap().contains(&json!(FAR)));
    // asked at one position, where the disk is read: the same key, and no position in a file that is not there
    let at = |offset: usize| crate::info::info(&[&Stub], "/t.antt", text, offset, lc).unwrap();
    assert_eq!(at(0).json()["brings"], brings(far_unread()));
    assert_eq!(at(0).json()["joins"], joins(far_unread()));
    for key in ["brings", "joins"] {
        assert_eq!(at(5).json()[key], json!([]));
        assert_eq!(at(10).json().get(key), None);
    }
    let lines = |offset: usize| -> Vec<String> {
        let shown = at(offset).render();
        let of_a_glob =
            |line: &&str| line.starts_with("  brings: ") || line.starts_with("  joins leaf: ");
        shown.lines().filter(of_a_glob).map(str::to_owned).collect()
    };
    assert_eq!(
        lines(0),
        [
            format!(
                "  brings:      constructor `far`, defined at {FAR} (position unavailable), /t.antt:1:1"
            ),
            "  brings:      definition `made`, defined at Stub.M.made, in the built module Stub.M, passed on unfoldable"
                .to_owned(),
            "  brings:      module `nowhere`, which has no place".to_owned(),
            format!(
                "  joins leaf:  definition `routed`, defined at {FAR} (position unavailable), passed on unfoldable"
            ),
            "  joins leaf:  module `kept`, defined at /t.antt:1:1".to_owned(),
        ]
    );
    assert_eq!(lines(5), ["  brings:      nothing"]);
    assert_eq!(lines(10), Vec::<String>::new());
}

#[test]
fn uris_and_paths() {
    use crate::server::{path_to_uri, uri_to_path};
    assert_eq!(uri_to_path("file:///a/b%20c.antt"), "/a/b c.antt");
    // (RFC 8089 §2: the authority may be left out, empty or `localhost`, and all three name the same file)
    assert_eq!(uri_to_path("file:/a/b%20c.antt"), "/a/b c.antt");
    assert_eq!(uri_to_path("file://localhost/a/b%20c.antt"), "/a/b c.antt");
    assert_eq!(uri_to_path("FILE:///a.antt"), "/a.antt");
    assert_eq!(uri_to_path("file://LOCALHOST/a.antt"), "/a.antt");
    assert_eq!(uri_to_path("FiLe://LocalHost/A%20B.antt"), "/A B.antt");
    // a file on another host is no local path, least of all a relative one
    for other in ["file://server/a/b.antt", "file://localhosts/a.antt"] {
        assert_eq!(uri_to_path(other), other);
    }
    assert_eq!(uri_to_path("untitled:Untitled-1"), "untitled:Untitled-1");
    assert_eq!(path_to_uri("/a/b c.antt"), "file:///a/b%20c.antt");
    assert_eq!(uri_to_path(&path_to_uri("/tmp/λ.antt")), "/tmp/λ.antt");
}

/// A drive letter is part of the path: `file:///C:/dir/f.antt` and `C:\dir\f.antt` are the same file.
#[cfg(windows)]
#[test]
fn a_drive_letter_is_part_of_the_path() {
    use crate::server::{path_to_uri, uri_to_path};
    assert_eq!(uri_to_path("file:///C:/a/b%20c.antt"), "C:/a/b c.antt");
    assert_eq!(uri_to_path("file:///c%3A/a.antt"), "c:/a.antt");
    assert_eq!(path_to_uri("C:\\a\\b c.antt"), "file:///C%3A/a/b%20c.antt");
    assert_eq!(uri_to_path(&path_to_uri("C:\\a\\λ.antt")), "C:/a/λ.antt");
}

/// A library that is mounted by a relative path, as `std` in docs/primer, has the URIs that an editor gives its files.
#[test]
fn a_uri_has_no_dot_segments() {
    use crate::server::path_to_uri;
    for (path, uri) in [
        (
            "/r/antt/docs/primer/../../lib/src/HLevel.antt",
            "file:///r/antt/lib/src/HLevel.antt",
        ),
        ("/a/./b//c.antt", "file:///a/b/c.antt"),
        ("/../../a.antt", "file:///a.antt"),
        ("/a/..b/c...antt", "file:///a/..b/c...antt"),
    ] {
        assert_eq!(path_to_uri(path), uri, "{path}");
    }
}
