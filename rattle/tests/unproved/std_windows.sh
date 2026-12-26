#!/bin/bash
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

# Checks the Windows part of `std` (`os/windows.rt` and the files below it):
#  * for Linux, std's interface, codegen interface and object are the same as with those files and `os.windows.rt`
#    deleted, so a Linux program or proof cannot see them;
#  * `os.windows.rt` is `os.rt` and one more line;
#  * the twins of the system calls (`os/linux.windows.rt`, `intrinsics.windows.rt`) are what `std_windows/seam/gen.py` writes
#    from `os/linux.rt` and `intrinsics.rt`, and are those files but for the bodies of the calls;
#  * the hand-written twins have the interface of their originals, and differ in the lines of
#    `std_windows/twins/*.diff` only;
#  * a part of `std::os::windows` that defines a call is bound by regenerating the twins, and a part whose function has
#    another signature than the call's is refused;
#  * for `--target x86_64-windows`, std compiles, and a program that uses `std::os::windows` compiles against it,
#    while for Linux the same program does not;
#  * the standard streams, the clocks, random bytes and exit are bound to `streams`, the calls of the part `files`
#    (`openat`, `close`, `read`, `write`, `lseek`, `pread64`, `pwrite64`, the vector calls, the status calls and the
#    control calls) to `files`, and `nanosleep` to `threads`, and a part with another signature is refused;
#  * `wide.rt`, `error.rt`, `consts.rt`, `files/pure.rt`, `files/status.rt`, `paths/pure.rt`, `net/pure.rt` and
#    `net/descriptor.rt`, which are plain code, run here, in a program that has them as modules (the UTF-8 and UTF-16
#    conversions, the table of errors, Linux's `open` flags as Windows' arguments, the shape of names, the time and mode
#    conversions of the status calls, the families, flags and poll events of sockets, which descriptors are sockets),
#    and so do `streams/pure.rt` (text conversion and clock arithmetic) and `threads/pure.rt` (what a `timespec` asks
#    for, in ticks, milliseconds and counts);
#  * `files/positional/pure.rt` (which offsets and lengths Linux refuses, what a vector loop does after a short or failed step)
#    runs here too, in a program of its own, `std_windows/positional_helpers/`;
#  * the same for the plain code of `os/windows/env/` (the command line's rules against the C runtime's answers for 54
#    command lines, the environment block, names, the mask of `sched_getaffinity`), and the table of command lines
#    is what `windows/args/gen_table.py` writes;
#  * the same for `os/windows/net/names.rt`, the reading of what `GetAdaptersAddresses` gives (the name servers and DNS
#    suffixes of the adapters, and the names that never go to the network), run on buffers that the helpers build, among
#    them crooked ones; the twins `net/lookup.windows.rt` and `net/dns/settings.windows.rt` are compared with their
#    originals by `twins/check.py`;
#  * the calls of the part `net` (`socket` to `poll`, and the 56 socket options) are bound in the twin of
#    `os/linux.rt`, so that none of the area answers -38;
#  * the programs of `std_windows/windows/` (which need a Windows machine to run) compile for Windows;
#  * the closed list of Windows functions that a program may import (`compiler/backend/windows`) is what the
#    `extern "win64"` blocks of `os/windows/` declare, so a new declaration without its row in the list fails here.
set -euo pipefail

rattle=$(realpath -s "$RATTLE")
here=$(realpath -s "$(dirname "$0")")
library=$here/../../library
work=$1
mkdir -p "$work"
cd "$work"

python3 -B "$here/../../compiler/backend/windows/check/windows_imports.py" --check "$here/../.."

crates=(core global os access heap alloc std)
list=$(IFS=,; echo "${crates[*]}")
declare -A below=([core]="" [global]="core" [os]="core" [access]="core os" [heap]="core access os" [alloc]="core global" \
    [std]="core access alloc global heap os")

# step STEP CRATE ROOT OUTPUT [OPTION...]. The interfaces below a crate are in $work/below.
step() {
    local options=() dependency
    for dependency in ${below[$2]}; do
        options+=(--interface "$work/below/$dependency.interface" --codegen-interface "$work/below/$dependency.codegen-interface")
    done
    "$rattle" "$1" --library-crates "$list" --crate-name "$2" --output "$4" "${@:5}" "${options[@]}" "$3"
}

# The crates below std, once. Nothing of them is read differently for Windows.
mkdir -p below
for crate in "${crates[@]}"; do
    [[ $crate == std ]] && break
    step interface "$crate" "$library/$crate/src/lib.rt" "below/$crate.interface"
    step codegen-interface "$crate" "$library/$crate/src/lib.rt" "below/$crate.codegen-interface"
    step object "$crate" "$library/$crate/src/lib.rt" "below/$crate.object" --baseline
done

# Two copies of std. The files are read in a folder of the same name, so that each output holds the same paths.
rm -rf full pruned
for copy in full pruned; do
    mkdir -p "$copy/std"
    cp -rL "$library/std/src" "$copy/std/src"
done
rm -rf pruned/std/src/os/windows pruned/std/src/os/windows.rt
find pruned/std/src -name '*.windows.rt' -delete
[[ -e full/std/src/os/windows.rt && -e full/std/src/os.windows.rt && -e full/std/src/os/linux.windows.rt && \
    -e full/std/src/intrinsics.windows.rt && -e full/std/src/env.windows.rt &&
    -e full/std/src/env/strings.windows.rt ]] ||
    { echo "std has no Windows files"; exit 1; }

# std() COPY NAME [OPTION...] builds std from COPY, and writes the files NAME.interface, NAME.codegen-interface and NAME.object.
std() {
    (
        cd "$1"
        for output in interface codegen-interface object; do
            local extra=()
            [[ $output == object ]] && extra=(--baseline)
            step "$output" std std/src/lib.rt "$work/$2.$output" "${extra[@]}" "${@:3}"
        done
    )
}

std full full.linux
std pruned pruned.linux
std full full.explicit --target x86_64-linux
std full full.windows --target x86_64-windows

# Linux does not see the Windows files.
for output in interface codegen-interface object; do
    cmp full.linux.$output pruned.linux.$output || { echo "the Windows files change std's $output for Linux"; exit 1; }
    cmp full.linux.$output full.explicit.$output || { echo "--target x86_64-linux changes std's $output"; exit 1; }
done
# Windows reads them.
for output in interface codegen-interface object; do
    if cmp -s full.linux.$output full.windows.$output; then echo "the Windows target read the same files as Linux (std's $output)"; exit 1; fi
done
grep -aq ProcessPrng full.windows.object || { echo "std for Windows does not hold the Windows imports"; exit 1; }
! grep -aq ProcessPrng full.linux.object || { echo "std for Linux holds a Windows import"; exit 1; }

# The twins of the system calls are what the generator writes, and their original with bodies for the calls.
seam=$here/std_windows/seam
python3 "$seam/gen.py" --check "$library/std/src" || { echo "regenerate the twins: python3 $seam/gen.py $library/std/src"; exit 1; }

# The hand-written twins (`env.windows.rt`, `env/strings.windows.rt`) have the interface of their originals, and differ
# from them in the lines of `std_windows/twins/*.diff` only.
python3 "$here/std_windows/twins/check.py" "$library/std/src" ||
    { echo "read std_windows/twins/check.py's message"; exit 1; }

# The part `files` is bound: each of its calls has a body that calls it in the twin of `os/linux.rt`, and the calls that
# `intrinsics.rt` has too in the twin of `intrinsics.rt`.
for call in openat close read write lseek fstat newfstatat lstat statx fsync fdatasync ftruncate flock fchmod chmod \
    utimensat fcntl_dupfd_cloexec pipe2; do
    grep -q "crate::os::windows::files::$call(" "$library/std/src/os/linux.windows.rt" ||
        { echo "the call $call is not bound to files::$call in os/linux.windows.rt"; exit 1; }
done
for call in openat close read write lseek fstat newfstatat fsync fdatasync ftruncate; do
    grep -q "crate::os::windows::files::$call(" "$library/std/src/intrinsics.windows.rt" ||
        { echo "the call $call is not bound to files::$call in intrinsics.windows.rt"; exit 1; }
done

# The positional and vector calls of `files` are bound too: `pread64` and `pwrite64` in both twins, the vector calls (which
# `os/linux.rt` does not have) in the twin of `intrinsics.rt`.
for call in pread64 pwrite64; do
    for twin in os/linux.windows.rt intrinsics.windows.rt; do
        grep -q "crate::os::windows::files::$call(" "$library/std/src/$twin" ||
            { echo "the call $call is not bound to files::$call in $twin"; exit 1; }
    done
done
for call in readv writev preadv pwritev preadv2 pwritev2; do
    grep -q "crate::os::windows::files::$call(" "$library/std/src/intrinsics.windows.rt" ||
        { echo "the call $call is not bound to files::$call in intrinsics.windows.rt"; exit 1; }
done

# A part that defines a call is bound to it, and the twin that is written compiles. A part with another signature is refused.
# The part is a stand-in of its own (`probe`, with its own table of areas), so that no real part is in the way.
rm -rf bound
mkdir -p bound/std bound/gen
cp -rL "$library/std/src" bound/std/src
cp "$seam/gen.py" bound/gen/gen.py
echo "getpid probe" > bound/gen/areas.txt
cp "$here/std_windows/seam/getpid.rt" bound/std/src/os/windows/probe.rt
sed -i 's/^pub mod handle;/pub mod handle;\npub mod probe;/' bound/std/src/os/windows.rt
python3 bound/gen/gen.py bound/std/src > /dev/null
grep -q 'crate::os::windows::probe::getpid()' bound/std/src/os/linux.windows.rt ||
    { echo "the call getpid is not bound to probe::getpid"; exit 1; }
python3 bound/gen/gen.py --check bound/std/src > /dev/null
(cd bound && step interface std std/src/lib.rt "$work/bound.interface" --target x86_64-windows) ||
    { echo "std with a bound call does not compile for Windows"; exit 1; }
sed -i 's/pub unsafe fn getpid() -> isize/pub unsafe fn getpid(extra: u32) -> isize/' bound/std/src/os/windows/probe.rt
if python3 bound/gen/gen.py bound/std/src > bound.log 2>&1; then
    echo "gen.py accepted getpid with another signature"; exit 1
fi
grep -q 'probe::getpid does not have the signature' bound.log ||
    { echo "gen.py refused for another reason"; cat bound.log; exit 1; }

# The real part `env` binds `getpid` and `sched_getaffinity`, and the other calls that `areas.txt` gives it stay -38.
twin=$library/std/src/os/linux.windows.rt
grep -q 'crate::os::windows::env::getpid()' "$twin" || { echo "getpid is not bound to env::getpid"; exit 1; }
grep -q 'crate::os::windows::env::sched_getaffinity(' "$twin" || { echo "sched_getaffinity is not bound"; exit 1; }
grep -A1 'unsafe fn raw_getuid\|unsafe fn getuid' "$twin" | grep -q -- '-38' ||
    { echo "getuid does not answer -38"; exit 1; }

# `nanosleep` is bound to the part that owns it, and the twin is still what the generator writes. A part with another signature is refused.
twin=$library/std/src/os/linux.windows.rt
grep -q 'crate::os::windows::threads::nanosleep(' "$twin" || { echo "the call nanosleep is not bound to threads::nanosleep"; exit 1; }
rm -rf sleepchanged
mkdir -p sleepchanged/std
cp -rL "$library/std/src" sleepchanged/std/src
sed -i 's/pub unsafe fn nanosleep(request: \*const u8, remaining: \*mut u8)/pub unsafe fn nanosleep(request: *const u8)/' sleepchanged/std/src/os/windows/threads.rt
if python3 "$seam/gen.py" sleepchanged/std/src > sleepchanged.log 2>&1; then echo "gen.py accepted nanosleep with another signature"; exit 1; fi
grep -q 'threads::nanosleep does not have the signature' sleepchanged.log || { echo "gen.py refused for another reason"; cat sleepchanged.log; exit 1; }

# The streams are bound: each call that `areas.txt` gives to `streams` (and `read` and `write`, to `files`) calls the
# part, and the twin is still what the generator writes. A change of a signature in the part is refused, and the
# generator names it.
twin=$library/std/src/os/linux.windows.rt
for call in ioctl_tcgets clock_gettime getrandom exit_group; do
    grep -q "crate::os::windows::streams::$call(" "$twin" ||
        { echo "the call $call is not bound to streams::$call"; exit 1; }
done
for call in read write; do
    grep -q "crate::os::windows::files::$call(" "$twin" ||
        { echo "the call $call is not bound to files::$call"; exit 1; }
done
# The part `net` is bound too.
for call in socket bind listen accept accept4 accept4_no_address connect shutdown getsockname getpeername sendto recvfrom \
    recvfrom_no_address ioctl_fionbio poll; do
    grep -q "crate::os::windows::net::$call(" "$twin" ||
        { echo "the call $call is not bound to net::$call"; exit 1; }
done
# Every option call of `os/linux.rt` (56 of them) is bound, not -38.
options=$(grep -o 'pub fn \(set\|get\)sockopt_[a-z0-9_]*' "$library/std/src/os/linux.rt" | sed 's/pub fn //')
[[ $(echo "$options" | wc -l) == 56 ]] || { echo "os/linux.rt does not have 56 option calls"; exit 1; }
for call in $options; do
    grep -q "crate::os::windows::net::$call(" "$twin" ||
        { echo "the call $call is not bound to net::$call"; exit 1; }
done
rm -rf changed
mkdir -p changed/std
cp -rL "$library/std/src" changed/std/src
sed -i 's/size: usize, flags: u32) -> isize {/size: usize) -> isize {/' changed/std/src/os/windows/streams/random.rt
if python3 "$seam/gen.py" changed/std/src > changed.log 2>&1; then
    echo "gen.py accepted getrandom with another signature"
    exit 1
fi
grep -q 'streams::getrandom does not have the signature' changed.log ||
    { echo "gen.py refused for another reason"; cat changed.log; exit 1; }

# os.windows.rt is os.rt and `pub mod windows;`, as the Windows target reads them (comments left out).
code() { grep -v '^//' "$1"; }
diff <(code "$library/std/src/os.rt" | sed '/^pub mod unix;$/a pub mod windows;') <(code "$library/std/src/os.windows.rt") ||
    { echo "os.windows.rt is not os.rt with the line \`pub mod windows;\` after \`pub mod unix;\`"; exit 1; }

# A program that uses the helpers of the Windows part: it compiles for Windows and not for Linux.
deps=()
for crate in "${crates[@]}"; do
    [[ $crate == std ]] || deps+=(--interface "$work/below/$crate.interface" --codegen-interface "$work/below/$crate.codegen-interface")
done
# app NAME FOLDER ROOT [OPTION...] compiles ROOT in FOLDER against the std that std() wrote as full.NAME.
app() {
    (
        cd "$2"
        "$rattle" object --baseline --library-crates "$list" --crate-name app --output "$work/app.$1" "${@:4}" "${deps[@]}" \
            --interface "$work/full.$1.interface" --codegen-interface "$work/full.$1.codegen-interface" "$3"
    )
}
mkdir -p program
cp "$here/std_windows/uses.rt" program/app.rt
app windows program app.rt --target x86_64-windows
if app linux program app.rt 2> errors; then
    echo "a Linux program can use std::os::windows"
    exit 1
fi
grep -q 'windows' errors || { echo "the error for a Linux program that uses std::os::windows does not name it"; cat errors; exit 1; }

# The programs that run on Windows (`std_windows/files/`) compile for it. Nothing here runs them.
for program in calls public positional offsets stream_vectored status control socketcalls descriptors metadata; do
    rm -rf "program-$program"
    mkdir "program-$program"
    case $program in
        status|control|socketcalls|descriptors)
            cat "$here/std_windows/files/$program.rtpart" "$here/std_windows/files/common.rtpart" \
                > "program-$program/app.rt" ;;
        *) cp "$here/std_windows/files/$program.rt" "program-$program/app.rt" ;;
    esac
    app windows "program-$program" app.rt --target x86_64-windows
done

# `wide.rt`, `error.rt`, `consts.rt`, `types.rt`, `files/pure.rt`, `files/status.rt`, `paths/pure.rt`,
# `streams/pure.rt`, `net/names.rt` and `handle.rt`'s `descriptor_of` are plain code that does not need Windows, so
# they run here, as modules of a program.
rm -rf helpers
cp -r "$here/std_windows/helpers" helpers
mkdir -p helpers/os/windows/files helpers/os/windows/net helpers/os/windows/paths
for module in wide error consts handle; do cp "$library/std/src/os/windows/$module.rt" helpers/os/windows/; done
cp "$library/std/src/os/windows/files/pure.rt" "$library/std/src/os/windows/files/status.rt" helpers/os/windows/files/
cp "$library/std/src/os/windows/paths/pure.rt" helpers/os/windows/paths/
cp "$library/std/src/os/windows/net/descriptor.rt" "$library/std/src/os/windows/net/names.rt" "$library/std/src/os/windows/net/pure.rt" helpers/os/windows/net/
cp "$library/std/src/os/windows/types.rt" helpers/os/windows/
mkdir -p helpers/os/windows/streams
cp "$library/std/src/os/windows/streams/pure.rt" helpers/os/windows/streams/
app linux helpers main.rt
objects=()
for crate in "${crates[@]}"; do
    [[ $crate == std ]] && objects+=(full.linux.object) || objects+=("below/$crate.object")
done
"$rattle" link --unproved --library-crates "$list" --crate-name app --output helpers.exe app.linux "${objects[@]}"
chmod +x helpers.exe
# The layout of `struct stat` and `struct statx` that this machine's headers give (x86-64 Linux), which the helper
# program reads back from the bytes of `files/status.rt`.
cc -o layout "$here/std_windows/files/layout.c" || { echo "layout.c does not compile"; exit 1; }
./layout > layout.txt
status=0
./helpers.exe > helpers.out || status=$?
[[ $status == 0 ]] || { echo "helpers.exe exits with $status, the number of the check that failed"; exit 1; }
# The program says how many checks it ran. That is 11 of main's own, the last number that `files_checks` can return
# and the last that `status_checks` and `layout_checks` can (the largest `return N;` of each in the source), so a
# program that does not run its checks, or a check that is added and not counted, fails here.
ran=$(sed -n 's/^helpers: \([0-9]*\) checks passed$/\1/p' helpers.out)
source=$here/std_windows/helpers/main.rt
in_status=$(awk '/^fn (status|layout)_checks/ { on = 1 } on { print } on && /^}/ { on = 0 }' "$source" |
    grep -o 'return [0-9]*;' | grep -o '[0-9]*' | sort -n | tail -1)
outside=$(awk '/^fn (status|layout)_checks/ { on = 1 } !on { print } on && /^}/ { on = 0 }' "$source" |
    grep -o 'return [0-9]*;' | grep -o '[0-9]*' | sort -n | tail -1)
[[ -n $ran && $ran == $((11 + outside + in_status)) ]] ||
    { echo "helpers.exe ran '${ran:-no}' checks, the source has $((11 + outside + in_status))"; cat helpers.out
      exit 1; }

# The plain code of positional and vectored I/O (`files/positional/pure.rt`) runs here, in a program of its own. It says how
# many checks it ran, and the source's last `return N;` is that number.
rm -rf positional_helpers
cp -r "$here/std_windows/positional_helpers" positional_helpers
mkdir -p positional_helpers/os/windows/files/positional
for module in error consts; do cp "$library/std/src/os/windows/$module.rt" positional_helpers/os/windows/; done
cp "$library/std/src/os/windows/files/positional/pure.rt" positional_helpers/os/windows/files/positional/
app linux positional_helpers main.rt
"$rattle" link --unproved --library-crates "$list" --crate-name app --output positional_helpers.exe app.linux "${objects[@]}"
chmod +x positional_helpers.exe
status=0
./positional_helpers.exe > positional_helpers.out || status=$?
[[ $status == 0 ]] || { echo "positional_helpers.exe exits with $status, the number of the check that failed"; exit 1; }
positional_checks=$(sed -n 's/^positional_helpers: \([0-9]*\) checks passed$/\1/p' positional_helpers.out)
positional_last=$(grep -o 'return [0-9]*;' "$here/std_windows/positional_helpers/main.rt" | grep -o '[0-9]*' | sort -n | tail -1)
[[ -n $positional_checks && $positional_checks == "$positional_last" ]] ||
    { echo "positional_helpers.exe ran '${positional_checks:-no}' checks, the source has $positional_last"; cat positional_helpers.out; exit 1; }

# The plain code of `os/windows/env/` runs here as well, with a `kernel32` of the program's own. Its table of command
# lines is what the generator writes from the C runtime's answers.
python3 "$here/std_windows/windows/args/gen_table.py" "$here/std_windows/windows/args/cases.txt" \
    "$here/std_windows/windows/args/expected_c.txt" table.rt > /dev/null
cmp table.rt "$here/std_windows/env_helpers/table.rt" ||
    { echo "table.rt is not what windows/args/gen_table.py writes"; exit 1; }
rm -rf env_helpers
cp -r "$here/std_windows/env_helpers" env_helpers
mkdir -p env_helpers/os/windows/env
cp "$library/std/src/os/windows/wide.rt" "$library/std/src/os/windows/error.rt" env_helpers/os/windows/
for part in buffers command_line environment identity parse; do
    cp "$library/std/src/os/windows/env/$part.rt" env_helpers/os/windows/env/
done
app linux env_helpers main.rt
"$rattle" link --unproved --library-crates "$list" --crate-name app --output env_helpers.exe app.linux "${objects[@]}"
chmod +x env_helpers.exe
status=0
./env_helpers.exe || status=$?
[[ $status == 0 ]] || { echo "env_helpers.exe exits with $status, the number of the check that failed"; exit 1; }

# The conversions of the standard streams and the clock arithmetic (`streams/pure.rt`) are plain code, so they run
# here too.
rm -rf text
mkdir text
cp "$here/std_windows/text/main.rt" text/
cp "$library/std/src/os/windows/streams/pure.rt" text/
app linux text main.rt
"$rattle" link --unproved --library-crates "$list" --crate-name app --output text.exe app.linux "${objects[@]}"
chmod +x text.exe
status=0
./text.exe > text.out || status=$?
[[ $status == 0 ]] || { echo "text.exe exits with $status, the number of the check that failed"; exit 1; }
grep -qx 'text ok' text.out || { echo "text.exe did not print text ok"; exit 1; }

# What a `timespec` asks for (`threads/pure.rt`) is plain code too.
rm -rf sleep
mkdir sleep
cp "$here/std_windows/sleep/main.rt" sleep/
cp "$library/std/src/os/windows/threads/pure.rt" sleep/
app linux sleep main.rt
"$rattle" link --unproved --library-crates "$list" --crate-name app --output sleep.exe app.linux "${objects[@]}"
chmod +x sleep.exe
status=0
./sleep.exe || status=$?
[[ $status == 0 ]] || { echo "sleep.exe exits with $status, the number of the check that failed"; exit 1; }

# The programs that run on a Windows machine (`std_windows/windows/`) compile for Windows.
for program in args/argprint env/environment env/exitcode env/paths net/calls net/inherit net/join net/names net/options net/tcp \
    streams/stdin os_names; do
    rm -rf program
    mkdir -p program
    cp "$here/std_windows/windows/$program.rt" program/app.rt
    app windows program app.rt --target x86_64-windows || { echo "$program.rt does not compile for Windows"; exit 1; }
done
echo "std: Linux is unchanged, Windows compiles, the plain code of its parts runs ($ran checks of the helpers, $positional_checks of the positional helpers)"
