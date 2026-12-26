#!/bin/bash
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
#
# rattle.sh PACKAGE [CRATE...]: builds the crates of stack/ with the Rattle compiler, and runs their tests.
#
# test.sh does the same with rustc. This one is for the compiler that Rattle is: the stack is written in
# Rattle's Rust dialect (its .rs files), which rustc reads too, so what rustc builds and Rattle refuses, or
# builds and runs differently, is a fault in one of them, and this finds it.
#
# PACKAGE is a folder with rattle (the compiler) and std/ (the standard library, built: core.rti,
# core.rtc, core.rtg and core.rts for each of its seven crates): rattle-std.sh makes one from a compiler. Nothing is
# proved: every build is --unproved, so run this in a sandbox and trust no result as a theorem. No Bazel and no network.
# .github/scripts/rattle_compiler.py fetch gets the compiler that CI uses, and calls rattle-std.sh.
# STACK_OUT names the folder for the outputs (default: a new one). STACK_JOBS (a positive integer, default 4) is how many
# crates run their tests side by side, STACK_TEST_TIMEOUT (default 60) the seconds that one test may take.
#
# For each crate, in the order of test.sh: its library, then its tests, then each test in a process of its
# own (the harness of rattle/bazel/harness, as the Bazel rule rattle_test runs it), and the programs
# (src/main.rs) of the crates that have one. notes is also started and asked for /health.
#
# controls.py tests one planted change at a time, and uses the three variables of test.sh to rebuild only what the
# change can reach. STACK_BUILD_ONLY=1 builds every library and runs no tests and no programs (the clean build).
# STACK_REUSE=DIR takes a library from DIR, the STACK_OUT of a clean build, unless its folder is STACK_DIRTY or it
# depends on a rebuilt one; of the others it builds only those that the crates named on the command line use.
# A crate named there must be rebuilt: when the change cannot reach it, the run fails instead of testing the clean
# code. reach.sh makes that choice, for this script and for test.sh.
# STACK_PROGRAMS names further programs to build on these libraries, as $STACK_OUT/asked/NAME (reach.sh says how); a
# relative SOURCE is one in stack/. They are built also with STACK_BUILD_ONLY, and one that does not build is an error.
#
# What does not pass yet is listed below, each with its reason. The list has to stay true in both directions:
# a crate or a test that fails and is not listed is an error, and one that is listed and passes is an error,
# so whoever fixes it also deletes its line. The exit status is 0 only when both hold.
set -uo pipefail
cd "$(dirname "$0")"

# ---- what does not pass yet: "crate|reason" or "crate::path::of::the_test|reason" ----------------------

# Left out, and not in the lists below: a test or module under `#[cfg(panic = "unwind")]` is in the build with rustc
# and not in the build with Rattle, whose `panic` is "abort". The script does not check this list; whoever makes one
# of them work under Rattle deletes its attribute and its line here.
#   ui: tests::html::translated_html_compiles_and_renders_back_to_the_same_page,
#       tests::markup::a_misspelled_name_is_a_compile_error_at_the_markup,
#       tests::props::a_missing_required_prop_is_a_compile_error_and_a_missing_optional_one_is_not
#       (they run rustc with std::process::Command, which Rattle's std does not have)
#   server: tests::h2::a_connection_that_waits_for_window_holds_no_more_for_what_the_client_goes_on_to_send
#       (its counting allocator needs std::alloc::GlobalAlloc, which Rattle's std does not have)
#   ui-state: tests::mapped, the whole module
#       (its signals have the type `Mapped<User, str>`, and Rattle refuses `str` as a type argument there)
#   bindgen: tests::a_program_calls_c_through_the_written_module (runs rustc)
#   cbindgen: tests::a_c_program_calls_the_crate_through_the_header (runs rustc)
#   rpc: tests::a_client_build_holds_no_server_body (runs rustc) and
#       form::tests::a_form_with_a_file_reaches_the_function_the_same_with_or_without_a_script (runs node),
#       both with std::process::Command
#   crypto: each NAME::proved::text_is_that_of_NAME_rt but sha256's (they read a file outside src/ with include_str!)

# The library does not build. Its dependents are not built either, and are not listed.
KNOWN_LIBRARY=(
  "lsp|Rattle's std::process::Stdio is not made from a File, so a child's output cannot go to one"
)

# The library builds, but its tests do not.
KNOWN_TESTS_DO_NOT_BUILD=(
  "https|they talk to openssl through the pipes of std::process::Child, which Rattle's std does not have"
  "gpu|it calls the driver's functions, and Rattle links a call of foreign code only into a program with an --image"
)

# The library builds, but its program does not.
KNOWN_PROGRAM=(
  "gpu|it calls the driver's functions, and Rattle links a call of foreign code only into a program with an --image"
)

# The test builds and runs, and fails.
KNOWN_TEST_FAILS=(
  "jobs::tests::a_queue_retries_failures_with_doubling_waits_and_shuts_down_gracefully|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "log::tests::a_writer_that_panics_is_a_lost_line_and_the_sink_goes_on|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "log::tests::a_5xx_is_an_error_line_and_a_panic_is_500_and_goes_on_to_the_server|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "middleware::tests::layers_see_a_404_and_a_405_and_a_panic_skips_them|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "server::tests::a_panicking_handler_gets_500|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "server::tests::the_server_answers_over_a_real_socket_and_survives_a_panic|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "server::tests::a_panicking_handler_closes_the_connection|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "server::tests::a_streamed_body_that_fails_is_cut_with_no_end_and_the_connection_closes|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "server::tests::a_failure_in_the_first_piece_gives_a_clean_500_not_a_cut_200|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "server::tests::switch::a_101_hands_the_socket_over_with_the_bytes_read_past_the_request|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "ui_live::tests::a_handler_that_panics_ends_only_its_session|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "metrics::tests::a_check_that_panics_fails_alone_and_runs_again_next_time|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "metrics::tests::requests_are_counted_and_timed_by_method_route_pattern_and_status|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "client::pool::tests::a_poisoned_idle_lock_is_recovered|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "telemetry::tests::a_sign_function_that_panics_ends_only_the_exporter|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "cloud_jobs::tests::a_job_that_fails_comes_back_after_a_wait_that_doubles|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "runtime::tests::executor::a_panic_fails_only_its_task|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "server::tests::head_errors_send_no_body|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "server::tests::h2::the_server_answers_errors_as_over_http_1|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "server::tests::tunnel::a_handler_that_panics_has_its_stream_reset_and_its_bytes_released|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "server::tests::asynch::a_streamed_response_gets_the_answer_of_the_thread_mode|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "server::tests::asynch::a_panicking_handler_gets_500_and_the_server_keeps_serving|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "server::tests::asynch::a_head_request_gets_no_body_after_a_panicking_handler|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "server::tests::asynch::a_101_hands_the_socket_over_and_a_switch_that_cannot_be_served_is_refused|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "server::tests::transport::a_connection_that_fails_to_set_up_is_closed_unanswered_counted_and_leaves_its_place|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "ui_desktop::tests::tasks::work_that_panics_is_an_answer|a panic aborts the process under Rattle, so catch_unwind catches nothing"
  "app::tests::a_packaged_app_has_the_program_its_icon_and_its_files|it starts a process, which Rattle's std does not do yet"
  "app::tests::bash_completes_commands_options_folders_and_shells|it starts a process, which Rattle's std does not do yet"
  "app::tests::deb::dpkg_reads_the_package_and_its_program_runs|it starts a process, which Rattle's std does not do yet"
  "app::tests::rpm::rpm_reads_the_package|it starts a process, which Rattle's std does not do yet"
  "docs::tests::a_search_finds_names_the_best_match_first|it starts a process, which Rattle's std does not do yet"
  "bindgen::tests::the_c_compiler_agrees_with_every_layout_and_constant|it starts a process, which Rattle's std does not do yet"
  "bindgen::tests::an_array_without_a_length_has_its_place_and_its_element_checked|it starts a process, which Rattle's std does not do yet"
  "bindgen::tests::a_header_of_includes_alone_asks_for_the_files_that_declare|it starts a process, which Rattle's std does not do yet"
  "jobs::durable_tests::a_queue_left_by_a_dead_process_can_be_opened|it starts a process, which Rattle's std does not do yet"
  "jobs::durable_tests::a_refused_queue_keeps_no_lock_while_children_start|it starts a process, which Rattle's std does not do yet"
  "server::tests::asynch::switched_connections_have_their_own_limit_and_do_not_count_in_the_connection_limit|it starts a process, which Rattle's std does not do yet"
  "server::tests::asynch::a_stop_ends_every_waiting_connection_whatever_their_number|it starts a process, which Rattle's std does not do yet"
  "server::tests::asynch::two_thousand_idle_connections_and_active_requests_are_served_by_a_fixed_number_of_threads|it starts a process, which Rattle's std does not do yet"
  "serverless::tests::edge::the_node_function_starts_the_program_and_never_lets_a_failed_event_go_on|it starts a process, which Rattle's std does not do yet"
  "ui_state::tests::selector::selecting_among_ten_thousand_rows_rerenders_only_the_two_that_change|a component that two functions render has two ids under Rattle, one for each (#1165)"
)
# ---------------------------------------------------------------------------------------------------------

# folder:crate_name:dependencies (comma separated crate names), in build order: the list of test.sh
CRATES=()
while IFS=: read -r folder name deps; do CRATES+=("$folder:$name:$deps"); done < <(sed -n '/^CRATES=(/,/^)/p' test.sh | grep '"' | tr -d ' "')

if [ $# -lt 1 ] || [ ! -x "$1/rattle" ] || [ ! -f "$1/std/std.rti" ]; then
  echo "usage: rattle.sh PACKAGE [CRATE...]   (PACKAGE holds rattle and std/)" >&2
  exit 2
fi
package=$(cd "$1" && pwd)
shift
for crate in "$@"; do
  for spec in "${CRATES[@]}"; do
    [[ ${spec%%:*} == "$crate" ]] && continue 2
  done
  printf 'rattle.sh: unknown crate %q\n' "$crate" >&2
  exit 2
done
want=" $* "
if [ -n "${STACK_BUILD_ONLY:-}" ] && [ -n "${STACK_REUSE:-}" ]; then
  echo "rattle.sh: STACK_BUILD_ONLY makes a clean build, and STACK_REUSE takes one: give one of them" >&2
  exit 2
fi
reuse=
if [ -n "${STACK_REUSE:-}" ] && ! reuse=$(cd "$STACK_REUSE/lib" 2> /dev/null && cd .. && pwd); then
  printf 'rattle.sh: STACK_REUSE=%q holds no clean build\n' "$STACK_REUSE" >&2
  exit 2
fi

jobs_limit=${STACK_JOBS:-4}
if ! [ "$jobs_limit" -gt 0 ] 2>/dev/null; then
  echo "rattle.sh: STACK_JOBS must be a positive integer" >&2
  exit 2
fi

rattle=$package/rattle
std=$package/std
libraries=core,os,access,heap,global,alloc,std
harness_source=$(cd ../rattle/bazel/harness && pwd)
out=$(realpath -m "${STACK_OUT:-$(mktemp -d)}")
mkdir -p "$out"/{lib,tests,run,log,harness,programs}
cp "$harness_source/plain.rt" "$harness_source/protocol.rt" "$out/harness/"
here=$(pwd)

declare -A folder_of deps_of
for spec in "${CRATES[@]}"; do
  IFS=: read -r folder name deps <<< "$spec"
  folder_of[$name]=$folder
  deps_of[$name]=$deps
done

# The interface options for a crate: the standard library's, and each direct dependency's from $2.
interfaces() {
  local name=$1 where=$2 dep
  for dep in core alloc std; do printf '%s\n' --interface "$std/$dep.rti" --codegen-interface "$std/$dep.rtc"; done
  for dep in ${deps_of[$name]//,/ }; do printf '%s\n' --interface "$where/$dep.rti" --codegen-interface "$where/$dep.rtc"; done
}

# The crates below one, in build order, without it.
below_seen=
below_walk() {
  local dep
  for dep in ${deps_of[$1]//,/ }; do below_walk "$dep"; done
  [[ " $below_seen " == *" $1 "* ]] || below_seen+=" $1"
}
below() { below_seen=; below_walk "$1"; local c; for c in $below_seen; do [ "$c" = "$1" ] || echo "$c"; done; }

# build_crate NAME ROOT WHERE [--tests]: interface, bodies and object of one crate into WHERE
build_crate() {
  local name=$1 root=$2 where=$3 tests=${4:-} dep
  local common=(--library-crates "$libraries" --crate-name "$name" ${tests:+$tests})
  local opts=(); mapfile -t opts < <(interfaces "$name" "$out/lib")
  local exports=() lib; for lib in ${libraries//,/ }; do exports+=("$std/$lib.rtg"); done
  for dep in $(below "$name"); do exports+=("$out/lib/$dep.rtg"); done
  mkdir -p "$where"
  "$rattle" interface "${common[@]}" --output "$where/$name.rti" --codegen-output "$where/$name.rtc" "${opts[@]}" "$root" &&
  "$rattle" bodies "${common[@]}" --output "$where/$name.rtb" --export-output "$where/$name.rtg" "${opts[@]}" "$root" &&
  "$rattle" object "${common[@]}" --output "$where/$name.rto" "$where/$name.rtb" "${exports[@]}" &&
  ln -sfn "$name.rto" "$where/$name.rts"
}

# link_program NAME ROOT DIRECT_DEPENDENCIES [TESTS_CRATE_DIR [FOLDER]]: a program (or harness) crate NAME, linked to
# every crate below, into FOLDER of the outputs (programs, unless it is given)
link_program() {
  local name=$1 root=$2 direct=$3 tested=${4:-} into=$out/${5:-programs} dep lib
  local common=(--library-crates "$libraries" --crate-name "$name") opts=() exports=() objects=() seen=
  for lib in core alloc std; do opts+=(--interface "$std/$lib.rti" --codegen-interface "$std/$lib.rtc"); done
  for lib in ${libraries//,/ }; do exports+=("$std/$lib.rtg"); objects+=("$std/$lib.rts"); done
  for dep in $direct; do
    local where=$out/lib; [ "$dep" = "$tested" ] && where=$out/tests
    opts+=(--interface "$where/$dep.rti" --codegen-interface "$where/$dep.rtc")
    for lib in $(below "$dep") "$dep"; do
      [[ " $seen " == *" $lib "* ]] && continue
      seen+=" $lib"
      where=$out/lib; [ "$lib" = "$tested" ] && where=$out/tests
      exports+=("$where/$lib.rtg"); objects+=("$where/$lib.rts")
    done
  done
  "$rattle" interface "${common[@]}" --output "$into/$name.rti" --codegen-output "$into/$name.rtc" "${opts[@]}" "$root" &&
  "$rattle" bodies "${common[@]}" --output "$into/$name.rtb" --export-output "$into/$name.rtg" "${opts[@]}" "$root" &&
  "$rattle" object "${common[@]}" --output "$into/$name.rto" "$into/$name.rtb" "${exports[@]}" &&
  "$rattle" link --unproved "${common[@]}" --output "$into/$name" "${objects[@]}" "$into/$name.rto"
}

first_error() { grep -m1 '^error' "$1" | cut -c1-200; }
# The crates whose tests and programs are asked for: none in a build of the libraries alone.
selected() { [ -z "${STACK_BUILD_ONLY:-}" ] && { [ -z "${want// /}" ] || [[ $want == *" $1 "* ]]; }; }

# ---- the libraries, in order ------------------------------------------------------------------------------
source ./reach.sh
asked_programs rattle.sh
for i in "${!asked_names[@]}"; do
  if [ -n "${asked_options[i]}" ]; then
    printf 'rattle.sh: STACK_PROGRAMS: %s has options (%s), and Rattle takes none for a program yet\n' "${asked_names[i]}" "${asked_options[i]//$'\t'/ }" >&2
    exit 2
  fi
done
needed=$(needed_crates)
# take_clean NAME: the library as the clean build left it: what that build said of it, and its files when it was built
take_clean() {
  cp "$reuse/log/$1.lib"* "$out/log/" || return
  [ "$(cat "$out/log/$1.lib")" != ok ] || ln -sf "$reuse/lib/$1".* "$out/lib/"
}
echo "== libraries"
for spec in "${CRATES[@]}"; do
  IFS=: read -r folder name deps <<< "$spec"
  if ! must_rebuild rattle.sh "$folder" "$name" "$deps"; then
    if ! take_clean "$name" 2> /dev/null; then
      printf 'rattle.sh: STACK_REUSE=%q holds no clean build of %s\n' "$STACK_REUSE" "$name" >&2
      exit 2
    fi
    continue
  fi
  # With a clean build to take from, the rebuilt libraries that no named crate uses are left out. Without one, every
  # library is built and judged, whatever is named.
  if [ -n "$reuse" ] && [ -n "${want// /}" ] && [[ $needed != *" $name "* ]]; then continue; fi
  blocked=
  for dep in ${deps//,/ }; do
    [ "$(cat "$out/log/$dep.lib" 2>/dev/null)" = ok ] || blocked=$dep
  done
  if [ -n "$blocked" ]; then
    echo "blocked:$blocked" > "$out/log/$name.lib"; echo "  $folder: not built, since $blocked did not build"; continue
  fi
  if build_crate "$name" "$here/$folder/src/lib.rs" "$out/lib" > "$out/log/$name.lib.log" 2>&1; then
    echo ok > "$out/log/$name.lib"; echo "  $folder: ok"
  else
    echo failed > "$out/log/$name.lib"; echo "  $folder: FAILED: $(first_error "$out/log/$name.lib.log")"
  fi
done

# ---- one crate's tests: build with --tests, list, build the harness, run each test -----------------------
run_crate() {
  local folder=$1 name=$2 deps=$3 id test expected text status reason passed=0 failed=0
  local log=$out/log/$name
  [ "$(cat "$out/log/$name.lib")" = ok ] || { echo "no library" > "$log.tests"; return; }
  if ! build_crate "$name" "$here/$folder/src/lib.rs" "$out/tests" --tests > "$log.tests.log" 2>&1; then
    echo "failed to build" > "$log.tests"; first_error "$log.tests.log" >> "$log.tests"; return
  fi
  local opts=(); mapfile -t opts < <(interfaces "$name" "$out/lib")
  if ! "$rattle" test-list --library-crates "$libraries" --crate-name "$name" --tests --output "$log.list" "${opts[@]}" "$here/$folder/src/lib.rs" > "$log.list.log" 2>&1; then
    # A crate whose tests are all for other systems (foreign) has none to run.
    if grep -qxF "error: \`$name\` has no tests" "$log.list.log"; then : > "$log.results"; echo ran > "$log.tests"; return; fi
    echo "failed to list" > "$log.tests"; first_error "$log.list.log" >> "$log.tests"; return
  fi
  if ! link_program "${name}_tests" "$out/harness/plain.rt" "$name" "$name" > "$log.harness.log" 2>&1; then
    echo "failed to link the harness" > "$log.tests"; first_error "$log.harness.log" >> "$log.tests"; return
  fi
  : > "$log.results"
  while read -r id test expected text; do
    if [ "$expected" = ignored ]; then echo "ignored $test" >> "$log.results"; continue; fi
    status=0
    { timeout "${STACK_TEST_TIMEOUT:-60}" "$out/programs/${name}_tests" "$id" < /dev/null > "$log.$id.out" 2>&1; } 2> /dev/null || status=$?
    reason=
    case $status in
      50) ;;
      132) reason=panicked ;;
      133) reason="ran out of room" ;;
      124) reason="timed out" ;;
      51) reason="returned an error" ;;
      *) reason="status $status" ;;
    esac
    # #[should_panic]: a panic passes, and with a text, the text has to be in the message (the text is in hexadecimal)
    if [ "$expected" = panics ]; then
      if [ $status = 132 ] && grep -qF -- "$(printf "$(sed 's/../\\x&/g' <<< "$text")")" "$log.$id.out"; then reason=; else reason=${reason:-"did not panic"}; fi
    fi
    if [ -z "$reason" ]; then echo "ok $test" >> "$log.results"; else echo "FAILED $test: $reason" >> "$log.results"; fi
  done < "$log.list"
  echo ran > "$log.tests"
}

echo "== tests"
for spec in "${CRATES[@]}"; do
  IFS=: read -r folder name deps <<< "$spec"
  selected "$folder" || continue
  run_crate "$folder" "$name" "$deps" &
  # a few at a time
  while [ "$(jobs -rp | wc -l)" -ge "$jobs_limit" ]; do wait -n; done
done
wait

# ---- programs ---------------------------------------------------------------------------------------------
echo "== programs"
for spec in "${CRATES[@]}"; do
  IFS=: read -r folder name deps <<< "$spec"
  selected "$folder" || continue
  [ -f "$folder/src/main.rs" ] || continue
  [ "$(cat "$out/log/$name.lib")" = ok ] || continue
  direct="$name ${deps//,/ }"
  if link_program "${name}_main" "$here/$folder/src/main.rs" "$direct" > "$out/log/$name.main.log" 2>&1; then
    echo ok > "$out/log/$name.main"; echo "  $folder: built"
  else
    echo failed > "$out/log/$name.main"; echo "  $folder: FAILED: $(first_error "$out/log/$name.main.log")"
  fi
done

# The programs that STACK_PROGRAMS asks for, each on the named crates, or on every library that was built.
direct=
for spec in "${CRATES[@]}"; do
  IFS=: read -r folder name deps <<< "$spec"
  if [ -n "${want// /}" ]; then
    [[ $want == *" $folder "* ]] && direct+=" $name"
  elif [ "$(cat "$out/log/$name.lib" 2> /dev/null)" = ok ]; then
    direct+=" $name"
  fi
done
for i in "${!asked_names[@]}"; do
  name=${asked_names[i]}
  mkdir -p "$out/asked"
  if link_program "$name" "${asked_sources[i]}" "$direct" "" asked > "$out/log/$name.asked.log" 2>&1; then
    echo ok > "$out/log/$name.asked"; echo "  $name: built"
  else
    echo failed > "$out/log/$name.asked"; echo "  $name: FAILED: $(first_error "$out/log/$name.asked.log")"
  fi
done
if [ "$(cat "$out/log/notes.main" 2>/dev/null)" = ok ]; then
  port=$((20000 + RANDOM % 20000))
  NOTES_DB="$out/run/notes.db" "$out/programs/notes_main" "127.0.0.1:$port" > "$out/log/notes.run" 2>&1 &
  server=$!
  answer=
  for _ in $(seq 1 50); do
    if exec 3<> "/dev/tcp/127.0.0.1/$port" 2> /dev/null; then
      printf 'GET /health HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n' >&3
      answer=$(timeout 5 cat <&3); exec 3>&-
      break
    fi
    sleep 0.1
  done
  kill "$server" 2> /dev/null; wait "$server" 2> /dev/null
  if [[ $answer == "HTTP/1.1 200 OK"* && $answer == *$'\r\n\r\nok' ]]; then echo "  notes: answers GET /health"; echo ok > "$out/log/notes.smoke"
  else echo "  notes: FAILED to answer GET /health: ${answer:0:80}"; echo failed > "$out/log/notes.smoke"; fi
fi

# ---- the verdict ------------------------------------------------------------------------------------------
echo "== results"
problems=0
problem() { echo "ERROR: $*"; problems=$((problems + 1)); }
listed() { local entry; for entry in "${@:2}"; do [ "${entry%%|*}" = "$1" ] && { echo "${entry#*|}"; return 0; }; done; return 1; }

printf '%-14s %-9s %-26s %s\n' crate library tests "passed/failed"
for spec in "${CRATES[@]}"; do
  IFS=: read -r folder name deps <<< "$spec"
  # Every library is judged, chosen or not: when one does not build, the chosen crates that use it were not tested.
  lib=$(cat "$out/log/$name.lib" 2> /dev/null) || continue
  tests=$(head -1 "$out/log/$name.tests" 2> /dev/null || echo "-")
  counts=-
  if reason=$(listed "$name" "${KNOWN_LIBRARY[@]}"); then
    [ "$lib" = failed ] || problem "$name: listed in KNOWN_LIBRARY, but its library is $lib: delete the line if it builds ($reason)"
  else
    # a crate that is blocked by one that does not build is no news: the one below is judged on its own
    [ "$lib" = failed ] && problem "$name: the library does not build and is not listed: $(first_error "$out/log/$name.lib.log")"
  fi
  selected "$folder" || continue
  if [ "$lib" = ok ]; then
    if reason=$(listed "$name" "${KNOWN_TESTS_DO_NOT_BUILD[@]}"); then
      [ "$tests" = ran ] && problem "$name: the tests build and run now: delete it from KNOWN_TESTS_DO_NOT_BUILD ($reason)"
    else
      [ "$tests" = ran ] || problem "$name: the tests did not run and the crate is not listed: $(sed -n 2p "$out/log/$name.tests" 2> /dev/null)"
    fi
  fi
  if [ "$tests" = ran ]; then
    p=$(grep -c '^ok ' "$out/log/$name.results"); f=$(grep -c '^FAILED ' "$out/log/$name.results"); counts="$p/$f"
    while read -r line; do
      test=${line#FAILED }; test=${test%%: *}
      listed "$test" "${KNOWN_TEST_FAILS[@]}" > /dev/null || problem "$test fails and is not listed (see $out/log/$name.results)"
    done < <(grep '^FAILED ' "$out/log/$name.results")
    for entry in "${KNOWN_TEST_FAILS[@]}"; do
      test=${entry%%|*}
      [[ $test == "$name"::* ]] || continue
      if grep -qF "ok $test" "$out/log/$name.results"; then problem "$test passes now: delete it from KNOWN_TEST_FAILS"
      elif ! grep -qF "FAILED $test: " "$out/log/$name.results"; then problem "$test is listed but is not one of the crate's tests"; fi
    done
  fi
  printf '%-14s %-9s %-26s %s\n' "$folder" "${lib/blocked:/blocked by }" "${tests:0:26}" "$counts"
done
for spec in "${CRATES[@]}"; do
  IFS=: read -r folder name deps <<< "$spec"
  selected "$folder" || continue
  [ -f "$out/log/$name.main" ] || continue
  if reason=$(listed "$name" "${KNOWN_PROGRAM[@]}"); then
    [ "$(cat "$out/log/$name.main")" = ok ] && problem "$name: its program builds now: delete it from KNOWN_PROGRAM ($reason)"
  else
    [ "$(cat "$out/log/$name.main")" = ok ] || problem "$name: the program does not build"
  fi
done
for name in ${asked_names[@]+"${asked_names[@]}"}; do
  [ "$(cat "$out/log/$name.asked")" = ok ] || problem "$name: the program that STACK_PROGRAMS asks for does not build: $(first_error "$out/log/$name.asked.log")"
done
[ -f "$out/log/notes.smoke" ] && [ "$(cat "$out/log/notes.smoke")" != ok ] && problem "notes does not answer GET /health"
if [ $problems -ne 0 ]; then echo "rattle.sh: $problems problem(s); outputs are in $out"; exit 1; fi
echo "rattle.sh: everything is as listed (outputs: $out)"
