#!/usr/bin/env bash
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

# Run the cross-system benchmarks (bench/cross/README.md): the conversion/evaluation cases (gen.py)
# and the elaboration files (gen_elab.py).
#
#   run.sh CASE_DIR OUT_TSV REPS [case …]
#
# CASE_DIR is gen.py's or gen_elab.py's output directory. Systems are taken from the environment — set the ones
# to run, by absolute path: ANTT=…/antt  LEAN=…/lean  AGDA=…/agda  SMALLTT=…/smalltt-load.sh
# (the wrapper beside this script, with SMALLTT_BIN exported — smalltt itself is interactive).
# LEAN_FLAGS and AGDA_FLAGS are passed through (e.g. LEAN_FLAGS=--tstack=16000000: Lean's default
# thread stack is too small for NatConv); ANTT_FLAGS too, defaulting to a lifted step limit
# (--no-cache --step-limit 1000000000000): the larger cases are tens to hundreds of millions of kernel steps
# by design, many of them past the checker's default of fifty million.
# Every (system, case) is run REPS times, round-robin over cases so that drift on the machine is
# spread across cases rather than loaded onto one; each run is a fresh process under
# /usr/bin/time, appended to OUT_TSV as
#   system  case  rep  wall_s  user_s  sys_s  maxrss_kb  exit  load1  detail
# (load1 = the 1-minute load average just before the run, so that runs taken while the shared
# machine was busy can be told apart)
# where exit 124 means the run hit TIMEOUT (seconds, default 600), MEMCAP_GB (if set) caps each
# benchmarked process's resident memory (rsscap.sh; a capped run exits 137), and detail is the system's own
# summary line when it prints one. This is whole-process time: start-up, prelude, the one test
# definition, and whatever the system does afterward (Agda serializes an interface; Lean compiles
# definitions); the cost of the test definition is this minus the same for base.*. Agda's
# interface directory is removed before each of its runs so that every run type-checks rather
# than reloads a cached interface.
set -u
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
[[ $# -ge 3 ]] || { sed -n '/^# Run the cross-system/,/^set -u/{/^#/p;}' "$0"; exit 2; }
# absolute, because the Agda runs cd into the case directory before appending their row
CASE_DIR=$(realpath -e "$1") || exit 2; OUT=$(realpath -m "$2"); REPS=$3; shift 3
TIMEOUT=${TIMEOUT:-600}
# (--no-cache: --step-limit alone leaves the cache on, and a repetition would time a warm one)
read -r -a antt_flags <<< "${ANTT_FLAGS---no-cache --step-limit 1000000000000}"
read -r -a lean_flags <<< "${LEAN_FLAGS:-}"; read -r -a agda_flags <<< "${AGDA_FLAGS:-}"
cases=("$@")
if [[ ${#cases[@]} -eq 0 ]]; then
  # every case any system has a file for (base first); a system without a file for a case skips it
  mapfile -t cases < <(echo base; cd "$CASE_DIR" && find . -maxdepth 2 -type f \( -name '*.antt' -o -name '*.lean' -o -name '*.agda' -o -name '*.stt' \) -printf '%f\n' \
               | sed -E 's/\.(core\.antt|antt|lean|agda|stt)$//' | grep -vE '^(base|all|Lib)$|_rfl$|^negpath|^BoolBench' | sort -uV)
  # (Lean's `rfl` spelling of ForceTree, forcetN_rfl, runs for minutes a case: name those cases
  # explicitly to run them)
fi
# the main-thread stack limit, lifted for every system alike (Kovács ran Lean this way); antt's
# kernel thread and Lean's --tstack workers size their own stacks regardless
ulimit -s unlimited 2>/dev/null || true
trap 'exit 130' INT   # ^C stops the loop after the current run (timeout shields the run itself)
tmp=$(mktemp)
# Fail before any benchmark runs if the rows have nowhere to go: a typo'd OUT otherwise
# discards the whole run and still prints "wrote $OUT".
: >>"$OUT" || { echo "cannot write $OUT" >&2; exit 2; }
[[ -s "$OUT" ]] || printf 'system\tcase\trep\twall_s\tuser_s\tsys_s\tmaxrss_kb\texit\tload1\tdetail\n' > "$OUT" \
  || { echo "cannot write $OUT" >&2; exit 2; }

one() { # system case rep -- cmd…
  local sys=$1 c=$2 rep=$3; shift 3
  local log; log=$(mktemp)
  local load1; load1=$(cut -d' ' -f1 /proc/loadavg)
  # MEMCAP_GB caps the benchmarked process's resident memory (rsscap.sh, beside this script) so
  # that a runaway system is killed (exit 137) instead of growing to the machine's limit
  local cap=(); [[ -n "${MEMCAP_GB:-}" ]] && cap=(bash "$HERE/rsscap.sh" "$MEMCAP_GB")
  /usr/bin/time -f '%e\t%U\t%S\t%M' -o "$tmp" timeout -k 30 "$TIMEOUT" "${cap[@]}" "$@" > "$log" 2>&1
  local ec=$?
  local detail; detail=$(grep -m1 -E 'µs of admission|declaration\(s\) admitted|elaborated in|elaboration time|Total ' "$log" | tr '\t' ' ' | head -c 200)
  # a run that was supposed to accept and did not is recorded, loudly
  if [[ $ec -ne 0 ]] && [[ $ec -ne 124 ]]; then detail="FAILED: $(tail -3 "$log" | tr '\n\t' '  ' | head -c 300)"; fi
  # time -o writes a leading "Command exited with non-zero status" line on failure; keep the last line
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$sys" "$c" "$rep" "$(tail -1 "$tmp")" "$ec" "$load1" "$detail" >> "$OUT"
  rm -f "$log"
}

for rep in $(seq 1 "$REPS"); do
  for c in "${cases[@]}"; do
    # antt: a core-format case (conv_eval) or a surface one (the elaboration benchmarks)
    for f in "$CASE_DIR/antt/$c.core.antt" "$CASE_DIR/antt/$c.antt"; do
      if [[ -n "${ANTT:-}" ]] && [[ -f "$f" ]]; then one antt "$c" "$rep" "$ANTT" check "${antt_flags[@]}" "$f"; break; fi
    done
    if [[ -n "${SMALLTT:-}" ]] && [[ -f "$CASE_DIR/smalltt/$c.stt" ]]; then
      one smalltt "$c" "$rep" "$SMALLTT" "$CASE_DIR/smalltt/$c.stt"; fi
    if [[ -n "${LEAN:-}" ]] && [[ -f "$CASE_DIR/lean/$c.lean" ]]; then
      one lean "$c" "$rep" "$LEAN" "${lean_flags[@]}" "$CASE_DIR/lean/$c.lean"; fi
    if [[ -n "${AGDA:-}" ]] && [[ -f "$CASE_DIR/agda/$c.agda" ]]; then
      rm -rf "$CASE_DIR/agda/_build" "$CASE_DIR/agda/$c.agdai"   # 2.8 writes FILE.agdai beside a project-less file
      (cd "$CASE_DIR/agda" && one agda "$c" "$rep" "$AGDA" "${agda_flags[@]}" "$c.agda")
    fi
  done
done
rm -f "$tmp"
echo "wrote $OUT"
