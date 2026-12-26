// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The messages of the protocol: what each asks for, and its answer.

use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use json::Value;

use crate::check::{Check, Ended};
use crate::frame;
use crate::lookup::{self, Found};
use crate::place::{path_of, plain, units, uri_of};
use crate::report::{self, Problem};
use crate::source::{Source, What};
use crate::symbols::{symbols, Symbol};
use crate::uses;
use crate::workspace::{Open, Workspace};

/// How often a check that runs, or is about to, is looked at.
const TICK: Duration = Duration::from_millis(20);

/// The most of a failed check's report that is passed on as it is.
const MAX_LOGGED: usize = 2000;

/// The most declarations that hover shows for one name.
const MAX_HOVERS: usize = 3;

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const UNKNOWN_METHOD: i32 = -32601;
const NOT_INITIALIZED: i32 = -32002;
const REQUEST_FAILED: i32 = -32803;

#[derive(PartialEq)]
enum State {
    New,
    Ready,
    ShutDown,
    /// Whether it was shut down first.
    Ended(bool),
}

pub struct Server {
    state: State,
    workspace: Workspace,
    check: Check,
    /// The files whose problems the editor shows now.
    shown: HashSet<String>,
    /// Whether the editor can show symbols inside one another.
    has_tree: bool,
    /// Whether it can take changes for one version of a file.
    has_versions: bool,
    /// Whether the editor prefers plain text for hover.
    plain_hover: bool,
}

/// Serves until the editor says to exit or closes the input. Gives whether it
/// asked for a shutdown before that.
pub fn run(mut input: impl BufRead + Send + 'static, mut output: impl Write, mut server: Server) -> io::Result<bool> {
    let (sender, receiver) = mpsc::channel();
    // The thread ends with the input, or with the process.
    thread::spawn(move || {
        loop {
            let message = frame::read(&mut input);
            let is_last = !matches!(message, Ok(Some(_)));
            if sender.send(message).is_err() || is_last {
                return;
            }
        }
    });
    loop {
        let message = if server.check.is_idle() {
            receiver.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            receiver.recv_timeout(TICK)
        };
        let answers = match message {
            Ok(Ok(Some(body))) => server.read(&body),
            Ok(Err(e)) => return Err(e),
            Ok(Ok(None)) | Err(RecvTimeoutError::Disconnected) => return Ok(server.state == State::ShutDown),
            Err(RecvTimeoutError::Timeout) => Vec::new(),
        };
        for answer in answers.iter().chain(&server.tick(Instant::now())) {
            frame::write(&mut output, answer)?;
        }
        if let State::Ended(was_shut_down) = server.state {
            return Ok(was_shut_down);
        }
    }
}

impl Server {
    /// `check` is the command that finds errors, or empty for none.
    pub fn new(check: Vec<String>) -> Server {
        let (workspace, check) = (Workspace::default(), Check::new(check));
        Server { state: State::New, workspace, check, shown: HashSet::new(), has_tree: false, has_versions: false, plain_hover: false }
    }

    /// Answers one message.
    pub(crate) fn read(&mut self, body: &[u8]) -> Vec<Value> {
        let message = std::str::from_utf8(body).ok().and_then(|text| json::decode(text).ok());
        let Some(message) = message else {
            return vec![refusal(&Value::Null, PARSE_ERROR, "this is not JSON")];
        };
        let nothing = Value::Null;
        let asked = message.get("params").unwrap_or(&nothing);
        match (message.get("method").and_then(Value::as_str), message.get("id")) {
            (Some(method), Some(id)) => vec![match self.request(method, asked) {
                Ok(result) => object([("jsonrpc", string("2.0")), ("id", id.clone()), ("result", result)]),
                Err((code, why)) => refusal(id, code, &why),
            }],
            (Some(method), None) => {
                self.notice(method, asked);
                Vec::new()
            }
            // An answer to a request, and this server makes none.
            (None, _) => Vec::new(),
        }
    }

    fn request(&mut self, method: &str, asked: &Value) -> Result<Value, (i32, String)> {
        match (&self.state, method) {
            (State::New, "initialize") => {
                self.workspace.root = root(asked);
                let capability = |path: [&str; 3]| {
                    path.iter().try_fold(asked.get("capabilities")?, |value, name| value.get(name))
                };
                let can = |path| capability(path) == Some(&Value::Bool(true));
                self.has_tree = can(["textDocument", "documentSymbol", "hierarchicalDocumentSymbolSupport"]);
                self.has_versions = can(["workspace", "workspaceEdit", "documentChanges"]);
                // Formats are in preference order. Keep Markdown if none is known.
                if let Some(Value::Array(formats)) = capability(["textDocument", "hover", "contentFormat"]) {
                    self.plain_hover = formats.iter().filter_map(Value::as_str)
                        .find(|&kind| matches!(kind, "plaintext" | "markdown")) == Some("plaintext");
                }
                self.state = State::Ready;
                Ok(abilities())
            }
            (State::New, _) => Err((NOT_INITIALIZED, "`initialize` comes first".to_owned())),
            (State::ShutDown | State::Ended(_), _) => Err((INVALID_REQUEST, "the server is shut down".to_owned())),
            (State::Ready, "shutdown") => {
                self.state = State::ShutDown;
                Ok(Value::Null)
            }
            (State::Ready, "textDocument/hover") => Ok(self.hover(asked).unwrap_or(Value::Null)),
            (State::Ready, "textDocument/definition") => Ok(self.definition(asked).unwrap_or(Value::Null)),
            (State::Ready, "textDocument/completion") => Ok(self.completion(asked).unwrap_or(Value::Null)),
            (State::Ready, "textDocument/references") => Ok(self.references(asked).unwrap_or(Value::Null)),
            (State::Ready, "textDocument/documentSymbol") => Ok(self.symbols(asked).unwrap_or(Value::Null)),
            (State::Ready, "textDocument/prepareRename") => self.rename(asked, false),
            (State::Ready, "textDocument/rename") => self.rename(asked, true),
            (State::Ready, _) => Err((UNKNOWN_METHOD, format!("`{method}` is not supported"))),
        }
    }

    fn notice(&mut self, method: &str, asked: &Value) {
        if method == "exit" {
            self.state = State::Ended(self.state == State::ShutDown);
        }
        if self.state != State::Ready {
            return;
        }
        let document = asked.get("textDocument");
        let Some(uri) = document.and_then(|d| d.get("uri")).and_then(Value::as_str) else {
            return;
        };
        let Some(path) = path_of(uri) else {
            return;
        };
        let version = document.and_then(|d| d.get("version")).cloned().unwrap_or(Value::Null);
        match method {
            "textDocument/didOpen" => {
                let Some(text) = document.and_then(|d| d.get("text")).and_then(Value::as_str) else {
                    return;
                };
                self.put(path, uri, version, text);
            }
            "textDocument/didChange" => {
                // Each change holds the whole text, as `abilities` asks, so the last one counts.
                let Some(Value::Array(changes)) = asked.get("contentChanges") else {
                    return;
                };
                let Some(text) = changes.last().and_then(|c| c.get("text")).and_then(Value::as_str) else {
                    return;
                };
                self.put(path, uri, version, text);
            }
            "textDocument/didClose" => {
                self.workspace.open.remove(&path);
            }
            "textDocument/didSave" => {}
            _ => return,
        }
        self.check.change(Instant::now());
    }

    fn put(&mut self, path: PathBuf, uri: &str, version: Value, text: &str) {
        let source = Rc::new(Source::new(text.to_owned()));
        self.workspace.open.insert(path, Open { uri: uri.to_owned(), version, source });
    }

    /// Starts or ends a check if it is time, and gives what to tell the editor.
    pub(crate) fn tick(&mut self, now: Instant) -> Vec<Value> {
        if self.state != State::Ready {
            return Vec::new();
        }
        let open = &self.workspace.open;
        let texts = || -> HashMap<PathBuf, String> {
            open.iter().map(|(path, open)| (path.clone(), open.source.text.clone())).collect()
        };
        let ended = self.check.start(now, &self.workspace.root, texts).and_then(|()| self.check.end());
        match ended {
            Ok(None) => Vec::new(),
            Ok(Some(ended)) => self.publish(&ended),
            Err(e) => vec![notification(
                "window/showMessage",
                object([("type", number(1)), ("message", string(&format!("The check could not run: {e}")))]),
            )],
        }
    }

    /// The problems of each file that has some now, or had some before.
    fn publish(&mut self, ended: &Ended) -> Vec<Value> {
        let problems = report::problems(&ended.report);
        let mut messages = Vec::new();
        if problems.is_empty() && !ended.passed {
            // It can't have checked the crate, so what the editor shows stays.
            let said: String = ended.report.chars().take(MAX_LOGGED).collect();
            let text = format!("The check failed without an error in the source:\n{said}");
            messages.push(notification("window/logMessage", object([("type", number(1)), ("message", string(&text))])));
            return messages;
        }
        let mut files: Vec<(String, Vec<Value>)> = Vec::new();
        for problem in &problems {
            let Some((uri, diagnostic)) = self.diagnostic(problem, ended) else {
                continue;
            };
            match files.iter_mut().find(|(of, _)| *of == uri) {
                Some((_, list)) => list.push(diagnostic),
                None => files.push((uri, vec![diagnostic])),
            }
        }
        let now: HashSet<String> = files.iter().map(|(uri, _)| uri.clone()).collect();
        let mut gone: Vec<&String> = self.shown.difference(&now).collect();
        gone.sort();
        for (uri, list) in files.into_iter().chain(gone.into_iter().map(|uri| (uri.clone(), Vec::new()))) {
            let what = object([("uri", Value::String(uri)), ("diagnostics", Value::Array(list))]);
            messages.push(notification("textDocument/publishDiagnostics", what));
        }
        self.shown = now;
        messages
    }

    fn diagnostic(&mut self, problem: &Problem, ended: &Ended) -> Option<(String, Value)> {
        let (uri, range) = self.reported(&problem.place, ended)?;
        let mut entries = vec![
            ("range", range),
            ("severity", number(if problem.is_error { 1 } else { 2 })),
            ("source", string("rattle")),
            ("message", string(&problem.message)),
        ];
        if let Some(code) = &problem.code {
            entries.push(("code", string(code)));
        }
        let mut related = Vec::new();
        for (words, place) in &problem.notes {
            if let Some((uri, range)) = self.reported(place, ended) {
                let location = object([("uri", Value::String(uri)), ("range", range)]);
                related.push(object([("location", location), ("message", string(words))]));
            }
        }
        if !related.is_empty() {
            entries.push(("relatedInformation", Value::Array(related)));
        }
        Some((uri, object(entries)))
    }

    /// Where a reported place is in the workspace.
    fn reported(&mut self, place: &report::Place, ended: &Ended) -> Option<(String, Value)> {
        let path = ended.shadow.original(&self.workspace.root, Path::new(&place.path));
        let uri = self.uri(&path)?;
        let line = place.line - 1;
        let source = self.workspace.source(&path);
        let shown = source.as_ref().map_or("", |s| s.lines.line(&s.text, line));
        // The report counts characters, and the protocol UTF-16 units.
        let column = |chars: usize| {
            let known: String = shown.chars().take(chars).collect();
            units(&known) + chars.saturating_sub(known.chars().count())
        };
        let start = place.column - 1;
        Some((uri, range([line, column(start)], [line, column(start + place.width)])))
    }

    /// A file's URI, as the editor writes it if the file is open.
    fn uri(&self, path: &Path) -> Option<String> {
        match self.workspace.open.get(path) {
            Some(open) => Some(open.uri.clone()),
            None => uri_of(path),
        }
    }

    /// The file that a request names, which can be any path: only an open file or
    /// one of the workspace is read.
    fn asked(&mut self, path: &Path) -> Option<Rc<Source>> {
        let is_ours = self.workspace.open.contains_key(path) || self.workspace.holds(path);
        if is_ours { self.workspace.source(path) } else { None }
    }

    /// The file and the byte that a request is about.
    fn place(&mut self, asked: &Value) -> Option<(PathBuf, usize)> {
        let path = path_of(asked.get("textDocument")?.get("uri")?.as_str()?)?;
        let position = asked.get("position")?;
        let count = |name| Some(position.get(name)?.as_f64()?.max(0.0) as usize);
        let (line, column) = (count("line")?, count("character")?);
        let source = self.asked(&path)?;
        Some((path, source.lines.offset(&source.text, line, column)))
    }

    fn found(&mut self, asked: &Value) -> Option<Vec<Found>> {
        let (path, offset) = self.place(asked)?;
        let found = lookup::definitions(&mut self.workspace, &path, offset);
        (!found.is_empty()).then_some(found)
    }

    fn definition(&mut self, asked: &Value) -> Option<Value> {
        let mut places = Vec::new();
        for found in self.found(asked)? {
            places.push(self.location(&found.path, &found.at)?);
        }
        Some(Value::Array(places))
    }

    fn location(&mut self, path: &Path, at: &Range<usize>) -> Option<Value> {
        let source = self.workspace.source(path)?;
        Some(object([("uri", Value::String(self.uri(path)?)), ("range", range_of(&source, at))]))
    }

    fn references(&mut self, asked: &Value) -> Option<Value> {
        let (path, offset) = self.place(asked)?;
        let with_declaration = asked.get("context").and_then(|c| c.get("includeDeclaration")) != Some(&Value::Bool(false));
        let mut places = Vec::new();
        for one in uses::references(&mut self.workspace, &path, offset) {
            if with_declaration || !one.is_declaration {
                places.push(self.location(&one.path, &one.at)?);
            }
        }
        Some(Value::Array(places))
    }

    fn symbols(&mut self, asked: &Value) -> Option<Value> {
        let path = path_of(asked.get("textDocument")?.get("uri")?.as_str()?)?;
        let source = self.asked(&path)?;
        let tree = symbols(&source);
        if self.has_tree {
            return Some(Value::Array(tree.iter().map(|s| nested(&source, s)).collect()));
        }
        let mut list = Vec::new();
        flat(&source, &self.uri(&path)?, &tree, None, &mut list);
        Some(Value::Array(list))
    }

    /// The changes of a rename, or only whether there can be one.
    fn rename(&mut self, asked: &Value, is_final: bool) -> Result<Value, (i32, String)> {
        let failed = |why: String| (REQUEST_FAILED, why);
        let (path, offset) = self.place(asked).ok_or_else(|| failed("there is no such place".to_owned()))?;
        let new = asked.get("newName").and_then(Value::as_str);
        if is_final && new.is_none() {
            return Err(failed("there is no new name".to_owned()));
        }
        let new = new.filter(|_| is_final).map(|n| n.strip_prefix("r#").unwrap_or(n));
        let edits = uses::rename(&mut self.workspace, &path, offset, new).map_err(failed)?;
        let Some(new) = new else {
            let source = self.workspace.source(&path);
            let (source, touched) = source.zip(edits.iter().find(|(p, _)| *p == path)).ok_or_else(|| failed("there is no name here".to_owned()))?;
            let here = touched.1.iter().find(|r| r.start <= offset && offset <= r.end);
            return Ok(here.map_or(Value::Null, |at| range_of(&source, at)));
        };
        let mut changes = Vec::new();
        for (path, places) in edits {
            let (Some(source), Some(uri)) = (self.workspace.source(&path), self.uri(&path)) else {
                return Err(failed(format!("{} can't be read", path.display())));
            };
            let change = |at: &Range<usize>| object([("range", range_of(&source, at)), ("newText", string(new))]);
            // The editor refuses it if the text has changed since.
            let version = self.workspace.open.get(&path).map_or(Value::Null, |open| open.version.clone());
            changes.push((uri, version, Value::Array(places.iter().map(change).collect())));
        }
        if !self.has_versions {
            let changes = changes.into_iter().map(|(uri, _, edits)| (uri, edits));
            return Ok(object([("changes", Value::Object(changes.collect()))]));
        }
        let changes = changes.into_iter().map(|(uri, version, edits)| {
            let document = object([("uri", Value::String(uri)), ("version", version)]);
            object([("textDocument", document), ("edits", edits)])
        });
        Ok(object([("documentChanges", Value::Array(changes.collect()))]))
    }

    fn hover(&mut self, asked: &Value) -> Option<Value> {
        let found = self.found(asked)?;
        let mut parts = Vec::new();
        for one in found.iter().take(MAX_HOVERS) {
            let mut part = if self.plain_hover {
                one.code.clone()
            } else {
                let fence = fence(&one.code);
                format!("{fence}rust\n{}\n{fence}", one.code)
            };
            if !one.docs.is_empty() {
                part.push_str(&format!("\n\n{}", one.docs));
            }
            parts.push(part);
        }
        if found.len() > MAX_HOVERS {
            parts.push(format!("and {} more with this name", found.len() - MAX_HOVERS));
        }
        let (kind, separator) = if self.plain_hover { ("plaintext", "\n\n") } else { ("markdown", "\n\n---\n\n") };
        let contents = object([("kind", string(kind)), ("value", Value::String(parts.join(separator)))]);
        Some(object([("contents", contents)]))
    }

    fn completion(&mut self, asked: &Value) -> Option<Value> {
        let (path, offset) = self.place(asked)?;
        let (offers, cut) = lookup::completions(&mut self.workspace, &path, offset);
        let items = offers.iter().map(|offer| {
            // The closest names first: variables, then items, then keywords.
            let (kind, rank) = match offer.what {
                _ if offer.keyword => (14, '2'),
                None => (6, '0'),
                Some(what) => (completion_kind(what), '1'),
            };
            let mut entries = vec![
                ("label", string(&offer.name)),
                ("kind", number(kind)),
                ("sortText", string(&format!("{rank}{}", offer.name))),
            ];
            if let Some(line) = offer.code.lines().next() {
                entries.push(("detail", string(line)));
            }
            object(entries)
        });
        Some(object([("isIncomplete", Value::Bool(cut)), ("items", Value::Array(items.collect()))]))
    }
}

/// The workspace's folder from the `initialize` request, or else the current one.
fn root(asked: &Value) -> PathBuf {
    let folder = match asked.get("workspaceFolders") {
        Some(Value::Array(folders)) => folders.first().and_then(|f| f.get("uri")),
        _ => None,
    };
    let uri = folder.or(asked.get("rootUri")).and_then(Value::as_str);
    match uri.and_then(path_of) {
        Some(path) => path,
        None => plain(&std::env::current_dir().unwrap_or_default()),
    }
}

fn abilities() -> Value {
    let sync = object([("openClose", Value::Bool(true)), ("change", number(1)), ("save", Value::Bool(true))]);
    let triggers = Value::Array(vec![string("."), string(":")]);
    let abilities = object([
        ("textDocumentSync", sync),
        ("hoverProvider", Value::Bool(true)),
        ("definitionProvider", Value::Bool(true)),
        ("referencesProvider", Value::Bool(true)),
        ("documentSymbolProvider", Value::Bool(true)),
        ("renameProvider", object([("prepareProvider", Value::Bool(true))])),
        ("completionProvider", object([("triggerCharacters", triggers)])),
    ]);
    object([("capabilities", abilities), ("serverInfo", object([("name", string("rattle-lsp"))]))])
}

/// The protocol's number for each kind of completion.
fn completion_kind(what: What) -> i32 {
    match what {
        What::Fn | What::Macro => 3,
        What::Field => 5,
        What::Trait => 8,
        What::Mod => 9,
        What::Enum => 13,
        What::Variant => 20,
        What::Const | What::Static => 21,
        What::Struct | What::Union | What::Type => 22,
    }
}

/// The protocol's number for each kind of symbol, which are not those of completion.
fn symbol_kind(symbol: &Symbol) -> i32 {
    match symbol.what {
        None => 19,
        Some(What::Mod) => 2,
        Some(What::Fn) if symbol.is_method => 6,
        Some(What::Fn | What::Macro) => 12,
        Some(What::Field) => 8,
        Some(What::Enum) => 10,
        Some(What::Trait) => 11,
        Some(What::Const | What::Static) => 14,
        Some(What::Variant) => 22,
        Some(What::Struct | What::Union | What::Type) => 23,
    }
}

fn nested(source: &Source, symbol: &Symbol) -> Value {
    object([
        ("name", string(&symbol.name)),
        ("kind", number(symbol_kind(symbol))),
        ("range", range_of(source, &symbol.whole)),
        ("selectionRange", range_of(source, &symbol.at)),
        ("children", Value::Array(symbol.inside.iter().map(|s| nested(source, s)).collect())),
    ])
}

/// For an editor that knows no tree: each symbol with the name of the one around it.
fn flat(source: &Source, uri: &str, symbols: &[Symbol], around: Option<&str>, list: &mut Vec<Value>) {
    for symbol in symbols {
        let location = object([("uri", string(uri)), ("range", range_of(source, &symbol.whole))]);
        let mut entries = vec![
            ("name", string(&symbol.name)),
            ("kind", number(symbol_kind(symbol))),
            ("location", location),
        ];
        entries.extend(around.map(|name| ("containerName", string(name))));
        list.push(object(entries));
        flat(source, uri, &symbol.inside, Some(&symbol.name), list);
    }
}

/// Backticks that do not occur in the code, as many as it takes.
fn fence(code: &str) -> String {
    let longest = code.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    "`".repeat(longest.max(2) + 1)
}

fn range_of(source: &Source, at: &Range<usize>) -> Value {
    let place = |offset| <[usize; 2]>::from(source.lines.place(&source.text, offset));
    range(place(at.start), place(at.end))
}

fn range(start: [usize; 2], end: [usize; 2]) -> Value {
    let place = |[line, column]: [usize; 2]| {
        object([("line", Value::Number(line as f64)), ("character", Value::Number(column as f64))])
    };
    object([("start", place(start)), ("end", place(end))])
}

fn refusal(id: &Value, code: i32, why: &str) -> Value {
    let error = object([("code", number(code)), ("message", string(why))]);
    object([("jsonrpc", string("2.0")), ("id", id.clone()), ("error", error)])
}

fn notification(method: &str, what: Value) -> Value {
    object([("jsonrpc", string("2.0")), ("method", string(method)), ("params", what)])
}

fn object(entries: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Object(entries.into_iter().map(|(name, value)| (name.to_owned(), value)).collect())
}

fn string(text: &str) -> Value {
    Value::String(text.to_owned())
}

fn number(n: i32) -> Value {
    Value::Number(f64::from(n))
}
