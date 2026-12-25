// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The project notes a repository written in Rattle or AnTT keeps at its root: what is
//! open (TODO), what went wrong and the check that stops it coming back (MISTAKES),
//! the development checklist (REDTEST-CHECKLIST) and the rest. They are mandatory:
//! `antt check` of a project writes each one that is missing at the root of the
//! project's Git repository, never over a file that is there, and says so on stderr.
//! Nothing turns that off. `antt init --project-notes` writes them without a check.
//!
//! The text of each file is a template in docs/templates/project-yaml, copied in by
//! `build.rs`; `.github/scripts/project_yaml.py --check` keeps the crate's copy the same.

use std::path::{Path, PathBuf};

/// Each file's name and its text: the templates of docs/templates/project-yaml, which
/// `build.rs` copies into `OUT_DIR` and names here (or this crate's own copy of them, when
/// it is built alone).
pub const FILES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/project-yaml/files.rs"));

/// The root of the Git repository that holds `start`: the nearest folder at or above it
/// with a `.git`. `None` outside a repository, where nothing is written.
pub fn repository_root(start: &Path) -> Option<PathBuf> {
    let start = std::fs::canonicalize(start).ok()?;
    let mut at = if start.is_dir() {
        start.as_path()
    } else {
        start.parent()?
    };
    loop {
        if at.join(".git").exists() {
            return Some(at.to_path_buf());
        }
        at = at.parent()?;
    }
}

/// What [`write_missing`] did: the names written, and those that could not be, each with the reason.
pub struct Notes {
    pub written: Vec<&'static str>,
    pub failed: Vec<(&'static str, std::io::Error)>,
}

/// Write each file that `root` lacks. One that is there, whatever it holds, is left alone.
pub fn write_missing(root: &Path) -> Notes {
    let (mut written, mut failed) = (Vec::new(), Vec::new());
    for (name, text) in FILES {
        let path = root.join(name);
        // (`symlink_metadata`: a link that leads nowhere is there too)
        if std::fs::symlink_metadata(&path).is_ok() {
            continue;
        }
        let made = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()));
        match made {
            Ok(()) => written.push(*name),
            Err(why) => failed.push((*name, why)),
        }
    }
    Notes { written, failed }
}

/// Where these files' texts come from: a repository that has this file is Open Rattle's own, or a fork of it. Its root
/// documents are its own set, which its CI checks; the blank ones for other people's projects are not written there.
const OWN_SOURCE: &str = "antt/crates/antt-cli/src/project_yaml.rs";

/// What `antt check` of the project file `project` does first: write the missing files at its repository's root and say
/// which, and which could not be written. The check's own answer does not change: it is about the proofs.
pub fn ensure_for(project: &Path) {
    let Some(root) = repository_root(project) else {
        return;
    };
    if root.join(OWN_SOURCE).is_file() {
        return;
    }
    let Notes { written, failed } = write_missing(&root);
    let at = root.display();
    if !written.is_empty() {
        crate::say(format_args!(
            "antt: wrote the {} project notes that were missing at {at}: {} (a project keeps them all: commit them, and \
             have your agent fill them in; https://github.com/openrattleorg/rattle/tree/main/docs/templates/project-yaml)",
            written.len(),
            written.join(", ")
        ));
    }
    if let Some((name, why)) = failed.first() {
        crate::say(format_args!(
            "antt: {} project notes are missing at {at} and cannot be written; the first is {name}: {why}",
            failed.len()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("antt-project-yaml-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn every_missing_file_is_written_and_none_is_overwritten() {
        let dir = scratch("write");
        std::fs::write(dir.join("TODO.yaml"), "mine\n").unwrap();
        let Notes { written, failed } = write_missing(&dir);
        assert!(failed.is_empty(), "{failed:?}");
        assert!(!written.contains(&"TODO.yaml"));
        assert_eq!(written.len(), FILES.len() - 1);
        assert_eq!(
            std::fs::read_to_string(dir.join("TODO.yaml")).unwrap(),
            "mine\n"
        );
        for (name, text) in FILES {
            if *name != "TODO.yaml" {
                assert_eq!(&std::fs::read_to_string(dir.join(name)).unwrap(), text);
            }
        }
        assert!(write_missing(&dir).written.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A folder that cannot be written into: every name is reported, none is passed over in silence.
    #[test]
    fn a_file_that_cannot_be_written_is_reported() {
        let dir = scratch("refused");
        let Notes { written, failed } = write_missing(&dir.join("no-such-folder"));
        assert!(written.is_empty());
        assert_eq!(failed.len(), FILES.len());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_root_is_the_nearest_folder_with_git_and_none_outside_one() {
        let dir = scratch("root");
        let inner = dir.join("a/b");
        std::fs::create_dir_all(&inner).unwrap();
        assert_eq!(
            repository_root(&inner).filter(|r| r.starts_with(std::fs::canonicalize(&dir).unwrap())),
            None
        );
        std::fs::create_dir(dir.join(".git")).unwrap();
        assert_eq!(
            repository_root(&inner),
            Some(std::fs::canonicalize(&dir).unwrap())
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
