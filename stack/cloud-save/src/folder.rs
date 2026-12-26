// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The saves of your own server, in files: one folder for each person and in it
//! one file for each slot, which holds every version of the slot.
//!
//! A change writes the whole file beside the old one, flushes it and renames it
//! over the old one, so after a crash the slot is as it was before the change
//! or after it. The folder's name is the SHA-256 of the person's id, so an id can
//! hold anything and never leads out of the folder.
//!
//! One process may use a folder at a time: the locks are in memory.

use crate::{check_slot, hex, id_of, wire, Error, Id, Info, Saved, Saves, Slot, Version, MAX_BYTES, MAX_VERSIONS};
use crypto::sha256;
use json::Value;
use std::fs;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// How many people can be served at once; two that share a lock wait for each other.
const LOCKS: usize = 64;
/// The longest first line of a slot's file, which describes its versions.
const MAX_HEAD: u64 = 64 * 1024;
const ENDING: &str = ".save";

/// What one person may keep. The most a person can take of the disk is
/// `bytes * slots * MAX_VERSIONS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The most bytes in one save, up to `MAX_BYTES`.
    pub bytes: usize,
    /// The most slots of one person.
    pub slots: usize,
}

impl Default for Limits {
    /// 256 KiB in a save, and 16 slots.
    fn default() -> Limits {
        Limits { bytes: 256 * 1024, slots: 16 }
    }
}

/// The saves of everyone.
pub struct Folder {
    root: PathBuf,
    limits: Limits,
    clock: fn() -> u64,
    locks: [Mutex<()>; LOCKS],
}

/// A version as its file holds it.
struct Kept {
    version: Version,
    /// The versions that it took the place of.
    replaced: Vec<Id>,
}

impl Kept {
    fn infos(kept: &[Kept]) -> Vec<Info> {
        kept.iter().map(|kept| kept.version.info.clone()).collect()
    }
}

/// What the first line of a slot's file says of a version.
struct Line {
    info: Info,
    sha256: String,
    replaced: Vec<Id>,
}

fn failed(path: &Path) -> impl Fn(io::Error) -> Error + '_ {
    move |error| Error::Unavailable(format!("{}: {error}", path.display()))
}

impl Folder {
    /// The saves in `root`, which is made if it isn't there. `clock` gives the
    /// seconds since 1970. More than `MAX_BYTES` in `limits` counts as `MAX_BYTES`.
    pub fn open(root: &Path, limits: Limits, clock: fn() -> u64) -> Result<Folder, Error> {
        fs::create_dir_all(root).map_err(failed(root))?;
        let limits = Limits { bytes: limits.bytes.min(MAX_BYTES), ..limits };
        Ok(Folder { root: root.to_path_buf(), limits, clock, locks: std::array::from_fn(|_| Mutex::new(())) })
    }

    /// The saves of `person`: the id of the account that is signed in, never
    /// something that a request says of itself. An empty id is nobody.
    pub fn of(&self, person: &str) -> Result<Own<'_>, Error> {
        if person.is_empty() {
            return Err(Error::NotSignedIn);
        }
        let name = sha256(person.as_bytes());
        let lock = self.locks.get(usize::from(name[0]) % LOCKS).ok_or(Error::NotSignedIn)?; // no-panic-ok: a digest has 32 bytes
        Ok(Own { all: self, folder: self.root.join(hex(&name)), lock })
    }

    /// Removes everything that `person` saved, for when an account is closed.
    pub fn forget(&self, person: &str) -> Result<(), Error> {
        let own = self.of(person)?;
        let _held = own.hold();
        match fs::remove_dir_all(&own.folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(failed(&own.folder)(error)),
            _ => settle(&self.root),
        }
    }
}

/// Makes what was renamed or removed in `folder` last. A folder can't be opened
/// to flush it on Windows; the file itself was flushed.
fn settle(folder: &Path) -> Result<(), Error> {
    if cfg!(windows) {
        return Ok(());
    }
    fs::File::open(folder).and_then(|folder| folder.sync_all()).map_err(failed(folder))
}

/// The saves of one person, on this server.
pub struct Own<'a> {
    all: &'a Folder,
    folder: PathBuf,
    lock: &'a Mutex<()>,
}

impl Own<'_> {
    /// Only one change of a person's saves at a time. What a panic left behind
    /// is a whole file or an unfinished `.partial`, so a poisoned lock is fine.
    fn hold(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn path(&self, slot: &str) -> PathBuf {
        self.folder.join(format!("{slot}{ENDING}"))
    }

    /// The names of the slots, sorted.
    fn names(&self) -> Result<Vec<String>, Error> {
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(failed(&self.folder)(error)),
        };
        let mut names = Vec::new();
        for entry in entries {
            let name = entry.map_err(failed(&self.folder))?.file_name();
            if let Some(slot) = name.to_str().and_then(|name| name.strip_suffix(ENDING)) {
                names.push(slot.to_string());
            }
        }
        names.sort_unstable();
        Ok(names)
    }

    fn open(&self, slot: &str) -> Result<Option<io::BufReader<fs::File>>, Error> {
        let path = self.path(slot);
        match fs::File::open(&path) {
            Ok(file) => Ok(Some(io::BufReader::new(file))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(failed(&path)(error)),
        }
    }

    /// Every version in the file of `slot`, checked against its digest.
    fn read(&self, slot: &str) -> Result<Vec<Kept>, Error> {
        let Some(mut file) = self.open(slot)? else { return Ok(Vec::new()) };
        let path = self.path(slot);
        let mut versions = Vec::new();
        for line in head(&mut file, &path, slot)? {
            let mut bytes = Vec::new();
            file.by_ref().take(line.info.size).read_to_end(&mut bytes).map_err(failed(&path))?;
            if hex(&sha256(&bytes)) != line.sha256 {
                return Err(Error::Damaged);
            }
            versions.push(Kept { version: Version { info: line.info, bytes }, replaced: line.replaced });
        }
        let more = file.read(&mut [0]).map_err(failed(&path))?;
        if more == 0 { Ok(versions) } else { Err(Error::Damaged) }
    }

    fn write(&self, slot: &str, versions: &[Kept]) -> Result<(), Error> {
        let path = self.path(slot);
        if versions.is_empty() {
            return match fs::remove_file(&path) {
                Ok(()) => settle(&self.folder),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(failed(&path)(error)),
            };
        }
        if !self.folder.is_dir() {
            fs::create_dir_all(&self.folder).map_err(failed(&self.folder))?;
            settle(&self.all.root)?;
        }
        let partial = self.folder.join(format!("{slot}.partial"));
        let written = fs::File::create(&partial).and_then(|mut file| {
            file.write_all(describe(slot, versions).as_bytes())?;
            for kept in versions {
                file.write_all(&kept.version.bytes)?;
            }
            file.sync_all()
        });
        if let Err(error) = written.and_then(|()| fs::rename(&partial, &path)) {
            let _ = fs::remove_file(&partial);
            return Err(failed(&path)(error));
        }
        settle(&self.folder)
    }
}

/// The first line of a slot's file.
fn describe(slot: &str, versions: &[Kept]) -> String {
    let versions = versions
        .iter()
        .map(|kept| {
            let mut entries = wire::info(&kept.version.info);
            entries.push(("sha256", Value::String(hex(&sha256(&kept.version.bytes)))));
            entries.push(("replaced", Value::Array(kept.replaced.iter().map(|id| Value::String(id.to_string())).collect())));
            Value::Object(entries.into_iter().map(|(key, value)| (key.to_string(), value)).collect())
        })
        .collect();
    let mut line = wire::body(vec![("format", Value::Number(1.0)), ("slot", Value::String(slot.to_string())), ("versions", Value::Array(versions))]);
    line.push('\n');
    line
}

/// Reads the first line and leaves `file` at the first byte of the first version.
fn head(file: &mut io::BufReader<fs::File>, path: &Path, slot: &str) -> Result<Vec<Line>, Error> {
    let mut line = Vec::new();
    file.by_ref().take(MAX_HEAD).read_until(b'\n', &mut line).map_err(failed(path))?;
    std::str::from_utf8(&line).ok().and_then(|line| read_head(line, slot)).ok_or(Error::Damaged)
}

fn read_head(line: &str, slot: &str) -> Option<Vec<Line>> {
    let head = json::decode(line.strip_suffix('\n')?).ok()?;
    if wire::whole(head.get("format")) != Some(1) || head.get("slot")?.as_str() != Some(slot) {
        return None;
    }
    let versions = wire::array(head.get("versions"))?;
    if versions.is_empty() {
        return None;
    }
    versions
        .iter()
        .map(|version| {
            let replaced = wire::array(version.get("replaced"))?.iter().map(|id| Id::parse(id.as_str()?)).collect::<Option<Vec<_>>>()?;
            Some(Line { info: wire::read_info(version)?, sha256: version.get("sha256")?.as_str()?.to_string(), replaced })
        })
        .collect()
}

impl Saves for Own<'_> {
    fn list(&self) -> Result<Vec<Slot>, Error> {
        let _held = self.hold();
        let mut slots = Vec::new();
        for name in self.names()? {
            let Some(mut file) = self.open(&name)? else { continue };
            let versions = match head(&mut file, &self.path(&name), &name) {
                Ok(lines) => lines.into_iter().map(|line| line.info).collect(),
                Err(Error::Damaged) => Vec::new(),
                Err(error) => return Err(error),
            };
            slots.push(Slot { name, versions });
        }
        Ok(slots)
    }

    fn load(&self, slot: &str) -> Result<Vec<Version>, Error> {
        check_slot(slot)?;
        let _held = self.hold();
        Ok(self.read(slot)?.into_iter().map(|kept| kept.version).collect())
    }

    fn save(&self, slot: &str, bytes: &[u8], seen: &[Id]) -> Result<Saved, Error> {
        check_slot(slot)?;
        let limits = self.all.limits;
        if bytes.len() > limits.bytes {
            return Err(Error::TooLarge { max: limits.bytes as u64 });
        }
        if seen.len() > MAX_VERSIONS {
            return Err(Error::TooManyVersions);
        }
        let id = id_of(bytes, seen);
        let _held = self.hold();
        let versions = self.read(slot)?;
        if versions.iter().any(|kept| kept.version.info.id == id || kept.replaced.contains(&id)) {
            // The same save again: the first answer was lost. It may have been lost before the flush below.
            settle(&self.folder)?;
            return Ok(Saved { id, versions: Kept::infos(&versions) });
        }
        if versions.is_empty() && self.names()?.len() >= limits.slots {
            return Err(Error::TooManySlots { max: limits.slots as u64 });
        }
        let (old, mut versions): (Vec<Kept>, Vec<Kept>) = versions.into_iter().partition(|kept| seen.contains(&kept.version.info.id));
        if versions.len() >= MAX_VERSIONS {
            return Err(Error::TooManyVersions);
        }
        let info = Info { id: id.clone(), size: bytes.len() as u64, saved: (self.all.clock)() };
        let replaced = old.into_iter().map(|kept| kept.version.info.id).collect();
        versions.push(Kept { version: Version { info, bytes: bytes.to_vec() }, replaced });
        self.write(slot, &versions)?;
        Ok(Saved { id, versions: Kept::infos(&versions) })
    }

    fn delete(&self, slot: &str, seen: &[Id]) -> Result<Vec<Info>, Error> {
        check_slot(slot)?;
        let _held = self.hold();
        let mut versions = self.read(slot)?;
        let before = versions.len();
        versions.retain(|kept| !seen.contains(&kept.version.info.id));
        if versions.len() < before {
            self.write(slot, &versions)?;
        }
        Ok(Kept::infos(&versions))
    }
}
