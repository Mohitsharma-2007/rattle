// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Splits a migration's SQL into statements. Pure.
//!
//! Both databases run one statement at a time, and a migration is easier
//! to read as a file with several. A `;` ends a statement unless it sits in
//! `'...'` or `"..."` (a doubled quote stays inside) or in a comment.
//! Comments (`-- ...` to the line end, `/* ... */`, which nest as in
//! PostgreSQL) are replaced by a space, so they work on both databases; the
//! line end after a `--` comment stays.
//! Empty statements are dropped.
//!
//! What it refuses, because it cannot see the end of the statement there:
//! `$` (dollar quoting) outside a quote or comment, `E'...'` strings (they
//! escape with a backslash), and a quote or `/*` that never closes.

/// The statements of `sql`, trimmed, without their `;`.
pub fn statements(sql: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut chars = sql.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => {
                current.push(c);
                loop {
                    match chars.next() {
                        None => return Err(format!("a {c} is never closed")),
                        Some(q) if q == c => {
                            current.push(q);
                            if chars.peek() == Some(&c) {
                                current.push(c);
                                chars.next();
                            } else {
                                break;
                            }
                        }
                        Some(other) => current.push(other),
                    }
                }
            }
            '-' if chars.peek() == Some(&'-') => {
                // PostgreSQL ends the comment at either one, and joins `'a'` and `'b'` only
                // over a line end, so it stays.
                let end = chars.by_ref().find(|c| matches!(c, '\n' | '\r'));
                current.push(end.unwrap_or(' '));
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut depth = 1_u32;
                while depth > 0 {
                    match chars.next() {
                        None => return Err("a /* comment is never closed".into()),
                        Some('*') if chars.peek() == Some(&'/') => {
                            chars.next();
                            depth -= 1;
                        }
                        Some('/') if chars.peek() == Some(&'*') => {
                            chars.next();
                            depth = depth.saturating_add(1);
                        }
                        Some(_) => {}
                    }
                }
                current.push(' ');
            }
            ';' => finish(&mut current, &mut out),
            '$' => return Err("dollar quoting ($) is not supported".into()),
            'e' | 'E' if chars.peek() == Some(&'\'') && !current.chars().next_back().is_some_and(is_word) => {
                return Err("E'...' strings are not supported".into());
            }
            other => current.push(other),
        }
    }
    finish(&mut current, &mut out);
    Ok(out)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn finish(current: &mut String, out: &mut Vec<String>) {
    let statement = current.trim();
    if !statement.is_empty() {
        out.push(statement.to_string());
    }
    current.clear();
}
