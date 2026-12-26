// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The bytes of a database file. Pure: tables to bytes and back.
//!
//! A file is `MAGIC`, the tables, and an FNV-1a 64 sum of everything before
//! it. Reading checks the sum first, then every length against what is
//! left before it allocates, every text as UTF-8, and every table against
//! its own columns (types, NOT NULL, keys), so a cut, flipped or crafted
//! file is refused whole and never half read. The sum finds damage, not
//! tampering: whoever can write the file can write a good sum.

use crate::engine::{Table, Tables};
use crate::parse::ColumnDef;
use crate::value::{Type, Value};

/// The first bytes of every database file, with the format's version.
pub const MAGIC: &[u8] = b"openrattle-db 1\n";

fn sum(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn put_len(out: &mut Vec<u8>, n: usize) {
    out.extend_from_slice(&(n as u64).to_le_bytes());
}

fn put_text(out: &mut Vec<u8>, text: &str) {
    put_len(out, text.len());
    out.extend_from_slice(text.as_bytes());
}

/// The bytes of `tables`.
pub fn encode(tables: &Tables) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    put_len(&mut out, tables.len());
    for (name, table) in tables {
        put_text(&mut out, name);
        put_len(&mut out, table.columns.len());
        for column in &table.columns {
            put_text(&mut out, &column.name);
            out.push(match column.ty {
                Type::Integer => 0,
                Type::Text => 1,
            });
            out.push(u8::from(column.primary_key) | u8::from(column.not_null) << 1);
        }
        put_len(&mut out, table.rows.len());
        for row in &table.rows {
            for value in row {
                match value {
                    Value::Null => out.push(0),
                    Value::Int(n) => {
                        out.push(1);
                        out.extend_from_slice(&n.to_le_bytes());
                    }
                    Value::Text(t) => {
                        out.push(2);
                        put_text(&mut out, t);
                    }
                }
            }
        }
    }
    let check = sum(&out);
    out.extend_from_slice(&check.to_le_bytes());
    out
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self.at.checked_add(n).filter(|&end| end <= self.bytes.len()).ok_or("the file ends too soon")?;
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn byte(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u64(&mut self) -> Result<u64, String> {
        let mut eight = [0u8; 8];
        eight.copy_from_slice(self.take(8)?);
        Ok(u64::from_le_bytes(eight))
    }

    /// A count of things each at least `each` bytes long: no larger than
    /// what is left could hold.
    fn len(&mut self, each: usize) -> Result<usize, String> {
        let n = self.u64()?;
        let left = (self.bytes.len() - self.at) as u64;
        if n > left / each.max(1) as u64 {
            return Err("a length is longer than the file".into());
        }
        Ok(n as usize)
    }

    fn text(&mut self) -> Result<String, String> {
        let n = self.len(1)?;
        String::from_utf8(self.take(n)?.to_vec()).map_err(|_| "a text is not UTF-8".to_string())
    }
}

/// The tables in `bytes`, or why they can't be read.
pub fn decode(bytes: &[u8]) -> Result<Tables, String> {
    if !bytes.starts_with(MAGIC) {
        return Err("not a database file".into());
    }
    if bytes.len() < MAGIC.len() + 8 {
        return Err("the file ends too soon".into());
    }
    let (body, tail) = bytes.split_at(bytes.len() - 8);
    let mut eight = [0u8; 8];
    eight.copy_from_slice(tail);
    if sum(body) != u64::from_le_bytes(eight) {
        return Err("the file is damaged: its sum does not match".into());
    }
    let mut reader = Reader { bytes: body, at: MAGIC.len() };
    let mut tables = Tables::new();
    for _ in 0..reader.len(16)? {
        let name = reader.text()?;
        let mut columns = Vec::new();
        for _ in 0..reader.len(10)? {
            let column = reader.text()?;
            let ty = match reader.byte()? {
                0 => Type::Integer,
                1 => Type::Text,
                _ => return Err(format!("column {column}: unknown type")),
            };
            let flags = reader.byte()?;
            if flags > 3 {
                return Err(format!("column {column}: unknown flags"));
            }
            columns.push(ColumnDef { name: column, ty, primary_key: flags & 1 != 0, not_null: flags & 2 != 0 });
        }
        let mut rows = Vec::new();
        let width = columns.len();
        for _ in 0..reader.len(width.max(1))? {
            let mut row = Vec::with_capacity(width);
            for _ in 0..width {
                row.push(match reader.byte()? {
                    0 => Value::Null,
                    1 => Value::Int(reader.u64()? as i64),
                    2 => Value::Text(reader.text()?),
                    _ => return Err(format!("table {name}: unknown value")),
                });
            }
            rows.push(row);
        }
        let mut table = Table::from_parts(columns, rows);
        table.check().map_err(|e| format!("table {name}: {e}"))?;
        table.reindex();
        if tables.insert(name.clone(), table).is_some() {
            return Err(format!("table {name} is there twice"));
        }
    }
    if reader.at != body.len() {
        return Err("bytes after the last table".into());
    }
    Ok(tables)
}
