// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Running a statement on the tables in memory. Pure.
//!
//! A statement is all or nothing: it works on a copy of the one table it
//! changes and puts the copy in only when every row succeeded, so a
//! failed INSERT of many rows, or an UPDATE that breaks a key half way,
//! leaves the table as it was.
//!
//! NULL is unknown, as in SQL: a comparison with NULL is unknown, and
//! WHERE keeps a row only when its condition is true. Arithmetic that
//! overflows, or divides by zero, is an error, never a wrong number.
//!
//! A SELECT with GROUP BY or an aggregate returns one row per group: the
//! aggregates fold the group's rows as they are read (see `aggregate`),
//! `count(*)` counts the rows of a group, `count(expr)` counts the rows
//! where `expr` is not NULL, and HAVING keeps the groups whose condition
//! is true.
//!
//! `JOIN ... ON` builds one table from several before any of that (see
//! `join`).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::aggregate;
use crate::join::{self, Exprs};
use crate::parse::{Agg, ColumnDef, Expr, Op, Pick, Statement};
use crate::value::Value;

/// The most rows one table may hold.
pub const MAX_ROWS: usize = 10_000_000;

/// One table.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub columns: Vec<ColumnDef>,
    pub rows: Vec<Vec<Value>>,
    /// A primary key's value to its row. It is empty for a table with no key.
    key_index: HashMap<Value, usize>,
}

impl Table {
    fn column(&self, name: &str) -> Result<usize, String> {
        self.columns.iter().position(|c| c.name == name).ok_or_else(|| format!("no column {name}"))
    }

    /// An empty table. It cannot have a key to look up yet.
    pub(crate) fn empty(columns: Vec<ColumnDef>) -> Table {
        Table { columns, rows: Vec::new(), key_index: HashMap::new() }
    }

    /// A table before check has validated it and reindex has built its key map.
    pub(crate) fn from_parts(columns: Vec<ColumnDef>, rows: Vec<Vec<Value>>) -> Table {
        Table { columns, rows, key_index: HashMap::new() }
    }

    fn primary_key_column(&self) -> Option<usize> {
        self.columns.iter().position(|c| c.primary_key)
    }

    pub(crate) fn reindex(&mut self) {
        self.key_index.clear();
        if let Some(pk) = self.primary_key_column() {
            for (at, row) in self.rows.iter().enumerate() {
                self.key_index.insert(row[pk].clone(), at);
            }
        }
    }

    fn new_keys(&self) -> Vec<Option<BTreeSet<&Value>>> {
        self.columns.iter().map(|c| c.primary_key.then(BTreeSet::new)).collect()
    }

    /// Checks one row's type and NOT NULL. Uniqueness of the primary key is
    /// checked in row order by the caller that owns a key set.
    fn check_shape(&self, row: &[Value]) -> Result<(), String> {
        if row.len() != self.columns.len() {
            return Err("a row has the wrong number of values".into());
        }
        for (value, column) in row.iter().zip(&self.columns) {
            if !value.fits(column.ty) {
                return Err(format!("column {}: {} does not fit {:?}", column.name, shown(value), column.ty));
            }
            if column.not_null && *value == Value::Null {
                return Err(format!("column {} may not be NULL", column.name));
            }
        }
        Ok(())
    }

    /// Whether every row fits its columns: the type, NOT NULL, and a
    /// primary key that no two rows share.
    pub fn check(&self) -> Result<(), String> {
        let mut keys = self.new_keys();
        for row in &self.rows {
            self.check_shape(row)?;
            for (i, column) in self.columns.iter().enumerate() {
                if column.primary_key && !keys[i].as_mut().expect("a key set exists for the column").insert(&row[i]) {
                    return Err(format!("column {}: {} is there already", column.name, shown(&row[i])));
                }
            }
        }
        Ok(())
    }

    /// Checks the rows about to be appended against the schema and the index.
    /// Nothing is changed on an error.
    fn check_added(&self, added: &[Vec<Value>]) -> Result<(), String> {
        if added.is_empty() {
            return Ok(());
        }
        let pk = self.primary_key_column();
        let mut new_keys: BTreeSet<&Value> = BTreeSet::new();
        for row in added {
            self.check_shape(row)?;
            if let Some(pk) = pk {
                let value = &row[pk];
                if self.key_index.contains_key(value) || !new_keys.insert(value) {
                    return Err(format!("column {}: {} is there already", self.columns[pk].name, shown(value)));
                }
            }
        }
        Ok(())
    }

    /// Appends rows that check_added accepted and records their keys.
    fn append(&mut self, added: Vec<Vec<Value>>) {
        let start = self.rows.len();
        if let Some(pk) = self.primary_key_column() {
            let keys: Vec<Value> = added.iter().map(|row| row[pk].clone()).collect();
            self.rows.extend(added);
            for (offset, key) in keys.into_iter().enumerate() {
                self.key_index.insert(key, start + offset);
            }
        } else {
            self.rows.extend(added);
        }
    }

    /// Validates and applies row replacements in place. A type or key error
    /// leaves the rows and the index as they were.
    fn apply_updates(&mut self, updates: Vec<(usize, Vec<Value>)>) -> Result<usize, String> {
        if updates.is_empty() {
            return Ok(0);
        }
        for (_, row) in &updates {
            self.check_shape(row)?;
        }
        let changed = updates.len();
        let Some(pk) = self.primary_key_column() else {
            for (at, row) in updates {
                self.rows[at] = row;
            }
            return Ok(changed);
        };
        let old_keys: Vec<Value> = updates.iter().map(|(at, _)| self.rows[*at][pk].clone()).collect();
        let new_keys: Vec<Value> = updates.iter().map(|(_, row)| row[pk].clone()).collect();
        // Remove every old key first, so moving or swapping keys is allowed.
        for key in &old_keys {
            self.key_index.remove(key);
        }
        let mut seen: BTreeSet<&Value> = BTreeSet::new();
        let mut conflict: Option<String> = None;
        for key in &new_keys {
            if self.key_index.contains_key(key) || !seen.insert(key) {
                conflict = Some(format!("column {}: {} is there already", self.columns[pk].name, shown(key)));
                break;
            }
        }
        if let Some(error) = conflict {
            for (i, key) in old_keys.into_iter().enumerate() {
                self.key_index.insert(key, updates[i].0);
            }
            return Err(error);
        }
        for ((at, row), key) in updates.into_iter().zip(new_keys) {
            self.rows[at] = row;
            self.key_index.insert(key, at);
        }
        Ok(changed)
    }

    /// Deletes the rows whose flag is false, keeping the others in order and
    /// moving their primary-key entries to their new positions.
    fn retain_rows(&mut self, keep: &[bool]) -> usize {
        let changed = keep.iter().filter(|kept| !**kept).count();
        let Some(pk) = self.primary_key_column() else {
            let mut at = 0usize;
            self.rows.retain(|_| {
                let kept = keep[at];
                at += 1;
                kept
            });
            return changed;
        };
        let mut new_position = vec![0usize; self.rows.len()];
        let mut next = 0usize;
        for (old_at, (row, kept)) in self.rows.iter().zip(keep).enumerate() {
            if *kept {
                new_position[old_at] = next;
                next += 1;
            } else {
                self.key_index.remove(&row[pk]);
            }
        }
        for position in self.key_index.values_mut() {
            *position = new_position[*position];
        }
        let mut at = 0usize;
        self.rows.retain(|_| {
            let kept = keep[at];
            at += 1;
            kept
        });
        changed
    }
}

fn shown(value: &Value) -> String {
    match value {
        Value::Null => "NULL".into(),
        Value::Int(n) => n.to_string(),
        Value::Text(t) => format!("'{}'", t.replace('\'', "''")),
    }
}

/// The tables by name.
pub type Tables = BTreeMap<String, Table>;

/// What a statement gives back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Output {
    /// The names of the columns a SELECT returns.
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    /// How many rows an INSERT, UPDATE or DELETE changed.
    pub changed: usize,
}

/// Where a column is read from while an expression is evaluated: no row
/// (VALUES, LIMIT, OFFSET), one row, or every row of a group.
#[derive(Clone, Copy)]
enum Scope<'a> {
    None,
    Row(&'a [Value]),
    Group(&'a [&'a [Value]]),
}

/// An expression whose column names have been resolved to their positions.
/// It is built once per SELECT and evaluated once per candidate row or group.
#[derive(Clone, Debug)]
enum BoundExpr {
    Value(Value),
    Param(usize),
    Column(usize, String),
    Not(Box<BoundExpr>),
    Neg(Box<BoundExpr>),
    IsNull(Box<BoundExpr>, bool),
    Binary(Op, Box<BoundExpr>, Box<BoundExpr>),
    Agg(Agg, Box<BoundExpr>),
    Count(Option<Box<BoundExpr>>),
}

#[derive(Clone, Debug)]
enum BoundPick {
    All,
    Expr(BoundExpr),
}

/// The expressions of a SELECT, with their column positions resolved.
struct BoundExprs {
    picks: Vec<BoundPick>,
    group: Vec<BoundExpr>,
    having: Option<BoundExpr>,
    order: Vec<(BoundExpr, bool)>,
}

impl BoundExprs {
    fn bind(exprs: &Exprs, table: &Table) -> Result<BoundExprs, String> {
        Ok(BoundExprs {
            picks: exprs
                .picks
                .iter()
                .map(|pick| match pick {
                    Pick::All => Ok(BoundPick::All),
                    Pick::Expr(expr, _) => Ok(BoundPick::Expr(bind_expr(expr, table)?)),
                })
                .collect::<Result<_, String>>()?,
            group: exprs.group.iter().map(|expr| bind_expr(expr, table)).collect::<Result<_, _>>()?,
            having: exprs.having.as_ref().map(|expr| bind_expr(expr, table)).transpose()?,
            order: exprs
                .order
                .iter()
                .map(|(expr, descending)| Ok((bind_expr(expr, table)?, *descending)))
                .collect::<Result<_, String>>()?,
        })
    }
}

fn bind_expr(expr: &Expr, table: &Table) -> Result<BoundExpr, String> {
    Ok(match expr {
        Expr::Value(value) => BoundExpr::Value(value.clone()),
        Expr::Param(index) => BoundExpr::Param(*index),
        Expr::Column(name) => BoundExpr::Column(table.column(name)?, name.clone()),
        Expr::Not(inner) => BoundExpr::Not(Box::new(bind_expr(inner, table)?)),
        Expr::Neg(inner) => BoundExpr::Neg(Box::new(bind_expr(inner, table)?)),
        Expr::IsNull(inner, negated) => BoundExpr::IsNull(Box::new(bind_expr(inner, table)?), *negated),
        Expr::Binary(op, a, b) => BoundExpr::Binary(*op, Box::new(bind_expr(a, table)?), Box::new(bind_expr(b, table)?)),
        Expr::Agg(agg, inner) => BoundExpr::Agg(*agg, Box::new(bind_expr(inner, table)?)),
        Expr::Count(inner) => BoundExpr::Count(inner.as_ref().map(|inner| bind_expr(inner, table)).transpose()?.map(Box::new)),
    })
}

/// The value of `expr` in `scope`; `Scope::None` where no row is in scope
/// (VALUES, LIMIT, OFFSET), where naming a column is an error.
fn eval(expr: &Expr, table: &Table, scope: Scope, params: &[Value]) -> Result<Value, String> {
    Ok(match expr {
        Expr::Value(v) => v.clone(),
        Expr::Param(i) => params.get(*i).cloned().ok_or("a parameter is missing")?,
        Expr::Column(name) => match scope {
            Scope::Row(row) => row[table.column(name)?].clone(),
            Scope::Group(rows) => match rows.first() {
                Some(row) => row[table.column(name)?].clone(),
                None => return Err(format!("{name}: no column can be named in an empty group")),
            },
            Scope::None => return Err(format!("{name}: no column can be named here")),
        },
        Expr::Agg(agg, inner) => match scope {
            Scope::Group(rows) => {
                aggregate::fold(*agg, rows.iter().copied().map(|row| eval(inner, table, Scope::Row(row), params)))?
            }
            _ => return Err("an aggregate needs a group".into()),
        },
        Expr::Count(inner) => match scope {
            Scope::Group(rows) => match inner {
                None => Value::Int(rows.len() as i64),
                Some(inner) => {
                    let mut n: i64 = 0;
                    for row in rows {
                        if eval(inner, table, Scope::Row(row), params)? != Value::Null {
                            n += 1;
                        }
                    }
                    Value::Int(n)
                }
            },
            _ => return Err("an aggregate needs a group".into()),
        },
        Expr::Not(inner) => Value::of_truth(eval(inner, table, scope, params)?.truth()?.map(|b| !b)),
        Expr::Neg(inner) => match eval(inner, table, scope, params)? {
            Value::Null => Value::Null,
            Value::Int(n) => Value::Int(n.checked_neg().ok_or("an integer overflowed")?),
            Value::Text(_) => return Err("can't negate text".into()),
        },
        Expr::IsNull(inner, negated) => Value::of_truth(Some((eval(inner, table, scope, params)? == Value::Null) != *negated)),
        Expr::Binary(Op::And, a, b) => {
            let (a, b) = (eval(a, table, scope, params)?.truth()?, eval(b, table, scope, params)?.truth()?);
            Value::of_truth(match (a, b) {
                (Some(false), _) | (_, Some(false)) => Some(false),
                (Some(true), Some(true)) => Some(true),
                _ => None,
            })
        }
        Expr::Binary(Op::Or, a, b) => {
            let (a, b) = (eval(a, table, scope, params)?.truth()?, eval(b, table, scope, params)?.truth()?);
            Value::of_truth(match (a, b) {
                (Some(true), _) | (_, Some(true)) => Some(true),
                (Some(false), Some(false)) => Some(false),
                _ => None,
            })
        }
        Expr::Binary(op, a, b) => binary(*op, eval(a, table, scope, params)?, eval(b, table, scope, params)?)?,
    })
}

fn eval_bound(expr: &BoundExpr, scope: Scope, params: &[Value]) -> Result<Value, String> {
    Ok(match expr {
        BoundExpr::Value(v) => v.clone(),
        BoundExpr::Param(i) => params.get(*i).cloned().ok_or("a parameter is missing")?,
        BoundExpr::Column(at, name) => match scope {
            Scope::Row(row) => row[*at].clone(),
            Scope::Group(rows) => match rows.first() {
                Some(row) => row[*at].clone(),
                None => return Err(format!("{name}: no column can be named in an empty group")),
            },
            Scope::None => return Err(format!("{name}: no column can be named here")),
        },
        BoundExpr::Agg(agg, inner) => match scope {
            Scope::Group(rows) => match &**inner {
                BoundExpr::Column(at, _) => aggregate::fold_column(*agg, rows, *at)?,
                _ => aggregate::fold(*agg, rows.iter().copied().map(|row| eval_bound(inner, Scope::Row(row), params)))?,
            },
            _ => return Err("an aggregate needs a group".into()),
        },
        BoundExpr::Count(inner) => match scope {
            Scope::Group(rows) => match inner {
                None => Value::Int(rows.len() as i64),
                Some(inner) => {
                    if let BoundExpr::Column(at, _) = &**inner {
                        return Ok(Value::Int(rows.iter().filter(|row| &row[*at] != &Value::Null).count() as i64));
                    }
                    let mut n: i64 = 0;
                    for row in rows {
                        if eval_bound(inner, Scope::Row(row), params)? != Value::Null {
                            n += 1;
                        }
                    }
                    Value::Int(n)
                }
            },
            _ => return Err("an aggregate needs a group".into()),
        },
        BoundExpr::Not(inner) => Value::of_truth(eval_bound(inner, scope, params)?.truth()?.map(|b| !b)),
        BoundExpr::Neg(inner) => match eval_bound(inner, scope, params)? {
            Value::Null => Value::Null,
            Value::Int(n) => Value::Int(n.checked_neg().ok_or("an integer overflowed")?),
            Value::Text(_) => return Err("can't negate text".into()),
        },
        BoundExpr::IsNull(inner, negated) => Value::of_truth(Some((eval_bound(inner, scope, params)? == Value::Null) != *negated)),
        BoundExpr::Binary(Op::And, a, b) => {
            let (a, b) = (eval_bound(a, scope, params)?.truth()?, eval_bound(b, scope, params)?.truth()?);
            Value::of_truth(and_truth(a, b))
        }
        BoundExpr::Binary(Op::Or, a, b) => {
            let (a, b) = (eval_bound(a, scope, params)?.truth()?, eval_bound(b, scope, params)?.truth()?);
            Value::of_truth(or_truth(a, b))
        }
        BoundExpr::Binary(op, a, b) => binary(*op, eval_bound(a, scope, params)?, eval_bound(b, scope, params)?)?,
    })
}

fn and_truth(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    if a == Some(false) || b == Some(false) {
        Some(false)
    } else if a == Some(true) && b == Some(true) {
        Some(true)
    } else {
        None
    }
}

fn or_truth(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    if a == Some(true) || b == Some(true) {
        Some(true)
    } else if a == Some(false) && b == Some(false) {
        Some(false)
    } else {
        None
    }
}

fn is_comparison(op: Op) -> bool {
    matches!(op, Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge)
}

/// The truth of a comparison without wrapping it in a Value and unpacking it
/// again. NULL stays unknown, and a type mismatch gives the error binary gives.
fn compare(op: Op, a: &Value, b: &Value) -> Result<Option<bool>, String> {
    if a == &Value::Null || b == &Value::Null {
        return Ok(None);
    }
    if !matches!((a, b), (Value::Int(_), Value::Int(_)) | (Value::Text(_), Value::Text(_))) {
        return Err(format!("{op:?} can't take {} and {}", shown(a), shown(b)));
    }
    let order = a.sort_cmp(b);
    Ok(Some(match op {
        Op::Eq => order.is_eq(),
        Op::Ne => order.is_ne(),
        Op::Lt => order.is_lt(),
        Op::Le => order.is_le(),
        Op::Gt => order.is_gt(),
        Op::Ge => order.is_ge(),
        _ => unreachable!("compare takes a comparison"),
    }))
}

/// The truth of a bound expression used as a condition. AND and OR still read
/// both sides, as eval_bound does, so an error on the right is not hidden.
fn truth_bound(expr: &BoundExpr, scope: Scope, params: &[Value]) -> Result<Option<bool>, String> {
    match expr {
        BoundExpr::Not(inner) => Ok(truth_bound(inner, scope, params)?.map(|b| !b)),
        BoundExpr::IsNull(inner, negated) => {
            Ok(Some((eval_bound(inner, scope, params)? == Value::Null) != *negated))
        }
        BoundExpr::Binary(Op::And, a, b) => {
            Ok(and_truth(truth_bound(a, scope, params)?, truth_bound(b, scope, params)?))
        }
        BoundExpr::Binary(Op::Or, a, b) => {
            Ok(or_truth(truth_bound(a, scope, params)?, truth_bound(b, scope, params)?))
        }
        BoundExpr::Binary(op, a, b) if is_comparison(*op) => {
            let a = eval_bound(a, scope, params)?;
            let b = eval_bound(b, scope, params)?;
            compare(*op, &a, &b)
        }
        _ => eval_bound(expr, scope, params)?.truth(),
    }
}

/// The truth of an unbound expression, by the same rules as truth_bound.
fn truth(expr: &Expr, table: &Table, scope: Scope, params: &[Value]) -> Result<Option<bool>, String> {
    match expr {
        Expr::Not(inner) => Ok(truth(inner, table, scope, params)?.map(|b| !b)),
        Expr::IsNull(inner, negated) => {
            Ok(Some((eval(inner, table, scope, params)? == Value::Null) != *negated))
        }
        Expr::Binary(op, a, b) if is_comparison(*op) => {
            let a = eval(a, table, scope, params)?;
            let b = eval(b, table, scope, params)?;
            compare(*op, &a, &b)
        }
        _ => eval(expr, table, scope, params)?.truth(),
    }
}

fn keeps_bound(filter: Option<&BoundExpr>, scope: Scope, params: &[Value]) -> Result<bool, String> {
    match filter {
        None => Ok(true),
        Some(expr) => Ok(truth_bound(expr, scope, params)? == Some(true)),
    }
}

fn binary(op: Op, a: Value, b: Value) -> Result<Value, String> {
    if a == Value::Null || b == Value::Null {
        return Ok(Value::Null);
    }
    let overflow = || "an integer overflowed".to_string();
    Ok(match (op, &a, &b) {
        (Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge, Value::Int(_), Value::Int(_))
        | (Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge, Value::Text(_), Value::Text(_)) => {
            let order = a.sort_cmp(&b);
            Value::of_truth(Some(match op {
                Op::Eq => order.is_eq(),
                Op::Ne => order.is_ne(),
                Op::Lt => order.is_lt(),
                Op::Le => order.is_le(),
                Op::Gt => order.is_gt(),
                _ => order.is_ge(),
            }))
        }
        (Op::Add, Value::Int(x), Value::Int(y)) => Value::Int(x.checked_add(*y).ok_or_else(overflow)?),
        (Op::Sub, Value::Int(x), Value::Int(y)) => Value::Int(x.checked_sub(*y).ok_or_else(overflow)?),
        (Op::Mul, Value::Int(x), Value::Int(y)) => Value::Int(x.checked_mul(*y).ok_or_else(overflow)?),
        (Op::Div, Value::Int(_), Value::Int(0)) => return Err("division by zero".into()),
        (Op::Div, Value::Int(x), Value::Int(y)) => Value::Int(x.checked_div(*y).ok_or_else(overflow)?),
        (Op::Concat, Value::Text(x), Value::Text(y)) => Value::Text(format!("{x}{y}")),
        _ => return Err(format!("{op:?} can't take {} and {}", shown(&a), shown(&b))),
    })
}

fn keeps(filter: &Option<Expr>, table: &Table, scope: Scope, params: &[Value]) -> Result<bool, String> {
    match filter {
        None => Ok(true),
        Some(expr) => Ok(truth(expr, table, scope, params)? == Some(true)),
    }
}

/// If the filter is exactly `primary_key = constant`, the index gives the
/// only row it can keep. `None` means the filter is not that shape and the
/// caller must scan. The inner `None` means the key is NULL, so no row can
/// match. A mismatched constant type is left to the normal evaluator, which
/// reports the same type error it always did.
fn primary_key_lookup(table: &Table, filter: &Option<Expr>, params: &[Value]) -> Option<Option<usize>> {
    let Expr::Binary(Op::Eq, a, b) = filter.as_ref()? else { return None };
    let pk = table.primary_key_column()?;
    let (column, constant) = match (&**a, &**b) {
        (Expr::Column(name), other) => (name, other),
        (other, Expr::Column(name)) => (name, other),
        _ => return None,
    };
    if table.column(column).ok()? != pk {
        return None;
    }
    let value = match constant {
        Expr::Value(value) => value.clone(),
        Expr::Param(at) => params.get(*at)?.clone(),
        _ => return None,
    };
    if value == Value::Null {
        return Some(None);
    }
    if !value.fits(table.columns[pk].ty) {
        return None;
    }
    Some(table.key_index.get(&value).copied())
}

/// Whether `expr` is true on `row` of `table`: the `ON` of a join.
pub(crate) fn holds(expr: &Expr, table: &Table, row: &[Value], params: &[Value]) -> Result<bool, String> {
    Ok(truth(expr, table, Scope::Row(row), params)? == Some(true))
}

fn count(expr: &Option<Expr>, table: &Table, params: &[Value], what: &str) -> Result<Option<usize>, String> {
    let Some(expr) = expr else { return Ok(None) };
    match eval(expr, table, Scope::None, params)? {
        Value::Int(n) if n >= 0 => Ok(Some(usize::try_from(n).unwrap_or(usize::MAX))),
        other => Err(format!("{what} must be a whole number from 0, not {}", shown(&other))),
    }
}

/// Compares two ORDER BY keys, each ascending or descending.
fn compare_order(a: &[Value], b: &[Value], order: &[(Expr, bool)]) -> std::cmp::Ordering {
    for ((x, y), (_, descending)) in a.iter().zip(b).zip(order) {
        let o = x.sort_cmp(y);
        if o.is_ne() {
            return if *descending { o.reverse() } else { o };
        }
    }
    std::cmp::Ordering::Equal
}

/// Sorts `keyed` by the ORDER BY expressions, each ascending or descending.
fn sort_by_order<T>(keyed: &mut [(Vec<Value>, T)], order: &[(Expr, bool)]) {
    keyed.sort_by(|(a, _), (b, _)| compare_order(a, b, order));
}

/// The OFFSET and LIMIT as row counts: how many to skip, how many to take.
fn window(offset: &Option<Expr>, limit: &Option<Expr>, table: &Table, params: &[Value]) -> Result<(usize, usize), String> {
    let skip = count(offset, table, params, "OFFSET")?.unwrap_or(0);
    let take = count(limit, table, params, "LIMIT")?.unwrap_or(usize::MAX);
    Ok((skip, take))
}

/// The column names a SELECT returns, in pick order.
fn column_names(table: &Table, picks: &[Pick]) -> Vec<String> {
    let mut columns = Vec::new();
    for pick in picks {
        match pick {
            // A joined column is `q.col` inside; its name outside is `col`.
            Pick::All => columns.extend(table.columns.iter().map(|c| c.name.rsplit('.').next().unwrap_or(&c.name).to_string())),
            Pick::Expr(_, label) => columns.push(label.clone()),
        }
    }
    columns
}

/// Runs one statement that is not BEGIN, COMMIT or ROLLBACK (those belong
/// to the caller, who owns the copies).
pub fn run(tables: &mut Tables, statement: &Statement, params: &[Value]) -> Result<Output, String> {
    match statement {
        Statement::CreateTable { name, columns, if_not_exists } => {
            if tables.contains_key(name) {
                return if *if_not_exists { Ok(Output::default()) } else { Err(format!("table {name} is there already")) };
            }
            let mut seen = BTreeSet::new();
            for column in columns {
                if !seen.insert(&column.name) {
                    return Err(format!("column {} is named twice", column.name));
                }
            }
            if columns.iter().filter(|c| c.primary_key).count() > 1 {
                return Err("a table has one primary key column at most".into());
            }
            tables.insert(name.clone(), Table::empty(columns.clone()));
            Ok(Output::default())
        }
        Statement::DropTable { name, if_exists } => {
            if tables.remove(name).is_none() && !if_exists {
                return Err(format!("no table {name}"));
            }
            Ok(Output::default())
        }
        Statement::Insert { table: name, columns, rows } => {
            let table = tables.get(name).ok_or_else(|| format!("no table {name}"))?;
            let targets: Vec<usize> = match columns {
                Some(names) => names.iter().map(|n| table.column(n)).collect::<Result<_, _>>()?,
                None => (0..table.columns.len()).collect(),
            };
            if targets.iter().collect::<BTreeSet<_>>().len() != targets.len() {
                return Err("a column is named twice".into());
            }
            if table.rows.len() + rows.len() > MAX_ROWS {
                return Err(format!("a table holds {MAX_ROWS} rows at most"));
            }
            let empty = vec![Value::Null; table.columns.len()];
            let mut added = Vec::with_capacity(rows.len());
            for exprs in rows {
                if exprs.len() != targets.len() {
                    return Err(format!("{} values for {} columns", exprs.len(), targets.len()));
                }
                let mut row = empty.clone();
                for (expr, &target) in exprs.iter().zip(&targets) {
                    row[target] = eval(expr, table, Scope::None, params)?;
                }
                added.push(row);
            }
            table.check_added(&added)?;
            let table = tables.get_mut(name).expect("the table was found above");
            table.append(added);
            Ok(Output { changed: rows.len(), ..Output::default() })
        }
        Statement::Update { table: name, set, filter } => {
            let table = tables.get(name).ok_or_else(|| format!("no table {name}"))?;
            let targets: Vec<(usize, &Expr)> = set.iter().map(|(n, e)| Ok((table.column(n)?, e))).collect::<Result<_, String>>()?;
            let mut updates: Vec<(usize, Vec<Value>)> = Vec::new();
            let candidate = primary_key_lookup(table, filter, params);
            if let Some(at) = candidate {
                if let Some(i) = at {
                    let old = &table.rows[i];
                    if keeps(filter, table, Scope::Row(&old[..]), params)? {
                        let mut new = old.clone();
                        for (target, expr) in &targets {
                            new[*target] = eval(expr, table, Scope::Row(&old[..]), params)?;
                        }
                        updates.push((i, new));
                    }
                }
            } else {
                for (i, old) in table.rows.iter().enumerate() {
                    if keeps(filter, table, Scope::Row(&old[..]), params)? {
                        let mut new = old.clone();
                        for (target, expr) in &targets {
                            new[*target] = eval(expr, table, Scope::Row(&old[..]), params)?;
                        }
                        updates.push((i, new));
                    }
                }
            }
            let table = tables.get_mut(name).expect("the table was found above");
            let changed = table.apply_updates(updates)?;
            Ok(Output { changed, ..Output::default() })
        }
        Statement::Delete { table: name, filter } => {
            let table = tables.get(name).ok_or_else(|| format!("no table {name}"))?;
            let keep = match primary_key_lookup(table, filter, params) {
                Some(None) => return Ok(Output::default()),
                Some(Some(i)) => {
                    let mut keep = vec![true; table.rows.len()];
                    keep[i] = !keeps(filter, table, Scope::Row(&table.rows[i][..]), params)?;
                    keep
                }
                None => {
                    let mut keep = Vec::with_capacity(table.rows.len());
                    for row in &table.rows {
                        keep.push(!keeps(filter, table, Scope::Row(&row[..]), params)?);
                    }
                    keep
                }
            };
            let table = tables.get_mut(name).expect("the table was found above");
            let changed = table.retain_rows(&keep);
            Ok(Output { changed, ..Output::default() })
        }
        Statement::Select { .. } => select(tables, statement, params),
        Statement::Begin | Statement::Commit | Statement::Rollback => Err("BEGIN, COMMIT and ROLLBACK are run by the database".into()),
    }
}

/// Runs a SELECT on `tables`. A SELECT never changes them, so the store calls
/// this directly instead of moving or cloning the database for the call.
pub fn select(tables: &Tables, statement: &Statement, params: &[Value]) -> Result<Output, String> {
    match statement {
        Statement::Select { table: name, alias, joins, picks, filter, group, having, order, limit, offset } => {
            // The names are rewritten first, so what follows sees one table
            // and plain names whether or not the query joins or qualifies.
            let mut exprs = Exprs { picks: picks.clone(), filter: filter.clone(), group: group.clone(), having: having.clone(), order: order.clone() };
            let joined;
            let table = if joins.is_empty() {
                let table = tables.get(name).ok_or_else(|| format!("no table {name}"))?;
                join::plain(name, alias.as_deref(), table, &mut exprs)?;
                table
            } else {
                joined = join::joined(tables, name, alias.as_deref(), joins, &mut exprs, params)?;
                &joined
            };
            let Exprs { picks, filter, group, having, order } = &exprs;
            let grouped = !group.is_empty()
                || picks.iter().any(|p| matches!(p, Pick::Expr(e, _) if aggregate::has_agg(e)))
                || having.as_ref().map_or(false, aggregate::has_agg)
                || order.iter().any(|(e, _)| aggregate::has_agg(e));
            let bound_filter = if grouped { filter.as_ref().map(|expr| bind_expr(expr, table)).transpose()? } else { None };
            let bound = if grouped { Some(BoundExprs::bind(&exprs, table)?) } else { None };
            let pk_hit = if joins.is_empty() { primary_key_lookup(table, filter, params) } else { None };
            let mut rows: Vec<&[Value]> = Vec::new();
            match pk_hit {
                Some(Some(at)) => {
                    let row: &[Value] = &table.rows[at];
                    let keep = if grouped {
                        keeps_bound(bound_filter.as_ref(), Scope::Row(row), params)?
                    } else {
                        keeps(filter, table, Scope::Row(row), params)?
                    };
                    if keep {
                        rows.push(row);
                    }
                }
                Some(None) => {}
                None => {
                    for row in &table.rows {
                        let row: &[Value] = row;
                        let keep = if grouped {
                            keeps_bound(bound_filter.as_ref(), Scope::Row(row), params)?
                        } else {
                            keeps(filter, table, Scope::Row(row), params)?
                        };
                        if keep {
                            rows.push(row);
                        }
                    }
                }
            }
            if having.is_some() && !grouped {
                return Err("HAVING needs GROUP BY or an aggregate".into());
            }
            if !grouped {
                // A plain SELECT names its columns whatever rows the table
                // holds, as in SQL: on an empty table no row is ever read,
                // so the names are checked before any row.
                for pick in picks {
                    if let Pick::Expr(e, _) = pick {
                        aggregate::check_columns(e, &table.columns)?;
                    }
                }
                if let Some(f) = filter {
                    aggregate::check_columns(f, &table.columns)?;
                }
                for (e, _) in order {
                    aggregate::check_columns(e, &table.columns)?;
                }
                // One output row per table row.
                let (skip, take) = window(offset, limit, table, params)?;
                if !order.is_empty() {
                    let mut keyed = Vec::with_capacity(rows.len());
                    for (at, row) in rows.into_iter().enumerate() {
                        let key: Vec<Value> = order.iter().map(|(e, _)| eval(e, table, Scope::Row(row), params)).collect::<Result<_, _>>()?;
                        keyed.push((key, row, at));
                    }
                    // A finite LIMIT only needs the best skip + take rows.
                    let keep = skip.saturating_add(take).min(keyed.len());
                    if keep < keyed.len() {
                        keyed.select_nth_unstable_by(keep, |a, b| {
                            compare_order(&a.0, &b.0, order).then_with(|| a.2.cmp(&b.2))
                        });
                        keyed.truncate(keep);
                    }
                    keyed.sort_by(|a, b| compare_order(&a.0, &b.0, order).then_with(|| a.2.cmp(&b.2)));
                    rows = keyed.into_iter().map(|(_, row, _)| row).collect();
                }
                let columns = column_names(table, picks);
                let mut out = Vec::new();
                for row in rows.into_iter().skip(skip).take(take) {
                    let mut values = Vec::with_capacity(columns.len());
                    for pick in picks {
                        match pick {
                            Pick::All => values.extend(row.iter().cloned()),
                            Pick::Expr(expr, _) => values.push(eval(expr, table, Scope::Row(row), params)?),
                        }
                    }
                    out.push(values);
                }
                return Ok(Output { columns, rows: out, changed: 0 });
            }
            // GROUP BY or an aggregate: one output row per group.
            let bound = bound.as_ref().expect("a grouped SELECT bound its expressions");
            let BoundExprs { picks: bpicks, group: bgroup, having: bhaving, order: border } = bound;
            if picks.iter().any(|p| *p == Pick::All) {
                return Err("SELECT * can't be used with GROUP BY or an aggregate".into());
            }
            for pick in picks {
                if let Pick::Expr(e, _) = pick {
                    aggregate::check_grouped(e, group)?;
                    aggregate::check_nested(e)?;
                    aggregate::check_types(e, &table.columns)?;
                    aggregate::check_columns(e, &table.columns)?;
                }
            }
            if let Some(f) = filter {
                // WHERE is read per row before the groups form: the columns it
                // names must exist whatever rows the table holds, but need not
                // be grouping columns.
                aggregate::check_columns(f, &table.columns)?;
            }
            if let Some(h) = having {
                aggregate::check_grouped(h, group)?;
                aggregate::check_nested(h)?;
                aggregate::check_types(h, &table.columns)?;
                aggregate::check_columns(h, &table.columns)?;
            }
            for (e, _) in order {
                aggregate::check_grouped(e, group)?;
                aggregate::check_nested(e)?;
                aggregate::check_types(e, &table.columns)?;
                aggregate::check_columns(e, &table.columns)?;
            }
            for e in group {
                aggregate::check_columns(e, &table.columns)?;
            }
            let mut groups: Vec<Vec<&[Value]>> = Vec::new();
            if group.is_empty() {
                groups.push(rows);
            } else if bgroup.len() == 1 {
                // One grouping expression: its Value is the whole key. This
                // keeps the same order as a one-element Vec but allocates no
                // Vec for each row.
                let mut by_key: BTreeMap<Value, Vec<&[Value]>> = BTreeMap::new();
                for row in rows {
                    let key = eval_bound(&bgroup[0], Scope::Row(row), params)?;
                    by_key.entry(key).or_default().push(row);
                }
                groups = by_key.into_values().collect();
            } else {
                let mut by_key: BTreeMap<Vec<Value>, Vec<&[Value]>> = BTreeMap::new();
                for row in rows {
                    let key: Vec<Value> = bgroup.iter().map(|e| eval_bound(e, Scope::Row(row), params)).collect::<Result<_, _>>()?;
                    by_key.entry(key).or_default().push(row);
                }
                groups = by_key.into_values().collect();
            }
            let mut keyed: Vec<(Vec<Value>, Vec<Value>)> = Vec::new();
            for g in groups {
                if let Some(h) = bhaving {
                    if eval_bound(h, Scope::Group(&g[..]), params)?.truth()? != Some(true) {
                        continue;
                    }
                }
                let mut values = Vec::with_capacity(picks.len());
                for pick in bpicks {
                    match pick {
                        BoundPick::All => return Err("SELECT * can't be used with GROUP BY or an aggregate".into()),
                        BoundPick::Expr(e) => values.push(eval_bound(e, Scope::Group(&g[..]), params)?),
                    }
                }
                let keys: Vec<Value> = border.iter().map(|(e, _)| eval_bound(e, Scope::Group(&g[..]), params)).collect::<Result<_, _>>()?;
                keyed.push((keys, values));
            }
            if !order.is_empty() {
                sort_by_order(&mut keyed, order);
            }
            let (skip, take) = window(offset, limit, table, params)?;
            let columns = column_names(table, picks);
            let out: Vec<Vec<Value>> = keyed.into_iter().skip(skip).take(take).map(|(_, row)| row).collect();
            Ok(Output { columns, rows: out, changed: 0 })
        }
        _ => Err("select needs a SELECT statement".into()),
    }
}

/// Whether a statement can change the tables.
pub fn writes(statement: &Statement) -> bool {
    !matches!(statement, Statement::Select { .. } | Statement::Begin | Statement::Commit | Statement::Rollback)
}
