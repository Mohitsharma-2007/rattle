#!/bin/bash
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
#
# hello.sh: builds and runs hello world with the `rattle` and `cargo-rattle`
# on PATH, as someone who has just run install.sh would (#1371). Two ways:
# `cargo-rattle new hello && cd hello && cargo-rattle run`, the line that
# install.sh ends with, and `rattle build` by hand with the package's std/.
# Works in a new folder outside any checkout, and fails unless each program
# prints what it should.
set -euo pipefail

# cargo-rattle takes a compiler named by $RATTLE_COMPILER, and a std named by
# $RATTLE_STD, before the ones on PATH. This is a test of the ones on PATH.
# A toolchain that ~/.rattle/settings.toml chooses comes before PATH too, so
# the workflows run this with a new HOME.
unset RATTLE_COMPILER RATTLE_STD

rattle=$(command -v rattle) || { echo "hello.sh: rattle is not on PATH" >&2; exit 1; }
command -v cargo-rattle > /dev/null || { echo "hello.sh: cargo-rattle is not on PATH" >&2; exit 1; }
# install.sh links rattle into the bin folder; std/ is beside the file it links to.
std=$(cd "$(dirname "$(readlink -f "$rattle")")" && pwd)/std
[ -f "$std/std.rti" ] || { echo "hello.sh: no std/ beside $rattle" >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"

expect() {  # EXPECTED COMMAND...: runs it and compares what it prints
  local expected=$1 got status=0
  shift
  got=$("$@") || status=$?
  printf '%s\n' "$got"
  if [ "$status" -ne 0 ]; then
    echo "hello.sh: $* exited with $status after printing the above" >&2
    exit 1
  fi
  if [ "$got" != "$expected" ]; then
    echo "hello.sh: $* printed the above, not: $expected" >&2
    exit 1
  fi
}

echo "== cargo-rattle new hello && cd hello && cargo-rattle run"
cargo-rattle new hello
(cd hello && expect "Hello, Rattle! Twice 21 is 42." cargo-rattle run)

echo "== rattle build, by hand"
mkdir by-hand
cat > by-hand/main.rt <<'EOF'
#![dialect(Rust)]

fn main() {
    println!("Hello, world!");
}
EOF
crates=(core os access heap global alloc std)
interfaces=()
for crate in "${crates[@]}"; do interfaces+=("$crate=$std/$crate.rti"); done
rattle build --unproved --crate-name hello --output by-hand/hello \
  --library-crates "$(IFS=,; echo "${crates[*]}")" "${interfaces[@]}" hello=by-hand/main.rt,core,std
expect "Hello, world!" ./by-hand/hello
echo "hello.sh: both programs built and ran"
