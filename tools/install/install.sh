#!/bin/sh
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
#
# Installs the Rattle compiler from a release of openrattleorg/rattle (#1371).
# `usage` below says what it does, its options and what it needs, and --help
# prints it. README.md beside this script says what the package holds and
# what the checks do and do not show.
#
# What it does is in `main`, and the command that runs `main` is the last
# line. Piped into sh, as the one command runs it, a script whose download
# was cut short ends inside a function or before that line, and does nothing.
set -eu

# Text in the script, not a comment read back from "$0": piped into sh, as the
# one command runs it, the script has no file.
usage() {
  cat <<'EOF'
Installs the Rattle compiler from a release of openrattleorg/rattle:

    curl --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/openrattleorg/rattle/main/tools/install/install.sh | sh

It picks the package for this machine, downloads SHA256SUMS and its
signature, checks the signature against the release key written in this
script, checks the package's SHA-256 against SHA256SUMS, unpacks it into
~/.rattle and links `rattle` and `cargo-rattle` into ~/.local/bin. It stops
before it changes anything when one of those checks fails.

Options (or the variables in brackets). After the one command they follow
`sh -s --`, as in `... | sh -s -- --version v0.1.0`:
  --version TAG     a release, such as v0.1.0 (RATTLE_VERSION; default: the
                    latest). A package that is another release is refused.
  --home DIR        where packages are unpacked (RATTLE_HOME; default: ~/.rattle)
  --bin-dir DIR     where the links go (RATTLE_BIN_DIR; default: ~/.local/bin)
  --base-url URL    where the release's files are, in place of GitHub's
                    (RATTLE_BASE_URL; https:// or file:// only). The
                    signature is checked all the same.
  -h, --help        print this and stop

You need a POSIX shell, curl, tar, gzip, find, readlink, ssh-keygen
(OpenSSH 8.1 or later) and either sha256sum or shasum.

tools/install/README.md in that repository says what the package holds and
what the checks do and do not show.
EOF
}

# The key that signs a release's SHA256SUMS, as `ssh-keygen -Y sign` uses it:
# its public half, the one line of release.pub, between the single quotes.
# The owner makes it and keeps its private half as the secret that
# .github/workflows/release.yml reads; that workflow refuses to sign with any
# other key. While the line holds no key, this script refuses to install.
# The line stays one line, with nothing after the closing quote: release.yml
# reads it, and install.yml, release.yml's trial of the package and
# test_install.py put their own key in its place.
RELEASE_KEY=''
SIGNER='openrattle-release'
NAMESPACE='openrattle-release'
REPOSITORY='https://github.com/openrattleorg/rattle'

say() { printf 'rattle install: %s\n' "$*" >&2; }
die() { say "error: $*"; exit 1; }

suggest_path() {
  case $bin_dir in
    *:*|*[![:print:]]*) say "for a one-line PATH setting, choose a --bin-dir without colons or control characters"; return ;;
  esac
  case ":${PATH:-}:" in
    *":$bin_dir:"*) say "rattle and cargo-rattle are on PATH, in $bin_dir"; return ;;
  esac
  say "$bin_dir is not on PATH; add it, for example with this line in ~/.profile:"
  # shellcheck disable=SC2016 # $PATH is for the profile to expand
  case $bin_dir in
    *'$'*|*'`'*|*'"'*|*\\*|*'!'*)
      # Use single quotes. For each apostrophe (octal 047), close the
      # quotes, write the apostrophe in double quotes, and reopen them.
      quoted=$(printf '%s\n' "$bin_dir" | awk '{gsub(/\047/, "\047\"\047\"\047"); print}')
      printf '    export PATH=%s:"$PATH"\n' "'$quoted'" >&2 ;;
    *) printf '    export PATH="%s:$PATH"\n' "$bin_dir" >&2 ;;
  esac
}

# Resolve an absolute path before making any folders. Follow each link before
# the next .., even when the last part of the path does not exist yet. Given
# the resolved home and bin folder, check every step through a chain of links
# too. The path must not depend on a name we are about to replace.
physical() (
  rest=$1
  dir=''
  hops=0
  while [ -n "$rest" ]; do
    rest=${rest#/}
    part=${rest%%/*}
    rest=${rest#"$part"}
    case $part in
      ''|.) ;;
      ..) dir=${dir%/*} ;;
      *)
        next=$dir/$part
        if [ "$#" -gt 1 ]; then
          case $next in
            "$2$package"|"$2.$package.new."*|"$2.$package.old."*|"${3}rattle"|"${3}cargo-rattle")
              die "the installation paths overlap at $next: give another --home or --bin-dir" ;;
          esac
        fi
        if [ -L "$next" ]; then
          hops=$((hops + 1))
          [ "$hops" -le 40 ] || die "too many links in $1"
          # Keep any trailing newline in the name. Strip only readlink's newline and our dot.
          target=$(readlink "$next" && printf .) || die "cannot read the link $next"
          case $target in /*) dir='' ;; esac
          rest=${target%??}$rest
        else
          dir=$next
        fi ;;
    esac
  done
  printf '%s/\n' "$dir"
)

# A familiar name alone gives us no right to remove anything in this home.
managed() {
  [ -d "$1" ] && [ ! -L "$1" ] &&
    [ -f "$1/.rattle-install" ] && [ ! -L "$1/.rattle-install" ] &&
    IFS= read -r owner < "$1/.rattle-install" && [ "$owner" = "$package" ]
}

check_destination() {
  if [ -e "$1" ] && ! managed "$1"; then
    die "$1 was not installed by this script: move it, or give another --home"
  fi
}

# Remove what an earlier run left when it was stopped too hard to clean up.
# Each name has the number of the process that made it. Leave its files alone
# while that process is visible. This cannot see other hosts. In a container
# the script can have the same number each time. So a folder with this run's
# number is an earlier run's, or belongs to one that is still going in another
# container: leave it alone for a day.
sweep() {
  for left in "$home/.$package.$1."*; do
    pid=${left#"$home/.$package.$1."}
    pid=${pid%.??????}
    case $pid in ''|0*|*[!0-9]*) continue ;; esac
    managed "$left" || continue
    if [ "$pid" = "$$" ]; then
      [ -n "$(find "$left" -prune -mtime +0 2>/dev/null)" ] || continue
    elif kill -0 "$pid" 2>/dev/null || [ -e "/proc/$pid" ]; then
      continue
    fi
    rm -rf "$left" || say "warning: could not remove $left, which an earlier run left behind (rm's own words are above)"
  done
}

points_to_package() {
  # In a signal trap, dash 0.5.10.2 can report the interrupted command's
  # failure for a successful assignment. Check the sentinel instead.
  target=$(readlink "$bin_dir/$1" && printf .) || :
  case $target in *.) ;; *) return 1 ;; esac
  [ "${target%??}" = "$home/$package/$1" ]
}

# A link missing from pending has moved into the bin folder. Take back
# only that link. A link in old/ must go back even if its replacement
# never reached the bin folder.
restore_links() {
  restored=yes
  for tool in rattle cargo-rattle; do
    if [ ! -L "$pending/$tool" ]; then
      if ! points_to_package "$tool" || ! mv "$bin_dir/$tool" "$pending/$tool"; then
        restored=no
        continue
      fi
    fi
    if [ -L "$pending/old/$tool" ]; then
      if [ -e "$bin_dir/$tool" ] || [ -L "$bin_dir/$tool" ] || ! mv "$pending/old/$tool" "$bin_dir/$tool"; then
        restored=no
      fi
    fi
  done
  [ "$restored" = yes ]
}

# What the script leaves behind when it ends, while it can still run a
# command: nothing of its own. `work` holds the downloads, `staged` a package
# on its way in, and `old` the package that was there before, moved aside for
# the moment of the swap: if the new one did not take its place, the old one
# goes back. That comes first, and once the cleaning up has begun nothing cuts
# it short: no second Ctrl-C, and no removal that fails.
work=''
staged=''
old=''
pending=''
cleanup() {
  trap '' HUP INT QUIT PIPE TERM
  if [ -n "$old" ] && { [ -e "$old" ] || [ -L "$old" ]; }; then
    if [ -e "$home/$package" ] || [ -L "$home/$package" ]; then
      rm -rf "$old" || :
    elif ! mv "$old" "$home/$package"; then
      say "warning: could not restore the package. The old package remains in $old" || :
    fi
  fi
  if [ -n "$pending" ]; then
    if [ -d "$pending/old" ] && [ -d "$staged" ] && ! restore_links; then
      say "warning: could not restore both links. Saved links remain in $pending" || :
    else
      rm -rf "$pending" || :
    fi
    pending=''
  fi
  [ -z "$staged" ] || rm -rf "$staged" || :
  [ -z "$work" ] || rm -rf "$work" || :
}
trap cleanup EXIT
# A signal runs it by name, and it can run twice. dash before 0.5.11 (Ubuntu
# 20.04) leaves without the EXIT action when the signal has also ended the
# command that the script was waiting for.
trap 'cleanup; exit 1' HUP INT QUIT PIPE TERM

main() {
  # An empty RATTLE_VERSION takes the default (the latest release), like an
  # unset one. An explicit --version needs a name.
  version=${RATTLE_VERSION:-}
  home=${RATTLE_HOME:-}
  bin_dir=${RATTLE_BIN_DIR:-}
  base_url=${RATTLE_BASE_URL:-}
  while [ $# -gt 0 ]; do
    case $1 in
      # An empty one is a mistake, as in `--version "$PIN"` with PIN not set:
      # it must not quietly mean the latest release, which is not checked
      # against a name.
      --version) { [ $# -ge 2 ] && [ -n "$2" ]; } || die "--version needs a release, such as v0.1.0"; version=$2; shift 2 ;;
      --home) [ $# -ge 2 ] || die "--home needs a value"; home=$2; shift 2 ;;
      --bin-dir) [ $# -ge 2 ] || die "--bin-dir needs a value"; bin_dir=$2; shift 2 ;;
      --base-url) [ $# -ge 2 ] || die "--base-url needs a value"; base_url=$2; shift 2 ;;
      -h|--help) usage; exit 0 ;;
      *) die "unknown option $1 (see --help)" ;;
    esac
  done

  # ---- which package ----------------------------------------------------------
  # One line per platform that has a package. A port that ships one (macOS on
  # Apple silicon: #290, #998, #1290) adds its line here and a build in
  # release.yml.
  os=$(uname -s)
  arch=$(uname -m)
  case "$os/$arch" in
    Linux/x86_64|Linux/amd64)
      platform=x86_64-linux
      # The compiler is built for x86-64 with AVX2 (rattle/README.md).
      if [ -r /proc/cpuinfo ]; then
        grep -qw avx2 /proc/cpuinfo || die "this processor has no AVX2, which the Rattle compiler needs"
      else
        say "warning: no /proc/cpuinfo, so AVX2 (which the compiler needs) was not checked"
      fi
      ;;
    Darwin/*)
      die "there is no package for macOS yet: the compiler runs on x86-64 Linux only. #290 tracks it; until then use a Linux VM (antt/docs/building-on-macos.md, \"Linux on a Mac\")" ;;
    *)
      die "there is no package for $os on $arch: packages are made for x86-64 Linux only" ;;
  esac
  package=rattle-$platform
  archive=$package.tar.gz

  [ -n "$RELEASE_KEY" ] || die "this copy of install.sh has no release key yet, so it cannot check a release's signature. No release has been signed: build the compiler from source (rattle/README.md)"

  # ---- tools ------------------------------------------------------------------
  need() { command -v "$1" >/dev/null 2>&1 || die "$1 is needed: $2"; }
  need curl "to download the package"
  need tar "to unpack the package"
  need gzip "to unpack the package"
  need find "to check the unpacked files"
  need readlink "to check the installation paths"
  need ssh-keygen "to check the release's signature (it comes with OpenSSH)"
  # Before OpenSSH 8.1, ssh-keygen has no -Y: it can check no signature. It is
  # asked now, with nothing to verify, so that what it says is its own: a
  # downloaded file can put the same words into a later refusal.
  probe=$(ssh-keygen -Y verify 2>&1 < /dev/null) || :
  case $probe in
    *"nknown option"*|*"llegal option"*|*"nvalid option"*|*"nrecognized option"*)
      say "ssh-keygen says: $(printf '%s\n' "$probe" | head -n 1)"
      die "this ssh-keygen cannot check a signature: OpenSSH 8.1 or later is needed. Nothing was installed" ;;
  esac
  if command -v sha256sum >/dev/null 2>&1; then
    sha256() { sha256sum < "$1" | cut -d' ' -f1; }
  elif command -v shasum >/dev/null 2>&1; then
    sha256() { shasum -a 256 < "$1" | cut -d' ' -f1; }
  else
    die "sha256sum or shasum is needed, to check the package"
  fi

  if [ -z "$base_url" ]; then
    if [ -n "$version" ]; then
      base_url=$REPOSITORY/releases/download/$version
    else
      base_url=$REPOSITORY/releases/latest/download
    fi
  fi
  case $base_url in
    https://*) protocol='https' ;;
    file://*) protocol='file' ;;
    *) die "--base-url must start with https:// or file://, not $base_url" ;;
  esac
  # -g: the address is taken as it is written. Without it curl reads [ ] and
  # { } in an address as ranges and lists of addresses.
  fetch() { curl --proto "=$protocol" --tlsv1.2 -gfsSL --retry 3 -o "$2" "$1"; }

  [ -n "$home" ] || { [ -n "${HOME:-}" ] || die "HOME is not set: give --home"; home=$HOME/.rattle; }
  [ -n "$bin_dir" ] || { [ -n "${HOME:-}" ] || die "HOME is not set: give --bin-dir"; bin_dir=$HOME/.local/bin; }
  case $home in /*) ;; *) home=$(pwd)/$home ;; esac
  case $bin_dir in /*) ;; *) bin_dir=$(pwd)/$bin_dir ;; esac

  # Nothing outside this folder changes until every check has passed.
  work=$(mktemp -d "${TMPDIR:-/tmp}/rattle-install.XXXXXX")

  # ---- download and check -----------------------------------------------------
  say "downloading SHA256SUMS from $base_url"
  fetch "$base_url/SHA256SUMS" "$work/SHA256SUMS" || die "could not download $base_url/SHA256SUMS. If that release has not been published ($REPOSITORY/releases lists them), build the compiler from source (rattle/README.md)"
  fetch "$base_url/SHA256SUMS.sig" "$work/SHA256SUMS.sig" || die "could not download $base_url/SHA256SUMS.sig"

  # The signature first: until it checks, SHA256SUMS is only text from the network.
  printf '%s namespaces="%s" %s\n' "$SIGNER" "$NAMESPACE" "$RELEASE_KEY" > "$work/allowed_signers"
  if ! ssh-keygen -Y verify -f "$work/allowed_signers" -I "$SIGNER" -n "$NAMESPACE" \
      -s "$work/SHA256SUMS.sig" < "$work/SHA256SUMS" > "$work/verify.log" 2>&1; then
    cat "$work/verify.log" >&2
    die "the signature of SHA256SUMS does not check against the release key (ssh-keygen's own words are above): nothing was installed"
  fi
  say "SHA256SUMS is signed by the release key"

  # Exactly one line names the package: "HASH  NAME" (or "HASH *NAME").
  expected=$(awk -v name="$archive" '$2 == name || $2 == "*" name { print (NF == 2 ? $1 : "malformed") }' "$work/SHA256SUMS")
  case $expected in
    "") die "SHA256SUMS has no line for $archive: nothing was installed" ;;
    *[!0-9a-f]*) die "SHA256SUMS has more than one line, or a malformed one, for $archive: nothing was installed" ;;
  esac
  [ ${#expected} -eq 64 ] || die "SHA256SUMS has a malformed sum for $archive: nothing was installed"

  say "downloading $archive"
  fetch "$base_url/$archive" "$work/$archive" || die "could not download $base_url/$archive"
  actual=$(sha256 "$work/$archive")
  [ "$actual" = "$expected" ] || die "$archive has SHA-256 $actual, but SHA256SUMS says $expected: nothing was installed"
  say "$archive matches SHA256SUMS"

  # Every entry is a file or a folder in $package/: no link, no absolute path, no `..`.
  tar -tzvf "$work/$archive" > "$work/listing" 2> "$work/tar.log" || { cat "$work/tar.log" >&2; die "$archive is not a gzipped tar"; }
  tar -tzf "$work/$archive" > "$work/names"
  # A link shows by its first letter, l or h. busybox tar lists a hard link as
  # a file, so the target that every tar writes after a link's name counts too.
  if grep -v '^[-d]' "$work/listing" > /dev/null || grep -E ' -> | link to ' "$work/listing" > /dev/null; then
    die "$archive holds something other than files and folders: nothing was installed"
  fi
  while IFS= read -r name; do
    case $name in
      "$package"|"$package"/*) ;;
      *) die "$archive holds $name, outside $package/: nothing was installed" ;;
    esac
    case /$name/ in
      */../*) die "$archive holds $name, with ..: nothing was installed" ;;
    esac
  done < "$work/names"

  mkdir "$work/unpacked"
  # Not `tar -C`: GNU tar reads a backslash in that folder's name as an escape.
  (CDPATH='' cd -- "$work/unpacked" && tar -xzf -) < "$work/$archive"
  # The same again on what came out, however this tar lists a link: files and
  # folders only, and each file under one name.
  odd=$(find "$work/unpacked" ! -type f ! -type d && find "$work/unpacked" -type f -links +1) ||
    die "could not look through what $archive unpacked into: nothing was installed"
  [ -z "$odd" ] || die "$archive unpacked into something other than files and folders: nothing was installed"
  new=$work/unpacked/$package
  [ -f "$new/rattle" ] || die "$archive has no $package/rattle: nothing was installed"
  [ -f "$new/cargo-rattle" ] || die "$archive has no $package/cargo-rattle: nothing was installed"
  [ -f "$new/std/std.rti" ] || die "$archive has no $package/std/std.rti: nothing was installed"
  [ ! -e "$new/.rattle-install" ] || die "$archive holds .rattle-install, which only this script writes"
  # Every release is signed by the same key, and SHA256SUMS names no version:
  # an older release passes every check above at a newer one's address. The
  # package's own VERSION, which the sum covers, says which release it is.
  if [ -n "$version" ]; then
    [ -f "$new/VERSION" ] || die "$archive has no $package/VERSION, so it cannot be shown to be $version: nothing was installed"
    packaged=$(head -n 1 "$new/VERSION")
    [ "$packaged" = "$version" ] || die "$archive is $packaged, not the $version that was asked for: nothing was installed"
  fi

  # ---- install ----------------------------------------------------------------
  root=$(physical "$home")
  links=$(physical "$bin_dir")
  physical "$home" "$root" "$links" > /dev/null
  physical "$bin_dir" "$root" "$links" > /dev/null
  # Before mkdir -p, a missing part before .. can hide an existing file.
  check_destination "$root$package"
  for tool in rattle cargo-rattle; do
    if [ -e "$links$tool" ] && [ ! -L "$links$tool" ]; then
      die "$bin_dir/$tool is there and is not a link, so it is not ours to replace: move it, or give --bin-dir"
    fi
  done
  mkdir -p "$home" "$bin_dir"
  # Before the copy, which may need the space. After a failed restore, an old
  # folder may be the only copy left: keep it until a package is in place.
  sweep new
  if managed "$home/$package"; then sweep old; keep=''; else keep=yes; fi
  # Moved within $home, so each step is a rename: a broken download never
  # leaves half a package where the old one was. Between the two renames no
  # package is there, so `cleanup` puts the old one back if the script stops
  # then. Process numbers are reused, so the names also have the random part
  # of $work's. Neither name is ours until we take it.
  id=$$.${work##*.}
  mkdir "$home/.$package.new.$id"
  staged=$home/.$package.new.$id
  printf '%s\n' "$package" > "$staged/.rattle-install"
  cp -R "$new/." "$staged"
  # The destination and TMPDIR can have different noexec mount options.
  for tool in rattle cargo-rattle; do
    [ -x "$staged/$tool" ] || die "$archive has no $package/$tool executable at $home: nothing was installed"
  done

  # Stage both links on the bin folder's filesystem. Once old/ exists,
  # cleanup can undo either rename until the package moves into place.
  pending=$(mktemp -d "$bin_dir/.rattle-links.XXXXXX")
  for tool in rattle cargo-rattle; do
    ln -s "$home/$package/$tool" "$pending/$tool"
  done
  mkdir "$pending/old"
  for tool in rattle cargo-rattle; do
    if [ -L "$bin_dir/$tool" ]; then
      points_to_package "$tool" && continue
      # Move even a link to a directory aside so mv cannot follow it.
      mv "$bin_dir/$tool" "$pending/old/$tool"
    elif [ -e "$bin_dir/$tool" ]; then
      die "$bin_dir/$tool appeared during the install"
    fi
    mv "$pending/$tool" "$bin_dir/$tool"
  done

  # A link whose target is gone is in the way too, and -e does not see it.
  if [ -e "$home/$package" ] || [ -L "$home/$package" ]; then
    check_destination "$home/$package"
    if [ -e "$home/.$package.old.$id" ] || [ -L "$home/.$package.old.$id" ]; then
      die "$home/.$package.old.$id is already there"
    fi
    old=$home/.$package.old.$id
    mv "$home/$package" "$old"
  fi
  mv "$staged" "$home/$package"
  staged=''
  [ -z "$old" ] || rm -rf "$old" || say "warning: the new package is in place, but the old one could not be removed from $old (rm's own words are above)"
  old=''

  [ -z "$keep" ] || sweep old

  if [ -f "$home/$package/VERSION" ]; then
    say "installed $(head -n 1 "$home/$package/VERSION") in $home/$package"
  else
    say "installed in $home/$package"
  fi
  suggest_path
  say "next: cargo-rattle new hello && cd hello && cargo-rattle run   (tools/install/README.md)"
}

# In braces, so that no part of this line runs before all of it has arrived.
{ main "$@"; }
