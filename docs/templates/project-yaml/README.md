# Project YAML templates

Blank copies of the YAML documents a project keeps at its root (`TODO.yaml`,
`MISTAKES.yaml`, `REDTEST-CHECKLIST.yaml`, `ARCHITECTURE.yaml`, `DECISIONS.yaml`
and the rest: one file per `*.yaml` here). They are for **your** project: an
app, library or tool written in Rattle. They are mandatory, all of them:
`antt check` on a project writes each one that is missing, and the checker below
fails when one is missing.

- `samples/` holds each template filled in for a small made-up app, so an
  agent can see what a filled row looks like.
- `check_project_yaml.py` checks a repository's root files against these
  templates. CI runs it on `samples/`, and your CI should run it on your root.
  `samples/README.md` says how.

## For the human

`antt check` on a project writes each of these files that is missing to the root
of your git repository, says which, and never overwrites one you already have.
Commit them, and hand them to your coding agent: you fill nothing in yourself.
To have them before the first check, run `antt init --project-notes` anywhere
inside the repository, or copy this folder's YAML files into the root yourself.

## For the agent

You own these files for your project. Fill them from your own repository, never
from ours: our rows describe the Rattle compiler and proof checker, not your app.

1. Get every file: `antt check` on the project writes the missing ones, and so
   does `antt init --project-notes`. Or copy every `*.yaml` here to your
   repository root. Keep `schema:`, `document:`, `enforced_by:` and
   `row_shapes:` as they are; tools key on them. Use the file of the same name
   in `samples/` as a guide to the shape of each row.
2. Fill `DOCUMENTATION.yaml` first: list every root document you keep.
3. Build `REDTEST-CHECKLIST.yaml` from `git ls-files`. Every tracked file lands
   in exactly one class. Write a small generator with a `--check` mode, commit
   it beside the checklist and run the check in CI, as
   `.github/scripts/redtest_checklist.py` does here. The `skills/redtest`
   skill in this repository is the procedure.
4. List every feature in `FUNCTIONALITY-CHECKLIST.yaml`, Yes or No, next to
   what your reference has. A missing feature is a No row there, never a
   TODO row; copy `.github/scripts/functionality_checklist.py` to check it.
5. Add a `TODO.yaml` row for each piece of open work, with a command that
   succeeds once the work is done.
6. When a bug is fixed, add a `MISTAKES.yaml` lesson and name the test, gate
   or workflow that fails if it comes back. A lesson with no check does not
   stop the next agent. Copy `.github/scripts/mistakes.py` from this
   repository and run it in CI: it fails when a lesson has no guard, when a
   guard file or test is gone, and when a `Mistake: KEY` commit trailer has
   no lesson (`--add-stubs` writes a TODO lesson for you to fill).
7. Record `/optimize` rulings (see `skills/optimize`) in `OPTIMIZE.yaml`,
   one final status each: implemented, kept or rejected.
8. Keep only open items. Delete a TODO row, audit finding or question once it
   is done, and let git history keep the record.
9. Copy `check_project_yaml.py`, run it in CI and in a pre-push hook, and
   build the check each file's `enforced_by:` names (see `samples/README.md`).
10. Tell your user what you filled and what you left open.

Each file opens with comments saying what goes in it. Lines starting with `#`
are guidance; delete them once the file is filled, if you like.
