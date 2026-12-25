// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! Asks the linker for a build id in the `antt` executable on Linux and Windows: the cache tells builds apart
//! by it (`antt_elab::artifact::kernel_id`). Most C
//! compiler drivers ask for one by default; this makes it a property of the tree.
//!
//! Also refuses a release build under another workspace's profile.

#![forbid(unsafe_code)]

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let release = std::env::var("PROFILE").as_deref() == Ok("release");
    assert!(
        !release || std::path::Path::new("../../Cargo.toml").exists(),
        "antt's own Cargo.toml is not in use, so this build would lack overflow checks in the crates for large numbers. In antt's folder, put `tools/workspace/run` before the cargo command."
    );
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg-bins=-Wl,--build-id=sha1");
    }
    // (a hash of the file in its debug directory; else that has only the number of the PDB, which programs can share)
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/Brepro");
    }
}
