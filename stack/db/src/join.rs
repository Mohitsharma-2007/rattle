// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! `JOIN ... ON` and qualified column names. Pure.
//!
//! A joined table's columns are called `q.col`, where `q` is the table's
//! alias, or its name when it has none. A name that SQL creates never holds
//! a `.`, so the two cannot clash. Before a SELECT runs, every column it names is
//! rewritten to that full form, or to the plain one when there is no join,
//! and the rest of the engine sees ordinary names.
//!
//! The work of the joins is bounded before it is done: each pair of rows
//! looked at costs the columns of the joined row plus the nodes of the `ON`
//! condition, and a SELECT's joins cost `MAX_JOIN_WORK` at most in all. An
//! `ON` that is one equality between two columns of the same type looks the
//! new table's rows up by value, so only the pairs that match are counted.

use std::collections::HashMap;

use crate::engine::{self, Table, Tables};
use crate::parse::{ColumnDef, Expr, Join, Op, Pick};
use crate::value::Value;

/// The most tables one SELECT may join to the first.
pub const MAX_JOINS: usize = 64;
/// The most columns a joined row may hold.
pub const MAX_JOIN_COLUMNS: usize = 10_000;
/// The most rows one JOIN may build.
pub const MAX_JOIN_ROWS: usize = 1_000_000;
/// The most work the joins of one SELECT may do, in values read.
pub const MAX_JOIN_WORK: usize = 30_000_000;

/// One table in scope: what qualifies its columns, and their names.
struct Source<'a> {
    qualifier: &'a str,
    table: &'a Table,
}

/// The expressions of a SELECT that name columns.
#[derive(Clone)]
pub struct Exprs {
    pub picks: Vec<Pick>,
    pub filter: Option<Expr>,
    pub group: Vec<Expr>,
    pub having: Option<Expr>,
    pub order: Vec<(Expr, bool)>,
}

impl Exprs {
    fn each(&mut self) -> impl Iterator<Item = &mut Expr> {
        let picked = self.picks.iter_mut().filter_map(|p| match p {
            Pick::Expr(expr, _) => Some(expr),
            Pick::All => None,
        });
        picked
            .chain(self.filter.iter_mut())
            .chain(self.group.iter_mut())
            .chain(self.having.iter_mut())
            .chain(self.order.iter_mut().map(|(expr, _)| expr))
    }
}

/// Rewrites every column of `expr` to the name it has in the rows the SELECT
/// reads: an unknown qualifier or column, or a plain name that two tables in
/// scope have, is an error here, whether or not any row is read.
fn resolve(expr: &mut Expr, sources: &[Source], joined: bool) -> Result<(), String> {
    match expr {
        Expr::Value(_) | Expr::Param(_) | Expr::Count(None) => Ok(()),
        Expr::Column(name) => {
            *name = full_name(name, sources, joined)?;
            Ok(())
        }
        Expr::Not(inner) | Expr::Neg(inner) | Expr::IsNull(inner, _) | Expr::Agg(_, inner) | Expr::Count(Some(inner)) => {
            resolve(inner, sources, joined)
        }
        Expr::Binary(_, a, b) => {
            resolve(a, sources, joined)?;
            resolve(b, sources, joined)
        }
    }
}

fn full_name(name: &str, sources: &[Source], joined: bool) -> Result<String, String> {
    let has = |source: &Source, column: &str| source.table.columns.iter().any(|c| c.name == column);
    let (source, column) = match name.split_once('.') {
        Some((qualifier, column)) => {
            let source = sources.iter().find(|s| s.qualifier == qualifier).ok_or_else(|| format!("no table or alias {qualifier}"))?;
            if !has(source, column) {
                return Err(format!("no column {name}"));
            }
            (source, column)
        }
        None => {
            let mut found = sources.iter().filter(|s| has(s, name));
            let source = found.next().ok_or_else(|| format!("no column {name}"))?;
            if found.next().is_some() {
                return Err(format!("column {name} is ambiguous"));
            }
            (source, name)
        }
    };
    Ok(if joined { format!("{}.{column}", source.qualifier) } else { column.to_string() })
}

fn size(expr: &Expr) -> usize {
    match expr {
        Expr::Value(_) | Expr::Param(_) | Expr::Column(_) | Expr::Count(None) => 1,
        Expr::Not(inner) | Expr::Neg(inner) | Expr::IsNull(inner, _) | Expr::Agg(_, inner) | Expr::Count(Some(inner)) => {
            1 + size(inner)
        }
        Expr::Binary(_, a, b) => 1 + size(a) + size(b),
    }
}

/// When `on` is `old = new`, one column of the tables joined so far and one
/// of the new table (which starts at `offset`), both of one type: their
/// positions. Such a condition cannot be an error, so the pairs a lookup
/// skips are exactly those it would have refused.
fn key(on: &Expr, columns: &[ColumnDef], offset: usize) -> Option<(usize, usize)> {
    let Expr::Binary(Op::Eq, a, b) = on else { return None };
    let (Expr::Column(a), Expr::Column(b)) = (&**a, &**b) else { return None };
    let at = |name: &str| columns.iter().position(|c| c.name == name);
    let (a, b) = (at(a)?, at(b)?);
    let (old, new) = if a < b { (a, b) } else { (b, a) };
    (old < offset && new >= offset && columns[old].ty == columns[new].ty).then(|| (old, new - offset))
}

/// A SELECT on one table, with or without an alias: the qualified names are
/// checked and made plain.
pub fn plain(name: &str, alias: Option<&str>, table: &Table, exprs: &mut Exprs) -> Result<(), String> {
    let sources = [Source { qualifier: alias.unwrap_or(name), table }];
    exprs.each().try_for_each(|expr| resolve(expr, &sources, false))
}

/// A SELECT with joins: the rows they build, as one table whose columns are
/// called `q.col`, and the SELECT's columns rewritten to those names.
pub fn joined(
    tables: &Tables,
    name: &str,
    alias: Option<&str>,
    joins: &[Join],
    exprs: &mut Exprs,
    params: &[Value],
) -> Result<Table, String> {
    if joins.len() > MAX_JOINS {
        return Err(format!("a SELECT joins {MAX_JOINS} tables at most"));
    }
    let find = |name: &str| tables.get(name).ok_or_else(|| format!("no table {name}"));
    let mut sources: Vec<Source> = Vec::new();
    let mut out = Table::empty(Vec::new());
    let mut spent = 0usize;
    let first = std::iter::once((name, alias, None));
    for (name, alias, on) in first.chain(joins.iter().map(|j| (j.table.as_str(), j.alias.as_deref(), Some(&j.on)))) {
        let table = find(name)?;
        let qualifier = alias.unwrap_or(name);
        if sources.iter().any(|s| s.qualifier == qualifier) {
            return Err(format!("{qualifier} is named twice in FROM: give it an alias"));
        }
        sources.push(Source { qualifier, table });
        let offset = out.columns.len();
        if offset + table.columns.len() > MAX_JOIN_COLUMNS {
            return Err(format!("a joined row holds {MAX_JOIN_COLUMNS} columns at most"));
        }
        out.columns.extend(table.columns.iter().map(|c| ColumnDef {
            name: format!("{qualifier}.{}", c.name),
            primary_key: false,
            ..c.clone()
        }));
        let Some(on) = on else {
            out.rows = table.rows.clone();
            continue;
        };
        // ON sees the tables joined so far, not the later ones.
        let mut on = on.clone();
        resolve(&mut on, &sources, true)?;
        let width = out.columns.len() + size(&on);
        let key = key(&on, &out.columns, offset);
        let mut by_value: HashMap<&Value, Vec<&Vec<Value>>> = HashMap::new();
        let pairs = match key {
            Some((old, new)) => {
                for row in table.rows.iter().filter(|row| row[new] != Value::Null) {
                    by_value.entry(&row[new]).or_default().push(row);
                }
                out.rows.iter().fold(0usize, |n, row| n.saturating_add(by_value.get(&row[old]).map_or(0, Vec::len)))
            }
            None => out.rows.len().saturating_mul(table.rows.len()),
        };
        spent = spent.saturating_add(pairs.saturating_mul(width));
        if spent > MAX_JOIN_WORK {
            return Err(format!("the joins look at {MAX_JOIN_WORK} values at most"));
        }
        let every: Vec<&Vec<Value>> = if key.is_none() { table.rows.iter().collect() } else { Vec::new() };
        let mut rows = Vec::new();
        for left in &out.rows {
            let matching: &[&Vec<Value>] = match key {
                Some((old, _)) => by_value.get(&left[old]).map_or(&[], Vec::as_slice),
                None => &every,
            };
            for right in matching {
                let mut row = Vec::with_capacity(out.columns.len());
                row.extend_from_slice(left);
                row.extend_from_slice(right);
                if key.is_some() || engine::holds(&on, &out, &row, params)? {
                    if rows.len() == MAX_JOIN_ROWS {
                        return Err(format!("a join builds {MAX_JOIN_ROWS} rows at most"));
                    }
                    rows.push(row);
                }
            }
        }
        out.rows = rows;
    }
    exprs.each().try_for_each(|expr| resolve(expr, &sources, true))?;
    Ok(out)
}

#[cfg(test)]
mod tests;
