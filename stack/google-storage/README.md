# google-storage

Google Cloud Storage from a server: get, put, head and delete an object over the JSON API, with the token of a service account: the one that the server runs as on Google Cloud, or elsewhere one whose key file it has. Tracking: [#1417](https://github.com/openrattleorg/rattle/issues/1417).

**It has not run against the real service yet**, only against a server in its tests that answers as the service's documentation says.

| Module | What | Notes |
|---|---|---|
| `storage` | `Bucket`, `Info`, `Object` | `get`, `put`, `put_if`, `head`, `delete` |
| `token` | `Token`, `Tokens` | `Tokens::of_this_machine()` asks the metadata server, `Tokens::of_key_file` signs with an account's key, `Tokens::of_key_file_for` for another service than this one; `Tokens::new` takes a function of yours |
| `checksum` | `crc32c`, `encoded` | What the service calls `x-goog-hash` |

```rust
let tokens = Arc::new(Tokens::of_this_machine());
let bucket = Bucket::new("my-bucket", tokens, Options { tls: Some(roots), ..Options::default() })?;
let written = bucket.put("reports/may.csv", &data, "text/csv")?;
let object = bucket.get("reports/may.csv")?;
bucket.put_if("reports/may.csv", &newer, "text/csv", written.generation)?; // Changed, if somebody else wrote it
```

## Tokens

A token opens everything that its account may do, until it ends. So `Debug` and the errors never show one, and it goes out over `https` only, or to this machine for an emulator. The one plain connection is the one to the metadata server, which does not leave the host.

A token is used until it has four minutes left. The metadata server gives out the same one until it has five, so an earlier question would bring nothing new. If the service refuses a token before that, the request goes out once more with a new one, and a second refusal is `TokenRefused`. Threads that need a new token at the same time wait for one renewal.

### Outside Google Cloud

```rust
let tokens = Tokens::of_key_file(&std::fs::read_to_string(path)?, Some(roots.clone()))?;
```

The key signs a statement (a JWT with `RS256`), and the account's token endpoint gives a token for it. The statement asks for reading and writing objects and nothing else, ends after an hour, and names the endpoint that may use it. The endpoint is the `token_uri` of the file, over `https` only or on this machine. No redirect is followed.

A key file is a password that does not end by itself. Keep it out of the repository, give its account the one bucket that it needs, and on Google Cloud use no key file at all. A file that cannot be used is refused at the start, as `BadKeyFile`, and neither that error nor `Debug` shows any of the key. `invalid_grant` as an answer mostly means that the key was deleted or that this machine's clock is wrong.

## Objects

| Rule | How |
|---|---|
| Cut or changed data is an error | Upload: the CRC32C goes along, and the one in the service's answer and the size have to be those of what was sent; an answer without one is an error too. Download: the CRC32C that comes along has to be that of the data; without one the data is taken as it is |
| A name reaches one object | It is encoded as a single part of the path, so a `/`, `..`, `?` or `&` in it stays a part of the name |
| Nobody's write is lost | `put_if` names the generation that it replaces, or 0 for "only if there is none" |
| Memory has a limit | No object over `Options::max_body`, to read or to write |

An object that is stored compressed comes as it is stored, and `content_encoding` says so.

Nothing is tried again but a refused token. `Service(429, _)` and `Service(500.., _)` may work after a while; when to ask again is for the caller to say. After `Connection`, `Unreadable` and `Damaged` a write may have been done or not. `put` can simply be repeated; for `put_if`, look at the object first.

## What it does not do

- **Workload identity federation**, which needs no key file outside Google Cloud either: `Tokens::new` takes any other way to get a token.
- **Lists of objects, buckets, and links that let others read an object.**
- **Uploads in pieces**: an object is in memory as a whole.

## Tests

`stack/test.sh google-storage`. All four calls run against a scripted server on this machine, which records what it was sent. Further tests give it refused tokens, changed and shortened data, hostile names and answers, and a secret sent back in an error. What an account signs is compared with the signature that OpenSSL makes of the same text with the same key. The checksum is held to the check value of its catalogue and to RFC 3720. Bugs are planted by `stack/controls.py google-storage`.
