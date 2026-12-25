# Contracts

A function's contract is one `spec`, which is any predicate on its run. The other clauses are sugar for one.

```rattle
fn divide(x: u8, y: u8) -> u8
    spec {
        λ run. total (λ _ _ _. no_effects) (λ _ _ y. 0 < y) run (λ _ x y result. result ≡ x / y)
            × partial (λ _ _ _. any_effects) (λ _ _ _. ⊤) run (λ _ _ y _. 0 < y)
    }
```

`partial allows pre run post` says that from `pre`, the function is safe, does only what `allows` says, and returns only with `post`. `total` adds that it ends, and `total_if ends allows pre run post` that it ends if `ends`. Each condition binds `this-call` and then the parameters, and `post` also binds the result. Under `#[track_caller]` there is one more parameter, after the written ones, which a condition binds as `_`. A condition has to be one λ that spells each parameter and the result with its own name or `_`, so reordering parameters can't change what it says. Nothing else in a spec may be called `partial`, `total` or `total_if`. A triple that `specs/` builds or exports isn't checked, and takes them by position. So does a member like `m-total_if`.

A spec is a function's whole contract, so it is refused where a mark would promise more. Under `#![total]` the function says `#[partial]`, which only cancels that. A crate with `#![never_panics]` can't have one. `limited_to` and a spec that names the other clauses, both below, are the exceptions to all three. So is a closure's spec, which replaces its crate's mark.

A caller can use each triple that is a conjunct of the spec. With several, it picks one by the ghost argument `triple`. Any other conjunct, such as `terminates run`, is proved by hand, and no caller can use it yet. `tests/programs/triples` is an example.

## Naming the other clauses

A spec of one triple may name the function's other clauses. This one says just what `#[total]` does. The form is provisional, and `tests/programs/triples/marks` is an example.

```rattle
fn half(number: u8) -> u8
    requires { 0 < number }
    ensures { result < number }
    spec {
        λ run. total_if (λ call _. bounds-end call) (λ call _. panics_only_if (bounds-panic call))
            requires run ensures
    }
```

| Name | Means |
|---|---|
| `requires`, `ensures` | All its clauses of that kind, or `⊤` if it has none. On an impl's method they are its trait's. |
| `bounds-end call` | Every method of its bounds ends |
| `bounds-panic call` | Some method of its bounds may panic |

- It has to be just `λ run.` and one `partial`, `total` or `total_if` that ends in `requires run ensures`. Anywhere else, those two names can't change what it says. It can't hold a comment or a tab, and no import may bring either name.
- Any other spec that mentions `requires` and ends in `ensures` is taken for this form, and refused. Put its last λ in parentheses, so that it doesn't end in that word.
- It replaces the crate's `#![total]` or `#![never_panics]`. Ghost parameters and starred and IO clauses still apply.
- It is refused beside the function's own mark, `total_if`, `panics_only_if` or another `spec`. Nor can it go on an unconfined `main`, an `async fn`, a closure, a trait's method, or a function with no Rattle body. On `main` or an impl of a generic method, it has to be one that a mark stands for, and `main`'s can't cancel `#![never_panics]`. Unlike a mark, one on `main` confines a crate in the dialect, as any clause there does.
- A condition is at the logic's level, so a small one needs `Lift`, as in `total_if (λ _ n. Lift (0 < n))`. `AreAlive` and `MayLockAtExit` need a `total_if` clause instead.
- `specs/Allows.antt` still applies. Where that limits the function, the spec's limit has to be `any_effects` or a `panics_only_if`.
- Only the three marks' own specs give the same goals as the marks. Any other may have goals that the matching `total_if`, `panics_only_if` or `limited_to` wouldn't.

## What a call may do

A triple's first argument says, of its arguments, when the call may do each operation. That covers its callees and the threads that it starts, whatever a static or a callback holds. `tests/programs/allowing` is an example.

```rattle
fn parse(byte: u8) -> u8
    spec { λ run. partial (λ _ _. all_but system_calls) (λ _ _. ⊤) run (λ _ _ _. ⊤) }
```

A function that has other clauses states its limit beside them. This form is provisional.

```rattle
fn len(&self) -> usize
    ensures { result ≡ length self.now }
    spec { λ run. limited_to (λ _ _. no_effects) this-clauses run }
```

`this-clauses` is what its other clauses and its crate's mark say. The spec has to be exactly this form, and AnTT checks that reading. A limit only adds to them, so in a crate that never panics, `all_but system_calls` allows no panic. Under `#![total]` its callers get no new goal, unless it writes a `total_if` or a `panics_only_if`, or has ghost parameters.

It may stand beside ghost parameters and starred clauses, and on an impl's method whose trait has those. Outside a trait's impl it may also stand beside IO clauses and `panics_only_if`. It is refused with the function's own `#[total]` or `#[never_panics]`, or rows. Nor can it go on a trait's method, an impl of a generic one, an `async fn` or a closure. `library/arena/tests/quiet` is an example.

- Panics, system calls, spawns, waits, wakes, mapping, remapping and unmapping pages, and the heap's abort can be banned. `logic/generated/src/Prelude/Allowed.antt` has the words. `panics_only_if K` allows everything else, unlike `only_if K panics`. A panic prints its text even under a ban on system calls. No limit bans a write to memory, or an atomic.
- In such a function, each call has the goal `-allowed`, that the callee does no more, unless that is `limited_to` no effects. Plain clauses and marks limit only panics.
- A bound's method does what its member `m-allows` says, so generic code can promise to do no more than its bounds. An impl's method gives that member by a spec of one triple, whose other two conditions have to compute to its trait's. It can't if the method is generic or its trait gives it a spec, and with starred clauses it needs `limited_to`.
- A foreign function's limit is assumed, for what it calls back too. It can't have `spec rows`.
- It is part of the crate's theorem. Only `main`'s is also in the program's, for system calls, panics and the heap's abort (`tests/programs/allowing/logs`). For any other function, nothing is proved of a thread that was already running, or of a new one after the call returns.

## A module's limit

A crate's `specs/Allows.antt` limits many functions at once. No other file or folder of `specs/` or `proofs/` may be named `Allows`. `specs/Lib.antt` needs `pub mod Allows`. This form is provisional.

```
from Prim.Native.String use String
from RattleDescriptions.Mode use Allowance, no_more, unrestricted
from std.List use List, [], ◌∷◌

abbrev pub allowances {𝓁} : List (String × Allowance {𝓁})
allowances = [
  ("", no_more),
  ("cell", unrestricted),
]
```

A function then does only what its bounds' methods do, at any arguments, and what the longest path that it is in allows. Its clauses and marks still say when it panics. `tests/programs/allowing/listed` is an example.

| Allowance | Adds |
|---|---|
| `no_more` | Nothing |
| `heap_aborts` | The heap's abort |
| `fallible_allocations` | Mapping, remapping and unmapping pages, waits and wakes |
| `allocations` | Both of those |
| `calls_named [ "openat", "close" ]` | `allocations`, and those rows of Linux's table, with any operands |
| `unrestricted`, or no entry | Anything. Such a line needs no function in its path, so it can free the tests. |

- A call has no new goal if its callee, and every method of every impl that it is given, has an allowance that is no larger. Otherwise it has the goal `-effects`. A call through a pointer or a `dyn`, or in a function with `limited_to`, has `-allowed`.
- The dialect's checked operators count as doing anything when they fail.
- A callee whose own limit is just `call_named` or `call_on` needs that name in the caller's list.
- A trait's generic method does what its impl's allowance and its own bounds do. Through a bound, it may do anything if no mark counts it.
- A closure has its function's or its constant's allowance, unless it has a spec or is a function's path. An inherited default has the least that includes the default's and those that it rests on, with all their calls. Its impl's entry doesn't count.
- The table passes over `main`, and any function that is foreign or `async`, or has an IO contract (even beside plain clauses), only rows, or a whole `spec` of its own or its trait's. It also passes over a generic default body with no mark, a closure in a static, the methods of a `dyn`, and an `async` block. So a limited function may return a block, but can't poll or drop it.
- Each path with a limit needs a function in it, and a type's own path can't have a limit, unless a function has that path too.
- Impls with one name differ by a count, as `impl-Name` and `impl-Name-2` do. If a line limits one of them, another that may do more needs a line of its own.
- A default body with an allowance can use only its trait's required methods and earlier defaults, as a total one can.
- A guard's `drop` has its allowance where it pays no debt. A leveled lock's triples state their own limits.
- A function marked `defines` has the limit that its declaration's crate gives it. Its own crate's table has to give it as much, even if it does IO, unless the declaration is in `global` or is limited to `no_effects`.
- No limit covers the destructor of a thread local that the call uses, which runs when its thread ends.
- Paths are as in a contract's name, with `::`. So a type's own methods are under `vec::impl-Vec-T-A`, and `vec::Vec` has only its derived ones. To limit those, name their impl, as in `vec::Vec::impl-Drop`. A function shares its path with a module, a type or a trait of its name, so a line is for both.

## The spec that each word means

| Written | Means |
|---|---|
| Nothing | `partial any_effects ⊤ run ⊤` |
| `requires { P }` and `ensures { Q }` | `partial any_effects P run Q` |
| With `panics_only_if { K }` | `partial (panics_only_if K) P run Q` |
| With `total_if { T }` | `total_if T (panics_only_if K) P run Q` |
| `#[never_panics]` | `K` is that some method of a bound may panic, so `⊥` with no bounds |
| `#[total]` | That, and `T` is that every method of its bounds ends, so `⊤` with no bounds |
| `ghost x: { X }` | `(x : X) → ..` around the whole spec |
| `requires* { A }` and `ensures* { B }` | The same triples, of `owning A B run` |
| `requires io`, `always io` and `ensures io` | Starred clauses that own the log of system calls. Beside any of them, a missing one is `⊤`, though `main` has to write its `always io`. Unlike other starred clauses, `ensures io` can name a `&mut`'s `.new`, which is its last value |

A spec in the form of the last three rows isn't read as a triple, so callers need those words.

`descriptions` turns a function's marks, with its crate's, into one of these specs, and reads that as it does a written one. Here the function has one parameter, and `P` is `λ call _. panics_only_if (bounds-panic call)`.

| Its own mark, or its crate's | After `λ run.` |
|---|---|
| Neither of these, as when `#[partial]` cancels `#![total]` | `partial (λ _ _. any_effects) requires run ensures` |
| `#[never_panics]` | `partial P requires run ensures` |
| `#[total]` | `total_if (λ call _. bounds-end call) P requires run ensures` |

The compiler still reads the mark itself to skip goals, and for `main`'s claim, a closure, a generic method, a default body, an `asm fn`, an `extern` function and a derived drop. `total_if`, `panics_only_if`, `limited_to` and `#[unconfined]` aren't desugared.

A crate's `#![total]` or `#![never_panics]` is only a default. `#![total(derives)]` is `#![total]` for all but the functions whose bodies are written, by an author or by an author's macro. A function's `total_if` replaces what it says of ending, and `panics_only_if` what it says of panics. Beside `#[partial]` and `#[never_panics]`, a `total_if` leaves that mark as it is, so a caller has no goal about panics. An `unsafe fn` with only `spec rows` has no other triple, so the default binds each row that it gives to a caller who asks for that. There needn't be one. A mark on the function itself is never replaced.

Those two clauses can name what they replace. In a `total_if`, `bounds-end` says that every method of the function's bounds ends. In a `panics_only_if`, `bounds-panic` says that one may panic, as in `panics_only_if { (n ≡ 0) ⊎ bounds-panic }`. An `async fn` and a closure have neither word, and a `spec` has them only if it names the other clauses.

A derived drop or clone is `#[total]` in any crate, if each function that it calls is, and its type isn't recursive, has no `dyn` and isn't marked `#[partial]`. A derived `Debug` is too, whatever its type's mark, which only cancels the crate's, if every method of the impls that it passes on is total, their supertraits' and associated types' included. So a private field can change what a public type's drop promises. A recursive type's derived drop can still be total: mark the type or its crate, and give its size as `NAME-impl-Drop-drop-size` in `Invariants.antt`, as `tests/programs/separate/c` does.

A starred clause doesn't know any `&mut`'s last value. So it has only `x-model` and `x-mir` for a value whose type has a lifetime, other than that of a `&T` or a `&[T]`. Any other `new` that it reaches, as through a ghost member, is an unknown constant and not the last value.

A path like `x.new` from a parameter is refused in a starred clause other than `ensures io`, a `requires`, an `always io`, a `total_if`, a `panics_only_if` and a `spec` that names the other clauses. That is a check of the text, for slips. It doesn't cover any other `spec`, a closure, a ghost field or a function from `specs/`. It also misses a `&pin mut`, and the rest of a line after any `--`, even one in a string.

## A thread's account

`partial` and `total` leave a thread's debts and its share as they were. A spec that reads or changes them uses other triples, and can't mix the two sorts, even under a quantifier.

| Triple | What it says |
|---|---|
| `partial_triple A P run Q`, `total_triple A P run Q` | `P` and `Q` bind the account first, and `Q` binds the new one last. `A` skips its place with `_`. |
| `acquiring A debt T run Q` | It returns owing `debt result`, and is total if `T`. |
| `releasing A debt run` | It pays `debt _ x ..` if its thread owes that, and is total. |

The last two are defined by the first two, in `Acquiring.antt` and `Locks.antt` of `logic/generated/src/Prelude`. They take no precondition of their own. `../proof-terms/README.md` says which changes a generated proof follows.

A `Drop` impl's `drop` may be `releasing`. A bound can't hold that triple, so it also keeps the plain contract that its marks give it, which pays no debt. The spec's goal is then `f-releasing`, which is proved by hand.

## Derived drops

The drop of an `Option`, a `Result`, a pair or a triple ends and panics just as that of what it holds does. So dropping an `Ok` asks nothing of the error's drop.

Another derived drop goes by its fields (`src/data/drops.rt`), unless its type is recursive, has a model or an `impl Owns`, or has a bound whose trait has a bound on a `type Of<X>`.

- **If a field's drop has conditions that name `self`,** they become the owner's, in place of the crate's mark. A mark on the type itself still has to hold.
- **If a field is generic,** the drop ends if either its mark or its fields say so, and may panic only if both do.
- **Its `dropped`** is the product of its generic fields' and its `&mut` fields'. It leaves out a `&'static mut` and a `&mut` inside a field that isn't generic, and says nothing if the impl has a `Copy` bound. If a generic field's drop leads back to this one, as through an `Id<Node<T>>`, it leaves out that field, and may leave out the others too.
- **If the type has an invariant,** which may make up for its fields' conditions, the drop ends and panics by its marks alone. It still has that `dropped`, unless it has a type parameter or a `pin` field, where proving that could ask something of the author.

A clause that cites one of these trusts `src/data/drops/claims.rt`, and a private field can change them.

## Words that aren't a spec

| Word | Why |
|---|---|
| `spec rows` | Its rows needn't own what the signature does, and a run always starts with that. |
| `canceled`, and an `async fn`'s `ensures` | They are about the future's methods, and not the call's run. |
| `#[unconfined]` | It is part of the signature. |
| `spec defaults` | It is a lemma about the other clauses. |

An `async fn` can't have a `spec` yet.

On `main` or a closure, a spec is exactly one `partial` or `total`. There and on a trait's method, a triple is refused if it has an operator around it, or an argument that isn't a λ or the run. Its conditions stay at their own levels, with no `Lift`, and each one's first binder stands for nothing. `main`'s requires `⊤`, allows `any_effects` or `panics_only_if ⊥`, and does no IO. `main` may have `limited_to` instead, even if it is unconfined. A closure's sees what it captures but not `after`, and the closure isn't `Unconditional`. One whose ending depends on `this-call` needs `total_if`.

An `FnOnce` closure's spec may instead be one `total_triple`, whose conditions bind the account first. Then it meets only a bound with `OnAccount`, whose function sees the triple as `F-FnOnce-call_once-rule`.

## A trait's methods

A method's clauses are its trait's, and an impl adds only when it ends and what it does. Its result's type is also the trait's, even if the impl writes `&'static str` for `&str`.

- **Starred clauses** may cite the trait's ghost members, which may be formulas. So each impl says what it owns, as in `tests/programs/allocator`. A member sees only values, so it can't cite `T-name`. An impl has to declare the method's lifetimes as its trait does. If its `Self` holds a `&mut`, that one's `new` in `self.now` is an unknown constant.
- **A `spec`** has to be a product of triples. It also says when every impl ends and what it does, so an impl's method may have no clause or mark, and the members `m-total_if` and `m-allows` mean nothing. A default method's triples can't be total, and nothing can recurse through a total one.
- **An `unsafe trait`'s ghost members** become part of any type that it bounds, so that type's `impl Owns` may cite them, as `Box` does. Each has to be a `Name`, a `Model` or a `Model → Model`. Its bound also says that `Self` outlives the call. Such a type can't yet be in that trait's own methods or an `async fn`, nor in a field at any witness but its owner's bound. A `Box<T, Global>` may still be in an `async fn` or in any field. Two bounds that each give the witness make two types.
- **`#[unconfined]`** belongs on the impl's method that needs it. Whoever names that impl is then unconfined, and generic code needn't be. A method that an impl derives or inherits is unconfined if it names such a function or impl, or if the mark follows the derive. A private field may be the reason.
- **A default body** is proved for any ghost members, so every impl may inherit it. The exception is a member with a default, if one of the method's `ensures` just applies it, as in `gives self.now result`, or is an equation between applications that has it, and no other clause or member's type mentions it. The body is then proved at that default, and an impl that gives the member has to write the method.
- **A default body may be `#[total]` or `#[never_panics]`.** It then assumes only the trait's required methods and the defaults before it, so it can't call a later one, or pass its bound on `Self` to another function. An impl that inherits it gets the marks that those methods, and its supertraits' methods, all have. If a total one has a `panics_only_if`, it still ends, but may panic. Those methods can't then call it in total code; write it in the impl for that.
- **IO clauses and triples that bind the account** are refused. A type that owns the log does IO through plain clauses.

A library trait that is marked `#[default_in_dyn]` has its default members in every `dyn` and in a generic member's own bounds, as `Drop`, `Deref`, `DerefMut` and `RangeBounds` do. So a `dyn Deref` says nothing of what it gives. That attribute is provisional. A `dyn Future` has the default members too, and so a proof can't call its `finish`. So has a `dyn fmt::Write`, but whoever calls a generic member still picks those of its own bound on that trait. If that `dyn` lists nothing else but `Drop`, `Send` and `Sync`, `write_fmt` runs on the pointer, so it counts as one that can't be opened. Only then can it hide a writer that borrows. No proof covers an upcast to it that sheds another marker, as from `dyn Write + Unpin`, or outside the dialect one from it to only markers.

The default members of `Future` say nothing of its output, so a call through a `dyn Future` has clauses that see only that type's name. What such a `dyn` promises once it is opened still sees the values.

Any `dyn` has the default members of its supertraits, and of the bounds on an associated type that it leaves open. One in a field or a trait's method has its own trait's too. So it stands only for impls that keep those defaults.

A `dyn`'s contract is part of its type's name, which can hold only a formula that binds no name (`logic/ownership/src/Formula/Carrying.antt`). So through a `dyn`, a starred clause `F` loses any part that binds one, such as `core`'s `value_in`. That part is false in a `requires*`, so the method can't be called, and gives nothing in an `ensures*`. A coercion has the goal `IsCarried F`, that nothing is lost. A caller needs that too, to pass on a ghost member's formula. In such a clause, `Self-name` is a placeholder that has no lifetime and that nobody can own. So a `dyn` of `core`'s `Allocator` needs a `'static` heap, which an arena lacks.

A method with ghost parameters or several triples keeps them, but such a `dyn` is made and called only by hand. It can't be called under a `for<'a>`, or through an opened `dyn`.

If a method is `final`, takes `self` by value or names `Self` elsewhere, that name also has each bound as a generic function would assume it (`src/code/hiding.rt`). Clauses see such a value as they see the `dyn`'s, by its model. A clone's model may differ from its original's, so nothing relates a ghost member's values at the two.

## Bounds

A clause calls the members of `T: Shape` `T-Shape`. Several bounds or associated types may want one name, such as two traits called `Shape`, or one at two sets of arguments. It goes to the bound that the item's own header writes, if there is just one, and otherwise to none. In a trait `Shape`, `Self-Shape` is always the trait itself. The others are `T-Shape-2` and so on, with the header's first. Two routes to a bound that share its members count as one. A trait that is imported under another name still goes by its own. A struct that has a type parameter's name is `type-T`. The members of `dyn`s are `dyn-Shape`, `dyn-Shape-2` and so on, in the header's order. Those names are refused if a supertrait would take one ahead of another bound. Two `dyn Shape`s share `dyn-Shape`, so they agree on each member that takes no `Self`.

It may pass `T-Shape` whole to a spec, whose parameter has the type `Shape-Members` from the trait's crate's `contracts`, with any module in front, as in `clone-Clone-Members`. std's `specs/Concurrency/Future.antt` does. A crate's own specs come before its traits, so they have to take those traits' members one at a time. So does any spec, for a trait with a bound on a `type Of<T>`.

Where two bounds lead to one trait that has ghost members or clauses, as both of `T: Hash + Eq` lead to `PartialEq`, they have one record of its members, under the first's name. A caller shows that both witnesses' methods meet it. These keep a record each:

- `Drop` and `Clone`, since a `Copy` type has two impls of them, unless they are below a trait that is shared.
- A bound on a parameter of a trait that has neither ghost members nor clauses, unless its bounds lead to a trait that has those and needs that bound too.
- A method's own bound, and one of its trait or of that trait's impl.
- A bound that a generic associated type declares, if that takes types, and one in a `where`.
- Routes whose associated types aren't known to be the same.

So a call has no proof if it meets two shared bounds with one of each. The failure is reported as a compiler bug if both routes reach one impl, at two witnesses of a trait that isn't shared. AnTT also refuses a bound whose written arguments make two bounds of the trait's generic method the same, but not an impl at those arguments. Don't rely on that refusal: it can miss such a bound, for example in a returned closure's theorem, or if the bounds name a type with a level, or one that keeps a bound's witness, such as `Box` or a type with `#[keyed_by]`.

An impl can be the first route. Under `trait Finds<K: Ord>`, the `u8: Ord` that `Q: Finds<u8>` assumes has the members of `u8`'s unnamed impl, and no name in a clause. So a call at a named impl has no proof. An earlier route, such as a `where u8: Ord` before that bound, keeps its record as `type-Ord`, since only a parameter, an associated type, a struct or an enum gives a bound its name.

That applies where the impl has no generics, and its types have no function pointer, `dyn` or ghost parameter. It doesn't apply inside a trait, or to the own bounds of a trait impl's method. Otherwise the bound keeps its record, and calling an `f<K: Ord, Q: Finds<K>>` needs a `where`, such as `where Vec<u8>: Ord`.

An associated type that a `for<'a>` bound leaves open is a function of `'a`, as a generic one is. A closure may take, return or capture one. Another bound can't name it at one of the item's own lifetimes, as `where <P as Parse<'b>>::Out: Copy` does. Write that bound with `for<'a>`. One form isn't refused, and is misstated: if a `for<..>` binds one of the type's lifetimes, as in `S: for<'a> Sink<<P as Parse<'a, 'b>>::Out>`, then `'b` is read as `'static`. A caller at another `'b` gets "compiler bug". So may a body, if that `for<..>` also binds a lifetime that the type doesn't take. AnTT refuses an impl that meets its associated type's `Fn` bound with a pointer like `fn(&u8) -> &u8`.

In `trait Part<K: Kit>`, if `Kit`'s own bounds lead back to `Part`, contracts assume nothing of that `K: Kit`. So `Part`'s methods can't name `K`'s associated types or call its methods, though any item with its own `K: Kit` can. Any other cycle, such as `trait List { type Rest: List; }`, is refused. So is an impl of `Kit` whose `Part` comes from an impl for every `K: Kit`. If an impl's `Rest` keeps growing, the theorem step may run on with no message instead.

A crate gets no theorem if a supertrait has a concrete argument whose bound has an associated type, as in `trait Sub: Parser<It>` under `trait Parser<I: Iterator>`. Give `Sub` that parameter too.

A contract doesn't assume a `Copy`, `Sync` or `Unpin` bound that is for all lifetimes, such as `for<'a> Pair<'a, T>: Copy`, unless it is on an associated type that takes only that lifetime, as `for<'a> T::Item<'a>: Copy` is. So a caller shows nothing for it, and the body can't rely on it.

## What a `dyn`'s trait may mention

Traits may mention each other's `dyn`s, or their own, if they have no clauses, ghost members, associated types or const parameters, and each such `dyn` has just the trait's own parameters, in order (`src/code/groups.rt`).

A bound on one of a trait's parameters may have associated types, as in `Parser<I: Iterator>`, if no method's signature reads that bound. A ghost member's type then can't name `I-Item`, since it would see the `dyn`'s own values.

A `dyn` promises nothing of a method whose types keep one of the witnesses that it hides, as a `View<Self>` that holds an associated type does. Its other methods are as usual.

## Lifetimes

A contract assumes each `'b: 'a` and `T: 'a` that its signature or its impl's header implies, as well as those that are written. So does a bound or a `dyn` such as `Fn(&mut Reader<'_, '_>)`, of the lifetimes that each call picks. The exceptions are a `'b: 'a` on a lifetime that a drop ignores, and one from a `&'a X<'b>` if each call of a closure picks only `'a`. The closure assumes that one when its body needs it, unless it is returned. One in a `let` also assumes it if its annotation elides both lifetimes and has the reference inside another type. An `async fn` assumes nothing from `Reader<'b>: 'a` or `&'static [&'b str]`, and no plain function does from `Reader<'b>: 'static` or its impl's `Reader<'b>: 'a`, so write the bound on `'b`. Of a method's own lifetimes, it assumes only what its trait's signature implies, and nothing if that is `async` or a bound names the longer one. An impl whose header implies a `'b: 'a` can't meet a bound that is for all of `'a`. A closure also assumes the bounds of each closure that its header mentions. In its result, it assumes what a future, an `impl Trait`, a `*mut`'s target or a named type's invariant argument implies, but not what a `&mut`'s target does. Its result implies a `T: 'a` unless the rest of its header does. A `T: 'a` says that `T`'s lifetime outlives `'a`, and its bounds hold throughout that (`src/scope/outlives.rt`). An associated type that a bound leaves open outlives whatever all of that bound's arguments do. If those have several lifetimes, a contract says so only of a type that its signature or a bound's method borrows.

The bounds of a `type Edges<'a>` hold while `'a` and the trait's `Self` last. They hold only for the call if the trait's arguments, `Self` included, have several type parameters or lifetimes that may end.

With a `where Self: 'a`, or the same for another of the trait's parameters, they are asked only at the lifetimes that this allows. A `G::Edges<'a>` in a header then implies `G: 'a`, as a `&'a G` does. Neither applies to a trait whose generic associated types have no bound but `Drop` and markers, or that has a method which takes a closure over one.

A method that returns a borrow of a `G::Guard<'a>`, through that type's bound, assumes that `'a` outlives the borrow.

A bound of a `type Part<'a>` can't fix another such type for all lifetimes if it names `'a` there, as `dyn for<'b> Lend<Item<'b> = (&'a u8, &'b u8)>` does. What relies on that bound has no proof.

A bound has a method that says `where Self: 'static` only if the header gives that of its type, and a `dyn` never has it. For a method's own bound, its trait has to write that. A caller's mark still counts the method. The exception is one that a `dyn` calls without being opened, which every bound has, so only a `'static` type can meet its trait. If the trait has a lifetime parameter, and such a method names that or an associated type, an impl can't inherit its default, so write the method in the impl.

A `drop` that at most drops its `T`, as a derived one over a `Vec<T>` does, assumes no method of `T`'s bounds but `drop`. The lifetimes in `T` may have ended by then.

## Total function pointers

A pointer's type says whether its code ends. For a parameter `step` that is `step-fn-is_total`, which a total call through it has to show is `true`. `#[total]` doesn't assume it, so the function says so in `requires` or `total_if`. `tests/programs/steps` is an example.

A function's own pointers of one type are total if it may be total itself, its `Invariants.antt` picks their contract, it calls one or a callee's clause names such a flag, and each is to a `#[total]` function with no bounds, `total_if`, `panics_only_if` or `spec`, outside its cycle, whose thread locals are known to be alive. Such a function can't also return one, or store it in a field that is declared as a pointer, since those are partial. Every pointer of one type in a header shares the flag, even one behind a reference. If two parameters have that type, neither names it. Write `the-fn-is_total` for the header's first type of pointer, and `the-fn-2-is_total` for its second.

## Total calls through a `dyn`

A `dyn`'s value says whether its code ends, so it may be stored or returned. A total call needs `CallsEnd this-call x`, and one that mustn't panic needs `CallsNeverPanic x`, which that implies. If the method's spec limits panics, that serves too, as in `tests/programs/triples/reports`. A box's drop has `DropEnds` and `DropNeverPanics`. `tests/programs/steps/gauges` is an example.

A total function's coercion gives them, if the traits have no clauses and the hidden type's methods always end and never panic. Those methods' bounds have to be met by impls, and not by the function's own bounds, and can't have generic methods. So the drop of a type that holds a `dyn` isn't promised. Nothing is promised in an `async fn` or under a lock. A call needs alive every thread local that was at the coercion, so a thread local's destructor can call only a `dyn` that it made. `CallsEnd` and `CallsNeverPanic` each cover, all at once, the methods that borrow `self` and aren't generic. They don't cover a method that takes `self` by value. Nothing is known of the value after a call that takes `&mut self`.

## A trait's generic members

- A generic method's clauses may name its own bounds' ghost members, as in `H-Hasher.write`. Those have to be data or laws, since a bound can't quantify over a predicate. So `Future` can't be such a bound yet, unless the method is a `final fn`, which is stated as a plain function is. `Drop` and the closure traits keep their defaults there, so a closure that it calls has to be `Unconditional`.
- An impl may mark it `#[total]` or `#[never_panics]`, unless the trait is unsafe. That means what it does on any function. A mark on a caller counts it among the bound's methods. It can't have a clause about either. Its default body may have a mark too; if it has none, a call through a bound may run forever or panic, and a caller's mark doesn't count the method.
- An own bound's trait may have generic methods too. It lacks any that lead back to this one, as `or` does in `fn or<P: Parser>`, so the body can't call those or pass that bound to a plain function. It gets the others with only their limits, so a call through a bound then may run forever or panic. If that trait keeps its default members, such a method's `ensures` has to be empty at those, or else a law `METHOD_weakens` takes the clause there, for one tuple of the values that it names.
- A bound like `for<'a> Sum<&'a T>` is asked at each `'a` if one of a generic method's own bounds names the trait's arguments or associated types, as it is if it leaves a type open. It can't be the own bound of a trait's method.
- A `for<'a>` bound's trait can't have a `for<'b>` bound of its own on those arguments. An example is `for<'a> Test<&'a str>`, with `trait Test<T>: Fn(&T)`. Write `Fn(&&str)`.
- A `dyn` promises nothing of a generic method, so no proof covers a call of one through it.
- The members of a bound on `type Of<T>` depend only on the AnTT type of `T`'s values, and on how they are read. That can't tell `u8` from `u16`. So a generic function's theorem covers only the impls whose members agree at such types, which is less than its source says. No other impl can be passed to it.
- A type that keeps a bound's witness may be an argument of `Of`. A path to its form at `'static` uses the same witness, and AnTT checks that. If the witness comes from a bound on another `Of<T>`, and has lifetimes, the function is refused.
- A `dyn` gives a bound on its trait's parameter or associated type, such as `type Item<'a>`, its default members, whatever the type. So a header can't have one if the trait's methods have clauses, or if the trait has a ghost member that lacks a default like `λ _. ⊤` or `λ _. None`, or whose type has the name of a bound, a supertrait or such a bound's associated type, after a dash. A `final` method's don't count, and then only a type with the default members can be in such a `dyn`.

## A returned `impl Trait`

The function is stated as if its header wrote the real type. So a clause or a caller's proof can depend on that type, and changing it changes the crate's contracts.

- **`result-Trait`** in an `ensures` is the members of the real impl, for each trait of the first `impl Trait`. It is refused if several have that name, supertraits included.
- **A closure in the real type** is stated with the headers, and has only its written clauses. Those can't name its function's ghost parameters, and its function pointers have the default contract.
- **No proof:** a trait's method that returns a generic `async fn`'s future at a type that borrows for the call; and a real type that takes another's associated type, if its lifetime comes only through a binding on an adapter or a closure, as `Map`'s `Item` does.
- **AnTT refuses two forms of `impl Future`.** One is a generic `async fn`'s future, if that has a dialect `Fn` bound or a bound whose trait has an `async` method. The other is an `async` block that captures the future of an `async fn` or of another block. For both, make that future inside a block, as in `async move { inner(f).await }`.

## A method that returns `impl Trait` or is `async`

- **With a body in its trait,** it is stated as any generic function is.
- **Without one,** its result is a generic associated type, and each impl gives its real type. If that has a future, every item that mentions the impl is stated for anything that the future may hide. So is each method of the impl, unless neither it nor its trait gives it a clause.
- **A trait's `async` method without a body** can't have a clause, and nor can any method that an impl makes `async`. An impl's marks, `total_if` and `panics_only_if` are about its future, as for any `async fn`, and a bound doesn't pass them on.
- **A `dyn` of such a trait** promises that the method returns some type, which has a `dyn Future`'s methods while the call's lifetimes last (`Awaited`, in the logic's `Generics/Hiding.antt`). It says nothing of the output.
- **Refused:** a `dyn` of such a trait, unless each result is a future that is `Drop`; a type or a trait that mentions an impl which gives one, or two such futures that use each other; a ghost parameter on any of its methods; and such a result with a type parameter of the method's, a level, an `Unconditional` bound, a generic associated type that takes a type, or a type that a `for<'a>` bound or such a type's own bound leaves open.

## Levels

The logic has one universe level. An item names it by binding a level parameter, as in `fn f<level l>() where l >= 1, logic l`. Only AnTT text inside that item, or inside a method of that block, can write `l`. Nothing passes the level to a spec unwritten, so a use that AnTT can't infer writes it, as in `specs.heap.taken {l} specs.bytes_at size align` or `ensures { Unit {0} }`. In a crate's own files, outside the logic and the library, each declaration that uses the level binds it, as `𝓁`. A spec that doesn't use the level doesn't take it, so a clause that cites it writes no level. An import is the same whether or not the module starts with `mod NAME {𝓁} where`. The exception is a proof by hand that imports the instance `the_declarations` or the ruleset `by_shape`, since nothing shows their level where they are used. Its file still starts with that line, and imports as in `from RattleOwnership.Setting {𝓁} use the_declarations`.

A plain clause or a ghost parameter can be in any universe up to that level. The contract lifts it. Generated goals show it as it is written, and so do the steps in core's `specs/Lemmas/Written.antt`. Other proofs by hand reach it with `.lower`. `main`'s claim has each of its clauses at its own level. A triple in a spec lifts its conditions too, and several triples have to agree on the level of each. A triple's limit, an impl's ghost members and the triple of an impl's method aren't lifted, so they use `Lift {0, l}` and `Unit {l}`.

An item may bind more levels, with no `logic`. Each is at most the logic's level, and `where n >= m + 1` bounds one by those before it. Levels come after the lifetimes and before the types. A path writes all of an item's own levels or none, each as a name, a number or a block such as `{ max(l, m) + 1 }`: `Fn<m>(u8)`, `fn<m>(u8)`, `x.g::<m, _>()`. One that is left out is the logic's level in a header, and is inferred in a body, as `_` is. A first `_` is a level only if every argument is written, and so is a first number if the item takes a constant. A type, a trait or an impl that names the logic's level has to write levels on each trait and type in its head that takes some. An impl names it by `logic l`, or by passing it to a trait that has a `logic`.

Levels never choose an impl, so two impls that differ only in levels overlap. A derived impl is for all of its type's levels, and has its trait at the logic's. A marker such as `Copy` holds at all levels, so its impl binds just the levels that the types in its head take, in their order, with no added bound. A type can contain itself only at its own levels. `main`, a foreign function and a trait's method can't bind a further level. A proof binds the levels by the names and in the order of the source, with no bound, as in `pub f {m 𝓁} : needs.f-needs {m, 𝓁}`.

A struct or an enum with further levels owns something else at each list of them, and has the same values at all. Its `impl Owns` or `impl Model` names those levels alike. A clause sees a ghost parameter at the level where it is written. The type's name can hold it only at the logic's level, so `definition` sees it lifted to that. The type's id in the logic depends on its levels, so a proof of a function that reaches it takes `{m-number : ℕ}` for each level `m`.

A bound belongs to a definition. A contract has the bound of its signature and of what that names, and a theorem also has those of the contracts that it uses. A proof needs to write none. Only what lists a crate's or a program's functions has the greatest of them all.

An item with more levels is proved once, for any levels. An AnTT definition can take levels, but no term can range over them, so a crate's theorem lists instances: the one at the logic's level, or else the lowest that the bounds allow, and those that the crate uses. The verdict adds those that other crates use. So a function can't call itself, directly or not, at a higher level each time.

## The order of fields

AnTT takes fields by position. So where a struct or a variant has several named fields, a header has to spell them in order, each with its own name or `_`. A model's function is one λ, like `λ low high. high - low`. It is named after its struct or variant, but is `make_Value`, `make_any` or `make_given` if that is called `Value`, `any` or `given`. A clause writes a variant as `types.Oblong width height`, after a `let` if the values have other names. The check goes by the last part of a name, and takes in a ring's `make` and `Expr::Empty`. It passes over a name that an import brings from another type, another crate or `specs/`, and over `specs.Name` if `specs/Lib.antt` declares a function of that name. So it does over `specs.module.Name`, if that file has a line `pub use Rattle.app.specs.Module as module` for the file that declares the function, even in a comment. A name that several constructors share has to suit each of them, but in a pattern, where the number of fields tells them apart. So otherwise write `types.Shape.Oblong` or `types.Node.make`, or import the type. No import in source, and no `pub from` line in `specs/`, may rename a constructor of several fields.

Nothing checks the order in a file of `specs/`, a closure's clause or a `prove!`, or for a variant of another crate, or one that `specs/` wraps in a definition or passes on to an import. So reread those after reordering a variant's fields.

An `impl Owns`, a row, and a starred clause's `x-mir` and `x-model` are about MIR's values, whose fields have no names, so reordering fields changes what they say. MIR has the public fields first. So a type with an `impl Model` must declare them first, and so must any of the crate's own types that those can see.

In a clause, `.N` on a tuple of 2 to 12 fields means what it does in code. A longer one has no `.N`, and its `fields` are nested pairs. Past 16 fields, the last of those is the 17th field if there are no more, and otherwise a tuple of all the later ones. A tuple of one is its content, so an item whose claims have a `.N` can't have one whose content may be a tuple. That isn't caught in a closure or a trait's argument, where `t.0` on `((u8, u8),)` is the first byte.

## Clones

`clone` ensures its impl's `is_clone`, which says nothing by default. A derive that just copies says that the clone is equal. Any other gives a pair (`src/data/clones.rt`), as in `tests/prover/clones`:

0. Each field's `is_clone`, by name. For an enum, the clone is also the same variant. This says nothing if the type is recursive or has a model.
1. That the clone is equal, given that each of those is equality. A field that is just copied needs no premise, and two with one impl share theirs. core's `specs/Traits/Clone.antt` has the lemmas.

That premise is false if the type is `Unseen`, or recurs through another of the crate's derives, or through any impl but those of `Box`, `Vec`, `Option`, arrays and pairs. It is also false if a field fits several impls, or its impl has a bound that leaves an associated type open. Nothing is then said of that field. Write the impl to say more.

With `K: ExactClone` beside `K: Clone`, a function assumes the law `K-Clone-exact`, that a clone equals its original (`src/traits/exact_clones.rt`). A caller passes on its own law, or computes one from its impl's member `exact`. A derive has that if each of its premises' impls does. Through a bound, a generic method with those two of its own has equality as `is_clone`.

A derived clone has its type's invariant as a goal. That has a default answer if each field whose name is in the invariant's text is just copied, which a generic type like `Option<u8>` isn't.

## Defaults

A derived `default` ensures each field's `is_default`, by name (`src/data/defaults.rt`), as in `tests/prover/clones/defaults`. A tuple's is a product. For an enum, it says that the value is the `#[default]` variant. For a struct that is recursive or has a model, it gives a value for each field, that the whole is made of those, and then what each field's impl says. Nothing is said of a field whose impl can't be found as above, or leads back to this one, nor of a type that is `Unseen`, or has an `impl Owns`, `given`, or a model and a private field. Write the impl to say more.

## Derived `Debug`

A derived `Debug` `shows` the variant's name and each field's text (`src/data/debugs.rt`), as in `tests/prover/derives/shown`. It says nothing of a variant if a field's impl says nothing, leads back to this one, or isn't the only one that fits, as when a named impl does too. It says nothing at all if the type is recursive, or has a model or an `impl Owns`. `specs/Impls.antt` may replace what it says.

## Members that an impl leaves out

An impl owes each ghost member that has no default and no line. The error names it, as in `impl-Ord-for-Job-total`, with the arguments that a generic impl's takes. It comes from `specs/Impls.antt` if that exports the name, and otherwise from `proofs/Impls.antt`. `tests/prover/owed` is an example.

- **A function goes in `specs/`, and a law in `proofs/`.** A proof's answer is put in an opaque definition, whose type is fixed without it. So whatever is proved holds for any answer of that type, and no proof picks what a contract means.
- **`specs/Impls.antt` may also replace a default,** as for an impl that another crate's macro writes, and a proof never can. A member there is refused if its impl is derived or has a line for it. Two impls whose names differ only by a count swap those names if they are reordered. A `Model`'s and an `Owns`'s members stay in the source.
- **Both files come before the contracts.** They can import `types`, `specs`, and `crate.declarations`, which has each `Trait-Members` and `X-Value`. Their author writes each type, and makes a function an `abbrev`.
- **Proofs import the first as `crate.impls`.** The second is `crate.impl_proofs`, which is only for its own files. Editing a function in the first rechecks the crates above. Editing the proof of a law, or of a lemma in `specs/`, doesn't, unless it adds an `unfolding` line to a public lemma or a module's first use of a native extension.

## Fields that take a part of a bound

If a field may use a part of a bound, as one of type `T::Item` does, the type takes each of that bound's associated types and witnesses as a further parameter (`src/scope/inner.rt`). So the values of `Peeking<S>` are `Peeking-Value S S-Item`. An associated type that takes one lifetime is such a parameter at each of the type's invariant lifetimes. A field can't give it another lifetime or use its bounds. Nor can it use any other generic associated type, a part of a `for<'a>` or of an `Fn` bound, or an inner bound by an `unsafe trait`.

A type's name also has what MIR passes for each bound that it declares. A generic associated type's bound has one witness for all lifetimes, so `Pairs<S::Items<'a>>` has no proof at an `S` whose `Items` wraps another parameter's. Leave the bound off the struct for that. An impl can't inherit a method that names such a type if one of those further parameters gets a lifetime from it, so it has to write that method.

In a header, the impl that meets the bound has to decide each lifetime in those parameters. It can't if a function pointer or a `dyn` binds the lifetime, as in `fn(Peeking<Iter<'_, u8>>)`. Nor can it if the lifetime comes through a raw pointer, or through one of the impl's own bounds by a supertrait or a `for<..>`.

## Fields and methods whose types have ghost parameters

A type with no `impl Owns` takes the ghost parameters of each type that its fields name, at any depth, and private fields count. So a function that mentions a struct with a `File` in it has `File-ghosts`, as if it mentioned `File`. That is refused if the field's type is generic, or if two such types have one name.

A trait takes those of the types in its methods' headers in the same way, and those of the traits that it mentions. So does any header that names that trait, and any type with its `dyn` in a field. The library's own traits take none. If that trait is private, another crate's function that mentions the type has no proof.

## Derived comparisons and hashes

A derived `PartialEq`, `Eq`, `PartialOrd`, `Ord` or `Hash` gets its ghost members, its laws and its method's proof from its fields' impls. core's `specs/Derive/Shapes.antt` says what a comparison returns.

A type with an `impl Model` has its fields read back from the model. By default a struct's model is taken for its one field, for a record with its fields' names, or for a tuple if they have none. A `PhantomData` doesn't count. For any other model, and for an enum, `specs/Lib.antt` has an `abbrev pub NAME-fields`, such as `m-Id-fields` for `m::Id`; see `tests/prover/derives/models`. If either reads the fields wrongly, the derived methods are left with goals. A model that forgets a field can't work, since a comparison's result has to depend only on the two models.

Write the impl instead in that case, or if the type is `Unseen`, is recursive with a model, a ghost field or written discriminants, has an `impl Owns`, or has a written impl of one of the trait's supertraits. The same goes for a field whose impl has a bound that leaves an associated type open, as `HashMap`'s does. A derive that would call a named impl leaves a goal, which is false unless that impl agrees with the unnamed one. An enum's proofs grow at least with the square of its variants.

## Invariants

A ghost field is a claim about the real fields of its struct or variant, and every value that proved code uses meets it. On a type with an `impl Model` it is still about the fields, so it can say what the value forgets. A function learns it when it uses a field, and it is hidden from other crates if the fields are. A type with an `impl Owns` can't have one.

It is a goal where a value is built, and after a field has been written or lent mutably. A join or a loop's head names only the whole value of an enum. So if that value differs there, its invariants are goals on each way in that has changed it.

A ghost field may cite the members of a bound that its type is keyed by, and of that bound's supertraits and its associated types' bounds, as `T-Ord.cmp` in `#[keyed_by(Ord)] struct Heap<T: Ord>`. A trait with no named impls can be a key too if it has an associated type, as `Future` does, or is unsafe and has ghost members. The type's name then keeps the invariant, and so does that of a generic type that holds it (`src/data/kept.rt`). Such a generic type can't be mutually recursive, or have a generic associated type in a field. It may recur as an argument instead, as in `struct Value<H>(Repr<H, Value<H>>)`. A bound that has one can't be cited, nor can one with an open associated type under `for<..>`. Adding a private one to a generic type changes its crate's interface. `tests/programs/keyed` has examples. The same goes for a type with ghost fields that holds another crate's type with a model, at generic arguments, as `VecDeque<T>`.

An `impl Owns` that has to name such a type says `ghost keeps_invariants = { true };`. Its `definition` then gets the last argument of `types.Heap-name` as `Heap-invariants`, for each such type in its fields, and as `Heap-invariants-2` for the second mention of a type with that name. See `tests/prover/kept`.

A model sees such members, and its type's const parameters, through one member of its own, `given`, which each variant's function takes after the fields. This form is provisional, and `tests/prover/given` is an example.

```rattle
ghost Value = { T };
ghost given: { ℕ → T } = { T-Unpack.meaning };
ghost Packed = { λ bits kind meaning. meaning bits };
```

The impl repeats the type's bounds, and no two of its bounds' traits may share a name. That type can't be part of a recursion, take levels or state `facts`, and a generic type can't hold it at its own parameters. For those, make the `Value` a function of the members, as in `tests/programs/keyed/wrapper`.

An `impl Model` or `impl Owns` applies to every instance of its type. A bound that the type lacks says nothing, and isn't refused.

Any other ghost field sees a type parameter's values as their underlying models, which may differ where the values don't. So if it mentions them, as `length items` does, its crate needs `X-is_parametric {𝓁} : X-is_parametric-goal {𝓁}` in `Invariants.antt`, which says that this makes no difference. `../proof-terms/tests/examples/invariants/generic` has examples. Unless the type has a model, each crate that uses it proves that again, as `CRATE-X-is_parametric`.

## A type's facts

An `impl Owns` or an `impl Model` may say what holds of every value, as `Vec` does:

```rattle
ghost facts = { λ items. 2 * length items < specs.vec.address_space target × specs.vec.All {0} items T-facts };
```

It sees `target`, and for each type parameter `T-facts`, which is what goals know of a `T` apart from invariants. The type's crate proves it once, as `X-facts-by_hand` (`logic/typing/src/Rules/StatedFacts.antt`), and that proof may assume only other crates' facts. A goal in any crate then has it as `x-facts`. No contract depends on it.

A type with further levels can't state facts. One with an `unsafe trait`'s bound gives them only if that impl takes no argument, as `Global`'s doesn't.

## Constants and statics

A scalar constant is its bits. If it is an integer, a `bool` or a `char`, a clause or a spec can name it by its path from the crate's root: `types.LIMIT`, `types.window-SIZE` or `types.impl-Window-ALL`. That is the number that the code has, so `usize::MAX` is the one for the build's target. A private constant is there only if the source names it or `specs/` does outside a comment, and editing it then reproves the crates above. If a variant has that name, the constant is `types.LIMIT-Constant`. Any other constant with a variant's name is refused, and so is one at the root with a struct's or an enum's, unless it follows that type and isn't a scalar. A struct in any module counts. This applies if the constant is public, or its crate may have a claim. Inside a module, `types.LIMIT` is still the root's. Two constants whose paths differ only by their impls' counts have no name. Nor has one of a trait's impl whose name another impl shares. An impl's name leaves out signs and punctuation, so `impl-W-1` may be for `W<-1>`.

A static of those types has such a name too, and so does a static or a constant that is an array of up to 10,000 of them, as a list. A constant array that has no loop and no call is built at each use, so it has a name only if a proof can compute its expression, as for a literal. These are there only if their own crate's source or `specs/` names them. A spec can also name any static's id, as in `types.alloc-LEDGER-id`, unless a type or a constant has that name there.

Any other constant is a total function, which ensures `result ≡ NAME-value`. That is the value that the compiler computed, and a static has one too. But a constant that holds an empty `Vec` runs its body at each use, and is a function with no clause. So is one that holds a cell other than a lone atomic, if it has no loop, calls only the library and other constants, and isn't just built from constants that keep their values. If it is private, its body is proved only if proved code uses it.

No description checks a `NAME-value`, so only a proof can name one, in `crate.contracts`. A crate's contracts have just the MIR of its public values. Each crate that uses one states it again, as in `crate-tables-SQUARES-value`, and the link checks that the two agree.

These have no value. A use of such a constant knows only its type's facts, and no other crate can borrow such a static, unless it holds a cell (`../proof-terms/README.md`). Its crate then proves that it can be borrowed, so `Invariants.antt` can't describe a public one. It describes any other static or thread local at its written type, which can't have ghost parameters. If that type has a `dyn` of two traits, such as `Box<dyn Weigh + Drop>`, wrap it in a struct and name the struct.

- In a crate that is built without `const_eval`, one that isn't just literals and holds another crate's type, such as a string or a tuple.
- One that is generic, has over 10,000 scalars, or has a function pointer or a `dyn` in its type.
- One that holds code, a raw pointer, a pointer to part of a static, or an `isize` from 2^31 up to 2^32.
- One that holds a value of a recursive type, of a type with an `impl Owns` and no `X-integers`, or of another crate's hidden or private type. Another crate's private field may hold no reference but a string.
- A constant that calls no function and has no loop, unless it is one expression that computes on every target. So it can't have a `let`, a branch, an index, a field of a type with a model, an `Unseen` value or a constant with no value. Nor can it make a `usize` by `<<`, `!` or a truncating cast, or an `isize` by those or any other operator on bits. Make that part a scalar constant of its own.

In an unconfined crate, a constant that names an unconfined function or points to a closure is unconfined too. A closure in a constant or a static ends and panics by its crate's marks.

## A trait's constants

Each is a member of its trait, as a ghost one with no default is. A function with `T: Bounded` names it as `T-Bounded.MAX`, and the trait's own clauses and ghost members name it as `MAX`. Reading `T::MAX` is a total call, which ensures that it returns that.

An impl's member is the value that the compiler computed, or the parameter that it forwards. Its crate proves that the static holds that value. A bound says that the witness's table leads to such a static.

- A constant whose type has a function pointer, a `dyn` or an associated type in it isn't a member. Proved code can't read it.
- A value has to be one that the section above allows, with at most 256 structs and arrays in it, no invariant but a string's, and no type with further levels. Otherwise its impl meets no bound, even one whose function doesn't read it.
- If the constant's type has one of the impl's lifetimes, the impl meets a bound only where that is `'static`.
- A `dyn` of such a trait is like one whose ghost members have no default.
- An unsafe trait with constants can't have ghost members, or be a generic method's bound.
- A constant can't have the name of one of its trait's parameters.
- In the dialect it is a method with no clause. So a clause can't name it, and a read through a bound may panic. Put the trait in a module with `#![dialect(Rattle)]` to have the member.

## Const parameters

A clause names one as it is written. It sees an `ℤ` for a signed one, a `Bool` for a `bool`, and a `ℕ` for any other. It can't name an `isize` one yet. A file of `proofs/` has just the bits, as `generics.N`, and `signed_parameter` or `bool_parameter` gives the value. A ghost member in `specs/Impls.antt` also gets just the bits, so `-5i8` is 251 there. Write `signed_parameter {0} i8 CAP`, from `RattleGenerated.Source`, since `pos CAP` would state a weaker contract.

## A `usize`'s width

Every contract and goal takes a `ThisTarget` as an instance, so a proof can't assume which it is. A function still assumes 64 bits if it has such a constant or atomic, or its crate has `#![targets("x86_64-linux")]`. Its whole crate's theorem then does too, as `core`'s does today. Statics' first values and MIR's types are checked for just the build's target. A proof or a spec that cites a contract or a goal starts with:

```
from RattleGenerated.Prelude use ThisTarget
mod NAME ⦃this_target : ThisTarget⦄ where
```

`NAME` is the last name of the module's path, which is usually the file's. It is `specs` or `proofs` in that folder's `Lib.antt`, `invariants` in `proofs/Invariants.antt`, `impls` in `specs/Impls.antt` and `impl_proofs` in `proofs/Impls.antt`.

The prelude's `usize_bits` is that target's width, 32 or 64, and a function's goals know `address_space target ≡ 2 ^ usize_bits`. Pass it to a spec as an argument. The default tactic doesn't relate it to `usize::MAX` or `usize::BITS`, which are the build's. The type of a ghost member or of a model's values can't name it, so a trait whose law needs the width has a member for it.

## Thread locals that are alive

A total call of a function needs each `ThreadLocal` alive that the function may reach. The compiler infers that list from what its MIR names, where an impl counts as all its methods, and adds it to the contract. So a body's edit can change a contract. A destructor starts with what its thread local `uses` alive, and a thread starts with everything.

A function whose `total_if` mentions `AreAlive`, as in `AreAlive [ types.POOL-stage ] this-call`, has no list in its contract. Each call in it that needs a thread local has the goal `NAME-alive`. Its callers get each one that the clause names as `types.NAME-stage` or `specs.NAME-stage`, and know that as `known.alive`. If it names none that way and doesn't say `AreAlive []`, they get what its body reaches.

A destructor may take a `Mutex` at level 0. For a higher one, `specs/Lib.antt` names the level `NAME-exit_level`, and the accessor's `total_if` is `MayLockAtExit specs.NAME-exit_level this-call`. Any other clause with `MayLockAtExit` has to answer the goal `exit_level`. Callers pass that on, up to the `spawn` or `join` that gives the thread its level. A macro can't write a clause in another crate, so the accessor is written out, as in `tests/programs/destructors/nested`.

For a thread local `POOL`, or a type that has `uses`, a crate's `types` has the number `POOL-stage`, which is hidden. A proof gets `BUFFER-uses-POOL` for each declared use, which has the whole path, as in `BUFFER-uses-app-memory-POOL`, unless that one is at this crate's root. So it knows only the declared order, unless it cites `POOL-staged.is`, which gives the number.

## `main`'s lock limit

`main`'s proof knows that `main-lock_limit ≤ this-call.lock_limit`. That number is 2^32, unless `specs/Lib.antt` has a `pub` item of exactly that name. Unless the program is unconfined, it also knows `specs.env.IsFixed this-call.ends`, as `known.environment_is_fixed`.

## Recursive types

A ring is the types that reach each other through their fields, or one type that reaches itself. Its values are one block of AnTT's data types, so a clause matches on them and a spec recurses over them. `tests/prover/derives/rings` shows both.

- A variant is a constructor of its fields in written order, and a struct's is `make`. A name that two members share goes by the type, as in `Expr::Empty`.
- A `Box` is its content. AnTT's data types can't recur inside a list, an option or a pair, so the block has a copy of each.

| A field | Its copy | The copy's constructors end in |
|---|---|---|
| `Vec<Node>` or `[Node; 2]` | `Node-list` | `-nil`, `-cons` |
| `Option<Box<Node>>` | `Node-option` | `-none`, `-some` |
| `(String, Json)`, in the variant `Json::Object` | `Json-Object-pair` | `-make` |

`Node-list-view` gives the list that a copy stands for, and `Node-list-back` is the way back. They take a level only if the type does. A variant's further pairs are `pair-2` and so on. If one member derives a comparison or `Hash`, they all have to.

A mention inside `PhantomData`, `NonNull` or a typed index like `Id<Node>` isn't recursion (`src/data/phantoms.rt`), unless the index has a bound, a model or a ghost field, or is another crate's and has private fields. A clause sees such an index as `types.Id ⊤`. If `Id`'s impl of a trait has a bound on its argument, `Node`'s derived impl can't cite it. So a clone or a default then says nothing of that field, and a `Debug` of that variant.

No member may have a model, and only a type that recurs just as a `Box` of itself may have a ghost field. Each member has to pass all its parameters on in order. The block has to be within `limits::MAX_RING_SIZE`, which about 70 enums of six variants reach, or about 30 if each also has two copies. A type that recurs in any other way, as through a map, a reference or another generic type, is `Unseen`. An `impl Model` can give it other values if each way round passes a type with one, and each generic type on the way is a `Box`, a `Vec`, an `Arc`, an `Rc`, a `BTreeMap`, an array, a pair or a type that holds its parameters only in those, like `Option` and `VecDeque`. If each of its variants has such a field, the impl also names one value, as `ghost any = { .. };`, which is what a model of no value reads as. A type that holds a parameter in another crate's such type, but for `Option`, has to be in the crate that recurs through it.

An `Unseen` value is all that the logic records of the program's value. A clause may name one and compare two, but goals don't relate it to its fields, so building one or writing a field gives a value of which nothing is known. Equal ones have equal fields. But two with equal fields may differ, so a derived clone isn't known to equal its original, unless it just copies. Such a type can't have a ghost field, though one that holds it can. `../proof-terms/tests/examples/trees/unseen` is an example.

## Cells and locks

A clause sees nothing inside a `Cell`, `RefCell`, `OnceCell`, `Mutex`, atomic or `rc::Weak`, so any two are equal, as are such fields of another type. A `sync::Weak` of a sized type is seen as an `Option` of its `Arc`'s value. It does see a lock's level. `ensures { result ≡ a }` holds of a function that takes two cells and returns `b`.

## Types and levels

A type in `types` takes no level, so a spec about it needn't bind one. The exceptions are a type with further levels, and one that holds such a type or a type whose `Value` names a level. Private fields count. Its id and variances, `T-head`, take no level either, unless it has further levels, or has parameters and its fields all show, so that its head computes `can_be_elastic`. `T-id` never takes one.

## A type that holds a modeled type

`types` comes before `specs/`, which an `impl Model` or an `impl Owns` may cite. So a type takes a parameter for the values of each such type of its own crate that its fields name, directly or through its crate's other plain types. Private fields and type arguments count. These come after its own type parameters, in the order of their paths.

With `enum Task { Visit(Tree), Done }` and a `Tree` whose value is `specs.Set`, a spec writes `types.Task Set`. A generic type's values are a function, such as `List`. Proofs and other crates can write `contracts.Task-Value`, which has these filled in.

## Hidden parts

Other crates are proved for any reader of a public type that has a model and a private field, and for any state of a future. Each is an instance, like `string-String-read-Hidden`. A goal or an `f-given` that mentions such a type takes it, and so must a definition that cites one of those, as in `count {𝓁} : ⦃strings : string-String-read-Hidden {𝓁}⦄ → count-given {𝓁, _}`. The error lists them all. Add only those, since an `f-given` that mentions just a type's values takes none, and then `f` can't either. Importing one takes a direct dependency on its crate. A type isn't hidden if it is `Copy`, has a written `Sync`, recurs through another type with a model, or holds a type with a lifetime, other than a `&T`.

A hidden reader is given its parameters' readers, so other crates can't tell that, say, a `Pile<T>`'s length doesn't depend on how a `T` is read. A `-settled` or an `is_parametric` goal may need that. So `specs/Lib.antt` may export `X-map_values`, which maps a function for each type parameter over a value. The crate then proves `X-read_maps-by_hand`: that reading is mapping those readers over the value with models in it. Other crates' proofs may cite that as `X-read_maps`, by taking `X-read_maps-Hidden`. A type with further levels has no such law. `../proof-terms/tests/examples/hiding/heights` is an example.

A hidden reader isn't given a call's `ends`. So an `impl Owns` whose `decode` reads them, and doesn't just pass them to `T-decode`, says `ghost reads_ends = { true };`. No type that holds it is then hidden, in any crate. An `impl Model` may say the same.

## A type and a variant with one name

A crate's `types` has its structs, its enums and all their variants. If a type at the crate's root shares its name with a variant, as in `enum Shape { Circle(Circle) }`, then `types.Circle` is the variant and `types.Circle-Type` is the type. If a module's constant or static has a variant's name, a type `E-Overload` has that constructor too. Then `types.E` is the variant only where AnTT expects its enum, so elsewhere write `types.Dir.E`.

## The prelude

Every clause has the names of `logic/generated/src/Prelude.antt`, such as `length` and `max`, except those that the source declares around it. Those are its item's parameters and fields, the parameters of its trait or of what it defines, the ghost members of each trait that it is in or names, and, in a body, any of that body's variables. Such a name means what the clause binds it to, or is an error. To use the prelude's item there, rename the other, or export the item from `specs/`.

A clause can't name the crate's own functions or types, so `max` and `Option` are the prelude's even if the crate defines them. Nor does a name count if it is a ghost field's, or a parameter that a trait has in a pattern or from a macro. A variable of dead code doesn't count, nor does a variable or a generic of an enclosing function, since no live code there can name it. AnTT's own names, such as `tt` and `Unit`, can't be withheld.

A variable or a field called `specs`, `types` or `contracts` hides that module from each clause that binds it. A field may be called `result`. So may a function's parameter, unless one of its clauses has `result` or a name like `result-model`. A ghost may have none of those names, and nothing that a clause binds may be called `tt`. In a function with a clause, a function pointer can't be called `the`, since its contract would be `the-fn`.

## Imports

A `ghost { .. };` holds one AnTT import, with a whole path. It serves all of the file, module, trait or impl that it is in. `tests/prover/imports` is an example.

```
ghost { from Rattle.app.specs.Sizes use IsSmall, limit as bound, ◌≈◌ };
ghost { use Rattle.core.specs.Traits.Cmp as cmp };

impl<level m, T> Pool<m, T> {
    ghost { from Rattle.app.specs.Heap {m + 1} T use Owns };
}
```

- **It names a crate's `specs` or `types`, or a library of the logic.** There is no glob or nested group. As in an AnTT file, the `specs` have to be the crate's own, a direct dependency's or the standard library's.
- **It can give its module levels and terms.** An item that it brings at given arguments shares its name with no other import.
  - They can name the prelude, `specs`, `types`, and what an earlier line or an outer scope imports. In them, `M-` is the facade's own name for the module. They can't call a tactic, and an imported instance fills none of their arguments.
  - In a trait or an impl they can also name its generics and `Self`, but for a signed or `bool` const parameter. Its members, and a bound's, such as `T-Ord`, aren't among those.
  - Nothing inside captures or hides such a name. Each binder of a generic has an identity, from `drafts/src/identities.rt`, and the terms see only those. So a clause that lacks the generic, such as an inner item's, can't use the import. A level goes by its name, which no inner item may declare again.
  - AnTT reads the terms at each clause that uses the import. So it doesn't check an unused one's. The checks of a header's text, such as that of the order of fields, take in the terms of each import around it. A foreign function with clauses can't be an axiom under such an import, since the verdict wouldn't print the terms.
- **It never changes what a name in scope means.** Importing over the prelude or another import is an error, unless it is the same item or both are constructors. So is an operator with such a name for a part, or with no new part. The names that [hide the prelude's](#the-prelude) hide an import too, and an item's name, such as a constant's, doesn't.
- **A library's first name, such as `Rattle`, keeps its meaning in a clause.** No import in source, and no module at the top of `specs/` or `proofs/`, may have it, and a field of a variable can't read as such a path. An AnTT file can still give it to its own child module or import.
- **A name, or an operator's part, is one word or only symbols,** so rename an item like `T-Shape`. A word may end in `?`. It can't be `result`, `self`, `Self` or `io`. A constructor keeps its declared name.
- **An imported `instance` fills an argument that a call in a clause leaves out.**
  - It can't be imported at arguments. Nor can it take a level, as all of a `mod NAME {𝓁} where` does, or an implicit argument other than `this_target`. Pass such a one, as in `Fits ⦃limit = of_list⦄ result`. Do the same for a record's field, and in a clause that is only a name. A call that leaves such a one out takes another imported instance, if one fits.
  - Beside such an import, a clause that leaves out any instance or calls a tactic can't begin with an implicit binder, like `{i : ℕ} →`.
- **It can't be in a function's body, and a macro can't write one.** A macro's text gets the imports around its call.

## `main`

A function `main` at a crate's root is stated as a program's, even in a library, so it can't have parameters.

In `main`'s clauses, `result` is the exit status, whatever type `main` returns. It is a number, so reading it as a `()`, an `ExitCode` or a `Result` is a type error.

In the dialect, a `main` that a macro writes is unconfined unless it has clauses about IO. So a limit on it needs `#[unconfined]` too.

Only `main`'s clauses have `this-call.inputs`. Any other function names the program's arguments as `env.arguments this-call.ends`, with `env` from std's specs, and its environment as `env.environment this-call.ends`. std's `src/env.rt` has examples.

## Closures

Calling an `F: FnMut(A)` needs `F-FnMut.pre`. With `F: Unconditional` too, that always holds, and callers may pass only a closure with no `requires`, or a reference to one. A written impl also serves if it keeps the default `pre`, or if its `pre` is just `F-FnMut.pre` for such an `F`, as a `Box`'s is. A `dyn FnMut(A) + Unconditional` is the same, except that its `post` promises nothing. With `where fn(A): Unconditional`, that type of function pointer has the default contract, which requires and promises nothing. That doesn't cover a pointer inside it, and is refused if the impl's header has the same type unmarked, or a parameter has it at other lifetimes.

A closure that stays in its function may have its `pre` and `post` read off its body, as `../derivation/README.md` says. Those aren't trusted, and a written clause is never changed (`src/closures/inferred.rt`).

A function that is passed by name is a closure with that function's contract (`src/closures/paths.rt`). Its `pre` and `post` are the function's `requires` and `ensures`, it ends and panics when the function does, and it is unconfined if the function is. Neither member sees `this-call`. So a `requires` that names it, or comes from a spec, has to hold at every call, and such an `ensures` holds at some. Write a closure that calls the function in these cases:

- It has ghost parameters, several triples, starred clauses, or only a contract about IO or locks. Each of those is refused.
- It has a `requires`, even one that always holds, and the bound is `Unconditional`.
- The bound's level is too low for one of its clauses, which AnTT refuses.
- It is a constructor, a built-in operation or a `dyn`'s method, and the caller needs to know its result.

If a closure gives a future, its `ensures` has that type's members, as in `result-Future.reaches`.

A closure's contracts assume the methods of only those bounds of its function that it uses, so it may outlive the others. It still can't outlive one whose trait lends from `&self`.

An `FnMut` with a written `ensures` also ensures `after.x ≡ x` for each capture that it only reads and that any of its clauses names, unless it mentions `after.x` itself. That comes last, and is called `keeps-x` among named clauses. The generator proves it, or else asks for `returns-keeps-x`, as after a statement that is proved by hand.

A closure's clause sees only what the closure captures, and a captured `s.part` is `s-part`. It can't name a ghost parameter if a variable has the same name. For a `w` that is captured by reference, `w.now` is `w` itself. That is refused if `w` has a field `now`, but not if only its model does. Without `move`, a `&mut` that the closure only reads through is captured as a `&`.

## Unsupported items

An item has no statement if proofs don't support its header, as with a struct that holds the lang item `maybe_uninit` and has no `impl Owns`. These then have none either:

- an item whose header names it;
- its trait or its trait's impl, if it is a member, and its own members and closures;
- its type, if it is an impl of `Owns`, `Model`, `Copy`, `Send`, `Sync` or `Unpin`.

Each is an error unless its module is listed as `unproved`, and no proved function may use one.

## Internal errors

It has no call that panics. But the functions that have AnTT read a `spec` or a description are allowed to, since that is foreign code, and so are those that call them. Where it relies on an earlier pass and has no proof of that yet, as for the number of a type's arguments, it tests the fact and gives an internal error (`Flaw`). So does a cited item with no summary. No caller that tries another way may hide these.
