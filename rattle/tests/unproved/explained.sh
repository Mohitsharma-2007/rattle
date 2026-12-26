#!/bin/bash
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

# Checks that each code that `rattle --explain` lists is of an error that its first example gives, and that its second
# example compiles.
set -euo pipefail

rattle=$(realpath -s "$RATTLE")
core=$(realpath -s "$(dirname "$0")/../../library/core/src/lib.rt")
mkdir -p "$1"
cd "$1"

"$rattle" interface --crate-name core --library-crates core --output core.interface "$core"
"$rattle" codegen-interface --crate-name core --library-crates core --output core.codegen-interface "$core"

# compiles FILE
compiles() {
    "$rattle" mir --crate-name app --interface core.interface --codegen-interface core.codegen-interface \
        --output app.mir "$1" 2> errors
}

"$rattle" --explain > codes
[[ $(wc -l < codes) -ge 13 ]]
[[ -z $(sort codes | uniq -d) ]]
while read -r code; do
    "$rattle" --explain "$code" > text
    # Its lines are indented, between the two headings and after the last.
    sed -n '/^This gives the error:$/,/^This doesn.t:$/s/^    //p' text > wrong.rt
    sed -n '/^This doesn.t:$/,$s/^    //p' text > right.rt
    [[ -s wrong.rt && -s right.rt ]]

    if compiles wrong.rt; then echo "$code: the first example compiles"; exit 1; fi
    if [[ $(grep '^error' errors | cut -d: -f1 | sort -u) != "error[$code]" ]]; then
        echo "$code: the first example gives another error"
        cat errors
        exit 1
    fi
    compiles right.rt || { echo "$code: the second example doesn't compile"; cat errors; exit 1; }
done < codes

if "$rattle" --explain no-such-code 2> errors; then exit 1; fi
grep -qF 'no error has the code `no-such-code`' errors
if "$rattle" --explain moved-value lost-value 2> errors; then exit 1; fi
grep -qF 'takes one code' errors
