# csv

CSV (RFC 4180) reading and writing in plain Rust, standard library only and pure: no I/O, the bytes are arguments. Tracking: no issue yet.

| Module | What | Notes |
|---|---|---|
| `reader` | `Reader`, `Record`, `Limits`, `Error`, `ErrorKind`, `ColumnError` | An incremental reader over bytes that may arrive in any split; it returns a record as soon as its line break arrives and says how many bytes it used |
| `writer` | `Writer` | Writes one record at a time with a CRLF; a field holding the delimiter, a `"`, CR or LF, or starting with U+FEFF (which would otherwise read as a byte order mark), is enclosed in double quotes with each `"` doubled |
| (root) | re-exports of the above | What a caller imports |

## Reading

`Reader::new(delimiter, limits)` reads records; `feed` takes bytes from the front of a slice and returns how many it used and a record if one is complete, so the caller feeds the rest; a byte order mark at the start of the input, which spreadsheet exports often add, is skipped; `finish` signals the end of the input and completes a last record that has no trailing line break. CRLF and LF both end a record, and a bare CR ends one too. A `"` inside an unquoted field, bytes after a closing quote and a quoted field left open at the end of the input are each refused with the 1-based physical line number, as are a field over `Limits::max_field_bytes`, a record over `Limits::max_fields` and more than `Limits::max_records` records (the header row counts), each at the first byte past the limit, so the reader holds at most one record of `max_fields` fields of `max_field_bytes` bytes. A field's bytes must be valid UTF-8.

## Columns by name

`Reader::new(b',', limits).with_header()` takes the first record as the names: `feed` and `finish` do not return it, and `header` shows it. `column(name)` gives the place of that column, so a program that names its columns goes on working when a column moves. Ask once and use the place for every record under that header; another file, or a second `with_header`, needs a new one:

```rust
let city = reader.column("city")?; // after the first record has ended
let field: Option<&String> = record.get(city);
```

Names are compared exactly, with no trimming and no folding of case. A byte order mark is not part of the first name. `column` answers with a `ColumnError`, which does not stop the reader:

- `Missing(name)`: no column has this name.
- `Repeated(name)`: more than one column has it. The error comes when the name is asked for, not when the header is read, so a file whose repeated names (two empty ones, say) nobody asks for stays readable.
- `NoHeader`: there are no names. The first record has not ended, the input was empty, or the reader was built without `with_header`.

The reader does not refuse rows of uneven length. In a row shorter than the header, `record.get(place)` is `None`, which is not the same as an empty field. A longer row keeps its extra fields, which have no name.

## Writing and the formula guard

`Writer::record(&fields)` writes one record as CSV text. With `with_formula_guard(true)`, a field whose first character is `=`, `+`, `-`, `@`, tab or CR is prefixed with a `'`, so a spreadsheet shows it as text and not as a formula; the prefix sits inside the quotes when the field needs quoting. The guard looks at the start of each field as the writer's delimiter splits them: **a spreadsheet that splits on another character** (`;` in many locales) may find a formula inside a field, so write with the delimiter it uses. A record of one empty field is written `""`, not as a blank line.

`Reader::new` and `Writer::new` panic on a delimiter that is not an ASCII byte other than `"`, CR and LF, and `Writer::record` panics on an empty field list: a record has at least one field (RFC 4180 section 2), so write `&[""]` for one empty field.

## Tests

`stack/test.sh csv`. They check the examples of RFC 4180 section 2, every split of the input down to a byte at a time, round trips through the writer, the limits, the malformed input with its line numbers, the lookup by name, the configurable delimiter, the formula guard, and the panics on a bad delimiter or an empty field list.
