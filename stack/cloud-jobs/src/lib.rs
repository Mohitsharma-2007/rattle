// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! `cloud_jobs`: jobs that a cloud keeps or starts, for apps that run on more than one machine or not all the time. See
//! issue #1426. `sqs` sends jobs to a queue of Amazon SQS and runs those that are in it; `schedule` checks that a
//! request to run a job on a schedule comes from Google Cloud Scheduler.
//!
//! Owns: `Job`, `Once`, `Recent`, and the two modules. Never absorbs: jobs inside one server (`jobs`), or making and
//! changing queues and schedules in the cloud.
//!
//! The properties it keeps, tested in `tests.rs`: a job leaves the queue only after it succeeded, or was done before;
//! one that fails or panics comes back, after a wait that doubles; one delivered twice runs once, as far as `Once`
//! remembers; a request is taken as a scheduled call only with a token that the cloud signed, for this address, for this
//! account and for now; neither a job nor a key of the account is in `Debug` output or in an error.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

pub mod schedule;
pub mod sqs;
#[cfg(test)]
mod tests;

/// A job out of a queue.
#[derive(Clone, PartialEq, Eq)]
pub struct Job {
    /// The queue's name for it. The same if it is delivered again, another if it was sent again.
    pub id: String,
    /// What was sent.
    pub body: String,
    /// How many times it was delivered, this one included. The queue says that this is close, not exact.
    pub tries: u32,
    /// What the queue wants back to delete it.
    receipt: String,
}

/// Without the body, which a log should not have by accident.
impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Job({:?}, delivered {} times)", self.id, self.tries)
    }
}

/// Remembers which jobs were done, since a cloud may deliver one twice. With several machines this is a table in a
/// database that all of them use. An error is a text for the log.
pub trait Once {
    fn is_done(&self, id: &str) -> Result<bool, String>;
    fn set_done(&self, id: &str) -> Result<(), String>;
}

/// The last jobs that this process did. Enough for one machine, until it restarts.
pub struct Recent {
    most: usize,
    ids: Mutex<VecDeque<String>>,
}

impl Recent {
    /// Remembers the last `most`.
    pub fn new(most: usize) -> Recent {
        Recent { most, ids: Mutex::new(VecDeque::new()) }
    }
}

impl Once for Recent {
    fn is_done(&self, id: &str) -> Result<bool, String> {
        Ok(self.ids.lock().unwrap_or_else(PoisonError::into_inner).iter().any(|known| known == id))
    }

    fn set_done(&self, id: &str) -> Result<(), String> {
        let mut ids = self.ids.lock().unwrap_or_else(PoisonError::into_inner);
        ids.push_back(id.to_string());
        while ids.len() > self.most {
            ids.pop_front();
        }
        Ok(())
    }
}
