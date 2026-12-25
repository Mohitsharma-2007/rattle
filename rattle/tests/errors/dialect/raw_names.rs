// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! As in Rust, `r#` can't go before `_`, `crate`, `self`, `Self` or `super`.

fn plain() {
    let r#other = 1;
}

fn of_contracts() {
    let ghost = 1;
    let r#ghost = ghost;
}

fn of_paths() {
    let r#self = 1;
}
