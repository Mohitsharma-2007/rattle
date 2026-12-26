# db

An embedded SQL database in one file, written in Rattle with no C library. The whole database is held in memory and each commit writes the whole file, so it fits an app's own data, not a data warehouse. One process at a time opens a file. Tracking: [#281](https://github.com/openrattleorg/rattle/issues/281).

```rust
use db::store::Database;
use db::value::Value;

let mut db = Database::open(Path::new("shop.db"))?;
db.execute("CREATE TABLE item (id INTEGER PRIMARY KEY, name TEXT NOT NULL)", &[])?;
db.execute("INSERT INTO item VALUES (?, ?)", &[Value::Int(1), Value::Text("tea".into())])?;
let found = db.execute("SELECT name FROM item WHERE id = ?", &[Value::Int(1)])?;
```

| Part | What it does |
|---|---|
| `value` | `Value` (`Null`, `Int(i64)`, `Text`) and the two column types; strict, nothing is converted |
| `parse` | SQL text to one `Statement`: CREATE TABLE, DROP TABLE, INSERT, SELECT (`[INNER] JOIN ... ON`, table aliases and `t.col`, WHERE, GROUP BY, HAVING, ORDER BY, LIMIT, OFFSET, `count(*)`, `count(expr)` and the aggregates `sum`, `avg`, `min`, `max` in the SELECT list, HAVING and ORDER BY), UPDATE, DELETE, BEGIN, COMMIT, ROLLBACK. Anything else, and anything after the statement, is an error. Depth and size are bounded. `group` and `having` are reserved; the aggregate names are read as functions only when `(` follows |
| `engine` | Runs a statement on the tables in memory, all or nothing. The primary key has an in-memory index: `WHERE key = constant` reads its row directly, while every other filter scans the table. NULL is unknown and aggregates skip it, giving NULL over an empty group; overflow and division by zero are errors |
| `join` | `[INNER] JOIN ... ON` and qualified names, in SELECT only (`UPDATE` and `DELETE` take plain names). A plain name that two tables have is an error, even when no row is read. `LEFT`, `RIGHT`, `FULL`, `CROSS` and `NATURAL` joins are refused. One equality between two columns of the same type is looked up by value; any other `ON` is checked pair by pair, so for a large key join put the other conditions in `WHERE`, which gives the same rows. A SELECT joins 64 tables at most, into rows of 10,000 columns and 1,000,000 rows, and reads 30,000,000 values at most doing it. `inner`, `join` and `on` are reserved words |
| `aggregate` | The aggregates `sum`, `avg`, `min` and `max` over a group's values (added in `i128`, so row order does not matter), `count(*)` over its rows, `count(expr)` over the rows where it is not NULL, and which columns a grouped query may name |
| `file` | The file's bytes: a header, the tables and an FNV-1a sum. A file cut short, damaged or crafted is refused whole |
| `store` | `Database`: opens a file, runs statements with `?` parameters (exactly as many as the statement has), commits by writing a new file, flushing it and renaming it over the old one |
| `db FILE SQL` | A command that runs one statement and prints the rows, split by tabs |

What it keeps, each tested in `src/tests.rs`, `src/aggregate_tests.rs`, `src/analysis_tests.rs`, `src/having_tests.rs`, `src/expr_tests.rs`, `src/review_tests.rs` and `src/stress_tests.rs`:

- values from the program go in only as `?` parameters and are data however they read;
- a value that does not fit its column, a NULL in a NOT NULL column and a repeated primary key are refused;
- a primary key is indexed in memory; inserts, deletes, updates (including moving many keys in one statement) and reopening a file keep the index in step, while a failed statement leaves both the rows and the index as they were;
- `sum`, `avg`, `min` and `max` skip NULLs and give NULL over an empty group; `sum` and `avg` need INTEGER — a TEXT column, a text literal, a `||` concatenation, a negation of one or arithmetic with a known text operand is refused before any row is read — add up in `i128` so the row order does not matter, and report an overflow only when the final result does not fit i64; `avg` gives an INTEGER too, truncated toward zero (the mean of 1 and 2 is 1); `count(expr)` counts the rows where it is not NULL; `group` and `having` are reserved words while the aggregate names stay usable as names; GROUP BY splits the rows into groups, HAVING keeps the groups whose condition is true, a column named outside an aggregate must be a grouping column unless the whole expression is one of the GROUP BY expressions, and every column a SELECT names must exist in the table;
- a failed statement changes nothing, and ROLLBACK forgets every change since BEGIN;
- what committed is in the file when `execute` returns; a failed commit leaves the old file and keeps the transaction open to try again.

The sum finds damage, not tampering: whoever can write the file can write a good sum, so every table is checked against its own columns as it is read.

Run its tests with `stack/test.sh db`.
