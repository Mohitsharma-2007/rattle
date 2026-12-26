#!/bin/bash
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

# fresh.sh ANTT WORK DIR… : what a check leaves in the cache does not turn on what was kept from group to group. ANTT is built with
# tools/cfg/second-reading.toml. Each DIR is checked twice, the second time under the flip `fresh`; the files must be equal byte for byte.
# shellcheck disable=SC2086 # FLAGS and the list of files are words
set -u
[[ $# -ge 3 ]] || { sed -n '/^# fresh/,/^# shellcheck/{/^# shellcheck/!p;}' "$0"; exit 2; }
A=$(realpath "$1"); mkdir -p "$2"; W=$(realpath "$2"); shift 2; bad=0
# (a program with flips stops at a name that it does not know)
(cd "$1" && ANTT_FLIP=none-such "$A" check --no-cache . 2>&1) | grep -q "no flip is called" || { echo "$A has no flips"; exit 2; }
for d in "$@"; do
  rm -rf "$W/kept" "$W/fresh"
  for how in kept fresh; do
    # A check that fails leaves a cache too; equal caches of two failed checks prove nothing.
    (cd "$d" && ANTT_FLIP=${how#kept} ANTT_CACHE_DIR="$W/$how" "$A" check -j "${J:-8}" --allow-holes ${FLAGS:-} . > "$W/$how.log" 2>&1) \
      || { echo "$d: the $how check failed"; tail -n 20 "$W/$how.log"; bad=1; }
  done
  files=$(find "$W/kept" -name '*.oantt' | wc -l)
  apart=$(diff -rq -x 'judged*' "$W/kept" "$W/fresh" | awk '{print $2 ($1 == "Only" ? " " $3 $4 : "")}')
  echo "$d: $files files, $(echo -n "$apart" | grep -c .) differ $(echo $apart | cut -c1-300)"
  [[ "$files" -gt 1 ]] && [[ -z "$apart" ]] || bad=1
done
exit $bad
