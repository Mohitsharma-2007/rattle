// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The aggregate functions and the grouping rule. Pure.
//!
//! `sum`, `avg`, `min` and `max` fold the values of one group's rows into a
//! single value, and `count(*)` counts the rows of the group while
//! `count(expr)` counts the rows where `expr` is not NULL. NULLs are
//! skipped, as in SQL, and an empty group, or one holding only NULLs, gives
//! NULL. `sum` and `avg` need numbers and report an overflow as an error;
//! they add up in `i128` so the same rows give the same answer in any
//! order, and only the final result is checked against `i64`. `avg`
//! divides the sum by the count with the same truncating division as `/`.
//! `min` and `max` take numbers and text, in the order ORDER BY uses.
//!
//! In a grouped query a column may be named outside an aggregate only when
//! it is a grouping column, or when the whole expression is one of the
//! GROUP BY expressions: then every row of a group agrees on it. An
//! aggregate cannot sit inside the argument of another, and `sum` and `avg`
//! refuse an argument that is known not to be a number — a TEXT column, a
//! text literal, a `||` concatenation, a negation of one, or an arithmetic
//! operation with a known text operand, none of which yields a number —
//! before any row of the group is read, so for those the error does not
//! depend on the rows a group holds. Every column a grouped query names,
//! inside an aggregate argument too, must exist in the table, so an unknown
//! column is an error whatever rows it holds. Any other argument is checked
//! as its values are folded.

use crate::parse::{Agg, ColumnDef, Expr, Op};
use crate::value::{Type, Value};

/// The name of an aggregate, for error messages.
fn word(agg: Agg) -> &'static str {
    match agg {
        Agg::Sum => "sum",
        Agg::Avg => "avg",
        Agg::Min => "min",
        Agg::Max => "max",
    }
}

/// Fold the values of one group's rows into a single value, reading them one
/// at a time. NULLs are skipped; with no value at all the result is NULL, as
/// in SQL. `sum` and `avg` add up in `i128` and check the result against
/// `i64` only at the end, so the answer does not depend on the row order.
pub fn fold(agg: Agg, values: impl Iterator<Item = Result<Value, String>>) -> Result<Value, String> {
    match agg {
        Agg::Min | Agg::Max => {
            let mut best: Option<Value> = None;
            for value in values {
                let value = value?;
                if value == Value::Null {
                    continue;
                }
                best = Some(match best {
                    None => value,
                    Some(current) => {
                        let order = value.sort_cmp(&current);
                        if (agg == Agg::Min && order.is_lt()) || (agg == Agg::Max && order.is_gt()) {
                            value
                        } else {
                            current
                        }
                    }
                });
            }
            Ok(best.unwrap_or(Value::Null))
        }
        Agg::Sum | Agg::Avg => {
            let mut total: i128 = 0;
            let mut n: i64 = 0;
            for value in values {
                match value? {
                    Value::Null => continue,
                    Value::Int(x) => {
                        total += x as i128;
                        n += 1;
                    }
                    Value::Text(_) => return Err(format!("{} can't take text", word(agg))),
                }
            }
            if n == 0 {
                return Ok(Value::Null);
            }
            let overflow = || "an integer overflowed".to_string();
            if agg == Agg::Sum {
                return Ok(Value::Int(i64::try_from(total).map_err(|_| overflow())?));
            }
            // AVG: the sum divided by the count, truncating like `/`.
            Ok(Value::Int(i64::try_from(total / n as i128).map_err(|_| overflow())?))
        }
    }
}

/// Fold one column of one group's rows. This is fold for the common case
/// where the argument is a column: it reads the value at `at` from each row
/// without evaluating an expression for it. The rows and result follow fold's
/// rules exactly.
pub fn fold_column(agg: Agg, rows: &[&[Value]], at: usize) -> Result<Value, String> {
    match agg {
        Agg::Min | Agg::Max => {
            let mut best: Option<&Value> = None;
            for row in rows {
                let value = &row[at];
                if value == &Value::Null {
                    continue;
                }
                best = Some(match best {
                    None => value,
                    Some(current) => {
                        let order = value.sort_cmp(current);
                        if (agg == Agg::Min && order.is_lt()) || (agg == Agg::Max && order.is_gt()) {
                            value
                        } else {
                            current
                        }
                    }
                });
            }
            Ok(best.cloned().unwrap_or(Value::Null))
        }
        Agg::Sum | Agg::Avg => {
            let mut total: i128 = 0;
            let mut n: i64 = 0;
            for row in rows {
                match &row[at] {
                    Value::Null => continue,
                    Value::Int(x) => {
                        total += *x as i128;
                        n += 1;
                    }
                    Value::Text(_) => return Err(format!("{} can't take text", word(agg))),
                }
            }
            if n == 0 {
                return Ok(Value::Null);
            }
            let overflow = || "an integer overflowed".to_string();
            if agg == Agg::Sum {
                return Ok(Value::Int(i64::try_from(total).map_err(|_| overflow())?));
            }
            Ok(Value::Int(i64::try_from(total / n as i128).map_err(|_| overflow())?))
        }
    }
}

/// Whether `expr` calls an aggregate anywhere in it.
pub fn has_agg(expr: &Expr) -> bool {
    match expr {
        Expr::Agg(_, _) | Expr::Count(_) => true,
        Expr::Not(inner) | Expr::Neg(inner) | Expr::IsNull(inner, _) => has_agg(inner),
        Expr::Binary(_, a, b) => has_agg(a) || has_agg(b),
        _ => false,
    }
}

/// In a grouped query, whether `expr` may be evaluated over a group: every
/// column it names outside an aggregate must be a grouping column, or the
/// whole expression must be one of the GROUP BY expressions, so that all
/// rows of a group agree on it.
pub fn check_grouped(expr: &Expr, group: &[Expr]) -> Result<(), String> {
    fn outside<'a>(expr: &'a Expr, in_agg: bool, named: &mut Vec<&'a str>) {
        match expr {
            Expr::Agg(_, inner) => outside(inner, true, named),
            Expr::Count(Some(inner)) => outside(inner, true, named),
            Expr::Column(name) => {
                if !in_agg {
                    named.push(name.as_str());
                }
            }
            Expr::Not(inner) | Expr::Neg(inner) | Expr::IsNull(inner, _) => outside(inner, in_agg, named),
            Expr::Binary(_, a, b) => {
                outside(a, in_agg, named);
                outside(b, in_agg, named);
            }
            _ => {}
        }
    }
    if !has_agg(expr) && group.contains(expr) {
        return Ok(());
    }
    let mut named = Vec::new();
    outside(expr, false, &mut named);
    for name in named {
        if !group.contains(&Expr::Column(name.to_string())) {
            return Err(format!("column {name} must be in GROUP BY or inside an aggregate"));
        }
    }
    Ok(())
}

/// In a grouped query, whether an aggregate call sits inside the argument
/// of another one: SQL refuses that, and the error has to come before any
/// row of the group is read, not in the middle of evaluating it.
pub fn check_nested(expr: &Expr) -> Result<(), String> {
    match expr {
        Expr::Agg(_, inner) => {
            if has_agg(inner) {
                return Err("an aggregate cannot be nested".into());
            }
            Ok(())
        }
        Expr::Count(Some(inner)) => {
            if has_agg(inner) {
                return Err("an aggregate cannot be nested".into());
            }
            Ok(())
        }
        Expr::Not(inner) | Expr::Neg(inner) | Expr::IsNull(inner, _) => check_nested(inner),
        Expr::Binary(_, a, b) => {
            check_nested(a)?;
            check_nested(b)
        }
        _ => Ok(()),
    }
}

/// The type an expression is known to have from the schema alone: a column
/// of a known type, a literal, a negation of one, which keeps its type, an
/// arithmetic operation over two known integers, or a `||` concatenation,
/// which yields text or NULL and never a number. An arithmetic operation
/// with a known text operand can never yield a number either, so it reads
/// as text here. Anything else stays unknown until run time.
fn known_type(expr: &Expr, columns: &[ColumnDef]) -> Option<Type> {
    match expr {
        Expr::Column(name) => columns.iter().find(|c| &c.name == name).map(|c| c.ty),
        Expr::Value(Value::Int(_)) => Some(Type::Integer),
        Expr::Value(Value::Text(_)) => Some(Type::Text),
        Expr::Neg(inner) => known_type(inner, columns),
        Expr::Binary(Op::Concat, _, _) => Some(Type::Text),
        Expr::Binary(op, a, b) => match (*op, known_type(a, columns), known_type(b, columns)) {
            (Op::Add | Op::Sub | Op::Mul | Op::Div, Some(Type::Integer), Some(Type::Integer)) => Some(Type::Integer),
            (Op::Add | Op::Sub | Op::Mul | Op::Div, Some(Type::Text), _) | (Op::Add | Op::Sub | Op::Mul | Op::Div, _, Some(Type::Text)) => Some(Type::Text),
            _ => None,
        },
        _ => None,
    }
}

/// In a grouped query, `sum` and `avg` need INTEGER: an argument known not
/// to be a number — a TEXT column, a text literal, a `||` concatenation, a
/// negation of one or an arithmetic operation with a known text operand —
/// is refused here, before any row is read, so the error does not depend on
/// what the group holds.
pub fn check_types(expr: &Expr, columns: &[ColumnDef]) -> Result<(), String> {
    match expr {
        Expr::Agg(agg, inner) => {
            if matches!(*agg, Agg::Sum | Agg::Avg) && known_type(inner, columns) == Some(Type::Text) {
                return Err(format!("{} can't take text", word(*agg)));
            }
            check_types(inner, columns)
        }
        Expr::Count(Some(inner)) => check_types(inner, columns),
        Expr::Not(inner) | Expr::Neg(inner) | Expr::IsNull(inner, _) => check_types(inner, columns),
        Expr::Binary(_, a, b) => {
            check_types(a, columns)?;
            check_types(b, columns)
        }
        _ => Ok(()),
    }
}

/// In a grouped query, every column the expression names must exist in the
/// table, wherever it sits — inside an aggregate argument too — so an unknown
/// column is an error whatever rows the table holds, as in SQL.
pub fn check_columns(expr: &Expr, columns: &[ColumnDef]) -> Result<(), String> {
    match expr {
        Expr::Column(name) => {
            if columns.iter().any(|c| &c.name == name) {
                Ok(())
            } else {
                Err(format!("no column {name}"))
            }
        }
        Expr::Agg(_, inner) => check_columns(inner, columns),
        Expr::Count(Some(inner)) => check_columns(inner, columns),
        Expr::Not(inner) | Expr::Neg(inner) | Expr::IsNull(inner, _) => check_columns(inner, columns),
        Expr::Binary(_, a, b) => {
            check_columns(a, columns)?;
            check_columns(b, columns)
        }
        _ => Ok(()),
    }
}
