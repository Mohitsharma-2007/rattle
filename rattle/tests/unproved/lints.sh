#!/bin/bash
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

# Checks what the lint step warns about, what it leaves alone, and how an attribute sets a lint.
set -euo pipefail

rattle=$(realpath -s "$RATTLE")
mkdir -p "$1"
cd "$1"

# lint FILE
lint() {
    "$rattle" lint --crate-name app --output app.lints "$1" 2> printed
}

# finds FILE LINE...: the step succeeds with just these warnings, each at its place, and writes what it prints.
finds() {
    lint "$1" || { echo "$1 should only warn"; cat printed; exit 1; }
    cmp printed app.lints
    shorten printed > found
    printf '%s\n' "${@:2}" | grep . > wanted || true
    diff wanted found || { echo "the warnings differ in $1"; cat printed; exit 1; }
}

# fails FILE LINE...: the same, for a crate that has an error.
fails() {
    ! lint "$1" || { echo "$1 should fail"; exit 1; }
    [[ ! -e app.lints ]]
    shorten printed > found
    printf '%s\n' "${@:2}" > wanted
    diff wanted found || { echo "the errors differ in $1"; cat printed; exit 1; }
}

# Puts each message on a line with its place.
shorten() {
    awk '/^(warning|error): / { message = $0 } $1 == "-->" { print $2 " " message }' "$1"
}

# In both kinds of file.
for file in used.rs used.rt; do
    cat > $file <<'END'
struct Point { x: u32, y: u32 }
const LIMIT: u32 = 3;
const _: u32 = 4;
static NAMES: [u32; 2] = [1, 2];
type Pair = (u32, u32);
trait Shape { fn area(&self, scale: u32) -> u32; }
impl Shape for Point { fn area(&self, scale: u32) -> u32 { self.x * self.y * scale } }
impl Point { fn swapped(self) -> Pair { let Point { x, y } = self; (y, x) } }
pub fn public(_ignored: u32) {}
#[no_mangle]
extern "C" fn exported() {}
macro_rules! call { ($name:ident) => { $name() } }
fn from_a_macro() -> u32 { 5 }
fn closures(all: &[u32]) -> u32 {
    let add = |a: u32, b: u32| a + b;
    let mut sum = 0;
    for &it in all { sum = add(sum, it); }
    match sum { 0 => 1, other if other > LIMIT => other, _ => NAMES[0] }
}
fn main() {
    let (a, b) = Point { x: 1, y: 2 }.swapped();
    let _ = closures(&[a, b, call!(from_a_macro)]);
    let shown = 7;
    println!("{shown}");
}
END
    finds $file

    cat > un$file <<'END'
fn main() {
    // A comment that has count is no use.
    let count = 1;
    let mut later: u32;
    let (first, second) = (1, 2);
    let add = |left: u32, right: u32| left + first;
    if let Some(inner) = Some(add(1, 2)) {}
    for index in 0..3 {}
}
fn helper(size: u32, _kept: u32) { helper(1, 2) }
struct Lonely;
enum Choice { One }
const SIZE: u32 = 1;
static PLACE: u32 = 1;
type Alias = u32;
pub struct Shown;
impl Shown {
    fn hidden(&self) {}
    pub fn seen(&self, depth: u32) {}
}
pub(crate) fn inside() {}
union Bits { whole: u32, half: u16 }
END
    finds un$file \
        "un$file:3:9 warning: unused variable: \`count\` [unused_variables]" \
        "un$file:4:13 warning: unused variable: \`later\` [unused_variables]" \
        "un$file:5:17 warning: unused variable: \`second\` [unused_variables]" \
        "un$file:6:27 warning: unused variable: \`right\` [unused_variables]" \
        "un$file:7:17 warning: unused variable: \`inner\` [unused_variables]" \
        "un$file:8:9 warning: unused variable: \`index\` [unused_variables]" \
        "un$file:10:4 warning: function \`helper\` is never used [dead_code]" \
        "un$file:10:11 warning: unused variable: \`size\` [unused_variables]" \
        "un$file:11:8 warning: struct \`Lonely\` is never used [dead_code]" \
        "un$file:12:6 warning: enum \`Choice\` is never used [dead_code]" \
        "un$file:13:7 warning: constant \`SIZE\` is never used [dead_code]" \
        "un$file:14:8 warning: static \`PLACE\` is never used [dead_code]" \
        "un$file:15:6 warning: type alias \`Alias\` is never used [dead_code]" \
        "un$file:18:8 warning: function \`hidden\` is never used [dead_code]" \
        "un$file:19:24 warning: unused variable: \`depth\` [unused_variables]" \
        "un$file:21:15 warning: function \`inside\` is never used [dead_code]" \
        "un$file:22:7 warning: union \`Bits\` is never used [dead_code]"
    grep -qx 'found 17 warnings' printed
done

# In both kinds of file.
for file in kept.rs kept.rt; do
    cat > $file <<'END'
use std::cmp::Ordering;
use std::collections::{self, BTreeMap as Map, HashSet};
use std::fmt::Write;
use inner::{by_size, Shape, Unknown};
use inner::made;
use inner::*;
use other::Anything;
pub use inner::Size;
#[cfg(any())]
use inner::gone;
use std::rc::Rc as _;
mod inner {
    pub trait Shape { fn area(&self) -> u32 { 1 } }
    impl Shape for u32 {}
    pub struct Size;
    pub impl Clone for Size as by_size { fn clone(&self) -> Size { Size } }
    pub fn made() {}
    mod below { pub fn go(it: super::super::HashSet<u32>) { drop(it) } }
}
macro_rules! make { () => { made() } }
fn main() {
    make!();
    let order: Option<Ordering> = None;
    let map: collections::BTreeSet<Map<u32, u32>> = Default::default();
    drop((order, map));
}
END
    finds $file

    cat > un$file <<'END'
use std::cmp::Ordering;
use std::collections::{self, BTreeMap as Map, HashSet};
use inner::{Choice, LIMIT, Choice::One};
use crate::inner::{made, Shown, Size as Other};
mod inner;
fn main() {}
END
    rm -f inner.rs
    cat > inner.${file#*.} <<'END'
pub enum Choice { One }
pub const LIMIT: u32 = 1;
pub struct Size;
pub trait Shown {}
pub fn made() {}
END
    finds un$file \
        "un$file:1:15 warning: unused import: \`std::cmp::Ordering\` [unused_imports]" \
        "un$file:2:24 warning: unused import: \`std::collections\` [unused_imports]" \
        "un$file:2:42 warning: unused import: \`std::collections::BTreeMap\` [unused_imports]" \
        "un$file:2:47 warning: unused import: \`std::collections::HashSet\` [unused_imports]" \
        "un$file:3:21 warning: unused import: \`inner::LIMIT\` [unused_imports]" \
        "un$file:3:36 warning: unused import: \`inner::Choice::One\` [unused_imports]" \
        "un$file:4:20 warning: unused import: \`crate::inner::made\` [unused_imports]" \
        "un$file:4:41 warning: unused import: \`crate::inner::Size\` [unused_imports]"
done

# Any of these may change the variable, or it is another's `mut`.
for file in changed.rs changed.rt; do
    cat > $file <<'END'
struct Pair { a: Vec<u32>, b: (u32, [u32; 2]) }
fn set(it: &mut u32) { *it = 1; }
fn go(mut by_name: u32, mut all: Vec<u32>, mut pair: Pair, pointer: *mut u32) -> u32 {
    by_name += 1;
    all.push(by_name);
    pair.b.1[0] = 2;
    pair.a[..].reverse();
    let (mut left, mut right) = (1, 2);
    (left, right) = (right, left);
    let mut borrowed = left;
    set(&mut borrowed);
    let mut again = Pair { a: Vec::new(), b: (1, [1, 2]) };
    set(&mut (again.b).0);
    if (again).a.pop().is_some() {}
    let mut count = 0;
    let mut add = |by: u32| count += by;
    add(1);
    let mut text = String::new();
    let _ = write!(text, "{pointer:?}");
    let mut later;
    later = right;
    let mut some = Some(1);
    if let Some(it) = &mut some { *it = 2; }
    let mut other = Some(1);
    if let Some(ref mut it) = other { *it = 2; }
    borrowed + count + later
}
fn matched(mut state: Option<Vec<u32>>) {
    assert!(state.take().is_none());
}
fn main() { go(1, Vec::new(), Pair { a: Vec::new(), b: (1, [1, 2]) }, std::ptr::null_mut()); matched(None) }
END
    finds $file

    cat > un$file <<'END'
struct Pair { a: u32, b: u32 }
fn go(mut size: u32, all: &mut [u32]) -> u32 {
    all[0] = size;
    let mut kept = vec![size];
    let mut pair = Pair { a: 1, b: 2 };
    let (mut first, second) = (kept.len(), pair.a == 1);
    for mut index in 0..first { drop(index); }
    let other = Pair { a: pair.b, b: 1 };
    match kept.iter().next() { Some(mut it) if second => *it, _ => other.a + other.b }
}
fn main() { go(1, &mut [1]); }
END
    finds un$file \
        "un$file:2:11 warning: variable \`size\` doesn't need to be \`mut\` [unused_mut]" \
        "un$file:4:13 warning: variable \`kept\` doesn't need to be \`mut\` [unused_mut]" \
        "un$file:5:13 warning: variable \`pair\` doesn't need to be \`mut\` [unused_mut]" \
        "un$file:6:14 warning: variable \`first\` doesn't need to be \`mut\` [unused_mut]" \
        "un$file:7:13 warning: variable \`index\` doesn't need to be \`mut\` [unused_mut]" \
        "un$file:9:41 warning: variable \`it\` doesn't need to be \`mut\` [unused_mut]"
done

# What a pin borrows has to be `mut`.
cat > pinned.rt <<'END'
struct Site { plot: u32 }
fn tick(it: &pin mut u32, other: &&pin mut u32) { drop((it, other)); }
fn go(mut clock: u32, mut site: Site) {
    drop(&pin mut clock);
    let plot = &pin mut site.plot;
    drop(plot);
}
fn main() { drop(tick); go(1, Site { plot: 1 }); }
END
finds pinned.rt

for file in results.rs results.rt; do
    cat > $file <<'END'
use files::{save, sync as flush};
mod files {
    pub fn save(at: u32) -> Result<(), u32> { Err(at) }
    pub fn sync() -> std::io::Result<()> { Ok(()) }
    pub async fn wait() -> Result<(), u32> { Ok(()) }
    #[must_use]
    pub fn size() -> u32 { 1 }
    pub fn plain() -> u32 { super::save(1); 1 }
}
struct Disk;
impl Disk {
    fn write(&self) -> Result<(), u32> { Ok(()) }
    fn open() -> Result<(), u32> { Ok(()) }
    fn all(&self) -> Result<(), u32> {
        self.write();
        Self::open();
        let _ = self.write();
        self.write()?;
        self.write().ok();
        self.write()
    }
}
struct Other;
impl Other { fn write(&self) {} fn all(&self) { self.write(); } }
fn hidden(save: fn(u32)) { save(1); }
fn inner() {
    fn save(_at: u32) {}
    save(1);
}
fn main() {
    save(1);
    flush();
    files::size();
    { crate::files::save(2); }
    files::plain();
    if save(1).is_ok() {}
    drop((Disk.all(), files::wait(), hidden, inner));
    Other.all();
    let _ = files::size();
}
END
    finds $file \
        "$file:8:36 warning: unused \`Result\` of \`save\`, which may be an error [unused_must_use]" \
        "$file:15:14 warning: unused \`Result\` of \`write\`, which may be an error [unused_must_use]" \
        "$file:16:15 warning: unused \`Result\` of \`open\`, which may be an error [unused_must_use]" \
        "$file:31:5 warning: unused \`Result\` of \`save\`, which may be an error [unused_must_use]" \
        "$file:32:5 warning: unused \`Result\` of \`flush\`, which may be an error [unused_must_use]" \
        "$file:33:12 warning: unused result of \`size\`, which is \`#[must_use]\` [unused_must_use]" \
        "$file:34:21 warning: unused \`Result\` of \`save\`, which may be an error [unused_must_use]"
done

# The names of the lints, and the one for all of them.
cat > each.rs <<'END'
#[allow(unused_imports)]
use std::rc::Rc;
use std::rc::Weak;
fn may_fail() -> Result<(), u32> { Ok(()) }
#[allow(unused_mut, unused_must_use)]
fn allowed() { let mut a = 1; drop(a); may_fail(); }
#[allow(unused)]
fn all() { let mut a = 1; drop(a); may_fail(); }
#[deny(unused_must_use)]
fn main() { let mut a = 1; drop(a); may_fail(); allowed(); all() }
END
fails each.rs \
    'each.rs:3:14 warning: unused import: `std::rc::Weak` [unused_imports]' \
    'each.rs:10:21 warning: variable `a` doesn'"'"'t need to be `mut` [unused_mut]' \
    'each.rs:10:37 error: unused `Result` of `may_fail`, which may be an error [unused_must_use]'

# A contract uses a name too.
cat > contract.rt <<'END'
pub fn same(number: u32, other: u32) -> u32
    ensures { result ≡ number }
{
    7
}
END
finds contract.rt 'contract.rt:1:26 warning: unused variable: `other` [unused_variables]'

cat > allowed.rs <<'END'
#![allow(dead_code)]
#[allow(unused_variables)]
fn whole(a: u32) { let b = 1; }
#[expect(unused)]
fn expected(a: u32) {}
#[cfg_attr(any(), allow(unused_variables))]
fn sometimes(a: u32) {}
#[allow(clippy::unused, reason = "unused")]
fn of_another_tool(a: u32) {}
#[doc = "allow(unused)"]
fn documented(a: u32) {}
fn parts(#[allow(unused)] a: u32, b: u32) {
    #[allow(unused_variables)]
    let c = 1;
    let d = 1;
}
#[allow(unused)]
mod inner {
    fn deep(a: u32) {}
    #[warn(unused_variables)]
    fn closer(a: u32) {}
}
fn from_inside(a: u32) { #![allow(unused_variables)] }
END
finds allowed.rs \
    'allowed.rs:9:20 warning: unused variable: `a` [unused_variables]' \
    'allowed.rs:11:15 warning: unused variable: `a` [unused_variables]' \
    'allowed.rs:12:35 warning: unused variable: `b` [unused_variables]' \
    'allowed.rs:15:9 warning: unused variable: `d` [unused_variables]' \
    'allowed.rs:21:15 warning: unused variable: `a` [unused_variables]'

# A denied lint fails the step, and a warning beside it still shows.
cat > denied.rs <<'END'
#[deny(unused_variables)]
pub fn strict(a: u32) {}
pub fn loose(a: u32) {}
#[forbid(unused_variables)]
pub mod forbidden {
    #[allow(unused_variables)]
    pub fn no_way_out(a: u32) {}
}
END
fails denied.rs \
    'denied.rs:2:15 error: unused variable: `a` [unused_variables]' \
    'denied.rs:3:14 warning: unused variable: `a` [unused_variables]' \
    'denied.rs:7:23 error: unused variable: `a` [unused_variables]'
grep -qx 'found 2 errors' printed

# It turns what would warn into an error, and nothing that is allowed.
printf '#![deny(warnings)]\n#[allow(unused)]\nfn a() {}\nfn b() {}\n' > warnings.rs
fails warnings.rs 'warnings.rs:4:4 error: function `b` is never used [dead_code]'

# A file's settings hold for the files below it, and a use in any file counts.
mkdir -p outer
printf '#![allow(unused_variables)]\nmod outer;\nfn used_below() {}\nfn main() {}\n' > files.rs
printf 'pub mod below;\nfn dead(a: u32) {}\n' > outer/mod.rs
printf '#!/usr/bin/env rattle\n#[warn(unused_variables)]\npub fn go(a: u32) { super::super::used_below() }\n' > outer/below.rs
finds files.rs \
    './outer/mod.rs:2:4 warning: function `dead` is never used [dead_code]' \
    './outer/below.rs:3:11 warning: unused variable: `a` [unused_variables]'

# An `expect` allows what it names, and one with nothing to expect is reported. The first line is not: the
# file has macros, and what they make may have one.
cat > expected.rs <<'END'
#![expect(unused_mut)]
#[expect(unused_variables)]
fn used(a: u32) { drop(a) }
#[expect(unused_variables)]
fn unused(a: u32) {}
fn parts() {
    #[expect(unused_variables)]
    let b = 1;
    drop(b);
    #[expect(unused_variables, reason = "it is only shown here")]
    let c = 1;
}
#[expect(dead_code)]
fn gone() {}
#[expect(dead_code)]
struct Read { field: u32 }
#[expect(deprecated, dead_code, unused_imports, unused_must_use, unused)]
fn unchecked() {}
#[cfg(any())]
#[expect(unused_variables)]
fn left_out() {}
#[cfg_attr(all(), expect(unused_variables))]
fn conditional() {}
#[expect(unused_variables)]
macro_rules! make { ($($it:tt)*) => { #[expect(unused_variables)] fn made() {} } }
fn in_a_macro() { make!(#[expect(unused_variables)]); }
#[expect(unused_variables)]
#[allow(unfulfilled_lint_expectations)]
fn quiet() {}
fn main() {
    used(1);
    unused(1);
    parts();
    drop(Read { field: 1 });
    unchecked();
    conditional();
    in_a_macro();
    quiet();
}
END
finds expected.rs \
    'expected.rs:2:10 warning: this expects `unused_variables`, and `lint` finds none here [unfulfilled_lint_expectations]' \
    'expected.rs:7:14 warning: this expects `unused_variables`, and `lint` finds none here [unfulfilled_lint_expectations]'
grep -qxF '2 | #[expect(unused_variables)]' printed || { echo "the attribute isn't shown"; cat printed; exit 1; }

# Nor is it reported where the words can't tell: each of these may have what it expects.
cat > doubtful.rs <<'END'
#[expect(unused_variables)]
fn hidden(a: u32) { let a = 1; drop(a) }
#[expect(unused_variables)]
fn assigned() { let a; a = 1; }
#[expect(unused_variables)]
fn field(mut it: Pair) { it.a = 1; }
#[expect(unused_variables)]
fn called(other: u32) { drop(other(1)) }
#[expect(unused_variables)]
fn split((a, b): (u32, u32)) {}
#[expect(unused_variables)]
fn outer() { fn inner(a: u32) {} inner(1) }
#[expect(unused_variables)]
fn made() { make!(); }
#[expect(unused_variables)]
const SIZE: u32 = { let a = 1; 2 };
#[expect(unused_mut)]
fn method() { let mut a = Pair { a: 1 }; a.look(); }
#[expect(unused_mut)]
fn late() { let mut a; a = 1; drop(a); }
#[expect(unused_mut)]
fn pointer() { let mut a = 1; let b = &mut *&mut a; *b += 1; }
struct Pair { a: u32 }
impl Pair { fn look(&self) -> u32 { self.a } }
fn other(it: u32) -> u32 { it }
macro_rules! make { () => { let a = 1; } }
#[expect(unused_mut)]
fn changed() -> u32 { let mut a = 1; a += 1; a }
#[expect(unused_variables)]
fn read(a: u32, it: Pair) -> u32 { println!("{}", it.a); a }
fn main() {
    hidden(1);
    assigned();
    field(Pair { a: 1 });
    called(1);
    split((1, 2));
    outer();
    made();
    method();
    late();
    pointer();
    drop((changed(), read(1, Pair { a: SIZE })));
}
END
finds doubtful.rs \
    'doubtful.rs:27:10 warning: this expects `unused_mut`, and `lint` finds none here [unfulfilled_lint_expectations]' \
    'doubtful.rs:29:10 warning: this expects `unused_variables`, and `lint` finds none here [unfulfilled_lint_expectations]'

cat > strict.rs <<'END'
#![deny(unfulfilled_lint_expectations)]
#[expect(unused_mut)]
pub fn go() {}
#[forbid(unused_variables)]
pub mod strict {
    #[expect(unused_variables)]
    pub fn go(a: u32) {}
}
END
fails strict.rs \
    'strict.rs:2:10 error: this expects `unused_mut`, and `lint` finds none here [unfulfilled_lint_expectations]' \
    'strict.rs:7:15 error: unused variable: `a` [unused_variables]'

# What it expects may be in a file below.
mkdir -p upper
printf 'mod upper;\nmod empty;\nfn main() {}\n' > expecting.rs
printf '#![expect(unused_variables)]\nmod lower;\n' > upper/mod.rs
printf 'pub fn go(a: u32) {}\n' > upper/lower.rs
printf '#![expect(unused_variables)]\n' > empty.rs
finds expecting.rs \
    './empty.rs:1:11 warning: this expects `unused_variables`, and `lint` finds none here [unfulfilled_lint_expectations]'

# In both kinds of file.
for file in deprecated.rs deprecated.rt; do
    cat > $file <<'END'
use old::{go, Old as Renamed};
use old::kept;
use gone::inside;
mod old {
    #[deprecated(since = "2.0", note = "use `new`")]
    pub fn go() {}
    #[deprecated]
    pub struct Old;
    pub fn kept(_: Old) {}
    #[deprecated = "too small"]
    pub const LIMIT: u32 = 1;
}
#[deprecated(note = "all of it")]
mod gone {
    pub fn inside() { super::old::go() }
}
pub enum Choice {
    First,
    #[deprecated(note = "use `First`")]
    Second,
}
struct Disk;
impl Disk {
    #[deprecated(note = "use `open`")]
    fn new() -> Self { Disk }
    #[deprecated]
    fn size(&self) -> u32 { 1 }
    fn both(&self) -> u32 { drop(Self::new()); self.size() }
}
impl Clone for old::Old { fn clone(&self) -> Self { crate::old::Old } }
#[deprecated]
macro_rules! make { () => {} }
#[deprecated]
fn may_use() { old::go(); Disk::new(); }
#[allow(deprecated)]
fn allowed() -> u32 { old::go(); old::LIMIT }
#[expect(deprecated)]
fn expected() { old::go() }
fn main() {
    go();
    kept(Renamed);
    inside();
    make!();
    let limit = old::LIMIT;
    let all = [Choice::First, Choice::Second];
    drop((limit, all, Disk::new().both()));
    println!("{}", old::LIMIT);
    may_use();
    allowed();
    expected();
}
END
    finds $file \
        "$file:1:11 warning: use of deprecated function \`go\`: use \`new\` [deprecated]" \
        "$file:1:22 warning: use of deprecated struct \`Old\` [deprecated]" \
        "$file:3:11 warning: use of deprecated module \`gone\`: all of it [deprecated]" \
        "$file:9:20 warning: use of deprecated struct \`Old\` [deprecated]" \
        "$file:28:40 warning: use of deprecated function \`new\`: use \`open\` [deprecated]" \
        "$file:28:53 warning: use of deprecated function \`size\` [deprecated]" \
        "$file:30:21 warning: use of deprecated struct \`Old\` [deprecated]" \
        "$file:30:65 warning: use of deprecated struct \`Old\` [deprecated]" \
        "$file:40:5 warning: use of deprecated function \`go\`: use \`new\` [deprecated]" \
        "$file:41:10 warning: use of deprecated struct \`Old\` [deprecated]" \
        "$file:43:5 warning: use of deprecated macro \`make\` [deprecated]" \
        "$file:44:22 warning: use of deprecated constant \`LIMIT\`: too small [deprecated]" \
        "$file:45:39 warning: use of deprecated variant \`Second\`: use \`First\` [deprecated]" \
        "$file:46:29 warning: use of deprecated function \`new\`: use \`open\` [deprecated]" \
        "$file:47:25 warning: use of deprecated constant \`LIMIT\`: too small [deprecated]" \
        "$file:48:5 warning: use of deprecated function \`may_use\` [deprecated]"

    # Something else has the name in each of these.
    cat > un$file <<'END'
#[deprecated]
fn old() {}
#[deprecated]
pub struct Item;
pub trait Source { type Item; fn old(&self); }
struct Other { old: u32 }
impl Other { fn old(&self) -> u32 { self.old } }
impl Source for u32 { type Item = u32; fn old(&self) {} }
pub enum Kind { Item, Other }
fn generic<Item>(it: Item) -> Item { it }
fn hidden(old: fn()) { old() }
fn inner() {
    fn old() {}
    struct Item;
    old();
    drop(Item);
}
fn imported() {
    use std::mem::drop as old;
    old(1);
}
macro_rules! call { ($($it:tt)*) => {} }
fn main() {
    let it = Other { old: 1 };
    it.old();
    1u32.old();
    let old = it.old;
    call!(old(), Item);
    drop((old, Kind::Item, Kind::Other, generic(1)));
    drop((hidden, inner, imported));
}
END
    finds un$file
done

# Only a `.rs` file has other conditions than `cfg(test)`.
printf '#[deprecated]\nfn old() {}\n#[cfg(any())]\nfn left_out() { old() }\n' > left.rs
finds left.rs

printf '#![deny(deprecated)]\n#[deprecated]\nfn old() {}\nfn main() { old() }\n' > refused.rs
fails refused.rs 'refused.rs:4:13 error: use of deprecated function `old` [deprecated]'

# A contract may name it.
cat > proved.rt <<'END'
#[deprecated]
pub struct Old;
pub fn go(number: u32) -> u32
    ghost it: { Old }
    requires { it ≡ it }
    ensures { result ≡ number }
{
    number
}
END
finds proved.rt

# Code that a condition leaves out is not warned about, and what it names counts as used.
printf '#[cfg(any())]\nfn gone(a: u32) { kept() }\nfn kept() {}\n' > conditions.rs
finds conditions.rs

for text in 'fn main( {}' 'fn main() { let = 1; }'; do
    echo "$text" > broken.rs
    ! lint broken.rs
    grep -qF "this doesn't parse" printed
done
