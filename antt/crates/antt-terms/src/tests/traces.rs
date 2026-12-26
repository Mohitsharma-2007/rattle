// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! A trace is deduplicated and in first-read order ([`crate::trace::Trace`]), also when two of
//! them meet in the refusal that `Error::as_found` keeps: what the check that refused first had
//! read comes first, and the reads of the check that said what was found come after it.

use crate::error::{Error, ErrorKind};
use crate::globals::ItemRef;
use crate::syntax::DefId;
use crate::trace::{Read, ReadKind, Trace};

/// A read of the definition `id`, read in the way `kind` says.
fn read(id: u32, kind: ReadKind) -> Read {
    Read::of(ItemRef::Def(DefId(id)), kind)
}

fn trace(reads: &[Read]) -> Trace {
    Trace {
        reads: reads.to_vec(),
    }
}

/// A refusal of a task that had read `reads`.
fn refused(reads: &[Read]) -> Error {
    Error::new(ErrorKind::TypeMismatch, "not the type that was asked for").having_read(trace(reads))
}

/// The reads of the refusal that came first, then those that the check saying what was found
/// added to them: a task that read both would have recorded this ([`Trace::then`]).
#[test]
fn what_was_found_keeps_the_reads_of_both_in_first_read_order() {
    use ReadKind::{Body, Interface};
    let (a, b, c) = (read(1, Interface), read(2, Interface), read(3, Body));
    let merged = refused(&[a, b]).as_found(refused(&[b, c]));
    assert_eq!(merged.reads(), &trace(&[a, b, c]));
    assert_eq!(
        merged.reads().reads.len(),
        3,
        "a read that both had is held once"
    );
}

/// Two traces of the same reads, or of none, gain nothing from the other.
#[test]
fn traces_that_agree_or_are_empty_keep_their_reads() {
    let (a, b) = (read(1, ReadKind::Interface), read(2, ReadKind::Body));
    assert_eq!(
        refused(&[a, b]).as_found(refused(&[a, b])).reads(),
        &trace(&[a, b])
    );
    assert_eq!(
        refused(&[a, b]).as_found(refused(&[])).reads(),
        &trace(&[a, b])
    );
    assert_eq!(
        refused(&[]).as_found(refused(&[a, b])).reads(),
        &trace(&[a, b])
    );
    assert!(refused(&[]).as_found(refused(&[])).reads().reads.is_empty());
}

/// One item read two ways is two reads: the deduplication is of the item and the kind together,
/// as [`crate::trace::TaskState::record`] records it.
#[test]
fn one_item_read_two_ways_is_two_reads() {
    use ReadKind::{Body, Interface};
    let (viewed, unfolded) = (read(7, Interface), read(7, Body));
    let merged = refused(&[viewed]).as_found(refused(&[unfolded, viewed]));
    assert_eq!(merged.reads(), &trace(&[viewed, unfolded]));
}
