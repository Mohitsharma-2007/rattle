#!/usr/bin/env bash
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

# The cross table's antt-over-time rows (bench/cross/README.md, the `real.sh` entry): antt alone on
# three pieces of real code in this tree — the surface library lib/, the cubical port's
# Cubical/Hits/S1/Base and port/collections' Finset — `antt check -j 1`, as
# fresh processes under /usr/bin/time, in run.sh's TSV format so the same reduction scripts read
# them:
#   system  case  rep  wall_s  user_s  sys_s  maxrss_kb  exit  load1  detail
# with system = the label given (default "antt-real": keep it distinct from run.sh's "antt", whose
# summary subtracts a base row these have not) and case = real-lib | real-cubical-S1Base |
# real-collections-Finset. The other systems have no counterpart for these files, so these rows
# compare antt with ITSELF across commits (label each run with its commit); they are where a
# change to realistic-code cost shows, which the synthetic conv_eval/stlc rows do not exercise
# (universe-polymorphic unfolding, interval substitution, the ports' definitions).
#
#   real.sh ANTT_BIN OUT_TSV REPS [LABEL]      (run from anywhere; ANTT_ROOT defaults to this tree)
#
# ANTT_FLAGS is passed through as in run.sh (default: the lifted step limit); MEMCAP_GB and TIMEOUT
# likewise. The port modules are checked as single files inside their project (antt finds the
# project's antt-project.json from the file's directory), so their imports are checked too, in
# one session: the row is "this module and what it needs", the unit a user waits for.
set -u
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
[[ $# -ge 3 ]] || { sed -n '/^# The cross table/,/^set -u/{/^#/p;}' "$0"; exit 2; }
ANTT=$(realpath -e "$1") || exit 2; OUT=$(realpath -m "$2"); REPS=$3; LABEL=${4:-antt-real}
ROOT=${ANTT_ROOT:-$(realpath "$HERE/../..")}
TIMEOUT=${TIMEOUT:-600}
# (--no-cache: --step-limit alone leaves the cache on, and a repetition would time a warm one)
read -r -a antt_flags <<< "${ANTT_FLAGS---no-cache --step-limit 1000000000000}"
declare -A target=(
  [real-lib]="$ROOT/lib"
  [real-cubical-S1Base]="$ROOT/port/cubical/src/Cubical/Hits/S1/Base.antt"
  [real-collections-Finset]="$ROOT/port/collections/src/Finset.antt"
)
cases=(real-lib real-cubical-S1Base real-collections-Finset)
for c in "${cases[@]}"; do [[ -e "${target[$c]}" ]] || { echo "missing: ${target[$c]}" >&2; exit 2; }; done
ulimit -s unlimited 2>/dev/null || true
trap 'exit 130' INT
tmp=$(mktemp)
# Fail before any benchmark runs if the rows have nowhere to go: a typo'd OUT otherwise
# discards the whole run and still prints "wrote $OUT".
: >>"$OUT" || { echo "cannot write $OUT" >&2; exit 2; }
[[ -s "$OUT" ]] || printf 'system\tcase\trep\twall_s\tuser_s\tsys_s\tmaxrss_kb\texit\tload1\tdetail\n' > "$OUT" \
  || { echo "cannot write $OUT" >&2; exit 2; }
for rep in $(seq 1 "$REPS"); do
  for c in "${cases[@]}"; do
    log=$(mktemp); load1=$(cut -d' ' -f1 /proc/loadavg)
    cap=(); [[ -n "${MEMCAP_GB:-}" ]] && cap=(bash "$HERE/rsscap.sh" "$MEMCAP_GB")
    /usr/bin/time -f '%e\t%U\t%S\t%M' -o "$tmp" timeout -k 30 "$TIMEOUT" "${cap[@]}" "$ANTT" check "${antt_flags[@]}" -j 1 "${target[$c]}" > "$log" 2>&1
    ec=$?
    # antt's last summary line (for a directory, the project's; for a file, its own)
    detail="$(grep 'declaration(s) admitted' "$log" | tail -1 | head -c 180)"
    if [[ $ec -ne 0 ]] && [[ $ec -ne 124 ]]; then detail="FAILED: $(tail -3 "$log" | tr '\n\t' '  ' | head -c 300)"; fi
    printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$LABEL" "$c" "$rep" "$(tail -1 "$tmp")" "$ec" "$load1" "$detail" >> "$OUT"
    rm -f "$log"
  done
done
rm -f "$tmp"
echo "wrote $OUT"
