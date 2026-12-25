//! Which statements a connection keeps prepared on the server between
//! calls, with no I/O: `Connection` asks `plan` what to send and tells
//! `settle` what the server acknowledged. See issue #1787.
//!
//! Without this the server parses the SQL on every call. With
//! `Options::max_statements` above 0, a statement is parsed once under a name
//! (`Parse` with a name, "Extended Query" in the protocol docs) and later
//! calls with the same SQL text only bind values to it.
//!
//! What it keeps, each with a test in `tests/kept.rs`:
//!
//! - Only `SELECT`, `INSERT`, `UPDATE`, `DELETE`, `MERGE`, `VALUES` and
//!   `WITH` are kept, the statements that PostgreSQL's `PREPARE` takes; the
//!   first word decides, after white space only. `BEGIN`, `COMMIT`, DDL,
//!   `LISTEN`, `NOTIFY`, `COPY` and everything else go as before, and so does
//!   every statement while the transaction has failed and any SQL over
//!   `MAX_SQL_BYTES`.
//! - A name is never used twice on a connection, and it carries random bytes
//!   of the connection and a hash of the SQL text, so a name can only ever
//!   stand for the one SQL text it was parsed with: an answer cannot belong
//!   to another statement. The hash is there for the case where the random
//!   bytes are not random (`Options::nonce` can be replaced): two names that
//!   are equal then still have the same SQL.
//! - At most `max` statements are kept. The one unused for the longest time
//!   goes first, and its `Close` is sent before the `Parse` of the new one in
//!   the same write, so the server never holds more than `max` of ours.
//! - A statement counts as kept only once the server said `ParseComplete`,
//!   and as closed only once it said `CloseComplete`. A name the server may
//!   still know is closed again with the next statement that is kept or
//!   parsed under a name.
//! - A kept statement that fails before `BindComplete` (the server no longer
//!   knows it, its result columns changed, a table is gone) is dropped: the
//!   next call parses the SQL again under a new name.
//! - `may_send_again` is the one place that lets a call be sent a second
//!   time: only when the error came in answer to `Describe` of the kept
//!   statement, says that the server no longer knows it (26000) or that its
//!   columns changed (0A000), and the session is outside a transaction
//!   before and after. The server then discarded `Bind` and `Execute` unread
//!   ("reads and discards messages until a Sync is reached"), so nothing ran.
//!
//! What a kept statement does not do, and the README says so: the server
//! infers the types of the parameters when it parses and keeps them, and it
//! reads literals with the settings of that moment. A change of a column's
//! type or of such a setting afterwards is not always seen ("Notes" of
//! `PREPARE` in the SQL reference: "semantically almost equivalent"). Nor is a
//! new table of the same name in a schema that comes earlier in the search
//! path: the statement stays with the table it was parsed for.

use crate::exchange::Stage;
use crate::message::TxStatus;
use crypto::sha256;

/// The SQLSTATE of "the server does not know a prepared statement of this
/// name" (`invalid_sql_statement_name`, Appendix A of the PostgreSQL docs).
pub const UNKNOWN_STATEMENT: &str = "26000";

/// The SQLSTATE that PostgreSQL gives "cached plan must not change result
/// type": the columns of a prepared statement changed (`feature_not_supported`).
pub const CHANGED_RESULT: &str = "0A000";

/// The longest SQL text that is kept. A longer statement is sent as before:
/// with `max` statements, at most `max * MAX_SQL_BYTES` bytes of SQL are held.
pub const MAX_SQL_BYTES: usize = 16 * 1024;

/// The first words of the statements that are kept: those `PREPARE` takes,
/// and `WITH`, which begins one of them.
const KEPT: [&str; 7] = ["select", "insert", "update", "delete", "merge", "values", "with"];

/// Whether `sql` is a statement to keep: short enough, and its first word,
/// after white space, is one of `KEPT`. A statement that begins with a
/// comment or a parenthesis is not kept; that costs speed, never an answer.
pub fn is_worth_keeping(sql: &str) -> bool {
    if sql.len() > MAX_SQL_BYTES {
        return false;
    }
    let bytes = sql.as_bytes();
    let mut start = 0;
    while start < bytes.len() && bytes[start].is_ascii_whitespace() {
        start += 1;
    }
    let mut end = start;
    while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_' || bytes[end] == b'$') {
        end += 1;
    }
    let word = &sql[start..end];
    KEPT.iter().any(|kept| word.eq_ignore_ascii_case(kept))
}

/// What to send for one call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// The unnamed statement, exactly as without this module.
    Plain,
    /// Close `close`, then parse the SQL under `name` and run it.
    Prepare { name: String, close: Vec<String> },
    /// Close `close`, then describe, bind and run the statement kept as `name`.
    Reuse { name: String, close: Vec<String> },
}

struct Kept {
    sql: String,
    name: String,
}

/// The statements of one connection.
pub struct Statements {
    max: usize,
    /// Random bytes of this connection in hex, part of every name.
    token: String,
    /// How many names were given out.
    names: u64,
    /// The one unused for the longest time first.
    kept: Vec<Kept>,
    /// Names the server may still know and that are no longer used: to be closed.
    closing: Vec<String>,
}

impl Statements {
    /// `max` is the most statements kept; 0 keeps none. `token` is random and
    /// makes the names of this connection differ from those of any other.
    pub fn new(max: usize, token: &[u8]) -> Statements {
        let token = hex(token);
        Statements { max, token, names: 0, kept: Vec::new(), closing: Vec::new() }
    }

    /// Whether any statement is kept at all.
    pub fn is_on(&self) -> bool {
        self.max > 0
    }

    /// How many statements are kept.
    pub fn len(&self) -> usize {
        self.kept.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// How many names wait to be closed.
    pub fn closing(&self) -> usize {
        self.closing.len()
    }

    /// What to send for `sql` when the session is in `tx`. A statement that
    /// is reused becomes the most recently used one. When a new one needs
    /// room, the one unused for the longest time moves to the names to close.
    pub fn plan(&mut self, sql: &str, tx: TxStatus) -> Plan {
        if self.max == 0 || tx == TxStatus::Failed || !is_worth_keeping(sql) {
            return Plan::Plain;
        }
        if let Some(at) = self.kept.iter().position(|kept| kept.sql == sql) {
            let used = self.kept.remove(at);
            let name = used.name.clone();
            self.kept.push(used);
            return Plan::Reuse { name, close: self.closing.clone() };
        }
        // A counter that ran out would repeat a name: keep nothing more.
        let Some(names) = self.names.checked_add(1) else { return Plan::Plain };
        self.names = names;
        if self.kept.len() >= self.max {
            let oldest = self.kept.remove(0);
            self.closing.push(oldest.name);
        }
        // `rattle_`, 16 digits, `_`, 16 digits, `_` and at most 20: under the 63 bytes of a PostgreSQL name.
        let name = format!("rattle_{}_{}_{}", self.token, hex(&sha256(sql.as_bytes())[..8]), names);
        Plan::Prepare { name, close: self.closing.clone() }
    }

    /// Records what the server acknowledged for `plan`, once its answer was
    /// read to `ReadyForQuery`: `closed` `CloseComplete`s, whether
    /// `ParseComplete` came, and where an error came, if one did.
    pub fn settle(&mut self, plan: &Plan, sql: &str, closed: usize, parsed: bool, failed: Option<Stage>) {
        let (name, close) = match plan {
            Plan::Plain => return,
            Plan::Prepare { name, close } | Plan::Reuse { name, close } => (name, close),
        };
        // The names sent were all of `closing`, in its order, and the server
        // closed the first `closed` of them.
        let done = closed.min(close.len()).min(self.closing.len());
        self.closing.drain(..done);
        match plan {
            Plan::Prepare { .. } if parsed => self.kept.push(Kept { sql: sql.to_string(), name: name.clone() }),
            Plan::Reuse { .. } if matches!(failed, Some(Stage::Describe | Stage::Bind)) => {
                if let Some(at) = self.kept.iter().position(|kept| &kept.name == name) {
                    self.kept.remove(at);
                    self.closing.push(name.clone());
                }
            }
            _ => {}
        }
    }
}

/// Whether a call that failed with `sqlstate` may be sent once more, parsed
/// anew. Only when all of this holds:
///
/// - it used a kept statement (`Plan::Reuse`);
/// - the error came in answer to `Describe` of that statement, the first
///   message after the `Close`s: the server then discards every message up
///   to `Sync`, so `Bind` and `Execute` were never processed and nothing ran;
/// - the error says that the statement is gone or that its columns changed,
///   which parsing anew cures. Anything else that can end a `Describe` (a
///   cancel, a lock or statement timeout) is the caller's to see;
/// - the session was outside a transaction before, and is after: inside
///   one, the error has failed the transaction, and the caller has to know.
///
/// An error at `Bind` is not sent again: the server reads the parameter
/// values there, which can run a check of a domain. An error after
/// `BindComplete` is the statement's own. (A kept statement that fails at
/// `Bind` is still dropped, whatever the error: the cause may be types that
/// the server inferred before a table changed, and parsing anew cures that.)
pub fn may_send_again(plan: &Plan, failed: Option<Stage>, sqlstate: &str, before: TxStatus, after: TxStatus) -> bool {
    let cured = sqlstate == UNKNOWN_STATEMENT || sqlstate == CHANGED_RESULT;
    matches!(plan, Plan::Reuse { .. }) && failed == Some(Stage::Describe) && cured && before == TxStatus::Idle && after == TxStatus::Idle
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
