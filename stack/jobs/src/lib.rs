//! `jobs`: background jobs and scheduled tasks. See issue #284 (part of
//! #69).
//!
//! Owns: `queue` (a pool of worker threads that runs jobs, retries a
//! failed one with growing waits and keeps the ones that ran out of
//! tries), `cron` (cron times with optional seconds and the next one after an
//! instant, in a time zone), `schedule` (which jobs are due when, and a
//! thread that hands them to a queue) and `durable` (a queue kept on one
//! append-only file, so jobs survive restarts). Never absorbs: several
//! machines sharing one queue; a database crate is the place for that. No
//! crates and no `unsafe`.
//!
//! The properties, tested in `tests.rs` and `durable_tests.rs`: every job
//! pushed runs once if it succeeds and at most its number of tries if it
//! fails, with waits that double; a panic counts as a failure and leaves
//! the worker alive; shutting down lets running jobs finish and gives back
//! the ones that did not start; a cron time's next instant is the first
//! second after it whose wall-clock time matches, a time skipped when
//! clocks go forward does not run that day and one repeated when they go
//! back runs once; a durable queue's jobs survive a restart, a torn last
//! record is dropped on open and corruption earlier in the file is
//! refused.

pub mod cron;
pub mod durable;
pub mod queue;
pub mod schedule;

pub use cron::{Cron, CronError};
pub use queue::{Failed, Job, Queue};
pub use schedule::{system_clock, Running, Scheduler};

#[cfg(test)]
mod durable_tests;
#[cfg(test)]
mod tests;
