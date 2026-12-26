#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# Opt in only on a native Linux AArch64 machine. The recorder executes the
# words in its input. Review the inputs before changing the digest below.
set -eu
cd "$(dirname "$0")"
if [ "$(uname -s)-$(uname -m)" != Linux-aarch64 ]; then
    echo 'record.sh needs Linux on AArch64' >&2
    exit 2
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM
cut -f1-7 cases.tsv > "$work/inputs"
digest=efac6d8607d61ea99880d6eec398d44c7f4ee7fda4a345af7d94649eb9bd526d
(cd "$work" && printf '%s  inputs\n' "$digest" | sha256sum -c -)

gcc -O2 -static -fno-stack-protector -Wall -Wextra -o "$work/record" record.c
"$work/record" "$work/inputs" "$work/first"
"$work/record" "$work/inputs" "$work/second"
diff -u "$work/first" "$work/second"
diff -u cases.tsv "$work/first"
echo 'Both recordings match cases.tsv'
