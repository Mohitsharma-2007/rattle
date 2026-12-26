#!/bin/bash
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

# Checks the steps of a dev build. It runs no code that they emit.
set -euo pipefail

rattle=$(realpath -s "$RATTLE")
core=$(realpath -s "$(dirname "$0")/../../../library/core/src/lib.rt")
mkdir -p "$1"
cd "$1"

# step STEP CRATE ARGUMENT...
step() {
    "$rattle" "$1" --crate-name "$2" --library-crates core --output "$2.$1" "${@:3}"
}

# refuses MESSAGE STEP CRATE ARGUMENT...
refuses() {
    ! step "${@:2}" 2> errors && grep -qF "$1" errors || { echo "$2 should say: $1"; cat errors; exit 1; }
}

# specialize CRATE ARGUMENT...
specialize() {
    "$rattle" object --crate-name "$1" --output "$1.rts" "${@:2}"
}

# front CRATE ROOT DEPENDENCY...
front() {
    local name kind words=()
    for name in "${@:3}"; do
        words+=(--interface "$name.interface" --codegen-interface "$name.codegen-interface")
    done
    for kind in interface codegen-interface; do
        step $kind "$1" "${words[@]}" "$2"
    done
    step bodies "$1" --export-output "$1.rtg" "${words[@]}" "$2"
    step object "$1" --baseline "${words[@]}" "$2"
    step export "$1" "$1.bodies"
    cmp "$1.rtg" "$1.export"
}

# library FIELD_TYPE START
library() {
    cat > lib.rt << END
#[derive(Drop)]
pub struct Counted<T> { pub count: $1, pub value: T }

pub fn counted<T>(value: T) -> Counted<T> { Counted { count: start() as $1, value } }

fn start() -> u8 { $2 }
END
    front lib lib.rt core
}

echo 'fn main() -> u8 { lib::counted(7u8).value }' > app.rt
front core "$core"
library u16 1
front app app.rt core lib

# A dev build has notes only if it asks.
specialize core --notes core.bodies 2> note
grep -q 'no theorem covers' note
specialize core core.bodies 2> note
[[ ! -s note ]]

# O3 has them unasked, but for the library's own crates.
specialize lib -O3 lib.bodies core.bodies 2> note
grep -q 'no theorem covers' note
specialize core -O3 --library-crates core core.bodies 2> note
[[ ! -s note ]]
specialize core -O3 --library-crates core --notes core.bodies 2> note
grep -q 'is left to the baseline generator' note
specialize core core.bodies

specialize lib lib.bodies core.export
specialize app app.bodies core.export lib.export
step link app --unproved {core,lib,app}.rts

# No step on the way to a verdict takes fuel, but for the verdict itself.
refuses 'take `--fuel`' theorem app --fuel 1

# Each preset has its own options.
refuses 'found `-O2`' object app -O2 app.bodies
refuses 'only one of' object app -O3 --baseline app.bodies
refuses 'only a dev build' object app -O3 --fuel 1 app.bodies
refuses '`--whole-program` needs' object app --whole-program app.bodies
refuses '`--no-fallback` needs' object app --no-fallback app.bodies
refuses 'nor `--watch`' build app --unproved -O3 --incremental app=app.rt
refuses 'takes what `bodies` writes' object other app.rt

# One process gives the executable that the steps do, on any number of threads.
crates=("core=$core" lib=lib.rt,core app=app.rt,core,lib)
ln -s elsewhere app.link.0.partial  # a link there is passed over, and not followed
step link app --unproved {core,lib,app}.object
[ ! -e elsewhere ]
step build app --unproved --baseline "${crates[@]}" 2> note
grep -q 'no theorem covers' note
cmp app.link app.build

step build app --unproved "${crates[@]}"
mv app.build alone
step build app --unproved --threads 8 "${crates[@]}"
cmp alone app.build

cp core.interface core.rti
cp core.codegen-interface core.rtc
cp core.object core.rto
cp core.export core.rtg
step build app --unproved --baseline --threads 8 core=core.rti "${crates[@]:1}"
cmp app.link app.build

# O3 gives one executable, from source or from built crates.
cp core.bodies core.rtb
step build app --unproved -O3 "${crates[@]}"
mv app.build from_source
step build app --unproved -O3 core=core.rti "${crates[@]:1}"
cmp from_source app.build
cp lib.interface lib.rti
cp lib.codegen-interface lib.rtc
cp lib.bodies lib.rtb
step build app --unproved -O3 core=core.rti lib=lib.rti "${crates[@]:2}"
cmp from_source app.build
refuses 'would overwrite an input' build app --unproved -O3 --output core.rtb core=core.rti

# A copy whose frame is too large makes O3 try again with shared code.
{
    echo '#![dialect(Rust)] use core::hint::black_box;'
    echo '#[inline(never)] fn same<T>(it: T) -> T { it }'
    echo 'fn many<T: Copy>(first: &T) { let mut it = *first;'
    for _ in {1..140}; do echo 'let copy = same(it); it = *black_box(&copy);'; done
    echo 'black_box(&it); }'
    echo 'static LARGE: [u8; 1 << 24] = [0; 1 << 24];'
    echo 'fn main() { if black_box(false) { many(&LARGE); } }'
} > copies.rt
step bodies copies --interface core.interface --codegen-interface core.codegen-interface copies.rt
step object copies -O3 copies.bodies core.export 2> note
grep -q 'no specialized copies' note

# An impl for one of core's types reaches a crate that doesn't depend on the impl's own.
echo 'pub trait Weigh { fn weight(&self) -> u8; } impl<T> Weigh for Option<T> { fn weight(&self) -> u8 { 1 } }' > low.rt
echo 'pub use low::Weigh;' > middle.rt
echo 'use middle::Weigh; fn main() -> u8 { Some(0u8).weight() }' > top.rt
step build top --unproved core=core.rti low=low.rt,core middle=middle.rt,core,low top=top.rt,core,middle

# Each build names a function that no crate defines, whether a call or a static leads to it.
echo 'unsafe extern "Rattle" { pub safe fn hook(x: u8) -> u8; } pub fn seven() -> u8 { 7 }' > hooks.rt
echo 'fn main() -> u8 { hooks::hook(1) }' > calls.rt
echo 'static HOOK: fn(u8) -> u8 = hooks::hook; fn main() -> u8 { HOOK(hooks::seven()) }' > points.rt
undefined='no object defines `hooks::extern-hook`'
for level in --baseline --fuel=1 -O3; do
    refuses "$undefined" build calls --unproved ${level/=/ } core=core.rti hooks=hooks.rt,core calls=calls.rt,core,hooks
done
refuses "$undefined" build points --unproved -O3 core=core.rti hooks=hooks.rt,core points=points.rt,core,hooks

front hooks hooks.rt core
front calls calls.rt core hooks
step object calls -O3 --whole-program {calls,core,hooks}.bodies
refuses "$undefined" link calls --unproved calls.object

refuses 'has to come before' build app --unproved app=app.rt,core
refuses 'two crates are named' build app --unproved core=core.rti core=core.rti

# An interface leaves out core's items, so a dependent needs that very core.
cp -rL "$(dirname "$core")" other
rm -f other/lib.rt
{ cat "$core" && echo 'pub fn added() {}'; } > other/lib.rt
"$rattle" interface --library-crates core --crate-name core --output other.interface other/lib.rt
refuses 'built against a `core`' mir app --interface lib.interface app.rt
refuses 'built against a `core`' mir app --interface other.interface --interface lib.interface app.rt

# The interpreter prints a panic's message, and a seed moves its addresses.
interpret() {
    step mir app --interface core.interface --codegen-interface core.codegen-interface app.rs
    step interpret app {core,app}.mir "$@"
}
step mir core "$core"
echo 'fn inverse(n: u8) -> u8 { 1 / n } fn main() -> u8 { inverse(0) }' > app.rs
! interpret 2> errors || exit 1
grep -q 'divide by zero' errors
grep -q '^error: the program was stopped, since it aborted' errors
grep -q '^aborted' app.interpret

# A limit stops a program too, and the message names its option. A number that main returns is no failure.
echo 'fn main() -> u8 { loop {} }' > app.rs
step mir app --interface core.interface --codegen-interface core.codegen-interface app.rs
refuses '`--max-interpreted-steps`' interpret app {core,app}.mir --max-interpreted-steps 1000
grep -q '^ran out of steps' app.interpret
echo 'fn main() -> u8 { 3 }' > app.rs
interpret 2> errors
grep -qx 'returned 3' app.interpret
[ ! -s errors ]

echo 'fn main() -> u8 { let it = 0u8; ((&raw const it).addr() >> 12) as u8 }' > app.rs
interpret
mv app.interpret first
interpret --seed 1
! cmp -s first app.interpret || exit 1
refuses 'only `interpret`' mir app --seed 1 app.rs

# The threads don't affect an object.
mv core.rts alone
specialize core --threads 8 core.bodies
cmp alone core.rts

# An edit to a plain function's body stops at its own crate.
mv lib.export before
library u16 2
cmp before lib.export

# An object that relied on an old layout doesn't link.
library u32 2
specialize lib lib.bodies core.export
refuses 'another version of `lib`' link app --unproved {core,lib,app}.rts
