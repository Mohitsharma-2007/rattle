//! Statements kept prepared between calls (`Options::max_statements`, issue
//! #1787): the decisions of `statements` on their own, the two new answer
//! orders of `exchange`, the bytes of `frontend`, then the whole client
//! against the scripted fake server of `tests.rs`. The server's script
//! compares every message the client sends, so a statement sent a second
//! time, a name used twice or a missing `Close` fails the test that sees it.

use super::{columns, connect, cstr, data_row, err_frame, feed, fixed_nonce, frame, hex, limits, no_randomness, options, ready, real_config, row, row_description, split_frames, Fake, Many, Peer};
use crate::error::{Error, ServerError};
use crate::exchange::{Exchange, Outcome, Stage};
use crate::frontend;
use crate::message::{Backend, TxStatus};
use crate::notify;
use crate::reuse::PoolOptions;
use crate::statements::{is_worth_keeping, may_send_again, Plan, Statements, MAX_SQL_BYTES};
use crate::{Connection, Options, Pool};
use crypto::sha256;
use std::io::Write;
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;
use std::time::Duration;

// ---- the decisions ----

const TOKEN: [u8; 8] = [7; 8];

/// The n-th name of a connection whose random bytes are `TOKEN`, as `fixed_nonce` gives them, when it is given to `sql`.
fn name(n: u64, sql: &str) -> String {
    format!("rattle_0707070707070707_{}_{n}", hex(&sha256(sql.as_bytes())[..8]))
}

/// Plans `sql` and settles it as a server would that does all it is asked.
fn run(statements: &mut Statements, sql: &str) -> Plan {
    let plan = statements.plan(sql, TxStatus::Idle);
    let closes = match &plan {
        Plan::Plain => 0,
        Plan::Prepare { close, .. } | Plan::Reuse { close, .. } => close.len(),
    };
    statements.settle(&plan, sql, closes, matches!(plan, Plan::Prepare { .. }), None);
    plan
}

#[test]
fn only_the_statements_that_prepare_takes_are_kept() {
    for sql in ["SELECT 1", "select 1", "  \n\tSeLeCt 1", "INSERT INTO t VALUES ($1)", "UPDATE t SET a = 1", "DELETE FROM t", "MERGE INTO t USING s ON true WHEN MATCHED THEN DO NOTHING", "VALUES (1)", "WITH x AS (SELECT 1) SELECT * FROM x"] {
        assert!(is_worth_keeping(sql), "{sql}");
    }
    for sql in [
        "", " ", "BEGIN", "COMMIT", "ROLLBACK", "END", "SAVEPOINT a", "CREATE TABLE t (a int)", "DROP TABLE t", "ALTER TABLE t ADD b int", "SET search_path = x", "LISTEN a", "UNLISTEN a", "NOTIFY a", "COPY t FROM STDIN", "DEALLOCATE ALL",
        "DISCARD ALL", "PREPARE p AS SELECT 1", "EXECUTE p", "CALL p()", "DO $$ BEGIN END $$", "EXPLAIN SELECT 1", "SELECTED", "SELECT_1", "WITHOUT", "(SELECT 1)", "-- a\nSELECT 1", "/* a */ SELECT 1", "é SELECT 1",
    ] {
        assert!(!is_worth_keeping(sql), "{sql}");
    }
    // The longest SQL that is kept, and one byte more.
    let longest = format!("SELECT {}", "1".repeat(MAX_SQL_BYTES - 7));
    assert!(is_worth_keeping(&longest));
    assert!(!is_worth_keeping(&format!("{longest}1")));

    let mut statements = Statements::new(4, &TOKEN);
    assert!(matches!(statements.plan("SELECT 1", TxStatus::Idle), Plan::Prepare { .. }));
    assert!(matches!(statements.plan("SELECT 2", TxStatus::InTransaction), Plan::Prepare { .. }));
    assert_eq!(statements.plan("BEGIN", TxStatus::Idle), Plan::Plain);
    // Nothing is planned for a kept statement while the transaction has failed.
    assert_eq!(statements.plan("SELECT 3", TxStatus::Failed), Plan::Plain);
    let kept = run(&mut statements, "SELECT 4");
    assert!(matches!(kept, Plan::Prepare { .. }));
    assert_eq!(statements.plan("SELECT 4", TxStatus::Failed), Plan::Plain);
    assert!(matches!(statements.plan("SELECT 4", TxStatus::InTransaction), Plan::Reuse { .. }));
    // With a limit of 0 nothing is kept.
    let mut off = Statements::new(0, &TOKEN);
    assert!(!off.is_on() && statements.is_on());
    assert_eq!(off.plan("SELECT 1", TxStatus::Idle), Plan::Plain);
}

#[test]
fn the_statement_unused_for_the_longest_time_goes_first_and_the_number_stays_bounded() {
    let mut statements = Statements::new(2, &TOKEN);
    assert_eq!(run(&mut statements, "SELECT a"), Plan::Prepare { name: name(1, "SELECT a"), close: vec![] });
    assert_eq!(run(&mut statements, "SELECT b"), Plan::Prepare { name: name(2, "SELECT b"), close: vec![] });
    assert_eq!((statements.len(), statements.closing()), (2, 0));
    // `a` is used again, so `b` is now the one unused for the longest time.
    assert_eq!(run(&mut statements, "SELECT a"), Plan::Reuse { name: name(1, "SELECT a"), close: vec![] });
    assert_eq!(run(&mut statements, "SELECT c"), Plan::Prepare { name: name(3, "SELECT c"), close: vec![name(2, "SELECT b")] });
    assert_eq!((statements.len(), statements.closing()), (2, 0));
    assert_eq!(run(&mut statements, "SELECT a"), Plan::Reuse { name: name(1, "SELECT a"), close: vec![] });
    // `b` comes back under a new name, and `c` goes.
    assert_eq!(run(&mut statements, "SELECT b"), Plan::Prepare { name: name(4, "SELECT b"), close: vec![name(3, "SELECT c")] });
    assert_eq!(run(&mut statements, "SELECT a"), Plan::Reuse { name: name(1, "SELECT a"), close: vec![] });

    // The same SQL in other letters or with other spaces is another statement.
    let mut statements = Statements::new(8, &TOKEN);
    run(&mut statements, "SELECT a");
    assert!(matches!(run(&mut statements, "select a"), Plan::Prepare { .. }));
    assert!(matches!(run(&mut statements, "SELECT  a"), Plan::Prepare { .. }));
    assert_eq!(statements.len(), 3);

    // However the server answers, kept and to-be-closed together never pass the limit, and no name comes twice.
    let mut statements = Statements::new(3, &TOKEN);
    let mut names = std::collections::BTreeSet::new();
    let mut seed = 1u64;
    for step in 0..2000u64 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let sql = format!("SELECT {}", (seed >> 33) % 7);
        let plan = statements.plan(&sql, TxStatus::Idle);
        let (closes, new) = match &plan {
            Plan::Plain => panic!("{sql} is kept"),
            Plan::Prepare { name, close } => (close.len(), Some(name.clone())),
            Plan::Reuse { close, .. } => (close.len(), None),
        };
        if let Some(new) = new {
            assert!(names.insert(new), "a name came twice at step {step}");
        }
        // What the server acknowledged: all of it, only some closes, a parse error, or an error at each later point.
        let (closed, parsed, failed) = match (seed >> 40) % 6 {
            0 => (closes / 2, false, Some(Stage::Close)),
            1 => (closes, false, Some(Stage::Parse)),
            2 => (closes, false, Some(Stage::Describe)),
            3 => (closes, matches!(plan, Plan::Prepare { .. }), Some(Stage::Bind)),
            4 => (closes, matches!(plan, Plan::Prepare { .. }), Some(Stage::Run)),
            _ => (closes, matches!(plan, Plan::Prepare { .. }), None),
        };
        statements.settle(&plan, &sql, closed, parsed, failed);
        assert!(statements.len() + statements.closing() <= 3, "{} kept and {} to close at step {step}", statements.len(), statements.closing());
    }
    assert!(names.len() > 100);
}

#[test]
fn the_names_of_a_connection_carry_its_random_bytes() {
    let mut one = Statements::new(2, &[0x00, 0x01, 0xab, 0xff, 0x10, 0x02, 0x03, 0x04]);
    let mut other = Statements::new(2, &[9; 8]);
    // The middle part is the first 8 bytes of the SHA-256 of the SQL text, here from `sha256sum`.
    assert_eq!(run(&mut one, "SELECT 1"), Plan::Prepare { name: "rattle_0001abff10020304_e004ebd5b5532a4b_1".into(), close: vec![] });
    assert_eq!(run(&mut other, "SELECT 1"), Plan::Prepare { name: "rattle_0909090909090909_e004ebd5b5532a4b_1".into(), close: vec![] });
}

#[test]
fn two_connections_with_the_same_random_bytes_still_give_a_name_to_one_sql_text_only() {
    // `Options::nonce` can be replaced, so the bytes may not be random. The first name of each connection has
    // the same bytes and the same number, and the SQL alone tells them apart.
    let first = |sql: &str| match Statements::new(2, &TOKEN).plan(sql, TxStatus::Idle) {
        Plan::Prepare { name, .. } => name,
        other => panic!("{other:?}"),
    };
    assert_eq!(first("SELECT 1"), "rattle_0707070707070707_e004ebd5b5532a4b_1");
    assert_eq!(first("SELECT 2"), "rattle_0707070707070707_ebbb5b332060a3ed_1");
    // Every byte of the text counts, also a space at its end.
    assert_eq!(first("SELECT 1 "), "rattle_0707070707070707_3d92dbd24a6ccece_1");
    assert_eq!(first("SELECT 1"), first("SELECT 1"));
    // The longest name is shorter than the 63 bytes PostgreSQL keeps of one.
    assert!(format!("rattle_0707070707070707_e004ebd5b5532a4b_{}", u64::MAX).len() < 63);
}

#[test]
fn a_statement_is_kept_or_closed_only_once_the_server_said_so() {
    let sql = "SELECT a";
    // The parse failed: nothing is kept, and the next try has a new name.
    let mut statements = Statements::new(2, &TOKEN);
    let plan = statements.plan(sql, TxStatus::Idle);
    statements.settle(&plan, sql, 0, false, Some(Stage::Parse));
    assert_eq!(statements.len(), 0);
    assert_eq!(statements.plan(sql, TxStatus::Idle), Plan::Prepare { name: name(2, sql), close: vec![] });
    // Parsed, and then the bind or the statement itself failed: the server has it, so it is kept.
    for failed in [Stage::Bind, Stage::Run] {
        let mut statements = Statements::new(2, &TOKEN);
        let plan = statements.plan(sql, TxStatus::Idle);
        statements.settle(&plan, sql, 0, true, Some(failed));
        assert_eq!(statements.plan(sql, TxStatus::Idle), Plan::Reuse { name: name(1, sql), close: vec![] });
    }
    // A kept statement that failed before `BindComplete` is dropped and closed with the next one.
    for failed in [Stage::Describe, Stage::Bind] {
        let mut statements = Statements::new(2, &TOKEN);
        run(&mut statements, sql);
        let plan = statements.plan(sql, TxStatus::Idle);
        statements.settle(&plan, sql, 0, false, Some(failed));
        assert_eq!((statements.len(), statements.closing()), (0, 1));
        assert_eq!(statements.plan(sql, TxStatus::Idle), Plan::Prepare { name: name(2, sql), close: vec![name(1, sql)] });
    }
    // One whose own run failed, or whose `Close`s failed before it was looked at, stays.
    for failed in [Stage::Run, Stage::Close] {
        let mut statements = Statements::new(2, &TOKEN);
        run(&mut statements, sql);
        let plan = statements.plan(sql, TxStatus::Idle);
        statements.settle(&plan, sql, 0, false, Some(failed));
        assert_eq!(statements.plan(sql, TxStatus::Idle), Plan::Reuse { name: name(1, sql), close: vec![] });
    }
    // A name that waits to be closed goes with the next call, also one of a kept statement.
    let mut statements = Statements::new(2, &TOKEN);
    run(&mut statements, "SELECT a");
    run(&mut statements, "SELECT b");
    let plan = statements.plan("SELECT a", TxStatus::Idle);
    statements.settle(&plan, "SELECT a", 0, false, Some(Stage::Bind));
    let plan = statements.plan("SELECT b", TxStatus::Idle);
    assert_eq!(plan, Plan::Reuse { name: name(2, "SELECT b"), close: vec![name(1, "SELECT a")] });
    statements.settle(&plan, "SELECT b", 1, false, None);
    assert_eq!((statements.len(), statements.closing()), (1, 0));
    assert_eq!(statements.plan("SELECT b", TxStatus::Idle), Plan::Reuse { name: name(2, "SELECT b"), close: vec![] });
    // A `Close` that was not acknowledged is sent again; one that was is not.
    let mut statements = Statements::new(1, &TOKEN);
    run(&mut statements, "SELECT a");
    let plan = statements.plan("SELECT b", TxStatus::Idle);
    assert_eq!(plan, Plan::Prepare { name: name(2, "SELECT b"), close: vec![name(1, "SELECT a")] });
    statements.settle(&plan, "SELECT b", 0, false, Some(Stage::Close));
    assert_eq!((statements.len(), statements.closing()), (0, 1));
    let plan = statements.plan("SELECT b", TxStatus::Idle);
    assert_eq!(plan, Plan::Prepare { name: name(3, "SELECT b"), close: vec![name(1, "SELECT a")] });
    statements.settle(&plan, "SELECT b", 1, false, Some(Stage::Parse));
    assert_eq!((statements.len(), statements.closing()), (0, 0));
    assert_eq!(statements.plan("SELECT b", TxStatus::Idle), Plan::Prepare { name: name(4, "SELECT b"), close: vec![] });
}

#[test]
fn a_call_is_sent_again_only_when_the_kept_statement_could_not_be_described_outside_a_transaction() {
    let reuse = Plan::Reuse { name: name(1, "SELECT a"), close: vec![] };
    let prepare = Plan::Prepare { name: name(1, "SELECT a"), close: vec![] };
    let describe = Some(Stage::Describe);
    // The cases in which it is: the server no longer knows the statement, or its columns changed.
    assert!(may_send_again(&reuse, describe, "26000", TxStatus::Idle, TxStatus::Idle));
    assert!(may_send_again(&reuse, describe, "0A000", TxStatus::Idle, TxStatus::Idle));
    // Every other case, one thing changed at a time and then all of them together.
    let mut sent_again = 0;
    let all = [TxStatus::Idle, TxStatus::InTransaction, TxStatus::Failed];
    // A cancel or a statement timeout, a lock timeout, a deadlock, a table that is gone, out of memory, none.
    let codes = ["26000", "0A000", "57014", "55P03", "40P01", "42P01", "53200", "2600", "26000 ", "0a000", ""];
    for plan in [&reuse, &prepare, &Plan::Plain] {
        for failed in [None, Some(Stage::Close), Some(Stage::Parse), describe, Some(Stage::Bind), Some(Stage::Run)] {
            for code in codes {
                for before in all {
                    for after in all {
                        if may_send_again(plan, failed, code, before, after) {
                            sent_again += 1;
                            assert!(matches!(plan, Plan::Reuse { .. }), "{plan:?}");
                            assert_eq!(failed, describe);
                            assert!(code == "26000" || code == "0A000", "{code}");
                            assert_eq!((before, after), (TxStatus::Idle, TxStatus::Idle));
                        }
                    }
                }
            }
        }
    }
    assert_eq!(sent_again, 2);
}

// ---- the answers ----

fn server_error(code: &str) -> ServerError {
    ServerError { severity: "ERROR".into(), sqlstate: code.into(), message: "refused".into(), ..ServerError::default() }
}

fn tag(text: &str) -> Backend {
    Backend::CommandComplete(text.into())
}

fn idle() -> Backend {
    Backend::ReadyForQuery(TxStatus::Idle)
}

#[test]
fn the_answer_to_a_kept_statement_is_its_description_then_the_bind_and_the_rows() {
    let mut e = Exchange::kept(limits(), 2);
    let outcome = feed(
        &mut e,
        vec![Backend::CloseComplete, Backend::CloseComplete, Backend::ParameterDescription(vec![23]), columns(&["a", "b"]), Backend::BindComplete, row(&["1", "x"]), tag("SELECT 1"), idle()],
    )
    .unwrap();
    let Outcome::Done(Ok(rows), TxStatus::Idle) = outcome else { panic!("{outcome:?}") };
    assert_eq!((rows.len(), rows.columns().len(), rows.tag()), (1, 2, "SELECT 1"));
    assert_eq!((e.closed(), e.parsed(), e.failed()), (2, false, None));
    // One with no rows, and an empty one.
    for last in [tag("UPDATE 3"), Backend::EmptyQuery] {
        let mut e = Exchange::kept(limits(), 0);
        let outcome = feed(&mut e, vec![Backend::ParameterDescription(vec![]), Backend::NoData, Backend::BindComplete, last, idle()]).unwrap();
        let Outcome::Done(Ok(rows), _) = outcome else { panic!("{outcome:?}") };
        assert!(rows.is_empty() && rows.columns().is_empty());
    }
    // A new statement under a name: the closes, then the order of every answer.
    let mut e = Exchange::named(limits(), 1);
    let outcome = feed(&mut e, vec![Backend::CloseComplete, Backend::ParseComplete, Backend::BindComplete, columns(&["a"]), row(&["1"]), tag("SELECT 1"), idle()]).unwrap();
    assert!(matches!(outcome, Outcome::Done(Ok(_), TxStatus::Idle)));
    assert_eq!((e.closed(), e.parsed(), e.failed()), (1, true, None));
    assert!(!Exchange::new(limits()).parsed());
}

#[test]
fn an_answer_to_a_kept_statement_out_of_order_is_a_protocol_error() {
    let described = || vec![Backend::ParameterDescription(vec![]), columns(&["a"])];
    let cases: Vec<(usize, Vec<Backend>)> = vec![
        // The rows of a kept statement never come before its description and its `BindComplete`.
        (0, vec![Backend::BindComplete]),
        (0, vec![columns(&["a"])]),
        (0, vec![Backend::ParseComplete]),
        (0, vec![Backend::ParameterDescription(vec![]), Backend::BindComplete]),
        (0, vec![Backend::ParameterDescription(vec![]), Backend::ParameterDescription(vec![])]),
        (0, vec![Backend::ParameterDescription(vec![]), row(&["1"])]),
        (0, [described(), vec![row(&["1"])]].concat()),
        (0, [described(), vec![columns(&["a"])]].concat()),
        (0, [described(), vec![tag("SELECT 0")]].concat()),
        (0, [described(), vec![Backend::BindComplete, Backend::BindComplete]].concat()),
        (0, [described(), vec![Backend::BindComplete, row(&["1", "2"])]].concat()),
        (0, [described(), vec![Backend::BindComplete, Backend::NoData]].concat()),
        (0, vec![Backend::ParameterDescription(vec![]), Backend::NoData, Backend::BindComplete, row(&[])]),
        (0, vec![Backend::CloseComplete]),
        (0, vec![idle()]),
        // Each `Close` has its own answer, before anything else.
        (2, vec![Backend::CloseComplete, Backend::ParameterDescription(vec![])]),
        (2, vec![Backend::ParameterDescription(vec![])]),
        (1, vec![Backend::CloseComplete, Backend::CloseComplete]),
        (1, vec![idle()]),
    ];
    for (closes, messages) in cases {
        let mut e = Exchange::kept(limits(), closes);
        assert!(matches!(feed(&mut e, messages.clone()), Err(Error::Protocol(_))), "{closes} {messages:?}");
    }
    for (closes, messages) in [(1, vec![Backend::ParseComplete]), (1, vec![Backend::CloseComplete, Backend::ParameterDescription(vec![])]), (0, vec![Backend::CloseComplete]), (2, vec![Backend::CloseComplete, Backend::ParseComplete])] {
        let mut e = Exchange::named(limits(), closes);
        assert!(matches!(feed(&mut e, messages.clone()), Err(Error::Protocol(_))), "{closes} {messages:?}");
    }
}

#[test]
fn an_error_is_put_down_to_the_message_it_answered() {
    let described = || vec![Backend::CloseComplete, Backend::ParameterDescription(vec![]), columns(&["a"])];
    let kept: Vec<(Vec<Backend>, Stage, usize)> = vec![
        (vec![], Stage::Close, 0),
        (vec![Backend::CloseComplete], Stage::Describe, 1),
        (vec![Backend::CloseComplete, Backend::ParameterDescription(vec![])], Stage::Describe, 1),
        (described(), Stage::Bind, 1),
        ([described(), vec![Backend::BindComplete]].concat(), Stage::Run, 1),
        ([described(), vec![Backend::BindComplete, row(&["1"])]].concat(), Stage::Run, 1),
        ([described(), vec![Backend::BindComplete, row(&["1"]), tag("SELECT 1")]].concat(), Stage::Run, 1),
    ];
    for (before, stage, closed) in kept {
        let mut e = Exchange::kept(limits(), 1);
        assert_eq!(feed(&mut e, before.clone()).unwrap(), Outcome::More);
        assert_eq!(e.failed(), None);
        assert_eq!(e.on_message(Backend::Error(server_error("26000"))).unwrap(), Outcome::More);
        assert_eq!(e.on_message(idle()).unwrap(), Outcome::Done(Err(server_error("26000")), TxStatus::Idle));
        assert_eq!((e.failed(), e.closed(), e.parsed()), (Some(stage), closed, false), "{before:?}");
    }
    let new: Vec<(Vec<Backend>, Stage, usize, bool)> = vec![
        (vec![], Stage::Close, 0, false),
        (vec![Backend::CloseComplete], Stage::Close, 1, false),
        (vec![Backend::CloseComplete, Backend::CloseComplete], Stage::Parse, 2, false),
        (vec![Backend::CloseComplete, Backend::CloseComplete, Backend::ParseComplete], Stage::Bind, 2, true),
        (vec![Backend::CloseComplete, Backend::CloseComplete, Backend::ParseComplete, Backend::BindComplete], Stage::Run, 2, true),
        (vec![Backend::CloseComplete, Backend::CloseComplete, Backend::ParseComplete, Backend::BindComplete, Backend::NoData, tag("UPDATE 1")], Stage::Run, 2, true),
    ];
    for (before, stage, closed, parsed) in new {
        let mut e = Exchange::named(limits(), 2);
        assert_eq!(feed(&mut e, before.clone()).unwrap(), Outcome::More);
        e.on_message(Backend::Error(server_error("42601"))).unwrap();
        assert_eq!((e.failed(), e.closed(), e.parsed()), (Some(stage), closed, parsed), "{before:?}");
    }
}

// ---- what we send ----

fn texts(values: &[&str]) -> Vec<Option<String>> {
    values.iter().map(|v| Some(v.to_string())).collect()
}

fn parse_body(name: &str, sql: &str) -> Vec<u8> {
    let mut body = cstr(name);
    body.extend(cstr(sql));
    body.extend_from_slice(&[0, 0]);
    body
}

fn bind_body(name: &str, values: &[&str]) -> Vec<u8> {
    let mut body = cstr("");
    body.extend(cstr(name));
    body.extend_from_slice(&[0, 0]);
    body.extend_from_slice(&(values.len() as i16).to_be_bytes());
    for value in values {
        body.extend_from_slice(&(value.len() as i32).to_be_bytes());
        body.extend(value.as_bytes());
    }
    body.extend_from_slice(&[0, 0]);
    body
}

fn close_bodies(names: &[String]) -> Vec<(u8, Vec<u8>)> {
    names.iter().map(|name| (b'C', [b"S".to_vec(), cstr(name)].concat())).collect()
}

/// The messages of a statement that is not kept: `Parse Bind Describe Execute Sync`, all unnamed.
fn plain(sql: &str, values: &[&str]) -> Vec<(u8, Vec<u8>)> {
    vec![(b'P', parse_body("", sql)), (b'B', bind_body("", values)), (b'D', b"P\0".to_vec()), (b'E', vec![0; 5]), (b'S', vec![])]
}

/// The messages of a new kept statement: the closes, then `Parse` and `Bind` with its name.
fn new(close: &[String], name: &str, sql: &str, values: &[&str]) -> Vec<(u8, Vec<u8>)> {
    let mut out = close_bodies(close);
    out.extend([(b'P', parse_body(name, sql)), (b'B', bind_body(name, values)), (b'D', b"P\0".to_vec()), (b'E', vec![0; 5]), (b'S', vec![])]);
    out
}

/// The messages of a call of a kept statement: the closes, `Describe` of the statement, `Bind Execute Sync`, and no SQL.
fn kept(close: &[String], name: &str, values: &[&str]) -> Vec<(u8, Vec<u8>)> {
    let mut out = close_bodies(close);
    out.extend([(b'D', [b"S".to_vec(), cstr(name)].concat()), (b'B', bind_body(name, values)), (b'E', vec![0; 5]), (b'S', vec![])]);
    out
}

#[test]
fn the_messages_of_a_kept_statement_are_the_ones_in_the_docs() {
    let sql = "SELECT a FROM t WHERE b = $1 AND c = $2";
    assert_eq!(split_frames(&frontend::query(sql, &texts(&["x", ""])).unwrap()), plain(sql, &["x", ""]));
    let close = vec![name(3, sql), name(5, sql)];
    assert_eq!(split_frames(&frontend::prepare(&close, &name(7, sql), sql, &texts(&["x", ""])).unwrap()), new(&close, &name(7, sql), sql, &["x", ""]));
    assert_eq!(split_frames(&frontend::prepare(&[], &name(7, sql), sql, &[]).unwrap()), new(&[], &name(7, sql), sql, &[]));
    assert_eq!(split_frames(&frontend::reuse(&close, &name(7, sql), &texts(&["x", ""])).unwrap()), kept(&close, &name(7, sql), &["x", ""]));
    // A NULL has the length -1 and no bytes.
    let frames = split_frames(&frontend::reuse(&[], &name(7, sql), &[None]).unwrap());
    assert_eq!(frames[1].1, [cstr(""), cstr(&name(7, sql)), vec![0, 0, 0, 1, 0xff, 0xff, 0xff, 0xff, 0, 0]].concat());
    // What `query` refuses, these refuse.
    let many = vec![None; frontend::MAX_PARAMS + 1];
    assert!(matches!(frontend::prepare(&[], &name(1, "SELECT 1"), "SELECT 1\0", &[]), Err(Error::BadRequest(_))));
    assert!(matches!(frontend::prepare(&[], &name(1, "SELECT 1"), "SELECT 1", &many), Err(Error::BadRequest(_))));
    assert!(matches!(frontend::reuse(&[], &name(1, "SELECT 1"), &many), Err(Error::BadRequest(_))));
    assert!(matches!(frontend::check("SELECT 1\0", 0), Err(Error::BadRequest(_))));
    assert!(frontend::check("SELECT 1", frontend::MAX_PARAMS).is_ok());
}

// ---- the whole client against the fake server ----

impl Peer {
    /// The messages of one call, up to and with its `Sync`.
    fn batch(&mut self) -> Vec<(u8, Vec<u8>)> {
        let mut out = Vec::new();
        loop {
            let message = self.msg();
            let last = message.0 == b'S';
            out.push(message);
            if last {
                return out;
            }
        }
    }

    /// The answer to a new statement, kept or not: one `CloseComplete` for each close, then as `answer`.
    fn answer_new(&mut self, closes: usize, columns: &[(&str, u32)], rows: &[&[&str]], tag: &str, status: u8) {
        let mut out = close_completes(closes);
        out.extend(frame(b'1', &[]));
        out.extend(frame(b'2', &[]));
        out.extend(description(columns));
        out.extend(rows_and_tag(rows, tag, status));
        self.send(&out);
    }

    /// The answer to a call of a kept statement: the closes, its parameters and columns, `BindComplete`, the rows.
    fn answer_kept(&mut self, closes: usize, columns: &[(&str, u32)], rows: &[&[&str]], tag: &str, status: u8) {
        let mut out = close_completes(closes);
        out.extend(frame(b't', &[0, 0]));
        out.extend(description(columns));
        out.extend(frame(b'2', &[]));
        out.extend(rows_and_tag(rows, tag, status));
        self.send(&out);
    }
}

fn close_completes(closes: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for _ in 0..closes {
        out.extend(frame(b'3', &[]));
    }
    out
}

fn description(columns: &[(&str, u32)]) -> Vec<u8> {
    if columns.is_empty() { frame(b'n', &[]) } else { row_description(columns) }
}

fn rows_and_tag(rows: &[&[&str]], tag: &str, status: u8) -> Vec<u8> {
    let mut out = Vec::new();
    for row in rows {
        let values: Vec<Option<&[u8]>> = row.iter().map(|v| Some(v.as_bytes())).collect();
        out.extend(data_row(&values));
    }
    out.extend(frame(b'C', &cstr(tag)));
    out.extend(ready(status));
    out
}

/// An error and `ReadyForQuery`, after `before`.
fn refusal(before: &[u8], code: &str, status: u8) -> Vec<u8> {
    [before.to_vec(), err_frame(code, "refused"), ready(status)].concat()
}

fn keeping(max_statements: usize) -> Options {
    Options { max_statements, ..options() }
}

fn connect_keeping(fake: &Fake, max_statements: usize) -> Connection {
    Connection::connect(&fake.config(), &keeping(max_statements)).unwrap()
}

fn first(rows: &crate::Rows) -> Option<&str> {
    rows.get(0).unwrap().get_text(0).unwrap()
}

const A: &str = "SELECT a FROM t WHERE id = $1";
const B: &str = "SELECT b FROM t WHERE id = $1";
const C: &str = "SELECT c FROM t WHERE id = $1";
const INSERT: &str = "INSERT INTO t VALUES (nextval('s'), $1) RETURNING id";

#[test]
fn with_no_statements_kept_the_bytes_sent_are_those_of_before() {
    // The bytes of one call, written out here by hand: nothing of the client makes them.
    let mut expected = Vec::new();
    expected.extend(frame(b'P', b"\0SELECT a FROM t WHERE id = $1\0\0\0"));
    expected.extend(frame(b'B', b"\0\0\0\0\0\x01\0\0\0\x015\0\0"));
    expected.extend(frame(b'D', b"P\0"));
    expected.extend(frame(b'E', b"\0\0\0\0\0"));
    expected.extend(frame(b'S', b""));
    let wanted = expected.clone();
    let fake = Fake::start(move |p| {
        p.trust_login();
        for _ in 0..3 {
            assert_eq!(p.read_exact(wanted.len()), wanted);
            p.answer(&[("a", 25)], &[vec![Some(&b"x"[..])]], "SELECT 1", b'I');
        }
        assert_eq!(p.msg().0, b'X');
    });
    assert_eq!(Options::default().max_statements, 0, "off unless it is asked for");
    let mut conn = connect(&fake);
    for _ in 0..3 {
        assert_eq!(first(&conn.query(A, &[&5]).unwrap()), Some("x"));
    }
    drop(conn);
    fake.finish();
    assert_eq!(frontend::query(A, &texts(&["5"])).unwrap(), expected);
}

#[test]
fn a_statement_is_parsed_once_and_only_bound_after_that() {
    let fake = Fake::start(|p| {
        p.trust_login();
        assert_eq!(p.batch(), new(&[], &name(1, A), A, &["5"]));
        p.answer_new(0, &[("a", 25)], &[&["five"]], "SELECT 1", b'I');
        assert_eq!(p.batch(), kept(&[], &name(1, A), &["6"]));
        p.answer_kept(0, &[("a", 25)], &[&["six"]], "SELECT 1", b'I');
        // Another statement in between does not disturb it.
        assert_eq!(p.batch(), new(&[], &name(2, B), B, &["6"]));
        p.answer_new(0, &[("b", 25)], &[], "SELECT 0", b'I');
        assert_eq!(p.batch(), kept(&[], &name(1, A), &["7"]));
        p.answer_kept(0, &[("a", 25)], &[&["seven"], &["sept"]], "SELECT 2", b'I');
        assert_eq!(p.batch(), kept(&[], &name(2, B), &["7"]));
        p.answer_kept(0, &[("b", 25)], &[&["b seven"]], "SELECT 1", b'I');
        assert_eq!(p.msg().0, b'X');
    });
    let mut conn = connect_keeping(&fake, 8);
    assert_eq!(first(&conn.query(A, &[&5]).unwrap()), Some("five"));
    assert_eq!(first(&conn.query(A, &[&6]).unwrap()), Some("six"));
    // A call that our own check refuses sends nothing and uses up no name: B is the second.
    assert!(matches!(conn.query("SELECT 1\0", &[]), Err(Error::BadRequest(_))));
    assert!(conn.is_usable());
    assert!(conn.query(B, &[&6]).unwrap().is_empty());
    let rows = conn.query(A, &[&7]).unwrap();
    assert_eq!((rows.len(), first(&rows), rows.columns()[0].name.as_str()), (2, Some("seven"), "a"));
    let rows = conn.query(B, &[&7]).unwrap();
    assert_eq!((first(&rows), rows.columns()[0].name.as_str()), (Some("b seven"), "b"));
    drop(conn);
    fake.finish();
}

#[test]
fn over_the_limit_the_statement_unused_for_the_longest_time_is_closed_before_the_new_one_is_parsed() {
    let fake = Fake::start(|p| {
        p.trust_login();
        assert_eq!(p.batch(), new(&[], &name(1, A), A, &["1"]));
        p.answer_new(0, &[("a", 25)], &[&["a"]], "SELECT 1", b'I');
        assert_eq!(p.batch(), new(&[], &name(2, B), B, &["1"]));
        p.answer_new(0, &[("b", 25)], &[&["b"]], "SELECT 1", b'I');
        assert_eq!(p.batch(), kept(&[], &name(1, A), &["1"]));
        p.answer_kept(0, &[("a", 25)], &[&["a"]], "SELECT 1", b'I');
        // The third statement: B was unused for the longest time. Its `Close` is the first message.
        assert_eq!(p.batch(), new(&[name(2, B)], &name(3, C), C, &["1"]));
        p.answer_new(1, &[("c", 25)], &[&["c"]], "SELECT 1", b'I');
        // B again: a new name, never the old one, and A goes.
        assert_eq!(p.batch(), new(&[name(1, A)], &name(4, B), B, &["1"]));
        p.answer_new(1, &[("b", 25)], &[&["b"]], "SELECT 1", b'I');
        assert_eq!(p.batch(), kept(&[], &name(3, C), &["1"]));
        p.answer_kept(0, &[("c", 25)], &[&["c"]], "SELECT 1", b'I');
        assert_eq!(p.msg().0, b'X');
    });
    let mut conn = connect_keeping(&fake, 2);
    for (sql, value) in [(A, "a"), (B, "b"), (A, "a"), (C, "c"), (B, "b"), (C, "c")] {
        assert_eq!(first(&conn.query(sql, &[&1]).unwrap()), Some(value), "{sql}");
    }
    drop(conn);
    fake.finish();
}

#[test]
fn a_statement_the_server_no_longer_knows_is_parsed_again_and_runs_once() {
    let fake = Fake::start(|p| {
        p.trust_login();
        assert_eq!(p.batch(), new(&[], &name(1, INSERT), INSERT, &["x"]));
        p.answer_new(0, &[("id", 20)], &[&["1"]], "INSERT 0 1", b'I');
        // `DEALLOCATE ALL`, `DISCARD ALL` or a pooler: the name is gone. The server answers the `Describe` with
        // 26000 and reads nothing more up to `Sync`.
        assert_eq!(p.batch(), kept(&[], &name(1, INSERT), &["y"]));
        p.send(&refusal(&[], "26000", b'I'));
        // The same call, once more and once only: the old name closed, the SQL under a new one.
        assert_eq!(p.batch(), new(&[name(1, INSERT)], &name(2, INSERT), INSERT, &["y"]));
        p.answer_new(1, &[("id", 20)], &[&["2"]], "INSERT 0 1", b'I');
        assert_eq!(p.batch(), kept(&[], &name(2, INSERT), &["z"]));
        p.answer_kept(0, &[("id", 20)], &[&["3"]], "INSERT 0 1", b'I');
        assert_eq!(p.msg().0, b'X');
    });
    let mut conn = connect_keeping(&fake, 8);
    for (value, id) in [("x", "1"), ("y", "2"), ("z", "3")] {
        assert_eq!(first(&conn.query(INSERT, &[&value]).unwrap()), Some(id));
    }
    drop(conn);
    fake.finish();
}

#[test]
fn a_table_that_changed_in_between_gives_its_new_columns() {
    let all = "SELECT * FROM t WHERE id = $1";
    let fake = Fake::start(move |p| {
        p.trust_login();
        assert_eq!(p.batch(), new(&[], &name(1, all), all, &["1"]));
        p.answer_new(0, &[("id", 23)], &[&["1"]], "SELECT 1", b'I');
        // `ALTER TABLE t ADD COLUMN`: PostgreSQL describes the parameters and then refuses the columns with 0A000,
        // "cached plan must not change result type".
        assert_eq!(p.batch(), kept(&[], &name(1, all), &["1"]));
        p.send(&refusal(&frame(b't', &[0, 1, 0, 0, 0, 23]), "0A000", b'I'));
        assert_eq!(p.batch(), new(&[name(1, all)], &name(2, all), all, &["1"]));
        p.answer_new(1, &[("id", 23), ("name", 25)], &[&["1", "one"]], "SELECT 1", b'I');
        // The columns are those of each answer, never those of the call before: here a third one comes with no
        // error at all, and the rows are read with it.
        assert_eq!(p.batch(), kept(&[], &name(2, all), &["1"]));
        p.answer_kept(0, &[("id", 23), ("name", 25), ("age", 23)], &[&["1", "one", "30"]], "SELECT 1", b'I');
        // And a statement that returned rows and now returns none.
        assert_eq!(p.batch(), kept(&[], &name(2, all), &["1"]));
        p.answer_kept(0, &[], &[], "SELECT 0", b'I');
        assert_eq!(p.msg().0, b'X');
    });
    let mut conn = connect_keeping(&fake, 8);
    let rows = conn.query(all, &[&1]).unwrap();
    assert_eq!(rows.columns().len(), 1);
    let rows = conn.query(all, &[&1]).unwrap();
    assert_eq!((rows.columns().len(), rows.column_index("name"), rows.get(0).unwrap().get_text(1).unwrap()), (2, Some(1), Some("one")));
    let rows = conn.query(all, &[&1]).unwrap();
    assert_eq!((rows.columns().len(), rows.column_index("age"), rows.get(0).unwrap().get_i32(2).unwrap()), (3, Some(2), Some(30)));
    let rows = conn.query(all, &[&1]).unwrap();
    assert_eq!((rows.columns().len(), rows.len()), (0, 0));
    drop(conn);
    fake.finish();
}

#[test]
fn inside_a_transaction_a_statement_the_server_no_longer_knows_is_the_callers_error_and_is_not_sent_again() {
    let fake = Fake::start(|p| {
        p.trust_login();
        assert_eq!(p.batch(), new(&[], &name(1, INSERT), INSERT, &["x"]));
        p.answer_new(0, &[("id", 20)], &[&["1"]], "INSERT 0 1", b'I');
        assert_eq!(p.batch(), plain("BEGIN", &[]));
        p.answer(&[], &[], "BEGIN", b'T');
        // The error fails the transaction (`E`). What follows is the caller's ROLLBACK, not the INSERT again.
        assert_eq!(p.batch(), kept(&[], &name(1, INSERT), &["y"]));
        p.send(&refusal(&[], "26000", b'E'));
        assert_eq!(p.batch(), plain("ROLLBACK", &[]));
        p.answer(&[], &[], "ROLLBACK", b'I');
        // The statement was dropped: the next call parses it under a new name.
        assert_eq!(p.batch(), new(&[name(1, INSERT)], &name(2, INSERT), INSERT, &["y"]));
        p.answer_new(1, &[("id", 20)], &[&["2"]], "INSERT 0 1", b'I');
        assert_eq!(p.msg().0, b'X');
    });
    let mut conn = connect_keeping(&fake, 8);
    conn.query(INSERT, &[&"x"]).unwrap();
    let mut tx = conn.transaction().unwrap();
    let Err(Error::Server(e)) = tx.query(INSERT, &[&"y"]) else { panic!("no error") };
    assert_eq!(e.sqlstate, "26000");
    tx.rollback().unwrap();
    assert!(conn.is_usable());
    assert_eq!(conn.tx_status(), TxStatus::Idle);
    assert_eq!(first(&conn.query(INSERT, &[&"y"]).unwrap()), Some("2"));
    drop(conn);
    fake.finish();
}

#[test]
fn an_error_at_the_bind_or_from_the_statement_itself_is_never_sent_again() {
    let described = [frame(b't', &[0, 1, 0, 0, 0, 25]), row_description(&[("id", 20)])].concat();
    let bound = [described.clone(), frame(b'2', &[])].concat();
    let ran = [bound.clone(), data_row(&[Some(&b"9"[..])]), frame(b'C', &cstr("INSERT 0 1"))].concat();
    let fake = Fake::start(move |p| {
        p.trust_login();
        assert_eq!(p.batch(), new(&[], &name(1, INSERT), INSERT, &["a"]));
        p.answer_new(0, &[("id", 20)], &[&["1"]], "INSERT 0 1", b'I');
        // The statement ran and failed (a unique key): the caller's error. It stays kept.
        assert_eq!(p.batch(), kept(&[], &name(1, INSERT), &["b"]));
        p.send(&refusal(&bound, "23505", b'I'));
        // It ran, said so, and the commit at `Sync` failed: the caller's error too.
        assert_eq!(p.batch(), kept(&[], &name(1, INSERT), &["c"]));
        p.send(&refusal(&ran, "40001", b'I'));
        // The statement itself ended with 26000 (a function in it ran an `EXECUTE` of a name that is unknown), after
        // `BindComplete`: it ran, so that is the caller's error as well, whatever its SQLSTATE.
        assert_eq!(p.batch(), kept(&[], &name(1, INSERT), &["s"]));
        p.send(&refusal(&bound, "26000", b'I'));
        // The `Bind` failed after the statement was described. The server had read the values by then, so the
        // call is not sent again; the statement is dropped.
        assert_eq!(p.batch(), kept(&[], &name(1, INSERT), &["d"]));
        p.send(&refusal(&described, "0A000", b'I'));
        assert_eq!(p.batch(), new(&[name(1, INSERT)], &name(2, INSERT), INSERT, &["e"]));
        p.answer_new(1, &[("id", 20)], &[&["2"]], "INSERT 0 1", b'I');
        assert_eq!(p.msg().0, b'X');
    });
    let mut conn = connect_keeping(&fake, 8);
    conn.query(INSERT, &[&"a"]).unwrap();
    for (value, code) in [("b", "23505"), ("c", "40001"), ("s", "26000"), ("d", "0A000")] {
        let Err(Error::Server(e)) = conn.query(INSERT, &[&value]) else { panic!("no error for {value}") };
        assert_eq!(e.sqlstate, code);
        assert!(conn.is_usable());
    }
    assert_eq!(first(&conn.query(INSERT, &[&"e"]).unwrap()), Some("2"));
    drop(conn);
    fake.finish();
}

#[test]
fn an_error_at_the_describe_that_parsing_anew_does_not_cure_is_the_callers_and_the_close_goes_with_the_next_call() {
    let fake = Fake::start(|p| {
        p.trust_login();
        assert_eq!(p.batch(), new(&[], &name(1, A), A, &["1"]));
        p.answer_new(0, &[("a", 25)], &[&["a"]], "SELECT 1", b'I');
        assert_eq!(p.batch(), new(&[], &name(2, B), B, &["1"]));
        p.answer_new(0, &[("b", 25)], &[&["b"]], "SELECT 1", b'I');
        // The `Describe` waited for a lock and was cancelled, or the server's own timeout ended it. That is the
        // caller's error: sent again, the call would wait once more.
        assert_eq!(p.batch(), kept(&[], &name(1, A), &["2"]));
        p.send(&refusal(&[], "57014", b'I'));
        // The statement was dropped. Its `Close` goes with the next call, here one of a kept statement.
        assert_eq!(p.batch(), kept(&[name(1, A)], &name(2, B), &["2"]));
        p.answer_kept(1, &[("b", 25)], &[&["b"]], "SELECT 1", b'I');
        assert_eq!(p.batch(), new(&[], &name(3, A), A, &["3"]));
        p.answer_new(0, &[("a", 25)], &[&["a"]], "SELECT 1", b'I');
        // The same with a lock timeout for B, after its parameters were described.
        assert_eq!(p.batch(), kept(&[], &name(2, B), &["3"]));
        p.send(&refusal(&frame(b't', &[0, 1, 0, 0, 0, 23]), "55P03", b'I'));
        // A's call carries the `Close` of B. The server closes it and then no longer knows A: the call is sent
        // again, and the `Close` that was acknowledged is not.
        assert_eq!(p.batch(), kept(&[name(2, B)], &name(3, A), &["4"]));
        p.send(&refusal(&frame(b'3', &[]), "26000", b'I'));
        assert_eq!(p.batch(), new(&[name(3, A)], &name(4, A), A, &["4"]));
        p.answer_new(1, &[("a", 25)], &[&["a"]], "SELECT 1", b'I');
        assert_eq!(p.msg().0, b'X');
    });
    let mut conn = connect_keeping(&fake, 8);
    conn.query(A, &[&1]).unwrap();
    conn.query(B, &[&1]).unwrap();
    let Err(Error::Server(e)) = conn.query(A, &[&2]) else { panic!("no error") };
    assert_eq!(e.sqlstate, "57014");
    assert!(conn.is_usable());
    assert_eq!(first(&conn.query(B, &[&2]).unwrap()), Some("b"));
    assert_eq!(first(&conn.query(A, &[&3]).unwrap()), Some("a"));
    let Err(Error::Server(e)) = conn.query(B, &[&3]) else { panic!("no error") };
    assert_eq!(e.sqlstate, "55P03");
    assert_eq!(first(&conn.query(A, &[&4]).unwrap()), Some("a"));
    drop(conn);
    fake.finish();
}

#[test]
fn a_call_is_sent_again_once_at_most_and_a_statement_that_does_not_parse_is_not_kept() {
    let fake = Fake::start(|p| {
        p.trust_login();
        assert_eq!(p.batch(), new(&[], &name(1, A), A, &["1"]));
        p.answer_new(0, &[("a", 25)], &[&["a"]], "SELECT 1", b'I');
        assert_eq!(p.batch(), kept(&[], &name(1, A), &["2"]));
        p.send(&refusal(&[], "26000", b'I'));
        // The second try fails as well (the table is gone): that error is the caller's, and no third try comes.
        assert_eq!(p.batch(), new(&[name(1, A)], &name(2, A), A, &["2"]));
        p.send(&refusal(&frame(b'3', &[]), "42P01", b'I'));
        // What follows is the caller's next call. Nothing was kept, the close was acknowledged, the name is new.
        assert_eq!(p.batch(), new(&[], &name(3, A), A, &["3"]));
        p.answer_new(0, &[("a", 25)], &[&["a"]], "SELECT 1", b'I');
        assert_eq!(p.batch(), kept(&[], &name(3, A), &["4"]));
        p.answer_kept(0, &[("a", 25)], &[&["a"]], "SELECT 1", b'I');
        assert_eq!(p.msg().0, b'X');
    });
    let mut conn = connect_keeping(&fake, 8);
    conn.query(A, &[&1]).unwrap();
    let Err(Error::Server(e)) = conn.query(A, &[&2]) else { panic!("no error") };
    assert_eq!(e.sqlstate, "42P01");
    assert!(conn.is_usable());
    conn.query(A, &[&3]).unwrap();
    conn.query(A, &[&4]).unwrap();
    drop(conn);
    fake.finish();
}

#[test]
fn what_is_not_kept_is_sent_as_ever_on_a_connection_that_keeps_statements() {
    let update = "UPDATE t SET a = $1";
    let create = "CREATE TABLE t (a int)";
    let fake = Fake::start(move |p| {
        p.trust_login();
        assert_eq!(p.batch(), plain(create, &[]));
        p.answer(&[], &[], "CREATE TABLE", b'I');
        assert_eq!(p.batch(), plain(create, &[]));
        p.fail("42P07", "relation \"t\" already exists", b'I');
        assert_eq!(p.batch(), plain("BEGIN", &[]));
        p.answer(&[], &[], "BEGIN", b'T');
        assert_eq!(p.batch(), new(&[], &name(1, update), update, &["1"]));
        p.answer_new(0, &[], &[], "UPDATE 1", b'T');
        assert_eq!(p.batch(), kept(&[], &name(1, update), &["2"]));
        p.answer_kept(0, &[], &[], "UPDATE 3", b'T');
        assert_eq!(p.batch(), plain("COMMIT", &[]));
        p.answer(&[], &[], "COMMIT", b'I');
        // A transaction that failed: also a kept statement goes as ever, and the server's refusal comes back.
        assert_eq!(p.batch(), plain("BEGIN", &[]));
        p.answer(&[], &[], "BEGIN", b'T');
        assert_eq!(p.batch(), plain("BAD", &[]));
        p.fail("42601", "syntax error", b'E');
        assert_eq!(p.batch(), plain(update, &["3"]));
        p.fail("25P02", "current transaction is aborted", b'E');
        assert_eq!(p.batch(), plain("ROLLBACK", &[]));
        p.answer(&[], &[], "ROLLBACK", b'I');
        assert_eq!(p.batch(), plain(&notify::notify("jobs", "go").unwrap(), &[]));
        p.answer(&[], &[], "NOTIFY", b'I');
        assert_eq!(p.batch(), plain(&notify::listen("jobs").unwrap(), &[]));
        p.answer(&[], &[], "LISTEN", b'I');
        assert_eq!(p.batch(), kept(&[], &name(1, update), &["4"]));
        p.answer_kept(0, &[], &[], "UPDATE 0", b'I');
        assert_eq!(p.msg().0, b'X');
    });
    let mut conn = connect_keeping(&fake, 8);
    conn.execute(create, &[]).unwrap();
    assert!(matches!(conn.execute(create, &[]), Err(Error::Server(_))));
    let mut tx = conn.transaction().unwrap();
    assert_eq!(tx.execute(update, &[&1]).unwrap(), 1);
    assert_eq!(tx.execute(update, &[&2]).unwrap(), 3);
    tx.commit().unwrap();
    let mut tx = conn.transaction().unwrap();
    assert!(tx.execute("BAD", &[]).is_err());
    let Err(Error::Server(e)) = tx.execute(update, &[&3]) else { panic!("no error") };
    assert_eq!(e.sqlstate, "25P02");
    tx.rollback().unwrap();
    conn.notify("jobs", "go").unwrap();
    conn.listen("jobs").unwrap();
    assert_eq!(conn.execute(update, &[&4]).unwrap(), 0);
    drop(conn);
    fake.finish();
}

#[test]
fn an_answer_to_a_kept_statement_that_is_out_of_order_makes_the_connection_unusable() {
    let fake = Fake::start(|p| {
        p.trust_login();
        assert_eq!(p.batch(), new(&[], &name(1, A), A, &["1"]));
        p.answer_new(0, &[("a", 25)], &[&["a"]], "SELECT 1", b'I');
        assert_eq!(p.batch(), kept(&[], &name(1, A), &["2"]));
        // Rows with no description of this call: the answer of the order of a new statement.
        p.answer_new(0, &[("a", 25)], &[&["a"]], "SELECT 1", b'I');
        assert!(p.closed(), "the client sent more");
    });
    let mut conn = connect_keeping(&fake, 8);
    conn.query(A, &[&1]).unwrap();
    assert!(matches!(conn.query(A, &[&2]), Err(Error::Protocol(_))));
    assert!(!conn.is_usable());
    assert!(matches!(conn.query(A, &[&3]), Err(Error::Unusable)));
    drop(conn);
    fake.finish();
}

#[test]
fn the_second_try_has_what_is_left_of_the_one_deadline() {
    // The call has 6 s. The first answer comes after 3 s and the second 4.5 s later, 7.5 s after the call began.
    // One deadline for the call: the second answer is 1.5 s too late and the call times out. With a deadline of
    // its own, the second try would have until 9 s and would succeed, 1.5 s early.
    let fake = Fake::start(|p| {
        p.trust_login();
        assert_eq!(p.batch(), new(&[], &name(1, A), A, &["1"]));
        p.answer_new(0, &[("a", 25)], &[&["a"]], "SELECT 1", b'I');
        assert_eq!(p.batch(), kept(&[], &name(1, A), &["2"]));
        std::thread::sleep(Duration::from_millis(3000));
        p.send(&refusal(&[], "26000", b'I'));
        assert_eq!(p.batch(), new(&[name(1, A)], &name(2, A), A, &["2"]));
        std::thread::sleep(Duration::from_millis(4500));
        let mut late = frame(b'3', &[]);
        late.extend(frame(b'1', &[]));
        late.extend(frame(b'2', &[]));
        late.extend(description(&[("a", 25)]));
        late.extend(rows_and_tag(&[&["a"]], "SELECT 1", b'I'));
        let _ = p.stream.write_all(&late); // the client may be gone
    });
    let mut conn = Connection::connect(&fake.config(), &Options { timeout: Duration::from_secs(6), ..keeping(8) }).unwrap();
    conn.query(A, &[&1]).unwrap();
    assert_eq!(conn.query(A, &[&2]), Err(Error::Timeout));
    assert!(!conn.is_usable());
    drop(conn);
    fake.finish();
}

#[test]
fn without_random_bytes_for_the_names_nothing_is_kept() {
    let fake = Fake::start(|p| {
        p.trust_login();
        for _ in 0..2 {
            assert_eq!(p.batch(), plain(A, &["1"]));
            p.answer(&[("a", 25)], &[vec![Some(&b"a"[..])]], "SELECT 1", b'I');
        }
        assert_eq!(p.msg().0, b'X');
    });
    let mut conn = Connection::connect(&fake.config(), &Options { nonce: no_randomness, ..keeping(8) }).unwrap();
    conn.query(A, &[&1]).unwrap();
    conn.query(A, &[&1]).unwrap();
    drop(conn);
    fake.finish();
    // The names of a connection begin with its own random bytes, drawn from `Options::nonce`.
    let mut token = [0u8; 8];
    fixed_nonce(&mut token).unwrap();
    assert_eq!(token, TOKEN);
}

#[test]
fn a_connection_that_goes_back_to_the_pool_keeps_its_statements() {
    let many = Many::start(&Arc::new(AtomicUsize::new(0)), |_, p| {
        p.trust_login();
        assert_eq!(p.batch(), new(&[], &name(1, A), A, &["1"]));
        p.answer_new(0, &[("a", 25)], &[&["a"]], "SELECT 1", b'I');
        // The next borrower has the same session, and with it the statement.
        assert_eq!(p.batch(), kept(&[], &name(1, A), &["2"]));
        p.answer_kept(0, &[("a", 25)], &[&["a"]], "SELECT 1", b'I');
        assert_eq!(p.msg().0, b'X');
    });
    let pool = Pool::new(&many.config(), &keeping(8), &PoolOptions { max_size: 1, checkout_timeout: Duration::from_secs(5), max_lifetime: None, max_idle_age: None }).unwrap();
    for value in [1, 2] {
        let mut db = pool.get().unwrap();
        assert_eq!(first(&db.query(A, &[&value]).unwrap()), Some("a"));
    }
    assert_eq!(many.accepted(), 1);
    pool.close();
    many.finish();
}

// ---- a real PostgreSQL (run by hand: see the README) ----

fn count(db: &mut Connection, sql: &str) -> i64 {
    db.query(sql, &[]).unwrap().get(0).unwrap().get_i64(0).unwrap().unwrap()
}

#[test]
#[ignore = "needs a PostgreSQL server: PGHOST, PGPORT; run with --ignored"]
fn statements_kept_on_a_real_server_run_once_and_follow_the_table() {
    let ours = "SELECT count(*) FROM pg_prepared_statements WHERE name LIKE 'rattle\\_%'";
    let mut db = Connection::connect(&real_config(), &Options { max_statements: 2, ..Options::default() }).unwrap();
    // A second session that keeps nothing looks at what the first one did.
    let mut plain = Connection::connect(&real_config(), &Options::default()).unwrap();
    for sql in ["DROP TABLE IF EXISTS kept_probe", "DROP SEQUENCE IF EXISTS kept_calls", "CREATE TABLE kept_probe (n bigint, v text)", "CREATE SEQUENCE kept_calls"] {
        plain.execute(sql, &[]).unwrap();
    }
    // `nextval` is never rolled back: the sequence counts every time the statement ran, also a time that failed.
    let insert = "INSERT INTO kept_probe VALUES (nextval('kept_calls'), $1) RETURNING n";
    let mut calls = 0;
    let call = |db: &mut Connection, calls: &mut i64| {
        *calls += 1;
        let rows = db.query(insert, &[&"x"]).unwrap();
        assert_eq!(rows.get(0).unwrap().get_i64(0).unwrap(), Some(*calls), "the statement ran once for each call");
    };
    // Reuse: one statement on the server for many calls.
    for _ in 0..5 {
        call(&mut db, &mut calls);
    }
    let same = "SELECT count(*) FROM pg_prepared_statements WHERE statement LIKE 'INSERT INTO kept\\_probe%' AND name LIKE 'rattle\\_%\\_1'";
    assert_eq!(count(&mut db, same), 1, "the INSERT is still the first statement that got a name");
    assert_eq!(count(&mut db, ours), 2, "the SELECT before and this one: the INSERT made room");
    // The limit: never more than two of ours, whatever is asked.
    for n in 0..6 {
        assert_eq!(count(&mut db, &format!("SELECT {n}::bigint")), n);
        assert!(count(&mut db, ours) <= 2);
    }
    // The server forgets them: each call still runs once.
    for forget in ["DEALLOCATE ALL", "DISCARD ALL"] {
        call(&mut db, &mut calls);
        db.execute(forget, &[]).unwrap();
        call(&mut db, &mut calls);
        call(&mut db, &mut calls);
    }
    // The table changes in between: the new column is there, with no error.
    let all = "SELECT * FROM kept_probe ORDER BY n LIMIT 1";
    assert_eq!(db.query(all, &[]).unwrap().columns().len(), 2);
    assert_eq!(db.query(all, &[]).unwrap().columns().len(), 2);
    plain.execute("ALTER TABLE kept_probe ADD COLUMN more int", &[]).unwrap();
    let rows = db.query(all, &[]).unwrap();
    assert_eq!((rows.columns().len(), rows.column_index("more")), (3, Some(2)));
    plain.execute("ALTER TABLE kept_probe DROP COLUMN more", &[]).unwrap();
    assert_eq!(db.query(all, &[]).unwrap().columns().len(), 2);
    // Inside a transaction a forgotten statement is an error, the transaction has failed, and nothing ran.
    call(&mut db, &mut calls);
    let mut tx = db.transaction().unwrap();
    tx.execute("DEALLOCATE ALL", &[]).unwrap();
    let Err(Error::Server(e)) = tx.query(insert, &[&"x"]) else { panic!("no error") };
    assert_eq!(e.sqlstate, "26000");
    drop(tx);
    assert_eq!(db.tx_status(), TxStatus::Idle);
    call(&mut db, &mut calls);
    assert_eq!(count(&mut plain, "SELECT count(*) FROM kept_probe"), calls);
    assert_eq!(count(&mut plain, "SELECT last_value FROM kept_calls"), calls, "no call ran twice");
    for sql in ["DROP TABLE kept_probe", "DROP SEQUENCE kept_calls"] {
        plain.execute(sql, &[]).unwrap();
    }
}
