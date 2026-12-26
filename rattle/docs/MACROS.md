# Contracts in macros

**This is provisional.** A macro's rules may write clauses, ghost members, ghost fields and marks such as `#[total]`.

```
macro_rules! counters {
    ($($name:ident: $integer:ty, $limit:literal;)*) => {$(
        pub fn $name(count: $integer) -> $integer
            requires { count < $limit }
            ensures { result ≡ count + 1 }
        {
            count + 1
        }
    )*};
}

counters! { next_small: u8, 255; next_large: u16, 65535; }
```

## What a `$name` means

AnTT parses the text as it is written, and each `$name` in it is a variable that a `let` binds around the term. So it has to be a whole name, with spaces around it, and can't be in a case's pattern. A binder of that name hides it. Its argument is one of these:

| Argument | Value |
|---|---|
| `255`, `0xff`, `0b11111111`, `0o377` | That `ℕ`, in binary, octal, decimal or hexadecimal. It can't have a sign or a suffix. |
| `true`, `false` | That `Bool` |
| `specs::Order::Less` | That public item of the crate's `specs/`, by its modules' own names |

An item with implicit arguments, or a constructor that shares its name, needs a definition of its own first. The text can't have a repetition. Its comments have to balance their brackets, and a `$name` in one counts as a use.

## What a macro can't do

- **Write a contract in another crate,** or if a macro wrote its definition. The source has to call it, or such a macro has to, outside any module that it writes. So each contract of a crate is in that crate's source.
- **Write one into a `.rs` file.**
- **Write one if it is passed an item,** such as a function or an impl. A derive may, unless a macro wrote its type.
- **Take one from its caller.** Arguments can't have a clause, ghost code, `#[total]` or `#[never_panics]`.
- **Put a mark together, or pass one on.** Its rule has to spell out `#[name]`. The exception is a `#[partial]` that starts its arguments.
- **Let its caller pick a clause's kind.**
- **Add a ghost member to its caller's impl.**
- **Write one in a body,** as on a closure or in a `prove!`.
- **Let its caller name a parameter** of a function with clauses. Only a proved build refuses that, with "beside a clause, each parameter must be a name or `_`". A parameter that the macro names itself has its plain name in the macro's clauses, and a proof sees it as `args.count!`. The name of a field, a type or a generic parameter means the same in AnTT text whoever wrote it, as it does in code.

## Reading the result

`rattle expand ROOT --crate-name NAME --output FILE` takes the options of the `interface` step. It writes each expansion, with the value of each `$name` after the text that has it.

## A derive's helper attributes

`#[macro_derive(attributes(error))]` on a macro names the attributes that its `derive()` rules read. They go on the type after the derive, or on its variants and fields, and mean nothing else. Their arguments have to parse as expressions. A derive also sees the docs of its type's variants and fields, as `#[doc = ".."]`. It sees the type's own doc only as a comment below the derive, in a file's own text. It sees no comment if a type outside a macro's rules has a ghost field, and no doc whose text is a macro's call. In a macro's rules, it also misses the comments of a type whose keyword is passed in, or whose header has braces.

## Modules with files

A macro may write a `mod name;`, if the call is in a `.rs` file. So is that module, and all below it. Its name and its `#[path]` have to come from the call's arguments, as the crate's own text has them, and the path stays in the folder of the crate's root. A macro's rules can have only a plain `mod name;`, for a call in the module whose file has those rules. It can't be inside a function, or a module that the macro writes. If a `mod $name;`, or one with a `#[path]`, brings a macro that hides another, a call beside it has to suit both.
