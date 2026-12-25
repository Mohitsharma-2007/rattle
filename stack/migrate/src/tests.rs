// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Tests for each property named in the docs of `lib.rs`, over real
//! database files.

use crate::{apply, apply_at, checksum, statements, status, Applied, Backend, Error, Migration, Status};
use db::engine::Output;
use db::store::Database;
use db::value::Value;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const fn m(version: u64, name: &'static str, sql: &'static str) -> Migration {
    Migration { version, name, sql }
}

const USERS: Migration = m(1, "users", "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL)");
const EMAIL: Migration = m(2, "orders", "CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER)");
const SEED: Migration = m(3, "seed", "INSERT INTO users VALUES (1, 'ada'); INSERT INTO users VALUES (2, 'bob');");

/// A fresh path in the temp folder, with no file there yet.
fn scratch(name: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("migrate-{}-{}-{name}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.join("test.db")
}

fn open(path: &PathBuf) -> Database {
    Database::open(path).unwrap()
}

fn select(db: &mut Database, sql: &str) -> Result<Vec<Vec<Value>>, String> {
    db.execute(sql, &[]).map(|Output { rows, .. }| rows)
}

fn has_table(db: &mut Database, name: &str) -> bool {
    select(db, &format!("SELECT count(*) FROM {name}")).is_ok()
}

fn versions(db: &mut Database) -> Vec<u64> {
    Backend::applied(db).unwrap().iter().map(|a| a.version).collect()
}

/// A `Database` that writes down what the migrations ask of it, and can
/// refuse the nth COMMIT.
struct Logged {
    db: Database,
    log: Vec<String>,
    commits: usize,
    refuse_commit: Option<usize>,
}

impl Logged {
    fn new(path: &PathBuf) -> Logged {
        Logged { db: open(path), log: Vec::new(), commits: 0, refuse_commit: None }
    }
}

impl Backend for Logged {
    fn begin(&mut self) -> Result<(), String> {
        self.log.push("begin".into());
        self.db.begin()
    }
    fn commit(&mut self) -> Result<(), String> {
        self.log.push("commit".into());
        self.commits += 1;
        if self.refuse_commit == Some(self.commits) {
            return Err("the disk is full".into());
        }
        self.db.commit()
    }
    fn rollback(&mut self) -> Result<(), String> {
        self.log.push("rollback".into());
        self.db.rollback()
    }
    fn create_table(&mut self) -> Result<(), String> {
        self.log.push("create".into());
        self.db.create_table()
    }
    fn applied(&mut self) -> Result<Vec<Applied>, String> {
        self.log.push("read".into());
        self.db.applied()
    }
    fn record(&mut self, applied: &Applied) -> Result<(), String> {
        self.log.push(format!("record {}", applied.version));
        self.db.record(applied)
    }
    fn run(&mut self, statement: &str) -> Result<(), String> {
        self.log.push(format!("run {statement}"));
        self.db.run(statement)
    }
}

#[test]
fn an_empty_database_gets_every_migration() {
    let path = scratch("every");
    let mut db = open(&path);
    assert_eq!(apply(&mut db, &[USERS, EMAIL, SEED]).unwrap(), vec![1, 2, 3]);
    assert_eq!(versions(&mut db), vec![1, 2, 3]);
    assert_eq!(select(&mut db, "SELECT name FROM users ORDER BY id").unwrap(), vec![vec![Value::Text("ada".into())], vec![Value::Text("bob".into())]]);
    assert!(has_table(&mut db, "orders"));
    let rows = Backend::applied(&mut db).unwrap();
    assert_eq!(rows[1].name, "orders");
    assert_eq!(rows[1].checksum, checksum(EMAIL.sql));
}

#[test]
fn running_again_does_nothing() {
    let path = scratch("again");
    let mut db = open(&path);
    assert_eq!(apply(&mut db, &[USERS, EMAIL]).unwrap(), vec![1, 2]);
    let before = fs::read(&path).unwrap();
    assert_eq!(apply(&mut db, &[USERS, EMAIL]).unwrap(), Vec::<u64>::new());
    assert_eq!(fs::read(&path).unwrap(), before, "the file did not change");
    // And after the file is opened by a new process.
    let mut db = open(&path);
    assert_eq!(apply(&mut db, &[USERS, EMAIL]).unwrap(), Vec::<u64>::new());
    assert_eq!(versions(&mut db), vec![1, 2]);
}

#[test]
fn a_migration_added_later_is_applied_alone() {
    let path = scratch("later");
    let mut db = open(&path);
    apply_at(&mut db, &[USERS], 100).unwrap();
    let mut db = open(&path);
    assert_eq!(apply_at(&mut db, &[USERS, EMAIL, SEED], 200).unwrap(), vec![2, 3]);
    let times: Vec<i64> = Backend::applied(&mut db).unwrap().iter().map(|a| a.applied_at).collect();
    assert_eq!(times, vec![100, 200, 200], "the first one was not run or recorded again");
}

#[test]
fn the_time_applied_is_recorded() {
    let path = scratch("time");
    let mut db = open(&path);
    apply_at(&mut db, &[USERS], 1_234_567_890).unwrap();
    assert_eq!(Backend::applied(&mut db).unwrap()[0].applied_at, 1_234_567_890);
    let mut db = open(&scratch("clock"));
    apply(&mut db, &[USERS]).unwrap();
    assert!(Backend::applied(&mut db).unwrap()[0].applied_at > 1_700_000_000, "the system clock is used");
}

#[test]
fn a_failing_migration_leaves_nothing_of_itself() {
    let path = scratch("fail");
    let broken = m(2, "broken", "CREATE TABLE b (x INTEGER); INSERT INTO nowhere VALUES (1)");
    let never = m(3, "never", "CREATE TABLE c (x INTEGER)");
    let mut db = open(&path);
    let error = apply(&mut db, &[USERS, broken, never]).unwrap_err();
    assert!(matches!(&error, Error::Failed { version: 2, message } if message.contains("nowhere")), "{error}");
    assert!(error.to_string().contains("migration 2"), "{error}");
    assert!(has_table(&mut db, "users"), "the earlier migration stays");
    assert!(!has_table(&mut db, "b"), "the statement before the failing one is undone");
    assert!(!has_table(&mut db, "c"), "it stopped at the first failure");
    assert_eq!(versions(&mut db), vec![1]);
    assert!(!db.in_transaction(), "no transaction is left open");
    // The file says the same, and a fixed list goes on from there.
    let mut db = open(&path);
    assert_eq!(versions(&mut db), vec![1]);
    assert!(!has_table(&mut db, "b"));
    assert_eq!(apply(&mut db, &[USERS, EMAIL, never]).unwrap(), vec![2, 3]);
}

#[test]
fn a_failed_commit_names_the_version_and_keeps_nothing() {
    let path = scratch("commit");
    let mut backend = Logged::new(&path);
    backend.refuse_commit = Some(3); // the table, migration 1, then migration 2
    let error = apply(&mut backend, &[USERS, EMAIL]).unwrap_err();
    assert_eq!(error, Error::Failed { version: 2, message: "the disk is full".into() });
    assert_eq!(versions(&mut backend.db), vec![1]);
    assert!(!has_table(&mut backend.db, "orders"));
}

#[test]
fn an_edited_migration_is_refused() {
    let path = scratch("edited");
    let mut db = open(&path);
    apply(&mut db, &[USERS, EMAIL]).unwrap();
    let edited = m(1, "users", "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT)");
    let error = apply(&mut db, &[edited, EMAIL, SEED]).unwrap_err();
    assert_eq!(error, Error::Changed { version: 1 });
    assert!(error.to_string().contains("migration 1"));
    assert_eq!(versions(&mut db), vec![1, 2], "nothing was run");
    assert_eq!(status(&mut db, &[edited, EMAIL]).unwrap_err(), Error::Changed { version: 1 });
    // A new name for the same SQL is no edit.
    let renamed = m(1, "people", USERS.sql);
    assert_eq!(apply(&mut db, &[renamed, EMAIL]).unwrap(), Vec::<u64>::new());
}

#[test]
fn a_version_the_list_does_not_know_is_refused() {
    let path = scratch("unknown");
    let mut db = open(&path);
    apply(&mut db, &[USERS, EMAIL, SEED]).unwrap();
    let error = apply(&mut db, &[USERS, EMAIL]).unwrap_err();
    assert_eq!(error, Error::Unknown { version: 3 });
    assert!(error.to_string().contains("migration 3"));
    assert_eq!(status(&mut db, &[USERS]).unwrap_err(), Error::Unknown { version: 2 }, "the lowest one it does not know");
    let elsewhere = m(7, "other", "CREATE TABLE z (x INTEGER)");
    assert_eq!(apply(&mut db, &[USERS, EMAIL, elsewhere]).unwrap_err(), Error::Unknown { version: 3 });
    assert!(!has_table(&mut db, "z"));
}

#[test]
fn a_gap_below_the_newest_applied_version_is_refused() {
    let mut db = open(&scratch("gap"));
    apply(&mut db, &[USERS, SEED]).unwrap();
    let error = apply(&mut db, &[USERS, EMAIL, SEED]).unwrap_err();
    assert_eq!(error, Error::Missing { version: 2 });
    assert!(error.to_string().contains("migration 2"));
    assert!(!has_table(&mut db, "orders"));
}

#[test]
fn a_list_that_is_not_strictly_increasing_is_refused() {
    let path = scratch("order");
    let mut db = open(&path);
    let twice = m(2, "again", "CREATE TABLE t (x INTEGER)");
    let wrong = [
        (vec![EMAIL, USERS], 1),
        (vec![USERS, EMAIL, twice], 2),
        (vec![USERS, USERS], 1),
    ];
    for (list, version) in wrong {
        let error = apply(&mut db, &list).unwrap_err();
        assert!(matches!(error, Error::List { version: v, .. } if v == version), "{error}");
        assert!(error.to_string().contains(&format!("migration {version}")));
        assert_eq!(status(&mut db, &list).unwrap_err(), error);
    }
    assert!(!has_table(&mut db, TABLE_NAME), "nothing was done, not even the table");
    assert!(!path.exists());
    assert_eq!(apply(&mut db, &[]).unwrap(), Vec::<u64>::new());
}

const TABLE_NAME: &str = crate::TABLE;

#[test]
fn a_version_of_zero_or_past_the_database_range_is_refused() {
    let mut db = open(&scratch("range"));
    let zero = m(0, "zero", "CREATE TABLE t (x INTEGER)");
    let huge = m(i64::MAX as u64 + 1, "huge", "CREATE TABLE t (x INTEGER)");
    let top = m(i64::MAX as u64, "top", "CREATE TABLE t (x INTEGER)");
    assert!(matches!(apply(&mut db, &[zero]), Err(Error::List { version: 0, .. })));
    assert!(matches!(apply(&mut db, &[USERS, huge]), Err(Error::List { .. })));
    assert!(matches!(apply(&mut db, &[m(1, "", "CREATE TABLE t (x INTEGER)")]), Err(Error::List { version: 1, why: "has no name" })));
    assert_eq!(apply(&mut db, &[USERS, top]).unwrap(), vec![1, i64::MAX as u64]);
    assert_eq!(versions(&mut db), vec![1, i64::MAX as u64]);
}

#[test]
fn the_checksum_is_stable() {
    assert_eq!(checksum("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(checksum("a\nb"), "7e18f737311b2dc3b2f269dd78396b0351f14fb66efa879f768cb23181883c78");
    assert_eq!(checksum("abc").len(), 64);
}

#[test]
fn line_ends_do_not_change_the_checksum() {
    assert_eq!(checksum("a\r\nb"), checksum("a\nb"));
    assert_ne!(checksum("a\rb"), checksum("a\nb"), "only a pair is a line end");
    let path = scratch("crlf");
    let mut db = open(&path);
    let unix = m(1, "two", "CREATE TABLE a (x INTEGER);\nCREATE TABLE b (x INTEGER);\n");
    let windows = m(1, "two", "CREATE TABLE a (x INTEGER);\r\nCREATE TABLE b (x INTEGER);\r\n");
    apply(&mut db, &[unix]).unwrap();
    assert_eq!(apply(&mut db, &[windows]).unwrap(), Vec::<u64>::new());
}

#[test]
fn a_semicolon_in_a_string_does_not_end_a_statement() {
    assert_eq!(statements("INSERT INTO t VALUES ('a;b'); SELECT 1").unwrap(), vec!["INSERT INTO t VALUES ('a;b')", "SELECT 1"]);
    assert_eq!(statements("SELECT 'it''s; fine'").unwrap(), vec!["SELECT 'it''s; fine'"]);
    assert_eq!(statements("SELECT \"a;b\" FROM t").unwrap(), vec!["SELECT \"a;b\" FROM t"]);
    assert_eq!(statements("SELECT '--not a comment; /* nor this */'").unwrap(), vec!["SELECT '--not a comment; /* nor this */'"]);
    let mut db = open(&scratch("quote"));
    let quoted = m(1, "quote", "CREATE TABLE t (x TEXT); INSERT INTO t VALUES ('a;b');");
    apply(&mut db, &[quoted]).unwrap();
    assert_eq!(select(&mut db, "SELECT x FROM t").unwrap(), vec![vec![Value::Text("a;b".into())]]);
}

#[test]
fn comments_and_empty_statements_are_dropped() {
    let sql = "-- first; table\nCREATE TABLE a (x INTEGER); /* one; /* nested; */ still */ ;;\nCREATE TABLE b (x INTEGER) -- last";
    assert_eq!(statements(sql).unwrap(), vec!["CREATE TABLE a (x INTEGER)", "CREATE TABLE b (x INTEGER)"]);
    assert_eq!(statements("  -- nothing\n /* at all */ ;").unwrap(), Vec::<String>::new());
    assert_eq!(statements("SELECT 1/2").unwrap(), vec!["SELECT 1/2"]);
    assert_eq!(statements("SELECT 5-3").unwrap(), vec!["SELECT 5-3"]);
    let mut db = open(&scratch("comments"));
    apply(&mut db, &[m(1, "c", sql)]).unwrap();
    assert!(has_table(&mut db, "a") && has_table(&mut db, "b"));
}

#[test]
fn a_line_comment_ends_at_any_line_end() {
    for end in ["\n", "\r\n", "\r"] {
        let sql = format!("CREATE TABLE a (x INTEGER); -- then b{end}CREATE TABLE b (x INTEGER);{end}");
        assert_eq!(statements(&sql).unwrap(), vec!["CREATE TABLE a (x INTEGER)", "CREATE TABLE b (x INTEGER)"], "{end:?}");
        // PostgreSQL joins two strings only over a line end, so the comment leaves its own.
        let sql = format!("SELECT 'a'--x{end}'b'");
        assert_eq!(statements(&sql).unwrap(), vec![format!("SELECT 'a'{end}'b'")], "{end:?}");
    }
}

#[test]
fn what_cannot_be_split_safely_is_refused() {
    for sql in ["SELECT 'open", "SELECT \"open", "SELECT 1 /* open", "SELECT 1 /* a /* b */", "SELECT $$a;b$$", "SELECT E'a\\';b'", "select e'x'"] {
        assert!(statements(sql).is_err(), "{sql}");
    }
    // An E inside a word is not the prefix of a string.
    assert_eq!(statements("SELECT name'x'").map(|s| s.len()), Ok(1));
    assert!(statements("SELECT TRUE'x'").is_ok());
}

#[test]
fn a_migration_with_several_statements_runs_them_all_or_none() {
    let mut db = open(&scratch("several"));
    assert_eq!(apply(&mut db, &[USERS, EMAIL, SEED]).unwrap(), vec![1, 2, 3]);
    assert_eq!(select(&mut db, "SELECT count(*) FROM users").unwrap(), vec![vec![Value::Int(2)]]);
    let mut db = open(&scratch("several-fail"));
    let half = m(1, "half", "CREATE TABLE a (x INTEGER); INSERT INTO a VALUES (1); INSERT INTO a VALUES ('text')");
    assert!(matches!(apply(&mut db, &[half]), Err(Error::Failed { version: 1, .. })));
    assert!(!has_table(&mut db, "a"));
}

#[test]
fn sql_that_cannot_run_as_a_migration_is_found_before_anything_runs() {
    let mut db = open(&scratch("early"));
    let bad = [
        m(2, "open", "CREATE TABLE b (x INTEGER); SELECT 'open"),
        m(2, "empty", "-- nothing here\n"),
        m(2, "begin", "BEGIN; CREATE TABLE b (x INTEGER); COMMIT"),
        m(2, "late", "CREATE TABLE b (x INTEGER); commit"),
        m(2, "abort", "  Rollback"),
    ];
    for later in bad {
        let error = apply(&mut db, &[USERS, later]).unwrap_err();
        assert!(matches!(error, Error::Sql { version: 2, .. }), "{error}");
        assert!(error.to_string().starts_with("migration 2"));
        assert!(!has_table(&mut db, "users"), "migration 1 did not run either: {error}");
    }
    // A word that only starts like one is fine.
    let fine = m(1, "begins", "CREATE TABLE beginning (x INTEGER)");
    assert_eq!(apply(&mut db, &[fine]).unwrap(), vec![1]);
}

#[test]
fn status_gives_the_version_and_the_pending_migrations_without_writing() {
    let path = scratch("status");
    let mut db = open(&path);
    assert_eq!(status(&mut db, &[USERS, EMAIL]).unwrap(), Status { current: None, pending: vec![USERS, EMAIL] });
    assert!(!path.exists(), "nothing was written, not even the table");
    apply(&mut db, &[USERS]).unwrap();
    let before = fs::read(&path).unwrap();
    assert_eq!(status(&mut db, &[USERS, EMAIL, SEED]).unwrap(), Status { current: Some(1), pending: vec![EMAIL, SEED] });
    assert_eq!(status(&mut db, &[USERS]).unwrap(), Status { current: Some(1), pending: vec![] });
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(!db.in_transaction());
    assert_eq!(status(&mut db, &[]).unwrap_err(), Error::Unknown { version: 1 });
}

#[test]
fn each_step_holds_the_lock_before_it_reads_what_has_run() {
    let mut backend = Logged::new(&scratch("lock"));
    apply_at(&mut backend, &[USERS, EMAIL], 5).unwrap();
    let words: Vec<&str> = backend.log.iter().map(|l| l.split(' ').next().unwrap()).collect();
    assert_eq!(
        words,
        ["begin", "create", "commit", "begin", "read", "run", "record", "commit", "begin", "read", "run", "record", "commit", "begin", "read", "commit"]
    );
}

#[test]
fn a_database_that_is_reopened_has_its_versions() {
    let path = scratch("reopen");
    apply(&mut open(&path), &[USERS, EMAIL]).unwrap();
    let mut db = open(&path);
    assert_eq!(status(&mut db, &[USERS, EMAIL]).unwrap(), Status { current: Some(2), pending: vec![] });
}

#[test]
fn the_postgres_connection_is_a_backend() {
    fn needs<B: Backend>() {}
    needs::<postgres::Connection>();
    assert_eq!(crate::LOCK_KEY.to_be_bytes(), *b"rattlemg");
}

/// A server that says "ok" to everything, and keeps the SQL of each statement it was sent. Answers `Sync` with
/// `ParseComplete`, `BindComplete`, `NoData`, a tag and `ReadyForQuery`, so it needs no data.
fn recording_server() -> (u16, std::thread::JoinHandle<Vec<String>>) {
    use std::io::{Read, Write};
    fn frame(ty: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![ty];
        out.extend_from_slice(&(body.len() as i32 + 4).to_be_bytes());
        out.extend_from_slice(body);
        out
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let thread = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
        let mut len = [0u8; 4];
        stream.read_exact(&mut len).unwrap(); // the start-up message
        let mut startup = vec![0u8; i32::from_be_bytes(len) as usize - 4];
        stream.read_exact(&mut startup).unwrap();
        let mut hello = frame(b'R', &0i32.to_be_bytes());
        hello.extend(frame(b'S', b"server_version\x0017.2\x00"));
        hello.extend(frame(b'K', &[0, 0, 0, 99, 5, 6, 7, 8]));
        hello.extend(frame(b'Z', b"I"));
        stream.write_all(&hello).unwrap();
        let mut seen = Vec::new();
        let mut tag = String::new();
        loop {
            let mut head = [0u8; 5];
            if stream.read_exact(&mut head).is_err() {
                return seen;
            }
            let mut body = vec![0u8; i32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize - 4];
            stream.read_exact(&mut body).unwrap();
            match head[0] {
                b'P' => {
                    let sql = &body[1..];
                    let sql = String::from_utf8(sql[..sql.iter().position(|&b| b == 0).unwrap()].to_vec()).unwrap();
                    tag = sql.split_whitespace().next().unwrap_or("").to_string();
                    seen.push(sql);
                }
                b'S' => {
                    let mut out = frame(b'1', &[]);
                    out.extend(frame(b'2', &[]));
                    out.extend(frame(b'n', &[]));
                    out.extend(frame(b'C', format!("{tag}\0").as_bytes()));
                    out.extend(frame(b'Z', if tag == "ROLLBACK" || tag == "COMMIT" { b"I" } else { b"T" }));
                    stream.write_all(&out).unwrap();
                }
                b'X' => return seen,
                _ => {}
            }
        }
    });
    (port, thread)
}

#[test]
fn a_postgres_step_begins_read_committed_then_takes_the_lock() {
    // The lock waits for the other process, and what that process wrote is seen only by a statement that
    // starts after the wait. Under `REPEATABLE READ` or `SERIALIZABLE` (a database may default to either) the
    // snapshot is taken by the first statement, which is the lock itself, so the level is asked for.
    let (port, server) = recording_server();
    let config = postgres::Config::new("127.0.0.1", port, "alice").database("shop");
    let mut conn = postgres::Connection::connect(&config, &postgres::Options::default()).unwrap();
    Backend::begin(&mut conn).unwrap();
    Backend::rollback(&mut conn).unwrap();
    drop(conn);
    let seen = server.join().unwrap();
    assert_eq!(seen.len(), 3, "{seen:?}");
    assert_eq!(seen[0], "BEGIN ISOLATION LEVEL READ COMMITTED");
    assert!(seen[1].starts_with("SELECT pg_advisory_xact_lock("), "{seen:?}");
    assert_eq!(seen[2], "ROLLBACK");
}

/// Runs against a real server when `MIGRATE_POSTGRES` is `host:port:user:password:database`
/// (a scratch database: it drops `schema_migrations`, `users` and `orders`); otherwise it
/// does nothing, so the suite needs no server.
#[test]
fn postgres_does_what_db_does_and_one_session_at_a_time() {
    use postgres::{Config, Connection, Options};
    let Ok(spec) = std::env::var("MIGRATE_POSTGRES") else { return };
    let parts: Vec<&str> = spec.split(':').collect();
    let [host, port, user, password, database] = parts[..] else { panic!("MIGRATE_POSTGRES is host:port:user:password:database") };
    let config = Config::new(host, port.parse().unwrap(), user).password(password).database(database);
    let mut c = Connection::connect(&config, &Options::default()).unwrap();
    c.execute("DROP TABLE IF EXISTS schema_migrations, users, orders, b", &[]).unwrap();
    assert_eq!(status(&mut c, &[USERS, EMAIL]).unwrap(), Status { current: None, pending: vec![USERS, EMAIL] });
    assert_eq!(apply(&mut c, &[USERS, EMAIL, SEED]).unwrap(), vec![1, 2, 3]);
    assert_eq!(apply(&mut c, &[USERS, EMAIL, SEED]).unwrap(), Vec::<u64>::new());
    assert_eq!(status(&mut c, &[USERS, EMAIL, SEED]).unwrap(), Status { current: Some(3), pending: vec![] });
    let rows = c.query("SELECT count(*) FROM users", &[]).unwrap();
    assert_eq!(rows.get(0).unwrap().get_i64(0).unwrap(), Some(2));
    let broken = m(4, "broken", "CREATE TABLE b (x INTEGER); INSERT INTO nowhere VALUES (1)");
    let error = apply(&mut c, &[USERS, EMAIL, SEED, broken]).unwrap_err();
    assert!(matches!(&error, Error::Failed { version: 4, .. }), "{error}");
    assert!(c.query("SELECT 1 FROM b", &[]).is_err(), "the failing migration left its table");
    let edited = m(1, "users", "CREATE TABLE users (id INTEGER)");
    assert_eq!(apply(&mut c, &[edited, EMAIL, SEED]).unwrap_err(), Error::Changed { version: 1 });
    assert_eq!(apply(&mut c, &[USERS]).unwrap_err(), Error::Unknown { version: 2 });
    // Four sessions at once on a fresh database: each version runs exactly once.
    c.execute("DROP TABLE schema_migrations, users, orders", &[]).unwrap();
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let config = config.clone();
            std::thread::spawn(move || apply(&mut Connection::connect(&config, &Options::default()).unwrap(), &[USERS, EMAIL, SEED]).unwrap())
        })
        .collect();
    let mut all: Vec<u64> = handles.into_iter().flat_map(|h| h.join().unwrap()).collect();
    all.sort();
    assert_eq!(all, vec![1, 2, 3]);
}
