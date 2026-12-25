#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Builds, proves and runs the programs of the Try it page, and records what was said.

    python3 -B stack/playground/record.py            write recorded.json
    python3 -B stack/playground/record.py --check    fail if recorded.json says anything else
    python3 -B stack/playground/record.py --sources  only: is recorded.json of these sources?

The first two need x86-64 Linux, Bazel and the compiler at rattle/build/rattle;
the crypto-proofs workflow runs the second. Words after -- go to bazel build.
The third needs nothing but Python, and runs with the repository's own checks.

examples.json lists the programs. One that "runs" has to pass its proofs and end
with its status. One that is "refused" has to fail for the reason given there,
so a build that broke for another reason is never recorded as a refusal.
"""
import datetime
import hashlib
import json
import re
import subprocess
import sys
import tempfile
import urllib.parse
from pathlib import Path

HERE = Path(__file__).resolve().parent
COMPILER = HERE.parents[1] / "rattle/build/rattle"
# What the page shows of an example, in this order.
FOLDERS = ("src", "specs", "proofs")
# The colours of a terminal, and Bazel's folder, whose name differs by machine.
COLOUR = re.compile(r"\x1b\[[0-9;]*m")
FOLDER = re.compile(r"/\S*/(?:execroot/_main|sandbox/[\w-]+/\d+/execroot/_main)/")


def sources(here, name):
    """[{path, text}] of an example, as the page shows them."""
    folder = here / "examples" / name
    files = [f for part in FOLDERS for f in sorted((folder / part).rglob("*")) if f.is_file()]
    return [{"path": f.relative_to(folder).as_posix(), "text": f.read_text(encoding="utf-8")} for f in files]


def built_from(here, name):
    """The SHA-256 of all that an example is built from: its files and its build file."""
    files = sources(here, name) + [{"path": "BUILD.bazel", "text": (here / "examples" / name / "BUILD.bazel").read_text(encoding="utf-8")}]
    return hashlib.sha256(json.dumps(files, ensure_ascii=False).encode()).hexdigest()


def said_by(events, label, read):
    """What the build steps of label printed, from Bazel's list of events (one JSON object in each line)."""
    out = []
    for line in events.splitlines():
        event = json.loads(line)
        step = event.get("id", {}).get("actionCompleted", {})
        if step.get("label", "").removeprefix("@@") != label:
            continue
        for stream in ("stdout", "stderr"):
            uri = event.get("action", {}).get(stream, {}).get("uri", "")
            if uri.startswith("file://"):
                out.append(read(urllib.parse.unquote(uri.removeprefix("file://"))))
    return FOLDER.sub("", COLOUR.sub("", "".join(out))).strip()


def bazel(*words):
    return subprocess.run(["bazel", *words], cwd=HERE, stdout=subprocess.PIPE, text=True, encoding="utf-8")


def build(name, options):
    """(whether the example built, what the compiler and antt printed, its program)"""
    label = f"//examples/{name}:{name}"
    with tempfile.TemporaryDirectory(prefix="playground-") as tmp:
        events = Path(tmp) / "events.json"
        done = bazel("build", f"--build_event_json_file={events}", "--build_event_publish_all_actions", *options, label)
        said = said_by(events.read_text(encoding="utf-8"), label,
                       lambda path: Path(path).read_text(encoding="utf-8", errors="replace"))
    return done.returncode == 0, said, Path(bazel("info", "bazel-bin").stdout.strip()) / "examples" / name / name


def judge(example, passed, said):
    """What is wrong with this build of an example, or None when it went as examples.json says."""
    if example["expect"] == "runs":
        return None if passed else f"{example['name']}: the build failed\n{said}"
    if passed:
        return f"{example['name']}: the build passed, and has to be refused"
    if example["because"] not in said:
        return f"{example['name']}: the build failed, but not because {example['because']}\n{said}"
    return None


def record_one(example, options):
    passed, said, program = build(example["name"], options)
    if wrong := judge(example, passed, said):
        raise SystemExit("record.py: " + wrong)
    out = {**example, "files": sources(HERE, example["name"]), "sha256": built_from(HERE, example["name"]), "said": said}
    if passed:
        ran = subprocess.run([str(program)], stdin=subprocess.DEVNULL, capture_output=True, text=True, encoding="utf-8", timeout=60)
        if ran.returncode != example["status"]:
            raise SystemExit(f"record.py: {example['name']} ended with {ran.returncode}, not {example['status']}\n{ran.stderr}")
        out["output"] = ran.stdout
    return out


def stale(here):
    """What recorded.json has that is not of these sources: a list of sentences, empty when all is well."""
    file = here / "recorded.json"
    if not file.exists():
        return ["there is no recorded.json"]
    recorded = {e["name"]: e for e in json.loads(file.read_text(encoding="utf-8"))["examples"]}
    listed = json.loads((here / "examples.json").read_text(encoding="utf-8"))
    out = []
    if list(recorded) != [e["name"] for e in listed]:
        out.append("recorded.json and examples.json list different examples")
    for example in listed:
        have = recorded.get(example["name"], {})
        if any(have.get(key) != value for key, value in example.items()):
            out.append(f"{example['name']}: examples.json says something else than its recording")
        if have.get("files") != sources(here, example["name"]) or have.get("sha256") != built_from(here, example["name"]):
            out.append(f"{example['name']}: its sources changed after its output was recorded")
    return out


def main(argv):
    options = argv[argv.index("--") + 1:] if "--" in argv else []
    words = argv[:argv.index("--")] if "--" in argv else argv
    if words not in ([], ["--check"], ["--sources"]):
        print(__doc__, file=sys.stderr)
        return 2
    if words == ["--sources"]:
        wrong = stale(HERE)
        print("\n".join(wrong) or "recorded.json is of these sources")
        return 1 if wrong else 0
    listed = json.loads((HERE / "examples.json").read_text(encoding="utf-8"))
    new = {
        "date": datetime.datetime.now(datetime.timezone.utc).date().isoformat(),
        "compiler": hashlib.sha256(COMPILER.read_bytes()).hexdigest(),
        "examples": [record_one(example, options) for example in listed],
    }
    file = HERE / "recorded.json"
    text = json.dumps(new, ensure_ascii=False, indent=2) + "\n"
    if words == []:
        file.write_text(text, encoding="utf-8")
        print(f"wrote {file}")
        return 0
    # The day and the compiler say when it was recorded; only what was said has to hold today.
    if file.exists() and json.loads(file.read_text(encoding="utf-8"))["examples"] == new["examples"]:
        print("recorded.json holds what the compiler, antt and the programs say today")
        return 0
    print("recorded.json does not hold what was said now. If this is right, make it:\n" + text)
    return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
