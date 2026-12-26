// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The project notes (TODO.yaml and the rest) are mandatory: `antt check` of a project writes those its repository lacks, and
//! `antt init --project-notes` writes them without a check.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

/// A project of one module in the folder `app` of a scratch folder.
struct Tree(PathBuf);

impl Tree {
    /// `git`: the scratch folder is the root of a Git repository. (Else a repository above it may hold it.)
    fn new(tag: &str, git: bool) -> Tree {
        let dir = std::env::temp_dir().join(format!("antt-init-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("app/src")).expect("a folder");
        let tree = Tree(std::fs::canonicalize(dir).expect("a folder"));
        if git {
            std::fs::create_dir(tree.0.join(".git")).expect("a folder");
        }
        let write = |file: &str, text: &str| std::fs::write(tree.0.join(file), text).expect(file);
        write("app/antt-project.json", r#"{"name": "l", "src": "src"}"#);
        write("app/src/Lib.antt", "pub data U : Type 0 where\n  u : U\n");
        tree
    }

    /// `antt <args>` in `app`: its exit status, what it printed, what it said.
    fn antt(&self, args: &[&str]) -> (Option<i32>, String, String) {
        let out = Command::new(common::antt_program())
            .current_dir(self.0.join("app"))
            .env("ANTT_CACHE_DIR", self.0.join("cache"))
            .args(args)
            .output()
            .expect("antt runs");
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    /// The YAML files in the folder `of`, sorted.
    fn notes(&self, of: &str) -> Vec<String> {
        let dir: &Path = &self.0.join(of);
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .expect("a folder")
            .map(|e| {
                e.expect("an entry")
                    .file_name()
                    .into_string()
                    .expect("a name")
            })
            .filter(|name| name.ends_with(".yaml"))
            .collect();
        names.sort();
        names
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A check of the project writes the notes at the repository's root, over none that is there, and says which. The next check finds
/// nothing to do and says nothing of them. Nothing in the environment turns it off.
#[test]
fn a_check_of_a_project_writes_the_missing_notes() {
    for (tag, what) in [("folder", "."), ("file", "antt-project.json")] {
        let tree = Tree::new(tag, true);
        std::fs::write(tree.0.join("TODO.yaml"), "mine\n").expect("a file");
        let (code, out, err) = tree.antt(&["check", what]);
        assert_eq!(code, Some(0), "{what}: {out}{err}");
        let notes = tree.notes("");
        assert!(notes.len() > 2, "{what}: {notes:?}");
        assert!(notes.iter().any(|n| n == "MISTAKES.yaml"), "{notes:?}");
        assert!(
            err.contains(&format!("wrote the {} project notes", notes.len() - 1)),
            "{what}: {err}"
        );
        assert!(!out.contains("project notes"), "{what}: {out}");
        assert_eq!(
            std::fs::read_to_string(tree.0.join("TODO.yaml")).expect("a file"),
            "mine\n"
        );
        assert!(tree.notes("app").is_empty(), "{what}");
        let (code, out, err) = tree.antt(&["check", what]);
        assert_eq!(code, Some(0), "{what}: {out}{err}");
        assert!(!err.contains("project notes"), "{what}: {err}");
    }
}

/// A check of one file, or a report, writes none; nor does any check in Open Rattle's own repository, which keeps its own set.
#[test]
fn other_checks_write_no_notes() {
    let tree = Tree::new("other", true);
    for args in [&["check", "src/Lib.antt"][..], &["report", "."]] {
        let (code, out, err) = tree.antt(args);
        assert_eq!(code, Some(0), "{args:?}: {out}{err}");
        assert!(tree.notes("").is_empty(), "{args:?}");
    }
    let source = tree.0.join("antt/crates/antt-cli/src");
    std::fs::create_dir_all(&source).expect("a folder");
    std::fs::write(source.join("project_yaml.rs"), "").expect("a file");
    let (code, out, err) = tree.antt(&["check", "."]);
    assert_eq!(code, Some(0), "{out}{err}");
    assert!(!err.contains("project notes"), "{err}");
    assert!(tree.notes("").is_empty());
}

/// Where the root cannot be written into, the check says so and still gives its own answer.
#[test]
#[cfg(unix)]
fn a_check_says_which_notes_it_cannot_write() {
    use std::os::unix::fs::PermissionsExt;
    let tree = Tree::new("readonly", true);
    std::fs::create_dir(tree.0.join("cache")).expect("a folder");
    let mode = |bits| {
        std::fs::set_permissions(&tree.0, std::fs::Permissions::from_mode(bits)).expect("a mode")
    };
    mode(0o555);
    // (root writes into any folder)
    let refused = std::fs::write(tree.0.join("probe"), "").is_err();
    let (code, out, err) = tree.antt(&["check", "."]);
    mode(0o755);
    if refused {
        assert_eq!(code, Some(0), "{out}{err}");
        assert!(
            err.contains("project notes are missing at") && err.contains("cannot be written"),
            "{err}"
        );
        assert!(tree.notes("").is_empty());
    }
}

/// `antt init --project-notes` writes the notes at the repository's root, from a folder below it, over none that is there; and
/// a second run finds nothing to do.
#[test]
fn init_writes_the_missing_notes_at_the_root() {
    let tree = Tree::new("init", true);
    std::fs::write(tree.0.join("TODO.yaml"), "mine\n").expect("a file");
    let (code, out, err) = tree.antt(&["init", "--project-notes"]);
    assert_eq!(code, Some(0), "{out}{err}");
    let notes = tree.notes("");
    assert!(notes.iter().any(|n| n == "MISTAKES.yaml"), "{notes:?}");
    assert!(
        out.contains(&format!("wrote {} project notes", notes.len() - 1)),
        "{out}"
    );
    assert!(!out.contains("TODO.yaml"), "{out}");
    assert_eq!(
        std::fs::read_to_string(tree.0.join("TODO.yaml")).expect("a file"),
        "mine\n"
    );
    assert!(tree.notes("app").is_empty());
    let (code, out, _) = tree.antt(&["init", "../app", "--project-notes"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("every project note is already at"), "{out}");
}

/// Called without the flag, with another, with two folders, or on no folder: exit 2, and nothing is written.
#[test]
fn init_called_incorrectly_writes_nothing() {
    let tree = Tree::new("miscalled", true);
    for args in [
        &["init"][..],
        &["init", "."],
        &["init", "--json"],
        &["init", "--project-notes", "--project-notes"],
        &["init", "--project-notes", ".", "src"],
        &["init", "--project-notes", "no-such-folder"],
    ] {
        let (code, out, err) = tree.antt(args);
        assert_eq!(code, Some(2), "{args:?}: {out}{err}");
        assert!(
            out.is_empty() && err.starts_with("antt: "),
            "{args:?}: {err}"
        );
        assert!(tree.notes("").is_empty(), "{args:?}");
    }
}

/// Outside a Git repository there is no root to write at.
#[test]
fn init_outside_a_repository_is_refused() {
    let tree = Tree::new("outside", false);
    if tree.0.ancestors().any(|at| at.join(".git").exists()) {
        return;
    }
    let (code, _, err) = tree.antt(&["init", "--project-notes"]);
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("in no Git repository"), "{err}");
    assert!(tree.notes("app").is_empty());
}
