// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0
//! `publish_site`: sends a folder of static files to object storage behind a
//! CDN, and only the files that changed. See issue #1427.
//!
//! Owns: the walk over the folder (`folder`), what each file is stored with
//! (`Object`), the order of the uploads, and `publish`. Never absorbs:
//! building the site (`ui-server`, `assets`), the requests to the store
//! (`object-store`), the settings of the bucket or the CDN, or deleting: an
//! object whose file is gone stays where it is.
//!
//! The properties it keeps, tested in `tests.rs`: a file whose bytes, content
//! type and cache time are the stored ones is not sent again; a page is sent
//! after every file that is not a page, and the start page after the other
//! pages, so no page names a file that is not there yet; the first error stops
//! the run, so that order holds then too, and the next run sends the rest; only
//! a file whose name holds the hash of its own bytes is kept for a year by
//! browsers, every other one is asked for again each time; a link, a name that
//! is not a key and a file that is too large are refused before anything is
//! sent; a name that starts with a dot is left out and reported.

use object_store::{Date, Error as StoreError, Header, Store, MAX_BODY, MAX_KEY};
use std::fmt;
use std::path::{Path, PathBuf};

mod folder;
#[cfg(test)]
mod tests;

/// The field of an object that holds its mark (`Object::mark`).
pub const MARK: &str = "x-amz-meta-mark";

/// For a file whose name changes when its bytes do: keep it for a year and never ask again.
pub const KEEP: &str = "public, max-age=31536000, immutable";

/// For every other file: ask each time whether it changed (RFC 9111 section 5.2.2.4).
pub const ASK: &str = "no-cache";

/// A file as it is stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
    pub cache_control: &'static str,
}

impl Object {
    /// What the file called `name`, with these bytes, is stored as.
    pub fn new(name: &str, bytes: Vec<u8>) -> Object {
        // `assets` writes the hash before the extension, or at the end of a name with none. The hash is checked, not
        // its look: a file with any other sixteen digits in its name can change under that name.
        let hash = assets::digest(&bytes);
        let named_by_hash = name.rsplit('.').take(2).any(|part| part == hash);
        Object { content_type: files::mime::content_type(name), cache_control: if named_by_hash { KEEP } else { ASK }, bytes }
    }

    /// The SHA-256 of everything that is stored, in hex: two objects with the same mark are the same.
    pub fn mark(&self) -> String {
        let mut all = format!("{}\n{}\n", self.content_type, self.cache_control).into_bytes();
        all.extend_from_slice(&self.bytes);
        crypto::sha256(&all).iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// Where a site is published.
pub trait Target {
    /// The mark that the object at `key` was stored with: `None` when there is no object or it has no mark.
    fn mark(&self, key: &str) -> Result<Option<String>, StoreError>;
    /// Stores the object with its content type, cache time and mark, in place of one that is there.
    fn put(&self, key: &str, object: &Object) -> Result<(), StoreError>;
}

/// A bucket of S3-compatible storage.
pub struct Bucket<C: Fn() -> Date> {
    pub store: Store,
    /// The date and time now, in UTC: each request is signed with its own.
    pub now: C,
}

impl<C: Fn() -> Date> Target for Bucket<C> {
    fn mark(&self, key: &str) -> Result<Option<String>, StoreError> {
        match self.store.head(key, &(self.now)()) {
            Ok(headers) => Ok(headers.into_iter().find(|(name, _)| name.eq_ignore_ascii_case(MARK)).map(|(_, mark)| mark)),
            Err(StoreError::Server(e)) if e.status == 404 => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn put(&self, key: &str, object: &Object) -> Result<(), StoreError> {
        let headers = [
            Header::new("Content-Type", object.content_type),
            Header::new("Cache-Control", object.cache_control),
            Header::new(MARK, &object.mark()),
        ];
        self.store.put_with(key, &object.bytes, &headers, &(self.now)())
    }
}

/// What a run did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The keys that were sent, in that order.
    pub sent: Vec<String>,
    /// How many files the store had already.
    pub unchanged: usize,
    /// The files and folders left out because their name starts with a dot.
    pub left_out: Vec<String>,
}

/// Why a site was not published, or not all of it.
#[derive(Debug)]
pub enum Error {
    /// The prefix is not names joined by `/`.
    BadPrefix(String),
    /// The folder has no file to publish.
    Empty,
    /// A file or folder could not be read.
    Read { path: PathBuf, error: std::io::Error },
    /// A link, or something else that is not a file or a folder.
    NotAFile(PathBuf),
    /// A name that is not UTF-8 or holds a control character, or a path that is too long for a key.
    BadName(PathBuf),
    /// A file over `object_store::MAX_BODY`.
    TooLarge(PathBuf),
    /// The store refused, or could not be reached. `report` is what was done before.
    Store { key: String, error: StoreError, report: Report },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadPrefix(prefix) => write!(f, "the prefix {prefix:?} is not names of letters, digits and -._~ joined by /"),
            Error::Empty => write!(f, "the folder has no file to publish"),
            Error::Read { path, error } => write!(f, "cannot read {path:?}: {error}"),
            Error::NotAFile(path) => write!(f, "{path:?} is a link or not a plain file"),
            Error::BadName(path) => write!(f, "the name of {path:?} cannot be a key: at most {MAX_KEY} bytes of UTF-8, no control character"),
            Error::TooLarge(path) => write!(f, "{path:?} is over {MAX_BODY} bytes"),
            Error::Store { key, error, report } => write!(f, "{key}: {error} ({} files were sent before)", report.sent.len()),
        }
    }
}

impl std::error::Error for Error {}

/// Sends every file of `folder` that `target` does not have as it is now, below `prefix` (`""` for the root of the
/// bucket).
pub fn publish(folder: &Path, prefix: &str, target: &impl Target) -> Result<Report, Error> {
    if !prefix.is_empty() && !assets::plain_path(prefix) {
        return Err(Error::BadPrefix(prefix.to_string()));
    }
    let start = if prefix.is_empty() { String::new() } else { format!("{prefix}/") };
    let (mut names, left_out) = folder::names(folder, MAX_KEY - start.len().min(MAX_KEY))?;
    if names.is_empty() {
        return Err(Error::Empty);
    }
    names.sort_by_cached_key(|name| (turn(name), name.clone()));
    let mut report = Report { left_out, ..Report::default() };
    for name in names {
        let object = Object::new(&name, folder::read(&folder.join(&name))?);
        let key = format!("{start}{name}");
        let stored = target.mark(&key).and_then(|mark| {
            let changed = mark.as_deref() != Some(object.mark().as_str());
            if changed { target.put(&key, &object).map(|()| true) } else { Ok(false) }
        });
        match stored {
            Ok(true) => report.sent.push(key),
            Ok(false) => report.unchanged += 1,
            Err(error) => return Err(Error::Store { key, error, report }),
        }
    }
    Ok(report)
}

/// When a file is sent: what others name goes first. Style sheets, scripts and lists name pictures and fonts; pages
/// name all of them; the start page is what a visitor opens first; a site map or a feed names pages.
fn turn(name: &str) -> u8 {
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension).to_ascii_lowercase();
    match extension.as_str() {
        "xml" => 4,
        "html" | "htm" if name == "index.html" => 3,
        "html" | "htm" => 2,
        "css" | "js" | "mjs" | "json" | "webmanifest" => 1,
        _ => 0,
    }
}
