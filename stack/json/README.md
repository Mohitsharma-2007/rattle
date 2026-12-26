# json

JSON for the Rattle back end: a `Value`, `decode` and `encode`, with no I/O. Tracking: [#69](https://github.com/openrattleorg/rattle/issues/69).

```rust
let value = json::decode(r#"{"name": "rattle", "stars": 5}"#)?;
assert_eq!(value.get("name").and_then(|v| v.as_str()), Some("rattle"));
let text = json::encode(&value); // {"name":"rattle","stars":5}
```

| Rule | Why |
|---|---|
| Accepts exactly RFC 8259: no trailing commas, leading zeros, lone surrogates or text after the value | What we accept, every other JSON reader accepts too |
| Nesting deeper than 128 is refused | A hostile body cannot overflow the stack |
| A key written twice is refused | Readers that keep the first and readers that keep the last can't be made to disagree |
| Object keys keep their written order | `encode(decode(t))` changes only whitespace |
| A number that is not finite is written as `null` | JSON has no `Infinity` or `NaN`; this matches `JSON.stringify` |

`json::quote(text, &mut out)` writes one string. A program that puts its JSON together from strings alone, as `ui-web` does its frames, then carries no number formatting.

## Your own types

`json::record!` declares a struct or a plain enum and its JSON form in one place, so the two cannot drift apart. `to_string` and `from_str` then write and read it.

```rust
json::record! {
    #[derive(Debug, PartialEq)]
    pub struct Pin { pub label: String, pub at: (f64, f64), pub count: u32, note: Option<String>, pub kind: Kind }
}
json::record! {
    pub enum Kind { Cafe, Park }
}

let text = json::to_string(&pin); // {"label":"Elm","at":[1.5,-2],"count":3,"note":null,"kind":"Park"}
let back: Pin = json::from_str(&text)?;
```

| Rule | Why |
|---|---|
| A key the type does not have is refused | A typo in a field name fails loudly instead of being dropped |
| A missing key is refused unless the field is an `Option<T>`; an explicit `null` is read normally | Optional fields stay optional, required ones stay required |
| An integer is read only if it is whole, fits its type and is within ±(2^53 - 1) | A JSON number is an `f64` here, and 2^53 + 1 would be read as 2^53; a larger integer is written rounded, so send it as a `String` |
| An enum is its variant's name, spelled exactly | `"park"` is not `Park` |
| A raw identifier is written and read without `r#` | `r#` is how Rust spells a keyword as a name; the name of `r#type` is `type` |

For a type declared somewhere else, `json::wire_struct!(Ty { fields })` and `json::wire_enum!(Ty { variants })` add the same JSON form to it.

## Finding and changing a value

`json::pointer` implements JSON Pointer (RFC 6901): a string like `/foo/0/bar` names one value inside a `Value`. `json::patch` implements JSON Patch (RFC 6902): a list of `add`, `remove`, `replace`, `move`, `copy` and `test` operations that change a `Value`. A patch document is read with `json::patch::operations`, and a patch is applied to a copy, so if one operation fails, the document is unchanged.

```rust
let doc = json::decode(r#"{"foo": ["bar", "baz"]}"#)?;
let at = json::pointer::resolve(&doc, "/foo/1")?; // "baz"
let patch_doc = json::decode(r#"[{"op": "remove", "path": "/foo/0"}, {"op": "add", "path": "/foo/-", "value": "qux"}]"#)?;
let patch = json::patch::operations(&patch_doc)?;
let patched = json::patch::apply(&doc, &patch)?;
// {"foo":["baz","qux"]}
```

| Rule | Why |
|---|---|
| `~0` is `~` and `~1` is `/` in a pointer token | Keys can contain these characters |
| The empty pointer names the whole document | You can replace the root |
| An array index has no leading zeros; `-` means one past the end | What every JSON Patch reader accepts |
| A patch document is read with `json::patch::operations` | An unknown `op`, a missing or duplicated `op`/`path`/`from`/`value`, a wrong type or a pointer that does not parse is refused; members an operation does not use are ignored; a `value` member over `json::patch::MAX_SIZE` nodes or `MAX_BYTES` bytes of strings and keys, or deeper than `MAX_DEPTH`, is refused as well |
| A patch is atomic: one failure changes nothing | The document is only replaced when every operation succeeds |
| An error names the operation that failed (`PatchError::at`, counting from zero) | You can tell which operation to fix |
| `apply` refuses a document over `json::patch::MAX_SIZE` nodes or deeper than `MAX_DEPTH`, before and after every operation | A hostile patch cannot fill memory or drive a recursive walk, encode or drop past the stack |
| `MAX_SIZE` (1,000,000) counts values; `MAX_BYTES` (16 MiB) counts the UTF-8 bytes of all strings and all object keys; a document, a patch value and the result of every operation must be within both | One value can hold a megabyte: a 1 MB string copied 10,000 times is 10,000 values and 10 GB, so the values alone do not bound memory |
| `add`, `replace`, `move` and `copy` check the limits on the value where it lies, and copy it only if the result fits | A value that would not fit is refused without ever being cloned; what an operation removes or replaces is given back, so a patch may move large values around as long as the document stays within the limits |
| `test` compares objects without regard to key order | RFC 6902 equality |

## JSON Schema

`json::schema` validates a `Value` against a subset of JSON Schema draft 2020-12. `Schema::read` reads the schema and refuses anything it does not support; `validate` reports every failure as an `Issue` naming the instance path (a JSON Pointer) and the keyword.

```rust
let doc = json::decode(r#"{"type":"object","required":["name"]}"#).expect("schema text is JSON");
let schema = json::schema::Schema::read(&doc).expect("schema uses supported keywords");
let errors = schema.validate(&json::decode(r#"{"age":3}"#).expect("instance text is JSON"));
// errors[0]: path "", keyword "required", why "missing required property \"name\""
```

`decode` and `Schema::read` refuse with different error types (`json::Refused` and `json::schema::Refused`), so each step needs its own handling.

| Keyword | Checks |
|---|---|
| `type`, `enum`, `const` | the instance's type, membership, exact value |
| `properties`, `required`, `additionalProperties` | object keys |
| `items`, `prefixItems`, `minItems`, `maxItems` | array elements and length |
| `minLength`, `maxLength` | string length, counted in characters |
| `minimum`, `maximum`, `exclusiveMinimum`, `exclusiveMaximum` | number bounds |
| `allOf`, `anyOf`, `oneOf`, `not` | combinations |
| `$ref` | only the local `#` and `#/$defs/name`; the fragment is percent-decoded as UTF-8 first (RFC 6901 section 6), then the name is one pointer segment (`~0`/`~1` escapes) |

| Rule | Why |
|---|---|
| A keyword the module does not know is refused when the schema is read | A constraint like `pattern` or `format` is never silently dropped |
| A broken percent escape or non-UTF-8 `$ref` fragment is refused, and a decoded `/` separates pointer segments | A reference never silently reads a different definition |
| Annotation keywords (`title`, `description`, `$schema`, ...) are read and ignored | They constrain nothing |
| `minLength` counts characters, not bytes | `"é"` is one character |
| Object keywords apply only to objects, array keywords only to arrays, and so on | As the specification has it |
| Schema and value nesting, `$ref` hops on one value, validation work and reported errors are capped | A hostile schema or instance cannot hang or overflow the stack; hitting a cap is reported as an error, and a combinator that hit a cap reports it instead of guessing |

```sh
stack/test.sh json
```
