#!/usr/bin/env python3
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0
# Modified by the Open Rattle contributors, 2026.

"""Checks that a build of antt still admits a deep nest of recursive calls: a floor under how deep a text may nest.

  floor.py PROGRAM [DEPTH] [--edge]   have PROGRAM check the nest, DEPTH calls deep (56000 if not given)
  floor.py --text DEPTH FOLDER        write the nest and its project file into FOLDER, and say how to run antt on them by hand
  floor.py --cases                    run this tool's own cases (below), which build nothing

Exit status: 0 the nest is admitted (or the cases pass); 1 it is not (or a case fails); 2 the tool was called incorrectly;
3 it could not tell, because a control failed.

antt elaborates a nest of applications by functions that call one another once per level (crates/antt-refiner/src:
rules.rs and call.rs, and for a recursive call also matches/calls.rs). So how deep a text can nest before antt runs out of stack
turns on the sizes of their stack frames. Nothing else watches those. No test pins a frame's size: such a test would break
at every move of the toolchain.

The text is one function, f, with the clause f (suc n) = λ x. f n (f n ( ... f n x ... )). PROGRAM is run on it as
"PROGRAM check --no-cache Lib.antt", and is to admit it: exit status 0. Two controls go first, so that a program or a text
that is broken some other way is not taken for one that ran out of stack: the same text 100 calls deep, which is to be
admitted, and that text with a clause of the wrong type, which is to be refused. Where the deep nest is not admitted, the
tool blames the stack only if antt says so: by the verdict out-of-stack, or by Rust's "has overflowed its stack". antt's
exit status 3 says less: it is also what a limit on steps or memory gives, and a bug.

THE NUMBER IS A FLOOR WITH SLACK, AND NOT THE LIMIT. antt's stack is 1,024 MiB, which holds 56,000 levels of at most 19,173
bytes. A release build admitted 193,000 calls and not 194,000: some 5,550 bytes a level. So the floor gives way only when a
level is more than three times as large. --edge sees more: it goes on to find, to the nearest thousand calls and up to twice
DEPTH, how deep PROGRAM gets, and prints it, for whoever keeps a record ("112000 --edge": a minute or two). If growth that
is wanted brings antt under the floor, lower the number here, with the reason.

A DEV BUILD HAS AN EDGE OF ITS OWN. In the dev profile, which the tests run (opt-level 1), the compiler makes frames of other
sizes: a dev build admitted 266,000 calls and not 267,000. Growth that comes of what a release build inlines it cannot see.

WHO RUNS IT.
- devloop.sh, before a landing: --cases; and, among the tests, crates/antt/tests/nesting_floor_tool.rs asks the floor of the
  dev build under test (two tests). With that slack it sees only large
  growth. It also sees a change to antt's syntax or messages that breaks this tool's text, its controls or its reading of
  antt's verdict.
- Whoever makes the shared release build of trunk after a landing is to run it on that build, with 112000 --edge. devloop.sh
  makes no release build of antt, which takes minutes. Nothing runs it there yet.
"""

import os
import re
import shlex
import signal
import stat
import subprocess
import sys
import tempfile

FLOOR = 56_000
SHALLOW = 100
SECONDS = 120
HERE = "tools/nesting-floor/floor.py"
OVERFLOWED = "has overflowed its stack"


def text(depth, first_clause="f zero = λ x. x"):
    body = "f n (" * (depth - 1) + "f n x" + ")" * (depth - 1)
    return (
        "pub data ℕ : Type 0 where\n  zero : ℕ\n  suc : ℕ → ℕ\n\n"
        f"abbrev pub f : ℕ → ℕ → ℕ\n{first_clause}\nf (suc n) = λ x. {body}\n"
    )


def write(folder, source):
    """A text alone is no module of a library, and antt checks none: the project file makes it one."""
    with open(os.path.join(folder, "Lib.antt"), "w", encoding="utf8") as f:
        f.write(source)
    with open(os.path.join(folder, "antt-project.json"), "w", encoding="utf8") as f:
        f.write('{"name": "scratch", "src": "."}\n')


def ran(program, source, seconds):
    """How PROGRAM's check of `source` ended: its exit status, or None; the same in words; the first line that it printed."""
    with tempfile.TemporaryDirectory() as d:
        write(d, source)
        try:
            run = subprocess.run(
                [program, "check", "--no-cache", "Lib.antt"],
                cwd=d,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.PIPE,
                timeout=seconds,
            )
        except subprocess.TimeoutExpired:
            return None, f"did not end in {seconds} seconds", ""
    stderr = run.stderr.decode("utf8", "replace")
    if run.returncode < 0:
        try:
            name = f" ({signal.Signals(-run.returncode).name})"
        except ValueError:
            name = ""
        overflowed = f', saying "{OVERFLOWED}"' if OVERFLOWED in stderr else ""
        return None, f"was killed by signal {-run.returncode}{name}{overflowed}", ""
    verdict = re.search(r"^Lib\.antt: verdict ([a-z:-]+):", stderr, re.M)
    with_verdict = f", with the verdict {verdict.group(1)}" if verdict else ""
    return (
        run.returncode,
        f"ended with exit status {run.returncode}{with_verdict}",
        stderr.strip().split("\n")[0][:200],
    )


def admits(program, depth, seconds):
    return ran(program, text(depth), seconds)[0] == 0


def verdict(program, depth, seconds=SECONDS):
    """(this tool's exit status, what it says)"""
    got, how, first = ran(program, text(SHALLOW), seconds)
    if got != 0:
        return 3, (
            f"{program} does not admit the nest even {SHALLOW} calls deep: it {how}. That is not the stack: the program, "
            f"or the text that {HERE} writes, is broken some other way. If antt's syntax has changed, bring text() there up "
            f"to date. What it printed first: {first or '(nothing)'}"
        )
    got, how, _ = ran(program, text(SHALLOW, "f zero = zero"), seconds)
    if got != 1:
        return 3, (
            f"{program} does not refuse a text with a clause of the wrong type: it {how}, where exit status 1 is wanted. "
            "So what it says of the nest means nothing. Is it antt?"
        )
    got, how, _ = ran(program, text(depth), seconds)
    if got == 0:
        return 0, f"{program} admits a nest of {depth:,} recursive calls."
    not_admitted = f"{program} does not admit a nest of {depth:,} recursive calls: it {how}. It does admit a nest of {SHALLOW} calls."
    if how.endswith("the verdict out-of-stack") or OVERFLOWED in how:
        return 1, (
            f"{not_admitted} It ran out of stack. At the default depth, {FLOOR:,}, that means that a level of the nest takes "
            f"more stack than when the floor was set: the comment at the top of {HERE} says where to look, and what the number is."
        )
    return (
        1,
        f"{not_admitted} antt does not say that the stack ran out. To run it by hand: {HERE} --text {depth} FOLDER",
    )


def edge(program, admitted, seconds=SECONDS, step=1_000):
    """PROGRAM admits `admitted` calls. What is said of how much deeper it gets, to the nearest `step`."""
    low, high = admitted, 2 * admitted
    if admits(program, high, seconds):
        return f"It admits {high:,} too, twice as many: no edge was looked for beyond that."
    while high - low > step:
        # (a multiple of `step` strictly between the two, which need not be multiples themselves)
        middle = min(
            max((low + high) // (2 * step) * step, (low // step + 1) * step),
            (high - 1) // step * step,
        )
        if admits(program, middle, seconds):
            low = middle
        else:
            high = middle
    return f"The edge: it admits {low:,} calls and not {high:,}."


def cases():
    """Stand-ins for antt: shell scripts that answer by the text that they are given."""

    def stand_in(d, name, body):
        path = os.path.join(d, name)
        with open(path, "w", encoding="utf8") as f:
            f.write("#!/bin/sh\n" + body + "\n")
        os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)
        return path

    def die_without_core(sig):
        # On Linux, a piped kernel.core_pattern (such as Apport) still runs when RLIMIT_CORE is 0 and can hold
        # a core-dumping signal past the 1-second test timeout; clearing PR_SET_DUMPABLE in the dying stand-in skips it.
        code = (
            "import ctypes, os, resource, signal, sys\n"
            "try:\n"
            "    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))\n"
            "except (OSError, ValueError):\n"
            "    pass\n"
            "if sys.platform == 'linux':\n"
            "    try:\n"
            "        PR_SET_DUMPABLE = 4\n"
            "        prctl = ctypes.CDLL(None).prctl\n"
            "        prctl.argtypes = [ctypes.c_int, ctypes.c_ulong, ctypes.c_ulong, ctypes.c_ulong, ctypes.c_ulong]\n"
            "        prctl.restype = ctypes.c_int\n"
            "        prctl(PR_SET_DUMPABLE, 0, 0, 0, 0)\n"
            "    except (AttributeError, OSError):\n"
            "        pass\n"
            f"signal.signal(signal.{sig}, signal.SIG_DFL)\n"
            f"os.kill(os.getpid(), signal.{sig})\n"
        )
        return f"exec {shlex.quote(sys.executable)} -B -c {shlex.quote(code)}"

    # (as antt does, each refuses the clause of the wrong type; "deep": more than the 100 calls of the controls)
    refuses = 'if grep -q "^f zero = zero$" Lib.antt; then exit 1; fi'
    deep = 'test "$(wc -c < Lib.antt)" -gt 5000'
    says = 'echo "Lib.antt: verdict {}: nothing here was found wrong." >&2'
    shallow_is_fine = f"It does admit a nest of {SHALLOW} calls."
    wrong = []
    with tempfile.TemporaryDirectory() as d:
        made = {}
        for name, body, want, words, never in [
            ("admits", f"{refuses}; exit 0", 0, ["admits a nest of 2,000"], "not"),
            (
                "out-of-stack",
                f"{refuses}; if {deep}; then {says.format('out-of-stack')}; exit 3; fi; exit 0",
                1,
                [
                    "exit status 3, with the verdict out-of-stack",
                    shallow_is_fine,
                    "It ran out of stack.",
                ],
                "does not say",
            ),
            (
                "overflows",
                f'{refuses}; if {deep}; then echo "thread main {OVERFLOWED}" >&2; {die_without_core("SIGABRT")}; fi; exit 0',
                1,
                [
                    "killed by signal 6 (SIGABRT)",
                    OVERFLOWED,
                    shallow_is_fine,
                    "It ran out of stack.",
                ],
                "does not say",
            ),
            (
                "step-limit",
                f"{refuses}; if {deep}; then {says.format('step-limit')}; exit 3; fi; exit 0",
                1,
                [
                    "the verdict step-limit",
                    shallow_is_fine,
                    "antt does not say that the stack ran out",
                    "--text 2000 FOLDER",
                ],
                "It ran out",
            ),
            (
                "killed",
                f'{refuses}; if {deep}; then {die_without_core("SIGSEGV")}; fi; exit 0',
                1,
                ["killed by signal 11 (SIGSEGV)", shallow_is_fine, "antt does not say"],
                "It ran out",
            ),
            (
                "killed-namelessly",
                f"{refuses}; if {deep}; then kill -40 $$; fi; exit 0",
                1,
                ["killed by signal 40", shallow_is_fine],
                "It ran out",
            ),
            (
                "never-ends",
                f"{refuses}; if {deep}; then exec sleep 30; fi; exit 0",
                1,
                ["did not end in 1 seconds", shallow_is_fine],
                "It ran out",
            ),
            (
                "broken",
                'echo "Lib.antt:1:1: Parse: no" >&2; exit 1',
                3,
                [
                    "even 100 calls deep",
                    "That is not the stack",
                    "What it printed first: Lib.antt:1:1: Parse: no",
                ],
                "It does admit",
            ),
            (
                "says-yes-to-all",
                "exit 0",
                3,
                [
                    "does not refuse a text with a clause of the wrong type",
                    "Is it antt?",
                ],
                "admits a nest",
            ),
            (
                "cannot-tell-a-wrong-type",
                'if grep -q "^f zero = zero$" Lib.antt; then exit 3; fi',
                3,
                ["it ended with exit status 3, where exit status 1 is wanted"],
                "admits a nest",
            ),
            # (the deep run is as deep as is said, to the call)
            (
                "exactly-2000",
                f'{refuses}; test "$(wc -c < Lib.antt)" -le {len(text(2_000).encode("utf8"))}',
                0,
                ["admits a nest of 2,000"],
                "not",
            ),
            (
                "one-short-of-2000",
                f'{refuses}; test "$(wc -c < Lib.antt)" -lt {len(text(2_000).encode("utf8"))}',
                1,
                [shallow_is_fine, "antt does not say"],
                "It ran out",
            ),
            # (it is handed the words that antt takes, in the folder of the text and its project file)
            (
                "asked-rightly",
                f'{refuses}; test "$*" = "check --no-cache Lib.antt" && test -f antt-project.json',
                0,
                ["admits a nest"],
                "not",
            ),
        ]:
            if name == "killed-namelessly" and 40 not in signal.valid_signals():
                print(
                    f"{HERE}: the case {name} is left out: this system has no signal 40"
                )
                continue
            made[name] = stand_in(d, name, body)
            # (only never-ends tests the time limit; a stand-in that a signal kills may wait for a core dump handler)
            got, said = verdict(
                made[name], 2_000, seconds=1 if name == "never-ends" else SECONDS
            )
            if (
                got != want
                or any(w not in said for w in words)
                or never in said.replace(d, "")
            ):
                wrong.append(
                    f"{name}: exit status {got}, wanted {want}, with {words} and without {never!r}, in: {said}"
                )

        def gets(calls):
            return stand_in(
                d,
                f"gets-{calls}",
                f'{refuses}; test "$(wc -c < Lib.antt)" -le {len(text(calls).encode("utf8"))}',
            )

        for calls, admitted, want in [
            (3_400, 2_000, "The edge: it admits 3,400 calls and not 3,500."),
            # (neither end is a multiple of the step, and the middle of the two, rounded down, lies under the lower)
            (110, 110, "The edge: it admits 110 calls and not 200."),
            (199, 110, "The edge: it admits 110 calls and not 200."),
            (200, 110, "The edge: it admits 200 calls and not 220."),
        ]:
            said = edge(gets(calls), admitted, seconds=1, step=100)
            if said != want:
                wrong.append(
                    f"the edge of a stand-in that gets {calls:,} calls deep, from {admitted:,}: {said}"
                )
        said = edge(made["admits"], 2_000, seconds=1, step=100)
        if "4,000 too" not in said:
            wrong.append(f"the edge of a stand-in that has none: {said}")

        # the tool as it is called
        for args, want, word, never in [
            ([made["admits"], "2000"], 0, "admits a nest of 2,000", "edge"),
            ([made["admits"], "2000", "--edge"], 0, "4,000 too", "not admit"),
            (
                [made["out-of-stack"], "2000", "--edge"],
                1,
                "It ran out of stack.",
                "edge",
            ),
            ([made["broken"], "2000"], 3, "That is not the stack", "edge"),
            ([made["admits"]], 0, f"admits a nest of {FLOOR:,}", "edge"),
            (
                ["--text", "3", os.path.join(d, "by-hand")],
                0,
                "check --no-cache Lib.antt",
                "admits",
            ),
            ([], 2, "", "admits"),
            ([d], 2, "", "admits"),
            ([made["admits"], "²"], 2, "", "admits"),
            ([made["admits"], str(SHALLOW)], 2, "", "admits"),
            (["--edge"], 2, "", "admits"),
            (["--text", "3"], 2, "", "admits"),
        ]:
            run = subprocess.run(
                [sys.executable, os.path.abspath(__file__), *args],
                capture_output=True,
                encoding="utf8",
            )
            if (
                run.returncode != want
                or word not in run.stdout
                or never in run.stdout.replace(d, "")
            ):
                wrong.append(
                    f"called with {args}: exit status {run.returncode}, wanted {want}, with {word!r} and without {never!r}, in: {run.stdout}"
                )
        by_hand = os.path.join(d, "by-hand")
        if sorted(os.listdir(by_hand)) != ["Lib.antt", "antt-project.json"] or open(
            os.path.join(by_hand, "Lib.antt"), encoding="utf8"
        ).read() != text(3):
            wrong.append(f"--text 3 FOLDER wrote otherwise: {os.listdir(by_hand)}")
    if "f (suc n) = λ x. f n (f n (f n x))\n" not in text(3):
        wrong.append(f"the nest 3 calls deep is written otherwise: {text(3)!r}")
    if (
        f"({FLOOR} if not given)" not in __doc__
        or f"holds {FLOOR:,} levels" not in __doc__
    ):
        wrong.append(f"the comment at the top speaks of another floor than {FLOOR:,}")
    return wrong


def main():
    args = sys.argv[1:]
    if args == ["--cases"]:
        wrong = cases()
        print("\n".join(wrong) if wrong else f"{HERE}: its own cases pass")
        return 1 if wrong else 0
    number = lambda a: a.isascii() and a.isdigit()
    if len(args) == 3 and args[0] == "--text" and number(args[1]) and int(args[1]) > 0:
        try:
            os.makedirs(args[2], exist_ok=True)
            write(args[2], text(int(args[1])))
        except OSError as e:
            print(f"{args[2]} could not be written: {e}", file=sys.stderr)
            return 2
        print(f"cd {args[2]} && PROGRAM check --no-cache Lib.antt")
        return 0
    with_edge = "--edge" in args
    args = [a for a in args if a != "--edge"]
    depth = args[1] if len(args) == 2 else str(FLOOR)
    if len(args) not in (1, 2) or args[0].startswith("-") or not number(depth):
        print(__doc__, file=sys.stderr)
        return 2
    if int(depth) <= SHALLOW:
        print(
            f"DEPTH is to be more than {SHALLOW}, the depth of the controls",
            file=sys.stderr,
        )
        return 2
    # (the file itself: a link to "the current build" may move while this runs)
    program = os.path.realpath(args[0])
    if not (os.path.isfile(program) and os.access(program, os.X_OK)):
        print(f"{args[0]} is no program that can be run", file=sys.stderr)
        return 2
    try:
        got, said = verdict(program, int(depth))
        print(said)
        if got == 0 and with_edge:
            print(edge(program, int(depth)))
    except OSError as e:
        print(f"{args[0]} could not be run: {e}", file=sys.stderr)
        return 2
    return got


if __name__ == "__main__":
    sys.exit(main())
