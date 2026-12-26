# cloud-db

Reads and writes items in a document or key-value database of a cloud:
get, put, delete and query. DynamoDB of AWS is the one database so far;
Firestore and Cosmos DB are still to come
([#1429](https://github.com/openrattleorg/rattle/issues/1429)).

## Read this first

This is plain Rust, **tested and not proved**, and it has had **no outside
review**. It was **never run against the real service**: the tests use answers
in the form of its documentation, over a socket on the same machine.

```rust
let table = Table::new("eu-central-1", "Thread", Keys::from_env()?, roots)?;
let key = Item::from([("ForumName".to_string(), "Rust".into()), ("Subject".to_string(), "How?".into())]);
let mut item = table.get(&key)?.ok_or("no such item")?;
let seen = item.insert("Version".to_string(), 8.into()).ok_or("no version")?;
match table.put(&item, If::Equals("Version", &seen)) {
    Err(Error::Changed) => { /* somebody else wrote it: read it again */ }
    done => done?,
}
```

`If::Absent("ForumName")` writes only when there is no such item yet.
`Query::all("ForumName", &forum)` asks for a partition; its fields choose a
part of the sort keys, the order, the size of a page and where to go on.

## The properties it keeps

Tested in `src/tests.rs`:

- a write whose condition does not hold changes nothing and gives
  `Error::Changed`;
- a name or a value of the caller is never a part of an expression, so it
  cannot change what is asked;
- a number keeps every digit: it is text here, as on the wire;
- an item that cannot be read whole, for example one with a type that is not
  known here, is an error, never an item with less in it;
- reads see the last write;
- an error holds nothing of an item.

What [`aws`](../aws/README.md) keeps holds too: https only, every request
signed, the keys never printed.

## Limits

- No request is sent twice. After `Error::Busy` the same can be sent again;
  after a lost answer or a status from 500 on, a write may have been done, so
  read the item first.
- One condition for a write: an attribute is absent, or has a value. No
  update of single attributes, no transactions, no batches, no scan of a whole
  table, no other index, no filter.
- An answer has at most 16 MiB. A page of a query has at most 1 MB of data, so
  only one made of very many tiny values could be longer; `limit` helps then.
- `Debug` of an item prints it.
