# secret-store

Reads a secret from a cloud's secret store, by name and version: AWS Secrets Manager, Google Cloud Secret Manager, Azure Key Vault and the vaults of Oracle Cloud. Tracking: [#1425](https://github.com/openrattleorg/rattle/issues/1425).

```rust
use secret_store::{aws::{Config, Store}, Version};

let mut roots = client::Roots::new();
roots.add_der(&std::fs::read("AmazonRootCA1.cer")?)?;
let config = Config {
    region: "us-east-1".to_string(),
    credentials: object_store::Credentials::new(&key_id, &secret_key),
    session_token: Some(token), // None for the keys of a user
};
let store = Store::new(config, roots)?;
let password = store.get("prod/database", Version::Latest)?;
connect(password.text().ok_or("not text")?);
```

Google Cloud and Azure take an access token in place of keys, and Oracle Cloud an RSA key. `get` is the same.

| Store | `Config` | `Version::Id` | `Version::Label` |
|---|---|---|---|
| `aws` | `region`, `credentials`, `session_token` | the version's id | a staging label, such as `AWSPREVIOUS` |
| `google` | `project`, `token` | the version's number | a version alias |
| `azure` | `vault`, `token` | the version's id | refused: there are none |
| `oracle` | `region`, `vault`, `key_id`, `private_key` | the version's number | `CURRENT`, `PENDING`, `LATEST`, `PREVIOUS` or `DEPRECATED` |

The token for Google Cloud comes from [`google-storage`](../google-storage/README.md#tokens), on a server there or with the key file of a service account:

```rust
let tokens = Tokens::of_this_machine(); // or Tokens::of_key_file_for(&text, google::SCOPE, Some(roots))?
let config = google::Config { project: "my-project".to_string(), token: tokens.get()?.text().to_string() };
```

An AWS name can also be an ARN. For Oracle Cloud, `vault` is the vault's OCID, `private_key` the text of a PEM file without a password, and `key_id` what the console shows for an API key: `TENANCY_OCID/USER_OCID/FINGERPRINT`. Only regions of the commercial cloud work.

## Read this first

This is plain Rust, **tested and not proved**, and it has had **no outside review**. It has never read a real secret: the answers in the tests follow the API references, from a server on the same machine.

The real servers of all four clouds answer our requests over TLS, but only with a refusal so far: nobody has yet run this with an account. If you do, please say in [#1425](https://github.com/openrattleorg/rattle/issues/1425) what happened.

**The RSA signature that Oracle Cloud asks for is made by our own code**, [`crypto::rsa_sign`](../crypto/README.md#rsa-signatures-rfc-8017). It is written so that its time doesn't depend on the key, and no machine has checked that.

## What it keeps

| Property | How |
|---|---|
| The value is never printed | `Debug` of `Secret` says `[redacted]`, and there is no `Display`. `bytes` and `text` are the only ways to it |
| Errors are safe to log | They carry the status and the store's one-word code, never the text of an answer. Keys and tokens aren't printed either |
| The value never crosses a network in the clear | https only, to a server that the caller's roots vouch for. `Store::on_this_machine` takes a loopback address only, for tests |
| Nothing odd is sent | A name, version, region, project or vault that isn't one, or a token with a line break, is refused first |
| A damaged value is noticed | When Google Cloud's answer has a checksum, the value has to fit it |
| It is the secret you asked for | An answer with another name or version is refused. Google Cloud's doesn't say which alias or project id it is for, and Oracle Cloud's doesn't say which name, so those aren't checked |

## What it doesn't do

- Find the keys or the token by itself. A server in a cloud gets short-lived ones from its environment or the metadata service, and has to make a new `Store` when they change.
- Cache or try again. Each `get` is one request with a limit of 10 seconds (`timeout` changes it), so read secrets at startup and keep them.
- Wipe the value from memory when it is dropped.
