#!/bin/bash
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

# CREATORS creates p/a and p/b, or a and b where that fails.
set -euo pipefail

creators=$(realpath "$1")
cd "${TEST_TMPDIR:?}"
holds() { printf "$2" | cmp - "$1"; }

# There is no folder yet, so both threads try again.
"$creators"
holds a 'one\n'
holds b 'two\n'
[ ! -e p ]

# It empties a file that is there.
printf 'something longer\n' > a
"$creators"
holds a 'one\n'

rm a b
mkdir p
"$creators"
holds p/a 'one\n'
holds p/b 'two\n'
[ ! -e a ]
[ ! -e b ]

# Only one thread has to try again.
rm p/a p/b
mkdir p/a
"$creators"
holds a 'one\n'
holds p/b 'two\n'
[ ! -e b ]

# One thread fails twice. The other isn't stopped.
rm a p/b
mkdir a
"$creators"
holds p/b 'two\n'
[ -z "$(ls -A a)" ]
[ -z "$(ls -A p/a)" ]
