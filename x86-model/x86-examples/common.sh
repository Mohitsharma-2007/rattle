# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0
# shellcheck shell=sh
# Shared by the examples. Each run.sh changes to its own folder and then reads this file.
set -eu
cd -P .
case $PWD in *[\ :]*) echo "The path of this folder must have no spaces or colons."; exit 1 ;; esac
[ "${NATIVE:-}" = 1 ] || NATIVE=
[ "$(uname -sm)" = "Linux x86_64" ] || { echo "The examples need x86-64 Linux."; exit 1; }
if [ -n "${SUDO_USER:-}" ] && [ "$(stat -c %u .)" != "$(id -u)" ]; then echo "Run this without sudo."; exit 1; fi
here=$PWD top=$(cd ../.. && pwd)
work=$here/work root=$here/work/root expected=$here/expected
runner=$top/x86-run/.lake/build/bin/x86-run
mirror=${MIRROR:-https://archive.ubuntu.com/ubuntu}

# Stops, and names them all, if any of these commands are missing.
need() {
  missing=
  for tool; do command -v "$tool" > /dev/null || missing="$missing $tool"; done
  [ -z "$missing" ] || { echo "Install these first:$missing"; exit 1; }
}
need ar awk cc cmp curl diff flock lake sha256sum tar zstd

# Downloads the files listed in `packages`, checks their hashes and unpacks them in work/root.
unpack() {
  cmp -s packages "$root/unpacked" && return
  (cd "$top/x86-run" && flock . lake --version > /dev/null)  # stops early if Lean cannot be fetched
  echo "Fetching packages."
  rm -rf "$root"
  mkdir -p "$root" ../downloads
  trap 'rm -f ../downloads/*.$$; exit 1' HUP INT TERM
  while read -r sum path; do
    file=../downloads/${path##*/}
    [ -e "$file" ] || {
      echo "${path##*/}"
      curl -fsSL --speed-time 60 -o "$file.$$" "$mirror/$path" && mv "$file.$$" "$file"
    } || {
      rm -f "$file.$$"
      echo "Could not download $mirror/$path. Set MIRROR to an Ubuntu mirror that has it."
      exit 1
    }
    echo "$sum  $file" | sha256sum -c --quiet || {
      rm "$file"
      echo "That file was not the expected one, so it was deleted. Run again, or set MIRROR."
      exit 1
    }
    case $file in
      *.deb) (set -o pipefail; ar p "$file" data.tar.zst | tar -xo --zstd -C "$root") ;;
      *) tar -xof "$file" -C "$root" ;;
    esac
  done < packages
  trap - HUP INT TERM
  cp packages "$root/unpacked"
}

build() {
  [ -e "$runner" ] || echo "Building x86-run, which takes a few minutes."
  (cd "$top/x86-run" && flock . lake -q build)
}

# On the model, programs may write only in work/out, which starts empty.
prepare() {
  exec 9< .
  flock -n 9 || { echo "This example is already running. Look for run.sh or x86-run in ps."; exit 1; }
  if [ -z "${NATIVE:-}" ] && ! printf '6.7\n%s\n' "$(uname -r)" | sort -CV; then
    echo "This example needs Linux 6.7 or later, not $(uname -r). The linux and kvm examples do not."
    exit 1
  fi
  unpack
  build
  # Stops with the reason if this computer cannot run processes on the model.
  [ -n "${NATIVE:-}" ] || "$runner" "$top/x86-user/examples/hello" > /dev/null
  rm -rf "$work/out"
  mkdir "$work/out"
}

# Runs a program with the unpacked libraries: on the model, or on this machine if NATIVE is 1.
# Its environment is $environment, a list of NAME=VALUE words. $options go to x86-run.
run() {
  libraries=$root/usr/lib/x86_64-linux-gnu
  set -- "$libraries/ld-linux-x86-64.so.2" --inhibit-cache --library-path "$libraries" "$@"
  [ -n "${NATIVE:-}" ] || set -- "$runner" --count --box "$work/out" ${options:-} "$@"
  env -i ${environment:-} "$@"
}

# Runs a command and prints its exit status, which a pipe would lose.
status() { "$@" && echo "exit status 0" || echo "exit status $?"; }

# Kernel messages that report trouble.
# shellcheck disable=SC2034
trouble='WARNING:|BUG[: ]|Oops|Call Trace|Kernel panic|unchecked MSR|segfault|traps:|INFO:'

# Compares standard input with $expected.
compare() {
  diff "$expected" - || { echo "The output (>) isn't the expected one (<)."; return 1; }
  echo "The output is as expected${NATIVE:+, in a native run}."
}

# Shows standard input, then compares it.
expect() {
  tee "$work/output"
  compare < "$work/output"
}
