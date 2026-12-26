# The Rust dialect

In a module that has `#![dialect(Rust)]`, integer overflow, division by zero, a shift that is out of range and a bad index all panic, and a panic aborts. A cast between integers truncates, and one from a float to an integer saturates. A float may be a NaN, and types are dropped with no `derive`. The module's submodules are in the dialect too, unless one says `#![dialect(Rattle)]`.

It is sugar for ordinary Rattle. The borrow checker, MIR, the logic and the backends never see it, so its programs get ordinary verdicts. Like the rest of the front end, the desugaring is trusted. It is proved safe, but it has no spec, and only tests check what it does.

## `.rs` files

A file whose name ends in `.rs` is in the dialect with no attribute. `mod name;` finds `name.rt`, `name.rs` or `name/mod.rs`, and it is an error to have two. A crate's root may be either. In a `.rs` file, `#[path = ".."]` names a module's file or folder, inside the folder of the crate's root. What it leads to is read as `.rs`, whatever its name, and can't be `.rt`.

- **It covers that file alone.** A `.rt` submodule of it is plain Rattle, unless that has the attribute.
- **You can't write a contract, ghost code or `#![dialect(..)]` in it,** and nor can a macro. Marks such as `#[total]` count as contracts. To add one, rename the file to `.rt` and give it the attribute. Its crate's marks and its traits' clauses still apply.
- **As a root, it makes its crate unconfined.** Below a confined root it can't print, since it can't say `#[unconfined]`.
- **`ghost`, `requires`, `ensures` and `gen` are ordinary names there.** A `.rt` file writes them with `r#`, which is another name: here `r#gen` is read as `gen`, even by `stringify!` and by a macro's rules, where another rule can then match. So it isn't a `.rt` file's `r#gen`, and a `{gen}` in that file's macro doesn't find its `r#gen` when the call is here. The same goes for the other three and for any name that is no keyword: `r#a` is `a`, and the lifetime `'r#a` is `'a`. The rest of Rattle's syntax is still accepted.
- **Its comments and literals may hold invisible characters,** apart from those that override the text's direction. Only a comment that isn't a doc comment may hold a lone carriage return.
- **It may start with a byte order mark or a `#!` line,** which are ignored.
- **As a root, it makes `core` and `alloc` both name `std`,** if the crate depends on that. The build decides this, so `#![no_std]` changes nothing.

## Conditions

A `.rs` file can use `cfg`, `cfg_attr` and `cfg!`, and so can a macro that it calls. A `.rt` file has only `cfg(test)`, so no other condition can add or remove a contract. A contract may still name an item that one chooses, or get an argument from such a macro.

What a false `cfg` marks is [erased](../../compiler/syntax/expand/src/erase.rt) before any other pass, so it is neither checked nor proved. The exception is `test`, since [a build proves a crate both ways](../runner/README.md#tests-are-proved). The target [fixes](../../compiler/syntax/expand/src/conditions.rt) every condition but `test`, `debug_assertions` and the features, and no `target_feature` holds. A rule's `crate_features` sets the features, `debug_assertions = False` turns those off, and its verdict covers only that choice. A `debug_assert!` that is off is still checked, as a branch that isn't taken.

`env!` and `option_env!` read only what a rule's `crate_env` gives, in a file of either kind, and never the compiler's environment.

A `cfg` can't leave out a tuple's element. In a fragment that a macro parses, such as an `$e:expr`, it goes only on an item, a field, a variant or a generic parameter. A macro's rule can't write both a contract and a `cfg`. A `cfg_attr` of several attributes shifts the columns after it on its line.

There are no lints, so in any file `allow`, `deny`, `forbid` and the like are erased too.

## Older editions

A `.rs` file gets the rules of 2024, unless `--edition` or a rule's `crate_edition` names 2015, 2018 or 2021. A `.rt` file in the dialect keeps the rules of 2024. **Name an older crate's edition,** or a lock whose guard is a temporary is silently released earlier. These follow it, also in what any macro writes there:

| Before | In such a file | Test |
|---|---|---|
| 2024 | The temporaries of a block's last expression are dropped after the block's variables, and an `if let`'s after its `else`. | `late_temporaries` |
| | `into_iter()` on a boxed slice gives references. | `edition_2021` |
| | The prelude has no `Future` and no `IntoFuture`, so their methods need an import. | `edition_2021` |
| | A type that only a jump or a panic gives is `()`, and not `!`, also if it is a variable's whose later use doesn't say more. | `edition_2021`, `older_never` |
| | A macro's `$e:expr` matches neither `_` nor `const { .. }`. In a file of 2024, `$e:expr_2021` is the same. | `edition_2021`, `expr_2021`, `older_fragments` |
| 2021 | A closure or an `async` block captures all of each variable that it mentions, so the fields that it doesn't use are dropped with it. | `edition_2018`, `older_captures` |
| | `into_iter()` on an array gives references. | `edition_2018` |
| | The prelude has no `FromIterator`, `TryFrom` or `TryInto`. | `edition_2018` |
| | A macro's `$p:pat` stops at a `|`. | `edition_2018`, `older_fragments` |
| | `panic!`, `assert!`, `debug_assert!` and `unreachable!` take one argument after any condition as the message itself and not as a template, so `panic!("{}")` prints `{}` and `panic!(7)` gives the hook a number. | `older_panics` |
| | `c"a"` is a name and a string in the rules of a macro and in the arguments of a call, and still a C string anywhere else. | `older_c_strings` |
| 2018 | The path of a `use` starts at the crate's root, as `::name` does anywhere, and `pub(in a::b)` names a module from there. The root counts the crates that yours was given among its names, also without an `extern crate`. | `older_paths` |

Nothing else changes with it, and some of the rest differs silently. Of 2015, `use *` for the whole root is refused, and so is syntax that only 2015 has, such as `async` as a name. A macro's rules follow the file that has them, also if another crate calls it, but what a macro writes, its paths too, follows the file of the call.

## Settings

A dialect works as an edition does. Each module has one record of [settings](../../compiler/types/src/settings.rt). The crate's edition fills it in, and the module's dialect overrides some of it. Both are defined in [`options.rt`](../../compiler/resolve/src/collect/options.rt), and the passes see only the settings. Edition 2026 has them all off, and this dialect turns on those in this table.

| Setting | In the dialect | In plain Rattle | Where |
|---|---|---|---|
| `implicit_drop` | `struct S` | `#[derive(Drop)]`, unless it has an impl | `resolve/src/steps.rt` |
| | `<T: Iterator>`, `trait A`, `dyn A` | `T: Drop`, `T::Item: Drop`, `A: Drop`, `dyn A + Drop` | `resolve/src/scope/{implicit,bound}.rt` |
| | A derive that needs a written generic impl | The same bounds as a written impl | `resolve/src/resolver/bounded.rt` |
| | `struct S<R: Read>(Peekable<Lexer<R>>)` | `S` holds a witness of each of its bounds, written or implicit | `resolve/src/resolver/bounded.rt` |
| | `trait A: Iterator`, with a default method | `where Self::Item: Drop` | `resolve/src/scope/implicit.rt` |
| | In a trait, `-> impl Iterator` or `type A<'a>: Iterator` | Its `Item: Drop` | `resolve/src/scope/implicit.rt` |
| | `impl Future` with no `finish` | `fn finish(pin self) {}` | `resolve/src/steps/derive.rt` |
| `implicit_unconditional` | `<F: Fn()>`, `dyn Fn()` | `+ Unconditional`, so calling it leaves no goal | `resolve/src/scope/{implicit,bound}.rt` |
| | `step: fn(u8)` | `where fn(u8): Unconditional`, likewise | `resolve/src/scope/implicit.rt` |
| `implicit_alias_bounds` | `type A<T> = <T as Neg>::Output` | `type A<T: Neg>`, and any other bound that its type needs | `resolve/src/scope/witness.rt` |
| `implicit_twins` | `trait A: Debug` | `dyn A` implements `DynDebug`, so a pointer to it is `Debug`. So does one that adds `Send`, `Sync` or `Unpin`. Plain Rattle's traits get no such impl. | `resolve/src/scope/twins.rt` |
| `checked_operations` | `a + b`, `a[i]` | A check that aborts, and then the plain operation. A few operators call `core`. | `elaborate/src/walk/operations.rt`, `emit/arithmetic.rt` |
| | `&s[i..j]` | `s.get(i..j).unwrap()` | `elaborate/src/walk/slices.rt` |
| | `x.sqrt()`, `s.split_at(n)` | A second version of the method, with no precondition | `resolve/src/definitions/members.rt` |
| `lossy_casts` | `a as T` | A call into `core` that has no precondition | `elaborate/src/walk/operations.rt` |
| `constants_as_methods` | `const N: usize;` in a trait | `fn N() -> usize;` that only returns a constant, in every impl of that trait | `resolve/src/headers.rt` |
| `unsized_syntax` | `T: Sized`, `T: ?Sized`, `type A: ?Sized` | No bound | `resolve/src/scope/sizes.rt` |
| | `impl A for str`, `for [T]` | Methods of the reference, which come with `A` | `resolve/src/headers/impls.rt` |
| | `impl dyn A` | Methods of `&dyn A`, and of the other pointers that they take `self` in | `resolve/src/headers/impls.rt` |
| | `type Target = str`, `= [T]` | `DerefStr`, `DerefSlice` and `DerefSliceMut` | `resolve/src/headers/sizes.rt` |
| | `<[T]>::len`, `<str as A>::f` | A member of the reference, or of such an impl | `resolve/src/body/sizes.rt` |
| `loose_comparisons` | `Ord`, `a < b`, `HashMap`, `v.sort()` | `std::lang::rust`'s, which have no laws | `resolve/src/names/loose.rt` |
| `private_in_interfaces` | `struct P; pub fn f() -> P` | No error until code that can't name `P` calls `f`. Plain Rattle refuses `f`. | `resolve/src/resolver/interfaces.rt` |
| `resetting_patterns` | `(_, &x)` or `(mut a, _)`, matched against a reference | `&(_, &x)`, `&(mut a, _)` | `typeck/src/checker/patterns.rt` |
| `unconfined_by_default`, in a crate's root | A `main` with no clause | `#[unconfined]` on each function with no clause about IO, and panics that print | `resolve/src/definitions.rt` |

So in a function, no operator, cast or index leaves a goal. The exception is `j` in a receiver like `rows[i][j]`, if both index slices and the call's arguments write to `rows`. A constant or a static keeps Rattle's operators and indices, except that a static or a scalar constant may compute a NaN. In a constant that is one expression, its arithmetic's goals come with their answers, but for a shift of a `usize` or an `isize`. One that holds a tuple or another crate's type needs `const_eval` for that. `f64` is one type in both dialects, and here its arithmetic may give a NaN.

## Comparisons

Rattle's `PartialEq`, `Eq`, `PartialOrd`, `Ord` and `Hash` have laws. In the dialect those names, their derives and their operators mean `std::lang::rust`'s `LooseOrd` and so on, which have none, and may compare two types. The maps, the sets, the heap and sorting are that module's too, and are proved only safe. [`loose`](loose/src/main.rs) shows them.

- **A lawful type is loose too,** so it can't also have a loose impl that compares it with itself, unless both are derived. A loose type doesn't meet a lawful bound.
- **A loose collection is another type.** `from_native` and `into_native` convert it.
- **`HashMap::new()` and `HashSet::new()` have a fixed seed here too,** so keys that an adversary picks can make them quadratic. A program that takes such keys, like a server, has to ask for `RandomState`.
- **Collecting into a `BTreeMap` or a `BTreeSet` drops duplicates by `cmp`,** and never asks `==`.
- **A derived `partial_cmp` calls `cmp`,** if the type derives both and has no type parameter. That holds even if `PartialOrd` is in an earlier `#[derive]` than `Ord`.
- **A derived `Hash` tells variants apart by their position, as a `usize`,** whatever the enum's `repr` and discriminants.
- **A `Discriminant` prints as an `i64`,** so one of 2^63 or more shows as negative.
- **Function pointers compare by address,** and so are only loose. Two mentions of one constructor, such as `Some`, have different addresses. A constant is accepted as a pattern even if a derived `==` reaches one, so `const K: W = W(Some)` doesn't match `W(Some)`.
- **To tighten a type,** import the traits from `std::lang::rust::native`. Its derives and impls are then the lawful ones. An operator still goes through the loose trait, so call `Ord::cmp` where a proof needs the answer.

## What has no size

`str`, `[T]` and `dyn A` aren't types here either, so a `?Sized` parameter is never one of them. A `type` item can stand for a `dyn A`, but not for `str` or `[T]`.

- **A `&str` or a `&[T]` can still be passed as a `&P`,** if the function only borrows its `P: ?Sized`, and bounds it only by library traits with no associated type, but for `Any`. The reference then stands in as `P`, and it is the reference that has to meet the bounds, so `Copy`, `Clone`, `Default` and `Read` hold where they wouldn't of `str` or `[T]`, and `Send` asks for `T: Sync`. The receiver of an `impl<P: ?Sized> A for P` stands in under any bound, so it gets your impl for `&str`, and not your impl for `str`. For the same reason, a method of your impl for `&mut dyn B` or `&mut [T]` itself runs in place of its namesake in such an impl, and on such a `&mut`, one that takes `&self` runs in place of another trait's that takes `&mut self`. No code may take or print the address of a `?Sized` value, or take its size or the size of a type that may point to one. A `&P` is one word. That still shows in a closure's size, in the distance between two addresses, and in generic code that is given a `&P` and measures it.
- **A path to such a trait's method takes one too,** as `Display::fmt(text, f)` and `<str as Ord>::cmp` do, and there it may point to anything with no size. The method's result can't name the trait's types, and no impl outside the library may be for the same kind of type.
- **An impl for `str` or `[T]` meets no bound.** Only its own members can be used, by a method call or a path. Its trait has to be the crate's own, with no associated type, clause or ghost member. Its members are compared with the trait's, but for lifetimes and for types that depend on the trait's arguments or on `Self` other than by `&Self`. Supertraits and overlap aren't checked.

## Gotchas in lookup

In either dialect, a call takes the first method that fits, by Rattle's types and Rattle's library. That may not be the one that you expect, and nothing warns of it yet. A verdict is about the method that runs. To be sure of one, call it through its trait, as `Trait::name(&value)`.

- **The library's extra methods come before your trait's,** as `try_push` on a `Vec` and `close` on a `File` do. One of a library trait, such as `call`, can make yours ambiguous. So can `is` and the three downcasts on a `dyn Error`, and `error_outline` on any error. On a `Box<dyn Error>`, `downcast_mut` comes before a `&self` method of that name from your impl for any `T: Error + ?Sized`. A few, such as `destroy_empty`, have a `requires`, which only a proof checks.
- **A reference is `Drop`,** so calling your own `fn drop(self)` through one finds `Drop::drop`, and is refused.
- **Where the library lacks a usual method,** your trait's method of that name runs.
- **Where it lacks a usual impl,** lookup passes over an impl that needs it. For example, a `String` isn't `Deref` or `Index<RangeFull>`.
- **Importing `Deref` doesn't bring `DerefStr` or `DerefSlice`.** So if `S`'s target is text or a slice, `deref` on a `&S` gives that `&S`.
- **A literal takes its type from the impls that fit here,** even in a call through the trait. So where a blanket impl is passed over, the literal may get another impl's type and not `i32`.
- **`clone` and `to_owned` copy a reference** to a library type that lacks `Clone`.
- **A tuple of 13 or more fields has `Debug`, `Hash` and the comparisons,** so lookup takes an impl that needs one of them.
- **Lookup passes over a type that isn't `Any`,** such as one that holds a function pointer, so `type_id` can give the id of its `Deref` target.
- **It also passes over a type that lacks `Send`, `Sync` or `Unpin`** only since a field is an associated type, and a pointer to a plain Rattle `dyn` that lacks `Debug` or the like.
- **`type_id` on a `&str`, a `&[T]`, a `&Path` or a `&dyn` without `Any`,** or on a slice such as `ARRAY[..]`, gives the reference's id.
- **`<&str>::len` and `<&[T]>::len` name the library's method,** even if your trait has one for the reference.
- **An impl for `Box<P>`, `Rc<P>`, `&P`, `&mut P` or a guard such as `RefMut<P>` doesn't cover a pointer to a `dyn`, text or a slice,** even with `P: ?Sized`. So another trait's method of the same name can run in its place. One for `P` itself takes the reference as `P`.
- **`Cow<'_, P>` at a parameter is a `&P` or a `P`,** so it needs `P: Clone`, where `ToOwned` isn't enough, and it doesn't cover `Cow<'_, str>`.
- **An impl without `?Sized` still applies** to a `?Sized` parameter, to a trait's `Self`, and to an associated type, such as a `Target`.
- **On a slice, a method that takes `&mut [T]` comes before the library's trait methods,** such as `cmp`. On text, one that takes `&mut str` is never found.
- **In a provided method of `trait K<T: Iterator>`, lookup passes over `impl<I: Iterator> A for S<I>` at `S<T>`,** since nothing says there that `T::Item` can be dropped. A method of what `S` dereferences to can run in its place. The same goes for other library traits with an associated type. A path, as `A::f(&s)`, is refused instead.
- **Some bounds on a nested associated type aren't assumed,** so `clone` on a reference to it copies the reference. Under `trait Show: Iterator<Item: Clone>` and `trait Sub: Show`, that goes for `T: Sub<Item = U>` and `type Row: Iterator + Sub`. It also goes for a trait's `where <Self::Row as Iterator>::Item: Clone`. Repeat the bound on the function.
- **Two routes to an impl that a type holds make two types.** With `struct S<T: IntoIterator>(T::Item)`, lookup passes over `impl<I: Iterator> S<I>` inside `impl<T: IntoIterator> S<T>`, even under `where T: Iterator`. A bound on a concrete type, such as `where u8: Copy`, is a second route to that trait, and can be one to `Drop`.
- **Lookup ignores lifetimes,** so on an `S<fn(&u8)>` it takes the method of `impl<T> S<fn(T)>`, and the call is then refused. So it is with a `dyn Fn`.
- **A `dyn A` in a bound on `A`'s own associated type or parameter is another type,** if `A` has a supertrait, which that one lacks. So under `trait A: N { type K: Takes<Box<dyn A<K = u8>>>; }` its `TypeId` differs, a trait's method can run in place of an inherent one, and an impl of `Takes` for that box is refused.
- **A `dyn` that repeats its trait's binding is another type.** Under `trait Bytes: Iterator<Item = u8>`, an impl for `Box<dyn Bytes>` doesn't cover a `Box<dyn Bytes<Item = u8>>`.
- **A `*mut T` doesn't find a method of `*const T`.**
- **An impl for a function pointer applies to some functions' names,** such as an `unsafe fn`'s.
- **A constructor has a new type each time that it is used as a value.** So on `P(Some::<u8>, Some::<u8>)`, lookup passes over `impl<T> P<T, T>`.
- **A pinned pointer's `as_mut`, `as_ref` and `set` come before your trait's,** unless that takes the pointer by value.
- **A method that takes `self: Pin<&mut Self>` or `Pin<&Self>` is found on a value that is `Unpin`.** So on a `Box<F>`, `Future::poll` comes before `F`'s own `poll`. Behind a `&mut`, the pin is reborrowed for such a call, and not moved out.
- **A `Vec`, `VecDeque`, `BinaryHeap`, `HashMap` or `HashSet` is `Unpin` for any element,** and so is its `into_iter`. So lookup takes an impl that needs that. A `LinkedList` and its `into_iter` are `Unpin` only if the element is, so lookup passes over such an impl.
- **`as_ref` and `as_mut` on a `Box`, and `as_ref` on an `Rc` or an `Arc`, are the library's own methods.** So your `impl AsRef<B> for Box<A>` is passed over, and the result can be coerced by `Deref`.
- **A `where` clause hides an impl that a type holds.** Under `where W<T>: Iterator`, an `impl<T> Holder<W<T>>` without that clause is passed over.
- **A bound doesn't hide an impl that compares two types.** Under `where A<T>: PartialOrd`, `&a < &b` calls your `impl PartialOrd<B<T>> for A<T>`, even if `b` dereferences to an `A<T>`. The same goes for `==`. And under `where A<T>: PartialOrd<T>`, `&a < &a2` takes `A`'s derive, and doesn't coerce `a2` to use the bound.
- **Two references compare by their targets if those can,** so an `impl PartialOrd<&mut A> for &A` is passed over. So is an `impl PartialOrd<&A<i32>> for &A<u8>`, in `&A(1u8) < &A(2)`.
- **If only later code shows an operand's type, it gets the other's.** So in `let f = |x, y| x < y; f(&a, &b)`, `b` can be coerced by `Deref`, which passes over your impl for the two types. The same goes for `==`. Write that operand's type.
- **An order can coerce its right operand in place of calling your impl,** if that impl's type differs from the left's only by a second route or a `dyn`'s binding, as above. And a `&dyn Tr` that has its own order coerces a `&S` to the `dyn`, even if `Tr: PartialOrd<S>`.
- **A generic call in an operator's operand can run at another type,** since a `Deref` coercion may apply to its result in place of its argument, or the reverse. One example is `&5u8 < max(&a, &b)`. In `a < &f(b)`, a number's method in `b` can also be a trait's. A call of a closure with an untyped parameter has this in a typed `let` too. Write the call's type argument, or that parameter's type.
- **The operand of `!` or `-` gets no expected type.** So a method on an untyped literal in a closure there can be a trait's, in place of the number's own. That type doesn't reach a method call there either, so a literal in it takes its default. Write the literal's type.
- **An expected type passes through an associated type that an impl for all types or a bound fixes,** as `<T as Same>::Out` under `impl<T> Same for T { type Out = T; }`, or `I::Item` under `I: Iterator<Item = T>`, and through a call of a `fn(_) -> _` or a `dyn Fn(_) -> _`. So an argument is coerced in place of the result. It doesn't reach the arguments of a trait's function whose result the impl fixes, as `K::make(x)` under `type Out = T`, or of a call whose result has an `impl Trait` beside `T`, so that result is coerced in place of the argument. Either way a generic function runs at another type. Write its type argument.
- **A `where` clause that repeats a trait's inner bound hides what that bound says of its own types,** so lookup can pass over a method that needs it.
- **A `where` clause doesn't hide an impl that a callee's signature used.** Under `where W<T>: A`, a callee's result `<W<T> as A>::Out` is that impl's type, so that type's methods are found. So it is under `T: A`, if every type is `A`.
- **A recursive call's `impl Trait` result stays hidden,** so an inherent method that needs its real type is passed over.
- **`#![no_std]` hides nothing,** so `sort` and `sqrt` still come first, and your trait's `to_string` can be ambiguous.
- **A `&mut dyn Fn(..)` that binds lifetimes is `Fn`,** so a blanket impl over `Fn` can come before your impl for it, or for a `&` or a `Box` of it. A wrapper's method that asks for `Fn` likewise comes before a trait's. On a `&mut`, a `Box` or a guard of a `dyn Fn` or `dyn FnMut` that binds lifetimes, a blanket impl over any of the call traits also comes before an `impl<T: ?Sized>` for that pointer, or your impl for a `&` of the `dyn`.
- **`std::io` has a `read` and a `write`,** so those names are ambiguous under globs of both `io` and `fs`.
- **`std::vec` has unchecked functions, such as `at` and `extend_from_own`.** `use std::vec::*` in a function hides your own of those names, so an unproved build can read out of bounds. So can a glob of `alloc::vec`, `core::slot`, `core::slice`, `std::alloc`, `std::io` or `std::os::linux`, which have such functions too. With `SliceIndex` in scope, by name or by a glob, its `index` and `get` come before your trait's, and `index` checks no bound.

## Macros

What a macro writes has the settings of the module that calls it. So a macro's arithmetic leaves no goal where the dialect calls it, and needs a proof where plain Rattle does. A macro that relies on its own dialect can write `mod m { #![dialect(Rust)] .. }`.

Macros don't record their edition, so what one writes follows its caller's. But a macro with a `|` after a `$p:pat` is taken to predate or-patterns, so each of its patterns stops at a `|`.

## What still needs a proof

- **A call to a function with a `requires`,** unless that asks only for a closure's precondition, as `spawn`'s does.
- **An override of an iterator's `count`, `last`, `nth` or `nth_back`,** which owes its trait's `ensures`. The lemmas `counts_anyhow`, `lasts_anyhow` and `skips_anyhow` in `core` answer that, but the first needs some value of `Item`. Otherwise leave the override out.
- **A claim that a function ends or never panics.** A proof learns when an integer operator panics, and what it returns.

## Why operations are rewritten after type checking

- **Inference has to see the operators first.** In `let a = 1 + 2; let b: u8 = a;`, a call to `Add::add` would leave the literals as `i32`.
- **`a += b` evaluates `b` first on numbers,** and `a` first on any other type, or if `b` is a reference.
- **`a[i].f()` borrows `a` as `f` needs,** which depends on the element's type.

## Limits

Besides [what both dialects lack](../../docs/REFERENCE.md#what-is-missing), it refuses these:

- **A path such as `<dyn A>::max` to `A`'s method,** if a library trait has a method of that name that takes `self`. For `into`, the library's method runs in its place. Write `A::max`.
- **Some moves out of a `Box`.** Moving a field empties the box, so its other fields can then be used only where that move has surely run, and not by a closure. The box itself can't be used until it is assigned, and a loop that uses what it held before can't assign it. The function can't take a raw address from its variable.
- **Some moves out of an array.** A pattern that moves one element moves them all, so the array can't be used until it is assigned. A guard can't change an array whose `rest @ ..` its arm binds.
- **`mem::discriminant` of a type parameter,** or of anything else that isn't an enum where it is called.
- **A `let` that keeps `format_args!` of a temporary.** In `let it = format_args!("{}", f());`, the result of `f` is dropped when the statement ends, so a later use of `it` is refused.
- **An `m[i][j]` whose `j` makes the slice `m` point elsewhere.**
- **Some uses of a `Box` in an index.** A box on the way is borrowed before the `j` of `m[i][j]` runs, and before the `i` of `f(&mut b.x, b.y[i])`. That index can't assign or mutably borrow a pointer that leads to the box, so give it a `let` of its own.
- **Some borrows of two fields of a `Box`.** The first has to be mutable, and in the same statement or in a `let` of its own. In separate statements, both have to be mutable. A closure captures the whole box. The function can't take a raw address from the box's variable. `let value = &mut *boxed;` avoids these.
- **A `Deref` coercion of a borrowed field that is declared with a parameter's associated type,** as `&parcel.label` to a `&str` for `label: C::Label`. Write `&*parcel.label`.
- **A written `clone_from`,** or any other override of a `final` method. If `clone` calls it, move its body into a function of its own, since the provided one calls `clone`.
- **A closure that borrows a whole struct or tuple, and writes through a `&mut` in it,** unless its variable is `mut`.
- **Some closures that use only a reference in a field of a `&` value.** Under `&self`, `|n| &self.text[..n]` captures all of `*self`. So it can't outlive that borrow, and is `Send` only if `Self` is `Sync`. `let text = self.text;` before it avoids both.
- **Some borrows across unsafe code.** A box or a reference may be taken to be replaced by a write or a `&mut` through a raw pointer, if that has its type or the type of something that holds it. So it may when such a pointer or `NonNull` is passed to any `unsafe fn`, even `read` or `as_ref`, and behind other pointers too, or when such a reference is passed to `transmute_copy`. That can't come between two borrows of the box's fields, or in the arguments of `reference.push(..)` if they also read the receiver or `await`. Borrow `*boxed` once, or compute the arguments first.
- **Dropping a linear value.** Rattle's linear types stay linear. So do the parameters of a Rattle trait's method, and an associated type of such a trait's associated type.
- **A cast or a `%` that gives a NaN, in a constant or a static.** In a `const` block, or a constant that isn't a scalar, so is a `+`, `-`, `*` or `/` that gives one. One in a `const fn` is allowed, unless each use runs the constant's body again, as it does if that holds an empty `Vec`, or is a trait's or a `const` block and isn't `Copy`. In such a block, a call that always runs and gives a number is still computed once, unless it follows a statement. Even a scalar constant of a trait can't compute a NaN if its body has a closure, and a constructor or a function that it names without calling may count as one.
- **`Peekable<Wrapper<I>>` in a method of a `trait A<I: Iterator>`.** The wrapper's impl has `I::Item: Drop`, and the trait doesn't.
- **A lasting borrow of a generic value or a closure,** as in returning `&None::<T>`. No static can hold one, so it is a temporary. `&[]` lasts if it is used as a slice.
- **An inner bound for a supertrait's type, where a trait names itself,** as in `trait Node: Base { type Next: Node<OfBase: Copy>; }`.
- **A slice of `*p` after `let p = &array as *const _`,** since that `_` is settled last. Write the pointer's type.
- **`r[i] += value` for a reference whose expression both awaits and assigns `r`.**
- **A cast between raw pointers that leaves one target unknown,** as in `p as *const _ as usize` or `ptr::null_mut() as *mut u8`. Write that type.
- **A cast of a function to a number or a raw pointer.** `ptr::fn_addr_eq` compares two addresses.
- **A type that reaches a trait by two subtraits.** Under `G: Left + Right`, a `Label<G>` whose bound is `G: Base` holds `Left`'s impl of that, so a callee with `G: Right` can't take it. Give the callee `G: Base + Right`.
- **Passing an `S<W<T>>` out of a function with `where W<T>: Iterator`,** to one that names that type without the clause, given `struct S<I: Iterator>(I::Item)`. Each holds another impl.
- **Two uses of an impl that is derived over `for<'a> fn(T::Of<'a>)`.** A header can't need an associated type through it, as `<S<Y> as ToOwned>::Owned` and `Peekable<Cloned<Iter<'_, S<Y>>>>` do. And `(&s).clone()` is refused if `T::Of<'a>` is `Clone` only at `'static`.
- **A `Drop` bound on an impl.** Here it would hold of every type.
- **Another crate's trait for `Pin<Box<Yours>>`.** An impl of `DerefMut` or `Clone` could then undo the pinning.
- **`r#` in a `.rt` file before a word that is no keyword,** or in a label or a lifetime there. A clause can't name what has `r#` in its name.
- **Some `match`es that need a constant's arm to be complete.** The check sees a number, a `char`, a `bool`, and a constant that is written as a variant with no fields and isn't a trait's. That variant may be inside structs of one field, if each type derives `PartialEq`, none is `#[non_exhaustive]`, and only such constants test that place.
- **Some constants as patterns:** one of an enum or a struct in a `const fn`, and a `None` whose `Option` is of a function pointer or a type with a written `PartialEq`. Write the value out.
- **A comparison of two types, if only later code shows one of them.** That operand gets the other's type, unless it is on the left of `==` or `!=` and the other is a list, text or a path. If a coercion, or a cast to `*const _` or `*mut _`, then makes it fit, it is accepted, and [can run another impl](#gotchas-in-lookup).
- **An order whose right operand needs a coercion,** if the left one, or what it points to, is a pinned pointer or a type parameter, as in `&T < &&T`, or has an associated type or one that a bound or your impl orders against another. Your impl for two references also applies only once their types are known, literals included, and not under another bound on the left's, or on a type around it, like `Option<&T>`. If their targets can be compared, those are instead. A coercion inside that operand can be refused too, as in `["a"] < [&string]`, and so can `slice < string.as_ref()`.
- **An order between two forms of a path,** such as a `&Path` and a `PathBuf`.
- **A literal with no suffix for an operator's trait, if one side is a reference,** as in `x.add(1)` on a `&u64`. Write `1u64`, or use the operator.
- **Some views as a path or as the system's text.** `Components` and a path's `Iter` have neither. A `Cow<OsStr>` and a `&mut` have only `AsRef<OsStr>`, and a `&dyn` of either trait can't be passed where that trait is a bound.
- **A coercion of the argument of `eq`, `lt` or their like, by your impl for a reference.** The library's impl for two references fits too, so `(&&list).lt(&&other)` needs one `&` less on the right.
- **Comparing a `&str` or a `&[T]` with what a generic call passes on,** as in `bytes.cmp(black_box(other))` or `text.eq(black_box(other))`. A `let` avoids it.
- **Some indexing:** by a value that only later code shows to be a range, of a `dyn` through its supertrait `Index`, and in `let _ = list[n..]`.
- **`ref all @ [..]` on a slice's place,** such as `list[..]`.
- **`ref all` on a `str` place.** Text has no pattern that takes its parts.
- **A guard that lends a `ref mut` variable itself,** as `b.as_ref()` does, if that is a slice, a `rest @ ..` or a `&pin mut`, if its pattern binds more of the same array or slice, or if the guard's `let` keeps the borrow for the arm. In a slice or before an `@`, it compiles but may get no proof. `(*b).as_ref()` avoids both.
- **A trait's method of `str` or `[T]` as a function pointer,** such as `str::eq`. A closure avoids it.
- **`<&str>::cmp` as the reference's own order,** as in `sort_by(<&str>::cmp)`, since it names the method that compares two `&str`. Write `Ord::cmp`.
- **An associated type that holds its own impl,** as `type Receipt = Holds<Self>` does in an impl of `A`, or `trait A: B<Receipt = Holds<Self>>`, if `Holds` is bounded by `A`.
- **An associated type that names one of its own impl at other arguments,** as `type A = <S<(X, X)> as T>::B` does in `impl<X> T for S<X>`, or two impls whose types name each other's.
- **A bound that takes a default such as `O = <Self as A>::T`,** as `X: M` does under `trait M<O = <Self as A>::T>: A`. Write `X: A + M`.
- **A look-up in a set of `Rc<str>` by `&Rc::from("a")`.** Write `Rc::<str>::from`, or look up the `&str`.
- **Naming some of a set's iterators,** such as `btree_set::Union` or `hash_set::ExtractIf`. Write `impl Iterator`. A `BTreeSet`'s `union` isn't a `FusedIterator` either.
- **A struct whose bound names that struct,** as in `struct Node<P: Kind<Node<P>>>`, if the trait has an associated type. The struct holds the impl, which would hold the struct.
- **`RefMut::filter_map`.**
- **A `const` block that names one of its function's lifetimes,** or `Self` with one, as `const { Vec::<&'a u8>::new() }` does. Leave the type to be inferred.
- **An associated type of one that another's bound fixes.** Under `type V: D<Un = char>`, a method's `<Self::Un as Unit>::Wide` stays unknown. Under `trait S: Base<I = char>` it is known, but the crate gets no proof if `I`'s bound has an associated type.
- **A function pointer or a `dyn Fn` at fewer lifetimes than it binds,** as an `fn(&u8)` taken for an `fn(&'static u8)`. A function's name or a closure coerces to either.
- **A `fn()` pointer as an `unsafe fn()`.** A function's name or a closure can be one.
- **Text or a slice for a closure's parameter that has no written type,** if the closure passes it as a `&P` with `P: ?Sized`, or has it on the right of a comparison with another type, as in `name == word` for a `String`, a `Cow` or a `PathBuf`, or for a `&str` against a `String`. Write `|word: &str|`.
- **Branches that give a `&&str` or a `&mut String` and then text,** or a `&mut Vec` and then a slice. Write the result's type.
- **Branches that give a `&dyn` and then its supertrait's,** unless that type is expected of them.
- **A closure's `as_ref()` or `borrow()` whose type is decided only after the closure,** as in `let bytes: &[u8] = run(|| text.as_ref())`. So is a `?` in such a closure that returns a `Poll`. Write the closure's result.
- **`Sized` under another name,** as after `use std::marker::Sized as Fixed`.
- **`extern` with no ABI,** `(..) = t`, or `|a||b| b` with no space between the two closures.
- **An `include_str!` whose path comes from a macro,** as by `concat!`, a `$name` or another file's rule. Included files are read before any macro expands.
- **Some calls of a macro that another macro defines,** if a later `macro_rules!` has the same name. One in a body works, unless it writes an item.
- **Importing a macro or one of `core`'s traits under a built-in derive's name,** as in `Hasher as Hash`.
- **A few forms around macros.** A format's argument can't be named by a keyword, and a `cfg` can't leave out an argument or an element that is in parentheses. A block that a macro writes can't import a macro over an outer one of that name. A macro's call that is passed as an `$e:expr` has to write an expression, even in `$e;`, so pass it as `tt`s. A `mod name;` in a macro has [limits of its own](../../docs/MACROS.md#modules-with-files).
- **`primitive::str`,** as `str` isn't a type.
- **An operator after a block that starts a statement,** even if the block is a fragment in the rules of another crate's macro.
- **`derive(Debug)` beside a constant or a unit struct named `__formatter` or `__field_0`.**
- **An impl of a trait for `dyn A`,** and `str`, a slice or a `dyn` as the argument of a trait such as `PartialEq`. Write them for a reference or a `Box`.
- **A method's `where I: Iterator<Item = u8>` that has to reach `Self`.** Under its impl's or its trait's `I: Iterator`, that is a second impl, so a field of type `I::Item` isn't a `u8`. Give the method an impl of its own.
- **Calling a closure that passes on a `Pin<&mut T>` from outside it,** unless the closure's variable is `mut` or the closure is `move`.
- **Sending a future whose variable isn't `Send`,** if it was moved before each `await`, but is filled again and borrowed after one.
- **Assigning a variable that an `async` block borrows,** even if that block is never used again. Drop the block first.
- **A module or a type with the name of a `thread_local!` key,** since the key has a module of its own.
- **An impl's own `fold`,** or any other method that its trait has as `final`.
- **`get_unchecked_mut`, `map_unchecked` and `new_unchecked` on a `Pin`.** Mark the field `pin`.
- **A constant that depends on a generic parameter,** unless it only forwards one, or a bound's constant. So `const MASK: usize = N - 1`, `const ZERO: Self` in a generic impl and `const { MaybeUninit::<T>::uninit() }` have to be functions.
- **A raw pointer to a `[T]`.**
- **A pattern for a `union`,** a constant or a `static` that holds one, and one that a C function takes or returns by value. So is a `union` with two fields of different types that take room, if the size of either isn't known where it is declared: a type parameter, a `Cell`, an `Option` or a `NonNull`. A borrow of a field doesn't count as one of the union.
- **A `$s:stmt` that is empty or has an attribute,** or a `let` or an expression with no `;`, `,` or bracket after it. That includes `{ $s }` for a `let`, `$($s)*` over calls with braces, and a passed-on `$s + 1`. Nor can it start with a `$p:path` and a brace, or with an empty `$v:vis` before an expression, and `$s;` doesn't make its type `()`.
- **Passing one dialect's `dyn A` as the other's.**
- **A header that needs a `Box<dyn Fn(&T)>` to be `Fn`,** as an impl of a subtrait for it does. A pointer to a `dyn` that binds lifetimes is a closure only in a body.
- **A call through a `dyn Picker<F>` whose signature has `F::Fruit`,** since the hidden impl chose its own `F: Farm`. Give the trait that type as a parameter.
- **`S: Show<Item = T>` under `trait Show: Iterator<Item: Display>`,** unless it repeats `T: Display`. Among an associated type's bounds, `Show` has to come before any other that implies `Iterator`.
- **A `where` that repeats a trait's inner bound after another bound has used it,** as `where S::Item: IntoIterator` can under `trait Rows: Iterator<Item: IntoIterator>`. Leave it out.
- **Returning `impl Source`, if its own associated type has an inner bound,** as `type Items: Iterator<Item: Debug>` does. Write `impl Source<Items = ..>`.
- **A lifetime bound inside a generic associated type's bound,** as in `type It<'a>: Iterator<Item: Display + 'a>`, which gets an internal error. Leave out the `+ 'a`.
- **Dropping the items of a `type Row: Sub` in generic code,** under your own `trait Sub: Iterator`. Write `Iterator + Sub`, in that order.
- **Some values of a `struct S<Y: Tr>(Option<Y::A>)` that involve `Copy`,** such as a constant at `L<Option<T>>`, where `T` derives it. Make the associated type the parameter.
- **A struct with a bound like `P: for<'a> Parser<'a, Out = G::Of<'a>>`,** if a field's own struct holds `P::Out`. Write its `Send`, `Sync` and `Unpin` by hand.
- **An impl for `Rc<T>` or `Arc<T>` beside one for any `F: Fn()`.** Wrap the pointer in a struct.
- **An upcast of a `dyn D<X = u8>` that gets `X` by two supertraits.** Give `D` a method that returns the other `dyn`.
- **In an `async` body, some calls that need a `dyn`'s hidden type,** as one that takes its box does: with an argument that reads what an earlier one lends, or while a field of another box is lent. Make the call in a plain function.
- **`Pin::set`, `Pin::as_mut`, `Pin::get_mut` and `Pin::into_inner` as paths,** and a `&self` method on a `Pin<Box<dyn A>>`. Write `slot.set(..)`, `slot.get_mut()` and `object.as_mut().get()`.
- **A `Box<dyn Future + Unpin>` or a `&mut (dyn Future + Unpin)` as a future.** Use a `Pin<Box<dyn Future>>`.
- **Leaving out the arm for a nested empty type.** `Result<u8, Void>` needs no `Err`, but `Result<u8, (Void, u8)>` does.
- **`[value; 0]`,** unless the value is `Copy` or a constant.
- **A method of a trait's impl that calls itself before any branch,** even after a call that may exit.
- **Some patterns on an element of an array or a slice.** If one has several variables, and borrows any mutably, it borrows all that it matches mutably. So after `let (ref mut a, b, _) = all[0]`, `all[0].2` can't be read while `a` is in use. For an immutable array of `&mut`, match on `&mut *all[0]`.
- **A constant at the root with a variant's name,** such as `E` beside `Dir::E`, in a proved build, unless it is an integer, a `bool`, a `char` or an array of them. So is one with a struct's or an enum's name, even a struct in another module, unless it follows that type and isn't such a number. A private one is refused only if some file has a word like `always`, `requires` or `spec`, even in a comment.
- **An upcast of a `Weak<dyn A>`.** An `Rc` or an `Arc` of a `dyn` has one, and takes `self` in one, with no verdict.
- **Some `TypeId`s.** `T: 'static` doesn't imply `T: Any`, and a function pointer, an `async` block, a generic function's closure or a pointer to a `dyn` that binds lifetimes or has one trait twice isn't `Any`. A function's name has one id in each function that uses it, and another in the next. If `N: Send`, then `dyn N` and `dyn N + Send` are one type.
- **`type_name` with no bound.** It needs `T: Any`, is only in `std`, and has its own text.

A boxed array's `into_iter` gives a `Vec`'s iterator, and not an array's.

Once a later element has weakened an array's type, the rest are expected to have the weaker type, and not the first element's. So `[&1u8, object, &!0]` ends with an `i32`, and a generic call or a block there is checked at the weaker type.

A `char` has no spare values for an enum's tag, so an `Option<char>` takes 8 bytes. Nor has a `Duration`, an `Instant`, a `SystemTime`, a `Layout`, a `ThreadId` or a type that holds a file descriptor.

What is left of an array after a pattern has moved some of its elements is dropped from first to last, on every path.

A derived `clone` copies, and calls no field's `clone`, if the type derives `Copy` too and has no type parameter. That holds even if `Clone` is in an earlier `#[derive]` than `Copy`.

Moving a field out of a `Box` moves the others to the stack and frees the box, so a raw pointer to one of them dangles, if another function made it or it came from a named reference. So does any raw pointer into an array, once a pattern moves one of its elements. A borrowed constant whose type names a closure, such as `&None`, lasts only for its scope if any closure in that function uses a generic parameter, so a raw pointer to it dangles after that.

A `Display` impl's `fmt` is gathered whole before your own `fmt::Write` sees it, as one piece. So a writer that caps its output can't stop that impl, and endless or huge text fills memory. One that acts on each write, as an indenter does, gives other output.

Each use of a constant that isn't a scalar, and has no loop or call, runs its body. So a long chain of them, where each names the one before twice or more, can take exponential time to run.

`#[track_caller]` does nothing on an `unsafe`, `async`, `asm` or `extern` function, or on a trait's or its impl's method outside the library. If a macro calls a function that has it by a name that it was passed, the location is that name's, and not the macro call's.

An index that replaces a `Box` through a raw pointer can get an element of the old box, which is freed, for instance if the way to that box has a call, a cast or an earlier index, or after a mutable borrow of one of its fields.

The threat model lists the [known bugs in the front end](../../docs/THREAT_MODEL_DETAILS.md#known-bugs-in-the-front-end).

It also accepts these:

- **A `&mut` and then its owner as captured names,** as in `println!("{r} {s}")`, since it shows them one at a time.
- **A pattern's alternatives that differ on writing `ref`,** if they give the variable one type.
- **A constant that is or holds a NaN, as a pattern.** It matches nothing.
- **A constant that is a `&mut` to read-only bytes,** if unsafe code makes it from a pointer by a cast.
- **Some unsafe code in a constant or a static:** a `&` to bytes that aren't a value of its type, or one to read-only data as a `Cell` or an atomic.
- **A `dyn` of a trait whose method has `Self` in a parameter or its result.** A call through it can't pass a `dyn` for that parameter.
- **A `$t:ty` that is a path, as an expression,** as in `$t(1)` or `$t.name()`.
- **Rattle's own syntax that a macro writes from passed tokens,** such as `level L` in a function's parameters.
- **An arm that is never chosen and uses a value that a guard above it moved,** if the arm has no guard.
- **A second use of a `Pin<&mut T>`.** It is reborrowed for a method that takes `self`.
- **Matching a `Pin<&mut Option<T>>` to get a `&mut T`,** for any `T`, since only a field that is marked `pin` is pinned. So unsafe code can't count on an `Option`'s content staying where it is.
- **A `&mut dyn Fn(..)` as an `impl Fn(..)`,** if the `dyn` binds lifetimes or has a marker besides `Send` and `Sync`.
- **A closure's `as_mut` on a `Pin<&mut T>`** whose variable isn't `mut`.
- **An ambiguous call of a macro** after a `#[macro_use] mod` that redefines it, in one expansion. The older macro runs if an inner call writes that module, or a macro in its file writes the new one.
- **A method with `where Self: Sized` on a `Box<dyn A>`,** if it takes the box.
- **`Alias::name` for a trait's member,** when the alias names a parameter's associated type, as `Pin` does.
- **A bound that never holds,** as `where String: Copy`, or a default argument that lacks its parameter's bound. Each use still has to show the bound.
- **A binding that two instances of a supertrait could take.** Under `trait Both: Conv<u8> + Conv<u16>`, `Both<Out = u8>` binds the first.
- **`Self::X` in a trait's bound, where a later `where Self: B` has an `X` too.** It means the earlier supertrait's.
- **A `?Sized` parameter or a trait's `Self` by value,** since every type has a size. So `str::min(a, b)` takes two references.
- **An impl of another crate's empty trait that has an impl for every type.** It changes nothing.
- **`$s;` for a `$s:stmt` of any type.** It drops the value.
- **A `$s:stmt` where an expression stands,** if it is an expression, as in `$s.f()` on a block. It may also be a module's item or a guard's `let`, and a matcher may have a `$b:tt` right after it.
- **A vector's `extract`, or a `simd_swizzle!`, that names lanes past the end.** It panics when it runs.
- **What the borrow checker is [lenient about](../../compiler/borrowck/README.md#corner-cases).**
- **An impl's method that elides a lifetime which its body needs tied to the trait's,** if it returns an `impl Trait` or implements an operator. An example is `y: &str` for the trait's `y: &'a str`, with `y` returned for `'a`. A caller is held to the trait's signature.
- **A generic associated type at an argument that borrows,** in a signature, where only a trait such as `Any` asks that it be `'static`.
- **A `dyn` of a trait that binds a supertrait's type, in a bound on that trait's own parameter or associated type,** as in `trait C<P>: A where P: W<Box<dyn C<u8, X = u8>>>`.

## The tests

These are a few of the folders here.

| Folder | What it shows |
|---|---|
| `varint` | A program that is proved safe with no `proofs/` |
| `threads` | The same, with threads and atomics |
| `generic_threads` | The same, with generic code on scoped threads |
| `shared_statics` | The same, with atomics and locks in statics |
| `locals` | The same, with thread locals |
| `rs_files` | A proved program with both kinds of file |
| `conditions` | `cfg` in each place, and the attributes of a typical library |
| `polls` | A proved program that polls and awaits any future, and then polls one too often |
| `executor` | A proved executor of boxed futures, which cancels one |
| `rules` | Casts, NaN, loops, operator traits, drops and constants |
| `panics` | Operations that abort, where Rattle's would be undefined |
| `mixed` | Each dialect calling the other |
| `sizes` | `?Sized`, and `str` and `[T]` in impls and paths |
| `macros` | Each dialect calling the other's macros |

Each is proved, unless its `BUILD.bazel` says `proved = False`.
