#!/usr/bin/env python3
"""Write or check REDTEST-CHECKLIST.yaml, the redtest checklist for this repository.

    python3 -B .github/scripts/redtest_checklist.py           # rewrite it
    python3 -B .github/scripts/redtest_checklist.py --check   # exit 1 if it is out of date
    python3 -B .github/scripts/redtest_checklist.py --inventory   # print the file census

The committed file holds only what changes when a module or a check changes:
which modules exist and which checks cover them. It holds no file count,
because a count changes with every added file, and then every two open pull
requests conflict in this one file. The counts are printed by --inventory.

The checklist is generated from the tracked files and from CHECKS below, so it
never drifts from the tree: every tracked file lands in exactly one class, every
module is either covered by a check or listed as a gap, and every check's status
comes from evidence, never from a hand-set green flag. No check has a receipt
recorded yet, so each implemented check reads Not tested until one is.

The schema is skills/redtest/references/checklist-contract.yaml.
"""

import collections
import fnmatch
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT = ROOT / "REDTEST-CHECKLIST.yaml"
COMMAND = "python3 -B .github/scripts/redtest_checklist.py"

# Production modules, by path prefix; the longest prefix wins.
MODULES = {
    "antt-crate-{}": "antt/crates/",  # one module per crate, filled in below
    "antt-kernels": "antt/kernels/",
    "antt-lib": "antt/lib/",
    "antt-mathlib": "antt/mathlib/",
    "antt-port": "antt/port/",
    "rattle-compiler": "rattle/compiler/",
    "rattle-library": "rattle/library/",
    "rattle-logic": "rattle/logic/",
    "rattle-bootstrap": "rattle/bootstrap/",
    "rattle-reference": "rattle/reference/",
    "rattle-examples": "rattle/examples/",
    "rattle-antt": "rattle/antt/",
    "build-manifests": "",  # Cargo.toml and Bazel files outside a module
    "x86-model": "x86-model/",
    "arm64-model": "arm64-model/",
    "ptx-model": "ptx-model/",
    "win-model": "win-model/",
    "stack": "stack/",
}

# The CI automation that decides which runs live and when main is green is
# product behavior, not tooling: a bug in it stalls every contributor's pull
# request (#793). Its files form the ci-automation module.
CI_AUTOMATION = {
    ".github/scripts/ci_queue.py",
    ".github/scripts/automerge_gate.py",
    ".github/scripts/automerge_bot.py",
    ".github/workflows/antt.yml",
    ".github/workflows/pr-closed.yml",
    ".github/workflows/ci-sweep.yml",
    ".github/workflows/automerge.yml",
}

# The checks that run today, one per CI job or step that asserts behavior.
CHECKS = [
    {
        "id": "antt-landing-gate",
        "label": "devloop --landing builds antt and runs every crate's tests and the fixture suites",
        "owners": ["antt-crate-*", "antt-kernels", "antt-lib", "antt-mathlib", "antt-port", "patched-vendored", "build-manifests"],
        "entry": "antt/devloop.sh --landing (CI job: devloop --landing (Linux x86-64))",
        "environment": "linux_host",
        "control": "not yet: no mutation has been run against the landing gate",
    },
    {
        "id": "antt-release-macos",
        "label": "release build on Linux x86-64 and macOS arm64 checks the standard library, twice (cold and cached)",
        "owners": ["antt-crate-antt", "antt-crate-antt-cli", "rattle-library"],
        "entry": "python3 .github/scripts/antt_std_check.py (CI jobs: release build (Linux x86-64), release build (macOS arm64))",
        "environment": "host",
        "control": "not yet: no mutation has been run against the std check",
    },
    {
        "id": "first-proof-tutorial",
        "label": "the first-proof tutorial shows what antt really prints",
        "owners": ["antt-crate-antt-cli"],
        "entry": "python3 .github/scripts/first_proof.py (CI jobs: release build (Linux x86-64), release build (macOS arm64))",
        "environment": "host",
        "control": "not yet",
    },
    {
        "id": "ui-library",
        "label": "the stack libraries' own tests (ui, ui-state, http, json, server, notes)",
        "owners": ["stack"],
        "entry": "stack/test.sh (CI job: stack library tests)",
        "environment": "host",
        "control": "automatic: stack/controls.py plants each bug in a copy of stack/ and requires exactly its named test to fail (CI job: stack library tests)",
    },
    {
        "id": "stack-cloud",
        "label": "the notes container builds, runs read-only as nobody, answers its API, stays under 5 MB",
        "owners": ["stack"],
        "entry": "stack/cloud/smoke.sh (CI workflow: stack cloud, Linux x86-64 and arm64)",
        "environment": "linux_host",
        "control": "by hand: an image built without its USER line fails with 'the image does not run as nobody'",
    },
    {
        "id": "ci-queue",
        "label": "the CI queue: closed pull requests' runs are stopped, main's runs are never cut short, the merge bot reads main's colour from runs that tested something",
        "owners": ["ci-automation"],
        "entry": "python3 -B -m unittest test_ci_queue test_pr_closed test_automerge_gate (CI job: repo checks)",
        "environment": "host",
        "control": "automatic: .github/scripts/ci_controls.py plants each bug in a copy of .github/ and requires exactly its named tests to fail (CI job: repo checks)",
    },
    {
        "id": "repo-checks",
        "label": "workflows lint clean, every path checks out on Windows, FORK-CHANGES lists every upstream edit",
        "owners": [],
        "entry": "CI job: repo checks",
        "environment": "linux_host",
        "control": "not yet",
    },
    {
        "id": "rattle-names",
        "label": "every link, mounted folder, Bazel label and module that Rattle's build files name is in the tree; it compiles and proves nothing",
        "owners": ["rattle-compiler", "rattle-library", "rattle-logic", "rattle-bootstrap", "rattle-reference", "rattle-examples",
                   "rattle-antt", "x86-model", "build-manifests"],
        "entry": "python3 -B .github/scripts/rattle_refs.py (CI job: repo checks)",
        "environment": "host",
        "control": "automatic: test_rattle_refs.py plants a wrong name in a small tree for each module and requires it to be named; .github/scripts/ci_controls.py plants bugs in the check itself (CI job: repo checks)",
    },
    {
        "id": "rattle-bootstrap-weekly",
        "label": "the compiler builds itself from source, once a week and never on a pull request",
        "owners": ["rattle-compiler", "rattle-bootstrap", "rattle-logic"],
        "entry": ".github/workflows/bootstrap.yml (CI workflow: weekly, Linux x86-64)",
        "environment": "linux_host",
        "control": "not yet: no mutation has been run against the weekly build",
    },
    {
        "id": "reference-types-copy",
        "label": "the reference semantics' copy of the compiler's types is up to date; its rules are not run",
        "owners": ["rattle-reference"],
        "entry": "rattle/reference/mounts/generate.sh --check (CI job: repo checks)",
        "environment": "host",
        "control": "automatic: test_reference_mounts.py adds a parser case without its copy and requires --check to refuse it (CI job: repo checks)",
    },
    {
        "id": "x86-run-host-tests",
        "label": "x86-run's C code: timers after a fork, races in confine, the timers table, socket addresses; not the Lean or AnTT model",
        "owners": ["x86-model"],
        "entry": ".github/workflows/x86-run.yml (CI workflow: x86-run, when those files change)",
        "environment": "linux_host",
        "control": "automatic for the fork test alone: the same test without the reset must fail (CI workflow: x86-run)",
    },
    {
        "id": "lean-models",
        "label": "the Lean models of ARM64, PTX and Windows build with their proofs and tests; not their AnTT copies",
        "owners": ["arm64-model", "ptx-model", "win-model"],
        "entry": "python3 -B .github/scripts/model_checks.py (CI workflow: models, when a model changes)",
        "environment": "linux_host",
        "control": "automatic: model_checks.py plants one wrong rule in each model and requires its build to fail in another file; win-model's plant.py changes recorded traces in 15 ways",
    },
    {
        "id": "processor-models-on-hardware",
        "label": "the Lean models of x86-64 and ARM64 allow what a real processor does, for the instructions and states that the comparison runs; not their AnTT copies",
        "owners": ["arm64-model", "x86-model"],
        "entry": "python3 -B .github/scripts/model_hardware.py x86, and arm64 (CI workflow: model-hardware, when a model or the comparison changes)",
        "environment": "linux_host",
        "control": "automatic: model_hardware.py plants one wrong rule in each model and requires the comparison to find it",
    },
    {
        "id": "windows-model-functions",
        "label": "the Windows model has every function that the compiler lets a program call, or says why not, and its Lean and AnTT tables agree",
        "owners": ["win-model"],
        "entry": "python3 -B win-model/win-user/docs/check_lists.py (CI job: repo checks)",
        "environment": "host",
        "control": "not yet",
    },
]

TEST_PART = re.compile(r"(^|/)(tests?|fixtures|testdata|test-data)(/|$)")
TEST_NAME = re.compile(r"(^|/)(test_[^/]*\.py|[^/]*_test\.(py|rs|go)|[^/]*\.test\.[jt]s|tests\.rs)$")
DOC_NAME = re.compile(r"(\.md|\.txt|\.rst|\.adoc|(^|/)(LICENSE|NOTICE|MAINTAINERS)[^/]*)$")
TOOLING = re.compile(
    r"^(\.github/|skills/|site/|rfcs/|\.gitignore$|[A-Z-]+\.yaml$)"
    r"|(^|/)(tools|bench|editors|bazel|docs)/"
    r"|(^|/)(devloop\.sh|bootstrap\.sh|Cargo\.lock|MODULE\.bazel\.lock|rust-toolchain\.toml|rustfmt\.toml"
    r"|\.bazelrc|\.bazelversion|\.gitignore)$"
)


def tracked():
    out = subprocess.run(
        ["git", "-C", str(ROOT), "ls-files", "-z"], check=True, capture_output=True
    ).stdout
    return sorted(p.decode() for p in out.split(b"\0") if p)


def patched():
    """Paths FORK-CHANGES.yaml and the files of fork-changes/ say we edit; a patched vendored file is ours."""
    lists = [ROOT / "FORK-CHANGES.yaml", *sorted((ROOT / "fork-changes").glob("*.yaml"))]
    return [path for one in lists for path in re.findall(r'^  - \{"path": "([^"]+)"', one.read_text(), re.M)]


PATCHED = patched()


def is_patched(path):
    return any(fnmatch.fnmatchcase(path, pattern) for pattern in PATCHED)


def classify(path):
    """Exactly one class per tracked file; the order of the tests is the precedence."""
    if ("/third_party/" in path or path.startswith("third_party/")) and not is_patched(path):
        return "vendored"
    if TEST_PART.search(path) or TEST_NAME.search(path):
        return "test"
    if path == OUT.name:
        return "tooling"
    if path in CI_AUTOMATION:
        return "production"
    if TOOLING.search(path):
        return "tooling"
    if DOC_NAME.search(path):
        return "docs"
    return "production"


def module_of(path):
    if "/third_party/" in path:
        return "patched-vendored"
    if path.startswith("antt/crates/"):
        return "antt-crate-" + path.split("/")[2]
    if path in CI_AUTOMATION:
        return "ci-automation"
    best = None
    for name, prefix in MODULES.items():
        if "{}" not in name and prefix and path.startswith(prefix):
            if best is None or len(prefix) > len(MODULES[best]):
                best = name
    return best or "build-manifests"


def harness_of(path):
    if path.endswith(".rs"):
        return "rust (cargo test / rustc --test)"
    if path.endswith(".py"):
        return "python (unittest and self-tests)"
    if path.endswith((".ts", ".js", ".mjs")):
        return "javascript (bun test)"
    if path.endswith(".rt"):
        return "rattle system tests (.rt with expected .txt)"
    if path.endswith(".antt"):
        return "antt fixtures (.antt)"
    return "data and expected outputs"


RUST_TEST = re.compile(rb"#\[(?:test|tokio::test)\]")


def rust_test_count(paths):
    n = 0
    for p in paths:
        if p.endswith(".rs"):
            try:
                n += len(RUST_TEST.findall((ROOT / p).read_bytes()))
            except OSError:
                pass
    return n


def q(text):
    return '"' + str(text).replace("\\", "\\\\").replace('"', '\\"') + '"'


def owners_match(pattern, module):
    return module == pattern or (pattern.endswith("*") and module.startswith(pattern[:-1]))


def census(files=None):
    """(class counts, production files by module, test files by harness)."""
    files = tracked() if files is None else files
    classes = collections.Counter()
    prod = collections.defaultdict(list)
    tests = collections.defaultdict(list)
    for p in files:
        c = classify(p)
        classes[c] += 1
        if c == "production":
            prod[module_of(p)].append(p)
        elif c == "test":
            tests[harness_of(p)].append(p)
    return files, classes, prod, tests


def inventory():
    """The census, counted now from the tree; never committed (see the module text)."""
    files, classes, prod, tests = census()
    rust_prod = [p for ps in prod.values() for p in ps if p.endswith(".rs")]
    lines = ["inventory:", "  discovery: git ls-files", "  tracked_files: %d" % len(files), "  classes:"]
    for c in ("production", "test", "vendored", "tooling", "docs"):
        lines.append("    %s: %d" % (c, classes[c]))
    lines += ["test_inventory:", "  harnesses:"]
    for h in sorted(tests):
        lines.append("    - harness: " + q(h))
        lines.append("      files: %d" % len(tests[h]))
    lines.append("  rust_test_functions_in_production_files: %d" % rust_test_count(rust_prod))
    lines.append("modules:")
    for m in sorted(prod):
        lines.append("  - id: " + m)
        lines.append("    production_files: %d" % len(prod[m]))
    return "\n".join(lines) + "\n"


def uncovered(modules):
    """The modules that no check names."""
    return sorted(m for m in modules if not any(owners_match(o, m) for c in CHECKS for o in c["owners"]))


def render(files=None):
    _, _, prod, tests = census(files)

    covered = collections.defaultdict(list)
    for check in CHECKS:
        for pattern in check["owners"]:
            for m in prod:
                if owners_match(pattern, m):
                    covered[m].append(check["id"])

    lines = [
        "# Generated by " + COMMAND + "; do not edit by hand.",
        "# Regenerate after adding or removing a module or a test harness, or after changing CHECKS in the generator.",
        "# Adding a file to a module that exists changes nothing here: the counts are not committed.",
        "schema: redtest-checklist-v1",
        "project:",
        "  name: openrattleorg/rattle",
        "  scope: AnTT (proof checker), Rattle (compiler, logic, standard library), x86-model, ui",
        "generator:",
        "  path: .github/scripts/redtest_checklist.py",
        "  regenerate: " + q(COMMAND),
        "  check: " + q(COMMAND + " --check"),
        "inventory:",
        "  discovery: git ls-files",
        "  census: " + q(COMMAND + " --inventory"),
        "  classes: [production, test, vendored, tooling, docs]",
        "  exclusions:",
        "    vendored:",
        "      reason: third_party/ trees are upstream copies; each records its producer in its own README or NOTICE",
        "      review_trigger: a FORK-CHANGES.yaml entry names a third_party path; that file is then production (module patched-vendored)",
        "test_inventory:",
        "  note: Harnesses are discovered from paths; files per harness are printed by --inventory; test identities are listed by each runner, not here.",
        "  harnesses:",
    ]
    for h in sorted(tests):
        lines.append("    - harness: " + q(h))
    lines += [
        "  gaps:",
        "    - Test identities are not enumerated per runner yet (cargo test -- --list, bun test, rattle system tests).",
        "modules:",
    ]
    for m in sorted(prod):
        lines.append("  - id: " + m)
        if covered[m]:
            lines.append("    check_ids: [" + ", ".join(sorted(set(covered[m]))) + "]")
        else:
            lines.append("    check_ids: []")
            lines.append("    gaps: [no check covers this module yet]")
    lines.append("checks:")
    for check in CHECKS:
        lines += [
            "  - id: " + check["id"],
            "    labels:",
            "      en: " + q(check["label"]),
            "    production_refs: [" + ", ".join(check["owners"]) + "]",
            "    automatic_entry: " + q(check["entry"]),
            "    implementation: {product: implemented, test: implemented}",
            "    execution: {state: not_run, evidence: null, blocked_reason: null}",
            "    environment: {minimum: %s}" % check["environment"],
            "    negative_control: {required: true, detection: null, note: %s}" % q(check["control"]),
            "    freshness: {state: missing}",
            "    status: Not tested",
        ]
    unmapped = uncovered(prod)
    lines += [
        "summary:",
        "  checks: %d" % len(CHECKS),
        "  status: {pass: 0, fail: 0, not_coded: 0, not_tested: %d, needs_device: 0}" % len(CHECKS),
        "  modules: %d" % len(prod),
        "  modules_without_a_check: %d" % len(unmapped),
        "  unmapped:" if unmapped else "  unmapped: []",
    ] + ["    - " + m for m in unmapped] + [
        "  limits: Mapped is not tested; a module with a check but no current receipt is untested.",
    ]
    return "\n".join(lines) + "\n"


def main(argv):
    if argv[1:] == ["--inventory"]:
        sys.stdout.write(inventory())
        return 0
    text = render()
    if argv[1:] == ["--check"]:
        if not OUT.exists() or OUT.read_text() != text:
            print(
                "::warning file=REDTEST-CHECKLIST.yaml::out of date; run " + COMMAND,
                file=sys.stderr,
            )
            return 1
        print("redtest-checklist: up to date")
        return 0
    if argv[1:]:
        print(__doc__, file=sys.stderr)
        return 2
    OUT.write_text(text)
    print("wrote " + OUT.name)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
