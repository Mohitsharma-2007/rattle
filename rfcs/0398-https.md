- Start date: 2026-12-19
- RFC PR: #398
- Tracking issue: #271 (part of #69)

# Summary

Give the Rattle back end HTTPS in small steps. Each step is one reviewable pull request, and the cryptography is written against a specification in AnTT. The target is a TLS 1.3 server only: X25519 key exchange, ChaCha20-Poly1305 first and AES-128-GCM second, an ECDSA P-256 signature, no resumption, no 0-RTT, no client certificates. Binding to OpenSSL stays a fallback, not the plan. Until the work is done, users put a reverse proxy in front.

# Read this first

**Nothing homemade should face the internet before an outside review, whatever our tests say.** Tests and proofs in this repository show that code matches a specification and some test vectors. They do not show that the code is free of timing leaks, and Rattle cannot say anything about timing today. Every README of the new crates must say so, and the first release of HTTPS must be called experimental until someone outside the project has reviewed it.

# Motivation

Without HTTPS, `stack/server` cannot face the internet, and `stack/client` refuses `https://` URLs. That is the main thing keeping Rattle's back end from real use. Rattle's point is proofs, and a TLS layer that is a thin wrapper around a C library would be the one big part of a server with no proof at all.

TLS in one paragraph. Client and server agree on a secret over an open wire (key exchange: each side makes a short-lived key pair and combines its private key with the other's public key). The server proves who it is by signing the handshake with the key from its certificate (signature). All later data is encrypted and tamper-checked in one step by an AEAD cipher. A hash and a key-derivation function (HKDF) turn the shared secret into the keys. TLS itself is the state machine and the byte formats around these four jobs.

# Guide-level explanation

```rust
let tls = TlsConfig::from_pem(&fs::read("fullchain.pem")?, &fs::read("key.pem")?)?;
serve_with(listener, router, Options { tls: Some(tls), ..Options::default() })?;
```

`serve` stays as it is. Handlers do not change, but `Call` gains `is_secure()` so a handler can build redirects and cookies correctly. A crate uses only the crates before it in `stack/test.sh`:

| Crate | Content | I/O |
|---|---|---|
| `crypto` | hashes, HMAC, HKDF, ChaCha20-Poly1305, X25519, ECDSA P-256 signing, constant-time compare, OS random | only `random` |
| `tls` | the TLS 1.3 server as a state machine: bytes in, bytes out, no sockets | none |
| `server` | gives each connection to `tls` first, then to `http` | sockets |

`server::handle` already takes `impl Read + Write`, so a TLS stream that wraps a socket fits without changing the HTTP code. The client keeps refusing `https://` until it can check certificates (see Drawbacks).

**What to do today.** Put a reverse proxy that ends TLS in front: Caddy, nginx, or the load balancer of your cloud provider. Bind the Rattle server to `127.0.0.1` or a private network, never to a public address. Turn on HSTS at the proxy. Do not write TLS, key exchange or signature code in an app. This goes into `stack/server/README.md` and `stack/cloud/README.md` as the first PR, before any code.

# Reference-level explanation

## 1. What the repository has

| Need | Where | State |
|---|---|---|
| Hash, HMAC, constant-time compare | Row `lib-crypto-hash` (#243) is "No". Open pull request #385: SHA-256, SHA-512, HMAC-SHA-256 and `ct::eq`, tested on FIPS 180-4 and RFC 4231 vectors, not proved | Being built |
| Secure random | `os::linux::getrandom` with a contract and a hand proof: `rattle/library/std/src/os/linux.rt:2584`, proof in `rattle/library/std/proofs/System/Linux/Wrappers.antt:16194`. Row `lib-random` (#242) is "No" | Usable from `.rt`. `stack/` (plain Rust, `std` only) would read `/dev/urandom` |
| Big numbers | Only float and formatting limbs: `rattle/library/core/src/num/elementary/nearest/limbs.rt`. Intrinsics `overflowing_add` and `carrying_mul_add` in `rattle/library/core/src/intrinsics.rt` | No field arithmetic |
| Math for specs | Mathlib port in `antt/mathlib`. The group law of Weierstrass curves over any field, with the `add_comm_group` instance and no `sorry`, is in `AlgebraicGeometry/EllipticCurve/Affine/Point.antt` (line 2552), also for Jacobian points in `Jacobian/Point.antt`. `ZMod` is in `Data/ZMod/Basic.antt`. There is **no Montgomery curve**, so the X25519 spec defines its own ladder over `ZMod` | P-256 spec can build on it. X25519 spec is new work |
| Assembly | `asm fn`: x86-64 machine code proved equal to a Rattle reference ([README](../rattle/logic/assembly/README.md)). AES-NI, SHA-NI and carry-less multiply are modeled in `x86-model/x86/antt/X86/Arith/Crypto/` | Fast paths can be proved |
| A protocol proved against a grammar | `rattle/examples/http/`: grammar in AnTT, a reader, theorems `head_reads` and `one_head` | Template for TLS formats |

Pull request #385 brings SHA-2, HMAC and a constant-time compare as a tested first rung. Step 1 below adds on top of it the incremental hasher that TLS needs for its transcript, HKDF and the AnTT specification, and writes no second SHA-256.

## 2. What exists elsewhere

| Project | What is proved (from its README) | License |
|---|---|---|
| [HACL\*](https://github.com/hacl-star/hacl-star) | Memory safety, functional correctness and "secret independence" (no branching on secrets) for ChaCha20, Poly1305, Curve25519, Ed25519, AES-GCM, SHA-2, HMAC, HKDF. In maintenance mode | Apache-2.0, generated C also MIT |
| [miTLS](https://github.com/project-everest/mitls-fstar) | A verified TLS 1.3 implementation in F\*, "in-progress port" | [Apache-2.0](https://raw.githubusercontent.com/project-everest/mitls-fstar/master/LICENSE) |
| [EverParse](https://github.com/project-everest/everparse) | Verified parser generator, used for TLS and QUIC message formats | Apache-2.0 |
| [Fiat-Crypto](https://github.com/mit-plv/fiat-crypto) | Rocq proofs that generated field arithmetic is correct; the C output is tested with BoringSSL's test suite | MIT, Apache-2.0 or BSD-1 |
| [s2n-bignum](https://github.com/awslabs/s2n-bignum) | x86-64 and Arm machine code with a HOL Light proof per function against a math spec; built for constant time; used by AWS-LC ([aws-lc-verification](https://github.com/awslabs/aws-lc-verification)) | Apache-2.0, ISC or MIT-0 |
| [libcrux](https://github.com/cryspen/libcrux) | Rust, with `hax` and F\* proofs for parts, and HACL\* code; pre-release | Apache-2.0 (and MIT file) |
| [rustls](https://github.com/rustls/rustls) | Not proved. Crypto is replaceable through its `CryptoProvider` (default `aws-lc-rs`, also `ring`) | Apache-2.0, MIT or ISC |
| [graviola](https://github.com/ctz/graviola) | Rust crypto for rustls using s2n-bignum assembly, "formally proven" upstream; layers `low`, `mid`, `high` | Apache-2.0, ISC or MIT-0 |

Test material: the [RFC 8448](https://www.rfc-editor.org/rfc/rfc8448.html) handshake traces (the simple trace selects `13 01`, AES-128-GCM, and its HelloRetryRequest trace uses P-256, so a ChaCha-only server cannot replay them whole), the vectors in RFC 8439, 7748, 5869, 6979 and 4231, and [Wycheproof](https://github.com/C2SP/wycheproof) (Apache-2.0, may be copied with its notice; covers ChaCha20-Poly1305, X25519, ECDSA, HKDF and HMAC). [tlsfuzzer](https://github.com/tlsfuzzer/tlsfuzzer) is GPL-2.0: run it from outside in CI, never copy it in.

## 3. The smallest useful server

- [RFC 9846](https://www.rfc-editor.org/rfc/rfc9846.html) (July 2026) is TLS 1.3 now and obsoletes RFC 8446. Section 9.1: a compliant application MUST implement `TLS_AES_128_GCM_SHA256`, SHOULD implement `TLS_CHACHA20_POLY1305_SHA256`; MUST support ECDSA with P-256, two RSA signatures and key exchange with P-256; SHOULD support X25519. So a server with ChaCha20 and X25519 only is not strictly compliant, but can still serve the clients that offer both.
- Certificates. [CA/Browser Forum Baseline Requirements 6.1.5](https://cabforum.org/working-groups/server/baseline-requirements/requirements/#615-key-sizes) allow RSA (2048 bits or more) and ECDSA on P-256, P-384 or P-521, and "No other algorithms or key sizes are permitted". **A public CA cannot issue an Ed25519 certificate.** Let's Encrypt issues [ECDSA with 256 or 384 bits](https://letsencrypt.org/2026/12/03/crypto-algorithms) and recommends that clients ask for 384.
- Chrome will [stop trusting CA keys on P-256 from 15 March 2027](https://blog.google/security/keeping-https-connections-safe-in-chrome/). The [Chrome Root Program post](https://groups.google.com/a/ccadb.org/g/public/c/E4M_IG6VT_o) says leaf keys are not affected "at this time". So P-256 signing is right today, but P-384 (`ecdsa_secp384r1_sha384`, needs SHA-384) may be wanted soon. The signature code is written to be generic over the curve.
- Browsers. A [Chrome 131 capture at SSL Labs](https://www.ssllabs.com/ssltest/viewClient.html?key=173&name=Chrome&platform=Win%2010&version=131) lists `TLS_CHACHA20_POLY1305_SHA256` (0x1303) among the offered suites, and [Can I use](https://caniuse.com/chacha20-poly1305) shows ChaCha20-Poly1305 for TLS in Chrome, Edge, Firefox and Safari. For Firefox and Safari we have no primary source that the TLS 1.3 suite is offered by default. The interop test in step 7 decides, and AES-128-GCM (step 9) comes before any claim of "works with every browser".
- Key shares. [RFC 10024](https://www.rfc-editor.org/rfc/rfc10024.html) defines the hybrid post-quantum group `X25519MLKEM768` (0x11EC). [OpenSSL 3.5](https://openssl-library.org/news/openssl-3.5-notes) sends key shares for it and for plain X25519, but [Go's documentation](https://pkg.go.dev/crypto/tls) says that its default client sends a P-384 share beside it, and none for plain X25519. So some clients send no share we can use, and the server **must implement HelloRetryRequest** (RFC 9846, section 4.2.4). RFC 9846 also forbids reusing a key share across connections, so each connection makes a fresh X25519 key.

| Part | Choice | Why |
|---|---|---|
| Key exchange | X25519 ([RFC 7748](https://www.rfc-editor.org/rfc/rfc7748)) | Simple ladder; P-256 key exchange can follow from the ECDSA arithmetic |
| AEAD | ChaCha20-Poly1305 ([RFC 8439](https://www.rfc-editor.org/rfc/rfc8439)) first, AES-128-GCM second | ChaCha is add, rotate, xor: no tables to leak through the cache. AES needs AES-NI and carry-less multiply, or a slow bitsliced code. RFC 9846 5.5 says a ChaCha record counter wraps before any safety limit, so no key update is needed |
| Signature | ECDSA P-256, signing only, nonce by [RFC 6979](https://www.rfc-editor.org/rfc/rfc6979) | No client certificates, so no verifying. The nonce comes from HMAC, so a failing random source cannot leak the key |
| Hash and KDF | SHA-256, HKDF ([RFC 5869](https://www.rfc-editor.org/rfc/rfc5869)) | |
| Left out | TLS 1.2, resumption, 0-RTT, client certificates, RSA, SHA-384 suites, post-quantum groups | Each can be a later RFC |

The server needs no X.509 parser. It sends the chain from the PEM file as opaque bytes and reads only the private key. A client is a much larger job (chain building, names, trust roots, RSA verification) and is not part of this RFC.

## 4. The plan

One pull request per row, in this order. Size: S small, M medium, L large.

| # | Step | Proved | Only tested | Size |
|---|---|---|---|---|
| 0 | Docs: reverse-proxy advice. `CODEOWNERS` entries for `/stack/crypto/` and `/stack/tls/` | n/a | n/a | S |
| 1 | `crypto`: on top of #385, incremental SHA-256 that can be copied, HKDF and `HKDF-Expand-Label`. AnTT specs of SHA-256, HMAC and HKDF | Port equals spec (two rungs, as `rattle-json`) | FIPS 180-4, RFC 4231 and 5869, Wycheproof | S |
| 2 | `crypto::random`: `/dev/urandom` now, `getrandom` once `.rt`. Joins #242 | Contract: fills the buffer or fails | Failure paths | S |
| 3 | ChaCha20, Poly1305, AEAD | Block function equals spec; Poly1305 limbs equal arithmetic mod 2^130-5; open undoes seal | RFC 8439, Wycheproof | M |
| 4 | X25519: field mod 2^255-19, ladder, all-zero-output check. New AnTT spec of the ladder over `ZMod` | Field operations and ladder equal spec | RFC 7748, Wycheproof | L |
| 5 | ECDSA P-256 signing: field and scalar field, complete addition formulas, RFC 6979, DER output. Spec on Mathlib's `Affine.Point` | Group operations equal spec; signatures verify under the spec's verifier | RFC 6979, Wycheproof, OpenSSL | L |
| 6 | `tls` formats: grammar of records, ClientHello, ServerHello and extensions in AnTT, reader proved against it, as in `examples/http` | `reads` and `one_reading` theorems; no read past the input | RFC 8448 bytes, fuzzing | M |
| 7 | `tls` state machine: key schedule, HelloRetryRequest, server flight, `Finished`, alerts, record protection | Key schedule equals RFC 9846 section 7 written in AnTT | RFC 8448 parts, tlsfuzzer, `openssl s_client`, curl, Chrome, Firefox, Safari | L |
| 8 | `server`: `serve_with`, `TlsConfig::from_pem`, handshake timeout, `is_secure`; `notes` over HTTPS in the `cloud` smoke test | nothing new | end to end over loopback | M |
| 9 | AES-128-GCM (constant-time software or `asm fn` with AES-NI and carry-less multiply), then P-256 key exchange | `asm fn` equals a Rattle reference, using the x86 model's `Aes.antt` | RFC 8448 whole trace, Wycheproof | L |
| 10 | Port `stack/crypto` to `.rt` and attach the proofs of steps 1 to 5 to the real code | whole chain | same tests | L |

Steps 1 to 5 each stand alone (session ids, signed cookies, `lib-crypto-hash`), so the plan loses nothing if it stops after any of them. The first usable HTTPS comes after step 8 and is tested, not proved.

**What "proved" can mean here:**

- **Functional correctness:** the code computes what the spec says for all inputs. AnTT can do this today. HACL\* and s2n-bignum prove the same.
- **Memory safety and no panics:** comes with the language once the code is `.rt` and proved. Before that it is rustc's job.
- **Constant time:** not provable today. The README's open questions say Rattle cannot show timing properties, [`assembly/README.md`](../rattle/logic/assembly/README.md) says "Nothing defines constant time yet", and the x86 model's [`CLAIM.md`](../x86-model/x86/docs/CLAIM.md) is "silent on side channels". A theorem needs a new definition (the addresses an `asm fn` touches at each step) and a proof that runs differing only in secrets touch the same ones. That is a separate RFC. Until then, secret-handling code avoids secret-dependent branches and indexes, a timing test runs in CI, and we call it "tested".
- **Protocol security:** no one here proves TLS 1.3 itself secure. We prove that our code matches the formulas and formats of the RFC.
- **The spec:** a proof against a wrong spec is worthless, so each AnTT spec also runs on the RFC vectors, as `examples/http/grammar/src/Examples.antt` does.

# Soundness and the trusted base

No new axioms. New trusted items, each added to [the threat model](../rattle/docs/THREAT_MODEL.md) in the PR that adds it: the kernel's random numbers; the sockets (already trusted); the AnTT specs (checked on vectors, not by a theorem); the timing of the compiled code (not covered). An `asm fn` relies on the processor model as every `asm fn` does. Until step 10, `stack/` is built by rustc and no proof holds for the binary.

Process risk: `/stack/` has no owner in `.github/CODEOWNERS`, so the merge bot may merge a green PR there on its own. Weak tests can pass a subtly wrong cipher. Step 0 puts an owner on the two crypto paths so a person reads every diff.

# Drawbacks

- **Homemade crypto.** The standing advice is not to write it. Our defenses are a specification, public vectors, outside tools (OpenSSL, curl, tlsfuzzer) and a tiny set of algorithms. They are no guarantee, and the first release will have had far less scrutiny than rustls or OpenSSL.
- **Side channels.** A timing leak in ECDSA signing can reveal the private key. Mitigations: complete formulas, no table lookups on secrets, a timing test, a note in `SECURITY.yaml`. The risk stays.
- **Size.** Steps 4, 5, 7, 9 and 10 are large, and the proofs of steps 4 and 5 are the hardest part.
- **No HTTPS client** after this RFC, so no calls from a Rattle service to other HTTPS services. The profile will also have to widen (P-384 leaves, post-quantum groups).

# Alternatives

- **Bind to OpenSSL, BoringSSL or aws-lc through FFI.** Fast, and the best-tested code. But a C call "takes its declared contract as an axiom, and no theorem covers the resulting executable" (`README.md`, open questions), it adds a C build to a C-free toolchain, and TLS would be the least proved part of the stack. Fine as a marked, optional escape hatch.
- **Re-prove s2n-bignum's assembly in AnTT** against the x86 model. It could shorten steps 4 and 5 a lot. It needs a spike on X25519 first and a license check (Apache-2.0, ISC or MIT-0 allows it).
- **Do nothing.** Users keep a proxy. This is a fine answer for many deployments, and why step 0 comes first.

# Prior art

See the table in section 2. The common lesson: prove the arithmetic and the parsers, test the state machine hard, keep the list of algorithms short, and keep crypto and protocol apart.

# Unresolved questions

For the maintainer:

1. Is an optional FFI to a C library acceptable, so users get HTTPS early even if unproved? Or never?
2. First release: ChaCha20 only (browser evidence above, not strictly compliant) or wait for AES-128-GCM and P-256 key exchange?
3. Where does the code live: `stack/crypto` in the Rust dialect now, as the rest of the stack, or straight in `.rt` with proofs?
4. May `/stack/crypto/` and `/stack/tls/` get an owner, and who reviews?
5. Is the s2n-bignum spike wanted?
6. Is a separate RFC on a timing theorem for `asm fn` wanted? Until then, may a README say "tested constant time"?
7. Post-quantum (X25519MLKEM768) and P-384: in this RFC or later?

# Revisions

- 2026-12-19: first draft.
