#!/usr/bin/env python3
"""Run rattle/bootstrap.sh: half of it with no compiler given, or all of it with one.

The whole takes up to five and a half hours on a free runner, and no job may
take six. So bootstrap.yml has two jobs, cut before stage 2. Both halves are made
from the lines of bootstrap.sh, so they cannot fall behind it. If it no longer
has the lines at which it is cut, this fails and says which one is missing.

Given a compiler, the script takes a job of its own. `given` runs it as it is, with
the compiler at rattle/build/rattle, which it replaces when all has gone well.

It prints what the script prints. In the job's summary it says how long each
stage took. If the script fails, or takes more than MINUTES, it says at which
stage, with the last lines, there and in an annotation.

Usage: bootstrap_half.py first|second|given [MINUTES [FOLDER]]
FOLDER is a checkout of the sources, by default this one.
"""
import os
import re
import signal
import subprocess
import sys
import threading
import time
from collections import deque
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT, COMPILER = "rattle/bootstrap.sh", "rattle/build/rattle"
START, CLEAR, CUT = 'echo "Stage 0"', "rm -rf build/stage{1..5}", 'echo "Stage 2"'
STAGE = re.compile(r"Stage (\d+)")


def halves(text):
    """The script up to stage 1, and its setup with the stages from 2 on.

    The second half keeps what the first has built, so it leaves out the line
    that clears the stages' folders.
    """
    lines = text.splitlines()
    for line in (START, CLEAR, CUT):
        if lines.count(line) != 1:
            raise ValueError(f"rattle/bootstrap.sh has no line of its own, or several, that say: {line}")
    start, clear, cut = map(lines.index, (START, CLEAR, CUT))
    if not clear < start < cut:
        raise ValueError(f"rattle/bootstrap.sh no longer has these lines in this order: {CLEAR}; {START}; {CUT}")
    setup = [line for line in lines[:start] if line != CLEAR]
    return "\n".join(lines[:cut]) + "\n", "\n".join(setup + lines[cut:]) + "\n"


def span(seconds):
    """Seconds as hours and minutes, or as minutes and seconds if they are few."""
    minutes, rest = divmod(round(seconds), 60)
    hours, some = divmod(minutes, 60)
    return f"{hours} h {some} min" if hours else f"{minutes} min {rest} s"


def report(stages, end, problem, last):
    """The summary in Markdown. stages has the name and the start of each."""
    out = ["| Stage | Time |", "|---|---|"]
    for (name, start), (_, after) in zip(stages, [*stages[1:], ("", end)]):
        out.append(f"| {name} | {span(after - start)} |")
    if problem:
        out = [f"**{problem}** Its last lines:", "", "```text", *last, "```", "", *out]
    return "\n".join(out) + "\n"


def escaped(text):
    """Text as GitHub reads it in an annotation."""
    return text.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")


def run(script, limit, name=str(ROOT / SCRIPT), given=()):
    """Runs a script with the arguments in `given`, and gives its status, what went wrong if anything, and the summary."""
    begun, late, last = time.monotonic(), [], deque(maxlen=25)
    stages = [("Setup", begun)]
    # `bash -c TEXT NAME` has NAME for $0, from which the script finds its folder.
    process = subprocess.Popen(["bash", "-c", script, name, *given], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                               text=True, errors="replace", start_new_session=True)

    def stop():
        late.append(True)
        os.killpg(process.pid, signal.SIGKILL)

    timer = threading.Timer(limit, stop)
    timer.daemon = True
    timer.start()
    for line in process.stdout:
        print(line, end="", flush=True)
        line = line.rstrip()
        if STAGE.fullmatch(line):
            stages.append((line, time.monotonic()))
        if line:
            last.append(line[:400])
    status = process.wait()
    timer.cancel()
    end = time.monotonic()
    problem = None
    if status:
        how = "ran out of time" if late else f"stopped with status {status}"
        problem = f"{stages[-1][0]} {how} after {span(end - stages[-1][1])}, {span(end - begun)} into this job."
        if given:
            problem += " If these sources need a newer compiler, start bootstrap.yml by hand, from source."
    return status, problem, report(stages, end, problem, last), list(last)


def main(argv):
    if len(argv) not in (1, 2, 3) or argv[0] not in ("first", "second", "given"):
        sys.exit("\n".join(__doc__.strip().splitlines()[-2:]))
    limit = float(argv[1]) * 60 if argv[1:] else 350 * 60
    root = Path(argv[2]).resolve() if argv[2:] else ROOT
    path, compiler = root / SCRIPT, root / COMPILER
    script, given, failed = path.read_text(), [], "The compiler no longer builds from source"
    try:
        if argv[0] != "given":
            script = halves(script)[argv[0] == "second"]
        elif compiler.is_file():
            given, failed = [str(compiler)], "The last compiler can't build this one"
        else:
            raise ValueError("there is no compiler at rattle/build/rattle. Start bootstrap.yml by hand, from source")
    except ValueError as error:
        print(f"::error title=The bootstrap was not run::{escaped(str(error))}")
        return 1
    status, problem, summary, last = run(script, limit, str(path), given)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as out:
            out.write(summary)
    if problem:
        text = "\n".join([problem, *last[-5:]])
        print(f"::error title={failed}::{escaped(text)}")
    return 1 if status else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
