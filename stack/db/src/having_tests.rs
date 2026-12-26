// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Tests for `count(*)` in HAVING and ORDER BY, for refusing an aggregate
//! nested in another before any row is read, and for `sum` and `avg` over
//! TEXT whatever the rows hold: the properties named in the docs of
//! `aggregate.rs` and `lib.rs`.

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

// ---- count(*) wherever an aggregate is allowed --------------------------

#[test]
fn count_star_in_having_and_order_by() {
    let mut t = sale();
    // The textbook grouped condition: only the groups with more than one row.
    assert_eq!(
        rows(&mut t, "SELECT region, count(*) FROM sale GROUP BY region HAVING count(*) > 1"),
        vec![vec![text("east"), int(2)], vec![text("west"), int(2)]]
    );
    // Ordering the groups by their count.
    assert_eq!(
        rows(&mut t, "SELECT region, count(*) FROM sale GROUP BY region ORDER BY count(*) DESC"),
        vec![vec![text("east"), int(2)], vec![text("west"), int(2)], vec![text("north"), int(1)]]
    );
    // Without GROUP BY there is one group over the whole table.
    assert_eq!(rows(&mut t, "SELECT count(*) FROM sale HAVING count(*) > 4"), vec![vec![int(5)]]);
    assert!(rows(&mut t, "SELECT count(*) FROM sale HAVING count(*) > 5").is_empty());
    // An aggregate in the select list makes ORDER BY count(*) grouped too.
    assert_eq!(rows(&mut t, "SELECT sum(amount) FROM sale ORDER BY count(*)"), vec![vec![int(42)]]);
    // It still parses, and the grouping rule still applies to what it names.
    assert!(parse::parse("SELECT region FROM sale HAVING count(*) > 1").is_ok());
    assert!(run(&mut t, "SELECT region FROM sale HAVING count(*) > 1").unwrap_err().contains("must be in GROUP BY"));
    // Everywhere an aggregate is not allowed, count(*) is refused too.
    for sql in [
        "SELECT region FROM sale WHERE count(*) > 1",
        "SELECT region FROM sale GROUP BY count(*)",
        "SELECT region FROM sale LIMIT count(*)",
        "INSERT INTO sale VALUES ('x', count(*))",
    ] {
        assert!(parse::parse(sql).is_err(), "{sql:?} was taken");
    }
}

// ---- an aggregate inside another ---------------------------------------

#[test]
fn a_nested_aggregate_is_refused_before_any_row_is_read() {
    let mut t = sale();
    // The parser still takes it (its bound is the depth limit), but running
    // it is refused at analysis, not in the middle of a group.
    assert!(parse::parse("SELECT sum(sum(amount)) FROM sale").is_ok());
    for sql in [
        "SELECT sum(sum(amount)) FROM sale",
        "SELECT max(min(amount)) FROM sale",
        "SELECT sum(count(*)) FROM sale",
        "SELECT sum(amount) FROM sale HAVING sum(sum(amount)) > 1",
        "SELECT sum(amount) FROM sale ORDER BY sum(sum(amount))",
    ] {
        assert!(run(&mut t, sql).unwrap_err().contains("cannot be nested"), "{sql}");
    }
}

// ---- sum and avg over text ---------------------------------------------

#[test]
fn sum_and_avg_over_text_are_refused_whatever_the_rows_hold() {
    let mut t = Tables::new();
    run(&mut t, "CREATE TABLE s (r TEXT)").unwrap();
    // Every row NULL: no value ever reaches the text arm of the fold, and
    // the query is still refused.
    run(&mut t, "INSERT INTO s VALUES (NULL), (NULL)").unwrap();
    assert!(run(&mut t, "SELECT avg(r) FROM s").unwrap_err().contains("avg can't take text"));
    assert!(run(&mut t, "SELECT sum(r) FROM s").unwrap_err().contains("sum can't take text"));
    // An empty table is refused too, before any group exists.
    run(&mut t, "CREATE TABLE e (r TEXT)").unwrap();
    assert!(run(&mut t, "SELECT avg(r) FROM e").unwrap_err().contains("avg can't take text"));
    // A text literal, and a grouped query over a text column.
    assert!(run(&mut t, "SELECT avg('a') FROM s").unwrap_err().contains("avg can't take text"));
    run(&mut t, "INSERT INTO s VALUES ('x')").unwrap();
    assert!(run(&mut t, "SELECT sum(r) FROM s GROUP BY r").unwrap_err().contains("sum can't take text"));
    // min and max still take text, and sum and avg still take INTEGER.
    assert_eq!(rows(&mut t, "SELECT min(r) FROM s"), vec![vec![text("x")]]);
    assert_eq!(rows(&mut t, "SELECT max(r) FROM s"), vec![vec![text("x")]]);
    run(&mut t, "CREATE TABLE n (x INTEGER)").unwrap();
    run(&mut t, "INSERT INTO n VALUES (1), (2)").unwrap();
    assert_eq!(rows(&mut t, "SELECT sum(x) FROM n"), vec![vec![int(3)]]);
    assert_eq!(rows(&mut t, "SELECT avg(x) FROM n"), vec![vec![int(1)]]);
}

// ---- the grouping rule the docs now state ------------------------------

#[test]
fn the_whole_expression_may_be_a_group_by_expression() {
    let mut t = sale();
    assert_eq!(
        rows(&mut t, "SELECT region || '!' FROM sale GROUP BY region || '!'"),
        vec![vec![text("east!")], vec![text("north!")], vec![text("west!")]]
    );
}

#[test]
fn count_star_picked_alone_makes_having_legal_without_group_by() {
    let mut t = sale();
    // `count(*)` picked on its own is an aggregate too, so HAVING without
    // GROUP BY is allowed: one implicit group over the whole table, as in SQL.
    assert_eq!(rows(&mut t, "SELECT count(*) FROM sale HAVING 1 = 1"), vec![vec![int(5)]]);
    assert!(rows(&mut t, "SELECT count(*) FROM sale HAVING 1 = 2").is_empty());
    // An empty table is one group of zero rows.
    run(&mut t, "CREATE TABLE e (x INTEGER)").unwrap();
    assert_eq!(rows(&mut t, "SELECT count(*) FROM e HAVING 1 = 1"), vec![vec![int(0)]]);
    // Without HAVING it is the same one group, so LIMIT 2 leaves its one row.
    assert_eq!(rows(&mut t, "SELECT count(*) FROM sale LIMIT 2"), vec![vec![int(5)]]);
    // Without GROUP BY and without any aggregate, HAVING is still refused.
    assert!(run(&mut t, "SELECT region FROM sale HAVING 1 = 1").unwrap_err().contains("HAVING"));
}
