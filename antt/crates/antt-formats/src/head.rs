// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0
// Modified by RattleX Contributors, 2026.

//! The lines of a checked file that any reader goes by. The others are the writer's own, for its cache: they are handed on unread.

use crate::bytes::fit;
use crate::envelope::{
    FORMAT, LINE_KEYS, as_the_file_states, content_hash, digest_of, head_digest_of, line_end,
};
use crate::reads::{Led, OwnedRead, Read, ReadsIn, Walked};
use crate::span::{Handle, Span};
use serde_json::Value;
use std::sync::Arc;

/// What a file states of itself.
#[derive(Clone, Debug, Default)]
pub struct Stated {
    pub kernel: String,
    pub module: String,
    pub library: String,
    pub source: String,
    /// direct imports: module name and, where this module's scope check went through its table, the table's hash
    /// ([`SeenLine::tables`])
    pub imports: Vec<SeenLine>,
    /// of a PART of a module (`antt_elab::carried`; `--@ part`): which `mod` lines on the way down to the module are not `pub` (`session/tree.rs`, `lines_not_pub`)
    pub part: Option<u64>,
    /// the module's own content hash (`--@ content`, format 23); empty for a source-only marker; of a part, with `+` and its seal behind it
    pub content: String,
    /// the hashes of the module's own table (`shallow_exports_hash`; `--@ exports`, format 26): of its `pub` rows,
    /// and of all its rows. What a run holds its readers' lines to while the module is unopened
    pub tables: [String; 2],
    /// whether the module reached, where the file was written, a module that came as a part (`--@ over-parts`; `antt_elab::carried`):
    /// then it may have reached less there than it reaches where all is whole
    pub over_parts: bool,
    /// the rows of the module's table under each spelling by which it passes on an item of another module, or a module (`--@ passes`, `--@ applies`), and the texts that a member covers (`--@ covers`)
    pub passes: Vec<Row>,
    /// how many bytes of the body region, between the items and the reads, are the list of what the module shows
    /// (`--@ shows`, format 26; [`Stated::parsed_shows`])
    pub shows: usize,
    /// the `--@ reads` line: whether the file carries EVERY read this module's groups made of
    /// other modules' items, and then how many and in how many bytes at the END of the body
    /// region (decoded only when `Header::valid_for` needs them — most loads never do — by
    /// [`Stated::parsed_reads`]); `Incomplete` when the writer did not have them all — then what
    /// the module looked at is not known, and no run takes the file
    pub reads: ReadsSection,
    /// the module's imports AS WRITTEN in its source, in source order, the built-in modules
    /// left out (format 11) — what the import graph is built from without parsing the source
    pub imports_written: Option<Vec<String>>,
    /// how many surface declarations the module admitted (all of them, except in a file in part: [`Stated::in_part`]) — what a
    /// summary counts for a module it loaded
    pub declarations: usize,
    /// how many kernel items the body holds (`--@ items`, format 24): what a run says of a module that it does
    /// not open
    pub items: usize,
    /// how many bytes the file's directory takes, which stands behind the items (`--@ directory`, format 45; [`crate::directory`]). A part has
    /// its index there ([`crate::parts::index`])
    pub directory: usize,
    /// the limits that the module was elaborated under (`--@ limits`, format 15), one entry for each
    /// line; empty for a source-only marker, which has no such line (an artifact without one is
    /// refused by [`Stated::parse`])
    pub made_under: Vec<MadeUnder>,
    /// the native extensions whose module the source names (`--@ natives`, format 16); `None` for
    /// a source-only marker, which has no such line
    pub natives: Option<Vec<String>>,
    /// the modules that the reading of the text's names led to (`--@ walked`, format 34): what `antt_elab::session::ModuleReport::walked`
    /// says of a module that is taken from its file. antt's tests of a file's validity do not read it
    pub walked: Vec<Walked>,
    /// the leaves of the header's `use` lines that nothing uses (`--@ unused`, format 37), by their places
    pub unused: Vec<Span>,
    /// the host's handle for each ticket of a built module's table (`--@ handles`, format 39; `antt_elab::names::NameTable::place`)
    pub handles: Vec<Handle>,
    /// the reports of the module's declarations that stand in by their signatures, for their holes or with their bodies refused
    /// (`--@ holes`, format 17), encoded; `None` for a source-only marker, which has no such line
    pub holes: Option<ReportJson>,
    /// the reports of the module's declarations that are axioms (`--@ axioms`, format 41), encoded; `None` for a source-only marker
    pub axioms: Option<ReportJson>,
    /// the axioms that the module's kernel items rest on (`--@ rests-on`, format 52); `None` for a source-only marker
    pub rests_on: Option<Vec<RestedOn>>,
    /// the reports of the module's declarations that were plainly skipped (`--@ skipped`, format 53; `antt_elab::incr::reuse::is_plainly_skipped`), encoded; `None`: the file has no such
    /// line, and the module no such declaration
    pub skipped: Option<ReportJson>,
    /// the declared names of the module's other declarations that were not admitted (`--@ refused`, format 53): while there is one, the file serves the module's readers alone, and a
    /// run checks the module itself anew ([`Stated::in_part`]), unless the record of what was judged keeps its refusals
    pub refused: Vec<String>,
    /// the `--@ interface` line's JSON as bytes, and what it parses to: parsed when first asked for
    /// ([`Stated::interface`]): few modules that are left unopened are asked
    pub interface_line: Option<Arc<[u8]>>,
    pub interface: std::sync::OnceLock<Option<Value>>,
    /// the checksum of the lines before this one, as written (`--@ head`, format 25), and where the line begins; see
    /// [`Stated::head_intact`]
    pub head: Option<(String, usize)>,
    /// [`crate::envelope::seal_of`] (`--@ seal`, format 98)
    pub seal: String,
    /// the checksum of the file except this line, as written (`--@ digest`); see [`Stated::intact`]
    pub digest: Option<String>,
    /// a source-only mark rather than an artifact
    pub source_only: bool,
    /// a source-only mark's reason (`NotWritten`, debug-printed)
    pub why: String,
    /// where the body starts: just past the `--@ body N` line that ends the header (the file's
    /// length for a source-only mark, which has no body)
    pub body_start: usize,
}

/// The reader of a writer's own lines.
pub trait OwnLines {
    /// `line` is the whole line, `val` what stands behind its `key`.
    fn take(&mut self, key: &str, val: &str, line: &str) -> Result<(), String>;
    /// The key of a line that a file with a body must have, and this one lacks.
    fn lacks(&self) -> Option<&'static str>;
}

/// Takes each line whose key is known, and doesn't read it.
impl OwnLines for () {
    fn take(&mut self, key: &str, _: &str, _: &str) -> Result<(), String> {
        match LINE_KEYS.iter().any(|it| it.0 == key) {
            true => Ok(()),
            false => Err(format!("unknown header key {key}")),
        }
    }

    fn lacks(&self) -> Option<&'static str> {
        None
    }
}

impl Stated {
    /// The lines at the top of `bytes`, a whole file. The writer's own lines aren't checked, so it takes files that antt refuses.
    pub fn parse(bytes: &[u8]) -> Result<Stated, String> {
        Stated::default().parsed_on(None, bytes, 0, (false, true), &mut ())
    }

    /// [`Stated::parse`] from byte `pos` of `bytes` on: from 0, or from just behind the `head` line. `self` and `version`: what the lines before that gave.
    pub fn parsed_on(
        self,
        mut version: Option<String>,
        bytes: &[u8],
        mut pos: usize,
        (head_alone, with_the_interface): (bool, bool),
        own: &mut dyn OwnLines,
    ) -> Result<Stated, String> {
        let mut h = self;
        let mut body_len: Option<usize> = None;
        let mut seen_reads = false;
        let mut seen_singletons: u32 = 0;
        let mut mark_once = |bit: u32, key: &str| -> Result<(), String> {
            let mask = 1u32 << bit;
            if seen_singletons & mask != 0 {
                return Err(format!("two {key} lines"));
            }
            seen_singletons |= mask;
            Ok(())
        };
        while pos < bytes.len() && bytes[pos..].starts_with(b"--@ ") {
            let end = line_end(bytes, pos);
            // (by far the longest line: kept as it is, and read when somebody asks: [`Stated::interface`])
            if let Some(json) = bytes[pos..end].strip_prefix(b"--@ interface ") {
                if h.head.is_none() || h.interface_line.is_some() {
                    return Err("an interface line before the head line, or a second one".into());
                }
                h.interface_line = Some(if with_the_interface { json } else { &[] }.into());
                pos = end;
                continue;
            }
            let line = std::str::from_utf8(&bytes[pos..end])
                .map_err(|_| "a header line that is not UTF-8".to_string())?
                .trim_end_matches('\n');
            let line_start = std::mem::replace(&mut pos, end);
            let rest = &line["--@ ".len()..];
            let (key, val) = rest.split_once(' ').unwrap_or((rest, ""));
            if h.head.is_some() && !matches!(key, "digest" | "body") {
                return Err(format!(
                    "a {key} line after the head line, which does not seal it"
                ));
            }
            match key {
                // (checked at once, so that an older format's lines below are not misreported as
                // malformed)
                "antt-checked" => {
                    if version.is_some() {
                        return Err("two antt-checked/antt-source-only lines".into());
                    }
                    let v = val.trim();
                    if v != FORMAT.to_string() {
                        return Err(format!("format {v}, this build reads {FORMAT}"));
                    }
                    version = Some(v.to_string());
                }
                "antt-source-only" => {
                    if version.is_some() {
                        return Err("two antt-checked/antt-source-only lines".into());
                    }
                    h.source_only = true;
                    version = Some(val.trim().to_string());
                }
                "seal" => {
                    mark_once(0, key)?;
                    h.seal = val.to_string();
                }
                "kernel" => {
                    mark_once(1, key)?;
                    h.kernel = val.to_string();
                }
                "module" => {
                    mark_once(2, key)?;
                    h.module = val.to_string();
                }
                "library" => {
                    mark_once(3, key)?;
                    h.library = val.to_string();
                }
                "source" => {
                    mark_once(4, key)?;
                    h.source = val.to_string();
                }
                "import" => (h.imports)
                    .push(SeenLine::parse(val).ok_or_else(|| format!("bad {key} line: {line}"))?),
                "part" => {
                    mark_once(5, key)?;
                    h.part = Some((val.trim().parse()).map_err(|e| format!("bad part line: {e}"))?)
                }
                "content" => {
                    mark_once(6, key)?;
                    h.content = val.to_string();
                }
                "exports" => {
                    mark_once(7, key)?;
                    match val.split_once(' ') {
                        Some((outside, whole)) if !whole.contains(' ') => {
                            h.tables = [outside.to_string(), whole.to_string()]
                        }
                        _ => return Err(format!("bad exports line: {line}")),
                    }
                }
                "shows" => {
                    mark_once(8, key)?;
                    h.shows = (val.trim().parse()).map_err(|e| format!("bad shows line: {e}"))?
                }
                "passes" | "applies" => match val.split(' ').collect::<Vec<_>>()[..] {
                    [
                        mark @ ("pub" | "own"),
                        kind @ ("item" | "module"),
                        spelling,
                        name,
                        ref gives @ ..,
                    ] if gives.len() == usize::from(key == "applies") => {
                        let (public, module) = (mark == "pub", kind == "module");
                        let gives = gives.first().map(|it| it.to_string());
                        let row = Row::new(spelling.into(), name.into(), public, module);
                        h.passes.push(row.giving(gives))
                    }
                    _ => return Err(format!("bad {key} line: {line}")),
                },
                "covers" => match val.split_once(' ') {
                    Some((mark @ ("pub" | "own"), text)) if !text.contains(' ') => {
                        h.passes.push(Row::covers(text.into(), mark == "pub"))
                    }
                    _ => return Err(format!("bad covers line: {line}")),
                },
                "over-parts" => {
                    mark_once(9, key)?;
                    h.over_parts = true;
                }
                "reads" if seen_reads => return Err("two reads lines".into()),
                "reads" => {
                    seen_reads = true;
                    let mut parts = val.split(' ');
                    h.reads = match (parts.next(), parts.next(), parts.next(), parts.next()) {
                        (Some("complete"), Some(n), Some(b), None) => {
                            let bytes: usize =
                                b.parse().map_err(|e| format!("bad reads line: {e}"))?;
                            // ("ARD2" and two counts at the least)
                            if bytes < 6 {
                                return Err(format!(
                                    "bad reads line (a {bytes}-byte blob): {line}"
                                ));
                            }
                            ReadsSection::Complete {
                                count: n.parse().map_err(|e| format!("bad reads line: {e}"))?,
                                bytes,
                            }
                        }
                        (Some("incomplete"), None, None, None) => ReadsSection::Incomplete,
                        _ => return Err(format!("bad reads line: {line}")),
                    };
                }
                "imports-written" => {
                    mark_once(10, key)?;
                    h.imports_written =
                        Some(val.split_ascii_whitespace().map(String::from).collect())
                }
                "declarations" => {
                    mark_once(11, key)?;
                    h.declarations = val
                        .trim()
                        .parse()
                        .map_err(|e| format!("bad declarations line: {e}"))?
                }
                "items" => {
                    mark_once(12, key)?;
                    h.items = (val.trim().parse()).map_err(|e| format!("bad items line: {e}"))?
                }
                "directory" => {
                    mark_once(13, key)?;
                    h.directory =
                        (val.trim().parse()).map_err(|e| format!("bad directory line: {e}"))?
                }
                "limits" => h.made_under.push(MadeUnder::parse_line(val)?),
                "natives" if h.natives.is_some() => return Err("two natives lines".into()),
                "natives" => {
                    h.natives = Some(val.split_ascii_whitespace().map(String::from).collect())
                }
                "walked" => {
                    mark_once(14, key)?;
                    h.walked = (walked_on(val).filter(|_| h.walked.is_empty()))
                        .ok_or_else(|| format!("bad walked line: {line}"))?;
                }
                "unused" => {
                    mark_once(15, key)?;
                    let words: Vec<&str> = val.split_ascii_whitespace().collect();
                    let place = |w: &str| {
                        w.parse::<u32>()
                            .map_err(|e| format!("bad unused line: {e}"))
                    };
                    // (one line, of two words for each leaf)
                    if !words.len().is_multiple_of(2) || !h.unused.is_empty() {
                        return Err(format!("bad unused line: {line}"));
                    }
                    for row in words.chunks(2) {
                        let (start, end) = (place(row[0])?, place(row[1])?);
                        if end < start {
                            return Err(format!("bad unused line: {line}"));
                        }
                        h.unused.push(Span { start, end });
                    }
                }
                "handles" => {
                    mark_once(16, key)?;
                    if !h.handles.is_empty() {
                        return Err(format!("bad handles line: {line}"));
                    }
                    for word in val.split_ascii_whitespace() {
                        let handle = word.parse::<u32>();
                        let handle = handle.map_err(|e| format!("bad handles line: {e}"))?;
                        h.handles.push(Handle(handle));
                    }
                }
                "holes" if h.holes.is_some() => return Err("two holes lines".into()),
                "holes" => {
                    let v: Value =
                        serde_json::from_str(val).map_err(|e| format!("bad holes line: {e}"))?;
                    if !v.is_array() {
                        return Err("bad holes line: not a list".into());
                    }
                    h.holes = Some(ReportJson(v));
                }
                "axioms" if h.axioms.is_some() => return Err("two axioms lines".into()),
                "axioms" => {
                    let v: Value =
                        serde_json::from_str(val).map_err(|e| format!("bad axioms line: {e}"))?;
                    if !v.is_array() {
                        return Err("bad axioms line: not a list".into());
                    }
                    h.axioms = Some(ReportJson(v));
                }
                "rests-on" if h.rests_on.is_some() => return Err("two rests-on lines".into()),
                "rests-on" => h.rests_on = Some(rested_on(val)?),
                "skipped" if h.skipped.is_some() => return Err("two skipped lines".into()),
                "skipped" => {
                    let v: Value =
                        serde_json::from_str(val).map_err(|e| format!("bad skipped line: {e}"))?;
                    if v.as_array().is_none_or(Vec::is_empty) {
                        return Err("bad skipped line: not a list, or an empty one".into());
                    }
                    h.skipped = Some(ReportJson(v));
                }
                "refused" if !h.refused.is_empty() => return Err("two refused lines".into()),
                "refused" => {
                    h.refused =
                        serde_json::from_str(val).map_err(|e| format!("bad refused line: {e}"))?;
                    if h.refused.is_empty() {
                        return Err("bad refused line: an empty list".into());
                    }
                }
                "head" => {
                    h.head = Some((val.to_string(), line_start));
                    if head_alone {
                        break;
                    }
                }
                "digest" if h.digest.is_some() => return Err("two digest lines".into()),
                "digest" => h.digest = Some(val.to_string()),
                "why" => {
                    mark_once(17, key)?;
                    h.why = val.to_string();
                }
                "body" => {
                    body_len = Some(
                        val.trim()
                            .parse()
                            .map_err(|e| format!("bad body line: {e}"))?,
                    );
                    break;
                }
                _ => own.take(key, val, line)?,
            }
        }
        h.body_start = pos;
        // (a graph holds thousands of heads)
        fit(&mut h.imports);
        fit(&mut h.passes);
        match version.as_deref() {
            Some(v) if v == FORMAT.to_string() => {}
            Some(v) => return Err(format!("format {v}, this build reads {FORMAT}")),
            None => return Err("not an antt checked artifact".into()),
        }
        // (of a head alone, which ends at its `head` line, all is asked that does not go by the body)
        let body_len = match head_alone && h.head.is_some() {
            true if pos != bytes.len() => return Err("bytes after the head line".into()),
            true if !bytes.ends_with(b"\n") => return Err("the head line is cut short".into()),
            true => Some(None),
            false => body_len.map(Some),
        };
        match body_len {
            Some(Some(n)) if bytes.len() - pos != n => Err(format!(
                "damaged: the header announces a body of {n} bytes, {} follow",
                bytes.len() - pos
            )),
            Some(Some(n)) if h.reads.bytes() > n => Err(format!(
                "damaged: the reads line claims {} bytes of a {n}-byte body",
                h.reads.bytes()
            )),
            Some(Some(n)) if h.shows > n - h.reads.bytes() => Err(format!(
                "damaged: the shows line claims {} bytes of a {n}-byte body",
                h.shows
            )),
            Some(Some(n)) if h.directory > n - h.reads.bytes() - h.shows => Err(format!(
                "damaged: the directory line claims {} bytes of a {n}-byte body",
                h.directory
            )),
            Some(_) if let Some(key) = own.lacks() => Err(format!("no {key} line")),
            Some(_) if h.made_under.is_empty() => Err("no limits line".into()),
            Some(_) if h.natives.is_none() => Err("no natives line".into()),
            Some(_) if h.holes.is_none() => Err("no holes line".into()),
            Some(_) if h.axioms.is_none() => Err("no axioms line".into()),
            Some(_) if h.rests_on.is_none() => Err("no rests-on line".into()),
            Some(_) if h.content.is_empty() => Err("no content line".into()),
            Some(_) if h.tables[0].is_empty() => Err("no exports line".into()),
            Some(_) if h.head.is_none() => Err("no head line".into()),
            Some(_) => Ok(h.with_a_parts_seal()),
            None if h.source_only => Ok(h),
            None => Err("no body line".into()),
        }
    }

    /// The lines of a module's file, for [`crate::envelope::sealed`]. `own`: the writer's own lines under a key, each with its line end.
    pub fn lines(&self, own: &dyn Fn(&str) -> String) -> String {
        let words = |all: &Option<Vec<String>>| all.as_deref().unwrap_or_default().join(" ");
        let report = |it: &Option<ReportJson>| it.as_ref().map(|it| it.0.to_string());
        let mut out = String::new();
        for (key, _) in LINE_KEYS {
            let val = match key {
                "antt-checked" => Some(FORMAT.to_string()),
                "kernel" => Some(self.kernel.clone()),
                "module" => Some(self.module.clone()),
                "library" => Some(self.library.clone()),
                "source" => Some(self.source.clone()),
                "content" => Some(self.content.clone()),
                "exports" => Some(self.tables.join(" ")),
                "shows" => Some(self.shows.to_string()),
                "import" => {
                    out.extend(self.imports.iter().map(|it| it.line(key)));
                    None
                }
                // (the three kinds stand together, in the rows' order)
                "passes" => {
                    out.extend(self.passes.iter().map(|row| line_of_a_row(row, row.public)));
                    None
                }
                "over-parts" => {
                    out += if self.over_parts {
                        "--@ over-parts\n"
                    } else {
                        ""
                    };
                    None
                }
                // (names are runs of non-blank characters, so a list with blanks between is unambiguous)
                "imports-written" => Some(words(&self.imports_written)),
                "declarations" => Some(self.declarations.to_string()),
                "limits" => {
                    out.extend(self.made_under.iter().map(|it| it.line()));
                    None
                }
                "natives" => Some(words(&self.natives)),
                "walked" => Some(Vec::from_iter(self.walked.iter().map(Walked::words)).join(" ")),
                "unused" => {
                    let place = |at: &Span| format!("{} {}", at.start, at.end);
                    Some(Vec::from_iter(self.unused.iter().map(place)).join(" "))
                }
                "handles" => {
                    Some(Vec::from_iter(self.handles.iter().map(|it| it.0.to_string())).join(" "))
                }
                "holes" => report(&self.holes),
                "axioms" => report(&self.axioms),
                "rests-on" => {
                    let all = self.rests_on.iter().flatten();
                    Some(Value::from_iter(all.map(|it| vec![&*it.module, &*it.name])).to_string())
                }
                "skipped" => report(&self.skipped),
                "refused" => {
                    (!self.refused.is_empty()).then(|| Value::from(&self.refused[..]).to_string())
                }
                "reads" => Some(match self.reads {
                    ReadsSection::Complete { count, bytes } => format!("complete {count} {bytes}"),
                    ReadsSection::Incomplete => "incomplete".into(),
                }),
                "items" => Some(self.items.to_string()),
                "directory" => Some(self.directory.to_string()),
                "interface" => {
                    (self.interface_line.as_deref()).map(|it| String::from_utf8_lossy(it).into())
                }
                "seal" | "antt-source-only" | "why" | "part" | "applies" | "covers" | "head"
                | "digest" | "body" => None,
                _ => {
                    out += &own(key);
                    None
                }
            };
            if let Some(val) = val {
                out.extend(["--@ ", key, " ", &val, "\n"]);
            }
        }
        out
    }

    /// The JSON of the interface line in the file `bytes`.
    pub fn interface_in<'b>(&self, bytes: &'b [u8]) -> &'b [u8] {
        let behind = &bytes[line_end(bytes, self.head_in(bytes).len())..];
        let from = behind.strip_prefix(b"--@ interface ").unwrap_or_default();
        from[..line_end(from, 0)].trim_ascii_end()
    }

    /// A part's content hash covers its table alone. A run tells one part from another by that and the seal together.
    fn with_a_parts_seal(mut self) -> Stated {
        if self.part.is_some() && self.digest.is_some() {
            self.content = format!("{}+{}", self.content, self.seal);
        }
        self
    }

    /// The spellings of the rows of the module's whole table, by the interface line: what it declares at the top level,
    /// what its `use` lines bring, and the modules that they bring, but for a child of its own brought under its own
    /// name. Where a module's children are given and not declared by its `mod` lines, a row spelled like a child is refused
    /// (`antt_elab::scope::Scoper::with_given_children`). The children are asked for anew in every run and held against
    /// these, so the cached file of a module that has children is used as long as no child has taken a row's name.
    pub fn row_spellings(&self) -> impl Iterator<Item = &str> {
        let list = |key: &str| {
            (self.interface())
                .and_then(|i| i.get(key)?.as_array())
                .map_or(&[][..], Vec::as_slice)
        };
        (list("exports").iter().chain(list("uses")))
            .filter_map(|row| row.get("spelling")?.as_str())
            .chain(list("modules").iter().filter_map(|row| {
                let (spelling, of) = (row.get(0)?.as_str()?, row.get(1)?.as_str()?);
                let own_child = (of.strip_prefix(self.module.as_str()))
                    .and_then(|rest| rest.strip_prefix('.'))
                    == Some(spelling);
                (!own_child).then_some(spelling)
            }))
            .filter(|it| crate::rows::at_the_blank(it).is_none())
    }

    /// What the interface line says; `None` if the file has none (a source-only mark) or the line is no JSON
    /// (`Header::sites_fit` refuses such a file).
    pub fn interface(&self) -> Option<&Value> {
        let parsed = || serde_json::from_slice(self.interface_line.as_deref()?).ok();
        self.interface.get_or_init(parsed).as_ref()
    }

    /// [`Stated::interface`], parsed anew and not stored: the parsed value takes many times the memory of the line.
    pub fn interface_once(&self) -> Option<Value> {
        serde_json::from_slice(self.interface_line.as_deref()?).ok()
    }

    /// The head's lines in the file `bytes`, but for the last.
    pub fn head_in<'b>(&self, bytes: &'b [u8]) -> &'b [u8] {
        &bytes[..self.head.as_ref().map_or(0, |(_, at)| *at)]
    }

    /// Whether the HEAD of the file, all of its header but the interface line, is byte for byte what its `head` line was
    /// written after. `bytes` is the file, or its head alone. For a run that reads nothing of the file but its head.
    pub fn head_intact(&self, bytes: &[u8]) -> Result<(), String> {
        match &self.head {
            Some((d, at)) if *d == head_digest_of(&bytes[..*at]) => Ok(()),
            Some(_) => Err("damaged: the file's head no longer matches its head line".into()),
            None => Err("no head line".into()),
        }
    }

    /// Whether the file is as it was written, apart from the list of what the module shows: `bytes` is the
    /// whole file, and the digest covers all of it but the digest line and that list ([`digest_of`]): header,
    /// interface, items and reads. A file damaged there (edited or cut after writing) fails here and is treated as no
    /// artifact at all, not as bytes this build cannot read back. Damage inside the list is found by
    /// [`Stated::parsed_shows`].
    pub fn intact(&self, bytes: &[u8]) -> Result<(), String> {
        match &self.digest {
            Some(d) if *d == digest_of(bytes) => Ok(()),
            Some(_) => Err("damaged: the file no longer matches its digest line".into()),
            None => Err("no digest line".into()),
        }
    }

    /// The items' part of the body region of `file` (the whole file's bytes): everything after
    /// the header but the two lists at its end, of what the module shows and of its reads.
    pub fn items_body<'a>(&self, file: &'a [u8]) -> &'a [u8] {
        &file[self.body_start..file.len() - self.reads.bytes() - self.shows]
    }

    /// The kernel items of `file` in antt-text's binary form (a part's: its clusters): [`Stated::items_body`] less the directory behind them.
    pub fn kernel_items<'a>(&self, file: &'a [u8]) -> &'a [u8] {
        let both = self.items_body(file);
        &both[..both.len() - self.directory]
    }

    /// The file's directory (`antt_elab::by_need`), as bytes.
    pub fn directory_bytes<'a>(&self, file: &'a [u8]) -> &'a [u8] {
        let both = self.items_body(file);
        &both[both.len() - self.directory..]
    }

    /// What the module shows its readers (`shows`), decoded from `file`. The list is first held to the module's content
    /// hash, which is made of it ([`content_hash`]) and stands in the file's head: so it can be read from a file of
    /// which the head alone has been held to a digest. `Err`: it is damaged.
    pub fn parsed_shows(&self, file: &[u8]) -> Result<Vec<Read>, String> {
        let shown = self.shows_in(file)?.owned();
        Ok(shown.into_iter().map(|r| r.read).collect())
    }

    /// [`Stated::parsed_shows`], taken apart where it lies in `file`.
    pub fn shows_in<'f>(&self, file: &'f [u8]) -> Result<ReadsIn<'f>, String> {
        let end = file.len() - self.reads.bytes();
        let list = &file[end - self.shows..end];
        if content_hash(&self.tables[1], list) != as_the_file_states(&self.content) {
            return Err(
                "damaged: the list of what the module shows is not the one under its content hash"
                    .into(),
            );
        }
        ReadsIn::decode(list)
            .map_err(|e| format!("damaged: the list of what the module shows: {e}"))
    }

    /// The recorded reads, decoded from the end of `file`'s body region: `Ok(None)` when the writer
    /// did not have them all, `Err` when the blob is malformed or holds another number than the
    /// header line announces.
    pub fn parsed_reads(&self, file: &[u8]) -> Result<Option<Vec<OwnedRead>>, String> {
        Ok(self.reads_in(file)?.map(|reads| reads.owned()))
    }

    /// [`Stated::parsed_reads`], taken apart where they lie in `file`.
    pub fn reads_in<'f>(&self, file: &'f [u8]) -> Result<Option<ReadsIn<'f>>, String> {
        match &self.reads {
            ReadsSection::Incomplete => Ok(None),
            ReadsSection::Complete { count, bytes } => {
                let (count, bytes) = (*count, *bytes);
                let reads = ReadsIn::decode(&file[file.len() - bytes..])
                    .map_err(|e| format!("damaged: the reads blob: {e}"))?;
                if reads.len() != count {
                    return Err(format!(
                        "the reads line announces {count} read(s), the blob holds {}",
                        reads.len()
                    ));
                }
                Ok(Some(reads))
            }
        }
    }

    /// The reads that have an owner. `None`: the file does not list its reads, or the list is damaged.
    pub fn owned_reads<'f>(&self, file: &'f [u8]) -> Option<ReadsIn<'f>> {
        let mut reads = self.reads_in(file).ok()??;
        reads.keep_the_owned();
        Some(reads)
    }

    /// How many declarations the holes line tells of.
    pub fn holes_stated(&self) -> usize {
        (self.holes.as_ref()).map_or(0, |h| h.0.as_array().map_or(0, Vec::len))
    }

    /// Whether the file is of a module that was NOT ADMITTED WHOLE: it holds what was admitted, rows that stand for nothing in the kernel for the rest, and says which
    /// declarations those are.
    pub fn in_part(&self) -> bool {
        self.skipped.is_some() || !self.refused.is_empty()
    }

    /// Holds the interface to the two lines, as the body is held to the holes line and the axioms line, so that nothing comes in unadmitted and unreported: each row that stands for nothing in
    /// the kernel is of a declaration that the `skipped` line or the `refused` line names. (A constructor goes with its data type, a field with its record, a lifted definition with
    /// the declaration whose name begins its own.) So a file with neither line has no such row. The writer asks it of what it has written, and both loaders ask it before the rows enter the tables. (A run that leaves the file
    /// unopened reads no rows: there the writer's word stands, as for the axioms line.)
    pub fn states_what_its_rows_lack(&self) -> Result<(), String> {
        let rows = (self
            .interface()
            .and_then(|iface| iface["globals"].as_array()))
        .map_or(&[][..], |rows| rows);
        let skipped = self
            .skipped
            .iter()
            .flat_map(|line| line.0.as_array())
            .flatten();
        let stated: Vec<&str> = (skipped.filter_map(|report| report["name"].as_str()))
            .chain(self.refused.iter().map(String::as_str))
            .collect();
        for row in rows.iter().filter(|row| stands_for_nothing(row)) {
            let name = |row: &Value| row["name"].as_str().map(str::to_string);
            let owner = ["con", "field"]
                .iter()
                .find_map(|k| row["kind"].get(k)?.as_u64());
            let declared = match owner {
                Some(at) => rows.get(at as usize).and_then(name),
                None => name(row),
            }
            .ok_or("a row has no name")?;
            let lifted = row["kind"] == "lifted"
                && (stated.iter()).any(|d| {
                    declared
                        .strip_prefix(d)
                        .is_some_and(|rest| rest.starts_with('.'))
                });
            if !stated.contains(&declared.as_str()) && !lifted {
                return Err(format!(
                    "the row `{declared}` stands for nothing in the kernel, and neither the skipped line nor the refused line names it"
                ));
            }
        }
        Ok(())
    }
}

/// A header's `--@ reads` line ([`Stated::reads`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ReadsSection {
    /// the session that wrote the file did not record the module's reads
    #[default]
    Incomplete,
    /// `count` reads, encoded ([`crate::reads::encode_reads`]) in the last `bytes` bytes of the body region
    Complete { count: usize, bytes: usize },
}

impl ReadsSection {
    /// How many bytes at the end of the body region are the reads blob (0 when incomplete).
    pub fn bytes(&self) -> usize {
        match self {
            ReadsSection::Incomplete => 0,
            ReadsSection::Complete { bytes, .. } => *bytes,
        }
    }
}

/// One `--@ import` or `--@ saw` line: a module that the elaboration looked at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeenLine {
    pub module: String,
    /// the hash of its table then (`shallow_exports_hash`), for each view that the scope check went through or handed to a
    /// plug-in, or that such a view led into (`led_into`): the `pub` rows, all rows. `None` for any other view: what was asked
    /// of that by name is among the reads (`ReadKind::Named`)
    pub tables: [Option<String>; 2],
}

impl SeenLine {
    pub fn line(&self, key: &str) -> String {
        let [outside, whole] = self.tables.each_ref().map(|t| t.as_deref().unwrap_or("-"));
        format!("--@ {key} {} {outside} {whole}\n", self.module)
    }

    pub fn parse(val: &str) -> Option<SeenLine> {
        let mut parts = val.split(' ');
        let module = parts.next()?;
        let tables = [parts.next()?, parts.next()?].map(|t| (t != "-").then(|| t.to_string()));
        parts.next().is_none().then(|| SeenLine {
            module: module.to_string(),
            tables,
        })
    }
}

/// The limits a run elaborated a module under, as the module's artifact states them (one
/// `--@ limits` line; antt-elab's `artifact.rs`, VALIDITY): `antt_terms::store::Limits::max_steps` and
/// `max_bytes` of that run, and how many term nodes its session's arena had room for
/// (`Limits::arena_capacity`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MadeUnder {
    pub steps: u64,
    pub bytes: u64,
    pub nodes: u64,
    /// the file serves this very budget alone: its check met it, or a module beneath did, where the file is handed to later steps
    pub bytes_alone: bool,
}

impl MadeUnder {
    /// Whether a run under `limits` has this step limit, and at least this much of the two others; of the bytes exactly this much, if the line says `alone`. (Tactics size their work by the steps that are left, so more steps can give another term.)
    pub fn within(self, limits: MadeUnder) -> bool {
        let MadeUnder {
            steps,
            bytes,
            nodes,
            bytes_alone,
        } = self;
        let no_more = !bytes_alone || bytes == limits.bytes;
        steps == limits.steps && bytes <= limits.bytes && no_more && nodes <= limits.nodes
    }

    /// The `--@ limits` line that states this, with its line end.
    pub fn line(self) -> String {
        let MadeUnder {
            steps,
            bytes,
            nodes,
            bytes_alone,
        } = self;
        let alone = if bytes_alone { " alone" } else { "" };
        format!("--@ limits steps {steps} bytes {bytes}{alone} nodes {nodes}\n")
    }

    /// In the words of a message.
    pub fn in_words(self) -> String {
        let MadeUnder {
            steps,
            bytes,
            nodes,
            bytes_alone,
        } = self;
        let exactly = if bytes_alone { "exactly " } else { "" };
        format!("{steps} steps, {exactly}{bytes} bytes and an arena of {nodes} nodes")
    }

    /// What a file states that this run writes over one that stated `earlier`, held in every way
    /// but for this run's limits, and has the same bytes but for these lines: this entry, and before it those of `earlier` that
    /// serve a run which this one does not. The newest [`MadeUnder::KEPT`] are kept.
    pub fn beside(self, earlier: &[MadeUnder]) -> Vec<MadeUnder> {
        let mut all: Vec<MadeUnder> = (earlier.iter().copied())
            .filter(|e| !self.within(*e) || self.bytes_alone && !e.bytes_alone)
            .collect();
        all.push(self);
        all.split_off(all.len().saturating_sub(MadeUnder::KEPT))
    }

    /// The most entries a file states.
    pub const KEPT: usize = 8;

    pub fn parse_line(val: &str) -> Result<MadeUnder, String> {
        let mut words: Vec<&str> = val.split_ascii_whitespace().collect();
        let bytes_alone = words.get(4) == Some(&"alone");
        if bytes_alone {
            words.remove(4);
        }
        match words.as_slice() {
            ["steps", n, "bytes", m, "nodes", k] => match (n.parse(), m.parse(), k.parse()) {
                (Ok(steps), Ok(bytes), Ok(nodes)) => Ok(MadeUnder {
                    steps,
                    bytes,
                    nodes,
                    bytes_alone,
                }),
                _ => Err(format!("bad limits line: {val}")),
            },
            _ => Err(format!("bad limits line: {val}")),
        }
    }
}

/// The axioms that `line` lists, the value of the `rests-on` line of a checked file's head.
pub fn rested_on(line: &str) -> Result<Vec<RestedOn>, String> {
    let listed: Vec<(String, String)> =
        serde_json::from_str(line).map_err(|e| format!("bad rests-on line: {e}"))?;
    Ok((listed.into_iter())
        .map(|(module, name)| RestedOn { module, name })
        .collect())
}

/// The modules that `line` lists, the value of the `walked` line of a checked file's head: four words for each. `None`: it is ill made.
fn walked_on(line: &str) -> Option<Vec<Walked>> {
    let words: Vec<&str> = line.split_ascii_whitespace().collect();
    let mut all = Vec::with_capacity(words.len() / 4);
    for row in words.chunks(4) {
        let [module, start, end, how] = row else {
            return None;
        };
        all.push(Walked {
            module: (*module).into(),
            at: Span {
                start: start.parse().ok()?,
                end: end.parse().ok()?,
            },
            by: match *how {
                "n" => Led::ByName,
                "i" => Led::ByAnItem,
                _ => return None,
            },
        });
    }
    Some(all)
}

/// The `passes`, `applies` or `covers` line of `row`.
pub fn line_of_a_row(row: &Row, public: bool) -> String {
    let (spelling, public) = (&row.spelling, if public { "pub" } else { "own" });
    let Some((name, module)) = row.whole() else {
        return format!("--@ covers {public} {spelling}\n");
    };
    let kind = if module { "module" } else { "item" };
    match &row.gives {
        Some(gives) => format!("--@ applies {public} {kind} {spelling} {name} {gives}\n"),
        None => format!("--@ passes {public} {kind} {spelling} {name}\n"),
    }
}

/// Whether a row of an interface object stands for nothing in the kernel: its declaration was not admitted.
pub fn stands_for_nothing(row: &Value) -> bool {
    row["kernel"].get("unadmitted").is_some()
}

/// A row of a module's table, as far as the display asks.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Row {
    pub spelling: String,
    pub denotes: Denotes,
    pub public: bool,
    /// What its line gives, if anything, as `Gives` prints it. A row that gives just the module's own levels is there twice, once with `None`.
    pub gives: Option<String>,
}

/// What a row stands for. The kind is kept because a definition and a child of its module may have one whole name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Denotes {
    Item(Arc<str>),
    Module(Arc<str>),
    /// the spelling is a text that is covered by a member
    AMember,
}

impl Row {
    pub fn new(spelling: String, whole: Arc<str>, public: bool, module: bool) -> Row {
        let denotes = match module {
            true => Denotes::Module(whole),
            false => Denotes::Item(whole),
        };
        Row {
            spelling,
            denotes,
            public,
            gives: None,
        }
    }

    pub fn covers(text: String, public: bool) -> Row {
        Row {
            spelling: text,
            denotes: Denotes::AMember,
            public,
            gives: None,
        }
    }

    pub fn giving(self, gives: Option<String>) -> Row {
        Row { gives, ..self }
    }

    /// The whole name of what it denotes, and whether that is a module.
    pub fn whole(&self) -> Option<(&Arc<str>, bool)> {
        match &self.denotes {
            Denotes::Item(whole) => Some((whole, false)),
            Denotes::Module(whole) => Some((whole, true)),
            Denotes::AMember => None,
        }
    }

    pub fn is_an_item(&self) -> bool {
        matches!(self.denotes, Denotes::Item(_))
    }

    pub fn module(&self) -> Option<&Arc<str>> {
        self.whole().filter(|it| it.1).map(|it| it.0)
    }
}

/// An axiom that something rests on (`axioms_rested_on`). They are ordered by module, then by name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RestedOn {
    /// the name of the module that declares it; empty for a text that is no module
    pub module: String,
    /// its name as declared
    pub name: String,
}

impl RestedOn {
    /// As `ListedAxiom::whole_name`.
    pub fn whole_name(&self) -> String {
        match self.module.is_empty() {
            true => self.name.clone(),
            false => format!("{}.{}", self.module, self.name),
        }
    }
}

/// Reports of declarations, in the writer's own form but for these keys of each: `name`, `kind`, `span`, and of an axiom `rests_on`. A record of a refusal has another form.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ReportJson(pub serde_json::Value);
