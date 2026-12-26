// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! `Database`: one file on the disk, read whole when it opens and written
//! whole when a change commits. The only I/O of the crate.
//!
//! A commit writes the new file next to the old one, flushes it to the
//! disk, and renames it over the old one, so after a crash the file is the
//! old one or the new one, never a mix. Outside BEGIN each statement that
//! changes something commits on its own; inside, COMMIT writes them all
//! at once and ROLLBACK (or dropping the `Database`) forgets them.
//!
//! One process at a time: two that open the same file each keep their own
//! copy, and the last commit wins.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::engine::{self, Output, Tables};
use crate::file;
use crate::parse::{self, Statement};
use crate::value::Value;

/// A database file, open.
#[derive(Debug)]
pub struct Database {
    path: PathBuf,
    /// The tables as committed.
    tables: Tables,
    /// The tables of the open transaction, after BEGIN.
    working: Option<Tables>,
}

impl Database {
    /// Opens the file at `path`, or a new empty database when there is no
    /// file yet (nothing is written until the first commit). A file that
    /// can't be read whole is refused.
    pub fn open(path: &Path) -> Result<Database, String> {
        let tables = match fs::read(path) {
            Ok(bytes) => file::decode(&bytes).map_err(|e| format!("{}: {e}", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Tables::new(),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        Ok(Database { path: path.to_path_buf(), tables, working: None })
    }

    /// Whether a transaction is open.
    pub fn in_transaction(&self) -> bool {
        self.working.is_some()
    }

    /// Runs one statement with `params` for its `?`, in order; there must
    /// be exactly as many as it has.
    pub fn execute(&mut self, sql: &str, params: &[Value]) -> Result<Output, String> {
        let (statement, wanted) = parse::parse(sql)?;
        if params.len() != wanted {
            return Err(format!("the statement has {wanted} parameters, {} were given", params.len()));
        }
        match statement {
            Statement::Begin => {
                if self.working.is_some() {
                    return Err("a transaction is open already".into());
                }
                self.working = Some(self.tables.clone());
                Ok(Output::default())
            }
            Statement::Commit => {
                let working = self.working.take().ok_or("no transaction is open")?;
                if working != self.tables {
                    if let Err(e) = self.save(&working) {
                        self.working = Some(working);
                        return Err(e);
                    }
                    self.tables = working;
                }
                Ok(Output::default())
            }
            Statement::Rollback => {
                self.working.take().ok_or("no transaction is open")?;
                Ok(Output::default())
            }
            statement => {
                if let Some(working) = self.working.as_mut() {
                    return engine::run(working, &statement, params);
                }
                if !engine::writes(&statement) {
                    // A SELECT only borrows the tables, even if a panic were caught.
                    return engine::select(&self.tables, &statement, params);
                }
                let mut next = self.tables.clone();
                let output = engine::run(&mut next, &statement, params)?;
                if next != self.tables {
                    self.save(&next)?;
                    self.tables = next;
                }
                Ok(output)
            }
        }
    }

    fn save(&self, tables: &Tables) -> Result<(), String> {
        let shown = |e: std::io::Error| format!("{}: {e}", self.path.display());
        let mut partial = self.path.clone().into_os_string();
        partial.push(".partial");
        let partial = PathBuf::from(partial);
        let mut out = fs::File::create(&partial).map_err(shown)?;
        out.write_all(&file::encode(tables)).map_err(shown)?;
        out.sync_all().map_err(shown)?;
        drop(out);
        fs::rename(&partial, &self.path).map_err(shown)?;
        // Make the rename itself last; a folder can't be opened to flush on
        // every system, and the data is already on the disk.
        if let Some(folder) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            if let Ok(dir) = fs::File::open(folder) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    }
}
