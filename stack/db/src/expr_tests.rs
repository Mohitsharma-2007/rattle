// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Tests for aggregates inside larger expressions: a bare `count(*)` next to
//! an operator parses and runs like `sum(x) + 1` does, and `count(*)`
//! picked on its own is the same aggregate; and `sum` and `avg` refuse a `||`
//! concatenation before any row of the group is read, whatever the rows hold.

use crate::engine::{self, Output, Tables};
use crate::parse;
use crate::value::Value;

fn int(n: i64) -> Value {
    Value::Int(n)
}

fn text(t: &str) -> Value {
    Value::Text(t.into())
}

/// Runs `sql` with no parameters on tables in memory.
fn run(tables: &mut Tables, sql: &str) -> Result<Output, String> {
    let (statement, wanted) = parse::parse(sql)?;
    assert_eq!(wanted, 0, "{sql}");
    engine::run(tables, &statement, &[])
}

fn rows(tables: &mut Tables, sql: &str) -> Vec<Vec<Value>> {
    run(tables, sql).unwrap().rows
}

/// A table `sale (region TEXT, amount INTEGER)` with five rows; west has
/// one amount, NULL.
fn sale() -> Tables {
    let mut tables = Tables::new();
    run(&mut tables, "CREATE TABLE sale (region TEXT, amount INTEGER)").unwrap();
    run(&mut tables, "INSERT INTO sale VALUES ('east', 10), ('west', 20), ('east', 5), ('west', NULL), ('north', 7)").unwrap();
    tables
}

// ---- a bare count(*) inside a larger select-list expression --------------

#[test]
fn a_bare_count_star_inside_a_larger_expression_parses_and_runs() {
    let mut t = sale();
    // Five rows, so count(*) is 5: the bare form runs like the
    // parenthesized one, and like sum(amount) + 1 over the same table.
    assert_eq!(rows(&mut t, "SELECT count(*) + 1 FROM sale"), vec![vec![int(6)]]);
    assert_eq!(rows(&mut t, "SELECT (count(*) + 1) FROM sale"), vec![vec![int(6)]]);
    assert_eq!(rows(&mut t, "SELECT sum(amount) + 1 FROM sale"), vec![vec![int(43)]]);
    assert_eq!(rows(&mut t, "SELECT count(*) * 2 FROM sale"), vec![vec![int(10)]]);
    assert_eq!(rows(&mut t, "SELECT count(*) > 1 FROM sale"), vec![vec![int(1)]]);
    // Picked on its own, count(*) is the same aggregate.
    assert_eq!(rows(&mut t, "SELECT count(*) FROM sale"), vec![vec![int(5)]]);
    // Beside it stands what is one value for the group; a bare column is not.
    assert_eq!(rows(&mut t, "SELECT count(*), 7 FROM sale"), vec![vec![int(5), int(7)]]);
    assert!(run(&mut t, "SELECT count(*), region FROM sale").unwrap_err().contains("region must be in GROUP BY"));
    assert!(run(&mut t, "SELECT count(*) FROM sale ORDER BY region").unwrap_err().contains("region must be in GROUP BY"));
}

// ---- sum and avg over a || concatenation are refused up front -------------

#[test]
fn sum_and_avg_over_a_concat_are_refused_whatever_the_rows_hold() {
    let mut t = Tables::new();
    run(&mut t, "CREATE TABLE s (r TEXT)").unwrap();
    // Every row NULL: no value ever reaches the text arm of the fold, and
    // the query is still refused before any row is read.
    run(&mut t, "INSERT INTO s VALUES (NULL), (NULL)").unwrap();
    assert!(run(&mut t, "SELECT sum(r || 'x') FROM s").unwrap_err().contains("sum can't take text"));
    assert!(run(&mut t, "SELECT avg(r || 'x') FROM s").unwrap_err().contains("avg can't take text"));
    // An empty table is refused too, before any group exists.
    run(&mut t, "CREATE TABLE e (r TEXT)").unwrap();
    assert!(run(&mut t, "SELECT sum(r || 'x') FROM e").unwrap_err().contains("sum can't take text"));
    // Once a row holds text the same queries fail the same way.
    run(&mut t, "INSERT INTO s VALUES ('a')").unwrap();
    assert!(run(&mut t, "SELECT sum(r || 'x') FROM s").unwrap_err().contains("sum can't take text"));
    // min and max still take text, concatenation included.
    assert_eq!(rows(&mut t, "SELECT min(r || 'x') FROM s"), vec![vec![text("ax")]]);
    assert_eq!(rows(&mut t, "SELECT max(r || 'x') FROM s"), vec![vec![text("ax")]]);
    // A concatenation never yields a number, so it is refused over an
    // INTEGER column too, while an ordinary integer expression still works.
    run(&mut t, "CREATE TABLE n (x INTEGER)").unwrap();
    run(&mut t, "INSERT INTO n VALUES (1), (2)").unwrap();
    assert!(run(&mut t, "SELECT sum(x || 'x') FROM n").unwrap_err().contains("can't take text"));
    assert_eq!(rows(&mut t, "SELECT sum(x + 1) FROM n"), vec![vec![int(5)]]);
}
