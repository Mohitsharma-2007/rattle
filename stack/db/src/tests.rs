// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Tests for each property named in the docs of `lib.rs`.

use crate::engine::{self, Output, Tables};
use crate::file::{self, MAGIC};
use crate::parse::{self, MAX_DEPTH};
use crate::store::Database;
use crate::value::Value;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

fn int(n: i64) -> Value {
    Value::Int(n)
}

fn text(t: &str) -> Value {
    Value::Text(t.into())
}

/// A fresh path in the temp folder, with no file there yet.
fn scratch(name: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("db-{}-{}-{name}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.join("test.db")
}

/// Runs `sql` with no parameters on tables in memory.
fn run(tables: &mut Tables, sql: &str) -> Result<Output, String> {
    run_with(tables, sql, &[])
}

fn run_with(tables: &mut Tables, sql: &str, params: &[Value]) -> Result<Output, String> {
    let (statement, wanted) = parse::parse(sql)?;
    assert_eq!(wanted, params.len(), "{sql}");
    engine::run(tables, &statement, params)
}

fn rows(tables: &mut Tables, sql: &str) -> Vec<Vec<Value>> {
    run(tables, sql).unwrap().rows
}

/// A table `item (id INTEGER PRIMARY KEY, name TEXT NOT NULL, price INTEGER)`
/// with three rows.
fn shop() -> Tables {
    let mut tables = Tables::new();
    run(&mut tables, "CREATE TABLE item (id INTEGER PRIMARY KEY, name TEXT NOT NULL, price INTEGER)").unwrap();
    run(&mut tables, "INSERT INTO item VALUES (1, 'tea', 3), (2, 'cake', NULL), (3, 'bread', 2)").unwrap();
    tables
}

/// FNV-1a 64, as the file's sum, so a test can craft a file whose sum is good.
fn sum(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn resum(mut body: Vec<u8>) -> Vec<u8> {
    let check = sum(&body);
    body.extend_from_slice(&check.to_le_bytes());
    body
}

// ---- the SQL subset ---------------------------------------------------

#[test]
fn every_statement_of_the_subset_runs() {
    let mut t = shop();
    assert_eq!(rows(&mut t, "SELECT name FROM item WHERE id = 2"), vec![vec![text("cake")]]);
    assert_eq!(run(&mut t, "UPDATE item SET price = 5 WHERE name = 'cake'").unwrap().changed, 1);
    assert_eq!(rows(&mut t, "SELECT price FROM item WHERE id = 2"), vec![vec![int(5)]]);
    assert_eq!(run(&mut t, "DELETE FROM item WHERE price > 2").unwrap().changed, 2);
    assert_eq!(rows(&mut t, "SELECT id FROM item"), vec![vec![int(3)]]);
    run(&mut t, "DROP TABLE item").unwrap();
    assert!(run(&mut t, "SELECT * FROM item").unwrap_err().contains("no table item"));
    run(&mut t, "DROP TABLE IF EXISTS item").unwrap();
    run(&mut t, "CREATE TABLE IF NOT EXISTS a (x INT)").unwrap();
    run(&mut t, "CREATE TABLE IF NOT EXISTS a (x INT)").unwrap();
    assert!(run(&mut t, "CREATE TABLE a (x INT)").unwrap_err().contains("there already"));
}

#[test]
fn keywords_and_names_are_case_insensitive_and_a_semicolon_may_end_it() {
    let mut t = shop();
    assert_eq!(rows(&mut t, "select NAME from ITEM where Id = 1;"), vec![vec![text("tea")]]);
}

#[test]
fn select_orders_limits_offsets_and_counts() {
    let mut t = shop();
    assert_eq!(rows(&mut t, "SELECT id FROM item ORDER BY name"), vec![vec![int(3)], vec![int(2)], vec![int(1)]]);
    assert_eq!(rows(&mut t, "SELECT id FROM item ORDER BY id DESC LIMIT 2"), vec![vec![int(3)], vec![int(2)]]);
    assert_eq!(rows(&mut t, "SELECT id FROM item ORDER BY id LIMIT 1 OFFSET 1"), vec![vec![int(2)]]);
    // NULL sorts first.
    assert_eq!(rows(&mut t, "SELECT id FROM item ORDER BY price"), vec![vec![int(2)], vec![int(3)], vec![int(1)]]);
    assert_eq!(rows(&mut t, "SELECT count(*) FROM item WHERE price IS NOT NULL"), vec![vec![int(2)]]);
    // LIMIT and OFFSET apply to the one row a count returns, not to the rows it counted.
    assert_eq!(rows(&mut t, "SELECT count(*) FROM item LIMIT 2 OFFSET 0"), vec![vec![int(3)]]);
    assert!(rows(&mut t, "SELECT count(*) FROM item LIMIT 0").is_empty());
    assert!(rows(&mut t, "SELECT count(*) FROM item LIMIT 1 OFFSET 1").is_empty());
    assert_eq!(run(&mut t, "SELECT count(*), count(*) AS n FROM item LIMIT 0").unwrap().columns, vec!["count", "n"]);
    let out = run(&mut t, "SELECT id, price * 2 AS double, name || '!' FROM item WHERE id = 1").unwrap();
    assert_eq!(out.columns, vec!["id", "double", "column3"]);
    assert_eq!(out.rows, vec![vec![int(1), int(6), text("tea!")]]);
    assert!(run(&mut t, "SELECT id FROM item LIMIT -1").unwrap_err().contains("LIMIT"));
    assert!(run(&mut t, "SELECT count(*), id FROM item").is_err());
}

#[test]
fn count_counts_every_row_before_limit_and_offset() {
    let mut t = Tables::new();
    run(&mut t, "CREATE TABLE n (x INTEGER)").unwrap();
    for i in 0..10 {
        run(&mut t, &format!("INSERT INTO n VALUES ({i})")).unwrap();
    }
    // count(*) is one row holding the count of every row kept; LIMIT and
    // OFFSET cut or skip that row, never the rows it counts.
    assert_eq!(rows(&mut t, "SELECT count(*) FROM n"), vec![vec![int(10)]]);
    assert_eq!(rows(&mut t, "SELECT count(*) FROM n LIMIT 5"), vec![vec![int(10)]]);
    assert_eq!(rows(&mut t, "SELECT count(*) FROM n LIMIT 1 OFFSET 0"), vec![vec![int(10)]]);
    assert_eq!(rows(&mut t, "SELECT count(*) FROM n LIMIT 0"), Vec::<Vec<Value>>::new());
    assert_eq!(rows(&mut t, "SELECT count(*) FROM n LIMIT 10 OFFSET 1"), Vec::<Vec<Value>>::new());
    assert_eq!(rows(&mut t, "SELECT count(*) FROM n LIMIT 5 OFFSET 1"), Vec::<Vec<Value>>::new());
    assert_eq!(rows(&mut t, "SELECT count(*) FROM n WHERE x < 4"), vec![vec![int(4)]]);
}

#[test]
fn anything_outside_the_subset_is_an_error() {
    for sql in [
        "SELECT * FROM item JOIN other",
        "ALTER TABLE item ADD x INT",
        "CREATE TABLE f (x REAL)",
        "SELECT * FROM item; DROP TABLE item",
        "SELECT * FROM item WHERE",
        "INSERT INTO item VALUES (1, 'a', 2",
        "SELECT 'unclosed FROM item",
        "SELECT * FROM item WHERE id = 99999999999999999999",
        "CREATE TABLE select (x INT)",
        "SELECT * FROM item #",
        "",
    ] {
        assert!(parse::parse(sql).is_err(), "{sql:?} was taken");
    }
}

#[test]
fn an_expression_too_deep_is_refused_not_overflowed() {
    let deep = format!("SELECT id FROM item WHERE {}1{}", "(".repeat(MAX_DEPTH + 1), ")".repeat(MAX_DEPTH + 1));
    assert!(parse::parse(&deep).unwrap_err().contains("nests deeper"));
    let nots = format!("SELECT id FROM item WHERE {}1", "NOT ".repeat(MAX_DEPTH + 1));
    assert!(parse::parse(&nots).unwrap_err().contains("nests deeper"));
    let ok = format!("SELECT id FROM item WHERE {}1{}", "(".repeat(8), ")".repeat(8));
    assert!(parse::parse(&ok).is_ok());
}

// ---- parameters -------------------------------------------------------

#[test]
fn parameters_are_data_however_they_read() {
    let mut t = shop();
    let evil = text("x'); DROP TABLE item; --");
    run_with(&mut t, "INSERT INTO item VALUES (?, ?, ?)", &[int(9), evil.clone(), Value::Null]).unwrap();
    assert_eq!(run_with(&mut t, "SELECT name FROM item WHERE id = ?", &[int(9)]).unwrap().rows, vec![vec![evil.clone()]]);
    assert_eq!(run_with(&mut t, "SELECT id FROM item WHERE name = ?", &[evil]).unwrap().rows, vec![vec![int(9)]]);
    assert_eq!(rows(&mut t, "SELECT count(*) FROM item"), vec![vec![int(4)]]);
}

#[test]
fn a_statement_needs_exactly_as_many_parameters_as_it_has() {
    let path = scratch("params");
    let mut db = Database::open(&path).unwrap();
    db.execute("CREATE TABLE a (x INTEGER)", &[]).unwrap();
    assert_eq!(parse::parse("SELECT x FROM a WHERE x = ? OR x = ?").unwrap().1, 2);
    assert!(db.execute("INSERT INTO a VALUES (?)", &[]).unwrap_err().contains("1 parameters, 0 were given"));
    assert!(db.execute("INSERT INTO a VALUES (?)", &[int(1), int(2)]).unwrap_err().contains("1 parameters, 2 were given"));
    assert!(db.execute("INSERT INTO a VALUES (1)", &[int(1)]).is_err());
    assert_eq!(db.execute("SELECT count(*) FROM a", &[]).unwrap().rows, vec![vec![int(0)]]);
    db.execute("INSERT INTO a VALUES (?)", &[int(7)]).unwrap();
    assert_eq!(db.execute("SELECT x FROM a", &[]).unwrap().rows, vec![vec![int(7)]]);
}

// ---- strict typing ----------------------------------------------------

#[test]
fn a_value_that_does_not_fit_its_column_is_refused() {
    let mut t = shop();
    assert!(run(&mut t, "INSERT INTO item VALUES ('4', 'jam', 1)").is_err());
    assert!(run(&mut t, "INSERT INTO item VALUES (4, 5, 1)").is_err());
    assert!(run(&mut t, "UPDATE item SET price = 'cheap' WHERE id = 1").is_err());
    assert_eq!(rows(&mut t, "SELECT price FROM item WHERE id = 1"), vec![vec![int(3)]]);
}

#[test]
fn null_in_a_not_null_column_is_refused() {
    let mut t = shop();
    assert!(run(&mut t, "INSERT INTO item VALUES (4, NULL, 1)").is_err());
    // A column left out is NULL.
    assert!(run(&mut t, "INSERT INTO item (id, price) VALUES (4, 1)").is_err());
    assert!(run(&mut t, "UPDATE item SET name = NULL").is_err());
    run(&mut t, "INSERT INTO item (id, name) VALUES (4, 'jam')").unwrap();
    assert_eq!(rows(&mut t, "SELECT price FROM item WHERE id = 4"), vec![vec![Value::Null]]);
}

#[test]
fn a_repeated_primary_key_is_refused() {
    let mut t = shop();
    assert!(run(&mut t, "INSERT INTO item VALUES (1, 'jam', 1)").is_err());
    assert!(run(&mut t, "INSERT INTO item VALUES (4, 'jam', 1), (4, 'ham', 1)").is_err());
    assert!(run(&mut t, "UPDATE item SET id = 1 WHERE id = 2").is_err());
    // Moving every key by one leaves no two alike, and is taken.
    run(&mut t, "UPDATE item SET id = id + 10").unwrap();
    assert_eq!(rows(&mut t, "SELECT id FROM item ORDER BY id"), vec![vec![int(11)], vec![int(12)], vec![int(13)]]);
    // A primary key is never NULL.
    assert!(run(&mut t, "INSERT INTO item (name) VALUES ('jam')").is_err());
}

#[test]
fn a_bad_table_definition_is_refused() {
    let mut t = Tables::new();
    assert!(run(&mut t, "CREATE TABLE a (x INT, x TEXT)").unwrap_err().contains("named twice"));
    assert!(run(&mut t, "CREATE TABLE a (x INT PRIMARY KEY, y INT PRIMARY KEY)").is_err());
    assert!(run(&mut t, "INSERT INTO nope VALUES (1)").is_err());
    run(&mut t, "CREATE TABLE a (x INT, y INT)").unwrap();
    assert!(run(&mut t, "INSERT INTO a (x, x) VALUES (1, 2)").is_err());
    assert!(run(&mut t, "INSERT INTO a VALUES (1)").is_err());
    assert!(run(&mut t, "INSERT INTO a (z) VALUES (1)").is_err());
}

// ---- NULL, overflow, division -----------------------------------------

#[test]
fn null_is_unknown_and_where_keeps_only_true() {
    let mut t = shop();
    // Each condition is read by a plain SELECT and by a grouped one, which count(*) makes.
    let mut kept = |condition: &str, ids: &[i64]| {
        let wanted: Vec<_> = ids.iter().map(|id| vec![int(*id)]).collect();
        assert_eq!(rows(&mut t, &format!("SELECT id FROM item WHERE {condition}")), wanted, "{condition}");
        assert_eq!(rows(&mut t, &format!("SELECT count(*) FROM item WHERE {condition}")), vec![vec![int(ids.len() as i64)]], "{condition}");
    };
    // cake's price is NULL: neither = nor != keeps it.
    kept("price = 3", &[1]);
    kept("price != 3", &[3]);
    kept("NOT (price = 3)", &[3]);
    kept("price = NULL", &[]);
    kept("price IS NULL", &[2]);
    // Unknown OR true is true; unknown AND false is false.
    kept("price > 0 OR id = 2", &[1, 2, 3]);
    kept("NOT (price > 0 AND id = 9)", &[1, 2, 3]);
    assert_eq!(rows(&mut t, "SELECT price + 1 FROM item WHERE id = 2"), vec![vec![Value::Null]]);
    // UPDATE and DELETE skip unknown rows too.
    assert_eq!(run(&mut t, "DELETE FROM item WHERE price < 100").unwrap().changed, 2);
    assert_eq!(rows(&mut t, "SELECT id FROM item"), vec![vec![int(2)]]);
}

#[test]
fn overflow_and_division_by_zero_are_errors_not_numbers() {
    let mut t = Tables::new();
    run(&mut t, "CREATE TABLE n (x INTEGER)").unwrap();
    run_with(&mut t, "INSERT INTO n VALUES (?)", &[int(i64::MAX)]).unwrap();
    for sql in [
        "SELECT x + 1 FROM n",
        "SELECT x * 2 FROM n",
        "SELECT -x - 2 FROM n",
        "SELECT x / 0 FROM n",
        "UPDATE n SET x = x + 1",
    ] {
        assert!(run(&mut t, sql).is_err(), "{sql}");
    }
    run(&mut t, "UPDATE n SET x = -x - 1").unwrap();
    assert_eq!(rows(&mut t, "SELECT x FROM n"), vec![vec![int(i64::MIN)]]);
    assert!(run(&mut t, "SELECT -x FROM n").unwrap_err().contains("overflowed"));
    assert!(run(&mut t, "SELECT x / -1 FROM n").unwrap_err().contains("overflowed"));
    assert_eq!(rows(&mut t, "SELECT 7 / 2 FROM n"), vec![vec![int(3)]]);
    assert!(run(&mut t, "SELECT x + 'a' FROM n").is_err());
    assert!(run(&mut t, "SELECT x FROM n WHERE 'yes'").is_err());
}

#[test]
fn integer_literals_take_their_sign_and_the_boundaries_are_checked() {
    let mut t = Tables::new();
    run(&mut t, "CREATE TABLE n (x INTEGER)").unwrap();
    run(&mut t, "INSERT INTO n VALUES (-9223372036854775808), (-1), (0), (9223372036854775807)").unwrap();
    assert_eq!(
        rows(&mut t, "SELECT x FROM n ORDER BY x"),
        vec![vec![int(i64::MIN)], vec![int(-1)], vec![int(0)], vec![int(i64::MAX)]]
    );
    assert_eq!(rows(&mut t, "SELECT -9223372036854775808 FROM n LIMIT 1"), vec![vec![int(i64::MIN)]]);
    assert_eq!(rows(&mut t, "SELECT 9223372036854775807 FROM n LIMIT 1"), vec![vec![int(i64::MAX)]]);
    assert_eq!(rows(&mut t, "SELECT -9223372036854775807 - 1 FROM n LIMIT 1"), vec![vec![int(i64::MIN)]]);
    for sql in [
        "SELECT 9223372036854775808 FROM n",
        "SELECT -9223372036854775809 FROM n",
        "INSERT INTO n VALUES (9223372036854775808)",
        "INSERT INTO n VALUES (-9223372036854775809)",
    ] {
        assert!(run(&mut t, sql).unwrap_err().contains("too large"), "{sql}");
    }
}

// ---- atomic statements and transactions --------------------------------

#[test]
fn a_failed_statement_changes_nothing() {
    let mut t = shop();
    let before = t.clone();
    // The third row breaks the key: the first two do not go in.
    assert!(run(&mut t, "INSERT INTO item VALUES (4, 'a', 1), (5, 'b', 1), (1, 'c', 1)").is_err());
    // The last row overflows: the first ones are not changed.
    run_with(&mut t, "UPDATE item SET price = ? WHERE id = 3", &[int(i64::MAX)]).unwrap();
    let after_update = t.clone();
    assert!(run(&mut t, "UPDATE item SET price = price + 1").is_err());
    assert_eq!(t, after_update);
    assert!(run(&mut t, "DELETE FROM item WHERE id = 1 OR name + 1 = 1").is_err());
    assert_eq!(t, after_update);
    run_with(&mut t, "UPDATE item SET price = 2 WHERE id = 3", &[]).unwrap();
    assert_eq!(t, before);
}

#[test]
fn rollback_forgets_everything_since_begin() {
    let path = scratch("rollback");
    let mut db = Database::open(&path).unwrap();
    db.execute("CREATE TABLE a (x INTEGER PRIMARY KEY)", &[]).unwrap();
    db.execute("INSERT INTO a VALUES (1)", &[]).unwrap();
    let committed = fs::read(&path).unwrap();
    db.execute("BEGIN", &[]).unwrap();
    assert!(db.in_transaction());
    db.execute("INSERT INTO a VALUES (2)", &[]).unwrap();
    db.execute("CREATE TABLE b (y TEXT)", &[]).unwrap();
    db.execute("DELETE FROM a WHERE x = 1", &[]).unwrap();
    assert_eq!(db.execute("SELECT x FROM a", &[]).unwrap().rows, vec![vec![int(2)]]);
    // Nothing reaches the file before COMMIT.
    assert_eq!(fs::read(&path).unwrap(), committed);
    db.execute("ROLLBACK", &[]).unwrap();
    assert!(!db.in_transaction());
    assert_eq!(db.execute("SELECT x FROM a", &[]).unwrap().rows, vec![vec![int(1)]]);
    // The primary-key index sees the rolled-back rows too.
    assert_eq!(db.execute("SELECT x FROM a WHERE x = 1", &[]).unwrap().rows, vec![vec![int(1)]]);
    assert!(db.execute("SELECT x FROM a WHERE x = 2", &[]).unwrap().rows.is_empty());
    assert!(db.execute("SELECT * FROM b", &[]).is_err());
    assert!(db.execute("ROLLBACK", &[]).is_err());
    assert!(db.execute("COMMIT", &[]).is_err());
}

#[test]
fn a_failed_statement_inside_a_transaction_keeps_the_earlier_ones() {
    let path = scratch("inside");
    let mut db = Database::open(&path).unwrap();
    db.execute("CREATE TABLE a (x INTEGER PRIMARY KEY)", &[]).unwrap();
    db.execute("BEGIN", &[]).unwrap();
    assert!(db.execute("BEGIN", &[]).is_err());
    db.execute("INSERT INTO a VALUES (1)", &[]).unwrap();
    assert!(db.execute("INSERT INTO a VALUES (2), (1)", &[]).is_err());
    db.execute("COMMIT", &[]).unwrap();
    let mut again = Database::open(&path).unwrap();
    assert_eq!(again.execute("SELECT x FROM a", &[]).unwrap().rows, vec![vec![int(1)]]);
}

#[test]
fn dropping_the_database_in_a_transaction_forgets_it() {
    let path = scratch("drop");
    let mut db = Database::open(&path).unwrap();
    db.execute("CREATE TABLE a (x INTEGER)", &[]).unwrap();
    db.execute("BEGIN", &[]).unwrap();
    db.execute("INSERT INTO a VALUES (1)", &[]).unwrap();
    drop(db);
    let mut again = Database::open(&path).unwrap();
    assert_eq!(again.execute("SELECT count(*) FROM a", &[]).unwrap().rows, vec![vec![int(0)]]);
}

// ---- durability and the file -------------------------------------------

#[test]
fn what_committed_is_there_when_it_opens_again() {
    let path = scratch("durable");
    let mut db = Database::open(&path).unwrap();
    assert!(!path.exists(), "nothing is written before the first commit");
    db.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, s TEXT NOT NULL, n INTEGER)", &[]).unwrap();
    db.execute("INSERT INTO t VALUES (?, ?, ?)", &[int(-5), text("héllo 'x'\n"), Value::Null]).unwrap();
    db.execute("INSERT INTO t VALUES (?, ?, ?)", &[int(i64::MIN), text(""), int(i64::MAX)]).unwrap();
    db.execute("BEGIN", &[]).unwrap();
    db.execute("UPDATE t SET n = 1 WHERE id = -5", &[]).unwrap();
    db.execute("COMMIT", &[]).unwrap();
    drop(db);
    let mut again = Database::open(&path).unwrap();
    let out = again.execute("SELECT * FROM t ORDER BY id", &[]).unwrap();
    assert_eq!(out.columns, vec!["id", "s", "n"]);
    assert_eq!(out.rows, vec![vec![int(i64::MIN), text(""), int(i64::MAX)], vec![int(-5), text("héllo 'x'\n"), int(1)]]);
    // The definition came back too: the key and NOT NULL still hold.
    assert!(again.execute("INSERT INTO t VALUES (-5, 'a', 1)", &[]).is_err());
    assert!(again.execute("INSERT INTO t VALUES (6, NULL, 1)", &[]).is_err());
}

#[test]
fn the_bytes_round_trip() {
    let t = shop();
    assert_eq!(file::decode(&file::encode(&t)).unwrap(), t);
    assert_eq!(file::decode(&file::encode(&Tables::new())).unwrap(), Tables::new());
}

#[test]
fn a_file_cut_short_anywhere_is_refused_whole() {
    let bytes = file::encode(&shop());
    for end in 0..bytes.len() {
        assert!(file::decode(&bytes[..end]).is_err(), "cut at {end} was read");
    }
}

#[test]
fn a_file_damaged_anywhere_is_refused_whole() {
    let bytes = file::encode(&shop());
    for at in 0..bytes.len() {
        for bit in [0x01u8, 0x80] {
            let mut bad = bytes.clone();
            bad[at] ^= bit;
            assert!(file::decode(&bad).is_err(), "flip {bit:#x} at {at} was read");
        }
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert!(file::decode(&longer).is_err());
}

#[test]
fn a_crafted_file_with_a_good_sum_is_still_checked() {
    let body = |b: &[u8]| b[..b.len() - 8].to_vec();
    // Two rows with one primary key.
    let mut t = Tables::new();
    run(&mut t, "CREATE TABLE a (x INTEGER PRIMARY KEY)").unwrap();
    run(&mut t, "INSERT INTO a VALUES (1), (2)").unwrap();
    let mut bytes = body(&file::encode(&t));
    let at = bytes.len() - 8;
    bytes[at..].copy_from_slice(&1i64.to_le_bytes());
    assert!(file::decode(&resum(bytes)).unwrap_err().contains("table a"));
    // A huge length is refused before anything is allocated.
    let mut huge = MAGIC.to_vec();
    huge.extend_from_slice(&u64::MAX.to_le_bytes());
    assert!(file::decode(&resum(huge)).unwrap_err().contains("longer than the file"));
    // Text that is not UTF-8.
    let mut t = Tables::new();
    run(&mut t, "CREATE TABLE a (s TEXT)").unwrap();
    run(&mut t, "INSERT INTO a VALUES ('é')").unwrap();
    let mut bytes = body(&file::encode(&t));
    let at = bytes.len() - 1;
    bytes[at] = 0xff;
    assert!(file::decode(&resum(bytes)).unwrap_err().contains("UTF-8"));
    // Something that is not a database file at all.
    assert!(file::decode(b"SQLite format 3\0").is_err());
}

#[test]
fn a_damaged_file_on_the_disk_is_refused_on_open() {
    let path = scratch("damaged");
    let mut db = Database::open(&path).unwrap();
    db.execute("CREATE TABLE a (x INTEGER)", &[]).unwrap();
    drop(db);
    let mut bytes = fs::read(&path).unwrap();
    let at = bytes.len() / 2;
    bytes[at] ^= 1;
    fs::write(&path, &bytes).unwrap();
    assert!(Database::open(&path).unwrap_err().contains("damaged"));
}

#[test]
fn a_failed_commit_leaves_the_old_file_and_the_old_tables() {
    let path = scratch("failed");
    let mut db = Database::open(&path).unwrap();
    db.execute("CREATE TABLE a (x INTEGER)", &[]).unwrap();
    db.execute("INSERT INTO a VALUES (1)", &[]).unwrap();
    let old = fs::read(&path).unwrap();
    // A folder where the new file must be written makes the write fail.
    let mut partial = path.clone().into_os_string();
    partial.push(".partial");
    fs::create_dir(&partial).unwrap();
    assert!(db.execute("INSERT INTO a VALUES (2)", &[]).is_err());
    assert_eq!(fs::read(&path).unwrap(), old);
    assert_eq!(db.execute("SELECT x FROM a", &[]).unwrap().rows, vec![vec![int(1)]]);
    // A failed COMMIT keeps the transaction open, so it can be tried again.
    db.execute("BEGIN", &[]).unwrap();
    db.execute("INSERT INTO a VALUES (3)", &[]).unwrap();
    assert!(db.execute("COMMIT", &[]).is_err());
    assert!(db.in_transaction());
    assert_eq!(fs::read(&path).unwrap(), old);
    fs::remove_dir(&partial).unwrap();
    db.execute("COMMIT", &[]).unwrap();
    let mut again = Database::open(&path).unwrap();
    assert_eq!(again.execute("SELECT x FROM a ORDER BY x", &[]).unwrap().rows, vec![vec![int(1)], vec![int(3)]]);
}

#[test]
fn a_read_or_a_no_op_writes_nothing() {
    let path = scratch("noop");
    let mut db = Database::open(&path).unwrap();
    db.execute("CREATE TABLE a (x INTEGER)", &[]).unwrap();
    fs::remove_file(&path).unwrap();
    db.execute("SELECT * FROM a", &[]).unwrap();
    db.execute("DELETE FROM a WHERE x = 1", &[]).unwrap();
    db.execute("BEGIN", &[]).unwrap();
    db.execute("COMMIT", &[]).unwrap();
    assert!(!path.exists(), "a statement that changed nothing wrote the file");
}
