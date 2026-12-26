#!/usr/bin/env bash
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

# Run the negPath benchmark (bench/cross/README.md) on antt, cctt and cubical Agda.
#
#   run_negpath.sh CASE_DIR CCTT_BENCH_DIR OUT_TSV REPS [n …]      (n defaults to 1000 10000 100000 1000000)
#
# Binaries from the environment, absolute paths: ANTT=… CCTT=… AGDA=…  (unset = skip that system).
# ANTT_FLAGS as in run.sh (default: the step limit lifted — the transport at n = 10⁴ is already
# about a million kernel steps, at 10⁶ a hundred million, past the checker's default of fifty million).
# Rows as run.sh's, with case = <form>_<n>: antt_nf (antt nf FILE tN), antt_conv (check a file
# whose last definition decides the answer by conversion), cctt_nf (cctt FILE nf test: its
# "Normalized in" line is the detail), cctt_elab (cctt FILE on ‹test := val N›: elaboration only,
# which computes nothing — recorded to show that), cctt_conv (cctt FILE on ‹test : val N = false
# := refl›), agda_conv (BoolBenchN.agda: test = refl), and the bases (antt_base: the nf file
# merely checked; cctt_base; agda_base).
set -u
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
[[ $# -ge 4 ]] || { sed -n '/^# Run the negPath/,/^set -u/{/^#/p;}' "$0"; exit 2; }
# absolute, because the cctt and Agda runs cd into their directories before appending their row
CASE_DIR=$(realpath -e "$1") || exit 2; CCTT_BENCH=$(realpath -e "$2") || exit 2; OUT=$(realpath -m "$3"); REPS=$4; shift 4
TIMEOUT=${TIMEOUT:-600}
# (--no-cache: --step-limit alone leaves the cache on, and a repetition would time a warm one)
read -r -a antt_flags <<< "${ANTT_FLAGS---no-cache --step-limit 1000000000000}"
sizes=("$@"); [[ ${#sizes[@]} -eq 0 ]] && sizes=(1000 10000 100000 1000000)
ulimit -s unlimited 2>/dev/null || true   # as run.sh: the same main-thread stack for every system
trap 'exit 130' INT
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
  local detail; detail=$(grep -E 'Normalized in|elaboration time|^λ c\. |^(true|false)$' "$log" | tr '\n\t' '  ' | head -c 200)
  if [[ $ec -ne 0 ]] && [[ $ec -ne 124 ]]; then detail="FAILED: $(tail -3 "$log" | tr '\n\t' '  ' | head -c 300)"; fi
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$sys" "$c" "$rep" "$(tail -1 "$tmp")" "$ec" "$load1" "$detail" >> "$OUT"
  rm -f "$log"
}

for rep in $(seq 1 "$REPS"); do
  if [[ -n "${ANTT:-}" ]]; then one antt antt_base "$rep" "$ANTT" check "${antt_flags[@]}" "$CASE_DIR/antt/negpath_1000_nf.core.antt"; fi
  if [[ -n "${CCTT:-}" ]]; then (cd "$CCTT_BENCH" && one cctt cctt_base "$rep" "$CCTT" negPath_base.cctt); fi
  if [[ -n "${AGDA:-}" ]]; then (cd "$CASE_DIR/agda-cubical" && rm -rf _build && one agda agda_base "$rep" "$AGDA" BoolBenchBase.agda); fi
  for n in "${sizes[@]}"; do
    if [[ -n "${ANTT:-}" ]]; then
      one antt "antt_nf_$n"   "$rep" "$ANTT" nf    "${antt_flags[@]}" "$CASE_DIR/antt/negpath_${n}_nf.core.antt" "t$n"
      one antt "antt_conv_$n" "$rep" "$ANTT" check "${antt_flags[@]}" "$CASE_DIR/antt/negpath_${n}_conv.core.antt"
    fi
    if [[ -n "${CCTT:-}" ]]; then
      (cd "$CCTT_BENCH" && one cctt "cctt_nf_$n" "$rep" "$CCTT" "negPath_${n}_nf.cctt" nf test \
                        && one cctt "cctt_elab_$n" "$rep" "$CCTT" "negPath_${n}_nf.cctt")
      # cctt's conversion spelling took about a minute and ≈60 GB resident at n = 10⁴
      # and was killed at a 256 GiB limit at 10⁵: CCTT_CONV_MAX_N (default 10⁴ — lower it, or set
      # MEMCAP_GB, on a machine with less memory than that) caps it rather than the OOM killer
      if [[ "$n" -le "${CCTT_CONV_MAX_N:-10000}" ]]; then (cd "$CCTT_BENCH" && one cctt "cctt_conv_$n" "$rep" "$CCTT" "negPath_${n}_conv.cctt"); fi
    fi
    # AGDA_MAX_N caps Agda's sizes (its larger ones run for many minutes); _build holds only these
    # files' interfaces — the cubical library's are prebuilt and read-only in the store
    if [[ -n "${AGDA:-}" ]] && [[ "$n" -le "${AGDA_MAX_N:-1000000}" ]]; then
      (cd "$CASE_DIR/agda-cubical" && rm -rf _build && one agda "agda_conv_$n" "$rep" "$AGDA" "BoolBench$n.agda")
    fi
  done
done
rm -f "$tmp"
echo "wrote $OUT"
