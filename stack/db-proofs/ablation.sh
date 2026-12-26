#!/bin/bash
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
#
# Planted-bug (ablation) test run through @rattle//bazel:logic.bzl `logic_test`.
# Checks that `rattle theorem` rejects broken implementations of `and_truth`,
# `fits_rows`, and `schema_ok` using the repository's own compiler and logic.
set -euo pipefail

work=$1
shift
libraries=()
while (($#)); do
  libraries+=(--logic "$1=$2")
  shift 2
done
logic=(--logic-hashes "$LOGIC_HASHES" "${libraries[@]}")
mkdir -p "$work"

here=$(cd "$(dirname "$0")" && pwd)

# Check the repository's logic once for all mutations below.
"$RATTLE" logic --crate-name linux_logic --threads 8 --output "$work/logic.checked" "${logic[@]}"

check_mutation() {
  local label=$1 expected_fn=$2 sed_expr=$3
  local dir="$work/abl_${label}"
  mkdir -p "$dir/src"
  cp "$here/src/lib.rt" "$dir/src/lib.rt"
  sed -i "$sed_expr" "$dir/src/lib.rt"
  if cmp -s "$here/src/lib.rt" "$dir/src/lib.rt"; then
    echo "mutation '$label' did not change src/lib.rt" >&2
    exit 1
  fi

  "$RATTLE" interface --crate-name db_value --output "$dir/db_value.rti" \
    --codegen-output "$dir/db_value.rtc" --untracked "$dir/src/lib.rt"
  "$RATTLE" contracts --crate-name db_value --output "$dir/db_value.contracts" \
    --threads 8 --checked-logic "$work/logic.checked" "${logic[@]}" \
    --antt "Lib.antt=$here/specs/Lib.antt" --untracked "$dir/src/lib.rt"

  local status=0
  "$RATTLE" theorem --crate-name db_value --contracts "$dir/db_value.contracts" \
    --output "$dir/db_value.theorem" --threads 8 --checked-logic "$work/logic.checked" \
    "${logic[@]}" --antt "Lib.antt=$here/proofs/Lib.antt" --untracked "$dir/src/lib.rt" \
    > "$dir/errors" 2>&1 || status=$?

  if [ "$status" -ne 1 ] || grep -q "compiler bug." "$dir/errors"; then
    echo "mutation '$label' did not fail cleanly (status $status):" >&2
    cat "$dir/errors" >&2
    exit 1
  fi
  if ! grep -q "\`$expected_fn\` has goals that its tactic doesn't prove" "$dir/errors"; then
    echo "mutation '$label' failed, but not on \`$expected_fn\`:" >&2
    cat "$dir/errors" >&2
    exit 1
  fi
  echo "caught mutation [$label] on \`$expected_fn\`"
}

check_mutation and_truth and_truth '/Truth::False => match b {/{n;s/Truth::Unknown => Truth::False/Truth::Unknown => Truth::Unknown/;}'
check_mutation fits_rows fits_rows 's|n <= left / each|n < left / each|'
check_mutation schema_ok schema_ok 's/!primary_key || not_null/true/'
