#!/bin/bash
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
#
# package.sh OUT VERSION: makes the compiler package that install.sh installs (#1371).
#
# Run from anywhere in a checkout whose rattle/build/rattle is a compiler built
# from that checkout. Builds the code of the standard library's seven crates
# with Bazel (no proofs, as rattle/README.md's "Building without proofs" does),
# and writes OUT/rattle-x86_64-linux.tar.gz and OUT/SHA256SUMS. The package is
# what stack/rattle.sh and cargo-rattle call a compiler package:
#
#   rattle-x86_64-linux/
#     rattle          the compiler
#     cargo-rattle    stack/cargo-rattle/cargo-rattle
#     std/            each crate's .rti, .rtc, .rtg, .rtb, .rts and .rto
#     VERSION         VERSION, the commit, the compiler's SHA-256, the platform
#     LICENSE, NOTICE, licenses/   this repository's, and every third-party
#                     license file under rattle/ and antt/, at its path
#
# The tar is the same bytes for the same inputs: sorted names, owner 0, modes
# that do not depend on the umask, times set to the commit's. Signing
# SHA256SUMS is release.yml's job, not this script's. BAZEL_FLAGS adds words
# to `bazel build` (a disk cache, --jobs).
set -euo pipefail

if [ $# -ne 2 ]; then
  echo "usage: package.sh OUT VERSION" >&2
  exit 2
fi
mkdir -p "$1"
out=$(cd "$1" && pwd)
version=$2
root=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
platform=x86_64-linux
package=rattle-$platform
crates=(core os access heap global alloc std)
compiler=$root/rattle/build/rattle

die() { echo "package.sh: $*" >&2; exit 1; }
{ [ -f "$compiler" ] && [ -x "$compiler" ]; } || die "no compiler at $compiler: bootstrap one, or restore it, first"
case $version in
  ""|*[!A-Za-z0-9._+-]*) die "VERSION must be letters, digits and . _ + - only, not '$version'" ;;
esac

labels=()
for crate in "${crates[@]}"; do labels+=("//library/$crate"); done
# shellcheck disable=SC2086 # BAZEL_FLAGS is words
(cd "$root/rattle" && bazel build ${BAZEL_FLAGS:-} --output_groups=code "${labels[@]}")
built=$root/rattle/bazel-bin/library

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
dest=$stage/$package
mkdir -p "$dest/std"
cp "$compiler" "$dest/rattle"
cp "$root/stack/cargo-rattle/cargo-rattle" "$dest/cargo-rattle"
chmod 755 "$dest/rattle" "$dest/cargo-rattle"

# The code output group of rattle_library (rattle/bazel/rules.bzl): the
# interface and layouts that a crate above is checked against, the bodies and
# exports that -O3 and generics read, and the objects that `build` links (a
# library's .rts is a link to its -O3 object, so it is copied as a file).
# The group builds all six for a library, so each must be there, and nothing
# else is taken: bazel-bin can hold what an earlier build left.
for crate in "${crates[@]}"; do
  for extension in rti rtc rtg rtb rts rto; do
    file=$built/$crate/$crate.$extension
    [ -e "$file" ] || die "Bazel did not write $file"
    cp -L "$file" "$dest/std/$crate.$extension"
  done
done
chmod 644 "$dest"/std/*

# The cubical crate's Agda license is a link to another tracked license.
# Resolve it inside the checkout and copy the committed blob. A link to
# a runner file or an untracked build output must never ship its contents.
copy_license() {
  local source
  source=$(realpath -e -- "$root/$1") || die "cannot resolve license $1"
  [[ $source == "$root/"* && -f $source ]] || die "license $1 must resolve to a file in the checkout"
  git -C "$root" cat-file blob "HEAD:${source#"$root"/}" > "$2" || die "license $1 must be tracked at HEAD"
}
copy_license LICENSE "$dest/LICENSE"
copy_license NOTICE "$dest/NOTICE"
# The compiler links AnTT and code ported from other projects, and std holds
# ported code too: their licenses go with the package, each at its own path.
# AUTHORS files too: a license that says "Copyright The fast_float authors"
# names its holders there.
git -C "$root" ls-files -- rattle antt |
  grep -E '(^|/)(LICEN[CS]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE|AUTHORS)[^/]*$' |
  grep -vE '(^|/)(tests|examples)/' |
  while IFS= read -r file; do
    mkdir -p "$dest/licenses/$(dirname "$file")"
    copy_license "$file" "$dest/licenses/$file"
  done

commit=$(git -C "$root" rev-parse HEAD)
sha=$(sha256sum "$compiler" | cut -d' ' -f1)
printf '%s\ncommit %s\nrattle sha256 %s\nplatform %s\n' "$version" "$commit" "$sha" "$platform" > "$dest/VERSION"

epoch=$(git -C "$root" log -1 --format=%ct HEAD)
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$epoch" \
  --mode='u=rwX,go=rX' -C "$stage" -cf - "$package" | gzip -n -9 > "$out/$package.tar.gz"
(cd "$out" && sha256sum "$package.tar.gz" > SHA256SUMS)

# What the header promises, read back from the tar: a change above that loses
# a file, a license or the modes stops here, not on the machine of whoever
# installs the package.
names=$(tar -tzf "$out/$package.tar.gz")
has() { grep -qxF "$package/$1" <<< "$names"; }
for file in rattle cargo-rattle VERSION LICENSE NOTICE; do
  has "$file" || die "the package lacks $file"
done
for crate in "${crates[@]}"; do
  for extension in rti rtc rtg rtb rts rto; do
    has "std/$crate.$extension" || die "the package lacks std/$crate.$extension"
  done
done
[ "$(grep -c "^$package/std/." <<< "$names")" -eq $(( ${#crates[@]} * 6 )) ] ||
  die "the package's std/ holds more than the six files of each crate"
grep -qE "^$package/licenses/.*/LICEN[CS]E" <<< "$names" || die "the package holds no license under licenses/"
modes=$(tar -tzvf "$out/$package.tar.gz" | cut -c1-10 | LC_ALL=C sort -u | tr '\n' ' ')
[ "$modes" = "-rw-r--r-- -rwxr-xr-x drwxr-xr-x " ] || die "the package's modes are not 644 and 755 only: $modes"

cat "$out/SHA256SUMS"
cat "$dest/VERSION"
