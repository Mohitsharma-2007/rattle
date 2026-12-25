// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Copies the project note templates into `OUT_DIR` and writes there the table that
//! `src/project_yaml.rs` embeds them by, so that the notes come from template files and
//! not from a table of string literals.
//!
//! The templates are `docs/templates/project-yaml/*.yaml` in a checkout of the whole
//! repository, and this crate's own `templates/project-yaml/*.yaml` when the crate is
//! built alone (or by Bazel, which gives it only its own folder). The two are kept the
//! same by `.github/scripts/project_yaml.py --check`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Every `*.yaml` in `dir`, by path, in name order.
fn templates_in(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("project notes: cannot list {}: {e}", dir.display()))
        .map(|entry| {
            entry
                .unwrap_or_else(|e| panic!("project notes: cannot list {}: {e}", dir.display()))
                .path()
        })
        .filter(|path| path.extension().is_some_and(|ext| ext == "yaml"))
        .collect();
    found.sort();
    found
}

fn main() {
    let here = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let docs = here.join("../../../docs/templates/project-yaml");
    let alone = here.join("templates/project-yaml");
    // (the checker is there too: a folder that only looks like the templates' is not taken)
    let from = if docs.join("check_project_yaml.py").is_file() {
        &docs
    } else {
        &alone
    };
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("project-yaml");
    let files = templates_in(from);
    assert!(
        !files.is_empty(),
        "project notes: no *.yaml templates at {} (nor at {})",
        docs.display(),
        alone.display()
    );
    std::fs::create_dir_all(&out)
        .unwrap_or_else(|e| panic!("project notes: cannot make {}: {e}", out.display()));
    let mut table = String::from("&[\n");
    for file in &files {
        let name = file
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_else(|| {
                panic!("project notes: {} is not a UTF-8 file name", file.display())
            });
        let text = std::fs::read(file)
            .unwrap_or_else(|e| panic!("project notes: cannot read {}: {e}", file.display()));
        std::fs::write(out.join(name), text).unwrap_or_else(|e| {
            panic!(
                "project notes: cannot write {}: {e}",
                out.join(name).display()
            )
        });
        writeln!(
            table,
            "    (\n        {name:?},\n        include_str!(concat!(env!(\"OUT_DIR\"), \"/project-yaml/{name}\")),\n    ),"
        )
        .expect("writing into a String");
    }
    table.push_str("]\n");
    std::fs::write(out.join("files.rs"), table).unwrap_or_else(|e| {
        panic!(
            "project notes: cannot write {}: {e}",
            out.join("files.rs").display()
        )
    });
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", from.display());
    for file in &files {
        println!("cargo:rerun-if-changed={}", file.display());
    }
}
