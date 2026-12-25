#!/bin/bash
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

# refused.sh SCRIPT SOURCE: the crate passes its trial, and doesn't with a false claim about an upgrade.
set -eu
script=$1 source=$2
export RATTLE_DEV_STATE=$TEST_TMPDIR/state

# The script reads its source from the runfiles, so edit a copy of those.
cp -r "$TEST_SRCDIR" "$TEST_TMPDIR/runfiles"
cd "$TEST_TMPDIR/runfiles/$TEST_WORKSPACE"
original=$(cat "$source")

# trial SOURCE_TEXT
trial() {
  rm -f "$source"
  printf '%s\n' "$1" > "$source"
  "./$script" > "$TEST_TMPDIR/log" 2>&1
}

# refused FUNCTION SOURCE_TEXT: the text differs from the original, and that function's claim is what fails.
refused() {
  if [ "$2" = "$original" ] || trial "$2" || ! grep -qF "\`$1\` has goals" "$TEST_TMPDIR/log"; then
    cat "$TEST_TMPDIR/log"
    echo "not refused: a false claim of $1"
    exit 1
  fi
}

trial "$original" || { cat "$TEST_TMPDIR/log"; echo 'refused: the source as it is'; exit 1; }
grep -q 'passes its trial' "$TEST_TMPDIR/log"

# An upgrade gives the owner's value, not another.
refused again "$(sed '/^pub fn again/,/^{/s/shared\.now }/shared.now + 1 }/' <<< "$original")"

# It may give none, though the owner is still there: nothing says that the upgrade succeeds.
refused always "$original
pub fn always(shared: &Arc<u32>) -> bool
    ensures { result ≡ true }
{
    match Arc::downgrade(shared).upgrade() {
        Some(_) => true,
        None => false,
    }
}"
