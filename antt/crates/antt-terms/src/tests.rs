// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Tests that look at what the crate keeps to itself. No kernel is behind these sessions: the doors are tested in antt-text's `tests/doors`.

mod a_draft_names_older_things;
mod derivation;
mod ids_end;
mod traces;
mod walks;

use crate::globals::{Globals, PreparedItem};
use crate::level::Level;
use crate::syntax::{ConRef, Terms, Tm, TmId};

struct B {
    g: Globals,
}

const LIMITS: crate::store::Limits = crate::store::Limits::on(crate::StackBudget::UNLIMITED);

impl B {
    fn new() -> B {
        B {
            g: Globals::with_limits(LIMITS),
        }
    }
    fn t(&self) -> &Terms {
        self.g.terms()
    }
    fn ty(&self, n: u32) -> TmId {
        self.t().add(Tm::Type(self.t().level(Level::constant(n))))
    }
    fn con(&self, c: ConRef, args: &[TmId]) -> TmId {
        self.t().add(Tm::Con(c, self.t().args(args)))
    }
    fn on_trust(&mut self, item: PreparedItem) {
        let load = self.g.begin_checking(&[&item]);
        let grant = crate::trust::TrustedAdmission::granted_by_the_user();
        let said = load.worker(LIMITS.stack).admit_trusted(grant, item);
        self.g.finish_checking(load);
        said.expect("in scope");
    }
}
