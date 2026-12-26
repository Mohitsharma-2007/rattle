// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The sign-ins that were started and whose person has not come back yet.
//!
//! Owns: how long one waits, how many wait, and that each is given out once, to the browser that started it.
//! Never absorbs: what the values in it mean.
//!
//! In memory: with several servers, send a browser back to the one it started at.

use auth::oauth::{Nonce, State, Verifier};
use crypto::ct;
use std::collections::VecDeque;
use std::sync::Mutex;

/// How long a person may take at the provider, in seconds.
pub const LIFETIME: u64 = 600;
/// The most sign-ins that wait at once.
pub const MAX_WAITING: usize = 10_000;

pub(crate) struct Pending {
    pub browser: String,
    pub verifier: Verifier,
    pub state: State,
    pub nonce: Nonce,
    pub started: u64,
}

pub(crate) struct Waiting {
    /// The oldest first.
    list: Mutex<VecDeque<Pending>>,
    max: usize,
}

impl Waiting {
    pub fn new(max: usize) -> Waiting {
        Waiting { list: Mutex::new(VecDeque::new()), max }
    }

    /// Adds one. When `max` wait already, the oldest makes room.
    pub fn put(&self, pending: Pending, now: u64) {
        let mut list = crate::lock(&self.list);
        list.retain(|p| is_live(p, now));
        while list.len() >= self.max {
            list.pop_front();
        }
        list.push_back(pending);
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        crate::lock(&self.list).len()
    }

    /// Takes out the sign-in with this state, if this browser started it and it is not too old.
    pub fn take(&self, browser: &str, state: &str, now: u64) -> Option<Pending> {
        let mut list = crate::lock(&self.list);
        let at = list.iter().position(|p| {
            ct::eq(p.state.as_str().as_bytes(), state.as_bytes()) && ct::eq(p.browser.as_bytes(), browser.as_bytes())
        })?;
        list.remove(at).filter(|p| is_live(p, now))
    }
}

fn is_live(pending: &Pending, now: u64) -> bool {
    now.saturating_sub(pending.started) <= LIFETIME
}
