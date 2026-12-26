// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The REUSE RULE's two halves (crate::incr; design note "Per-declaration reuse within a file"):
//! making a [`Record`] of a group this run elaborated and admitted (or, under `--allow-holes`, holds
//! by its signature: [`stands_by_its_signature`]), and INSTALLING a record in
//! place of elaborating a group: its kernel items, admitted on trust
//! (`crate::artifact::take_on_trust`), its table
//! rows, its report re-anchored to where the group now stands.
//! [`crate::session`] decides WHEN (key found, every read holds); this file is the HOW.

use crate::artifact::{binder_from_json, binder_json};
use crate::records::{ItemBlob, Record, RecordKey, ReportJson, Rows};
use crate::report::{Note, keys_sorted};
use crate::session::{AuxReport, DeclCounters, DeclReport, DeclSteps, Status};
use crate::span::Span;
use antt_formats::rows::AsJson as _;
use antt_terms::Globals;
use antt_terms::globals::ItemRef;
use antt_terms::syntax::DataId;
use serde_json::{Value, json};

/// A pack that was saved with records which this run made: where it lies, its module and library, and their keys.
#[derive(Debug)]
pub(crate) struct Saved(
    pub std::path::PathBuf,
    [String; 2],
    Vec<crate::records::RecordKey>,
);

pub(crate) type AllSaved = std::sync::Arc<std::sync::Mutex<Vec<Saved>>>;

impl Saved {
    /// Takes those records out of the file again. If nothing is left, or that fails, the file is removed.
    pub(crate) fn take_back(&self) -> std::io::Result<()> {
        let Saved(path, [module, library], made) = self;
        let mut pack = crate::records::Pack::read(path, module, library).0;
        made.iter().for_each(|it| pack.remove(it));
        match pack.is_empty() || pack.save(path).is_err() {
            true => std::fs::remove_file(path),
            false => Ok(()),
        }
    }
}

/// A file's record pack as a session holds it: where it lives, its contents, and whether it is to
/// be written back ([`PackFile::to_be_written`]).
#[derive(Debug)]
pub struct PackFile {
    pub path: std::path::PathBuf,
    pub pack: crate::records::Pack,
    /// this run added a record to the pack or took one out, or installed one after a mark was found
    /// old (`crate::records::Pack::marks_due`)
    pub dirty: bool,
    /// what this run spent on the pack, for the cache-debug line ([`PackStats`])
    pub stats: PackStats,
    /// In a run under `--allow-holes`: `session::key_prefix` of the same options without the flag.
    pub(crate) prefix_without_the_flag: Option<Vec<u8>>,
    /// the key that the group in hand has by that prefix
    pub(crate) key_without_the_flag: Option<crate::records::RecordKey>,
    /// the same, if the pack has a record under it and none under the run's own key
    pub(crate) found_without_the_flag: Option<crate::records::RecordKey>,
    /// the place of the pack, in a directory below the cache, that lent its records to this one: as text for a message
    pub(crate) lent_by: Option<String>,
    /// where [`PackFile::save`] notes what it has written
    pub(crate) saved: Option<AllSaved>,
    /// for this crate's tests: [`PackFile::save`] answers as if the pack's own read-back had refused it
    /// (`crate::session::FaultAt::PackNotReadBack`)
    #[cfg(test)]
    pub(crate) spoiled: bool,
}

/// One file's record-pack accounting for a run, reported under `ANTT_CACHE_DEBUG`. Not
/// counted anywhere here: the reads the scope checker and the elaborator record DURING a group's
/// elaboration, and an install's own time (a successful one's is charged to the group's first
/// declaration as kernel and elaboration time; a declined one's to nothing).
#[derive(Debug, Default, Clone, Copy)]
pub struct PackStats {
    /// groups installed from a record this run
    pub installed: usize,
    /// records made and put in the pack this run
    pub made: usize,
    /// always 0: a record whose install fails is declined, and its group is elaborated
    pub dropped: usize,
    /// reading and decoding the pack when the file's check starts
    pub open_micros: u64,
    /// per group, before it: computing its key and scope reads,
    /// finding a record and validating its reads (and printing the per-group cache-debug notes,
    /// which fire only when this accounting is itself shown)
    pub lookup_micros: u64,
    /// per group, after it: digesting its items' traces, sealing its reads, and — for an
    /// admitted group — encoding the record (items, report, rows)
    pub make_micros: u64,
    /// the pack's write at the end of the file (pruning, encoding, writing), when it was written;
    /// and the records and bytes it then holds
    pub save_micros: u64,
    pub written: bool,
    pub records: usize,
    pub bytes: usize,
}

impl PackFile {
    /// The pack at `path` for `module` of `library` — empty when there is none or it is not
    /// usable (`why` then says so, for the cache-debug line).
    pub fn open(
        path: std::path::PathBuf,
        module: &str,
        library: &str,
    ) -> (PackFile, Option<String>) {
        let started = std::time::Instant::now();
        let (pack, why) = crate::records::Pack::read(&path, module, library);
        let stats = PackStats {
            open_micros: started.elapsed().as_micros() as u64,
            ..PackStats::default()
        };
        (
            PackFile {
                path,
                pack,
                dirty: false,
                stats,
                prefix_without_the_flag: None,
                key_without_the_flag: None,
                found_without_the_flag: None,
                lent_by: None,
                saved: None,
                #[cfg(test)]
                spoiled: false,
            },
            why,
        )
    }

    /// Whether [`PackFile::save`] is to write: the pack is dirty, or this run used some of its records
    /// and it holds more than twice as many (`crate::records::Pack::overgrown`). Asked when the
    /// file's groups are through.
    pub fn to_be_written(&self) -> bool {
        self.dirty || self.pack.overgrown()
    }

    /// Write the pack back if it is [`PackFile::to_be_written`]. Returns the run's [`PackStats`],
    /// with the write's time, record count and size filled in when it wrote.
    pub fn save(mut self) -> std::io::Result<PackStats> {
        #[cfg(test)]
        if self.spoiled {
            let kind = std::io::ErrorKind::InvalidData;
            return Err(std::io::Error::new(kind, "a test's fault"));
        }
        if self.to_be_written() {
            let started = std::time::Instant::now();
            self.stats.bytes = self.pack.save(&self.path)?;
            self.stats.save_micros = started.elapsed().as_micros() as u64;
            self.stats.written = true;
            if let Some(all) = self.saved.as_ref().filter(|_| self.stats.made > 0) {
                let (of, made) = self.pack.made();
                let mut all = all.lock().expect("nothing unwinds under it");
                all.push(Saved(self.path.clone(), of, made));
            }
            self.stats.records = self.pack.len();
        }
        Ok(self.stats)
    }

    /// The bytes [`PackFile::save`] would write, for someone else to write them; `None` if it would
    /// write nothing.
    pub fn bytes(mut self) -> std::io::Result<Option<Vec<u8>>> {
        let mut bytes = None;
        if self.to_be_written() {
            self.pack.save_by(|b| {
                bytes = Some(b.to_vec());
                Ok(())
            })?;
        }
        Ok(bytes)
    }
}

/// Why a record was NOT installed ([`crate::session`]'s install). The names that the group had
/// declared have their rows still empty, and the caller has the kernel withdraw whatever of the
/// record's items went in, and elaborates the group instead.
#[derive(Debug)]
pub struct Declined(pub String);

/// Where a group's tables stood before it was admitted: what "the group's own" means for its
/// items, globals and reports.
#[derive(Clone, Debug)]
pub struct Before {
    /// the kernel items that the group has brought ([`crate::elab::Table::came_since`])
    pub items: Vec<ItemRef>,
    /// a mark of the elaborator's table: the group's rows are those entered since it
    /// ([`crate::elab::Table::entered_since`])
    pub rows: crate::elab::RowMark,
    pub decls: usize,
    /// of a group that was promised: its row, and the items that came with the promise, in their order
    pub promised: Option<(crate::ast::GlobalId, Vec<antt_terms::syntax::DefId>)>,
}

impl Before {
    fn rows<'t>(&'t self, table: &'t crate::elab::Table) -> &'t [crate::ast::GlobalId] {
        match &self.promised {
            Some((row, _)) => std::slice::from_ref(row),
            None => table.entered_since(self.rows),
        }
    }
}

/// The report of a group that gets a record, encoded for it: per declaration its name, kind,
/// span and notes (each its place, its kind's key and its words) RELATIVE to where the group begins (re-anchored at install: exact, since the
/// group's own text, and which of its nodes stands at which of its tickets, are part of its key), its step counts and peak store bytes (the recording run's — which, for a record another module's run wrote,
/// can differ widely from a run of this file's own: docs/tooling.md, admission order), what was solved late, the dearest calls of tactics and the elaborator's own work
/// with their places relative likewise, its metavariable counters, its auxiliary definitions with nothing printed of them, whether it stands in by its signature, and
/// then its goals, and whether it is an axiom. None of these kinds has errors, obligations or unadmitted dependencies, so none are
/// stored; `depends_on_holes` and `depends_on_axioms` are settled per run by the session's post-pass, never stored.
pub fn encode_reports(decls: &[DeclReport], origin: crate::span::Origin) -> ReportJson {
    // (whoever calls has seen to it that no place lies before the origin)
    let rel = |s: Span| {
        let nowhere = crate::span::Relative::Bytes(0, 0);
        s.relative_to(origin).unwrap_or(nowhere).json()
    };
    ReportJson(keys_sorted(Value::Array(
        decls
            .iter()
            .map(|d| {
                let mut row = json!({
                    "name": d.name,
                    "kind": d.kind.name(),
                    "span": rel(d.span),
                    "steps": [d.steps.elaboration, d.steps.kernel, d.steps.generated],
                    "largest": [d.steps.largest_task.elaboration, d.steps.largest_task.kernel],
                    "toil": [d.steps.toil.elaboration, d.steps.toil.kernel],
                    "phases": d.steps.phases.0,
                    "spent": d.spent.as_ref().map(|s| json!([s.of, s.unfolded])),
                    "late": d.spent.iter().flat_map(|s| &s.solved_late)
                        .map(|(what, at, steps)| json!([what, rel(*at), steps])).collect::<Vec<_>>(),
                    "calls": d.spent.iter().flat_map(|s| &s.tactic_calls)
                        .map(|it| json!([it.tactic, rel(it.at), it.steps, it.gave_the_term])).collect::<Vec<_>>(),
                    "own": d.spent.iter().flat_map(|s| &s.own_work).map(|row| json!([
                        row.doing,
                        row.whose.as_ref().map(|o| json!([o.kind.name(), o.head, o.binder, rel(o.site), o.describe])),
                        row.steps,
                        row.term,
                    ])).collect::<Vec<_>>(),
                    "memory": [
                        d.memory.elaboration_peak_bytes, d.memory.kernel_peak_bytes,
                        d.memory.elaboration_peak_charged_bytes, d.memory.kernel_peak_charged_bytes,
                    ],
                    "metas": [d.counters.metas_created, d.counters.metas_solved],
                    "notes": d.noted.iter().map(|n| json!([rel(n.at), n.kind.key(), n.words()])).collect::<Vec<_>>(),
                    "aux": d.auxiliary.iter().map(|a| json!([&*a.name, a.what, a.ty, a.body])).collect::<Vec<_>>(),
                    // (it stands in by its signature: [`stands_by_its_signature`]; or it is an axiom: [`is_an_axiom`]; else it is admitted)
                    "holed": d.stands_in_with_holes(),
                    "axiom": d.status == Status::Axiom,
                    "goals": d.goals.iter().map(|g| encode_goal(g, &rel)).collect::<Vec<_>>(),
                });
                if d.stands_in_refused() {
                    row["refused"] = true.into();
                }
                row
            })
            .collect(),
    )))
}

/// Whether a declaration is one a record or an artifact carries although it is not admitted: it
/// has holes (or is a member of a `mutual` block that has), stands in by its signature
/// (`--allow-holes`), and all its report holds beyond an admitted one's is the goals of plain
/// holes. (A probe `{! e !}` keeps an error as data, an undetermined implicit an obligation, of the declaration's or under a goal: such
/// a declaration is elaborated again every run.)
pub fn stands_by_its_signature(d: &DeclReport) -> bool {
    d.status == Status::HasHoles
        && d.assumed
        && d.signature == crate::report::Signature::Admitted
        && (d.goals.iter()).all(|g| g.probe.is_none() && g.decides.is_empty())
        && d.obligations.is_empty()
        && d.errors.is_empty()
        && d.depends_on_unadmitted.is_empty()
}

/// What the holes line of a checked file has of `d`, if anything: its report, if it has holes; its name and place, if it stands in with its body refused. (The refusal's words are in no file.)
pub(crate) fn for_the_holes_line(d: &DeclReport) -> Option<DeclReport> {
    let bare = || DeclReport {
        assumed: true,
        signature: crate::report::Signature::Admitted,
        ..DeclReport::new(d.name.clone(), d.kind, d.span, Status::Rejected)
    };
    (stands_by_its_signature(d).then(|| d.clone())).or_else(|| d.stands_in_refused().then(bare))
}

/// Whether a row is one that [`for_the_holes_line`] gives.
pub(crate) fn is_of_the_holes_line(d: &DeclReport) -> bool {
    stands_by_its_signature(d) || (d.stands_in_refused() && d.goals.is_empty())
}

/// Each row of `without`, a file's rows with no body, that stands in refused makes way for the row of its name in `amiss`, which has the refusal. False: one has none.
pub(crate) fn with_their_refusals(without: &mut [DeclReport], amiss: &mut Vec<DeclReport>) -> bool {
    for bare in without.iter_mut().filter(|d| d.stands_in_refused()) {
        let Some(at) = amiss.iter().position(|d| d.name == bare.name) else {
            return false;
        };
        *bare = DeclReport {
            span: bare.span,
            assumed: true,
            ..amiss.remove(at)
        };
    }
    true
}

/// Whether a declaration is an axiom as a record or an artifact carries one: the kernel holds it by its signature alone, and its
/// report holds nothing beyond an admitted one's.
pub fn is_an_axiom(d: &DeclReport) -> bool {
    d.status == Status::Axiom
        && d.assumed
        && d.signature == crate::report::Signature::Admitted
        && d.goals.is_empty()
        && d.obligations.is_empty()
        && d.errors.is_empty()
        && d.depends_on_unadmitted.is_empty()
}

/// Whether a declaration was refused by tactics that found no proof or met a bound of their own, and its report holds nothing else beyond an admitted one's: the refusal that a record
/// keeps.
pub(crate) fn is_refused_by_tactics(d: &DeclReport) -> bool {
    d.status == Status::Rejected
        && d.signature == crate::report::Signature::Admitted
        && !d.errors.is_empty()
        && (d.errors.iter()).all(crate::elab::error::ElabError::a_tactic_found_no_proof)
        && d.goals.is_empty()
        && d.obligations.is_empty()
        && d.depends_on_unadmitted.is_empty()
        && d.unfolding_help.is_none()
}

/// The report of a record that keeps a refusal: `decls` as bytes, a character for each, their tickets counted from the group's first. A place in the text is kept as it is, since words may
/// say its line: then `at`, where the group begins, is kept too. `None`: a place lies outside the group, or the report holds what is not carried.
fn encode_refused(
    decls: &[DeclReport],
    extent: &crate::incr::key::Extent,
    at: [usize; 3],
) -> Option<ReportJson> {
    use crate::span::{Placed, Relative};
    let (extent, written) = (
        extent.clone(),
        std::rc::Rc::new(std::cell::Cell::new(false)),
    );
    let noted = written.clone();
    let moving = move |[start, end]: [u32; 2]| {
        let place = Span { start, end };
        let place = match (place.placed(), place.relative_to(extent.origin())) {
            (Placed::Nowhere, _) => place,
            _ if !extent.holds(place) => return None,
            (_, Some(Relative::Ticket(k))) => Span::ticket(k as usize)?,
            _ => {
                noted.set(true);
                place
            }
        };
        Some([place.start, place.end])
    };
    let mut decls = decls.to_vec();
    for d in &mut decls {
        (d.reused, d.record) = (true, crate::session::RecordUse::NotAsked);
        (d.counters.elab_micros, d.counters.kernel_micros) = (0, 0);
    }
    let bytes = crate::wire::bytes_moving(&decls, Some(Box::new(moving)))?;
    crate::wire::value_of::<Vec<DeclReport>>(&bytes)?;
    Some(ReportJson(keys_sorted(json!({
        "refused": bytes.into_iter().map(char::from).collect::<String>(),
        "at": written.get().then_some(at),
        "room": crate::session::room_for_terms(),
    }))))
}

/// What [`encode_refused`] wrote, for the group that begins at `origin` now, and `at` in the text. `None`: the record keeps no refusal.
pub(crate) fn decode_refused(
    r: &ReportJson,
    origin: crate::span::Origin,
    at: [usize; 3],
) -> Option<Result<Vec<DeclReport>, String>> {
    let bytes = r.0.get("refused")?;
    if !r.0["at"].is_null() && r.0["at"] != json!(at) {
        return Some(Err(
            "the refusal names places in the text, and the group has moved".into(),
        ));
    }
    if r.0["room"].as_u64() < Some(crate::session::room_for_terms()) {
        return Some(Err("the refusal was worded with less room for terms".into()));
    }
    let moving = move |[start, end]: [u32; 2]| {
        let place = match (Span { start, end }).placed() {
            crate::span::Placed::Ticket(k) => crate::span::Relative::Ticket(k).at(origin)?,
            _ => Span { start, end },
        };
        Some([place.start, place.end])
    };
    let read = || {
        let bytes = bytes.as_str()?.chars().map(|c| u8::try_from(c).ok());
        let bytes = bytes.collect::<Option<Vec<u8>>>()?;
        let reports: Vec<DeclReport> = crate::wire::value_moving(&bytes, Some(Box::new(moving)))?;
        (reports.iter().all(is_refused_by_tactics)).then_some(reports)
    };
    Some(read().ok_or_else(|| "its refusal does not read back".to_string()))
}

/// Whether a declaration was PLAINLY SKIPPED, as a checked file keeps one: it was not checked to its end because it mentions names that were not admitted, each of
/// its errors is the plain refusal of such a mention ([`ElabError::of_a_name_that_was_not_admitted`]), and its report holds nothing else beyond an admitted one's. Any other
/// declaration that was not admitted is checked anew in every run: a skip with a goal, an obligation or a note (which may quote another declaration's refusal), or one that needs what is derived from
/// a refused declaration.
pub fn is_plainly_skipped(d: &DeclReport) -> bool {
    let plain = |e: &crate::elab::error::ElabError| {
        (e.name.as_deref()).is_some_and(|name| {
            *e == crate::elab::error::ElabError::of_a_name_that_was_not_admitted(
                e.span, name, e.arena,
            )
        })
    };
    d.status == Status::Skipped
        && !d.assumed
        && !d.errors.is_empty()
        && d.errors.iter().all(plain)
        && d.goals.is_empty()
        && d.obligations.is_empty()
        && d.noted.is_empty()
        && d.auxiliary.is_empty()
        && d.unfolding_help.is_none()
}

/// [`encode_reports`] of declarations that were plainly skipped ([`is_plainly_skipped`]): with how far each one's signature got, and for each of its errors the place, the name and
/// the arena.
pub fn encode_skipped(decls: &[DeclReport], origin: crate::span::Origin) -> ReportJson {
    let ReportJson(Value::Array(mut rows)) = encode_reports(decls, origin) else {
        unreachable!("a list of reports is encoded as a list")
    };
    for (row, d) in rows.iter_mut().zip(decls) {
        let nowhere = crate::span::Relative::Bytes(0, 0);
        let mentions = d.errors.iter().map(|e| {
            let at = e.span.relative_to(origin).unwrap_or(nowhere).json();
            json!([at, e.name.as_deref(), e.arena])
        });
        row["mentions"] = mentions.collect();
        row["signature"] = d.signature.name().into();
    }
    ReportJson(keys_sorted(Value::Array(rows)))
}

/// What [`encode_skipped`] wrote, read as [`decode_reports_over`] reads. Each report that comes out is of a declaration that was plainly skipped.
pub fn decode_skipped_over(
    r: &ReportJson,
    src: &str,
    tickets: usize,
) -> Result<Vec<DeclReport>, String> {
    let fits = |at: Span| at.is_a_place_of(src, tickets);
    decode_skipped(r, decode_reports_over(r, src, tickets)?, &fits)
}

/// [`decode_skipped_over`] where the module's source is not at hand, as [`decode_reports_unplaced`].
pub(crate) fn decode_skipped_unplaced(r: &ReportJson) -> Result<Vec<DeclReport>, String> {
    decode_skipped(r, decode_reports_unplaced(r)?, &|_| true)
}

/// `reports`, which were read from `r` as those of admitted declarations are, with what [`encode_skipped`] put beside them; `fits`: whether a place is one of the module's.
fn decode_skipped(
    r: &ReportJson,
    mut reports: Vec<DeclReport>,
    fits: &dyn Fn(Span) -> bool,
) -> Result<Vec<DeclReport>, String> {
    use crate::report::Signature;
    let rows = r.0.as_array().map_or(&[][..], |rows| rows);
    for (d, row) in reports.iter_mut().zip(rows) {
        let read = || -> Option<(Signature, Vec<crate::elab::error::ElabError>)> {
            let signature = [
                Signature::Admitted,
                Signature::HasHoles,
                Signature::Rejected,
            ]
            .into_iter()
            .find(|s| Some(s.name()) == row.get("signature").and_then(Value::as_str))?;
            let mentions = (row.get("mentions")?.as_array()?.iter()).map(|m| {
                let at = crate::span::Relative::of_json(m.get(0)?)?.at(Default::default())?;
                let arena = u32::try_from(m.get(2)?.as_u64()?).ok()?;
                fits(at).then(|| {
                    Some(
                        crate::elab::error::ElabError::of_a_name_that_was_not_admitted(
                            at,
                            m.get(1)?.as_str()?,
                            arena,
                        ),
                    )
                })?
            });
            Some((signature, mentions.collect::<Option<Vec<_>>>()?))
        };
        let (signature, errors) = read().ok_or("a skipped declaration's report is not in this build's form, or holds a position that is none of the module's source")?;
        (d.signature, d.errors, d.status) = (signature, errors, Status::Rejected);
        let blank = DeclReport::new(String::new(), d.kind, d.span, Status::Rejected);
        *d = std::mem::replace(d, blank).settled();
        if !is_plainly_skipped(d) {
            return Err(format!(
                "`{}` is listed as skipped, and its report is not that of a declaration that was plainly skipped",
                d.name
            ));
        }
    }
    Ok(reports)
}

/// What a run under `--allow-holes` says that a declaration rests on ([`DeclReport::depends_on_holes`], [`DeclReport::depends_on_axioms`]), with what tells the declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Resting {
    pub name: String,
    pub kind: crate::report::DeclKind,
    pub span: Span,
    pub on_holes: Vec<String>,
    pub on_axioms: Vec<String>,
}

/// Of `decls`, the rows of a module that states a hole or rests on one, as a run under `--allow-holes` has just given them: what each rests on that has no body, as one line of JSON. It
/// lists the rows that such a run has of the module on EVERY road, in the report's order: those that are not simply admitted (a hole's, an axiom's), and those under which a hole stands. (A run
/// that made the module from source also has a row for each other admitted declaration; a run that loaded it has not: so those are left out, and the line is the same whichever run makes
/// it.) Empty, and not `[]`, if there is none. No checked file holds this. It is for the module's line in the record of what
/// was judged, under whose deep mark it cannot have moved.
pub(crate) fn encode_resting(decls: &[DeclReport]) -> String {
    // (told from the text's beginning, which every place can be)
    let nowhere = crate::span::Relative::Bytes(0, 0);
    let rows: Vec<Value> = (decls.iter())
        .filter(|d| {
            let simply_admitted = d.status == Status::Admitted && !d.assumed;
            !simply_admitted || !d.depends_on_holes.is_empty()
        })
        .map(|d| {
            let at = d.span.relative_to(Default::default()).unwrap_or(nowhere);
            json!([
                d.name,
                d.kind.name(),
                at.json(),
                d.depends_on_holes,
                d.depends_on_axioms
            ])
        })
        .collect();
    match rows.is_empty() {
        true => String::new(),
        false => Value::Array(rows).to_string(),
    }
}

/// What [`encode_resting`] wrote. Each place is one of the module's, whose source is `src` and which has `tickets` tickets. `None`: it is not in this build's form.
pub(crate) fn decode_resting(line: &str, src: &str, tickets: usize) -> Option<Vec<Resting>> {
    if line.is_empty() {
        return Some(Vec::new());
    }
    let names = |list: &Value| -> Option<Vec<String>> {
        (list.as_array()?.iter())
            .map(|n| Some(n.as_str()?.to_string()))
            .collect()
    };
    let rows: Value = serde_json::from_str(line).ok()?;
    (rows.as_array()?.iter())
        .map(|row| {
            let span = crate::span::Relative::of_json(row.get(2)?)?.at(Default::default())?;
            Some(Resting {
                name: row.get(0)?.as_str()?.to_string(),
                kind: crate::report::DeclKind::from_name(row.get(1)?.as_str()?)?,
                span: Some(span).filter(|at| at.is_a_place_of(src, tickets))?,
                on_holes: names(row.get(3)?)?,
                on_axioms: names(row.get(4)?)?,
            })
        })
        .collect()
}

/// Puts `resting` into `rows`, a module's rows as its line's other strings gave them, and puts all in order: by place, and at one place by `resting`, which has the order of the report that
/// the line was made of. (A host may declare two things at one place.) A declaration that has a row already, by name and place, is told what it rests on: one with a hole can rest on
/// another hole. Any other gets the row that a run gives an admitted declaration of a module which it has loaded for its holes.
pub(crate) fn with_what_they_rest_on(rows: &mut Vec<DeclReport>, resting: Vec<Resting>) {
    // (every line of the record of the runs without `--allow-holes`)
    if resting.is_empty() {
        rows.sort_by_key(|d| d.span.start);
        return;
    }
    // (Of two rows with one name at one place each is met once, in their order.)
    let mut had: crate::hash::Map<(String, Span), std::collections::VecDeque<usize>> =
        Default::default();
    for (at, d) in rows.iter().enumerate() {
        had.entry((d.name.clone(), d.span))
            .or_default()
            .push_back(at);
    }
    // (a row that the list lacks would come after those at its place that the list has; the list of a line that this build wrote lacks none)
    let mut nth = vec![usize::MAX; rows.len()];
    for (n, r) in resting.into_iter().enumerate() {
        let met = (had.get_mut(&(r.name.clone(), r.span))).and_then(|at| at.pop_front());
        let at = met.unwrap_or_else(|| {
            rows.push(DeclReport {
                signature: crate::report::Signature::Admitted,
                reused: true,
                ..DeclReport::new(r.name, r.kind, r.span, Status::Admitted)
            });
            nth.push(n);
            rows.len() - 1
        });
        nth[at] = n;
        (rows[at].depends_on_holes, rows[at].depends_on_axioms) = (r.on_holes, r.on_axioms);
    }
    let mut keyed: Vec<(usize, DeclReport)> = nth.into_iter().zip(rows.drain(..)).collect();
    keyed.sort_by_key(|(n, d)| (d.span.start, *n));
    rows.extend(keyed.into_iter().map(|(_, d)| d));
}

fn encode_shown(s: &crate::report::Shown) -> Value {
    match &s.stated {
        None => json!([s.glued, s.normal, s.cut]),
        Some(stated) => json!([s.glued, s.normal, s.cut, stated]),
    }
}

fn decode_shown(v: &Value) -> Option<crate::report::Shown> {
    let a = v.as_array()?;
    Some(crate::report::Shown {
        glued: a.first()?.as_str()?.to_string(),
        normal: opt_str(a.get(1)?)?,
        cut: a.get(2)?.as_bool()?,
        stated: a.get(3).map_or(Some(None), opt_str)?,
    })
}

/// `null` or a string; `None` for anything else.
fn opt_str(v: &Value) -> Option<Option<String>> {
    match v {
        Value::Null => Some(None),
        Value::String(s) => Some(Some(s.clone())),
        _ => None,
    }
}

/// `null` or what `f` reads; `None` when `f` refuses it.
fn opt<T>(v: &Value, f: impl Fn(&Value) -> Option<T>) -> Option<Option<T>> {
    match v {
        Value::Null => Some(None),
        v => f(v).map(Some),
    }
}

/// A plain hole's goal ([`stands_by_its_signature`]), its position put through `rel`.
fn encode_goal(g: &crate::report::Goal, rel: &dyn Fn(Span) -> Value) -> Value {
    let entry = |e: &crate::report::Entry| {
        let (ty, value) = (e.ty.as_ref(), e.value.as_ref());
        json!([
            e.name,
            e.kind.name(),
            ty.map(encode_shown),
            value.map(encode_shown),
            e.in_scope,
            e.note,
            e.ty_lines,
            e.value_lines,
            e.value_is_spare,
        ])
    };
    let mut o = json!({
        "id": g.id,
        "name": g.name,
        "span": rel(g.span),
        "context": g.context.iter().map(entry).collect::<Vec<_>>(),
        "cofibration": g.cofibration,
        "goal": g.goal.as_ref().map(encode_shown),
        "boundary": g.boundary.iter().map(|f| json!([
            f.face, f.term.as_ref().map(encode_shown), f.is_the_call, f.lines,
        ])).collect::<Vec<_>>(),
        "unreachable": g.unreachable,
        "normal_note": g.normal_note,
        "computed": g.computed,
        "by_shape": (g.by_shape.as_ref())
            .map(|laid| json!([laid.lines, laid.whole, laid.out_of_scope, laid.in_marks])),
        "stated_lines": g.stated_lines,
        "unfolded_lines": g.unfolded_lines,
        "shows": g.shows.iter().map(|h| json!([h.number, h.name, rel(h.at)])).collect::<Vec<_>>(),
        "waiting": g.waiting.iter().map(|w| json!([rel(w.site), w.text])).collect::<Vec<_>>(),
    });
    // (most goals have neither list, and then no key)
    if !(g.opened.is_empty() && g.opened_left_out == 0 && g.records.is_empty()) {
        let opened: Vec<Value> = g.opened.iter().map(entry).collect();
        let record = |r: &crate::report::RecordInScope| {
            let field = |f: &crate::report::FieldLine| {
                let implicit: Vec<Value> = f.implicit.iter().map(binder_json).collect();
                json!([f.labels, encode_shown(&f.ty), implicit])
            };
            let fields: Vec<Value> = r.fields.iter().map(field).collect();
            // (Each path is kept as its length, one digit, and its last label: the labels before that are the first ones of the path before it.)
            let path = |p: &Vec<String>| format!("{}{}", p.len(), p.last().expect("a label"));
            let paths: Vec<String> = r.paths.iter().map(path).collect();
            let paths = (paths, r.paths_are_whole, &r.lent);
            json!([r.variable, r.module, r.record, fields, r.left_out, paths])
        };
        let records: Vec<Value> = g.records.iter().map(record).collect();
        o["beside"] = json!([opened, g.opened_left_out, records]);
    }
    if g.counted {
        o["counted"] = true.into();
    }
    if g.left_blank {
        o["left_blank"] = true.into();
    }
    if !g.unfolding.is_empty() {
        o["unfolding"] = json!(g.unfolding);
    }
    if !g.uses.is_empty() {
        let line = |u: &crate::message::Import| json!([u.path, u.behind_package, u.names]);
        o["uses"] = g.uses.iter().map(line).collect();
    }
    if !g.stated_from.is_empty() {
        o["stated_from"] = json!(g.stated_from);
    }
    if let Some(all) = &g.projections {
        o["projections"] = all.iter().map(|p| json!([p.variable, p.labels])).collect();
    }
    o
}

/// Whether a goal of `reports` ([`encode_reports`]) was only counted.
pub(crate) fn counts_goals(reports: &ReportJson) -> bool {
    fn list(of: &Value) -> impl Iterator<Item = &Value> {
        of.as_array().into_iter().flatten()
    }
    (list(&reports.0).flat_map(|d| list(&d["goals"]))).any(|g| g.get("counted").is_some())
}

fn decode_goal(v: &Value, abs: &dyn Fn(&Value) -> Option<Span>) -> Option<crate::report::Goal> {
    use crate::report::{Entry, EntryKind, Face, Goal};
    let lines = |list: &Value| {
        (list.as_array()?.iter())
            .map(|line| Some(line.as_str()?.to_string()))
            .collect::<Option<Vec<_>>>()
    };
    let nothing = json!([[], 0, []]);
    let beside = v.get("beside").unwrap_or(&nothing);
    let entries = |list: &Value| {
        (list.as_array()?.iter())
            .map(|e| {
                let e = e.as_array()?;
                let kind = e.get(1)?.as_str()?;
                Some(Entry {
                    name: e.first()?.as_str()?.to_string(),
                    kind: [
                        EntryKind::Term,
                        EntryKind::Dim,
                        EntryKind::Cof,
                        EntryKind::Prf,
                        EntryKind::Def,
                    ]
                    .into_iter()
                    .find(|k| k.name() == kind)?,
                    ty: opt(e.get(2)?, decode_shown)?,
                    value: opt(e.get(3)?, decode_shown)?,
                    in_scope: e.get(4)?.as_bool()?,
                    note: opt_str(e.get(5)?)?,
                    ty_lines: opt(e.get(6)?, lines)?,
                    value_lines: opt(e.get(7)?, lines)?,
                    value_is_spare: e.get(8)?.as_bool()?,
                })
            })
            .collect::<Option<Vec<_>>>()
    };
    Some(Goal {
        id: v.get("id")?.as_str()?.to_string(),
        name: opt_str(v.get("name")?)?,
        span: abs(v.get("span")?)?,
        context: entries(v.get("context")?)?,
        opened: entries(beside.get(0)?)?,
        opened_left_out: u32::try_from(beside.get(1)?.as_u64()?).ok()?,
        records: (beside.get(2)?.as_array()?.iter())
            .map(|r| {
                let field = |f: &Value| {
                    Some(crate::report::FieldLine {
                        labels: lines(f.get(0)?)?,
                        ty: decode_shown(f.get(1)?)?,
                        implicit: (f.get(2)?.as_array()?.iter().map(binder_from_json))
                            .collect::<Option<_>>()?,
                    })
                };
                Some(crate::report::RecordInScope {
                    variable: r.get(0)?.as_str()?.into(),
                    module: r.get(1)?.as_str()?.into(),
                    record: r.get(2)?.as_str()?.into(),
                    fields: (r.get(3)?.as_array()?.iter().map(field)).collect::<Option<_>>()?,
                    left_out: u32::try_from(r.get(4)?.as_u64()?).ok()?,
                    paths: (lines(r.get(5)?.get(0)?)?.iter())
                        .scan(Vec::new(), |way: &mut Vec<String>, path| {
                            let (length, label) = path.split_at_checked(1)?;
                            way.truncate(length.parse::<usize>().ok()?.checked_sub(1)?);
                            way.push(label.to_string());
                            Some(way.clone())
                        })
                        .collect(),
                    paths_are_whole: r.get(5)?.get(1)?.as_bool()?,
                    lent: lines(r.get(5)?.get(2)?)?,
                })
            })
            .collect::<Option<Vec<_>>>()?,
        unfolding: v.get("unfolding").map_or(Some(Vec::new()), lines)?,
        cofibration: opt_str(v.get("cofibration")?)?,
        goal: opt(v.get("goal")?, decode_shown)?,
        boundary: (v.get("boundary")?.as_array()?.iter())
            .map(|f| {
                let f = f.as_array()?;
                Some(Face {
                    face: f.first()?.as_str()?.to_string(),
                    term: opt(f.get(1)?, decode_shown)?,
                    is_the_call: f.get(2)?.as_bool()?,
                    lines: opt(f.get(3)?, lines)?,
                })
            })
            .collect::<Option<Vec<_>>>()?,
        probe: None,
        unreachable: opt_str(v.get("unreachable")?)?,
        normal_note: opt_str(v.get("normal_note")?)?,
        computed: opt_str(v.get("computed")?)?,
        by_shape: opt(v.get("by_shape")?, |laid| {
            let laid = laid.as_array()?;
            let names = |list: &Value| {
                (list.as_array()?.iter())
                    .map(|name| Some(name.as_str()?.to_string()))
                    .collect::<Option<Vec<_>>>()
            };
            Some(crate::report::ByShape {
                lines: (laid.first()?.as_array()?.iter())
                    .map(|line| Some(line.as_str()?.to_string()))
                    .collect::<Option<Vec<_>>>()?,
                whole: laid.get(1)?.as_bool()?,
                out_of_scope: names(laid.get(2)?)?,
                in_marks: names(laid.get(3)?)?,
            })
        })?,
        stated_lines: opt(v.get("stated_lines")?, lines)?,
        unfolded_lines: opt(v.get("unfolded_lines")?, lines)?,
        uses: (v["uses"].as_array().into_iter().flatten())
            .map(|u| {
                let (path, rooted) = (u.get(0)?.as_str()?, u.get(1)?.as_bool()?);
                let applied = (path.strip_prefix('(')).and_then(|it| it.strip_suffix("})"));
                let (path, levels) = match applied.and_then(|it| it.split_once(" {")) {
                    Some((path, levels)) => {
                        let path = path
                            .strip_prefix("package.")
                            .filter(|_| rooted)
                            .unwrap_or(path);
                        (antt_text::atoms::canonical(path), Some(levels.trim()))
                    }
                    None => (path.into(), None),
                };
                let names = lines(u.get(2)?)?;
                Some(crate::message::Import::supposed(
                    &path, levels, rooted, names,
                ))
            })
            .collect::<Option<_>>()?,
        stated_from: opt(&v["stated_from"], lines)?.unwrap_or_default(),
        projections: opt(&v["projections"], |all| {
            let one = |p: &Value| {
                Some(crate::report::Projection {
                    variable: p.get(0)?.as_str()?.to_string(),
                    labels: lines(p.get(1)?)?,
                })
            };
            all.as_array()?.iter().map(one).collect()
        })?,
        shows: (v.get("shows")?.as_array()?.iter())
            .map(|h| {
                let h = h.as_array()?;
                Some(crate::report::ShownHole {
                    number: u32::try_from(h.first()?.as_u64()?).ok()?,
                    name: opt_str(h.get(1)?)?,
                    at: abs(h.get(2)?)?,
                })
            })
            .collect::<Option<Vec<_>>>()?,
        waiting: (v.get("waiting")?.as_array()?.iter())
            .map(|w| {
                let w = w.as_array()?;
                Some(crate::report::Waiting {
                    site: abs(w.first()?)?,
                    text: w.get(1)?.as_str()?.to_string(),
                })
            })
            .collect::<Option<Vec<_>>>()?,
        // ([`stands_by_its_signature`])
        decides: Vec::new(),
        // (such a goal comes with a refusal or with a probe, and a record keeps neither)
        met_before_a_stop: false,
        left_blank: v["left_blank"] == true,
        counted: v.get("counted").is_some(),
        parts: Default::default(),
    })
}

/// The reports of an installed group, back from [`encode_reports`]'s form with positions moved
/// to `origin` (where the group begins now, in the file `tk` views) and the wall-clock counters
/// zero (the caller charges the install's time). `Err` (the record is then not used, and the
/// words say why) when the encoding is not the one this build writes, or when a position in it,
/// moved to `origin`, does not fit 32 bits or is neither a range of the file's text on character
/// boundaries nor a ticket of its table ([`crate::scope::Toks::is_a_place`]). A report's positions are turned into lines and
/// columns by slicing the text there ([`crate::span::LineMap::line_col`]), which for an offset
/// inside a character or past the end names another place (and fails a debug assertion in a
/// build that has those on); and a record pack, like an artifact's notes line, is only as honest as
/// whoever wrote the cache directory. (The rows a record re-enters carry declaration sites too:
/// an install holds those against the text the same way, `crate::records::Rows::sites_fit`.)
pub fn decode_reports(
    r: &ReportJson,
    origin: crate::span::Origin,
    tk: crate::scope::Toks<'_>,
) -> Result<Vec<DeclReport>, String> {
    // (the first position that does not fit, in words: the decoding below stops at it)
    let misplaced = std::cell::RefCell::new(None);
    let abs = |v: &Value| -> Option<Span> {
        v.as_array()?;
        let span = crate::span::Relative::of_json(v).and_then(|rel| rel.at(origin));
        let span = span.filter(|s| tk.is_a_place(*s));
        if span.is_none() {
            *misplaced.borrow_mut() = Some(format!(
                "its report has a position, {v} counted from where the group begins, that is no range of this file's text (past its end, or inside a character) and no ticket of its table"
            ));
        }
        span
    };
    let decoded = decode_reports_with(r, &abs);
    match misplaced.into_inner() {
        Some(why) => Err(why),
        None => decoded.ok_or_else(|| "its report is not in this build's form".to_string()),
    }
}

/// [`decode_reports`] for reports whose positions count bytes of `src`, a module's whole source, or are among the first `tickets` tickets of its
/// table (what a checked artifact keeps of its declarations that stand by their signatures).
pub fn decode_reports_over(
    r: &ReportJson,
    src: &str,
    tickets: usize,
) -> Result<Vec<DeclReport>, String> {
    let abs = |v: &Value| -> Option<Span> {
        let span = crate::span::Relative::of_json(v)?.at(Default::default())?;
        span.is_a_place_of(src, tickets).then_some(span)
    };
    decode_reports_with(r, &abs).ok_or_else(|| {
        "its reports are not in this build's form, or hold a position that is none of the module's source".to_string()
    })
}

/// [`decode_reports_over`] where the module's source is not at hand: each position is read, and held to nothing. For a listing of what a checked
/// file states ([`crate::artifact::Header::json`]), never for a report whose places are turned into lines and columns.
pub(crate) fn decode_reports_unplaced(r: &ReportJson) -> Result<Vec<DeclReport>, String> {
    let abs = |v: &Value| crate::span::Relative::of_json(v)?.at(Default::default());
    decode_reports_with(r, &abs).ok_or_else(|| {
        "its reports are in another build's form: read this file with the antt that wrote it"
            .to_string()
    })
}

/// [`decode_reports`]'s walk over the encoding, positions read by `abs`.
fn decode_reports_with(
    r: &ReportJson,
    abs: &dyn Fn(&Value) -> Option<Span>,
) -> Option<Vec<DeclReport>> {
    let mut out = Vec::with_capacity(r.0.as_array()?.len());
    for d in r.0.as_array()? {
        let steps = d.get("steps")?.as_array()?;
        let memory = d.get("memory")?.as_array()?;
        let metas = d.get("metas")?.as_array()?;
        let goals = (d.get("goals")?.as_array()?.iter())
            .map(|g| decode_goal(g, abs))
            .collect::<Option<Vec<_>>>()?;
        let holed = d.get("holed")?.as_bool()?;
        let axiom = d.get("axiom")?.as_bool()?;
        let refused = d.get("refused").is_some();
        // (an admitted declaration has no goal, nor has an axiom, which has no hole either)
        if (!holed && !goals.is_empty()) || (holed && axiom) || (refused && (holed || axiom)) {
            return None;
        }
        let mut report = DeclReport {
            name: d.get("name")?.as_str()?.to_string(),
            kind: crate::report::DeclKind::from_name(d.get("kind")?.as_str()?)?,
            span: abs(d.get("span")?)?,
            signature: crate::report::Signature::Admitted,
            status: match (holed, axiom) {
                (true, _) => Status::HasHoles,
                (false, true) => Status::Axiom,
                (false, false) if refused => Status::Rejected,
                (false, false) => Status::Admitted,
            },
            steps: DeclSteps {
                elaboration: steps.first()?.as_u64()?,
                kernel: steps.get(1)?.as_u64()?,
                generated: steps.get(2)?.as_u64()?,
                largest_task: {
                    let largest = d.get("largest")?.as_array()?;
                    crate::session::LargestTask {
                        elaboration: largest.first()?.as_u64()?,
                        kernel: largest.get(1)?.as_u64()?,
                    }
                },
                toil: {
                    // (null: no task reported toil; any other non-number makes the record unreadable)
                    let toil = d.get("toil")?.as_array()?;
                    let read = |v: &serde_json::Value| match v {
                        serde_json::Value::Null => Some(None),
                        v => v.as_u64().map(Some),
                    };
                    crate::session::Toil {
                        elaboration: read(toil.first()?)?,
                        kernel: read(toil.get(1)?)?,
                    }
                },
                phases: {
                    let mut phases = crate::elab::PhaseSteps::default();
                    let kept = d.get("phases")?.as_array()?;
                    if kept.len() != phases.0.len() {
                        return None;
                    }
                    for (to, from) in phases.0.iter_mut().zip(kept) {
                        *to = from.as_u64()?;
                    }
                    phases
                },
            },
            spent: match d.get("spent") {
                None | Some(Value::Null) => None,
                Some(kept) => {
                    let (of, unfolded) = serde_json::from_value(kept.clone()).ok()?;
                    let row = |r: &Value| {
                        let r = r.as_array()?;
                        let what = r.first()?.as_str()?.to_string();
                        Some((what, abs(r.get(1)?)?, r.get(2)?.as_u64()?))
                    };
                    let call = |r: &Value| {
                        let (tactic, at, steps) = row(r)?;
                        Some(crate::elab::DearCall {
                            tactic,
                            at,
                            steps,
                            gave_the_term: r.get(3)?.as_bool()?,
                        })
                    };
                    let rows = |key| Some(d.get(key)?.as_array()?.iter());
                    let own = |r: &Value| {
                        let (doing, whose, steps, term): (_, Option<(String, _, _, _, _)>, _, _) =
                            serde_json::from_value(r.clone()).ok()?;
                        let whose = match whose {
                            None => None,
                            Some((kind, head, binder, site, describe)) => {
                                Some(crate::report::Origin {
                                    kind: crate::report::OriginKind::from_name(&kind)?,
                                    head,
                                    binder,
                                    from: None,
                                    site: abs(&site)?,
                                    describe,
                                })
                            }
                        };
                        Some(crate::report::OwnRow {
                            doing,
                            whose,
                            steps,
                            term,
                        })
                    };
                    Some(Box::new(crate::elab::Spent {
                        own_work: d
                            .get("own")?
                            .as_array()?
                            .iter()
                            .map(own)
                            .collect::<Option<_>>()?,
                        of,
                        unfolded,
                        solved_late: rows("late")?.map(row).collect::<Option<_>>()?,
                        tactic_calls: rows("calls")?.map(call).collect::<Option<_>>()?,
                    }))
                }
            },
            memory: crate::session::DeclMemory {
                elaboration_peak_bytes: memory.first()?.as_u64()?,
                kernel_peak_bytes: memory.get(1)?.as_u64()?,
                elaboration_peak_charged_bytes: memory.get(2)?.as_u64()?,
                kernel_peak_charged_bytes: memory.get(3)?.as_u64()?,
            },
            counters: DeclCounters {
                metas_created: u32::try_from(metas.first()?.as_u64()?).ok()?,
                metas_solved: u32::try_from(metas.get(1)?.as_u64()?).ok()?,
                elab_micros: 0,
                kernel_micros: 0,
            },
            goals,
            obligations: Vec::new(),
            errors: Vec::new(),
            depends_on_unadmitted: Vec::new(),
            assumed: holed || axiom || refused,
            depends_on_holes: Vec::new(),
            depends_on_refused: Vec::new(),
            depends_on_axioms: Vec::new(),
            // (spelled below)
            notes: Vec::new(),
            noted: (d.get("notes")?.as_array()?.iter())
                .map(|n| {
                    let [at, kind, words] = n.as_array()?.as_slice() else {
                        return None;
                    };
                    let kind = crate::report::NoteKind::of_key(kind.as_str()?)?;
                    Some(Note::new(abs(at)?, kind, words.as_str()?))
                })
                .collect::<Option<Vec<_>>>()?,
            auxiliary: d
                .get("aux")?
                .as_array()?
                .iter()
                .map(|a| {
                    let a = a.as_array()?;
                    let s = |i: usize| Some(AuxReport::words(a.get(i)?.as_str()?));
                    Some(AuxReport {
                        name: a.first()?.as_str()?.into(),
                        what: s(1)?,
                        ty: s(2)?,
                        body: s(3)?,
                    })
                })
                .collect::<Option<Vec<_>>>()?,
            reused: true,
            // (whoever installs the record says where it came from: session/recorded.rs `admit_recorded`)
            record: crate::session::RecordUse::NotAsked,
            // (of refusals alone)
            unfolding_help: None,
            // (no record holds it: it is worked out where a definition is elaborated)
            block_use: None,
        };
        report.notes = report.noted.iter().map(Note::spelled).collect();
        // (a session keeps millions of these lists, most with one entry)
        crate::hash::fit(&mut report.auxiliary);
        crate::hash::fit(&mut report.noted);
        out.push(report);
    }
    Some(out)
}

/// Every source position that a report holds.
pub(crate) fn positions(d: &DeclReport) -> impl Iterator<Item = Span> + '_ {
    std::iter::once(d.span)
        .chain(d.noted.iter().map(|n| n.at))
        .chain(d.goals.iter().map(|g| g.span))
        .chain(
            d.goals
                .iter()
                .flat_map(|g| g.waiting.iter().map(|w| w.site)),
        )
        .chain((d.spent.iter()).flat_map(|s| s.solved_late.iter().map(|c| c.1)))
        .chain((d.spent.iter()).flat_map(|s| s.tactic_calls.iter().map(|c| c.at)))
        .chain(
            (d.spent.iter().flat_map(|s| &s.own_work))
                .filter_map(|row| Some(row.whose.as_ref()?.site)),
        )
}

/// The kernel items a group added (definitions, data declarations and records from `before` up)
/// in an order they can be admitted again one by one.
pub fn group_items(g: &Globals, before: &Before) -> Option<Vec<ItemRef>> {
    let own = crate::artifact::Own::of(before.items.iter().copied());
    let since = crate::artifact::module_items(g, &own, &|_| None).ok()?;
    let promised = before.promised.iter().flat_map(|(_, items)| items);
    Some(promised.map(|d| ItemRef::Def(*d)).chain(since).collect())
}

/// Why a group gets no record; nothing is cached for it and it is elaborated again next run.
#[derive(Debug)]
pub enum NoRecord {
    /// records do not carry a group like this one, or its items do not encode
    Unrecordable(String),
    /// its encoded items did not read back as the checked ones (`antt_text::binary::read_back`), or
    /// its rows are ones an install would refuse (`crate::artifact::interface_of`): a bug in antt's
    /// writer or reader, never the user's
    NotReadBack(String),
}

impl From<String> for NoRecord {
    fn from(why: String) -> NoRecord {
        NoRecord::Unrecordable(why)
    }
}

impl From<&str> for NoRecord {
    fn from(why: &str) -> NoRecord {
        NoRecord::Unrecordable(why.to_string())
    }
}

/// The record of a group this run elaborated and ADMITTED: its items encoded in antt-text's
/// binary form and read back (`antt_text::binary::read_back`), its rows, its reports;
/// `own_prefix` is the module's kernel-name prefix, which an install
/// requires of every item and the read-back therefore does too. With `refused_at`, where the group begins in the text: the record of a refusal that is kept ([`is_refused_by_tactics`]).
pub fn make_record(
    key: antt_text::hash::Digest,
    reads: std::sync::Arc<[crate::records::Read]>,
    g: &Globals,
    table: &crate::elab::Table,
    scope_globals: &crate::scope::GlobalTable,
    before: &Before,
    decls: &[DeclReport],
    file: crate::scope::FileId,
    extent: crate::incr::key::Extent,
    (encode, lists): (crate::artifact::ItemEncoder, &antt_text::binary::NodeLists),
    own_prefix: &str,
    refused_at: Option<[usize; 3]>,
) -> Result<Record, NoRecord> {
    let origin = extent.origin();
    let report = match refused_at {
        None => None,
        Some(at) => Some(encode_refused(decls, &extent, at).ok_or(
            "its refusal names a place outside the group, or holds what no record carries",
        )?),
    };
    // what the report encoding leaves out must BE empty for an admitted group, and every
    // position must lie within the group's own text (`extent`: its first byte to the end of its
    // last token) or among its own tickets — checked, not assumed: both are part of the group's key, so a position in
    // them is a position of the same thing wherever the group stands at a later install
    for d in decls {
        let admitted = d.status == Status::Admitted
            && d.signature == crate::report::Signature::Admitted
            && !d.assumed
            && d.goals.is_empty()
            && d.obligations.is_empty()
            && d.errors.is_empty()
            && d.depends_on_unadmitted.is_empty();
        if !admitted && !stands_by_its_signature(d) && !is_an_axiom(d) && report.is_none() {
            return Err(format!(
                "declaration {} is neither admitted, nor an axiom, nor standing in by its signature with plain holes (it has an error, an obligation, an unadmitted dependency or a probe, or was not admitted by its signature): a record keeps no such report",
                d.name
            )
            .into());
        }
        let spans = || positions(d);
        if spans().any(|s| s.relative_to(origin).is_none()) {
            return Err(format!("declaration {} has a position before its group", d.name).into());
        }
        if spans().any(|s| !extent.holds(s)) {
            return Err(format!(
                "declaration {} has a position outside its group's own text and tickets: a bug in antt, please report it (the declaration is elaborated again on every run until then)",
                d.name
            )
            .into());
        }
    }
    // a member declared in a `module _` block of ANOTHER file cannot be recorded: rows keep a block's
    // number but not its file, and on install the number would denote a block of THIS file. None is known
    for &row in before.rows(table) {
        let gl = table.get(row);
        if gl
            .module
            .blocks
            .iter()
            .any(|(b, _, _)| b.file != gl.site.file)
            || gl.module.blocks.iter().any(|(b, _, _)| b.file != file)
        {
            return Err(format!(
                "{} is declared in a `mod _` block that is not in this file: a bug in antt, please report it (the declaration is elaborated again on every run until then)",
                gl.name
            )
            .into());
        }
        if gl.site.file != file {
            return Err(format!("{} has a site in another file", gl.name).into());
        }
        // (an install declines a record that has a row for an item its own group did not add)
        use crate::elab::KernelRef;
        let came = |it: ItemRef| before.items.binary_search(&it).is_ok();
        let brought = match gl.kernel {
            KernelRef::Def(d) | KernelRef::Sealed(d) | KernelRef::Field(d) => {
                came(ItemRef::Def(d))
                    || (before.promised.iter()).any(|(_, items)| items.contains(&d))
            }
            KernelRef::Sort(s) => came(ItemRef::Data(s.data)),
            KernelRef::Con(c) => came(ItemRef::Data(c.data)),
            KernelRef::Record(r) => came(ItemRef::Record(r)),
            KernelRef::Set | KernelRef::Tactic(_) | KernelRef::Unadmitted => true,
            KernelRef::Waiting(_) => unreachable!("a group's own rows do not wait"),
        };
        if !brought {
            return Err(NoRecord::NotReadBack(format!(
                "the row `{}` stands for an item admitted before its group",
                gl.name
            )));
        }
        // (its site is re-based at install like a report's positions: it must lie in the group's
        // own text, which the key covers)
        if !extent.holds(gl.site.span) {
            return Err(format!(
                "{} has its declaration site outside its group's own text: a bug in antt, please report it (the declaration is elaborated again on every run until then)",
                gl.name
            )
            .into());
        }
    }
    let items = group_items(g, before).ok_or("the group's items admit no dependency order")?;
    let data_sig = |d: DataId| table.data_sig(d).cloned();
    let source = antt_text::binary::Source::of(g);
    let mut blob = (encode.0)(lists, source, &items, &data_sig)
        .map_err(|e| format!("its items do not encode ({e:?})"))?;
    crate::hash::fit(&mut blob);
    // An install admits what this blob decodes to unchecked, so it is
    // read the way an install reads it before it can reach a pack.
    antt_text::binary::read_back_with(lists, &blob, source, &items, &data_sig, own_prefix)
        .map_err(|e| NoRecord::NotReadBack(e.to_string()))?;
    let members = before.rows(table);
    let datas: Vec<DataId> = (before.items.iter())
        .filter_map(|it| match it {
            ItemRef::Data(x) => Some(*x),
            _ => None,
        })
        .collect();
    let refused = report.is_some() && !decls.iter().any(|d| d.assumed);
    let scope = scope_globals;
    let rows = Rows::of_group(
        g, table, scope, members, &datas, origin, own_prefix, refused,
    )
    .map_err(|e| {
        use crate::artifact::NotWritten as W;
        match e {
            W::ImportFromSource(s) | W::Unadmitted(s) | W::RoundTrip(s) | W::ARunStopped(s) => {
                NoRecord::Unrecordable(s)
            }
            // (rows that an install would refuse: as loud as items that do not read back)
            W::NotReadBack(s) => NoRecord::NotReadBack(s),
            // (said of a whole module, by the session: the rows' writer never returns it)
            W::FeltTheLimit(_) => NoRecord::Unrecordable("it felt a limit".to_string()),
        }
    })?;
    Ok(Record {
        key: RecordKey(key.0),
        reads,
        items: ItemBlob(blob),
        rows,
        report: report.unwrap_or_else(|| encode_reports(decls, origin)),
        last_hit: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::{decode_reports, encode_reports};
    use crate::records::ReportJson;
    use crate::scope::Toks;
    use crate::session::{DeclReport, Status};
    use crate::span::{Origin, Span};

    /// Where a group begins whose first byte is this one, and which has no ticket.
    fn at_byte(byte: u32) -> Origin {
        Origin { byte, ticket: 0 }
    }

    /// A declaration's toil comes back from its record as it went in: a number, or null where no task reported one. A record
    /// whose toil is neither is not used.
    #[test]
    fn a_records_report_keeps_its_toil() {
        let src = "f : A\n";
        let raw = crate::token::lex(src).expect("lexes");
        let toks = crate::layout::layout(src, raw).expect("lays out");
        let mut d = DeclReport::new(
            "f".into(),
            crate::report::DeclKind::Definition,
            Span { start: 0, end: 1 },
            Status::Admitted,
        );
        d.steps.toil = crate::session::Toil {
            elaboration: Some(7),
            kernel: None,
        };
        let mut recorded = encode_reports(std::slice::from_ref(&d), at_byte(0));
        let back = decode_reports(&recorded, at_byte(0), Toks::new(src, &toks)).expect("fits");
        assert_eq!(back[0].steps, d.steps);
        recorded.0[0]["toil"][1] = serde_json::json!("many");
        assert!(decode_reports(&recorded, at_byte(0), Toks::new(src, &toks)).is_err());
    }

    /// A goal's stated type in lines, and a hypothesis's type in lines, come back from the record as they went in.
    #[test]
    fn a_records_goal_keeps_its_stated_lines() {
        let goal = crate::report::Goal {
            id: "f/?0".into(),
            name: None,
            span: Span { start: 4, end: 5 },
            context: vec![crate::report::Entry {
                name: "h".into(),
                kind: crate::report::EntryKind::Term,
                ty: Some(crate::report::Shown::text("B c")),
                ty_lines: Some(vec!["B".into(), "  c".into()]),
                value: Some(crate::report::Shown::text("v w")),
                value_lines: Some(vec!["v".into(), "  w".into()]),
                value_is_spare: true,
                in_scope: true,
                note: None,
            }],
            opened: Vec::new(),
            opened_left_out: 2,
            records: vec![crate::report::RecordInScope {
                variable: "c".into(),
                module: "lib.M".into(),
                record: "P".into(),
                fields: vec![crate::report::FieldLine {
                    labels: vec!["f".into(), "g".into()],
                    ty: crate::report::Shown::text("A"),
                    implicit: vec![
                        crate::ast::ImplicitBinder::in_braces("X"),
                        crate::ast::ImplicitBinder {
                            name: "o".into(),
                            instance: true,
                        },
                    ],
                }],
                left_out: 1,
                paths: ["f", "f 0g", "f 0g é", "f h", "k"]
                    .map(|path| path.split(' ').map(String::from).collect())
                    .into(),
                paths_are_whole: true,
                lent: vec!["c.old".into()],
            }],
            unfolding: vec!["h".into()],
            cofibration: None,
            goal: Some(crate::report::Shown::text("A b")),
            boundary: vec![crate::report::Face {
                face: "i = 0".into(),
                term: Some(crate::report::Shown::text("f g")),
                lines: Some(vec!["f".into(), "  g".into()]),
                is_the_call: false,
            }],
            probe: None,
            unreachable: None,
            normal_note: None,
            computed: Some("C".into()),
            by_shape: None,
            stated_lines: Some(vec!["A".into(), "  b".into()]),
            unfolded_lines: Some(vec!["D".into(), "  e".into()]),
            waiting: Vec::new(),
            decides: Vec::new(),
            met_before_a_stop: false,
            left_blank: false,
            counted: false,
            parts: Default::default(),
            uses: Vec::new(),
            projections: None,
            stated_from: Vec::new(),
            shows: Vec::new(),
        };
        let rel = |at: Span| serde_json::json!([at.start, at.end]);
        let abs = |v: &serde_json::Value| {
            Some(Span {
                start: v.get(0)?.as_u64()? as _,
                end: v.get(1)?.as_u64()? as _,
            })
        };
        let back = super::decode_goal(&super::encode_goal(&goal, &rel), &abs).expect("fits");
        assert_eq!(back.stated_lines, goal.stated_lines);
        assert_eq!(back.unfolded_lines, goal.unfolded_lines);
        assert_eq!(back.context, goal.context);
        assert_eq!(back.boundary, goal.boundary);
        assert_eq!(back.records, goal.records);
        // (also of a variable whose fields are not listed)
        let mut goal = goal;
        (goal.opened_left_out, goal.records[0].left_out) = (0, 0);
        goal.records[0].fields.clear();
        let back = super::decode_goal(&super::encode_goal(&goal, &rel), &abs).expect("fits");
        assert_eq!(back.records, goal.records);
    }

    /// What was solved late and the dearest calls of tactics come back from a record at the group's place now.
    #[test]
    fn a_records_report_keeps_the_dearest_calls() {
        let src = "-- c\nf : A\n";
        let raw = crate::token::lex(src).expect("lexes");
        let toks = crate::layout::layout(src, raw).expect("lays out");
        let mut d = DeclReport::new(
            "f".into(),
            crate::report::DeclKind::Definition,
            Span { start: 5, end: 6 },
            Status::Admitted,
        );
        d.spent = Some(Box::new(crate::elab::Spent {
            of: 20_000,
            solved_late: vec![("a `_`".into(), Span { start: 9, end: 10 }, 12_000)],
            tactic_calls: vec![crate::elab::DearCall {
                tactic: "simp".into(),
                at: Span { start: 9, end: 10 },
                steps: 7_000,
                gave_the_term: true,
            }],
            own_work: Vec::from_iter([None, Some(Span { start: 7, end: 8 })].map(|at| {
                crate::report::OwnRow {
                    doing: "cutting".into(),
                    whose: at.map(|site| crate::report::Origin {
                        kind: crate::report::OriginKind::Implicit,
                        head: Some("f".into()),
                        binder: Some("x".into()),
                        from: None,
                        site,
                        describe: "it".into(),
                    }),
                    steps: 11_000,
                    term: at.map(|_| (5, None)),
                }
            })),
            ..Default::default()
        }));
        // (a row's place is one of the report's)
        let at_nine = Span { start: 9, end: 10 };
        assert_eq!(super::positions(&d).filter(|at| *at == at_nine).count(), 2);
        let recorded = encode_reports(std::slice::from_ref(&d), at_byte(5));
        let back = decode_reports(&recorded, at_byte(5), Toks::new(src, &toks)).expect("fits");
        assert_eq!(back[0].spent, d.spent);
    }

    /// A group's report goes into its record with positions relative to the group's first byte
    /// and comes back at the group's first byte now; a position that, moved there, is no range of
    /// the file's text on character boundaries, or does not fit 32 bits, makes the record unused
    /// and the words say which position (printing it would slice the text there).
    #[test]
    fn a_records_report_comes_back_at_its_new_place_or_not_at_all() {
        // `decode_reports` over the text `src`
        fn decode(r: &ReportJson, origin: u32, src: &str) -> Result<Vec<DeclReport>, String> {
            let raw = crate::token::lex(src).expect("lexes");
            let toks = crate::layout::layout(src, raw).expect("lays out");
            decode_reports(r, at_byte(origin), Toks::new(src, &toks))
        }
        // (the group `f : ∀ x` begins at byte 5 of this text, and `∀` stands at bytes 9..12)
        let src = "-- c\nf : ∀ x\n";
        assert_eq!((&src[5..6], &src[9..12]), ("f", "∀"));
        let mut d = DeclReport::new(
            "f".into(),
            crate::report::DeclKind::Definition,
            Span { start: 5, end: 6 },
            Status::Admitted,
        );
        // (a note of each kind there is, all at `∀`; the words say nothing of the kind)
        use crate::report::{Note, NoteKind};
        let of_each_kind = |at: Span| NoteKind::ALL.map(|kind| Note::new(at, kind, "a note"));
        d.note_each(of_each_kind(Span { start: 9, end: 12 }));
        let recorded = encode_reports(std::slice::from_ref(&d), at_byte(5));
        let same = decode(&recorded, 5, src).expect("fits where it was");
        assert_eq!((same[0].span, &same[0].noted), (d.span, &d.noted));
        assert_eq!(same[0].notes, d.notes);
        // the comment above the group two bytes shorter: every position two less
        let moved = "-c\nf : ∀ x\n";
        let back = decode(&recorded, 3, moved).expect("fits");
        assert_eq!(back[0].span, Span { start: 3, end: 4 });
        assert_eq!(&moved[7..10], "∀");
        assert_eq!(back[0].noted, of_each_kind(Span { start: 7, end: 10 }));
        assert_eq!(
            back[0].notes,
            vec![(Span { start: 7, end: 10 }, "a note".to_string()); NoteKind::ALL.len()]
        );
        // one byte on, the note would begin inside `∀`; then past the end of the text
        let inside = decode(&recorded, 6, src).unwrap_err();
        assert!(
            inside.contains("[4,7] counted from where the group begins"),
            "{inside}"
        );
        assert!(
            decode(&recorded, 40, src)
                .unwrap_err()
                .contains("[0,1] counted from")
        );
        // a sum past 32 bits is refused by itself: recorded three bytes further from the group's
        // start and moved to the last bytes of 32 bits, every position would wrap into the text
        // (0..1 and 4..7, all on character boundaries)
        let far = encode_reports(std::slice::from_ref(&d), at_byte(2));
        assert!(decode(&far, 2, src).is_ok());
        let wrapped = decode(&far, u32::MAX - 2, src).unwrap_err();
        assert!(wrapped.contains("[3,4] counted from"), "{wrapped}");
        // a number past 32 bits likewise (cut to 32 bits it would be 0)
        let huge = ReportJson(serde_json::json!([{
            "name": "f", "kind": "definition", "span": [0, 4294967296u64], "steps": [0, 0, 0], "largest": [0, 0], "phases": [0, 0, 0, 0, 0, 0],
            "memory": [0, 0, 0, 0], "metas": [0, 0], "notes": [], "aux": [], "holed": false, "axiom": false, "goals": []
        }]));
        assert!(
            decode(&huge, 0, src)
                .unwrap_err()
                .contains("[0,4294967296] counted from")
        );
        // and an encoding of another shape says that instead
        let odd = ReportJson(serde_json::json!([{"name": "f"}]));
        assert_eq!(
            decode(&odd, 0, src).unwrap_err(),
            "its report is not in this build's form"
        );
    }

    /// The meta counters of a record come back as they went in, and a record whose counters do not fit
    /// 32 bits is not used: cutting them to 32 bits would read 2^32 as 0.
    #[test]
    fn a_records_meta_counters_must_fit_32_bits() {
        let src = "f : A\n";
        let raw = crate::token::lex(src).expect("lexes");
        let toks = crate::layout::layout(src, raw).expect("lays out");
        let mut d = DeclReport::new(
            "f".into(),
            crate::report::DeclKind::Definition,
            Span { start: 0, end: 1 },
            Status::Admitted,
        );
        d.counters.metas_created = u32::MAX;
        d.counters.metas_solved = u32::MAX;
        let mut recorded = encode_reports(std::slice::from_ref(&d), at_byte(0));
        let back = decode_reports(&recorded, at_byte(0), Toks::new(src, &toks)).expect("fits");
        assert_eq!(back[0].counters, d.counters);
        let over = u64::from(u32::MAX) + 1;
        recorded.0[0]["metas"][0] = serde_json::json!(over);
        assert!(decode_reports(&recorded, at_byte(0), Toks::new(src, &toks)).is_err());
        recorded.0[0]["metas"][0] = serde_json::json!(u32::MAX);
        recorded.0[0]["metas"][1] = serde_json::json!(over);
        assert!(decode_reports(&recorded, at_byte(0), Toks::new(src, &toks)).is_err());
    }
}
