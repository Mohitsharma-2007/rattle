#!/bin/bash
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

# REMOVERS attempts both removals. REUSE keeps one session through failures and successes.
set -euo pipefail

removers=$(realpath "$1")
reuse=$(realpath "$2")
cd "${TEST_TMPDIR:?}"
printf 'leave me alone\n' > c
check_files() {
    [ ! -e a ]
    [ ! -e b ]
    printf 'leave me alone\n' | cmp - c
}

# Each worker may fail independently. Neither should stop the other.
for present in both a b neither; do
    case $present in
        both) touch a b ;;
        a|b) touch "$present" ;;
    esac
    "$removers"
    check_files
done

"$reuse"
[ -d p ]
[ ! -e p/a ]
[ ! -e p/bb ]
check_files
