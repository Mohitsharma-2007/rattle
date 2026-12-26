// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! The read recorder (`docs/parallelism.md`).
//!
//! A [`Trace`] lists what a task read of OTHER admitted items, each [`Read`] an item and a kind of read. A kernel reports
//! the reads on which its answer rests ([`crate::behind::Answer::reads`]), and they are stored with what is admitted
//! (`Def::trace`, `DataDecl::trace`, `RecordDecl::trace`). A cache outside this crate keys a verdict on them, with a
//! content hash of each item read (`antt_text::digest`). This crate's own walks record theirs through
//! the accessors of `scope/reads.rs`.

use crate::globals::ItemRef;
use crate::syntax::{DataId, DefId, RecordId};
use crate::value::SessionId;
use std::collections::HashSet;

/// What was read of a dependency.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum ReadKind {
    /// Its interface: a definition's type and level arity; a data declaration's whole derived
    /// content (formation types, constructor telescopes, eliminator types, computation rules).
    Interface,
    /// Its body was looked through (definitions only). Of a symbol: it was assumed, so the interfaces of all that it entails were read.
    Body,
    /// A native extension's code ANSWERED for it. Of a definition: `reduce` was taken in place of
    /// its body. Of a data declaration: the task met a literal of one of its sorts, written, evaluated,
    /// opened by `peel` or closed by `construct`. The ordinary read is recorded beside it.
    /// Listed by [`crate::globals::TrustReport::native_answers`].
    Answer,
    /// Its rank was compared with another definition's, to choose which of the two to unfold
    /// (definitions only).
    Rank,
}

/// One recorded read: which of [`ItemRef`]'s tables, the id there (a `u32` in each, held whole), and the kind. Packed to six bytes, since every checked item keeps its reads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(C, packed)]
pub struct Read {
    id: u32,
    table: u8,
    pub kind: ReadKind,
}

/// One round of the hasher for the three fields: every traced read is looked up.
impl std::hash::Hash for Read {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        h.write_u64((self.kind as u64) << 40 | u64::from(self.table) << 32 | u64::from(self.id));
    }
}

impl Read {
    pub fn of(item: ItemRef, kind: ReadKind) -> Read {
        let (table, id) = match item {
            ItemRef::Def(d) => (0, d.0),
            ItemRef::Data(x) => (1, x.0),
            ItemRef::Record(r) => (2, r.0),
        };
        Read { id, table, kind }
    }

    /// A position in the tables of the session that recorded the read: an id is issued once, so while
    /// that session lives it finds that item or nothing. Whoever keeps a read for another session keeps the item's name
    /// with it ([`crate::published::Items::name_of`]).
    pub fn item(self) -> ItemRef {
        match self.table {
            0 => ItemRef::Def(DefId(self.id)),
            1 => ItemRef::Data(DataId(self.id)),
            _ => ItemRef::Record(RecordId(self.id)),
        }
    }
}

/// The reads of one task, deduplicated, in first-read order.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Trace {
    pub reads: Vec<Read>,
}

impl Trace {
    /// The items for which a native extension's code answered ([`ReadKind::Answer`]).
    pub(crate) fn answers(&self) -> impl Iterator<Item = ItemRef> + '_ {
        (self.reads.iter().filter(|r| r.kind == ReadKind::Answer)).map(|r| r.item())
    }

    /// This trace's reads, then those of `later` that this one does not hold already: what one
    /// task that read both would have recorded ([`TaskState::record`]) — in that order, and each
    /// (item, kind) once. A read that both hold keeps its place in this trace.
    pub fn then(mut self, later: Trace) -> Trace {
        let mut seen: HashSet<Read, crate::store::FixedState> =
            (self.reads.iter()).copied().collect();
        for read in later.reads {
            if seen.insert(read) {
                self.reads.push(read);
            }
        }
        self
    }
}

/// The session that a task serves and the trace that it records.
#[derive(Debug, Default)]
pub(crate) struct TaskState {
    /// The [`crate::Globals`] this task was opened for; `View::ev_in` checks it.
    session: SessionId,
    trace: Trace,
    /// The reads already in `trace`, to record each once. Never iterated: its order must not reach a trace.
    seen: HashSet<Read, crate::store::FixedState>,
    /// Set by `keep_no_trace`: reads are not recorded.
    untraced: bool,
}

impl TaskState {
    /// The state of a task opened for `session`.
    pub(crate) fn new(session: SessionId) -> TaskState {
        TaskState {
            session,
            ..TaskState::default()
        }
    }

    pub(crate) fn session(&self) -> SessionId {
        self.session
    }

    /// Record a read of `item` — once per (item, kind) per task, in first-read order.
    pub(crate) fn record(&mut self, item: ItemRef, kind: ReadKind) {
        let read = Read::of(item, kind);
        if !self.untraced && !self.seen.contains(&read) {
            crate::store::table::room_in_set(&mut self.seen);
            self.seen.insert(read);
            self.trace.reads.push(read);
        }
    }

    /// Record no read of this task. Only for a task whose trace nobody takes: an item that was checked and has an empty
    /// trace would never be checked again by a cache that goes by traces. Admission on trust calls it: it publishes an
    /// empty trace.
    pub(crate) fn keep_no_trace(&mut self) {
        self.untraced = true;
    }

    /// The trace so far.
    pub(crate) fn trace(&self) -> &Trace {
        &self.trace
    }

    /// The trace so far, of a task that a limit has stopped. It allocates nothing.
    pub(crate) fn what_was_read(&mut self) -> Trace {
        std::mem::take(&mut self.trace)
    }
}
