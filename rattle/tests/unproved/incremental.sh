#!/bin/bash
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

# After each edit, checks that an incremental build prints what a fresh one does, and that their
# programs exit alike. It runs those programs, so it needs a sandbox. Its last argument may be `--baseline`.
set -euo pipefail

rattle=$(realpath -s "$RATTLE")
core=$(realpath -s "$(dirname "$0")/../../library/core/core")
level=
[[ ${!#} != --baseline ]] || level=--baseline
mkdir -p "$1"
cd "$1"

# Builds a crate ahead of time, with this number in it.
build_low() {
    echo "pub const LOW: u8 = $1; pub fn low() -> u8 { $1 }" > low.rt
    local options=(--crate-name low --interface "$core.rti" --codegen-interface "$core.rtc" low.rt)
    "$rattle" interface --output low.rti --codegen-output low.rtc "${options[@]}"
    "$rattle" object --baseline --output low.rto "${options[@]}"
    "$rattle" bodies --output low.rtb "${options[@]}"
    "$rattle" export --crate-name low --output low.rtg low.rtb
    "$rattle" object --crate-name low --output low.rts low.rtb "$core.rtg"
}

build() {
    "$rattle" build --unproved $level --crate-name app "$@" \
        "core=$core.rti" low=low.rti,core lib=lib.rt,core,low app=app.rt,core,lib
}

status() {
    [[ -e $1 ]] || { echo none; return; }
    "./$1" && echo 0 || echo $?
}

# Takes the program's status, or `none` if the build should fail.
expect() {
    read -r answer <&"${COPROC[0]}"
    build --output fresh 2> fresh.errors && fresh=ok || fresh=failed
    diff fresh.errors errors
    found="$answer $(status app) $(status fresh)"
    [[ $found == "$fresh $1 $1" ]] || { echo "expected $fresh $1 $1, and found $found"; cat errors; exit 1; }
    : > errors
}

rebuild() {
    echo >&"${COPROC[1]}"
    expect "$1"
}

# edit FILE OLD NEW STATUS
edit() {
    text=$(< "$1")
    echo "${text/"$2"/"$3"}" > "$1"
    rebuild "$4"
}

build_low 1
echo '#![cfg(test)] fn left_out() {}' > tests.rs
cat > lib.rt <<'END'
mod tests;
#[derive(Clone, Copy)]
pub struct Pair { pub x: u8, pub y: u8 }
pub const STEP: u8 = 4;
pub fn pair() -> Pair { Pair { x: low::low() + low::LOW, y: 8 } }
pub fn pick<T: Copy>(a: T, b: T) -> T { a }
END
echo 'fn main() -> u8 { let it = lib::pair(); lib::pick(it.x, it.y) + lib::STEP + 10 }' > app.rt

coproc build --incremental --output app 2>> errors
server=$COPROC_PID
expect 16
rebuild 16

# An edit to a body patches the same file, even after builds that failed.
exec 3< app
edit app.rt 10 true none
rebuild none
edit app.rt true 20 26
cmp app - <&3

# An edit reaches the crates above it.
edit lib.rt 'STEP: u8 = 4' 'STEP: u8 = 5' 27
edit lib.rt 'pub x: u8, pub y: u8' 'pub y: u8, pub x: u8' 27
build_low 2
rebuild 29
edit lib.rt '{ a }' '{ b }' 33
edit lib.rt 'pub fn pick' 'fn pick' none
edit lib.rt 'fn pick' 'pub fn pick' 33

# A module's file comes, and is left out for a while.
edit app.rt '20 }' 'inner::get() } mod inner;' none
echo 'pub fn get() -> u8 { 30 }' > inner.rs
rebuild 43
edit inner.rs pub '#![cfg(test)] pub' none
edit inner.rs '#![cfg(test)] ' '' 43

# The link fails.
edit app.rt 'fn main' 'fn other' none
edit app.rt 'fn other' 'fn main' 43

# Something else removes, overwrites or links to the executable.
rm app
edit inner.rs 30 31 44
cp fresh app
edit inner.rs 31 32 45
ln app linked
edit inner.rs 32 33 46
[[ $(status linked) == 45 ]]

# Two imports with no name change places, and a third one comes, goes and comes again.
cp inner.rs plain
cat > inner.rs <<'END'
mod traits {
    pub trait One { fn one(&self) -> u8 { 1 } }
    pub trait Two { fn two(&self) -> u8 { 2 } }
    impl One for u8 {}
    impl Two for u8 {}
    pub trait Three {}
}
mod sum {
    use super::traits::One as _; use super::traits::Two as _;
    pub fn get() -> u8 { 0u8.one() + 0u8.two() }
}
pub fn get() -> u8 { sum::get() }
END
rebuild 16
edit inner.rs 'One as _; use super::traits::Two' 'Two as _; use super::traits::One' 16
edit inner.rs 'One as _;' 'One as _; use super::traits::Three as _;' 16
edit inner.rs ' use super::traits::Three as _;' '' 16
edit inner.rs 'One as _;' 'One as _; use super::traits::Three as _;' 16

# An imported variant hides a glob's trait, and then goes.
cat > inner.rs <<'END'
mod traits {
    pub trait One { fn get(&self) -> u8 { 1 } }
    impl One for super::Outer {}
}
pub enum Sort { Only }
pub struct Outer;
pub struct Inner;
impl Inner { pub fn get(&self) -> u8 { 2 } }
impl core::ops::Deref for Outer { type Target = Inner; fn deref(&self) -> &Inner { &Inner } }
mod calls {
    use super::traits::*; use super::Sort::Only as One;
    pub fn get() -> u8 { super::Outer.get() }
}
pub fn get() -> u8 { calls::get() }
END
rebuild 15
edit inner.rs ' use super::Sort::Only as One;' '' 14

# A body's `Self` names a generic associated type, whose value changes in the crate below.
echo 'pub trait Rows { type Of<T>; } impl Rows for u8 { type Of<T> = [T; 2]; }' >> lib.rt
cat > inner.rs <<'END'
struct Grid<T, R>(R, core::marker::PhantomData<T>);
impl<T> Grid<T, <u8 as lib::Rows>::Of<T>> {
    fn size() -> u8 { core::mem::size_of::<Self>() as u8 }
}
pub fn get() -> u8 { Grid::<u8, _>::size() }
END
rebuild 15
edit lib.rt '[T; 2]' '[T; 5]' 18
edit lib.rt '[T; 5]; }' '(T, Cell); } pub struct Cell(u8);' 15
edit lib.rt 'Cell(u8)' 'Cell(u8, u8)' 16
cp plain inner.rs
rebuild 46

# A static's pointers lead elsewhere or move, and another's alignment grows.
cp inner.rs plain
cat > inner.rs <<'END'
static BITS: [u8; 3] = [1, 2, 4];
static ONE: &u8 = &BITS[0];
static SOME: [Option<&u8>; 3] = [Some(&BITS[0]), None, None];
#[repr(align(16))]
struct Aligned(u8);
static ALIGNED: Aligned = Aligned(0);
fn at(index: usize) -> u8 { match SOME[index] { Some(it) => *it, None => 0 } }
fn is_off() -> bool { &ALIGNED as *const Aligned as usize % core::mem::align_of::<Aligned>() != 0 }
pub fn get() -> u8 { *ONE + 8 * (at(0) + at(1) + at(2)) + 100 * is_off() as u8 }
END
rebuild 22
edit inner.rs '&u8 = &BITS[0]' '&u8 = &BITS[1]' 23
edit inner.rs 'Some(&BITS[0]), None, None' 'None, Some(&BITS[1]), Some(&BITS[2])' 63
edit inner.rs 'align(16)' 'align(4096)' 63
cp plain inner.rs
rebuild 46

# It ends with its input.
input=${COPROC[1]}
exec {input}>&-
wait "$server"

# With --watch, it sees an edit by itself, even one that keeps an old file's size and time.
sleep 5
coproc "$rattle" build --unproved $level --watch --crate-name app --output app \
    "core=$core.rti" low=low.rti,core lib=lib.rt,core,low app=app.rt,core,lib 2>> errors
trap "kill $COPROC_PID" EXIT
expect 46

touch -r inner.rs time
text=$(< inner.rs)
echo "${text/33/34}" 1<> inner.rs
touch -r time inner.rs
expect 47

# It also sees a second file for a module.
touch inner.rt
expect none
rm inner.rt
expect 47

# A built crate loses its interface and gets it back, with no source edit.
mv low.rti low.saved
expect none
mv low.saved low.rti
expect 47
