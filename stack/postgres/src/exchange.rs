//! Reading the answer to one `query`, as a state machine with no I/O.
//!
//! After `Parse, Bind, Describe, Execute, Sync` the server answers
//! `ParseComplete`, `BindComplete`, then `RowDescription` (or `NoData` for a
//! statement that returns no rows), `DataRow`s, `CommandComplete` (or
//! `EmptyQueryResponse`), and `ReadyForQuery` last ("Extended Query" in the
//! protocol docs).
//!
//! A statement that is kept between calls (`statements`) has two more
//! orders. Each may begin with `Close` messages, answered by one
//! `CloseComplete` each. A new one (`named`) is then answered as above. A
//! kept one (`kept`) is sent as `Describe` of the statement, `Bind`,
//! `Execute`, `Sync` and answered `ParameterDescription`, `RowDescription`
//! (or `NoData`), `BindComplete`, the rows and the rest.
//!
//! What it keeps, each with a test:
//! - The order is checked. A row before its description, a second
//!   description, a row with the wrong number of columns or a
//!   `ReadyForQuery` in the middle is a protocol error.
//! - After an `ErrorResponse` the server skips to `Sync`: nothing but
//!   notices and `ReadyForQuery` can follow (anything else is a protocol
//!   error), and the machine reads on to that `ReadyForQuery`, so the
//!   connection is in a known state. A fatal
//!   error ends at once: the server closes the connection.
//! - Notices and parameter changes are ignored in any state. `Connection`
//!   intercepts notifications before they reach this machine.
//! - The number of rows and the bytes of their values are limited.
//! - COPY is refused here (the COPY operations have their own calls in
//!   `copy`) and `PortalSuspended` (we never ask for a row limit) is refused.
//! - It counts the `CloseComplete`s, notes `ParseComplete`, and says which
//!   message an error answered (`Stage`), so that `statements` knows what the
//!   server did and what it never read.

use crate::error::{Error, ServerError};
use crate::message::{Backend, Column, TxStatus};
use crate::row::{Row, Rows};

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_rows: usize,
    /// The sum of the sizes of all values in one result.
    pub max_bytes: usize,
}

/// The message that an error answered. The server reads nothing after it up
/// to `Sync`, so every later stage did not happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// A `Close` of a statement that is no longer used.
    Close,
    Parse,
    /// `Describe` of a kept statement, before `Bind`.
    Describe,
    Bind,
    /// After `BindComplete`: the statement ran, in part or in whole.
    Run,
}

enum State {
    /// `CloseComplete`s are still to come.
    Close,
    ParseComplete,
    BindComplete,
    Description,
    /// A kept statement: `ParameterDescription` comes first.
    Parameters,
    /// A kept statement: `RowDescription` or `NoData`.
    StatementDescription,
    /// A kept statement: `BindComplete`, then rows if it has columns.
    Bound { rows: bool },
    Rows,
    Tag,
    /// The command is complete; only `ReadyForQuery` is left.
    Complete,
    /// An error was reported; only `ReadyForQuery` is left.
    Skipping(ServerError),
    /// Done, or failed: nothing more is taken.
    Closed,
}

impl State {
    /// The message that an error in this state answers.
    fn stage(&self) -> Stage {
        match self {
            State::Close => Stage::Close,
            State::ParseComplete => Stage::Parse,
            State::Parameters | State::StatementDescription => Stage::Describe,
            State::BindComplete | State::Bound { .. } => Stage::Bind,
            _ => Stage::Run,
        }
    }
}

pub struct Exchange {
    state: State,
    limits: Limits,
    columns: Vec<Column>,
    rows: Vec<Row>,
    bytes: usize,
    tag: String,
    /// How many `CloseComplete`s come first.
    closes: usize,
    /// Whether the statement is a kept one, described before it is bound.
    kept: bool,
    closed: usize,
    parsed: bool,
    failed: Option<Stage>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    More,
    /// The answer is complete and the connection is at `ReadyForQuery`.
    Done(Result<Rows, ServerError>, TxStatus),
    /// The server said FATAL: it is closing the connection.
    Fatal(ServerError),
}

impl Exchange {
    /// The answer to `Parse, Bind, Describe, Execute, Sync`.
    pub fn new(limits: Limits) -> Exchange {
        Exchange::after(limits, 0, false)
    }

    /// The answer to `closes` `Close` messages and then `Parse, Bind,
    /// Describe, Execute, Sync`.
    pub fn named(limits: Limits, closes: usize) -> Exchange {
        Exchange::after(limits, closes, false)
    }

    /// The answer to `closes` `Close` messages and then `Describe` of a kept
    /// statement, `Bind, Execute, Sync`.
    pub fn kept(limits: Limits, closes: usize) -> Exchange {
        Exchange::after(limits, closes, true)
    }

    fn after(limits: Limits, closes: usize, kept: bool) -> Exchange {
        let state = if closes > 0 { State::Close } else { Exchange::first(kept) };
        Exchange { state, limits, columns: Vec::new(), rows: Vec::new(), bytes: 0, tag: String::new(), closes, kept, closed: 0, parsed: false, failed: None }
    }

    /// The state after the `CloseComplete`s.
    fn first(kept: bool) -> State {
        if kept { State::Parameters } else { State::ParseComplete }
    }

    /// How many `CloseComplete`s came.
    pub fn closed(&self) -> usize {
        self.closed
    }

    /// Whether `ParseComplete` came: the server has the statement.
    pub fn parsed(&self) -> bool {
        self.parsed
    }

    /// The message that an error answered, if one came.
    pub fn failed(&self) -> Option<Stage> {
        self.failed
    }

    pub fn on_message(&mut self, message: Backend) -> Result<Outcome, Error> {
        match message {
            Backend::Notice(_) | Backend::Notification { .. } | Backend::ParameterStatus { .. } | Backend::NegotiateProtocolVersion => {
                return Ok(Outcome::More);
            }
            Backend::CopyIn(_) | Backend::CopyOut(_) | Backend::CopyBoth(_) => {
                return Err(Error::Unsupported("the statement started a COPY; use copy_from_stdin or copy_to_stdout"));
            }
            Backend::Error(e) if e.is_fatal() => return Ok(Outcome::Fatal(e)),
            _ => {}
        }
        let wrong = Error::Protocol("a message that does not belong at this point of an answer");
        let state = std::mem::replace(&mut self.state, State::Closed);
        let next = match (state, message) {
            (State::Skipping(e), Backend::ReadyForQuery(status)) => return Ok(Outcome::Done(Err(e), status)),
            (State::Complete, Backend::ReadyForQuery(status)) => {
                let rows = Rows::new(std::mem::take(&mut self.columns), std::mem::take(&mut self.rows), std::mem::take(&mut self.tag));
                return Ok(Outcome::Done(Ok(rows), status));
            }
            (State::Closed | State::Skipping(_), _) => return Err(wrong),
            (state, Backend::Error(e)) => {
                self.failed = Some(state.stage());
                State::Skipping(e)
            }
            (State::Close, Backend::CloseComplete) => {
                self.closed += 1;
                if self.closed < self.closes { State::Close } else { Exchange::first(self.kept) }
            }
            (State::ParseComplete, Backend::ParseComplete) => {
                self.parsed = true;
                State::BindComplete
            }
            (State::BindComplete, Backend::BindComplete) => State::Description,
            (State::Description, Backend::NoData) => State::Tag,
            (State::Description, Backend::RowDescription(columns)) => {
                self.columns = columns;
                State::Rows
            }
            (State::Parameters, Backend::ParameterDescription(_)) => State::StatementDescription,
            (State::StatementDescription, Backend::NoData) => State::Bound { rows: false },
            (State::StatementDescription, Backend::RowDescription(columns)) => {
                self.columns = columns;
                State::Bound { rows: true }
            }
            (State::Bound { rows }, Backend::BindComplete) => {
                if rows { State::Rows } else { State::Tag }
            }
            (State::Rows, Backend::DataRow(values)) => {
                if values.len() != self.columns.len() {
                    return Err(Error::Protocol("a row has a different number of columns than its description"));
                }
                if self.rows.len() >= self.limits.max_rows {
                    return Err(Error::TooLarge("the number of rows"));
                }
                let size: usize = values.iter().map(|v| v.as_ref().map_or(0, Vec::len)).sum();
                self.bytes = self.bytes.checked_add(size).filter(|&b| b <= self.limits.max_bytes).ok_or(Error::TooLarge("the size of the result"))?;
                self.rows.push(Row::new(values));
                State::Rows
            }
            (State::Rows | State::Tag, Backend::CommandComplete(tag)) => {
                self.tag = tag;
                State::Complete
            }
            (State::Description | State::Tag, Backend::EmptyQuery) => State::Complete,
            _ => return Err(wrong),
        };
        self.state = next;
        Ok(Outcome::More)
    }
}
