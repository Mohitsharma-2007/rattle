// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0
//! The files of the folder: their names, checked before any is sent, and their bytes.

use crate::Error;
use object_store::MAX_BODY;
use std::fs;
use std::path::Path;

/// The files below `folder`, as paths joined by `/` of at most `longest` bytes, and the names left out because they
/// start with a dot.
pub fn names(folder: &Path, longest: usize) -> Result<(Vec<String>, Vec<String>), Error> {
    let (mut found, mut left_out) = (Vec::new(), Vec::new());
    // Folders still to read, each as the start of the names in it: `""`, then `css/`.
    let mut waiting = vec![String::new()];
    while let Some(start) = waiting.pop() {
        let here = folder.join(&start);
        let failed = |error| Error::Read { path: here.clone(), error };
        for entry in fs::read_dir(&here).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let path = entry.path();
            let name = entry.file_name().into_string().map_err(|_| Error::BadName(path.clone()))?;
            let whole = format!("{start}{name}");
            // `.git` and `.env` are never meant to be public; `.well-known` is (RFC 8615).
            if files::path::hidden(&name, start.is_empty()) {
                left_out.push(whole);
                continue;
            }
            if whole.len() > longest || whole.chars().any(char::is_control) {
                return Err(Error::BadName(path));
            }
            // This does not follow a link, which could lead out of the folder or in a circle.
            let data = entry.metadata().map_err(|error| Error::Read { path: path.clone(), error })?;
            if data.is_dir() {
                waiting.push(format!("{whole}/"));
            } else if !data.is_file() {
                return Err(Error::NotAFile(path));
            } else if data.len() > MAX_BODY as u64 {
                return Err(Error::TooLarge(path));
            } else {
                found.push(whole);
            }
        }
    }
    left_out.sort();
    Ok((found, left_out))
}

pub fn read(path: &Path) -> Result<Vec<u8>, Error> {
    fs::read(path).map_err(|error| Error::Read { path: path.to_path_buf(), error })
}
