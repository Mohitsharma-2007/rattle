#!/bin/bash
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

# Builds antt as stage 0 of ../bootstrap.sh does, and antt-core beside it, and prints their SHA-256
# sums, which build/cargo/release/SHA256SUMS keeps. The same commit gives the same bytes, wherever
# the checkout, Cargo's home and the toolchain lie.

set -euo pipefail

# So that everyone's build is the same, it gets none of the caller's variables, as the image does in
# steps.sh. Cargo still reads its configuration files.
[ "${ANTT_ALONE:-}" ] || exec env -i ANTT_ALONE=1 PATH="$PATH" HOME="$HOME" \
  ${CARGO_HOME:+"CARGO_HOME=$CARGO_HOME"} ${RUSTUP_HOME:+"RUSTUP_HOME=$RUSTUP_HOME"} "$0"

cd "$(dirname "$0")/.."
source bootstrap/steps.sh

# The toolchain that antt's rust-toolchain.toml names, and its musl library.
env -C ../antt rustup toolchain install --no-self-update
env -C ../antt rustup target add $musl

build_antt antt
build_antt antt-core
cd build/cargo/release
sha256sum antt antt-core | tee SHA256SUMS
