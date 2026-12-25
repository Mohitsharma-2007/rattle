# core

The library that every crate gets: what the language needs, and whatever needs no heap. `Box` and `Vec` are in [`alloc`](../alloc/README.md). `Arc`, IO and threads are in [`std`](../std/README.md), which is above [`os`](../os/README.md) and [`heap`](../heap/README.md).

## Big ideas

- **It is ordinary Rattle.** Only `src/intrinsics.rt` and `src/operations.rt` have no bodies, and each call there becomes one operation of MIR. The second is public, and all of it is `unsafe`.
- **Unsafe code states what it owns.** A type does so in `impl Owns`, and a function in its starred clauses.
- **An `Allocator` lends each block and issues one right to free it,** for that address, size and alignment. `specs/Lemmas/Unsafe/Allocator/Safety.antt` proves what that rules out, such as a use after free. Nobody can forge a right as long as the impl keeps its ledger hidden, as the heap does. Privacy alone doesn't ensure that: a client with a constant `arena::Bump` is told what its private ledger owns, though we know no way to forge a right from that. A handle with no lifetime lends for good, so dropping it can't reclaim blocks. `reallocate` trades a block and its right for ones of another size, with the bytes that fit. By default it copies, and `allocate_zeroed` writes its zeros. Only a crate's `Allows.antt` can limit one that is inherited.

## It needs no operating system

This crate has no heap, lock or thread local, and its proof assumes no threads or mapping. Its one system call is a panic's `report`, which a platform may leave doing nothing (`logic/statements/src/Linking/Bare.antt`). It does assume atomics. Nothing links it into a kernel yet, since the only host is Linux and every crate's MIR is type-checked for that target.

## Reading a contract

This notation is `std`'s too.

| In a clause | What it is |
|---|---|
| `x.now` | What a `&` points to |
| `x.old`, `x.new` | What a `&mut` points to, and what its lender gets back |
| `total_if`, `panics_only_if` | When a call surely returns, and when it may panic |
| `spec defaults` | A proof that those two give all that `#[total]` would, so a caller that needs no more proves nothing |
| `this-call.lock_limit` | What a total call may wait for has to be below this. The heap counts as 0, a mutex as its level plus 1, and a `JoinHandle` as its level. |
| `AreAlive stages this-call` | The thread locals with these stages, such as `types.POOL-stage`, haven't been destroyed. A stage is a place in the order of destruction. The compiler infers this from a function's calls, unless its `total_if` says it. Then each call has a goal. |
| `partial_triple`, `total_triple` | In a `spec`, triples that also bind the thread's account, which has the locks that it holds, before the call and after it |
| `acquiring`, `releasing` | The usual such triples, for a function that returns holding a lock, or gives one back. They say when it is total, so it is marked `#[partial]`. |
| `requires io`, `ensures io` | A second contract, about the caller's own system calls so far: `io.old` and `io.new`. Of a `File`'s calls, those have only the ones that name a path under a claim: its `openat`, and those of `File::rename`, `File::remove` and `File::metadata_of`. `main`'s `ensures io` has just `io.log`, which has every call. |
| `always io` | It holds of `io.log` after each call that the function makes, or that is made on a file that it opens. It says nothing of a `File` that the function is handed. `std`'s specs have the two usual forms: `Own`, for a function that opens no file, and `Kept`, which outside `main` says nothing once someone else has broken it. |

Unsafe code also says what it owns.

| In a clause | What it is |
|---|---|
| `requires*`, `ensures*` | Ownership that the function takes, and gives back |
| `spec rows` | Triples written by hand, where the signature's types don't say what is owned. One that waits or allocates asks `MayAllocate` or `IsUnlimited` |
| `x-model`, `x-mir` | A value as the logic sees it, and as MIR does |
| `T-name`, `Self-mir` | The same for a type. `x-source.name` is the name of `x`'s type. |
| `T-decode ends` | The function from a model to what a plain clause sees. The result's is `result-source.decode ends`. |
| `lifetime-a` | The lifetime `'a` |
| `D-is_total` | Whether the trait object `D` promises that its methods return |

An [`impl Owns`](src/marker.rt) gives `Value`, what a contract sees; `decode`, which reads that off the value's model; and `definition`, what an owner, a `&` and a pinned place hold. It may add [ghost parameters and five optional members](../../docs/BY_HAND.md#a-type-that-owns-raw-memory). Two of those are below, and the contract reference has [`keeps_invariants` and `facts`](../../compiler/proving/statements/README.md#invariants), and [`reads_ends`](../../compiler/proving/statements/README.md#hidden-parts). One more attribute besides `#[total]`, `#[partial]` and `#[never_panics]` bears on a contract.

| Name | What it says |
|---|---|
| `agrees` | Its `decode` applies `T-decode` only to parts of its model, so a type may recur through it. That is a goal. |
| `is_elastic` | A loan inside it can escape on just one branch, as from an `Option`. Generated proofs know this only of `Box` |
| `#[unconfined]` | The function may exit and do any IO. The Rust dialect implies it. |

A proof by hand can make a `&` from its definition's `lent`, at any model for which that holds. So `lent` has to fix all that a clause sees. If nothing reads the type through a `&`, write `ffalse`: it can still be borrowed, but only from a real place.

An impl of `Copy` for a type with an `impl Owns` is a goal too, named after the impl. It is about every instance of the type. It may assume that a type argument has that same trait, if the argument is a parameter with such a bound, and it ignores any other bound. `proofs/Laws.antt` answers this crate's. A proof by hand that unfolds a type that recurs through a `Box` takes `⦃assumed : boxed-Box-agrees-Hidden⦄`.

A type with an `impl Owns` that is `Send` or `Sync`, by an impl or by its fields, has the goal `NAME-threads`: under the impl's bounds, its definition says no `fhere`, owns only `Send` types and shares only `Sync` ones. The compiler tries `hlevel by_shape`, which goes down the definition and stops at any part that doesn't compute. `NAME-threads-by_hand` takes its place. Any other type is `Send` and `Sync` whenever its fields allow, and a raw pointer always does. Every `unsafe impl` has a goal, which evaluation decides, that its bounds give what the type asks of its arguments. Only a bound on a parameter or an associated type counts, or one that comes down to those through other crates' types, as `Vec<T>: Send` does. A shared `UnsafeCell` asks that its content is `Send`.

## Arguments with no size

`str`, `[T]` and `dyn Trait` aren't types. So that `Box<str>` and `AsRef<[u8]>` can still be written, a library's struct, enum, alias or trait `G` may name other items as its forms. Its first type argument picks one, which takes its lifetimes and any later arguments.

| Attribute | On | What it says |
|---|---|---|
| `#[str_form(X)]` | `G` | `G<str>` means `X` |
| `#[slice_form(X)]` | `G` | `G<[T]>` means `X<T>` |
| `#[dyn_form(X)]` | `G` | `G<dyn Trait>` means `X<dyn Trait>` |
| `#[tail_ref_form(X, O)]` | `struct W` | `W<dyn Trait>` has no size either, and `&'a W<dyn Trait>` means `X<'a, dyn Trait>`. `O` is a struct with no parameters, or `()` if it is left out |
| `#[tail_form(X)]` | `struct G` | `G<W<dyn Trait>>` means `X<dyn Trait, W<dyn Trait>, O>` |
| `#[sized_form(X)]` | `G` | `G<T>` means `X<T>`, if no argument follows |
| `#[ref_form(X)]` | `enum Name {}` | `Name` has no size either. `&'a Name` means `X<'a>`, and `Name::f` means `X::f` |
| `#[form_in(G, X)]` | `enum Name {}` | `G<Name>` means `X` |

A trait's methods are in scope in all its forms, and the expected result picks among them. In `G::f(x)`, the first argument picks the form if it stands for `self`, and otherwise the result does. A form is an item of its own, so it needs its own copy of each of `G`'s impls.

Any crate may put `dyn_form`, `tail_form` or `tail_ref_form` on its own type, if the form is its own too. The other attributes are for the library. A pointer that owns its object keeps the table with `Table::into_raw`, and passes it to `object::size_of_hidden`, `align_of_hidden` and `drop_hidden`. [`tests/programs/owner`](../../tests/programs/owner/pointer/src/lib.rt) has one.

`Arc<Mutex<dyn Trait>>` is a pointer and its value's table, from which `src/object/tail.rt` finds the cell's layout. A cell proves that layout once, as a `Tail`, and then works behind each counted pointer.

## What isn't proved

No call through a field that is declared as a function pointer can be proved to end yet. Code that calls `Waker::wake_by_ref` can't be proved not to panic either, since a `Waker` promises nothing of its task's methods. So the future `Pause`, in [`cancel`](../../tests/programs/cancel/src/main.rt), is pending without a wake.

A function that limits its effects, as by ruling out the heap's abort, can't call those that `specs/Allows.antt` lists as `unrestricted`. They include `downcast_ref`, a `Waker`'s methods, `partition` and `unzip`. A closure isn't limited by the function that it is in, but by its own crate's `Allows.antt`.

Only integers, `NonZero`, `char`, `String` and an array that is made from a slice or a `Vec` say what `try_from` gives. An impl says what its `from` gives only if it sets `from_gives`, as those between integers and those to floats do. `into` and `try_into` say the same as the impls that they rest on.

A contract sees nothing of what a `Cell`, a `RefCell` or a `OnceCell` holds, even while it is owned. A `KeyedCell` keeps a key of its content, and has only `new`, `replace` and `into_inner`. A `KeyedOnce` is the same for threads: a contract sees the key that it was made for, and it holds only a value that suits that key.

A cell has only the loose comparisons of `lang::rust`, since no function of what a contract sees gives the answer.

The closure of a sort or a `select_nth_unstable` may have a `requires`, which has to hold of any of the slice's items, as in `collections/by_table` in `std/tests`. Either promises only a permutation, and a search only its bounds, if its closure's answer depends on a capture that a call may change.

Encoding, checking and decoding UTF-8 have contracts, which place an error and say what `utf8_chunks` yields, and so does parsing an integer or a float, though not which error it gives. So do slicing, ASCII's classes and cases, trimming, `lines`, and searching and splitting, unless the pattern is a closure. So do UTF-16 and escapes, though `escape_debug`'s doesn't say which characters past ASCII are printable. Nothing says what Unicode's cases do. A float's fewest digits have a contract, and `proofs/Numbers/Floats/ReadsBack.antt` proves that their text is read as that float. Its digits up to a given place have one too.

Of a slice's methods, `fill_with`, `is_sorted_by`, `is_sorted_by_key`, `as_ptr_range` and `Option::as_mut_slice` have no contracts. `element_offset` says only that an index is in range, and may always panic as far as a proof knows, since a plain clause can't name a type's size. For the same reason, a caller of `as_flattened` has to bound the length. A slice's last value is unknown once a part of it is lent as an array, except by `slice::chunk_at_mut`.

`future::pending` and `poll_fn` have no contracts.

Ranges of integers, the iterators of slices, `Vec`, `Option`, `Result`, `bytes`, `chars` and `char_indices`, and `iter`'s adapters and sources say what they yield. So do an array's `into_iter`, a range of `char`s, and a slice's `split` family and `chunk_by`, in terms of each call of their function. A `dyn Iterator` doesn't. A count or an index is exact if the true one fits in a `usize`. An element that an adapter of `iter_mut` passes over or never reaches isn't known to be unchanged.

`find`, `find_map`, `position`, `rposition`, `any`, `all`, the folds from the front, `for_each`, `reduce`, `min`, `max`, their `_by` and `_by_key` forms, the comparisons such as `cmp` and `eq`, the `is_sorted` family and `collect` end if the iterator's `remaining` is finite, as `library/core/tests/total_loops` shows. A container with a hidden field has to say that it is, as `library/core/tests/total_loops/own` does. Only these set it: ranges of integers, `chars`, `char_indices`, `bytes`, `lines`, `utf8_chunks`, the `split` and `matches` families of text (by a pattern, only from the end that `next` takes), a `char`'s escapes and cases, `empty`, `once`, `once_with`, `repeat_n`, `splice`, the `drain` of a `Vec`, a `String` or a heap, `pairs_mut`, `windows`, `array_windows`, a slice's chunks, `split` family and `chunk_by`, the plain iterators of slices, arrays, `Option` and `Vec`, those of maps and sets that don't lend, a B-tree's `range`, `range_mut` and `iter_mut`, the sets' `union` family, those of a `VecDeque`, a path and `env`, and a linked list's `iter`, `iter_mut` and `into_iter`. Of the adapters, `map`, `filter`, `filter_map`, `enumerate`, `chain`, `zip`, `take`, `skip`, `step_by`, `take_while`, `skip_while`, `map_while`, `scan`, `inspect`, `fuse`, `peekable`, `rev`, `copied`, `cloned`, `by_ref` and a `Box` keep it, and `take` sets it for an endless source too. `flatten` keeps it for items that are options or results, and for an `Option` of a slice, an array, a `Vec` or an iterator, if each `next` always ends. But `chain`, `zip`, `take`, `skip`, `step_by`, `fuse`, `peekable`, `rev` and a `Box` may not follow a `filter` or `filter_map`, and `rev` may not follow a `zip`. `collect` also needs its collection's `start_collecting`, which a B-tree and a heap lack. The other methods that loop, such as `partition` and `rfold`, aren't proved to end, nor are the default `count` and `last`, which may also panic by their contracts. `reduce(|_, item| item)` ends where `last` isn't known to. `count` ends on a `filter`, `filter_map`, `map` or `take_while`, which have their own, and so does `nth` on a `filter`.

`count` ends on `lines`, `chars`, `char_indices`, `bytes`, the `split` and `matches` families of text, `windows`, chunks, the plain iterators of slices, arrays, `Option` and `Vec`, the `drain` of a `Vec` or a `VecDeque`, the `iter` and `into_iter` of a `VecDeque` or a linked list, a map's or a set's `iter`, `keys` and `values`, and a hash map's `into_iter`.

`nth` and `nth_back` end, and don't panic, wherever every step is marked that way. A mark on a generic function counts them among its bound's methods, so give an override the marks that `next` has.

The methods that run an iterator say what they return (`sum` and `product` for integers and for options and results of them, `sum` for `Duration`s, `partition` and `unzip` by `Extend::extend_one`, which `Vec`, `VecDeque`, `LinkedList`, `BinaryHeap`, `PathBuf`, `String`, maps, sets and pairs of them describe), but for the trait's `extend`, which says only what holds for any items, and `runs_keep` in `specs/Lemmas/Traits/Iterator.antt` proves a claim about a fold or a search from an invariant, as for a loop. `specs/Lemmas/Traits/Listing.antt` gives the result as a function of the list, as `library/core/tests/sequences/folds` shows. They don't say what their closure ends as, or where one that takes `by_ref()` leaves the iterator. Only a `Vec`, a `VecDeque`, a `LinkedList`, a `String`, a `PathBuf`, a hash map or set, and an `Option`, a `Result` or a pair of them say what they collect. `sum` and `product` say when they end or panic only for integers. Nothing says what `size_hint` gives, or a direct call of `from_iter`, `Sum::sum` or `Product::product`.

`mem/unproved.rt` has no contracts or proofs, so a program that reaches it gets no verdict. It has `MaybeUninit`'s `zeroed` and `assume_init_read`, and `ManuallyDrop`'s `take` and `drop`. The same goes for the `unproved` modules of `ptr`, `object` and `any::outline`, for a slice's `align_to`, and for a function that uses `offset_of!`, unless it is proved by hand.

A pointer's `align_offset` doesn't say what it gives, and nor does a `Cell`'s `as_ptr`.

A derived `Drop` shows what its generic and `&mut` fields do, unless its type is recursive or has a model or an invariant.

A proof can't learn from `SupportedLaneCount` that a count is from 1 to 64. So code that is generic in its lanes has to require that, or some methods, such as a mask's `any`, may panic.

No contract rules out a waker that does nothing.

## Where things are

| Folder | What it has |
|---|---|
| `src/` | The code and its contracts |
| `specs/` | The definitions that contracts name. `Lib.antt` lists them in reading order. |
| `specs/Lemmas/` | Lemmas that other crates' proofs use |
| `proofs/` | The proofs, in a folder for each group of modules |

A crate's `default_tactic` is `auto` or one of the sets that add to it.

| Set | Where | What it adds |
|---|---|---|
| `with_powers` | `specs/Lemmas/Auto.antt` | Powers of two, and `1 << n` |
| `with_exact_clones` | the same | Clones in generic code that requires `IsEquality` |
| `with_lists` | the same | `==` on lists and text, a permutation's length, `fill`, `resize`, `vec![x; n]` and trimming |
| `with_elements` | the same | `with_lists`, a `pop` after a `push`, and that an index or a `get` is the list's `get_or` |
| `with_iterators` | `alloc`'s `specs/Lemmas/Collecting.antt` | What `collect`, `extend` and `count` give, but for `take` and `skip`. For what a closure computes, list `maps_by` or `keeps_by` too. If that depends on a capture, cite `drains_map` or `drains_filter`, which take the closure's invariant |
| `with_maps` | `std`'s `specs/Lemmas/Lookups.antt` | `with_lists`, and look-ups with the default hasher |

`iterators/collected` and `porting/cited` in `std/tests` use them. The second cites others by name: `first_is_least` after a sort, `spelled_out` for an array, `utf8_of_ascii` after `is_ascii`, and `few_digits` for a number's text. `specs/Text/Characters.antt` has the function from bytes to characters. No set turns `position`, `any`, `all`, `find` or a closure that captures into a fact about the list, but `specs/Lemmas/Traits/Listing.antt` does in a line, as in `iterators/listed` in `std/tests`.

## Rules and limits

- A type is linear unless it has `Drop`. A clause of `drop(&mut self)` covers dropping the fields too, and its `self` is the value. `Drop` has a second method, which answers `needs_drop`. Only the library names it, and each bound `Drop` lists it after `drop`.

### Traits and types

- A clone needn't equal its original. An impl's `is_clone` relates the two, and says nothing by default. A tuple's or an array's is that of each part, and `specs/Traits/Clone.antt` has the lemmas that turn it into an equation. An impl's `exact` is a proof of that equation, if it has one, for the bound `ExactClone`. A tuple of over six fields has none.
- `clone_from` is final. It clones the whole value and then drops the old one, so it reuses no buffer, and all of a collection's clones come before its drops. To keep a vector's buffer, call `clear` and `extend_from_slice`. A `clone` that calls it at its own type never ends.
- `FnMut` and `FnOnce` aren't supertraits. An impl makes each `Fn` an `FnMut`, and another makes each `FnMut` with `Drop` an `FnOnce`.
- `call_once` takes its closure by value. A `dyn` lists the private `object::shim::FnOnce` instead, whose only impl moves the closure out of its box.
- `TryFrom` doesn't follow from `From`, though each integer has it for every other, and each scalar for itself.
- Slices and trait objects are structs of two words, since there are no unsized types. So a type that acts as a slice or as text has `DerefSlice` or `DerefStr`, and an `Index` can't give either. One that acts as a `dyn` or a path has `DerefUnsized`, whose `lends` may say what it gives, and `DerefUnsizedMut` lends a `&mut dyn`. A pointer coerces to its form for a `dyn` by `FromSized`, and for a slice by `FromArray`.
- `AsRef<str>`, `AsRef<[T]>` and `AsMut<[T]>` are traits of their own: `AsStr`, `AsSlice` and `AsMutSlice`. Only the first two have contracts.
- `as_deref` looks through the library's pointers and guards, by `option::ToTarget`. Any other `Deref` needs an impl of that, or `.as_ref().map(|it| &**it)`.
- A written `Into` can't overlap the one that a `From` gives.
- An impl of a comparison or of `Hash` owes the function that it computes, and that function's laws. This crate's functions are in `specs/Impls/` or beside their code, and `proofs/Impls/` has all their laws, from the lemmas in `specs/Lemmas/`. A derive does both, where [statements' README](../../compiler/proving/statements/README.md) says that it can.
- A panic prints its text with `panicking::abort`, cut at 1,024 bytes. That text shows no values, so `unwrap` needs no `Debug`. This crate's `panic!` and `assert!` print nothing, nor does running out of stack or memory.
- A derived comparison calls the same method on each field in order, but [the dialect's `partial_cmp`](../../tests/dialect/README.md#comparisons) may call `cmp`.
- The rarer methods are still to be written. Until one is, a call finds a program's own method of that name instead. So are some impls, so a look-up may pass over a trait whose impl needs one.
- Only a slice of bytes is hashed in one write. The maps use `FoldHasher`, which is fast, has a fixed seed and isn't cryptographic. What an `Ordering`, an `ErrorKind`, a path or a network address writes to a hasher is this library's own choice, so don't compare those hashes with another program's. The number that `as u8` gives for an `ErrorKind` is our own choice too.

### Memory and atomics

- A `slot::Slot<T>` is room for a `T`, and only contracts know whether it is full. Taking from one is safe code with a `requires`. Overwriting or dropping a full one leaks its value, and no goal rules that out.
- A plain `#[thread_local]` can be used only in its own crate, and starts as zeros, so it holds only numbers, `bool`s and raw pointers. Naming one is `unsafe`: the borrow checker keeps a borrow of it inside its function, but lets a future that holds one move to another thread, and only the proof refuses that.
- An invariant on an atomic passes through `load`, `store`, `swap`, `fetch_add` and `compare_exchange`, in a proof by hand. The other methods have no rows. `library/core/tests/threads/claim` is an example, and in `library/core/tests/marked` it names a type parameter. A protocol that needs the order of the writes, or what a thread has seen, takes `history_row`, as `library/core/tests/threads/ring` does by the step `accessing`. That row says nothing more for `SeqCst`.
- The 64-bit atomics need a 64-bit target. `fetch_and`, `fetch_max` and their kin retry, so they are partial, and one whose result is unused takes nearly twice as long as a single instruction would. A call that names an ordering that it can't have, as in `store(x, AcqRel)`, is refused. One that comes from a variable or a constant isn't, and doesn't panic: that store only releases.
- `Allocator` takes a size and a power-of-two alignment, and not a `Layout`.
- `transmute` compares the two sizes as it runs. `read_volatile` and `write_volatile` are relaxed atomic accesses, of up to 8 bytes at a time, and have no contracts.
- A constant is computed at other addresses than the program has. So a raw pointer's `is_null`, `wrapping_add`, `wrapping_sub` and `wrapping_offset`, and `NonNull::new`, aren't `const`. Unsafe code can still tell the two apart, by making a pointer from other pointers' bytes.
- A constant's code can use `transmute`, `zeroed` and a `MaybeUninit`, but its value can't hold a `MaybeUninit` that has been written. Few of `ptr`'s functions are `const`.
- Of `hint`'s functions only `spin_loop` and `black_box` do anything.
- A goal has only bounds for `size_of` and `align_of`. For the number itself, name it in a constant, as `library/core/tests/sizes` does.
- `size_of_val` and `align_of_val` take no slice or text, and there is no raw pointer to a slice. `Cell::from_mut` isn't `const`, takes no slice, and says nothing of the value that it leaves. A function pointer can't be cast to a number, so call `ptr::fn_addr`. Only the dialect's traits compare or hash one. An `extern` one can't be compared or hashed, or passed to `fn_addr` or `fn_addr_eq`.
- `needs_drop` asks for `Drop`, and is `false` only for a type that is dropped because it is `Copy`, and for tuples, arrays, cells and the types that show their fields, such as `Option` and `Result`, of such types. It is also `false` of a `MaybeUninit`, though a constant can't drop one whose value isn't `Copy`. An `UnsafeCell` answers as its value does. A `move` closure that borrows a `ManuallyDrop` field that isn't `Copy`, of a type with a destructor, takes the whole value.

### Numbers

- An operator's trait says what it returns by its member `gives`. `String`'s, `Duration`'s and the numbers' impls give it. Integers' `sub`, `div` and `rem` also say that their check passed, in one form at every width. `Index` and `IndexMut` have `index_gives` and `index_mut_gives`, which only `Simd`'s and `VecDeque`'s impls give, and the maps' `Index`.
- Integers' arithmetic, division, shifts, powers, logarithms and roots have exact contracts. Those of `usize` and `isize` name the width as `usize_bits`. Every integer says what its bytes are, and how it counts, rotates, swaps and reverses bits, at `usize_bits` for a word. After a wide `count_ones`, a later goal may run the default tactic out of steps, so answer it from what it needs, as in `grind_qf only (it.count_ones.range, it.target-width)` for a cast to `usize`. `isolate_lowest_one` and `isolate_highest_one` have no contracts. The target's own order of bytes is stated as the least significant first, on every target. A `NonZero` says how it is made, what it holds and that it isn't 0, and its methods and operators have their integer's contracts. `Wrapping` and `Saturating` say what their methods and their arithmetic by value give, and nothing of their bitwise, assigning or borrowing operators. A float's bytes are those of its bits. Its `is_normal`, `is_subnormal`, `to_degrees`, `to_radians`, `abs_sub`, `to_int_unchecked` and `algebraic_` methods have no contracts, nor do an integer's `min_value` and `max_value`. `specs/Lemmas/Numbers/Floats.antt` gives a cast's range after `floor` or a comparison.
- A `MaybeNan` has the arithmetic operators' traits by value, the comparisons and `Default`. `num::casts::FloatCast` casts it to and from any integer, and between the formats, with no precondition.
- A contract reads a `Duration` as a number of nanoseconds. Its methods on floats say how they round (`specs/Numbers/Int/Duration.antt`).
- A proof learns an element's range where the code indexes it. `slice::are_bytes` gives it for all of a `&[u8]`.
- An `Option<NonZero<T>>` is as large as a `T`, unless that has 128 bits. The library's `#[never_zero]` gives a struct of one integer that range, and what makes or opens one is proved by hand. Other crates can't write code that is generic over `NonZero<T>`, since they can't name its bound.
- An operator reads a number through a `&`, but a shift's traits have no impls for that. An integer implements them only for an amount that is a `u8`, a `u32`, a `usize`, an `i32` or, up to 64 bits, of its own type. `Shl` and `Shr` also take a `u64`. A look-up that needs any other is refused.
- Floats' exponentials, logarithms, powers and trigonometric functions aren't always the nearest float. Each is proved to give the float nearest to a number within a part in 2^56 of the value, or 2^52 for `f32`, and IEEE 754's special cases (`specs/Numbers/Elementary.antt`). A subnormal `f64` may be rounded to 53 digits first. `log` and `powi` round at each step, so their bounds are wider (`specs/Numbers/Elementary/Stepwise.antt`). `specs/Lemmas/Numbers/Elementary` has the ranges of the results, and their symmetries. Changing a body means changing its model in `specs/Numbers/Elementary/Models` and the proof about that.
- `simd_swizzle!` also takes indices that aren't constants, and one past the end panics. `Simd` has `swizzle` and `shuffle`, which hide a trait's methods of those names.
- A `Simd` of floats has `exp`, `exp2`, `ln`, `log2`, `log10`, `sin` and `cos`. Each lane gets what one float does, but for a NaN's bits. With four or more lanes, they usually beat a loop over the lanes at O3. In a dev build, they may lose to it. Some lanes of `f32` go one by one, and take longer than in a loop: an angle past 5e10, a subnormal number's logarithm, and an exponential at either end of the range. For `f64`, `src/num/elementary/lanes` repeats those functions' main paths, so it changes with them.
- `exp_faithful` and the methods with that suffix for `exp2`, `ln`, `log2`, `log10`, `sin`, `cos`, `tanh` and `powf` are additions to `Simd`. On ordinary arguments at O3, inlined in a loop, they take about half of the time for `f32`, and up to four fifths for `f64`. Each lane is proved to get one of the two floats around the value, the same one at any number of lanes (`specs/Numbers/Elementary/Faithful.antt`). They aren't always monotonic. Past 16 lanes they can be far slower than the methods above, most of all in a dev build.
- The trait `simd::Elementary` adds `powf`, `cbrt`, `hypot`, `exp_m1`, `ln_1p`, `tan`, `atan2`, and the inverse and hyperbolic functions. Each lane gets what one float does, but for a NaN's bits. Eight lanes of `f32` beat a loop at O3, and may lose to it in a dev build. A lane that is tiny, huge or outside the domain goes alone. So does a 0 given to a function of two vectors, a negative base, and a 1 or -1 given to `asin`. Where many do, a loop is faster. Lanes of `f64` all go one by one.
- `f64::exp_nearest` is an addition that is proved to give the nearest float. So are the methods with that suffix for `exp_m1`, `ln`, `ln_1p`, `tanh`, `atanh`, `asin`, `acos`, `atan` and `atan2`. That rests on no search for hard cases, but on proofs that a million bits tell any of their values from a tie (`Analysis/Separation.antt` and `Nearest/Turns.antt`, in `proofs/Numbers/Elementary`). The proofs bound neither their time nor their stack. The slowest argument that we know takes under 1 ms at O3, and 2 ms in a dev build. A last stage, which no known argument reaches, takes 128 KiB of stack, and could run for minutes. `atan2_nearest` takes microseconds if a side is subnormal.
- `f64::cbrt_nearest` and `hypot_nearest` give the nearest float too. They compare a root's power exactly, so they have no slow stage. `f32` has `hypot_nearest` and `atan2_nearest` as well.
- `f64`'s `_nearest` methods for `exp2`, `log2`, `log10`, `sinh`, `cosh`, `asinh` and `acosh` are proved to give the nearest float, again with no search (`proofs/Numbers/Elementary/Apart`). A value that agrees with a tie to 1,000 bits may need a last stage, though no known argument does. That has 0.8 million bits for base 2, 6 million for base 10, and 16 million for the hyperbolic functions. It could run for hours, and its stack is 0.2, 1.4 or 2 MiB, which a thread may not have.
- `f64`'s `_almost_nearest` methods for `powf`, `sin`, `cos` and `tan` promise a little less, as `AlmostNearest64`. A value within a part in 2^1000 of a tie may be rounded as that tie is. No argument is known to come that near without being on the tie, but we have no proof that none does. `f32` has those four too, as `AlmostNearest32`.
- Both of those groups have a slow path, which takes up to a few microseconds at O3. It serves every power that has a subnormal result or base, and up to a tenth of those with a very large or small result. One that is exactly a tie, such as 10^23, takes 50 to 300 ns. The slow path also serves results just past overflow, `acosh` below 1 + 2^-30, and `asinh` and `acosh` from 2^1019.
- Outside the dialect, `f64`'s `sqrt` requires that its result isn't a NaN, as its operators do. `f32`'s `sqrt` and functions such as `ln` require nothing, and may give one.
- A float's `midpoint` says how it is computed, and isn't shown to be the nearest float to the average. The `Rem` of floats divides their significands in this crate, and is proved to give MIR's remainder.

### Slices and text

- `==`, `<`, `cmp`, `starts_with` and `ends_with` test 16 or more scalars a block at a time, in code that is compiled once with this crate, and fewer than 256 bytes in one operation. `contains` and `is_sorted` go by blocks from 32. `PartialEq`, `PartialOrd`, `Ord` and their loose forms each have a second method for that, which only the library names, and each such bound lists it after the first. That any other type's comparisons, and a scalar's named ones, are called in turn, and only up to the element that decides, is tested and not proved. A loose order's result rests on that too, since a loose `eq` may disagree with it.
- A slice's `select_nth_unstable` takes O(n log n) comparisons, and not O(n), on an input that is made for it. A sort doesn't panic when its comparisons contradict each other.
- A search for a text takes linear time, though that isn't proved. There is no `&mut str`.
- A text's `matches` searches again if it is asked after a `None`, and `split_inclusive` from the back doesn't test the last character. Only a predicate with effects can tell.
- `slice::pairs_mut` is an addition. It lends each pair's key by `&` and its value by `&mut`, so a type whose invariant is about the keys can return it.

### Iterators

- An adapter's closure, its source, the items that it doesn't reach, a finished inner iterator, what `nth_back` skips and what an unfinished `collect` holds are dropped in no promised order, even after `take(0)`. Sorting, the maps, the heap, `strip_prefix` and `trim_matches` promise no number, order or sides of comparisons, and a finished range no particular ends.
- An iterator can override only `size_hint`, `nth`, `nth_back`, `count` and `last`. An override of the last four has to prove that it agrees with `next`, and `specs/Lemmas/Traits/Skipping.antt` has the answers for an impl with no contract.
- Ranges, `bytes` and a slice's `iter` jump, as do `iter_mut`, a `Vec`'s `into_iter` and `repeat` for `nth`, and `repeat_n`, `chars` and `char_indices` for `last`. The `nth` of `chars` and `char_indices` counts many bytes at a time. `rev`, `copied`, `peekable`, `skip`, a `&mut` and a `Box` pass `nth` on, and `fuse` passes `count` and `last` too. Windows and chunks jump from both ends. All others, such as `enumerate` and a `dyn`, take one step for each item. So a `dyn` never calls its hidden type's `nth` or `nth_back`.
- A hint is `(0, None)` for splits, matches, encodings, set operations, a B-tree's `range` and a hash map's or set's `extract_if`. `flatten`'s doesn't count an array that it hasn't started.
- `zip` always advances its first iterator before it finds that the second has ended, even where both lengths are known. So `a.by_ref().zip(0..2).count()` takes three items from `a`. `fuse` and `flatten` never call a `zip` again once it has ended. A skipped item is made and dropped in turn, and a part of a chain is dropped once iteration has gone past it to the other.
- There is no `advance_by`, and an adapter's `count` or `last` can't tell that its source may be dropped. So `Chain`, `Enumerate` and `Take` go item by item in `nth`, and these, `Copied`, `Skip` and `Peekable` in `count` and `last`. `min` and `max` always do. The `count`, `nth` and `nth_back` of `repeat_n` clone the items that they pass.
- `next_if_eq` compares only with a value of the item's own type. `next_if_map` and `next_if_map_mut` say nothing of what they return.
- `collect` into a collection with a `start_collecting` takes one item at a time, and doesn't call `from_iter`. `partition` and `unzip` need items that can be dropped.
- `Flatten` has a second parameter, which is the iterator that each item turns into.
- A `Box` or a `&mut` of a `dyn Iterator + Drop` is an iterator, also with `Send` or `Sync` (`src/object.rt`). With other bounds, only its methods can be called.

## Lemmas

The files in `specs/Lemmas/`, for other crates' proofs. A name that ends in `/` stands for a folder. `specs/Text/Lemmas/Drained.antt` goes from the steps of an iterator over text to the list that it yields.

| File | What it has |
|---|---|
| `Auto` | The usual lemmas for a `default_tactic` |
| `Lists` | Facts about lists that callers of slices and vectors need |
| `Sorting` | That a comparison serves the items that a sort starts with |
| `Numbers/Decimal` | Parsing what was written gives the same integer |
| `Numbers/Elementary/` | What the clauses of exp, ln, sin and their kin give a caller (the files named `Of..` and `Weaker`), and what those rest on |
| `Numbers/Floats` | The range of a cast from a float, after a test of the float |
| `Numbers/Integers/` | Bits, digits, multiples and powers of integers, at any width, and the laws of `+ℤ` and `*ℤ` |
| `Numbers/Lanes` | Facts about each lane carry over to vectors |
| `Numbers/Simd` | Vectors and masks, and the ruleset `lanes` |
| `Numbers/Widening` | For a type that a trait object can be behind |
| `Objects/ObjectSteps` | Steps for the proofs of trait objects' functions |
| `Objects/Tails/` | Cells whose value is a `dyn`: their layout, guards and markers |
| `Objects/TypeCodes` | A MIR type or witness as a model, which can be read back |
| `Objects/TypeIds` | Two `TypeId`s are equal just if they are the same witness |
| `Steps/Allocating` | For a function with no bounds and the allowance `allocations` |
| `Steps/Allowances` | A callee's limit, in a proof by hand of a function that `Allows.antt` lists |
| `Steps/Answer` | What `Allocator::allocate` returns |
| `Steps/ByHand` | Steps for a proof by hand against generated contracts: reading arguments, calling and returning |
| `Steps/Calling` | Steps for a call in a proof by hand |
| `Steps/Entering` | That a thread owes nothing as it calls partial code |
| `Steps/Fallible` | For a function with the allowance `fallible_allocations` |
| `Steps/Invoking` | Calling by a contract whose caller picks at any level κ up to the logic's |
| `Steps/Listed` | For a function that `Allows.antt` lists |
| `Steps/Pairs` | Taking apart a pair that a call returns, and making one |
| `Steps/Unlimited` | For a function whose clauses limit only panics |
| `Steps/Wrappers` | Lemmas for proving a type that wraps an atomic |
| `Text/Characters` | A text in UTF-8 is the encoding of its characters |
| `Text/Pattern` | For searches of a text |
| `Text/Str` | The test `is_utf8` decides `IsUtf8`, and cutting at a boundary or appending keeps it |
| `Text/Utf8` | UTF-8 can be decoded in only one way, from either end |
| `Threads/AtomicCalls` | A script step for a call of an atomic's method, under a history |
| `Threads/AtomicSharing` | The sharing law of a type that is an atomic word inside structs that hold nothing else |
| `Threads/AtomicTypes` | The types that have atomics |
| `Threads/Cells` | For a type that is a struct of `UnsafeCell`s |
| `Threads/Counting` | The laws of a count of shares |
| `Threads/FirstValues` | The values of each cell that a static may start with |
| `Threads/LatestCalls` | Script steps for a call of an atomic's method, under an invariant on its latest value |
| `Threads/OneInvariant` | Two invariants that can't both hold, as when each owns one address, are one |
| `Threads/ThreadCell` | Opening a borrow that lies in one of this thread's cells |
| `Threads/Threadless` | For the goals of `Send` and `Sync`: one lemma for each formula that is shut or defined by cases |
| `Threads/Words` | What the atomic operations on a `usize` read and write |
| `Tokens` | Calling a function that asks for its type parameters' tokens, which last as long as the caller's bounds |
| `Traits/Calls` | From what one call of a closure does to what they all do |
| `Traits/Clone` | For code that clones |
| `Traits/Cmp` | Which comparisons have the laws, and what follows from them |
| `Traits/CmpLists` | What comparing lists and numbers says of their values |
| `Traits/CmpLoops` | For a loop that compares two sequences |
| `Traits/Draining` | What an iterator yields in all, in forms that a tactic finds by itself |
| `Traits/FloatCmp` | IEEE 754's comparisons are a partial order |
| `Traits/FoldHash` | `FoldHasher` takes a number as it would take the number's bytes |
| `Traits/Hash` | That equal values hash alike |
| `Traits/Iterator` | From the steps of an iterator to the list that it yields |
| `Traits/Listing` | What a fold, a count, a search or `collect` returns, in terms of the list of items |
| `Traits/PartialCmp` | Which comparisons have the laws of `PartialEq` and `PartialOrd` |
| `Traits/Skipping` | For an impl that overrides `nth`, `nth_back`, `count` or `last` |
| `Unsafe/Allocator/` | For an allocator, and for code that is generic in one: ledgers, receipts, and what the trait rules out |
| `Unsafe/Elements` | A list's elements, by index (`get_elem?`) |
| `Unsafe/Holes` | Slots that hold runs of values, or a whole list but for one hole |
| `Unsafe/Memory/` | Places side by side, addresses, slots, and values moved as bytes |
| `Unsafe/Rooms` | An array's memory is its elements', side by side |
| `Unsafe/Slices` | For proofs that take a slice apart |
| `Unsafe/Zeroed` | Bytes that are all 0: cutting them into places, and reading those as values |
| `Written/` | Taking and giving a contract's clauses, ghost parameters and facts as they are written |
