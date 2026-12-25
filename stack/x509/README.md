# rattle-x509

X.509 certificates ([RFC 5280](https://www.rfc-editor.org/rfc/rfc5280)) as pure code: a strict DER reader and a certificate parser, and a check of the chain that a server sends. Bytes in, values out. No input or output, no clock (the caller passes the time), no files (the caller passes the trust anchors). This is the certificate checking that a TLS client needs (`rfcs/0398-https.md` covers the server). The parser comes first because every later check reads what the parser gives it, and because it reads bytes that a stranger chose before anything has been checked.

## Read this first

This is plain Rust, **tested and not proved**, and it has had **no outside review**. `Certificate::parse` checks **nothing about trust**: a certificate that parses is only well formed. Whether it is signed by a key you trust, valid today, for this host and allowed to sign are questions for `verify`, which is part 1 of the verifier (see below). Do not use `Certificate::parse` as a reason to accept anything.

The rules that the tests hold it to:

- No panic and no read past the end for any input. No allocation that grows with a length field: values are views into the input, and the lists are capped.
- One way to write each value: DER and nothing else. A second encoding of the same value is a way to make two programs read one signed certificate differently, so it is refused.
- Every refusal is an `Error` with a fixed text.
- What this crate does not understand and a verifier must not overlook is refused (a critical extension) or kept apart (a name type, a key type). It is never skipped silently.

## What is here

| Module | What it does |
|---|---|
| `der` | `Reader` (a cursor with checked reads of one element) and the checks for INTEGER, BOOLEAN, NULL, OBJECT IDENTIFIER and BIT STRING |
| `time` | UTCTime and GeneralizedTime as RFC 5280 4.1.2.5 has them, to seconds since 1970 |
| `oid` | The identifiers in use, as bytes |
| `name` | `Name` (kept as its bytes, equal if the bytes are equal), `GeneralName`, and the host name syntax |
| `algorithm` | `SignatureAlgorithmId` and `SubjectPublicKeyInfo` (RSA, P-256, P-384, P-521, Ed25519), checked for shape only |
| `extensions` | basicConstraints, keyUsage, extKeyUsage, subjectAltName, nameConstraints and the two key identifiers |
| `certificate` | `Certificate::parse` |
| `verify` | `Verifier::verify_server`, `TrustAnchor`, `ServerName`, `UnixTime`, `Verified`, `VerifyError`: path building, name constraints, the list of denied keys |
| `trust` | `Roots` (the certificates the caller trusts, DER; no default set, an empty one trusts nothing) and `RootVerifier`, the `tls::client::CertVerifier`: the chain check of `verify` and then the server's `CertificateVerify` signature with the key of its first certificate (ECDSA P-256 and P-384, RSA-PSS), the time from the system clock read once for each handshake (`RootVerifier::at` takes a fixed one). Each refusal is its own `CertError`: not for the name, expired or not valid yet, no path to a root, bad signature, unsupported, bad. `ClientRootVerifier`, the `tls::client_auth::ClientCertVerifier`: the same for the chain and the signature of a client, for a server that asks for its certificate |
| `hostname` | does a certificate name this host (used by `verify`) |
| `constraints` | name constraints applied to the names of one certificate (used by `verify`) |

```rust
let cert = x509::Certificate::parse(der)?;
cert.tbs;                  // the bytes that the signature covers
cert.signature_algorithm;  // what the verifier has to check it with
cert.public_key.key;       // PublicKey::{Rsa, Ec, Ed25519, Unknown}
cert.extensions.subject_alt_name;
```

## The verifier

```rust
let anchors = [x509::verify::TrustAnchor::from_certificate(root_der)?];
let name = x509::verify::ServerName::dns("example.com")?;
let verified = x509::verify::Verifier::new(&anchors, &denied_keys)
    .verify_server(&[leaf_der, intermediate_der], &name, x509::verify::UnixTime(now))?;
verified.leaf_spki();      // the key that signs the handshake
```

`chain[0]` is the server's certificate; the others may come in any order, and two may both be a possible issuer. The search builds paths from the server's certificate up, depth first: at each step the trust anchors of the issuer's name, then the other certificates of that name in the order sent, and back to the next when a path fails. The checks, each with a test and a control:

- every signature, and the last one with the key of an anchor of the right name;
- the name: `dNSName` and `iPAddress` of `subjectAltName` only (no common name, no wildcard but a whole first label with two labels after it), `ServerName::dns` refuses a text that looks like an address;
- the time, both ends included, for every certificate but the anchor;
- every certificate after the first is a CA (`basicConstraints`, `keyCertSign` if there is a key usage), within the path length of the CAs above it, and not limited to another purpose;
- the first has `digitalSignature` and `serverAuth` (or any purpose) if it has those extensions; no extension means allowed;
- name constraints of every CA of the path (see `constraints`): `dNSName` and `iPAddress`, permitted and excluded, applied to the names in `subjectAltName` of the certificates below. A critical constraint of any other kind fails the chain, whatever the names are. The server's own certificate may not have any;
- the list of denied keys: `denied_keys` is a list of SHA-256 hashes of `SubjectPublicKeyInfo`. It may be empty, and nothing is denied that you did not name. A key on it is refused wherever it is in the path;
- RSA of 2048 to 4096 bits (PKCS#1 v1.5, SHA-256, 384 and 512), ECDSA P-256 with SHA-256 and P-384 with SHA-256 and SHA-384. The rest, RSA-PSS in a certificate, SHA-1, P-521, Ed25519, P-256 with SHA-384, is `UnsupportedAlgorithm`;
- the budgets, for one call: 6 intermediates, 100 signature checks, 64 certificates of the pool tried as an issuer, 250,000 comparisons of a name with a name constraint (of any kind), 256 certificates besides the server's. Failed checks count. A budget that runs out is `TooMuchWork`, and that ends the call: no other path is tried. A certificate holds at most 1,024 names (the parser's cap), so the most that one name constraint can ask for is about a million comparisons, which the budget stops.

**Trust anchors are a name, a key and name constraints**, as in `webpki`: `TrustAnchor { subject, spki, name_constraints }`. The name constraints of a root (`from_certificate` keeps them, or you put the DER of the extension value in the field) are applied to every name in the path, as those of a CA are, and always as if critical. What else a root says is not read: its validity, its path length limit, its distrust-after dates, its policies, its key usage. So a root whose path length or distrust-after date you rely on is trusted more here than by a browser. A root that is expired is still a root.

**Decisions**, each tested: a certificate that says it is a CA is not a server's certificate (as in `webpki`), and one without that flag is, even if its key usage also has `keyCertSign`; a certificate without key usage and extended key usage is allowed; RSA under 2048 bits is refused with no way to turn that off; the common name is never read; the time is a number of seconds that the caller reads once for each handshake.

**The chain of a client**, for a server that asks who its clients are: `Verifier::verify_client` is the same check without a name to match, with `clientAuth` for `serverAuth` (in the client's certificate and in the CAs above it, if the certificate names its purposes: one that names none is taken as allowed, as above), and with every name constraint applied as if critical, so that a CA that may only issue for one e-mail domain, a kind that is not compared here, fails the chain and is not taken for one without a limit. It makes at most 32 signature checks and tries 16 certificates as an issuer, since anybody can be a client. The verdict says that a root vouches for the certificate, not what its holder may do.

**Not here:** the roots themselves (reading them is the job of a crate that reads files), the TLS handshake's own signature (`CertificateVerify`), and revocation. A key that is revoked is refused only if the caller puts its hash on the list.

## What is refused (the parser)

DER (`der`):

| Input | Error |
|---|---|
| A tag with a number of 31 or more | `HighTagNumber` |
| The length `0x80` (indefinite) | `IndefiniteLength` |
| A length that is not the shortest, or with more than 4 length bytes | `BadLength` |
| A length that runs past the input, or a cut header | `Truncated` |
| Bytes left after a structure that must end | `TrailingData` |
| An INTEGER that is empty or has a needless `0x00` or `0xFF` first byte | `BadInteger` |
| A BOOLEAN that is not `0x00` or `0xFF` | `BadBoolean` |
| An OBJECT IDENTIFIER that is empty, over 32 bytes, with a padded arc or an unfinished last arc | `BadOid` |
| A BIT STRING with 8 or more unused bits, unused bits in an empty one, or unused bits that are set | `BadBitString` |

Certificate (`certificate`, `extensions`, `name`, `algorithm`, `time`):

| Input | Error |
|---|---|
| More than 65,536 bytes | `TooLarge` |
| A version other than v1 (absent) and v3, a written-out v1, extensions in v1 | `BadVersion`, `BadExtension` |
| A negative or padded serial, or over 20 bytes (zero is read: a real root has it) | `BadSerial` |
| The two copies of the signature algorithm differing by one byte | `AlgorithmMismatch` |
| An empty issuer; an empty subject without a critical subject alternative name | `BadName` |
| `notAfter` before `notBefore` | `BadValidity` |
| A time that is not `YYMMDDHHMMSSZ` (or `YYYYMMDDHHMMSSZ`, read for any year from 1950: a Mozilla root needs it), does not exist, or has second 60 | `BadTime` |
| An issuerUniqueID or subjectUniqueID | `UniqueIdentifier` |
| A string that does not fit its type, or an empty one, in a name | `BadString` |
| ECDSA or Ed25519 parameters present, RSA PKCS#1 parameters other than NULL | `BadAlgorithm` |
| A point that is not `04 X Y` of the curve's length, an even RSA modulus, one under 512 or over 16384 bits, an exponent that is even, under 3 or over 2^33 - 1 | `BadPublicKey` |
| An extension twice | `DuplicateExtension` |
| A critical extension that is not one of the six it reads | `UnknownCriticalExtension` |
| A written-out default (`cA FALSE`, `critical FALSE`) | `BadBoolean` |
| A path length without `cA`, a `keyUsage` with trailing zero bits or none set, an empty list, a name constraint with a minimum or a maximum, a critical key identifier | `BadExtension` |
| A host name with a bad label, over 253 bytes, a wildcard that is not the whole first label with two labels after it, an address of the wrong length, a mask that is not ones then zeros, a control character in an e-mail name or a URI | `BadGeneralName` |
| More than 32 extensions, or 1024 names in one list | `TooLarge` |

**Decisions that are not in the RFC**, each tested:

- *Critical means understood.* The precertificate poison of RFC 6962 and the policy extensions are critical in the wild, and none is processed here, so a certificate with one is refused. A non-critical extension that is not read is skipped without a look at its value.
- *A name type that is not read is not dropped.* `otherName`, `x400Address`, `ediPartyName` and `registeredID` have their own `GeneralName` variants, so a verifier that applies name constraints can see that a constraint or a name of a type it does not check is there, and fail closed.
- *Policy is not here.* An RSA key under 2048 bits, an exponent under 65,537, SHA-1 (an `Unknown` algorithm) and a leaf with serial 0 all parse. The verifier refuses them.
- *No point check.* An EC key is only checked for its form. That the point is on the curve is checked by the crypto code when the key is used.

## Tests

- **Recorded chains.** `src/testdata/chains.txt` has 8 chains as real servers sent them (GitHub, Google, Amazon, Wikipedia, GoDaddy, Microsoft, and the PostgreSQL endpoints of Neon and Supabase), 26 certificates with RSA-2048 and 4096 keys, P-256 and P-384 keys, and ECDSA and RSA signatures, together with what `openssl x509 -text` says about each. Every field that the parser gives is compared with it, and the issuer of each certificate must equal the subject of the next, byte for byte. `capture.py` makes the file (see its doc). It is a recording, not something that a later run reproduces.
- **Built certificates.** `testing.rs` builds a valid certificate from parts; each test breaks one part.
- **Cut and mutated.** A real certificate cut at every length is refused. A seeded generator cuts, flips, inserts, deletes, duplicates and overwrites bytes (40,000 in the normal run; `X509_MUTATIONS=N X509_SEED=S` for more), and nothing may panic or return a view outside the input.
- **System roots.** `x509-tests --ignored the_system_roots_all_parse` reads every certificate of a PEM bundle (`X509_ROOTS`, default `/etc/ssl/certs/ca-certificates.crt`). It is ignored in the normal run because it needs a bundle.
- **The verifier against OpenSSL.** `src/testdata/openssl-verify.txt` is what `openssl verify` said about each recorded chain: as recorded, with a wrong name, a second before it starts, a second after it ends, a signature byte changed in the first or the second certificate, and with another root. The verifier must say the same (accepted or refused) for all 56, and the right error for each. `openssl_verify.py` makes the file.
- **Built chains.** Chains of P-256 certificates, made and signed in the test, break one rule at a time: a CA flag, a key usage, a path length, a purpose, a limit.
- **Clients.** `src/tests/client.rs` has chains of a client, made in the test: good, expired, not valid yet, another root, a hole in the chain, another key's signature, each wrong purpose and name constraints. `../client/src/tests/client_auth.rs` connects `openssl s_client` with certificates that OpenSSL made to a server with `ClientRootVerifier`.
- **x509-limbo.** `src/testdata/limbo.txt` has 127 cases of [x509-limbo](https://github.com/C2SP/x509-limbo) (Apache-2.0), made by `limbo.py`: the rules and decisions below, name constraints and path building included. `X509_LIMBO=FILE x509-tests --ignored the_whole_limbo` runs the 9,769 cases of the whole suite that a server check can run (`limbo.py` writes the file), in about 4 seconds. Of those, 9,715 agree and 54 differ **for a reason that the test names**; a difference without a reason fails the test. All 9,572 BetterTLS cases agree (2,117 of the cases agree by a name constraint that refuses them, and 915 by being accepted). The 54 are choices: key identifiers are not required, the common name is not read, a root's own extensions are not read, no list of public suffixes, ML-DSA, and the like.
- **Controls.** `controls.py` plants 182 bugs, one at a time, and requires that exactly the named tests fail.

## Run

```
stack/test.sh x509
python3 -B stack/controls.py x509
```
