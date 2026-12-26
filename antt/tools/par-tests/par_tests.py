#!/usr/bin/env python3
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

"""Runs the workspace's test programs side by side instead of one after another.

'cargo test' builds every test program and then runs them in a row. When the workspace had 245, the
241 of them that print their time took 46 minutes so, on a machine whose 76 processors stood mostly idle. All 245,
sixteen at a time, took nine and a half.

    par_tests.py build LIST [--skip PACKAGE:TARGET]... -- SCOPE...       build the programs, write what to run to LIST
    par_tests.py run LIST [--pool N] [--ignored FILE | --without FILE]   run them, N at a time
    par_tests.py --cases                                                 test this tool on stand-ins; builds nothing

SCOPE is what 'cargo test' takes to say which packages: --workspace, or -p NAME.

They are two commands so that devloop.sh can build in the foreground, where a build that fails stops it at once,
and then let the programs run in the background while it goes on with its other steps.

As under cargo: each program runs in its package's folder, with CARGO_MANIFEST_DIR set to it, and its output
follows a line '     Running PATH (PROGRAM)'. Cargo's other variables (CARGO, CARGO_PKG_NAME and so on) are not set:
no test of this workspace reads one when it runs; what env!() reads was fixed when the program was built.
A failed program is told in cargo's words too: 'error: test failed, to rerun pass ...'.
Otherwise than under cargo: every program runs, also after one has failed, and the failed ones are named
together at the end. A program's output is printed when it ends, so the order differs from run to run. The
programs named in slow-first.txt, beside this file, start first, in that order. That list only orders the work.
If it is out of date the run takes longer and says so; nothing is skipped.
Unless told, 16 run at a time, or fewer on a small machine: half as many as it has processors or GiB of free memory.
An assertion that bounds a time or needs free memory may say '[needs a calm machine]' in its message. If a program fails in
such assertions alone, those tests run once more after all programs have ended, one at a time, and that run decides.
Not run here: doc-tests, which are not programs. 'cargo test --doc' runs those.

--skip leaves out one test target (a file under PACKAGE's tests/). One that names no such target is an error:
it would otherwise skip nothing and look as if it had.

--ignored also runs single tests that are marked #[ignore], in a second start of their program. FILE holds, under
a line '[PACKAGE:TARGET]' or '[PACKAGE:LIBRARY (unit tests)]', the whole names of that program's tests, one a line.
A line that starts with '#' is a comment. The program is asked for its ignored tests first. A name that it does not
list is an error: it would otherwise run nothing and look as if it had passed. So is a program that is not in LIST,
and a program with no name under it.
--without checks FILE in the same way and runs none of its tests, so that a run without them still finds a stale name.

Exit status: 0, every program passed, at once or in that second run. 1, at least one failed. 2, nothing can be said: wrong usage, the build
failed, a --skip or a line of FILE names nothing, or there is no program to run.
"""

import concurrent.futures
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import time

HERE = pathlib.Path(__file__).resolve().parent
CALM = "[needs a calm machine]"


def stop(words):
    print("par_tests.py: " + words, file=sys.stderr)
    sys.exit(2)


def choose(artifacts, names, skips):
    """The programs to run, from cargo's JSON messages, and the skips that met none. 'names' maps a manifest's path to its package's name."""
    programs, met = [], set()
    for m in artifacts:
        if (
            m.get("reason") != "compiler-artifact"
            or not m.get("executable")
            or not m.get("profile", {}).get("test")
        ):
            continue
        folder = os.path.dirname(m["manifest_path"])
        package, target = names[m["manifest_path"]], m["target"]
        is_test = "test" in target["kind"]
        key = package + ":" + target["name"]
        if is_test and key in skips:
            met.add(key)
            continue
        shown = os.path.relpath(target["src_path"], folder)
        programs.append(
            {
                "name": key if is_test else key + " (unit tests)",
                "shown": shown if is_test else "unittests " + shown,
                "rerun": "-p %s %s"
                % (
                    package,
                    "--test " + target["name"]
                    if is_test
                    else "--bin " + target["name"]
                    if "bin" in target["kind"]
                    else "--lib",
                ),
                "program": m["executable"],
                "folder": folder,
            }
        )
    unmet = sorted(set(skips) - met)
    return programs, unmet


def build(argv):
    if "--" not in argv or not argv or argv[0].startswith("-"):
        stop("usage: par_tests.py build LIST [--skip PACKAGE:TARGET]... -- SCOPE...")
    cut = argv.index("--")
    out, options, scope = argv[0], argv[1:cut], argv[cut + 1 :]
    if len(options) % 2 or any(o != "--skip" for o in options[::2]) or not scope:
        stop("usage: par_tests.py build LIST [--skip PACKAGE:TARGET]... -- SCOPE...")
    skips = options[1::2]
    meta = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        stdout=subprocess.PIPE,
        text=True,
    )
    if meta.returncode != 0:
        stop("'cargo metadata' failed")
    names = {p["manifest_path"]: p["name"] for p in json.loads(meta.stdout)["packages"]}
    # (the compiler's own messages go to the terminal as always; only the list of what was built is read)
    made = subprocess.run(
        [
            "cargo",
            "test",
            *scope,
            "--no-run",
            "--message-format=json-render-diagnostics",
        ],
        stdout=subprocess.PIPE,
        text=True,
    )
    if made.returncode != 0:
        stop("the test programs did not build: cargo's messages are above")
    programs, unmet = choose(
        [json.loads(l) for l in made.stdout.splitlines() if l.startswith("{")],
        names,
        skips,
    )
    if unmet:
        stop(
            "--skip names no test target that was built (renamed or removed?): "
            + " ".join(unmet)
            + ". In devloop.sh these come from the list LANDING_SKIP at its top: correct it there."
        )
    if not programs:
        stop("cargo built no test program for: " + " ".join(scope))
    pathlib.Path(out).write_text(json.dumps(programs, indent=1))
    print(
        "   %d test programs built%s"
        % (len(programs), ", without " + " ".join(skips) if skips else "")
    )


def slow_first():
    return [
        l.strip()
        for l in (HERE / "slow-first.txt").read_text().splitlines()
        if l.strip() and not l.startswith("#")
    ]


def pool_that_fits():
    def read(file, pattern):
        try:
            return int(re.search(pattern, pathlib.Path(file).read_text())[1])
        except (OSError, TypeError):
            return None

    free = read("/proc/meminfo", r"MemAvailable: +(\d+)")
    free = 1 << 40 if free is None else free << 10
    # (a container may have less than the machine)
    limit = read("/sys/fs/cgroup/memory.max", r"(\d+)")
    if limit:
        free = min(
            free, limit - (read("/sys/fs/cgroup/memory.stat", r"anon (\d+)") or 0)
        )
    ours = getattr(os, "sched_getaffinity", None)
    processors = len(ours(0)) if ours else os.sysconf("SC_NPROCESSORS_ONLN")
    return max(1, min(16, processors // 2, free >> 31))


def second_run(p, status, said):
    """The program with the arguments that run its failed tests again, if all of them need a calm machine."""
    told = dict(re.findall(r"(?ms)^---- (\S+) stdout ----$(.*?)(?=^---- |\Z)", said))
    count = re.findall(r"(?m)^test result: FAILED\. \d+ passed; (\d+) failed;", said)
    if status != 101 or count[-1:] != [str(len(told))]:
        return None
    if any(CALM not in words for words in told.values()):
        return None
    arguments = ["--include-ignored", "--test-threads=1", "--exact", *told]
    return dict(p, arguments=arguments, shown=p["shown"] + ", again", again=list(told))


def run_one(p):
    env = dict(os.environ, CARGO_MANIFEST_DIR=p["folder"])
    start = time.monotonic()
    try:
        done = subprocess.run(
            [p["program"], *p.get("arguments", [])],
            cwd=p["folder"],
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
        )
    except OSError as e:
        return p, 127, "it could not be started: %s\n" % e, 0.0
    return (
        p,
        done.returncode,
        done.stdout.decode("utf8", "replace"),
        time.monotonic() - start,
    )


def sections(path):
    """The tests that the file names under each line '[PROGRAM]'."""
    found, tests = {}, None
    try:
        lines = pathlib.Path(path).read_text().splitlines()
    except OSError as e:
        stop("%s cannot be read: %s" % (path, e))
    for n, line in enumerate(lines, 1):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("[") and line.endswith("]"):
            tests = found.setdefault(line[1:-1], [])
        elif tests is None:
            stop("%s:%d: a test's name stands before any line '[PROGRAM]'" % (path, n))
        else:
            tests.append(line)
    return found


def ignored_tests(programs, path):
    """A second start of each program that the file names, with the arguments that run those tests alone."""
    by_name, starts = {p["name"]: p for p in programs}, []
    for name, tests in sections(path).items():
        p = by_name.get(name)
        if p is None:
            stop(
                "%s names the program '%s', which is not among those to run (renamed or removed?)"
                % (path, name)
            )
        if not tests:
            # (given no name, the program would run every ignored test it has)
            stop("%s names no test under '[%s]'" % (path, name))
        try:
            asked = subprocess.run(
                [p["program"], "--list", "--ignored", "--format", "terse"],
                cwd=p["folder"],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                text=True,
            )
        except OSError as e:
            stop("%s could not be asked for its tests: %s" % (name, e))
        if asked.returncode != 0:
            stop(
                "'%s' ended with status %d when asked for its tests with --list; its messages are above"
                % (name, asked.returncode)
            )
        has = {
            l[: -len(": test")]
            for l in asked.stdout.splitlines()
            if l.endswith(": test")
        }
        gone = [t for t in tests if t not in has]
        if gone:
            stop(
                "%s names tests that '%s' does not list as ignored (renamed, removed, or without #[ignore]?): %s"
                % (path, name, " ".join(gone))
            )
        # (With --exact a name is matched whole, so it cannot also match a longer name that contains this one.)
        arguments = ["--ignored", "--exact", *tests]
        starts.append(
            dict(
                p,
                name=name + " --ignored",
                shown=p["shown"] + " --ignored",
                tests=len(tests),
                arguments=arguments,
                rerun=" ".join([p["rerun"], "--", *arguments]),
            )
        )
    return starts


def run(argv):
    usage = "usage: par_tests.py run LIST [--pool N] [--ignored FILE | --without FILE]"
    if not argv or argv[0].startswith("-") or len(argv) % 2 == 0:
        stop(usage)
    options = dict(zip(argv[1::2], argv[2::2], strict=False))
    if (
        set(options) - {"--pool", "--ignored", "--without"}
        or {"--ignored", "--without"} <= set(options)
        or len(options) != len(argv) // 2
        or "" in options.values()
    ):
        stop(usage)
    pool_arg = options.get("--pool", "16")
    if (
        not pool_arg.isascii()
        or not pool_arg.isdigit()
        or int(pool_arg) < 1
    ):
        stop(usage)
    pool = int(options.get("--pool") or pool_that_fits())
    try:
        programs = json.loads(pathlib.Path(argv[0]).read_text())
    except (OSError, ValueError) as e:
        stop("%s cannot be read: %s" % (argv[0], e))
    if not programs:
        stop(argv[0] + " names no program")
    names_tests = options.get("--ignored") or options.get("--without")
    ignored = ignored_tests(programs, names_tests) if names_tests else []
    if "--ignored" in options:
        programs += ignored
    listed = slow_first()
    ordered = sorted(
        programs,
        key=lambda p: listed.index(p["name"]) if p["name"] in listed else len(listed),
    )
    began, failed, took, again, passed = time.monotonic(), [], {}, [], []

    def tell(p, status, said):
        print("     Running %s (%s)" % (p["shown"], p["program"]))
        print(said, end="" if said.endswith("\n") else "\n")
        second = None if "again" in p else second_run(p, status, said)
        if second:
            again.append(second)
            print("   (these tests need a calm machine, and run again at the end)")
        elif status != 0:
            failed.append(p["name"])
            # (cargo's own words, which people know and scripts look for)
            print("error: test failed, to rerun pass `%s`" % p["rerun"])
            print(
                "   (it ended with status %d; a negative number is a signal)" % status
            )
        sys.stdout.flush()

    with concurrent.futures.ThreadPoolExecutor(pool) as workers:
        for job in concurrent.futures.as_completed(
            [workers.submit(run_one, p) for p in ordered]
        ):
            p, status, said, seconds = job.result()
            took[p["name"]] = round(seconds, 1)
            tell(p, status, said)
    for p in again:
        _, status, said, _ = run_one(p)
        # (a name that the program does not know would run nothing)
        if "ok. %d passed;" % len(p["again"]) not in said:
            status = status or 1
        tell(p, status, said)
        passed += p["again"] * (status == 0)
    wall = time.monotonic() - began
    longest = sorted(took.items(), key=lambda x: -x[1])
    print(
        "   %d test programs, %d at a time: %.0f s by the clock; their own times add up to %.0f s"
        % (len(programs), pool, wall, sum(took.values()))
    )
    print("   the longest: " + "; ".join("%s %.0f s" % x for x in longest[:5]))
    if names_tests:
        print(
            "   %s the %d ignored test(s) that %s names"
            % (
                "with" if "--ignored" in options else "without",
                sum(p["tests"] for p in ignored),
                names_tests,
            )
        )
    # (only a program that takes a good part of the whole run gains by an early start)
    late = [n for n, s in longest if s > 60 and s > wall / 3 and n not in listed]
    if late:
        print(
            "   tools/par-tests/slow-first.txt is out of date, which cost time and nothing else. These took over a third of the run and are not in it: "
            + " ".join(late)
        )
    if passed:
        print("   failed beside the others, and passed alone: " + " ".join(passed))
    if failed:
        print(
            "TEST PROGRAMS FAILED (%d of %d): %s"
            % (len(failed), len(programs), " ".join(sorted(failed)))
        )
        print(
            "Each one's output stands above, after its line 'Running', and ends with a line 'error: test failed' that says what to give 'cargo test' to run it again."
        )
        sys.exit(1)


def cases():
    """Stand-ins for test programs: shell scripts."""
    wrong = []

    def expect(what, ok):
        if not ok:
            wrong.append(what)

    with tempfile.TemporaryDirectory() as d:

        def stand_in(name, body):
            f = pathlib.Path(d) / name
            f.write_text("#!/bin/sh\n" + body + "\n")
            f.chmod(0o755)
            return {
                "name": "p:" + name,
                "shown": "tests/%s.rs" % name,
                "program": str(f),
                "folder": d,
                "rerun": "-p p --test " + name,
            }

        def outcome(programs, *more):
            lst = pathlib.Path(d) / "list.json"
            lst.write_text(json.dumps(programs))
            r = subprocess.run(
                [sys.executable, __file__, "run", str(lst), *more],
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
            )
            return r.returncode, r.stdout

        ok = stand_in("ok", 'echo "in $(pwd) at $CARGO_MANIFEST_DIR"')
        bad = stand_in("bad", "echo broken; exit 101")
        killed = stand_in("killed", "kill -9 $$")
        after = stand_in("after", "sleep 0.3; echo ran-after-the-failure")
        s, o = outcome([ok])
        expect("one passing program: status 0", s == 0)
        expect(
            "it runs in its package's folder, which CARGO_MANIFEST_DIR names",
            "in %s at %s" % (os.path.realpath(d), d) in o,
        )
        expect("its output follows a line 'Running'", "     Running tests/ok.rs (" in o)
        s, o = outcome([bad, after, ok], "--pool", "1")
        expect("a failing program: status 1", s == 1)
        expect("it is named at the end", "TEST PROGRAMS FAILED (1 of 3): p:bad" in o)
        expect(
            "it is told in cargo's words, with what runs it again",
            "error: test failed, to rerun pass `-p p --test bad`" in o,
        )
        expect("the others still run", "ran-after-the-failure" in o)
        s, o = outcome([killed, ok])
        expect(
            "a program that a signal ends is a failure",
            s == 1
            and "to rerun pass `-p p --test killed`" in o
            and "it ended with status -9" in o,
        )
        calm, other = "m::a", "m::b"

        def fails(*tests, count=None, second='echo "ok. 1 passed;"; exit 0'):
            told = "".join(
                'echo "---- %s stdout ----"; echo "%s"; ' % (t, CALM * (t == calm))
                for t in tests
            )
            ended = 'echo "test result: FAILED. 0 passed; %d failed;"; exit 101'
            first = told + ended % (count or len(tests))
            return [stand_in("busy", '[ "$1" ] && { %s; }; %s' % (second, first))]

        s, o = outcome(fails(calm))
        expect(
            "a test that needs a calm machine and passes alone: status 0, and it is named",
            s == 0 and "passed alone: " + calm in o and "error:" not in o,
        )
        for what, programs in (
            ("fails alone too", fails(calm, second="exit 101")),
            ("is not found again", fails(calm, second='echo "ok. 0 passed;"; exit 0')),
            ("fails beside another", fails(calm, other)),
            ("fails beside one that is not told", fails(calm, count=2)),
        ):
            s, o = outcome(programs)
            expect("such a test " + what + ": status 1", s == 1 and "error:" in o)
        s, o = outcome([])
        expect("an empty list: status 2", s == 2)
        s, o = outcome([ok], "--pool", "0")
        expect("a pool of none: status 2", s == 2)
        some = stand_in(
            "some",
            'if [ "$1 $2" = "--list --ignored" ]; then echo "m::a: test"; echo "m::ab: test"; echo "m::b: bench"; '
            'elif [ "$3" = m::ab ]; then exit 101; else echo "given: $*"; fi',
        )
        names_tests = pathlib.Path(d) / "ignored.txt"

        plain = stand_in("plain", 'echo "plain is given: $*"')

        def ignored(text):
            names_tests.write_text(text)
            return outcome([some, plain], "--ignored", str(names_tests))

        s, o = ignored("# why\n[p:some]\nm::a\n")
        expect(
            "--ignored hands the program the names, each taken whole",
            s == 0 and "given: --ignored --exact m::a\n" in o,
        )
        expect(
            "the program also runs as it does without the option",
            re.search("^given: $", o, re.MULTILINE),
        )
        expect("it says how many ran", "   with the 1 ignored test(s) that" in o)
        expect(
            "a program that the file does not name is given nothing",
            "plain is given: \n" in o,
        )
        s, o = ignored("[p:some]\nm::ab\n")
        expect(
            "an ignored test that fails fails the run, told with what runs it again",
            s == 1
            and "TEST PROGRAMS FAILED (1 of 3): p:some --ignored" in o
            and "-p p --test some -- --ignored --exact m::ab" in o,
        )
        expect(
            "a program with no name under it: status 2", ignored("[p:some]\n")[0] == 2
        )
        expect(
            "--ignored with a test that the program does not list: status 2",
            ignored("[p:some]\nm::c\n")[0] == 2,
        )
        expect(
            "what is listed as something other than a test is none",
            ignored("[p:some]\nm::b\n")[0] == 2,
        )
        expect(
            "--ignored with a program that is not in the list: status 2",
            ignored("[p:gone]\nm::a\n")[0] == 2,
        )
        expect("a name before any program: status 2", ignored("m::a\n")[0] == 2)
        expect(
            "--ignored and no file: status 2",
            outcome([ok], "--ignored")[0] == 2
            and outcome([ok], "--ignored", str(names_tests) + "-not-there")[0] == 2,
        )
        for flag in ("--ignored", "--without"):
            s, o = outcome([ok], flag, "")
            expect(
                flag + " with an empty path stops before running tests",
                s == 2 and "Running " not in o,
            )
        names_tests.write_text("[p:unwell]\nm::a\n")
        s, o = outcome(
            [stand_in("unwell", 'echo "m::a: test"; exit 3')],
            "--ignored",
            str(names_tests),
        )
        expect(
            "a program that fails when asked for its tests: status 2, told as that",
            s == 2 and "ended with status 3 when asked" in o,
        )
        names_tests.write_text("[p:some]\nm::a\n")
        s, o = outcome([some], "--pool", "2", "--ignored", str(names_tests))
        expect(
            "--pool and --ignored go together",
            s == 0 and "given: --ignored --exact m::a\n" in o,
        )
        s, o = outcome([some], "--without", str(names_tests))
        expect(
            "--without starts the program once, with no names, and says so",
            s == 0
            and "--exact" not in o
            and "   1 test programs" in o
            and "without the 1 ignored test(s) that" in o,
        )
        expect(
            "--ignored and --without together: status 2",
            outcome(
                [some], "--ignored", str(names_tests), "--without", str(names_tests)
            )[0]
            == 2,
        )
        names_tests.write_text("[p:some]\nm::c\n")
        expect(
            "--without with a test that the program does not list: status 2",
            outcome([some], "--without", str(names_tests))[0] == 2,
        )
        expect(
            "an option given twice: status 2",
            outcome([ok], "--pool", "2", "--pool", "3")[0] == 2,
        )
        s, o = outcome([ok], "--pool", "²")
        expect(
            "a non-ASCII digit for --pool: status 2 without traceback",
            s == 2 and "usage:" in o and "Traceback" not in o,
        )
        missing_list = subprocess.run(
            [sys.executable, __file__, "run", "--help"],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
        )
        expect(
            "run with a flag in place of LIST: status 2 with usage",
            missing_list.returncode == 2 and "usage:" in missing_list.stdout,
        )
        gone = dict(ok, program=str(pathlib.Path(d) / "not-there"))
        s, o = outcome([gone, ok])
        expect(
            "a program that is not there is a failure, told in words",
            s == 1 and "it could not be started" in o and "Traceback" not in o,
        )

    art = lambda pkg, name, kind, test=True, exe="/x": {
        "reason": "compiler-artifact",
        "executable": exe,
        "profile": {"test": test},
        "manifest_path": "/w/%s/Cargo.toml" % pkg,
        "target": {
            "name": name,
            "kind": [kind],
            "src_path": "/w/%s/%s"
            % (pkg, "tests/%s.rs" % name if kind == "test" else "src/lib.rs"),
        },
    }
    names = {"/w/a/Cargo.toml": "a", "/w/b/Cargo.toml": "b"}
    arts = [
        art("a", "a", "lib"),
        art("a", "slow", "test"),
        art("b", "slow", "test"),
        art("a", "a", "bin", test=False),
        art("a", "dep", "lib", exe=None),
        {"reason": "build-finished"},
    ]
    got, unmet = choose(arts, names, ["a:slow"])
    expect(
        "--skip leaves out that package's target alone",
        [p["name"] for p in got] == ["a:a (unit tests)", "b:slow"] and not unmet,
    )
    expect(
        "unit tests are shown as cargo shows them",
        got[0]["shown"] == "unittests src/lib.rs"
        and got[1]["shown"] == "tests/slow.rs",
    )
    expect(
        "each says what runs it again",
        [p["rerun"] for p in got] == ["-p a --lib", "-p b --test slow"]
        and choose([art("a", "tool", "bin")], names, [])[0][0]["rerun"]
        == "-p a --bin tool",
    )
    expect(
        "--skip that names nothing is reported",
        choose(arts, names, ["a:gone"])[1] == ["a:gone"],
    )
    expect(
        "--skip does not take unit tests", choose(arts, names, ["a:a"])[1] == ["a:a"]
    )
    expect(
        "slow-first.txt names each program once",
        len(slow_first()) == len(set(slow_first())) and slow_first(),
    )
    for w in wrong:
        print("par_tests.py --cases: WRONG: " + w)
    print(
        "   par_tests.py: %s"
        % ("%d case(s) wrong" % len(wrong) if wrong else "its own cases pass")
    )
    sys.exit(1 if wrong else 0)


if __name__ == "__main__":
    if sys.argv[1:] == ["--cases"]:
        cases()
    elif sys.argv[1:2] == ["build"]:
        build(sys.argv[2:])
    elif sys.argv[1:2] == ["run"]:
        run(sys.argv[2:])
    else:
        stop(
            "usage: par_tests.py build LIST [--skip PACKAGE:TARGET]... -- SCOPE... | run LIST [--pool N] [--ignored FILE | --without FILE] | --cases"
        )
