// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! What the tests share: the accept fixtures' sessions, one at a time, and a reader of the file.
#![allow(dead_code)] // (each test file uses its part)

mod fixtures;
pub mod reader;

use antt_elab::session::kernel::core_session;
use antt_terms::Globals;

/// Each accept fixture's path and what its session holds.
pub fn sessions() -> impl Iterator<Item = (String, Globals)> {
    loaded().map(|(path, s)| (path, s.into_globals()))
}

/// Each accept fixture's path and session, one at a time: each session reserves some 27 GiB of
/// address space, and a run under `ulimit -v` has not room for hundreds.
pub fn loaded() -> impl Iterator<Item = (String, antt_text::Session)> {
    fixtures::accepted().into_iter().map(|p| {
        let text = std::fs::read_to_string(&p).expect("readable");
        let mut s = core_session(antt_terms::StackBudget::UNLIMITED);
        s.load(&text)
            .unwrap_or_else(|e| panic!("{}: an accept fixture is refused: {e}", p.display()));
        (p.display().to_string(), s)
    })
}

pub const HEADER: antt_export::file::Header<'static> = antt_export::file::Header {
    build: "a build",
    made_by: "a test",
};

/// The file of a session that the judge has checked.
pub fn written(g: &Globals) -> Vec<u8> {
    antt_export::file::write_under::<antt_elab::session::kernel::Decides>(g, &HEADER)
        .expect("the session has every definition's body")
}
