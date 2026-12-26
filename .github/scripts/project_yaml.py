#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Keep the project YAML templates, their samples and antt's copy of them in step.

1. Keep antt/crates/antt-cli/templates/project-yaml the same as
   docs/templates/project-yaml/*.yaml (with --check, fail if it differs).
2. Check that docs/templates/project-yaml/samples follows every template, with
   the same check_project_yaml.py a project runs on its own root.
"""
import argparse
import importlib.util
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TEMPLATES = ROOT / "docs/templates/project-yaml"
SAMPLES = TEMPLATES / "samples"
CRATE = ROOT / "antt/crates/antt-cli/templates/project-yaml"


def texts(folder):
    """Each *.yaml in folder, its name to its bytes."""
    return {p.name: p.read_bytes() for p in folder.glob("*.yaml")}


def synced(templates=TEMPLATES, crate=CRATE):
    """One line for each way antt's copy differs from the templates folder."""
    if not crate.is_dir():
        return [f"antt's copy is missing at {crate}"]
    theirs, ours = texts(templates), texts(crate)
    problems = []
    for name in sorted(theirs.keys() - ours.keys()):
        problems.append(f"{name}: missing from antt's copy")
    for name in sorted(ours.keys() - theirs.keys()):
        problems.append(f"{name}: in antt's copy, not a template")
    for name in sorted(theirs.keys() & ours.keys()):
        if theirs[name] != ours[name]:
            problems.append(f"{name}: antt's copy differs from the template")
    return problems


def write(templates=TEMPLATES, crate=CRATE):
    """Make antt's copy be the templates folder's files, and no others."""
    crate.mkdir(parents=True, exist_ok=True)
    wanted = {p.name for p in templates.glob("*.yaml")}
    for p in crate.glob("*.yaml"):
        if p.name not in wanted:
            p.unlink()
    for name in sorted(wanted):
        (crate / name).write_bytes((templates / name).read_bytes())


def checker():
    spec = importlib.util.spec_from_file_location("check_project_yaml", TEMPLATES / "check_project_yaml.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--check", action="store_true", help="fail instead of updating antt's copy")
    args = ap.parse_args(argv)
    if not args.check:
        write()
    errors = [f"antt's copy: {e}" for e in synced()]
    errors += [f"samples: {e}" for e in checker().problems(TEMPLATES, SAMPLES)]
    for e in errors:
        print(e, file=sys.stderr)
    if errors:
        return 1
    count = len(list(TEMPLATES.glob("*.yaml")))
    print(f"project-yaml: {count} templates, each with a sample that follows it, and antt's copy matches")
    return 0


if __name__ == "__main__":
    sys.exit(main())
