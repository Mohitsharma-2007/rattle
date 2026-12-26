# Filled samples of the project YAML templates

Each file here is the template of the same name in the folder above, filled in
for a made-up project: **notes**, a small web app written in Rattle that saves
notes as files and serves them over HTTP. Read these to see what a filled row
looks like. Then fill your own files from your own repository: none of these
rows is true of your project.

These samples are checked the same way your repository should be. CI runs:

    python3 docs/templates/project-yaml/check_project_yaml.py --root docs/templates/project-yaml/samples

so a sample that drifts from its template fails the build, like your files
would.

## For the agent: how to enforce the templates in your own repository

1. Copy every `*.yaml` from the folder above to your repository root, and copy
   `check_project_yaml.py` next to your other scripts (for example `tools/`).
   `antt check` on the project and `antt init --project-notes` write any missing
   template for you; the script you copy yourself.
2. Fill each file from your repository, using the sample of the same name as a
   guide to the shape of a row. Keep `schema:`, `document:`, `enforced_by:`
   and `row_shapes:` as they are: the checker keys on them.
3. Run the checker in CI, on every pull request and every push to main:

       python3 tools/check_project_yaml.py --templates docs/templates/project-yaml --root .

   It fails when a template has no file at your root, a file's `schema:` or
   `document:` is wrong, a top-level key is missing, a row lacks a field its
   `row_shapes:` entry names, or a root document is missing from
   `DOCUMENTATION.yaml`.
4. Run the same command in a pre-commit or pre-push hook, so a broken file
   never reaches review.
5. Each file's `enforced_by:` names the check that keeps its content true, not
   only its shape (for example a functionality checklist checker, or a
   generator with `--check`). Build that check too, add it to CI, and record
   it in `ENFORCEMENT.yaml`. A rule with no gate is advice, not a rule.
6. When a check fails, fix the file or the code. Never edit a check so that it
   passes, and never delete a template's file to make the checker quiet.
