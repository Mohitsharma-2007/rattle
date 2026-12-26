#!/bin/bash
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

# More edits than incremental.sh has: those that patch the executable, that touch the disk in odd ways,
# and that change a built crate's files. It runs the programs, so it needs a sandbox. Its last argument
# may be `--baseline`.
set -euo pipefail

rattle=$(realpath -s "$RATTLE")
core=$(realpath -s "$(dirname "$0")/../../library/core/core")
level=
[[ ${!#} != --baseline ]] || level=--baseline
mkdir -p "$1"
cd "$1"

# Builds a crate ahead of time, from this text.
build_low() {
    echo "$1" > low.rt
    local options=(--crate-name low --interface "$core.rti" --codegen-interface "$core.rtc" low.rt)
    "$rattle" interface --output low.rti --codegen-output low.rtc "${options[@]}"
    "$rattle" object --baseline --output low.rto "${options[@]}"
    "$rattle" bodies --output low.rtb "${options[@]}"
    "$rattle" export --crate-name low --output low.rtg low.rtb
    "$rattle" object --crate-name low --output low.rts low.rtb "$core.rtg"
}

crates=("core=$core.rti" low=low.rti,core app=app.rt,core,low)

status() {
    [[ -f $1 ]] || { echo none; return; }
    "./$1" && echo 0 || echo $?
}

# Takes the program's status, or `none` if the build should fail.
expect() {
    read -r answer <&"${COPROC[0]}"
    "$rattle" build --unproved $level --crate-name app --output fresh "${crates[@]}" 2> fresh.errors &&
        fresh=ok || fresh=failed
    diff fresh.errors errors
    found="$answer $(status app) $(status fresh)"
    [[ $found == "$fresh $1 $1" ]] || { echo "expected $fresh $1 $1, and found $found"; cat errors; exit 1; }
    : > errors
}

rebuild() {
    echo >&"${COPROC[1]}"
    expect "$1"
}

start() {
    echo 'fn main() -> u8 { 1 }' > app.rt
    coproc "$rattle" build --unproved $level --incremental --crate-name app --output app "${crates[@]}" 2>> errors
    expect 1
}

stop() {
    local input=${COPROC[1]} server=$COPROC_PID
    exec {input}>&-
    wait "$server"
}

# Waits through the builds that see only a part of the change.
reach() {
    until [[ $(status app) == "$1" ]]; do read -r -t 60 answer <&"${COPROC[0]}"; done
}

# program TEXT STATUS
program() {
    echo "#![dialect(Rust)] use core::hint::black_box; $1" > app.rt
    rebuild "$2"
}

# Writes a new file, and renames it over the old one, as many editors do.
save() {
    echo "$2" > saved
    mv saved "$1"
}

steps() {
    for ((step = 0; step < $1; step++)); do echo 'it = black_box(it) + 1;'; done
}

low='#[derive(Clone, Copy)] pub struct Cell { pub it: u8 } pub fn cell() -> Cell { Cell { it: 1 } }
    #[inline(never)] pub fn plain() -> u8 { 2 } pub fn generic<T>() -> u8 { 3 }'
build_low "$low"

# A function is over MAX_TAG_TESTS, so it isn't specialized. Its callers inline it, since its reads are dead.
# Takes its value, its callee's attribute, the body of `main` and the status.
tags() {
    program "#[repr(u32)] pub enum Wide { $(for n in {1..1000}; do echo "V$n = $((2 * n)),"; done) }
        #[inline] pub fn small(_: Wide, some: Option<u8>) -> u8 {
            if false { $(for _ in {1..200}; do echo 'if let None = some { return 0; }'; done) }
            leaf() + $1
        }
        $2 fn leaf() -> u8 { 0 }
        fn main() -> u8 { $3 }" $4
}
call='small(Wide::V1, None)'

# It gets its first caller. Each case has its own session, as a longer one would make all its code again.
start
tags 1 '' 0 0
tags 1 '' "$call" 1
tags 2 '' "$call" 2
stop

# One edit changes `main` and lets `leaf` be inlined, so `small` is then made again by itself.
start
tags 1 '#[inline(never)]' "$call" 1
tags 1 '' "$call + 10" 11
tags 2 '' "$call + 10" 12
stop

start

# A function outgrows its place, and shrinks again. Its callers and the pointers to it follow.
grown() {
    program "#[inline(never)] fn count() -> u8 { let mut it = 0; $(steps $1) it }
        static POINTER: fn() -> u8 = count;
        fn main() -> u8 { count() + black_box(POINTER)() }" $(($1 * 2))
}
grown 1
grown 100
grown 2

# Statics come, grow and go.
program 'static A: [u8; 2] = [1, 2]; fn main() -> u8 { black_box(&A)[1] }' 2
program 'static A: [u8; 9000] = [3; 9000]; static B: &str = "b";
    fn main() -> u8 { black_box(&A)[8999] + black_box(B).len() as u8 }' 4
program 'static B: &str = "longer"; fn main() -> u8 { black_box(B).len() as u8 }' 6

# A pointer in a static moves inside its target, and then goes.
pointer() {
    program "static ROW: [u8; 4] = [10, 11, 12, 13]; static AT: Option<&u8> = $1;
        fn main() -> u8 { match black_box(&AT) { Some(it) => **it, None => 9 } }" $2
}
pointer 'Some(&ROW[1])' 11
pointer 'Some(&ROW[3])' 13
pointer None 9
pointer 'Some(&ROW[0])' 10

# A static's alignment changes, and its size stays.
for align in 16 4096 64; do
    program "#[repr(align($align))] struct Aligned([u8; 4096]); static BEFORE: u8 = 1;
        static IT: Aligned = Aligned([0; 4096]);
        fn main() -> u8 { *black_box(&BEFORE) + (black_box(&IT.0).as_ptr().addr() % $align != 0) as u8 }" 1
done

# A table gains a method, and its type changes size.
table() {
    program "trait Weigh { $1 fn weight(&self) -> u8; } struct It($2, u8);
        impl Weigh for It { fn weight(&self) -> u8 { self.1 } }
        fn main() -> u8 { let it: &dyn Weigh = black_box(&It(0, 7)); it.weight() }" 7
}
table '' u8
table 'fn other(&self) -> u8 { 0 }' u8
table 'fn other(&self) -> u8 { 0 }' u64

# Copies of a generic function come and go.
copies() {
    program "#[inline(never)] fn size<T>() -> u8 { black_box(size_of::<T>() as u8) } fn main() -> u8 { $1 }" $2
}
copies 'size::<u8>()' 1
copies 'size::<u8>() + size::<u32>()' 5
copies 'size::<u32>()' 4

# A built crate changes in a body, in a generic body, and in a layout.
program 'fn main() -> u8 { low::cell().it + low::plain() + low::generic::<u8>() }' 6
build_low "${low/'{ 2 }'/'{ 12 }'}"
rebuild 16
build_low "${low/'{ 3 }'/'{ 23 }'}"
rebuild 26
# Only the generic body changes this time.
build_low "$low"
rebuild 6
wider=${low/'pub it: u8'/'pub first: u64, pub it: u8'}
build_low "${wider/'it: 1'/'first: 0, it: 31'}"
rebuild 36

# One of its files is missing, cut short, or left over from another version.
build_low "$low"
rebuild 6
objects='low.rts low.rtg'
[[ -z $level ]] || objects=low.rto
for file in low.rti low.rtc $objects; do
    mv $file away
    rebuild none
    head -c 20 away > $file
    rebuild none
    mv away $file
    rebuild 6
done
cp low.rto old.rto
cp low.rts old.rts
build_low "${wider/'it: 1'/'first: 0, it: 41'}"
mv old.rto low.rto
mv old.rts low.rts
rebuild none
build_low "$low"
rebuild 6

# A module is saved by a rename at the same size, and then moves into a folder.
echo 'pub fn get() -> u8 { 50 }' > inner.rt
program 'mod inner; fn main() -> u8 { inner::get() }' 50
save inner.rt 'pub fn get() -> u8 { 51 }'
rebuild 51
mkdir inner
echo 'pub fn get() -> u8 { 52 }' > inner/deeper.rt
save inner.rt 'mod deeper; pub use deeper::get;'
rebuild 52
mv inner moved
rebuild none
mv moved inner
rebuild 52

# Its file becomes the folder's, and comes back.
mv inner.rt inner/mod.rs
rebuild 52
mv inner/mod.rs inner.rt
rebuild 52

# An edit keeps the size and the time.
touch -r inner/deeper.rt time
echo 'pub fn get() -> u8 { 53 }' 1<> inner/deeper.rt
touch -r time inner/deeper.rt
rebuild 53

# An included file changes, long after the file that includes it.
printf 4 > digit
program 'fn main() -> u8 { include_str!("digit").as_bytes()[0] }' 52
sleep 5
rebuild 52
printf 6 > digit
rebuild 54

# include_bytes! takes bytes that are no text, and changes with its file too.
printf '\377\000\042' > raw
program 'fn main() -> u8 { let it = include_bytes!("raw"); it[0] - it[2] - it.len() as u8 + it[1] }' 218
sleep 5
rebuild 218
printf '\376\000\042' > raw
rebuild 217

# The executable is running, or has become a link to a file, which stays as it was.
echo '#![dialect(Rust)] use core::hint::black_box; fn main() -> u8 { while black_box(true) {} 60 }' > app.rt
echo >&"${COPROC[1]}"
read -r answer <&"${COPROC[0]}"
: > errors
./app &
running=$!
sleep 1
program 'fn main() -> u8 { while black_box(false) {} 60 }' 60
kill $running
mv app other
ln -s other app
program 'fn main() -> u8 { while black_box(false) {} 61 }' 61
[[ $(status other) == 60 ]]

# It leaves nothing but the executable.
stop
[[ $(echo app*) == 'app app.rt' ]]

# With --watch, it sees a rename, the second of two quick edits, and a built crate's new files.
coproc "$rattle" build --unproved $level --watch --crate-name app --output app "${crates[@]}" 2>> errors
trap "kill $COPROC_PID" EXIT
expect 61
save app.rt 'fn main() -> u8 { 62 }'
expect 62
echo 'fn main() -> u8 { 63 }' > app.rt
echo 'fn main() -> u8 { 64 }' > app.rt
reach 64
save app.rt 'fn main() -> u8 { low::plain() }'
reach 2
build_low "${low/'{ 2 }'/'{ 65 }'}"
reach 65
