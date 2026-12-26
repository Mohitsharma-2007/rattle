// Copyright 2026 The Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

use std::backtrace::{Backtrace, BacktraceStatus};

fn main() {
    let backtrace = Backtrace::capture();
    println!("{backtrace:?}: {backtrace}");

    // The variables say nothing about these two.
    assert_eq!(Backtrace::disabled().status(), BacktraceStatus::Disabled);
    assert_eq!(Backtrace::force_capture().status(), BacktraceStatus::Unsupported);
}
