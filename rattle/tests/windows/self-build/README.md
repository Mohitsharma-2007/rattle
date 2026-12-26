<!-- Copyright 2026 Open Rattle contributors -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# Can the Windows compiler rebuild itself?

This checks the Rattle part of the compiler. Both builds use the same Rust host DLL.
They use the baseline backend and the unproved Windows linker. Matching bytes say
nothing about proof coverage.

On the machine that built the Windows seed, from the same prepared rattle tree
(including generated sources), run:

    bash tests/windows/self-build/prepare.sh /tmp/compiler-sources

Copy compiler-sources and the matching seed directory (rattle.exe and
rattle_host.dll) to Windows. The preparation step follows source links and
records the Windows dependency order from bootstrap/steps.sh. It copies no
compiled interfaces or objects. Use only trusted inputs.

From this test directory on Windows, with Python 3.10 or later, run:

    python run.py C:\seed C:\compiler-sources C:\work

Use a new work directory. The seed builds first\rattle.exe, which builds
second\rattle.exe. Each generation compiles the standard library and compiler
from source, links with its own objects and starts the result with --help.
The second build stops at the first differing interface, object or executable.
Both directories remain available for inspection. The seed itself may have
been cross-compiled, so it is not part of the byte comparison.
`.github/workflows/windows-compiler.yml` runs the first form on GitHub, and there
compares first\rattle.exe with its cross-compiled seed too.

For a whole-program build, use a separate work directory:

    python run.py --whole-program C:\seed C:\compiler-sources C:\work-o3

Each generation emits bodies instead of per-crate objects. The compiler gets
all the bodies in one object step with -O3 --whole-program --no-fallback.
The test compares the bodies and the combined object as well as the interfaces
and executable. A baseline seed can take a long time on the first object step.
This specialized code has no theorem coverage.
