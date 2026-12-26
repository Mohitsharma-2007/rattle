# object-store

A client for S3-compatible object storage: AWS Signature Version 4 (header
signing and presigned URLs) built on `crypto`, and GET, PUT, HEAD, DELETE of
an object over `client`, with path-style addressing.

## Read this first

This is plain Rust, **tested and not proved**, and it has had **no outside
review**. The signatures match two examples of the Amazon S3 documentation,
a signed `GET` and a presigned one. It was never run against a real store
with an account.

`Store::new` speaks `https://` and takes the roots to trust (`client::Roots`).
`Store::plain_http` is the one way to plain `http://`: use it for a server on
this machine or a private network, never across the internet.

```rust
use object_store::{Config, Credentials, Date, Store};

let mut roots = client::Roots::new();
roots.add_der(&std::fs::read("root.der")?)?; // the root that the service's certificate chains to
let store = Store::new(
    Config {
        endpoint: "s3.eu-central-1.amazonaws.com".to_string(),
        region: "eu-central-1".to_string(),
        bucket: "my-bucket".to_string(),
        credentials: Credentials::new(&key_id, &secret),
        service: "s3".to_string(),
    },
    std::sync::Arc::new(roots),
);
let now = Date { year: 2026, month: 12, day: 23, hour: 9, minute: 30, second: 0 }; // UTC, from your clock
store.put("notes/1.txt", b"hello", &now)?;
```

## Settings for each service

`service` is `"s3"` for all of them.

| Service | `endpoint` | `region` | `credentials` |
|---|---|---|---|
| AWS S3 | `s3.{region}.amazonaws.com` | the bucket's, e.g. `eu-central-1` | an access key of an IAM user |
| Oracle Cloud | `{namespace}.compat.objectstorage.{region}.oraclecloud.com` | the bucket's, e.g. `eu-frankfurt-1` | a "customer secret key" of a user |
| Backblaze B2 | `s3.{region}.backblazeb2.com` | the bucket's, e.g. `us-west-004` | an application key: its id and the key |
| Cloudflare R2 | `{account id}.r2.cloudflarestorage.com` | `auto` | an R2 API token's access key id and secret |

These are the addresses that the services document. Nobody has yet run this
crate against them with an account; if you do, please say in
[#1416](https://github.com/openrattleorg/rattle/issues/1416) what happened.

## What is here

| Module | What it owns |
|---|---|
| `sigv4` | AWS Signature Version 4: `sign` (header signing) and `presign` (presigned URLs). Pure: the date is given by the caller, never read from the clock. The `Debug` of `Credentials` hides the secret key. |
| `encode` | Percent-encoding of object keys (each `/`-separated segment encoded on its own) and query parameters (sorted by encoded key then value), as SigV4 requires. |
| `error` | `Error` and `ServerError`: errors carry the HTTP status and the XML `Code` element (such as `NoSuchKey` or `AccessDenied`). |
| `store` | `Store`: GET, PUT, HEAD, DELETE of an object. Path-style addressing (`https://endpoint/bucket/key`), over TLS unless it was made with `plain_http`. An empty key, a control character or a `.` or `..` segment is refused before anything is sent. Size limits on keys and bodies. |

## The properties it keeps

Tested in `src/tests.rs` over loopback sockets against a scripted fake
server, and in `src/tests/secure.rs` against a bucket that speaks real TLS and
checks each signature:

- a store made with `new` sends nothing to a server whose certificate is for
  another host or does not chain to the given roots, and never speaks plain
  http;
- an endpoint with a scheme, a path or a query is refused before anything is
  sent;
- the two documented signatures;
- an empty key (it would name the bucket), a control character and a `.`
  or `..` segment are refused before anything is sent; spaces and non-ASCII
  bytes are percent-encoded;
- keys are percent-encoded as SigV4 requires (unreserved characters kept,
  everything else `%XX` uppercase);
- the headers given with an object (`put_with`) are signed, and one that could
  change the request is refused before anything is sent;
- errors are read from the HTTP status and the XML `Code` element;
- keys (1024 bytes) and bodies (10 MiB) have size limits;
- secrets never appear in `Debug` output or in any error.

## Status

Not here yet: listing a bucket, uploads in parts (a body is at most 10 MiB),
the system's own roots.
