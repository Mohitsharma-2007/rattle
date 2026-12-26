#!/usr/bin/env python3
"""Negative controls for the CI automation: plant a bug, require its one test to fail.

    python3 -B .github/scripts/ci_controls.py           # run every control
    python3 -B .github/scripts/ci_controls.py --list    # name them

Each control is (file under .github/, exact text, replacement, test module,
the one test that must fail, or a tuple of the tests that must all fail when
one bug breaks a rule several tests guard). The text must occur exactly once, so a control
whose context moved is an error, never a silent pass. The bug is planted in a
copy of .github/ in a temporary folder; the test module runs there, and the
control is caught only when exactly the named tests fail and nothing errors.
Any other result (no failure, another test failing, an import error, a crash)
fails this script. Each bug is a plausible regression, never a raise or a
deleted body.

This is the negative-control harness of the REDTEST-CHECKLIST.yaml check
`ci-queue`; the repo checks job runs it.
"""

import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]

Q = "scripts/ci_queue.py"
G = "scripts/automerge_gate.py"
ANTT = "workflows/antt.yml"
CLOSED = "workflows/pr-closed.yml"
CHECK = "../tools/check.py"
SWEEP = "workflows/ci-sweep.yml"
S = "scripts/ci_slots.py"
N = "scripts/nightly.py"

RC = "scripts/rattle_compiler.py"

CHECKER = "../docs/templates/project-yaml/check_project_yaml.py"

CONTROLS = [
    # A pull request's own upload, named like main's, is taken for the compiler.
    (RC, 'and run.get("head_branch") == "main"', 'and run.get("head_branch")',
     "test_rattle_compiler", "test_only_an_artifact_of_a_run_on_main_of_this_repository_counts"),
    (RC, ' and run.get("head_repository_id") == run.get("repository_id")):', "):",
     "test_rattle_compiler", "test_only_an_artifact_of_a_run_on_main_of_this_repository_counts"),
    # Any bytes that came down are run.
    (RC, "if found != sha256:", "if not found:",
     "test_rattle_compiler", "test_other_bytes_than_the_named_ones_are_refused_before_anything_runs"),
    # A machine with no compiler of its own gets another system's.
    (RC, 'if (row["system"], row["machine"]) == (system, machine):', 'if row["system"] == system:',
     "test_rattle_compiler", "test_a_system_with_no_compiler_is_an_error_and_never_another_compiler"),
    # A row that still waits is asked of every merge.
    (RC, ' for row in data.get("targets", []) if row.get("state") == "required"]', ' for row in data.get("targets", [])]',
     "test_rattle_compiler", ("test_the_matrix_is_the_required_rows", "test_one_row_is_always_required", "test_a_row_that_no_merge_waits_for_has_no_record")),
    # A required row may ask for a runner that no merge should wait for.
    (RC, 'if row.get("runner") not in data.get("merges_wait_for", []):', 'if not row.get("runner"):',
     "test_rattle_compiler", "test_a_required_row_has_a_compiler_and_a_runner_that_merges_wait_for"),
    # A workflow takes a compiler its own way, and nothing says so.
    (RC, "if path not in listed:", "if not found:",
     "test_rattle_compiler", "test_a_workflow_that_takes_a_compiler_by_itself_is_refused"),
    # A compiler that one build made, with nothing to compare it with, is pinned.
    (RC, '!= ["success"]:', '== ["failure"]:',
     "test_rattle_compiler", "test_a_run_that_did_not_compare_its_two_builds_gives_nothing"),
    # A branch's build of bootstrap.yml gives the compiler that everybody uses.
    (RC, ' or run.get("head_branch") != "main"', "",
     "test_rattle_compiler", "test_only_a_run_on_main_of_the_workflow_that_builds_from_source_counts"),
    # Of two artifacts of one name the first is taken.
    (RC, "if len(found) != 1:", "if not found:",
     "test_rattle_compiler", "test_a_run_that_lacks_a_compiler_moves_nothing"),
    # An older run that ends late moves the pin back.
    (RC, "commit]).returncode != 0:", "commit]).returncode == 2:",
     "test_rattle_compiler", "test_the_pin_never_moves_back"),
    # The tests of the pull request run on main, not on the new pin.
    (RC, 'ask("workflow", "run", "antt.yml", "--ref", BRANCH)', 'ask("workflow", "run", "antt.yml", "--ref", "main")',
     "test_rattle_compiler", "test_a_new_compiler_comes_as_a_pull_request_whose_tests_are_started"),
    # A compiler is offered before its two builds are compared.
    ("workflows/bootstrap.yml", "    needs: [same, programs]", "    needs: second",
     "test_rattle_compiler", "test_bootstrap_offers_what_it_built_on_main_and_compared"),
    # A red commit between green ones is passed over, so ten are soon counted.
    (RC, 'elif conclusion in ("failure", "timed_out"):\n            break', 'elif conclusion in ("failure", "timed_out"):\n            continue',
     "test_rattle_compiler", "test_a_failure_ends_the_row_and_a_run_without_the_job_does_not"),
    # The path of a later step counts for a cache step.
    (RC, "(?:(?! *- ) [^", "(?: [^",
     "test_rattle_compiler", "test_the_path_of_the_next_step_is_not_this_step_s"),
    # Any job of the run counts for the Rattle job.
    (RC, "if job.get(\"name\") == JOB.format(name=target)]", "]",
     "test_rattle_compiler", "test_the_record_is_the_job_s_own_on_the_pushes_to_main"),
    # rustc leaves the stack's build while tests are still listed as failing under Rattle.
    ("scripts/rustc_uses.py", "        if left:\n", "        if left < 0:\n",
     "test_rustc_uses", "test_rustc_leaves_the_stack_only_when_nothing_is_listed_as_failing_under_rattle"),
    # Nine green commits are enough.
    ("scripts/rustc_uses.py", 'if passed < rule["green_commits"]:', 'if passed < rule["green_commits"] - 1:',
     "test_rustc_uses", "test_rustc_leaves_the_stack_only_after_ten_green_commits_of_the_rattle_job"),
    # A new file starts rustc and nothing says where it runs.
    ("scripts/rustc_uses.py", "if new[path] and path not in rows:", "if new[path] and not rows:",
     "test_rustc_uses", "test_a_file_that_calls_rustc_has_a_row"),
    # A row stays after its file stopped calling rustc, so the list is longer than the truth.
    ("scripts/rustc_uses.py", "            if not new.get(path):", "            if path not in new:",
     "test_rustc_uses", "test_a_file_with_no_call_left_leaves_the_list"),
    # The list grows.
    ("scripts/rustc_uses.py", "if old_places and now > was:", "if old_places and now > was + 1:",
     "test_rustc_uses", "test_the_list_only_gets_shorter"),
    # The job gets its compiler some other way than the one script.
    (ANTT, 'run: python3 -B .github/scripts/rattle_compiler.py fetch "$RUNNER_TEMP/rattle"', 'run: stack/fetch.sh "$RUNNER_TEMP/rattle"',
     "test_rattle_compiler", "test_the_job_gets_its_compiler_here_and_nowhere_else"),
    # A pull request that moves the pin does not try the new compiler on the stack.
    (ANTT, "|\\.github/rattle-compiler\\.json$)')", ")')",
     "test_stack_scope", "test_a_stack_change_must_build_and_pass_with_rattle_before_it_merges"),
    # Our own reminder mentions the holder, and GitHub lists that under their name: no claim ever lapses.
    ("scripts/stale_claims.py", 'elif kind in ("referenced", "cross-referenced"):', 'elif kind != "commented":',
     "test_stale_claims", "test_being_mentioned_is_no_sign_of_work"),
    # A claim is taken from somebody whose pull request waits for our review.
    ("scripts/stale_claims.py", '                    return None\n', '                    continue\n',
     "test_stale_claims", "test_an_open_pull_request_keeps_the_claim"),
    # An old claim is released in the same hour as its reminder.
    ("scripts/stale_claims.py", " and now - notice >= NOTICE", "",
     "test_stale_claims", "test_an_old_claim_is_reminded_first_and_has_a_day_to_answer"),
    # The first crate that fails ends the run, and nobody hears of the others.
    ("../stack/test.sh", '  failures+=("$1")\n', "  exit 1\n",
     "test_stack_driver", ("test_a_failing_crate_does_not_hide_the_next",
                           "test_what_uses_a_library_that_does_not_build_is_not_built_and_says_why",
                           "test_a_clean_build_that_fails_is_told_too")),
    # What uses a library that is not there is tried, and fails with an error of its own.
    ("../stack/test.sh", '      missing+="$name "\n      continue 2\n', "      continue 2\n",
     "test_stack_driver", "test_what_uses_a_library_that_does_not_build_is_not_built_and_says_why"),
    # The failures are listed, and the run is green all the same.
    ("../stack/test.sh", "\"${failures[@]}\" >&2\n  exit 1\n", "\"${failures[@]}\" >&2\n",
     "test_stack_driver", ("test_a_failing_crate_does_not_hide_the_next",
                           "test_what_uses_a_library_that_does_not_build_is_not_built_and_says_why",
                           "test_a_clean_build_that_fails_is_told_too")),
    # A test program that was killed looks like one whose bug broke the module. (The text is in two parts,
    # because it stands in this file.)
    ("scripts/ci_controls.py", "out.returncode" " < 0", "out.returncode > 128",
     "test_ci_controls", "test_tests_ended_from_outside_give_no_verdict"),
    # A project that comes less far with the new compiler passes for the same.
    ("scripts/outside_projects.py", 'return "better" if new["passed"] > last["passed"] else "worse"', 'return "better" if new["passed"] > last["passed"] else "same"',
     "test_outside_projects", ("test_worse_holds_the_release", "test_somebody_who_looked_lets_this_compiler_go_on_and_no_other")),
    # A release goes on when no outside project ran at all.
    ("scripts/outside_projects.py", 'ran and not held', 'not held',
     "test_outside_projects", "test_when_nothing_ran_the_release_waits"),
    # A look at one compiler lets every later one pass.
    ("scripts/outside_projects.py", 'for line in data["looked_at"] if line["new"] == new}', 'for line in data["looked_at"]}',
     "test_outside_projects", "test_somebody_who_looked_lets_this_compiler_go_on_and_no_other"),
    # A run that left no compiler, or whose compiler is gone, is picked, and nothing can be fetched from it.
    ("scripts/source_build.py", ' if not it["expired"]}', '}',
     "test_source_build.Held", "test_what_is_gone_or_of_another_commit_is_not_there"),
    ("scripts/outside_projects.py", '"artifact": artifact}\n        return None', '"artifact": artifact}\n        return {"run": run["id"]}',
     "test_outside_projects.TheCompilers", ("test_a_run_that_holds_no_compiler_is_passed_over", "test_a_run_that_is_named_and_holds_no_compiler_is_refused")),
    # A fork's pull request gives the compiler that the outside projects are built with.
    ("scripts/outside_projects.py", '            and run["event"] in ("push", *source_build.STARTS)\n', "",
     "test_outside_projects.TheCompilers", "test_a_pull_request_from_a_branch_called_main_does_not_count"),
    # The compiler has another name in the workflow that keeps it than in the one that fetches it.
    ("workflows/last-compiler.yml", "          name: compiler\n", "          name: last\n",
     "test_source_build.Workflow", "test_the_workflows_keep_each_compiler_under_the_name_that_is_looked_for"),
    # The code of outside projects sees the job's environment.
    ("scripts/outside_projects.py", 'USER, "env", "-i", ', 'USER, "env", ',
     "test_outside_projects", "test_their_code_gets_another_user_and_an_empty_environment"),
    # The code of outside projects runs beside a token that can read the repository's runs.
    ("workflows/outside-projects.yml", "    permissions: {}\n", "    permissions:\n      actions: read\n",
     "test_outside_projects", "test_the_job_that_runs_their_code_has_no_right_and_no_secret"),
    # The question whether a change needs every platform crashes, and the builds are skipped with a green gate.
    ("workflows/platforms.yml", "        shell: bash   # with pipefail, so a crash of the question is red\n", "",
     "test_workflow_steps", "test_an_answer_that_goes_through_a_pipe_fails_with_its_program"),
    # Of two equal ids in a list the second goes unseen, or only the lists at the top are read.
    ("scripts/root_yaml.py", "            seen.add(one)", "            seen = {one}",
     "test_root_yaml", "test_an_id_used_twice_with_another_between_is_refused"),
    ("scripts/root_yaml.py", 'yield from lists(inner, f"{where}[{name}]")', "pass",
     "test_root_yaml", "test_an_id_used_twice_deep_in_a_document_is_refused"),
    # A field that is there but empty counts as filled in.
    ("scripts/root_yaml.py", 'row.get(f) in (None, "", [])', "f not in row",
     "test_root_yaml", "test_a_row_with_an_empty_field_is_refused"),
    # A new top-level folder goes without an audit lane.
    ("scripts/root_yaml.py", "sorted(folders - paths)", "sorted(folders - paths - folders)",
     "test_root_yaml", "test_a_folder_in_no_lane_is_refused"),
    # The second of two equal keys wins without a word.
    (CHECKER, "        if key in out:\n", "        if key in out and out[key] is None:\n",
     "test_root_yaml", "test_a_key_written_twice_is_refused"),
    # An apostrophe in plain text opens a quote and swallows the comment, or the lines after it.
    (CHECKER, 'if text[i] in "\\"\'" and (not before or (flow and before in "[{,:")):', 'if text[i] in "\\"\'":',
     "test_root_yaml", "test_an_apostrophe_in_plain_text_opens_no_quote"),
    # The second of two equal keys between braces wins without a word.
    (CHECKER, "            if name in out:\n", "            if name in out and out[name] is None:\n",
     "test_root_yaml", "test_a_key_written_twice_between_braces_is_refused"),
    # Block text at the start of a list row swallows the keys after it, and an id used twice with them.
    (CHECKER, "> indent + owner)", "> indent)",
     "test_root_yaml", "test_block_text_in_a_list_row_ends_at_the_next_key"),
    # A list that never closes counts as a filled-in field.
    (CHECKER, 'if text[0] in "[{" and not _is_closed(text):', 'if text[0] in "[{" and not _is_closed(text) and text[-1] in "]}":',
     "test_root_yaml", "test_brackets_that_do_not_match_are_refused"),
    # A changed row counts as an added one, so a landing keeps the old and the new text of it.
    ("scripts/keep_both.py", "if sides[BASE] is None or sides[BASE]:", "if sides[BASE] is None:",
     "test_keep_both", ("test_an_edit_of_the_same_row_is_left_as_a_conflict", "test_one_edit_among_additions_leaves_all_of_it",
                        "test_a_merge_with_a_changed_row_stays_stopped")),
    # A row that a stacked branch and main both bring stays twice.
    ("scripts/keep_both.py", "[line for line in theirs if line not in ours]", "[line for line in theirs]",
     "test_keep_both", "test_a_row_both_sides_added_stays_once"),
    # A build script's dependency is built into the program too.
    ("scripts/unsafe_owners.py", '= ("dependencies", "build-dependencies", "build_dependencies")', '= ("dependencies",)',
     "test_unsafe_owners", "test_a_build_scripts_dependency_counts"),
    # Only what a package names itself is looked at, so unsafe code two steps beneath the kernel goes unseen.
    ("scripts/unsafe_owners.py", "program = all_used(top, used)", "program = {top, *used[top]}",
     "test_unsafe_owners", "test_a_dependency_of_a_dependency_counts"),
    # A dependency that leads to no package of the tree is passed over, so nobody hears that it went unread.
    ("scripts/unsafe_owners.py", "                    lost.append(name)\n            elif", "                    pass\n            elif",
     "test_unsafe_owners", "test_what_cannot_be_followed_fails"),
    # A control whose bug fills the memory took the CI machine with it, and its log (HTTP/3, 23 Dec 2026).
    ("../stack/controls.py", "int(rss) * 1024 for", "int(rss) for",
     "test_stack_controls", "test_a_program_that_fills_the_memory_is_stopped"),
    ("../stack/controls.py", "os.killpg(process.pid, signal.SIGKILL)", "process.kill()",
     "test_stack_controls", "test_a_program_that_takes_too_long_is_stopped_with_what_it_started"),
    # A planted bug that is built with Rattle rebuilt every library of the stack (7 seconds of each control, 24 Dec 2026).
    # test.sh and rattle.sh make one choice of what to build (stack/reach.sh), so a test of each watches it.
    ("CODEOWNERS", "/stack/test.sh                 @noler-projects @openrattleorg/core-maintainers\n", "",
     "test_trusted_base", "test_what_decides_which_tests_of_the_stack_run_is_trusted"),
    ("CODEOWNERS", "/stack/reach.sh                @noler-projects @openrattleorg/core-maintainers\n", "",
     "test_trusted_base", "test_what_decides_which_tests_of_the_stack_run_is_trusted"),
    ("../stack/reach.sh", 'if [ -z "${STACK_REUSE:-}" ] || [ "$folder" = "${STACK_DIRTY:-}" ]; then', "if true; then",
     "test_stack_controls", ("test_only_the_changed_crate_and_what_uses_it_are_rebuilt",
                             "test_only_the_changed_crate_and_what_the_named_crate_uses_of_it_are_rebuilt",
                             "test_the_links_to_a_clean_build_hold_when_its_path_is_not_absolute",
                             "test_a_library_that_the_clean_build_could_not_build_is_as_it_was_there",
                             "test_a_folder_that_holds_no_clean_build_is_an_error",
                             "test_a_named_crate_that_the_change_cannot_reach_is_an_error_not_a_pass",
                             "test_a_reuse_without_a_changed_folder_is_an_error_for_the_named_crate")),
    ("../stack/reach.sh", 'if [[ $rebuilt == *" $dep "* ]]; then', "if false; then",
     "test_stack_controls", ("test_only_the_changed_crate_and_what_uses_it_are_rebuilt",
                             "test_only_the_changed_crate_and_what_the_named_crate_uses_of_it_are_rebuilt")),
    ("../stack/reach.sh", '  if [[ $want == *" $folder "* ]]; then', "  if false; then",
     "test_stack_controls", ("test_a_named_crate_that_the_change_cannot_reach_is_an_error_not_a_pass",
                             "test_a_reuse_without_a_changed_folder_is_an_error_for_the_named_crate")),
    ("../stack/reach.sh", 'needed+="$name ${deps//,/ } "', 'needed+="$name "',
     "test_stack_controls", ("test_only_the_named_crates_and_what_they_use_are_built",
                             "test_only_the_changed_crate_and_what_uses_it_are_rebuilt",
                             "test_only_the_changed_crate_and_what_the_named_crate_uses_of_it_are_rebuilt")),
    ("../stack/rattle.sh", '[[ $needed != *" $name "* ]]; then continue; fi', "false; then continue; fi",
     "test_stack_controls", ("test_only_the_changed_crate_and_what_the_named_crate_uses_of_it_are_rebuilt",
                             "test_the_links_to_a_clean_build_hold_when_its_path_is_not_absolute",
                             "test_a_library_that_the_clean_build_could_not_build_is_as_it_was_there")),
    ("../stack/rattle.sh", 'selected() { [ -z "${STACK_BUILD_ONLY:-}" ] && {', "selected() { true && {",
     "test_stack_controls", "test_a_clean_build_is_what_the_stand_in_compiler_lets_it_be"),
    ("../stack/rattle.sh", 'cp "$reuse/log/$1.lib"* "$out/log/"', 'cp "$reuse/log/$1.lib" "$out/log/"',
     "test_stack_controls", "test_a_library_that_the_clean_build_could_not_build_is_as_it_was_there"),
    ("../stack/rattle.sh", 'if [ -n "${STACK_BUILD_ONLY:-}" ] && [ -n "${STACK_REUSE:-}" ]; then', "if false; then",
     "test_stack_controls", "test_a_clean_build_and_a_build_from_one_are_not_asked_for_at_once"),
    ("../stack/rattle.sh", '! reuse=$(cd "$STACK_REUSE/lib" 2> /dev/null && cd .. && pwd)', '! reuse=$STACK_REUSE',
     "test_stack_controls", "test_the_links_to_a_clean_build_hold_when_its_path_is_not_absolute"),
    # A script of the stack that wants a program of its own asks test.sh or rattle.sh for it (STACK_PROGRAMS).
    ("../stack/reach.sh", '[[ "$crates${asked_names[*]-} " == *" $name "* ]]; then', "false; then",
     "test_stack_programs", ("test_a_line_that_names_no_program_ends_the_run_before_anything_is_built",
                             "test_a_program_may_have_the_name_of_a_crate_that_the_run_does_not_build")),
    ("../stack/reach.sh", 'if [ -z "${want// /}" ] || [[ $needed == *" $name "* ]]; then\n      crates+', "if true; then\n      crates+",
     "test_stack_programs", "test_a_program_may_have_the_name_of_a_crate_that_the_run_does_not_build"),
    ("../stack/reach.sh", '[[ ! $name =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]] ||', "",
     "test_stack_programs", "test_a_line_that_names_no_program_ends_the_run_before_anything_is_built"),
    ("../stack/reach.sh", 'if [ ! -f "$source" ]; then', "if false; then",
     "test_stack_programs", "test_a_source_that_is_no_file_ends_the_run_before_anything_is_built"),
    ("../stack/test.sh", 'libraries+=(--extern "$name=$out/lib$name.rlib")', 'libraries=(--extern "$name=$out/lib$name.rlib")',
     "test_stack_programs", "test_a_program_is_built_on_every_library_of_the_run_after_them"),
    ("../stack/test.sh", ' ${options[@]+"${options[@]}"} --crate-name', " ${asked_options[i]} --crate-name",
     "test_stack_programs", "test_each_program_gets_its_own_options_and_the_flags_of_the_run"),
    ("../stack/rattle.sh", '  if [ -n "${asked_options[i]}" ]; then', "  if false; then",
     "test_stack_programs", "test_options_are_refused_before_anything_is_built"),
    ("../stack/rattle.sh", '    [[ $want == *" $folder "* ]] && direct+=" $name"', '    direct+=" $name"',
     "test_stack_programs", "test_a_program_is_built_on_the_named_crates_and_what_they_use"),
    ("../stack/rattle.sh", '[ "$(cat "$out/log/$name.asked")" = ok ] || problem', "true || problem",
     "test_stack_programs", "test_a_program_that_does_not_build_is_an_error_of_the_run"),
    ("../stack/programs.py", 'if flags and asked[0].endswith("rattle.sh"):', "if False:",
     "test_stack_programs", "test_flags_of_rustc_are_refused_for_rattle"),
    ("../stack/programs.py", 'compiler = os.environ.get("STACK_COMPILER", "") if compiler is None else compiler',
     'compiler = os.environ.get("STACK_COMPILER", "")',
     "test_stack_programs", "test_the_caller_can_name_the_compiler_whatever_the_variable_says"),
    # A folder that moved goes unseen in each mount of it.
    ("scripts/rattle_refs.py", "if not WRITTEN.search(path) and not tree.has(path):", "if not WRITTEN.search(path) and not path:",
     "test_rattle_refs", ("test_logic_a_mounted_folder_that_moved", "test_reference_a_mount_of_nothing",
                          "test_x86_model_a_mount_that_antt_does_not_have")),
    # A link counts as its own target, so none is ever broken.
    ("scripts/rattle_refs.py", "if link.startswith(FOLDERS) and not tree.has(link):", "if link.startswith(FOLDERS) and link not in tree.files:",
     "test_rattle_refs", ("test_antt_a_link_to_nothing", "test_bootstrap_a_link_to_nothing")),
    # A label of a package that is gone is passed over like one of Bazel's own.
    ("scripts/rattle_refs.py", "if any(p.fullmatch(name) for p in computed.get(folder, ())):",
     "if any(p.fullmatch(name) for p in computed.get(folder, ())) or folder not in packages:",
     "test_rattle_refs", ("test_compiler_a_label_of_a_package_that_is_gone", "test_examples_a_label_of_nothing",
                          "test_manifests_a_label_in_the_top_build_file")),
    # One computed name excuses every label in its package, including ones it could never make.
    ("scripts/rattle_refs.py", "if any(p.fullmatch(name) for p in computed.get(folder, ())):",
     "if folder in computed:",
     "test_rattle_refs", ("test_a_computed_name_does_not_excuse_an_unrelated_label_in_its_package",
                          "test_a_computed_name_does_not_excuse_a_missing_file_in_its_package",
                          "test_only_the_names_the_computed_expression_can_make_are_skipped",
                          "test_a_derived_target_outside_a_computed_pattern_is_refused")),
    # A derived target of a computed name is refused, though its rule makes it.
    ("scripts/rattle_refs.py",
     "                    and (name[:-len(end)] in names or any(p.fullmatch(name[:-len(end)]) for p in patterns))",
     "                    and name[:-len(end)] in names",
     "test_rattle_refs", ("test_a_derived_target_of_a_computed_name_is_skipped",
                          "test_a_derived_target_outside_a_computed_pattern_is_refused")),
    # Only .rt modules are looked up, so the logic and the lemmas can lose a file.
    ("scripts/rattle_refs.py", 'if end not in (".rt", ".antt") or', 'if end not in (".rt",) or',
     "test_rattle_refs", ("test_compiler_a_lemma_module_in_neither_folder", "test_logic_a_module_whose_file_is_gone")),
    # A listener with a name that is dropped lines later goes unseen, as it did in four tests of stack/.
    ("scripts/free_ports.py", "in sorted(numbers.union(dropped_later(text), pair_dropped(text))):",
     "in sorted(numbers.union(pair_dropped(text))):",
     "test_free_ports", ("test_bind_then_drop_on_later_lines_is_refused", "test_a_block_whose_value_is_the_port_is_refused")),
    # So does one that a helper made, as in two tests of stack/.
    ("scripts/free_ports.py", "dropped_later(text), pair_dropped(text))", "dropped_later(text))",
     "test_free_ports", "test_a_listener_from_a_helper_that_is_dropped_is_refused"),
    # A bound kept in a variable goes unseen.
    ("scripts/flaky_tests.py", "if not elapsed and not re.search(", "if not elapsed or not re.search(",
     "test_flaky_tests", "test_a_tight_elapsed_bound_is_refused"),
    # Every function counts as a test, so a helper that several tests call may share its folder.
    ("scripts/flaky_tests.py", 'if line == "#[test]":', 'if line.startswith("#["):',
     "test_flaky_tests", "test_a_helper_with_only_the_process_id_is_refused"),
    # Executables pass up to the huge-file limit, so a 56 MB build output slips in.
    ("scripts/tracked_binaries.py", "if what and size > EXECUTABLE:", "if what and size > LARGEST:",
     "test_tracked_binaries", ("test_a_large_executable_is_refused", "test_a_staged_build_output_fails_and_is_named",
                                "test_one_git_process_reads_every_large_file")),
    # The tracked-binary check leaves the one list of quick checks, so a build output
    # committed with --no-verify lands unnoticed (MISTAKES.yaml build-output-committed).
    ("scripts/tree_checks.py", '    Check("no build output or huge file is tracked", script("tracked_binaries.py")),  # MISTAKES.yaml build-output-committed\n', "",
     "test_tracked_binaries", "test_the_repo_checks_run_it"),
    # ... or leaves the landing, so it reaches main.
    ("../tools/maintainer/land-pr.sh", "python3 -B .github/scripts/tree_checks.py --base origin/main --upstream refs/upstream/main\n", "",
     "test_tracked_binaries", "test_the_landing_runs_it_before_the_push"),
    # Only direct dependents count, so a change two crates down skips controls it can break.
    ("scripts/stack_scope.py", "if folder not in reach and deps & reach:", "if folder not in reach and deps & changed:",
     "test_stack_scope", ("test_a_crate_change_reaches_every_crate_built_on_it", "test_parts_follow_the_number_of_controls",
                          "test_a_control_adds_its_crate_and_a_crate_row_adds_its_dependents",
                          "test_a_browser_test_runs_for_its_crate_and_all_that_it_builds_on")),
    # A new control is not seen as a change, so the pull request that brings it never runs it.
    ("scripts/stack_scope.py", "rows_of(old) ^ rows_of(new)}", "rows_of(old) - rows_of(new)}",
     "test_stack_scope", "test_only_the_crates_of_changed_controls_count"),
    # A file moved out of a crate counts only at its new path, so the old crate's controls are skipped.
    (ANTT, 'files=$(git diff --name-only --no-renames "$BASE" "$tree")', 'files=$(git diff --name-only "$BASE" "$tree")',
     "test_ci_queue", "test_a_file_moved_out_of_a_crate_still_counts_there"),
    (ANTT, 'files=$(git diff --name-only --no-renames "$BASE" HEAD)', 'files=$(git diff --name-only "$BASE" HEAD)',
     "test_ci_queue", "test_a_file_moved_out_of_antt_on_main_still_counts_there"),
    # The code that runs the controls no longer counts, so a runner that catches nothing passes unseen.
    ("scripts/stack_scope.py", "if without_controls(old) != without_controls(new):", "if False:",
     "test_stack_scope", "test_a_change_to_the_runner_beside_a_new_control_runs_everything"),
    # Only a test's own crate counts, so a change to the server never opens the page that the server streams.
    ("scripts/stack_scope.py", "if reach is None or uses & reach]", 'if reach is None or name.split("/")[0] in reach]',
     "test_stack_scope", "test_a_browser_test_runs_for_its_crate_and_all_that_it_builds_on"),
    # Every pull request that only adds a control opens browsers.
    ("scripts/stack_scope.py", '[f for f in files if f != "stack/controls.py"]', "files",
     "test_stack_scope", "test_a_new_control_opens_no_browser"),
    # A test with its own way to find Chrome is never picked, and nothing says so.
    ("scripts/stack_scope.py", '|\\bbrowser\\(\\)", re.M)', '", re.M)',
     "test_stack_scope", ("test_the_browser_tests_are_found_by_what_they_say",
                          "test_no_script_that_speaks_of_chrome_is_overlooked")),
    # A changed runner of the browser tests is not tried out by its own pull request.
    ("scripts/stack_scope.py", ', ".github/scripts/stack_browser.py"}', "}",
     "test_stack_scope", "test_shared_files_and_the_runner_run_everything"),
    (ANTT, "stack_(scope|browser)", "stack_(scope)",
     "test_ci_queue", "test_a_pull_request_opens_a_browser_only_for_the_crates_it_reaches"),
    # Every push to main runs every planted bug again: three machine-hours a merge.
    (ANTT, """          printf '%s\\n' "$files" | python3 -B .github/scripts/stack_scope.py --base "$BASE" >> "$GITHUB_OUTPUT"\n""",
     """          all=; if [ "$EVENT" != pull_request ] && [ "$REF" = main ]; then all=--all; fi\n"""
     """          printf '%s\\n' "$files" | python3 -B .github/scripts/stack_scope.py --base "$BASE" $all >> "$GITHUB_OUTPUT"\n""",
     "test_ci_queue", "test_a_push_to_main_runs_only_its_scope"),
    # The run of a day is judged by its files like any other, so nothing ever runs every planted bug.
    (ANTT, '          if [ "$WHOLE" = true ]; then everything; fi\n', "",
     "test_ci_queue", "test_a_run_asked_to_be_whole_runs_everything"),
    # A run that was not asked to be whole is one too: GitHub writes `false` for the input, which is not empty.
    (ANTT, 'if [ "$WHOLE" = true ]; then everything; fi', 'if [ -n "$WHOLE" ]; then everything; fi',
     "test_ci_queue", "test_a_run_asked_to_be_whole_runs_everything"),
    # The timer starts a run of main like any other, and the scope step never hears that it should be whole.
    ("workflows/main-whole.yml", "gh workflow run antt.yml --ref main -f whole=true", "gh workflow run antt.yml --ref main",
     "test_stack_scope", "test_the_timed_run_is_whole"),
    (ANTT, "          WHOLE: ${{ inputs.whole }}\n", "",
     "test_stack_scope", "test_the_timed_run_is_whole"),
    # The whole run waits in the group of the runs started by hand, and the next of them takes its place.
    (ANTT, " || inputs.whole && format('{0}-whole', github.ref) || github.ref }}", " || github.ref }}",
     "test_stack_scope", "test_the_timed_run_is_whole"),
    # The step reads an output the job never sets, so it is skipped every time and the job stays green.
    (ANTT, "      stack_browser: ${{ steps.diff.outputs.stack_browser }}\n", "",
     "test_stack_scope", "test_antt_yml_feeds_the_stack_job_from_the_scope"),
    # The whole check of a branch skips the browser tests again: the target is there for antt/'s toolchain alone.
    ("workflows/check-branch.yml", "        run: rustup target add wasm32-unknown-unknown\n", "        run: rustup show\n",
     "test_check_branch", "test_the_browser_tests_find_the_browser_target"),
    # The first broken browser test hides the ones after it.
    ("scripts/stack_browser.py", "            bad.append(test)", "            return 1",
     "test_stack_browser", "test_a_failed_test_is_red_and_the_ones_after_it_still_run"),
    # A browser test that breaks for any reason counts as one that caught the planted bug.
    ("scripts/stack_browser.py", "    if reason not in said:", "    if not said:",
     "test_stack_browser", "test_a_failure_for_another_reason_does_not_count_as_caught"),
    # A browser test that cannot fail is reported, but the job stays green.
    ("scripts/stack_browser.py", "return 1 if bad else 0", "return 1 if set(bad) & set(tests) else 0",
     "test_stack_browser", ("test_a_test_that_misses_the_planted_bug_is_red", "test_a_failure_for_another_reason_does_not_count_as_caught",
                            "test_a_planted_bug_that_no_longer_fits_is_red")),
    # A step that --before-ci leaves to CI is gone from CI, so nothing runs it (MISTAKES.yaml tests-that-no-job-runs).
    (ANTT, "        run: python3 -B -m unittest discover -s stack/cargo-rattle/tests\n", "        run: 'true'\n",
     "test_check.SameAsCi", ("test_ci_runs_what_check_runs", "test_every_folder_of_python_tests_in_stack_has_a_step")),
    (ANTT, "          python3 -B .github/scripts/stack_browser.py $TESTS\n", "          echo $TESTS\n",
     "test_check.SameAsCi", ("test_ci_runs_what_check_runs", "test_the_browser_tests_of_ci_run_here")),
    # A failure of a step that is left to CI no longer counts there.
    (ANTT, "        run: python3 -B ../.github/scripts/first_proof.py target/release/antt\n",
     "        run: python3 -B ../.github/scripts/first_proof.py target/release/antt || true\n",
     "test_check.SameAsCi", "test_ci_runs_what_check_runs"),
    # The job that runs them can be red and ci-ok still green.
    (ANTT, "needs: [changes, antt, stack, stack-rattle, repo]", "needs: [changes, antt, stack-rattle, repo]",
     "test_check.SameAsCi", "test_ci_runs_what_check_runs"),
    # --before-ci leaves out a step that no job of CI runs.
    (CHECK, '"--all", "--check"], "antt", cargo)', '"--all", "--check"], "antt", cargo, job="antt")',
     "test_check.SameAsCi", "test_ci_runs_what_check_runs"),
    # --before-ci also skips the merge with main, which CI needs before it can start.
    (CHECK, "if not base or tree.returncode:", "if not base or (tree.returncode and not args.before_ci):",
     "test_check.Report", "test_a_branch_that_conflicts_with_main_gets_no_line"),
    # The line of the lighter run says that the whole check ran.
    (CHECK, "pr_box.receipt(head, args.before_ci, merged)", "pr_box.receipt(head, main=merged)",
     "test_check.Report", "test_before_ci_runs_no_stack_step"),
    # A branch checked merged with main: the line takes over whatever commit it is told,
    # a merge that is not what git makes of the two, or one with a commit that never was main.
    (CHECK, "if len(parents) != 2 or len(others) != 1:", "if len(parents) != 2:",
     "test_check.MergeOf", "test_a_commit_that_is_no_parent_is_refused"),
    (CHECK, "return others[0] if same else None", "return others[0]",
     "test_check.MergeOf", "test_a_merge_that_changes_something_by_itself_is_refused"),
    (CHECK, '"rev-list", "--first-parent", main_ref', '"rev-list", main_ref',
     "test_check.MergeOf", "test_a_merge_with_something_else_than_main_is_refused"),
    # The line names the merge, which exists nowhere but on the runner.
    (CHECK, "(args.merge_of or current)[:12]", 'git("rev-parse", "HEAD").stdout.strip()[:12]',
     "test_check.Report", "test_a_merge_with_main_names_the_branch_and_not_the_merge"),
    # All branches checked from main share one run, and each new one cancels the last.
    ("workflows/check-branch.yml", "  group: check-branch-${{ inputs.branch && format('refs/heads/{0}', inputs.branch) || github.ref }}",
     "  group: check-branch-${{ github.ref }}", "test_check_branch", "test_one_checked_branch_does_not_cancel_another"),
    # The run checks whatever the branch's head is by then, under the name of another commit.
    ("workflows/check-branch.yml", 'if [ "$head" != "$COMMIT" ]; then', 'if [ -z "$head" ]; then',
     "test_check_branch.Merge", "test_only_the_named_head_of_a_branch_is_checked"),
    # A run of the quick checks alone counts as the whole check.
    ("scripts/pr_box.py", '(?!{BEFORE_CI[2:]}\\b)[a-z]', '(?!{BEFORE_CI[2:]}\\b)[A-Z]',
     "test_pr_box", "test_a_run_of_only_a_part_does_not_count"),
    # A true line is sent back for an option of another command in the author's own words after it.
    ("scripts/pr_box.py", '(?![^\\n`]*\\s--', '(?![^\\n]*\\s--',
     "test_pr_box", "test_the_author_may_add_what_else_ran"),
    # A cfg(windows) change no longer counts, so a pull request that can break Windows skips the lane.
    ("scripts/platform_lanes.py", "(windows|unix|target_os", "(unix|target_os",
     "test_platform_lanes", "test_a_changed_line_that_names_a_platform_builds"),
    # A rule with no check slips through: only refs that are listed get looked at.
    ("scripts/floor_docs.py", "        for k in sorted(body - set(enforcement)):\n", "        for k in sorted(set()):\n",
     "test_floor_docs", "test_a_rule_with_no_check_is_refused"),
    # A lesson that only our own reader can read passes.
    ("scripts/mistakes.py", "order_problems(text) + yaml_problems(text)", "order_problems(text)",
     "test_mistakes", "test_text_another_yaml_reader_refuses_is_named"),
    # A Rust file in a new folder passes.
    ("scripts/source_language.py", "        if f.endswith(\".rs\") and not f.startswith(RUST_ROOTS):\n",
     "        if f.endswith(\".rs\") and not f:\n",
     "test_source_language", "test_a_rust_file_in_a_new_place_is_refused"),
    # Cargo may build a crate of the stack.
    ("scripts/source_language.py", "name in (\"Cargo.toml\", \"Cargo.lock\", \"build.rs\"):",
     "name in ():",
     "test_source_language", "test_cargo_never_builds_the_stack"),
    # A new Cargo crate passes.
    ("scripts/source_language.py", "elif name == \"Cargo.toml\" and not",
     "elif not name and not",
     "test_source_language", "test_a_new_cargo_crate_is_refused_and_upstreams_are_not"),
    # The proof checker, which is Rust, is refused.
    ("scripts/source_language.py", "CARGO = (\"antt/\", ",
     "CARGO = (",
     "test_source_language", ("test_a_crate_that_rattle_would_never_build_is_refused", "test_a_module_with_two_files_is_refused", "test_a_new_cargo_crate_is_refused_and_upstreams_are_not", "test_a_rust_file_in_a_new_place_is_refused", "test_a_rust_file_that_only_rustc_reaches_is_refused", "test_cargo_never_builds_the_stack", "test_upstreams_rust_and_the_stack_of_today_pass")),
    # A crate that Rattle never builds passes.
    ("scripts/source_language.py", "if rest in ROOTS and crate not in built:",
     "if rest in ROOTS and not crate:",
     "test_source_language", "test_a_crate_that_rattle_would_never_build_is_refused"),
    # A file that rustc alone builds passes.
    ("scripts/source_language.py", "if f.endswith(\".rs\") and name != \"build.rs\" and not rest",
     "if not f and not rest",
     "test_source_language", "test_a_rust_file_that_only_rustc_reaches_is_refused"),
    # The browser examples, which Rattle has no target for, are refused.
    ("scripts/source_language.py", "RUSTC_ONLY = (\"stack/ui-web/examples/\", ",
     "RUSTC_ONLY = (",
     "test_source_language", ("test_a_crate_that_rattle_would_never_build_is_refused", "test_a_module_with_two_files_is_refused", "test_a_new_cargo_crate_is_refused_and_upstreams_are_not", "test_a_rust_file_in_a_new_place_is_refused", "test_a_rust_file_that_only_rustc_reaches_is_refused", "test_cargo_never_builds_the_stack", "test_upstreams_rust_and_the_stack_of_today_pass")),
    # A module with two files passes.
    ("scripts/source_language.py", "if f.endswith(\".rt\") and (f[:-3]",
     "if not f and (f[:-3]",
     "test_source_language", "test_a_module_with_two_files_is_refused"),
    # NAME/mod.rs is not seen as the second file.
    ("scripts/source_language.py", " or f[:-3] + \"/mod.rs\" in have)",
     ")",
     "test_source_language", "test_a_module_with_two_files_is_refused"),
    # One more test may be hidden from Rattle.
    ("scripts/source_language.py", "        if now > was:\n",
     "        if now > was + 1:\n",
     "test_source_language", ("test_a_new_crate_may_not_start_with_a_hidden_test", "test_one_more_test_hidden_from_rattle_is_refused")),
    # The same number of hidden tests is refused.
    ("scripts/source_language.py", "        if now > was:\n",
     "        if now >= was:\n",
     "test_source_language", ("test_a_mark_that_moves_inside_its_crate_is_no_news", "test_one_more_test_hidden_from_rattle_is_refused")),
    # The hidden tests are counted for each file, so moving one is refused.
    ("scripts/source_language.py", "            count[crate_of(path)] = count.get(crate_of(path), 0) + text.count(HIDDEN)\n",
     "            count[path] = text.count(HIDDEN)\n",
     "test_source_language", "test_a_mark_that_moves_inside_its_crate_is_no_news"),
    # A proved file may lose its contracts.
    ("scripts/source_language.py", "and f[:-3] + \".rs\" in new:",
     "and f in new:",
     "test_source_language", "test_a_proved_file_renamed_to_rs_is_refused"),
    # The crates are read from all of test.sh.
    ("scripts/source_language.py", "block.group(1), re.M)",
     "test_sh, re.M)",
     "test_source_language", "test_the_crates_are_read_from_test_sh"),
    # A rise in the calls of rustc passes, and a fall is refused.
    ("scripts/rustc_uses.py", "    if now > was:\n", "    if now < was:\n",
     "test_rustc_uses", ("test_a_new_rustc_call_fails", "test_a_removed_call_cannot_return",
                         "test_fewer_the_same_and_a_moved_call_pass")),
    # A file that had lost its last call may have one again.
    ("scripts/rustc_uses.py", "if new[path] and path in old and not old[path]:", "if new[path] and path not in old and path:",
     "test_rustc_uses", ("test_a_new_rustc_call_fails", "test_a_removed_call_cannot_return",
                         "test_fewer_the_same_and_a_moved_call_pass")),
    # The name of a CI job in a script counts as a call.
    ("scripts/rustc_uses.py", r'r")\b(?! \())))")', r'r")\b)))")',
     "test_rustc_uses", "test_what_starts_no_program_is_no_call"),
    # Any folder named antt is exempt.
    ("scripts/rustc_uses.py", "path.startswith(EXEMPT) else kind", "any(e in path for e in EXEMPT) else kind",
     "test_rustc_uses", "test_antt_is_exempt_and_nothing_else"),
    # A required document that is missing passes.
    ("scripts/floor_docs.py", "            problems.append(f\"{name}.yaml: missing, and every checkout holds it\")\n",
     "            pass\n",
     "test_floor_docs", "test_a_missing_required_document_is_refused"),
    # Any `document:` line passes, even one naming another document.
    ("scripts/floor_docs.py", 'rf"^document: {re.escape(name)}$"', 'r"^document: "',
     "test_floor_docs", "test_a_required_document_that_names_another_is_refused"),
    # A ref that names a missing file is taken on trust.
    ("scripts/floor_docs.py", "                p = resolve(r, root)\n", "                p = None if r else resolve(r, root)\n",
     "test_floor_docs", "test_a_ref_that_does_not_resolve_is_refused"),
    ("scripts/floor_docs.py", 'for n in sorted(real - listed)]', 'for n in sorted(set())]',
     "test_floor_docs", "test_a_check_script_missing_from_the_list_is_refused"),
    # A new root document nobody lists, and one listed twice, of which a YAML loader keeps the last.
    ("scripts/floor_docs.py", 'for n in sorted(real - set(listed))]', 'for n in sorted(set())]',
     "test_floor_docs", "test_a_root_document_missing_from_the_list_is_refused"),
    ("scripts/floor_docs.py", 'if listed.count(n) > 1', 'if listed.count(n) > 2',
     "test_floor_docs", "test_a_document_listed_twice_or_gone_is_refused"),
    ("scripts/floor_docs.py", "for n in sorted(listed - real)]", "for n in sorted(set())]",
     "test_floor_docs", "test_a_listed_script_that_is_gone_is_refused"),
    # A commit's message may close the issue of an open row.
    ("scripts/plan.py", ' | closes(messages(args.commits) if args.commits else "")', "",
     "test_plan.Plan.test_the_command_reads_the_commits_it_is_given", "test_the_command_reads_the_commits_it_is_given"),
    # A not-planned cell shows a count, as if the work were coming.
    ("scripts/support_matrix.py", "cells.append([status, note, issue, NOT_PLANNED])", 'cells.append([status, note, issue, "0/0 features"])',
     "test_support_matrix", "test_a_not_planned_cell_says_so_and_counts_nothing"),
    # Our own work is counted as the original Rattle's.
    ("scripts/support_matrix.py", 'r["origin"] == "upstream" for r in done', 'r["origin"] != "" for r in done',
     "test_support_matrix", "test_the_original_rattle_is_counted_by_origin_in_a_table_of_its_own"),
    # A yellow cell says a word again instead of how many checkpoints are done.
    ("scripts/support_matrix.py", 'CARRIED = "2/3 checkpoints"', 'CARRIED = "In dev"',
     "test_support_matrix", "test_the_ui_table_says_where_each_feature_works"),
    # A run whose commit is an open pull request's head is cancelled anyway
    # when that commit also headed a pull request that closed.
    (Q, "            if sha in heads:\n                continue\n",
        "            if sha in heads and sha not in closed:\n                continue\n",
     "test_ci_queue", "test_an_open_pull_requests_head_is_never_cancelled"),
    # A closed pull request's run is cancelled even when it was made after the close.
    (Q, "if sha in closed and made <= closed[sha]:", "if sha in closed:",
     "test_ci_queue", "test_a_run_made_after_the_close_is_not_taken_for_the_closed_one"),
    # A job that finished counts as not started, so a half-done run looks idle.
    (Q, '        if job.get("status") == "completed" and job.get("conclusion") not in ("skipped", "cancelled"):\n            return True\n',
        '',
     "test_ci_queue", "test_queued_does_not_mean_not_started"),
    # The sweep trusts the job read alone and cancels a run of main that is in progress.
    (Q, 'if newest[run.get("workflow_id")] is run or run.get("status") == "in_progress":',
        'if newest[run.get("workflow_id")] is run:',
     "test_ci_queue", "test_a_started_run_on_main_is_never_cancelled"),
    # The merge bot's dispatched run on main is treated as a push.
    (Q, 'return None if event == "workflow_dispatch" else "main"', 'return "main"',
     "test_ci_queue", "test_other_runs_on_main_are_left_alone"),
    # A branch run is cancelled with no grace period.
    (Q, "if run[\"head_branch\"] not in branches and now - made > BRANCH_GRACE:",
        "if run[\"head_branch\"] not in branches:",
     "test_ci_queue", "test_a_branch_without_an_open_pull_request_runs_nothing"),
    # A run started by hand is cancelled because its branch has no pull request, before it can finish.
    (Q, '.split("@")[0] not in BRANCH_GATES:', '.split("@")[0] is None:',
     "test_ci_queue", "test_a_run_started_by_hand_on_a_branch_is_never_cancelled"),
    # A gate whose branch lost its pull request runs on.
    (Q, '.split("@")[0] not in BRANCH_GATES:', '.split("@")[0]:',
     "test_ci_queue", "test_a_branch_without_an_open_pull_request_runs_nothing"),
    # A push to main is judged from a commit whose run was red, so what broke there is not run again.
    (Q, 'return sha if said == "green" else None', 'return sha',
     "test_ci_queue", ("test_the_newest_finished_run_decides", "test_only_runs_of_main_in_this_repo_count",
                       "test_passed_base_and_the_merge_bot_agree")),
    # A lesson's guard is a workflow file that exists, whatever step went from it.
    ("scripts/mistakes.py", "return None if name in named else", "return None if named else",
     "test_mistakes", "test_a_workflow_ref_names_a_step_or_a_job_that_is_there"),
    # The merge bot looks at a pull request's own tree, not at what the merge would make.
    ("scripts/automerge_bot.py", '    return not passed\n', '    return False\n',
     "test_automerge_bot", "test_two_changes_that_only_break_together_are_held"),
    # The quick checks run on the pull request alone and not on what the merge makes (MISTAKES.yaml green-apart-red-together).
    ("scripts/tree_checks.py", 'tree = git("merge-tree", "--write-tree", "--name-only", "--no-messages", base, head, cwd=root).split()[0]',
     'tree = git("rev-parse", head + "^{tree}", cwd=root)', "test_tree_checks.Merged",
     ("test_two_changes_that_are_green_apart_fail_together", "test_a_conflict_is_no_pass")),
    # A head that nobody reviewed runs its own scripts in the merge bot.
    ("scripts/tree_checks.py", '        if not reviewed:\n', '        if False:\n',
     "test_tree_checks.Merged", ("test_only_a_reviewed_head_runs_its_own_scripts", "test_only_a_reviewed_head_brings_the_code_its_scripts_load")),
    # It loads the YAML reader that the head brings.
    ("scripts/tree_checks.py", 'CODE = (SCRIPTS, "docs/templates/project-yaml/check_project_yaml.py")', 'CODE = (SCRIPTS, "docs/templates/project-yaml/no.py")',
     "test_tree_checks.Code", "test_the_scripts_load_no_code_from_elsewhere"),
    ("scripts/tree_checks.py", 'base, "--", *CODE, cwd=root)', 'base, "--", SCRIPTS, cwd=root)',
     "test_tree_checks.Merged", "test_only_a_reviewed_head_brings_the_code_its_scripts_load"),
    # A check leaves the list, and its step in the workflow is still there.
    ("scripts/tree_checks.py", '    Check("names follow Rust", script("naming.py", "--check")),\n', "",
     "test_tree_checks.OneList.test_a_lesson_that_names_the_step_has_its_program_in_the_list",
     "test_a_lesson_that_names_the_step_has_its_program_in_the_list"),
    # The landing asks nothing when main moved while it waited for the checks.
    ("../tools/maintainer/land-pr.sh", 'if [ "$(git rev-parse origin/main)" != "$main_before" ] &&', "if false &&",
     "test_land_pr.Landing.test_main_that_moved_while_the_checks_ran_is_checked_with_the_pull_request",
     "test_main_that_moved_while_the_checks_ran_is_checked_with_the_pull_request"),
    # A refused checklist pull request leaves the bot's run green, so nobody hears of it.
    ("scripts/automerge_bot.py", "    return 1 if refused else 0\n", "    return 0\n",
     "test_automerge_bot", ("test_a_refused_checklist_fails_the_run_after_the_merging",
                            "test_a_refused_checklist_still_starts_main_gates_and_is_reported")),
    # An approval of an older commit lets a newer one merge.
    (G, ' and r.get("commit_id") == head:', ':',
     "test_automerge_gate", "test_an_approval_of_an_older_commit_does_not_free_an_owned_path"),
    # An author who is a core maintainer approves their own work.
    (G, "if who in core - author_side and", "if who in core and",
     "test_automerge_gate", "test_nobody_approves_their_own_work"),
    # A core maintainer's approval opens the paths that are the owner's alone.
    (G, 'for f in files) and not pr.get("approved_by_owner"):', "for f in files) and False:",
     "test_automerge_gate", "test_the_owners_own_paths_need_the_owner_too"),
    # The bot merges proved Rattle code that no proof run has read.
    (G, '        reasons.add("unproved")\n', "        pass\n",
     "test_automerge_gate", "test_proved_code_waits_for_its_proof_run_whoever_approved"),
    # A lesson loses the test that guards it, and nobody looks.
    (G, "    if path in SHARED_LISTS and removed_lines(f):\n", "    if False:\n",
     "test_automerge_gate", "test_a_lesson_that_loses_its_guard_is_held"),
    # A check that passed hides the failure of another run of the same name.
    (G, 'return [c for c in checks if c.get("conclusion") != "cancelled"', 'return [c for c in checks if c.get("conclusion") == "success"',
     "test_automerge_gate", "test_a_newer_run_of_that_name_does_not_hide_a_failure"),
    # GitHub lists only some of the commits, and one of their authors approves.
    ("scripts/automerge_bot.py", "    if count != len(commits):\n", "    if False:\n",
     "test_automerge_bot", "test_an_incomplete_list_of_commits_approves_nothing"),
    # The comment promises that an approval is enough where a proof run is missing.
    ("scripts/automerge_bot.py", "if set(reasons) <= G.BY_APPROVAL else", "if True else",
     "test_automerge_bot", "test_the_comment_offers_an_approval_only_where_one_is_enough"),
    # The merge bot merges unsafe Rust that a crate's own ban on it does not see.
    (G, '    if path.endswith(".rs") and any(', '    if False and any(',
     "test_automerge_gate", ("test_a_line_of_rust_that_a_ban_on_unsafe_code_does_not_see_is_held",
                             "test_a_crate_that_no_longer_forbids_unsafe_code_is_held")),
    # It reads only the lines a pull request adds, so the ban itself can go.
    (G, "for line in added_lines(f) + removed_lines(f))", "for line in added_lines(f))",
     "test_automerge_gate", "test_a_crate_that_no_longer_forbids_unsafe_code_is_held"),
    # The author of a pull request that conflicts in code is told to wait for a maintainer.
    (G, "    if all(f in SELF_MERGING for f in files):\n", "    if files:\n",
     "test_automerge_gate", ("test_a_conflict_in_code_is_the_authors_move",
                             "test_a_file_name_that_is_not_plain_is_counted_and_not_shown")),
    # A file name the author chose is written into the bot's comment as it is.
    (G, "shown = [f for f in files if PLAIN_PATH.match(f)][:CONFLICTS_SHOWN]", "shown = list(files)[:CONFLICTS_SHOWN]",
     "test_automerge_gate", "test_a_file_name_that_is_not_plain_is_counted_and_not_shown"),
    # A commit git cannot find reads as a pull request with no conflict.
    (G, '    if done.returncode != 1 or not re.fullmatch(rb"[0-9a-f]{40,64}", fields[0]):\n', "    if done.returncode != 1:\n",
     "test_automerge_gate", "test_a_commit_that_is_not_there_is_an_error_not_a_clean_merge"),
    # A conflict is still called unreadable, with nothing for its author to do.
    ("scripts/automerge_bot.py", ' and not (conflicting and r == "unreadable")]', "]",
     "test_automerge_bot", "test_a_conflict_is_not_also_called_unreadable_with_nothing_to_do"),
    # The conflict comment stays after the conflict is gone.
    ("scripts/automerge_bot.py", "        clear(number, CONFLICT_MARK, CONFLICT_GONE)\n", "        clear(number)\n",
     "test_automerge_bot", "test_it_is_taken_back_once_the_pull_request_merges_cleanly"),
    # The sweep force-cancels every run it cancelled, runs of main included.
    (Q, "forced = {run_id for run_id, _, force in todo if force is True}",
        "forced = {run_id for run_id, _, _ in todo}",
     "test_ci_queue", "test_a_run_on_main_is_never_force_cancelled"),
    # The merge bot inlines its run filter and forgets that a cancelled run
    # tested nothing, so a cancelled run decides whether main is red.
    (G, "    for run in runs:\n        if not says_something(run, repo):\n",
        "    for run in runs:\n        if run.get(\"event\") != \"push\" or run.get(\"head_branch\") != \"main\" "
        "or (run.get(\"head_repository\") or {}).get(\"full_name\") != repo:\n",
     "test_automerge_gate", ("test_cancelled_runs_are_skipped", "test_only_cancelled_or_no_runs_is_red",
                             "test_a_page_of_cancelled_runs_is_read_past", "test_a_dispatched_run_of_main_counts")),
    # A job no machine ever took turns main red again and stops every merge
    # (MISTAKES.yaml missing-machine-turns-main-red).
    (G, "            no_machine = True\n", "            return \"red\"\n",
     "test_automerge_gate", ("test_a_job_that_got_no_machine_says_nothing", "test_an_advisory_job_never_makes_main_red")),
    # A job cut off by its own time limit passes for one that got no machine.
    (G, "            if had_a_machine(j):\n                return \"red\"\n", "",
     "test_automerge_gate", "test_a_job_cut_off_by_its_time_limit_is_red"),
    # The bot tells its own checklist branch that a first contribution waits for a maintainer
    # (MISTAKES.yaml bot-greets-its-own-branch).
    ("scripts/automerge_bot.py", "        if own_branch(raw):\n", "        if False:\n",
     "test_automerge_gate", "test_the_bots_own_branch_gets_no_first_contribution_note"),
    # One pusher may fill every slot (MISTAKES.yaml own-pushes-crowd-out-contributors).
    (S, 'if own >= limits["author_runs"]:', 'if own > limits["pr_runs"]:',
     "test_ci_slots", "test_one_pusher_starts_no_more_than_their_share"),
    # Maintainers' pushes take the slot kept for everyone else.
    (S, 'room = limits["pr_runs"] - (limits["contributor_runs"] if core else 0)', 'room = limits["pr_runs"]',
     "test_ci_slots", "test_maintainers_leave_a_slot_for_everyone_else"),
    # The pump gives maintainers' waiting runs the last slot too.
    (S, 'core_going >= limits["pr_runs"] - limits["contributor_runs"])]', 'core_going >= limits["pr_runs"])]',
     "test_ci_slots", "test_maintainers_never_take_the_last_slot"),
    # The pump starts the longest wait first, whoever it is.
    (S, 'c["core"],\n                                      count[c["who"]], c["since"]', 'count[c["who"]], c["since"]',
     "test_ci_slots", "test_people_who_are_not_maintainers_go_first"),
    # A run over its pusher's share is cancelled only past the whole budget.
    (S, 'if seen[pusher(run)] > limits["author_runs"] and', 'if seen[pusher(run)] > limits["slots"] and',
     "test_ci_slots", ("test_a_pusher_over_their_share_is_cancelled",
                       "test_the_sweep_leaves_a_run_with_machines_while_no_contributor_waits")),
    # The sweep cancels a run that holds machines though no contributor waits for one.
    (S, 'if not holds_a_machine(jobs_of(r["id"])) or contributor_waits(pusher(r))', 'if True',
     "test_ci_slots", ("test_a_run_that_holds_a_machine_ends_only_for_a_contributor_who_waits",
                       "test_the_sweep_leaves_a_run_with_machines_while_no_contributor_waits")),
    # A run that only waits for a Mac lets the next one in, and the sweep then cancels that one.
    (S, 'over = over_share(going, now, limits)', 'over = over_share(tests, now, limits)',
     "test_ci_slots", "test_the_sweep_leaves_a_run_with_machines_while_no_contributor_waits"),
    # A run with only a Mac job left keeps a slot as soon as the Mac starts, though it uses none of our machines.
    (S, 'left = [j for j in jobs if j.get("status") != "completed"]\n    return bool(left) and all(',
     'left = [j for j in jobs if j.get("status") != "completed"]\n'
     '    return bool(left) and all(j.get("status") == "queued" for j in left) and all(',
     "test_ci_slots", ("test_a_run_with_only_mac_jobs_left_takes_no_slot",
                       "test_the_pump_fills_the_slot_of_a_run_with_only_a_mac_left",
                       "test_the_sweep_leaves_a_run_with_machines_while_no_contributor_waits")),
    # One Mac job gives a run its slot back while its Linux jobs still hold machines.
    (S, 'return bool(left) and all(', 'return bool(left) and any(',
     "test_ci_slots", ("test_a_mac_job_beside_a_linux_job_takes_a_slot",
                       "test_the_pump_fills_the_slot_of_a_run_with_only_a_mac_left")),
    # A run whose jobs GitHub does not tell passes for one that takes no slot.
    (S, 'return bool(left) and all(', 'return all(',
     "test_ci_slots", ("test_a_run_whose_jobs_cannot_be_read_takes_a_slot",
                       "test_a_mac_job_beside_a_linux_job_takes_a_slot",
                       "test_the_pump_fills_the_slot_of_a_run_with_only_a_mac_left")),
    # The admit step counts by a rule of its own.
    (S, 'in_the_way(runs["workflow_runs"], jobs_of), limits)', 'runs["workflow_runs"], limits)',
     "test_ci_slots", "test_a_run_with_only_mac_jobs_left_takes_no_slot"),
    # A cancelled job beside a failed one makes the pump start failed tests again, for ever.
    (S, 'return "no-machine" if cancelled and not failed else "real"', 'return "no-machine" if cancelled else "real"',
     "test_ci_slots", "test_a_run_that_waits_is_told_from_one_that_failed"),
    # The hour-long landing gate starts before the tests passed (MISTAKES.yaml long-job-holds-ci-slots).
    (S, 'if run is None or parked(pr) or pr["head"]["sha"] not in passed or run.get("status") != "completed":',
        'if run is None or parked(pr) or run.get("status") != "completed":',
     "test_ci_slots", "test_a_long_job_starts_only_after_the_tests_passed"),
    # The label `hold` parks a pull request's tests and landing gate too, and nothing says so on it.
    (S, 'if run is None or parked(pr) or pr["head"]["sha"] not in passed or run.get("status") != "completed":',
        'if run is None or held(pr) or pr["head"]["sha"] not in passed or run.get("status") != "completed":',
     "test_ci_slots", "test_the_hold_label_stops_merging_and_nothing_else"),
    # Two long jobs run while test runs wait for a machine.
    (S, '(limits["long_jobs"] if tests_wait else limits["long_jobs_idle"])', 'limits["long_jobs_idle"]',
     "test_ci_slots", "test_one_long_job_while_tests_wait"),
    # A run of main that got no machine is taken for a verdict, so main waits for the next merge.
    (S, 'verdict(jobs_of(newest["id"])) is not None or', 'verdict(jobs_of(newest["id"])) is None or',
     "test_ci_slots", "test_main_gets_a_run_when_its_newest_commit_has_no_verdict"),
    # A run GitHub refuses to start keeps the slot (MISTAKES.yaml refused-rerun-holds-the-line).
    (S, 'api(path, "-X", "POST", check=False) is None:', 'api(path, "-X", "POST", check=False) is False:',
     "test_ci_slots", "test_a_run_github_refuses_to_start_takes_no_slot"),
    # A pull request with conflicts keeps the first place, though GitHub starts nothing for it.
    (S, '.get("mergeable") is False:', '.get("mergeable") is None:',
     "test_ci_slots", "test_a_pull_request_with_conflicts_takes_no_slot"),
    # The alarm forgets to look at when main last moved (MISTAKES.yaml stalled-merging-unnoticed).
    (S, "    if now - last_merge < limit:\n        return []\n", "    if not prs:\n        return []\n",
     "test_ci_slots", ("test_green_pull_requests_and_no_merge_is_a_stall", "test_the_alarm_is_one_issue_that_opens_and_closes")),
    # A required job is named only once it reaches its limit, when it is already cut off
    # (MISTAKES.yaml time-limit-at-observed-time).
    (S, 'if took * 100 > limit * limits["near_limit_percent"])', "if took >= limit)",
     "test_ci_slots", ("test_a_required_job_over_half_its_limit_is_named", "test_the_report_opens_one_issue_for_it")),
    # A job that its time limit ended is left out with the failed ones.
    (S, '(j.get("conclusion") == "success" or minutes(j)[0] >= limit)', 'j.get("conclusion") == "success"',
     "test_ci_slots", "test_a_job_its_limit_ended_counts_and_one_that_failed_does_not"),
    # A workflow that also passed now and then is called broken, so the alarm cries wolf
    # (MISTAKES.yaml a-workflow-failed-every-run-unseen).
    (S, 'if c["failure"] >= limits["broken_after_failures"] and not c["success"])',
     'if c["failure"] >= limits["broken_after_failures"])',
     "test_ci_slots", ("test_a_workflow_that_failed_every_time_is_named", "test_the_report_opens_and_closes_the_issue")),
    # A pull request's red runs count as a broken workflow.
    (S, 'if run.get("event") in ("pull_request", "pull_request_target", "dynamic"):', 'if run.get("event") in ("dynamic",):',
     "test_ci_slots", "test_a_workflow_that_failed_every_time_is_named"),
    # A trial that fails on its branch counts as a broken workflow, so the alarm cries wolf.
    (S, 'if run.get("head_branch") != "main":', 'if run.get("head_branch") is None:',
     "test_ci_slots", "test_a_trial_on_a_branch_says_nothing_about_the_workflow"),
    # The first pages of failed runs fill up with the trials of branches.
    (S, "runs?status=failure&branch=main&created=", "runs?status=failure&created=",
     "test_ci_slots", "test_the_report_opens_and_closes_the_issue"),
    # All new issues share one line again, so the second cancels the first one's greeting.
    ("workflows/welcome.yml", "  group: welcome-${{ github.event_name }}-${{ github.event.issue.number }}\n",
     "  group: welcome-${{ github.event_name }}\n",
     "test_ci_slots", "test_each_issue_is_greeted_in_its_own_line_by_a_step_of_ours"),
    # A matrix takes a machine for every part at once again.
    (ANTT, "      max-parallel: 2   # .github/ci-budget.yaml matrix_parallel\n      matrix:\n        part:", "      matrix:\n        part:",
     "test_ci_slots", "test_the_tree_keeps_to_its_budget"),
    # The repo checks start beside the slot step, on a run that is sent back.
    (ANTT, "    needs: changes\n    if: ${{ !cancelled() && (github.event_name != 'pull_request' || needs.changes.result == 'success') }}\n", "",
     "test_ci_slots", "test_the_tree_keeps_to_its_budget"),
    # Every push starts the landing gate again.
    ("workflows/landing.yml", "    if: github.event_name != 'pull_request' || github.triggering_actor == 'github-actions[bot]'\n", "",
     "test_ci_slots", ("test_the_tree_keeps_to_its_budget", "test_the_landing_gate_is_the_long_job_the_bot_waits_for")),
    # A job of a pull request workflow gets three hours.
    ("workflows/slow-kernel.yml", "    timeout-minutes: 60\n", "    timeout-minutes: 180\n",
     "test_ci_slots", "test_the_tree_keeps_to_its_budget"),
    # A workflow is in no budget.
    ("ci-budget.yaml", "  stack-cloud.yml: light\n", "",
     "test_ci_slots", "test_the_tree_keeps_to_its_budget"),
    # The sweep stops starting the runs that wait.
    (SWEEP, "ci_slots.py pump\n", "ci_slots.py check\n",
     "test_ci_slots", "test_the_sweep_pumps_and_watches_from_main"),
    # Any commit will do, so one line can be copied from pull request to pull request.
    ("scripts/pr_box.py", "if len(commits) < LISTED and not any(", "if not commits and not any(",
     "test_pr_box", ("test_a_commit_of_another_pull_request_is_sent_back", "test_the_line_of_a_run_before_ci_counts")),
    # The box alone counts, so a tick with no run behind it starts CI.
    ("scripts/pr_box.py", 'return ("The description does not say', 'return None and ("The description does not say',
     "test_pr_box", ("test_a_tick_without_a_commit_is_sent_back", "test_the_line_of_a_run_before_ci_counts",
                     "test_a_run_of_only_a_part_does_not_count",
                     "test_the_template_asks_for_the_line_and_does_not_pass_as_it_stands",
                     "test_who_says_the_checks_are_red_is_told_to_make_them_green_first")),
    # Anyone's /ci starts a change to protected files.
    ("scripts/pr_box.py", '*pr["started_by"]]} & may:', '*pr["started_by"]]}:',
     "test_pr_box", ("test_a_word_from_anyone_else_starts_nothing", "test_a_file_list_github_cut_short_waits",
                     "test_it_waits_for_the_owner_or_a_core_maintainer",
                     "test_the_line_is_asked_for_first_and_trusted_base_asks_for_nothing_else")),
    # A long job starts though a quick check already failed.
    (ANTT, "needs.changes.outputs.antt == 'true' && (github.event_name != 'pull_request' || needs.repo.result == 'success')",
     "needs.changes.outputs.antt == 'true'",
     "test_pr_box", "test_the_long_jobs_of_a_pull_request_wait_for_the_quick_checks"),
    # Every merge waits for a Mac again.
    (ANTT, "    name: release build (Linux x86-64)\n    needs: [changes, repo]\n", "    name: release build (Linux x86-64)\n    runs-on: macos-latest\n    needs: [changes, repo]\n",
     "test_ci_queue", "test_no_merge_waits_for_a_mac"),
    # The Mac build checks less than the Linux one.
    ("workflows/macos-build.yml", "        run: python3 -B ../.github/scripts/first_proof.py target/release/antt\n", "        run: true\n",
     "test_ci_queue", "test_no_merge_waits_for_a_mac"),
    # A std cache that checks some modules again passes.
    ("scripts/antt_std_check.py", "if m is None or m[1] != m[2]:", "if m is None:",
     "test_antt_std_check", "test_a_module_checked_again_is_told"),
    # The first run is judged, not the second.
    ("scripts/antt_std_check.py", "        said = run.stdout\n", "        said = said or run.stdout\n",
     "test_antt_std_check", "test_the_second_run_is_the_one_that_must_use_the_cache"),
    # The agent that sends a pull request need not declare that the checks passed.
    ("scripts/pr_box.py", "if NO_LLM.search(text) and not LLM.search(text):", "if True:",
     "test_pr_box", ("test_the_agent_declares_it_too", "test_an_agent_that_does_not_say_green_or_who_it_is_is_sent_back",
                     "test_who_is_sent_back_reads_how_an_agent_helps_its_owner",
                     "test_the_template_asks_for_the_line_and_does_not_pass_as_it_stands",
                     "test_a_newer_pull_request_names_surface_os_and_machine")),
    # The bot starts any failed run again, whatever failed in it.
    ("scripts/automerge_bot.py", 's["name"] == BOX_STEP and s["conclusion"] == "failure"', 's["name"] == BOX_STEP',
     "test_automerge_bot", "test_a_run_that_failed_for_another_reason_is_left_alone"),
    # The pump starts a run the box holds, line or no line.
    (S, 'return pr_box.problem(pr) is None and pr_box.waits(pr) is None', 'return True',
     "test_ci_slots", "test_a_run_held_by_the_box_starts_once_the_description_is_right"),
    # Anyone's owner-approved status opens the owner's paths.
    ("scripts/trusted_base.py", 's.get("context") == APPROVAL and (s.get("creator") or {}).get("id") == owner',
     's.get("context") == APPROVAL',
     "test_trusted_base", ("test_an_approval_by_anyone_but_the_owner_counts_for_nothing",
                           "test_the_owner_takes_an_approval_back_with_a_newer_status")),
    # The owner's paths need no approval at all.
    ("scripts/trusted_base.py", "if not approved(statuses(head)):", "if False:",
     "test_trusted_base", ("test_the_owners_paths_fail_whoever_wrote_the_pr",
                           "test_an_approval_by_anyone_but_the_owner_counts_for_nothing",
                           "test_the_owner_takes_an_approval_back_with_a_newer_status")),
    # The owner's approval stands in for the reason the rest of the trusted base needs.
    ("scripts/trusted_base.py", "trusted(f, pats) and f not in alone]", "trusted(f, pats) and not alone]",
     "test_trusted_base", "test_an_approval_does_not_excuse_the_rest_of_the_trusted_base"),
    # A new commit ends a request for changes.
    ("scripts/review_hold.py", "    held = []\n    for who, r in", '    held = []\n    reviews = [r for r in reviews if r.get("commit_id") == head]\n    for who, r in',
     "test_review_hold.Request.test_request_survives_a_new_head", "test_request_survives_a_new_head"),
    # Anyone's dismissal ends it, the author's own too.
    ("scripts/review_hold.py", 'review["state"] == "DISMISSED" and by in may', 'review["state"] == "DISMISSED"',
     "test_review_hold", ("test_dismissal_by_author_side_is_ignored", "test_dismissal_by_owner_on_owner_authored_pr_is_ignored",
                          "test_dismissal_by_login_without_that_right_is_ignored", "test_the_commits_are_part_of_the_authors_side")),
    # A merge of main with something added by hand keeps the substitute's approval.
    ("scripts/review_hold.py", "if now != (their if our in (was, their) else our):", "if False:",
     "test_review_hold", ("test_a_merge_with_a_hand_in_it_is_not_clean", "test_the_head_before_a_clean_merge_of_the_base_counts_too",
                          "test_a_substitutes_approval_outlives_a_clean_merge_of_the_base",
                          "test_a_hand_in_a_folder_that_the_caller_leaves_out_does_not_count")),
    # Another reviewer may stand in at once.
    ("scripts/review_hold.py", "WAIT_DAYS = 7 ", "WAIT_DAYS = 0 ",
     "test_review_hold", "test_substitute_before_seven_days_does_not_count"),
    # The landing merges on green checks alone.
    ("../tools/maintainer/land-pr.sh", 'if ! python3 -B "$review_hold" "$repo" "$pr" "$head" "$roles" >&2; then', "if false; then",
     "test_land_pr.Landing.test_standing_request_stops_the_merge_call", "test_standing_request_stops_the_merge_call"),
    # A pull request that takes a reviewer off MAINTAINERS is free of that reviewer's request.
    ("../tools/maintainer/land-pr.sh", 'git show "$main_before:MAINTAINERS" >"$roles"',
     'git show "refs/remotes/origin/topic:MAINTAINERS" >"$roles"',
     "test_land_pr.Landing.test_roles_are_read_from_main_and_not_from_the_pull_request",
     "test_roles_are_read_from_main_and_not_from_the_pull_request"),
    # The required check leaves the reviews out.
    ("scripts/trusted_base.py", "max(code, holds(head), proofs(argv[0], head), runs(head))", "max(code, proofs(argv[0], head), runs(head))",
     "test_trusted_base", "test_standing_request_fails_the_required_check"),
    # The required check leaves the proof runs out.
    ("scripts/trusted_base.py", "max(code, holds(head), proofs(argv[0], head), runs(head))", "max(code, holds(head), runs(head))",
     "test_trusted_base", "test_a_missing_proof_run_fails_the_required_check"),
    # The required check leaves the runs of the other workflows out.
    ("scripts/trusted_base.py", "proofs(argv[0], head), runs(head))", "proofs(argv[0], head))",
     "test_trusted_base", "test_a_red_run_of_another_workflow_fails_the_required_check"),
    # A run that is still going passes for one that passed.
    ("scripts/red_runs.py", "return NO_MACHINE if waits_for_a_mac(job) else GOING", "return None",
     "test_red_runs", ("test_a_run_that_is_still_going_is_waited_for", "test_it_waits_until_the_last_one_has_ended")),
    # A job that no machine took is red.
    ("scripts/red_runs.py", 'if job["conclusion"] == "cancelled" and not had_a_machine(job) else RED', "if False else RED",
     "test_red_runs", "test_a_job_without_a_machine_is_named_and_holds_nothing"),
    # A run started by hand that skipped the red job, or found no machine for it, hides it.
    ("scripts/red_runs.py", 'if job["conclusion"] != "skipped" and not (says(job) == NO_MACHINE and job["name"] in last):', "if True:",
     "test_red_runs", "test_a_job_that_passed_in_a_run_started_by_hand_counts"),
    # Nobody starts the required check again, and a finished pull request stays red.
    ("scripts/ci_slots.py", "(1 if run[\"conclusion\"] == \"success\" else 0)", "None",
     "test_ci_slots", ("test_trusted_base_is_asked_again_when_the_other_runs_have_ended",
                       "test_one_pass_of_the_pump_starts_trusted_base_again")),
    # The landing by hand does not look at the other workflows.
    ("../tools/maintainer/land-pr.sh", ' || ! python3 -B "$red_runs" "$repo" "$head" --wait >&2 ||\n', " ||\n",
     "test_land_pr.Landing", ("test_a_red_run_of_another_workflow_stops_the_landing",
                              "test_the_other_runs_are_waited_for_before_trusted_base_is_asked")),
    # A change to antt asks for no proof.
    ("scripts/landing_proofs.py", "        if ANTT.match(path):\n            return {STD}\n", "",
     "test_landing_proofs.Needed", "test_antt_needs_the_proof_of_the_standard_library"),
    # The libraries of rattle/logic ask for none.
    ("scripts/landing_proofs.py", "found[0] in self.lemmas:", "False:",
     "test_landing_proofs.Needed", "test_a_shared_library_needs_a_crate_that_is_proved_with_it"),
    # A file for Windows asks for a proof that never reads it.
    ("scripts/landing_proofs.py", " and not OTHER_PLATFORM.search(path)", "",
     "test_landing_proofs.Needed", "test_a_file_for_another_platform_is_read_by_no_proof"),
    # Nobody asks for the crates that use a changed contract.
    ("scripts/landing_proofs.py", "(own | users, 0)", "(own, 0)",
     "test_landing_proofs.Users", ("test_a_changed_contract_needs_the_crates_that_use_it",
                                   "test_too_many_users_are_counted_and_left_for_the_night")),
    # The night forgets them too.
    ("scripts/landing_proofs.py", "if crate in self.users(files) or any(", "if any(",
     "test_landing_proofs.Night", ("test_a_crate_is_due_when_its_own_or_a_used_contract_changed",
                                   "test_a_crate_that_passed_since_is_not_due")),
    # A machine that failed counts.
    ("scripts/landing_proofs.py", 'job["conclusion"] == "success")', "True)",
     "test_landing_proofs.Runs", ("test_a_crate_of_the_compiler_counts_only_with_the_library_that_it_rests_on",
                                  "test_a_machine_that_passed_counts_before_its_run_has_ended_and_when_another_failed",
                                  "test_a_run_without_a_machine_for_the_library_checks_it_beside_every_crate",
                                  "test_the_library_may_be_split_between_two_machines",
                                  "test_the_library_may_have_passed_in_another_run_that_counts")),
    # A commit that changes proved code keeps the proof run of before it.
    ("scripts/landing_proofs.py", "return changed is not None and not tree.needs(changed)[0]", "return True",
     "test_landing_proofs.Verdict", ("test_a_proof_from_before_a_commit_that_a_proof_reads_does_not_count",
                                     "test_a_proof_from_before_a_commit_that_no_proof_reads_counts")),
    ("scripts/review_hold.py", "if len(parents) == 1 and untouched and untouched(parents[0], heads[-1]):",
     "if len(parents) == 1 and untouched:",
     "test_review_hold.Merged", "test_a_commit_of_its_own_counts_only_when_the_caller_says_it_matters_not"),
    # The command for a fork's commit is one that the workflow refuses.
    ("scripts/landing_proofs.py", "    if not is_fork:\n", "    if True:\n",
     "test_landing_proofs.Verdict", "test_a_forks_commit_gets_commands_that_do_not_run_on_main"),
    # A command asks for more crates than a run may name.
    ("scripts/landing_proofs.py", "    if len(asked) <= LONGEST or len(needed) == 1:\n", "    if True:\n",
     "test_landing_proofs.Verdict", "test_crates_too_long_for_one_run_are_split_between_runs"),
    # A run that proved another commit counts.
    ("scripts/landing_proofs.py", "        if commit in heads:\n", "        if True:\n",
     "test_landing_proofs.Runs", ("test_a_run_of_another_commit_does_not_count",
                                  "test_the_library_may_have_passed_in_another_run_that_counts")),
    # A run that failed counts.
    ("scripts/landing_proofs.py", '(crates if run["conclusion"] == "success" else set())', "crates",
     "test_landing_proofs.Runs", ("test_a_run_that_did_not_pass_does_not_count",
                                  "test_a_crate_of_the_compiler_counts_only_with_the_library_that_it_rests_on",
                                  "test_a_machine_that_passed_counts_before_its_run_has_ended_and_when_another_failed",
                                  "test_a_run_without_a_machine_for_the_library_checks_it_beside_every_crate",
                                  "test_the_library_may_have_passed_in_another_run_that_counts")),
    # A crate of the compiler counts though the library that it rests on failed beside it.
    ("scripts/landing_proofs.py", "set() if below <= green else", "set() if True else",
     "test_landing_proofs.Runs", ("test_a_crate_of_the_compiler_counts_only_with_the_library_that_it_rests_on",
                                  "test_the_library_may_be_split_between_two_machines",
                                  "test_the_library_may_have_passed_in_another_run_that_counts")),
    # A crate that doesn't tell whether it has a theorem lands without a word.
    ("scripts/landing_proofs.py", "return 1 if unstated or unnamed else 0", "return 1 if unnamed else 0",
     "test_landing_proofs.Verdict", "test_a_crate_without_a_theorem_lands_only_if_it_says_so"),
    # A proof is dropped, and nobody has to say so.
    ("scripts/landing_proofs.py", "if not is_named(crate, soundness)]", "if False]",
     "test_landing_proofs.Verdict", "test_a_dropped_proof_lands_only_if_the_soundness_section_names_its_crate"),
    # A run whose scripts the pull request changed counts.
    ("scripts/landing_proofs.py", ' and ours(run["head_sha"])', "",
     "test_landing_proofs.Runs", "test_a_run_with_scripts_that_are_not_mains_does_not_count"),
    # GitHub does not answer, and the change lands.
    ("scripts/landing_proofs.py", "so it is not free to land: {error!r}\")\n        return 2", "so it is not free to land: {error!r}\")\n        return 0",
     "test_landing_proofs.Verdict", "test_runs_that_cannot_be_read_hold_the_landing"),
    # A hand in proved code during a merge keeps the proof run of before it.
    ("scripts/review_hold.py", "if not all(only_merged(*side, read, merge) for side in sides):", "if not folders and not all(only_merged(*side, read, merge) for side in sides):",
     "test_review_hold.Merged", "test_a_hand_in_a_folder_that_the_caller_leaves_out_does_not_count"),
    # Pushes to main cancel the run in progress.
    (ANTT, "  cancel-in-progress: ${{ github.event_name == 'pull_request' }}\n",
        "  cancel-in-progress: true\n",
     "test_ci_queue", "test_main_pushes_share_one_group_and_are_never_cancelled"),
    # The closed event's group is named by the ref, which is the base branch
    # on a merge, so it never reaches the pull request's run.
    (CLOSED, "  group: antt-pr-${{ github.event.pull_request.number }}\n",
        "  group: antt-${{ github.ref }}\n",
     "test_pr_closed", "test_each_group_is_stopped"),
    # ci-ok stops reporting on a cancelled or failed run.
    (ANTT, "    name: ci-ok\n    if: always()\n", "    name: ci-ok\n",
     "test_ci_queue", "test_the_required_checks_always_report"),
    # The files of fork-changes/ are not read, so a row in one counts for nothing.
    ("scripts/fork_changes.py", '(sorted(folder.glob("*.yaml")) if folder.is_dir() else [])', "[]",
     "test_fork_changes_parts", ("test_a_row_in_a_file_of_the_folder_counts_like_a_row_of_the_list",
                                 "test_a_row_for_a_file_that_no_longer_differs_is_refused_in_the_folder_too",
                                 "test_a_reason_the_list_already_gives_is_refused_and_the_message_names_the_file",
                                 "test_a_line_the_reader_would_skip_is_refused",
                                 "test_tidy_takes_a_repeated_reason_out_of_the_file_that_said_it_second",
                                 "test_two_pull_requests_with_a_file_each_merge_where_two_that_add_to_the_list_conflict")),
    # A line of such a file that is no row is skipped in silence.
    ("scripts/fork_changes.py", "for name, part in found[1:] for m in part_problems(name, part)]",
        "for name, part in found[:0] for m in part_problems(name, part)]",
     "test_fork_changes_parts", "test_a_line_the_reader_would_skip_is_refused"),
    # A scheduled run that a person stopped is taken for a red one, so an issue opens for nothing.
    (N, 'if said == "cancelled" and S.ended_by_limit(text, jobs_of(run["id"])):', 'if said == "cancelled":',
     "test_nightly", "test_a_cancelled_run_opens_nothing_and_closes_nothing"),
    # A job that its time limit ended is taken for one that a person stopped, so nobody hears of it.
    (S, "and minutes(job)[0] >= limit\n", "and minutes(job)[0] > limit\n",
     "test_nightly", "test_a_run_its_time_limit_ended_is_red"),
    # Runs without an answer count as green, so a stopped run closes the issue.
    (N, "return bool(red), red", "return True, red",
     "test_nightly", "test_a_cancelled_run_opens_nothing_and_closes_nothing"),
    # A red commit is not tried again, and its skipped run closes the issue as if it were green.
    (N, '"status=success&per_page=1"', '"status=completed&per_page=1"',
     "test_nightly", "test_a_new_commit_a_red_one_and_an_unknown_one_run"),
    # A workflow that the clock starts is on nobody's list.
    ("workflows/nightly.yml", "slow-kernel, ", "", "test_nightly", "test_every_workflow_that_runs_by_the_clock_is_watched"),
    # The long daily job runs whatever the question's answer is.
    ("workflows/windows-tests.yml", " && needs.ready.outputs.go != 'false')", ")",
     "test_nightly", "test_a_long_daily_job_asks_whether_it_is_needed"),
    # No answer skips the long job, and the scheduled run is green.
    ("workflows/windows-tests.yml", "needs.ready.outputs.go != 'false'", "needs.ready.outputs.go == 'true'",
     "test_nightly", "test_a_question_that_crashes_is_red_and_only_a_no_skips_the_job"),
    # A crash of the question is hidden by the program that prints its answer.
    ("workflows/crypto-proofs.yml", "        shell: bash   # with pipefail, so a crash of the question is red\n", "",
     "test_nightly", "test_a_question_that_crashes_is_red_and_only_a_no_skips_the_job"),
    # A compiler is found under sources that it was not built from.
    ("scripts/compiler_key.py", 'FOLDERS = ("antt", "rattle", "x86-model")', 'FOLDERS = ("antt", "rattle")',
     "test_compiler_key.Key", "test_the_key_changes_with_a_source_and_not_with_a_page"),
    ("workflows/crypto-proofs.yml", "key: ${{ steps.sources.outputs.key }}",
     "key: compiler-Linux-${{ hashFiles('rattle/**', 'x86-model/**') }}",
     "test_compiler_key.Workflows", "test_every_compiler_in_the_cache_has_this_key"),
    # A push that changes antt leaves main without a compiler of its own.
    ("workflows/bootstrap.yml", '      - "antt/**"\n', "",
     "test_compiler_key.Workflows", "test_a_push_starts_the_build_for_exactly_the_sources"),
    # A unit test of a crate that fails leaves the job green.
    ("../rattle/tests/checks/run.py", "    if run.returncode:\n", "    if run.returncode > 1:\n",
     "test_crate_checks", "test_a_failed_function_is_named_and_fails_the_run"),
    # A compiler that prints more than it should passes an errors_test.
    ("../rattle/tests/checks/run.py", "if run.stderr != expected:", "if expected not in run.stderr:",
     "test_crate_checks", "test_a_message_with_a_line_too_many_fails_the_run"),
    # Without the computed sources, the tests of 30 crates of the compiler are left out and nobody sees it.
    ("../rattle/tests/checks/builder.py", 'raise Failure(f"its source', 'raise Unsupported(f"its source',
     "test_crate_checks", "test_a_computed_source_that_is_not_there_fails_the_run"),
    # The programs are built with whatever compiler is in the cache, and fail for want of a newer one.
    ("workflows/rattle-programs.yml", "          fail-on-cache-miss: true\n", "          restore-keys: compiler-Linux-\n",
     "test_compiler_key.Workflows", "test_the_programs_run_only_with_the_compiler_of_these_sources"),
    # With an empty cache the job would build from source until its time is up.
    ("scripts/bootstrap_half.py", "elif compiler.is_file():", "elif True:",
     "test_bootstrap_half.Given", "test_without_a_compiler_nothing_is_built"),
    # A compiler of a commit that is not on main is found as main's.
    ("workflows/prove-crates.yml", "      name: trial\n", "      name: key\n",
     "test_compiler_key.Workflows", "test_main_keeps_its_own_compiler_and_no_trial"),
    # A machine that died, or a crate it never reached, is not in the report.
    ("scripts/prove_crates.py", "return {crate: found.get(crate, nothing) for group in machines(crates) for crate in group}",
     "return found",
     "test_prove_crates.Report", "test_a_machine_that_died_is_listed_and_red"),
    # The proofs of another commit count.
    ("scripts/prove_crates.py", 'if file["commit"] != commit:', "if False:",
     "test_prove_crates.Report", "test_a_result_of_another_commit_is_none"),
    # A proof that Bazel never ran counts as passed.
    ("scripts/prove_crates.py", "    if status == 0:\n", "    if status not in (1, 3):\n",
     "test_prove_crates.Prove", "test_only_a_proof_that_ran_and_held_has_passed"),
    # A crate with `proved = False` is given to Bazel as if it had a theorem, and is called failed.
    ("scripts/prove_crates.py", 'if ask(bazel, workspace, crate, f"attr(proved, 0, {label})").strip():', "if False:",
     "test_prove_crates.Prove", "test_a_crate_without_proofs_is_not_called_failed"),
    # A program is given to a theorem_test, which takes only a library, so its proof is never tried.
    ("scripts/prove_crates.py", 'if kind == "_binary":', "if False:",
     "test_prove_crates.Prove", "test_a_program_is_proved_by_its_verdict"),
    # Whatever stops Bazel before the crate's own proof is called a failed proof.
    ("scripts/prove_crates.py", "if status == 3 or re.search(", "if status in (1, 3) or re.search(",
     "test_prove_crates.Prove", "test_a_proof_that_was_not_tried_is_not_called_failed"),
    # A fork's commit writes the cache that every branch reads.
    ("scripts/prove_crates.py", "if ref == MAIN and not git(", "if False and not git(",
     "test_prove_crates.Plan", "test_a_forks_commit_never_runs_on_main"),
    # A file that a fork's pull request made is taken for the commit's compiler.
    ("scripts/source_build.py", "if not own or run", "if run",
     "test_source_build.Find", "test_a_run_that_does_not_count_is_passed_over"),
    # The compiler that was found is built over by the last one's.
    ("workflows/last-compiler.yml", "        if: steps.source.outputs.run == ''\n", "",
     "test_source_build.Workflow", "test_the_cache_and_the_build_are_only_for_a_commit_without_one"),
    # The owned reason of a file is dropped again, so a first-time contributor's CI run is approved
    # for a workflow or another owned path.
    (G, 'reasons |= r & {"owned", "mode", "binary", "invisible", "opaque", "path", "size"}',
        'reasons |= r & {"mode", "binary", "invisible", "opaque", "path", "size"}',
     "test_automerge_gate", ("test_ci_approval_refused_for_a_workflow_edit",
                             "test_ci_approval_refused_for_every_owned_path")),
    # An error in another folder of the same name is taken for the planted file, and dropped.
    ("scripts/model_checks.py",
     "    found = {posixpath.normpath(f) for f in ERROR.findall(said)}\n"
     "    return sorted(f for f in found if f != planted)",
     "    found = {posixpath.basename(f) for f in ERROR.findall(said)}\n"
     "    return sorted(f for f in found if not f.endswith(planted) and not planted.endswith(f))",
     "test_model_checks", "test_an_error_in_another_folder_with_the_same_name_is_seen"),
]


def apply(base, rel, old, new):
    path = base / ".github" / rel
    text = path.read_text()
    if text.count(old) != 1:
        raise SystemExit(f"ci-controls: the text of a control on {rel} occurs {text.count(old)} times, not once; repair the control")
    path.write_text(text.replace(old, new, 1))


RESULT = re.compile(r"^(FAIL|ERROR): (\w+) \(", re.M)


def run(control):
    rel, old, new, module, test = control
    with tempfile.TemporaryDirectory(prefix="ci-controls-") as tmp:
        base = pathlib.Path(tmp)
        shutil.copytree(ROOT / ".github", base / ".github",
                        ignore=shutil.ignore_patterns("__pycache__"))
        shutil.copy2(ROOT / "GC.yaml", base / "GC.yaml")  # ci_queue.py reads its limits there
        shutil.copy2(ROOT / "MAINTAINERS", base / "MAINTAINERS")  # pr_box.py asks who is a core maintainer
        shutil.copy2(ROOT / "MISTAKES.yaml", base / "MISTAKES.yaml")  # test_mistakes.py reads the real file
        shutil.copytree(ROOT / "docs/templates", base / "docs/templates",
                        ignore=shutil.ignore_patterns("__pycache__"))  # root_yaml.py reads with its reader
        shutil.copy2(ROOT / "AGENTS.md", base / "AGENTS.md")  # test_check_branch.py reads the rules for maintainers
        (base / "stack").mkdir()
        for name in ("test.sh", "reach.sh", "rattle.sh"):  # stack_scope.py, test_stack_controls.py and test_rustc_uses.py read them
            shutil.copy2(ROOT / "stack" / name, base / "stack" / name)
        for source in (ROOT / "stack").rglob("*.py"):
            copy = base / source.relative_to(ROOT)
            copy.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source, copy)
        example = "stack/ui-web/examples/settings.rs"  # test_stack_browser.py plants its bug there
        (base / example).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / example, base / example)
        shutil.copytree(ROOT / "rattle/tests/checks", base / "rattle/tests/checks",
                        ignore=shutil.ignore_patterns("__pycache__"))  # test_crate_checks.py runs it
        shutil.copytree(ROOT / "tools/maintainer", base / "tools/maintainer",
                        ignore=shutil.ignore_patterns("__pycache__"))  # test_land_pr.py runs the landing script
        shutil.copy2(ROOT / "tools/check.py", base / "tools/check.py")  # test_check.py and test_tracked_binaries.py read it
        apply(base, rel, old, new)
        out = subprocess.run(
            [sys.executable, "-B", "-m", "unittest", module],
            cwd=base / ".github" / "scripts", capture_output=True, text=True, timeout=600,
        )
    return verdict(module, out)


def verdict(module, out):
    """The tests of module that failed and those that errored, from the finished process out.

    Tests that something ended from outside, such as a Mac short of memory,
    say nothing about any planted bug, so the script stops there.
    """
    if out.returncode < 0:
        raise SystemExit(f"ci-controls: {module} was ended from outside by signal {-out.returncode}, "
                         "so this run says nothing about the planted bugs; run it again")
    found = RESULT.findall(out.stderr)
    fails = {name for what, name in found if what == "FAIL"}
    errors = {name for what, name in found if what == "ERROR"}
    if out.returncode != 0 and not found:
        errors = {"(the module did not run: " + (out.stderr.strip().splitlines() or ["?"])[-1] + ")"}
    return fails, errors


def names(test):
    return "+".join(test) if isinstance(test, tuple) else test


def main(argv):
    if "--list" in argv:
        for rel, _, _, module, test in CONTROLS:
            print(f"{rel}: {module}.{names(test)}")
        return 0
    bad = 0
    for control in CONTROLS:
        rel, _, _, module, test = control
        fails, errors = run(control)
        want = set(test) if isinstance(test, tuple) else {test}
        if fails == want and not errors:
            print(f"caught  {module}.{names(test)}")
            continue
        bad += 1
        why = "no test failed" if not fails and not errors else \
            f"failed {sorted(fails)}, errored {sorted(errors)}"
        print(f"MISSED  {module}.{names(test)} ({rel}): {why}")
    print(f"ci-controls: {len(CONTROLS) - bad} of {len(CONTROLS)} caught")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
