// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! `db`: an embedded SQL database in one file, written in Rattle with no C
//! library. Issue #281.
//!
//! ```text
//! let mut db = Database::open(Path::new("shop.db"))?;
//! db.execute("CREATE TABLE item (id INTEGER PRIMARY KEY, name TEXT NOT NULL)", &[])?;
//! db.execute("INSERT INTO item VALUES (?, ?)", &[Value::Int(1), Value::Text("tea".into())])?;
//! let found = db.execute("SELECT name FROM item WHERE id = ?", &[Value::Int(1)])?;
//! ```
//!
//! Owns: the values (`value`), SQL text to a statement (`parse`), running
//! it on the tables in memory (`engine`), the aggregates and GROUP BY
//! (`aggregate`), joins and qualified names (`join`), the file's bytes (`file`), and the file on the disk with
//! its commits (`store`). Never absorbs: a server or a network protocol
//! (the `postgres` crate speaks to one).
//!
//! The properties it keeps, tested in `tests.rs`, `aggregate_tests.rs`,
//! `analysis_tests.rs`, `having_tests.rs`, `expr_tests.rs`, `join/tests.rs` and
//! `review_tests.rs`:
//! - SQL is CREATE TABLE (INTEGER and TEXT columns, PRIMARY KEY, NOT
//!   NULL), DROP TABLE, INSERT, SELECT (WHERE, GROUP BY, HAVING, ORDER
//!   BY, LIMIT, OFFSET, `count(*)`, `count(expr)` and the aggregates
//!   `sum`, `avg`, `min` and `max` in the SELECT list, HAVING and ORDER
//!   BY), UPDATE and DELETE; anything else, and anything after the
//!   statement, is an error;
//! - SELECT may `[INNER] JOIN ... ON` further tables, each known by its
//!   alias or its name; a column may be written `t.col`, a plain name that
//!   two tables have is an error even when no row is read, and the joins are
//!   bounded in work (`MAX_JOIN_WORK`), width and rows;
//! - values from the program go in only as `?` parameters, one for each,
//!   and are data however they read;
//! - typing is strict: a value that does not fit its column, a NULL in a
//!   NOT NULL column and a repeated primary key are refused; a primary key is
//!   indexed in memory, and inserts, updates, deletes and reopening keep it
//!   in step;
//! - NULL is unknown: a comparison with it is unknown and WHERE keeps only
//!   rows whose condition is true; overflow and division by zero are
//!   errors, never a wrong number;
//! - `group` and `having` are reserved words; the aggregate names `sum`,
//!   `avg`, `min` and `max` are read as functions only when `(` follows
//!   and stay usable as names otherwise;
//! - an aggregate skips NULLs and gives NULL over an empty group, `sum`
//!   and `avg` need numbers, add up in `i128` so the row order does not
//!   matter, and report an overflow only when the final result does not
//!   fit i64; `count(expr)` counts the rows where it is not NULL; in a
//!   GROUP BY query a column named outside an aggregate must be a
//!   grouping column or the whole expression must be a GROUP BY
//!   expression, every column a SELECT names must exist in the table,
//!   and HAVING keeps the groups whose condition is true;
//! - a statement is all or nothing, and a transaction too: a failed
//!   statement changes nothing, and ROLLBACK forgets every change since
//!   BEGIN;
//! - what committed is in the file when `execute` returns, and is there
//!   when it opens again; a file that is cut short or damaged anywhere is
//!   refused whole, and a failed commit leaves the old file.
//!
//! Each commit writes the whole file, and the whole database is held in
//! memory: it fits an app's own data, not a data warehouse. One process
//! at a time opens a file.

pub mod aggregate;
pub mod engine;
pub mod file;
pub mod join;
pub mod parse;
pub mod store;
pub mod value;
#[cfg(test)]
mod aggregate_tests;
#[cfg(test)]
mod analysis_tests;
#[cfg(test)]
mod depth_tests;
#[cfg(test)]
mod expr_tests;
#[cfg(test)]
mod having_tests;
#[cfg(test)]
mod review_tests;
#[cfg(test)]
mod stress_tests;
#[cfg(test)]
mod tests;
