//! SCRAM-SHA-256, the client side (RFC 5802, with the SHA-256 and the
//! `SCRAM-SHA-256` name from RFC 7677), as PostgreSQL uses it (docs:
//! "SASL Authentication", "SCRAM-SHA-256 Authentication").
//!
//! The exchange, with `|` for the three steps:
//! - the client sends `n,,n=,r=NONCE` (the user name is empty because
//!   PostgreSQL takes it from the start-up message, as libpq does). `n,,` says
//!   that there is no channel binding; over TLS it is `y,,` or
//!   `p=tls-server-end-point,,` (see `binding`);
//! - the server answers `r=NONCE+SERVER,s=SALT,i=COUNT`;
//! - the client sends `c=biws,r=NONCE+SERVER,p=PROOF`, where `c=` is the
//!   base64 of the same `n,,`, `y,,` or `p=...,,` and of the binding's hash;
//! - the server answers `v=SIGNATURE`, or `e=REASON`.
//!
//! What it keeps, each with a test:
//! - the server's nonce must begin with ours and add to it, or an old answer
//!   could be replayed;
//! - the iteration count has an upper limit, set by the caller and checked
//!   before any hashing, so a server cannot keep us busy;
//! - the server's signature is verified, in constant time. Without this a
//!   server that never knew the password could say "welcome". `Scram`
//!   only reports success from `verify`;
//! - the salt and the signature must be canonical base64 of sensible size;
//! - what the client said about channel binding is under the proof, so nobody
//!   on the way can change it.
//!
//! Not done: SASLprep (RFC 4013, RFC 7613). The password goes in as its
//! UTF-8 bytes. For an ASCII password that is the same thing. A password
//! with characters that SASLprep would change (for example a no-break space
//! or a compatibility form) is not normalized, so the proof differs from the
//! server's and the sign-in fails with `28P01`, never with a wrong success.

use crate::base64;
use crate::binding::ChannelBinding;
use crate::error::Error;
use crypto::{ct, hmac_sha256, sha256};

/// The mechanism name that goes in `SASLInitialResponse`.
pub const MECHANISM: &str = "SCRAM-SHA-256";

/// The same with channel binding.
pub const MECHANISM_PLUS: &str = "SCRAM-SHA-256-PLUS";

/// The largest salt we accept, in bytes. PostgreSQL uses 16.
const MAX_SALT: usize = 256;

/// `Hi` of RFC 5802 section 2.2: PBKDF2 with HMAC-SHA-256, one 32-byte block.
pub fn pbkdf2_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let mut out = [0u8; 32];
    // `Hi` with i = 0 would be U(1) alone; crypto refuses 0, and so must we.
    if crypto::pbkdf2_sha256(password, salt, iterations.max(1), &mut out).is_err() {
        unreachable!("one or more iterations and 32 bytes of output are always accepted");
    }
    out
}

/// The client after it sent the first message.
#[derive(Debug)]
pub struct Scram {
    nonce: String,
    first_bare: String,
    binding: ChannelBinding,
}

/// The client after it sent the proof: what it expects the server to say.
#[derive(Debug)]
pub struct Awaiting {
    signature: [u8; 32],
}

/// `=` and `,` in a name are written `=3D` and `=2C` (RFC 5802 section 5.1).
fn escape_name(name: &str) -> String {
    name.replace('=', "=3D").replace(',', "=2C")
}

impl Scram {
    /// Starts an exchange. `nonce` must be printable ASCII without `,` (use
    /// `base64::encode` of random bytes). Returns the first message.
    pub fn start(username: &str, nonce: &str, binding: ChannelBinding) -> (Scram, String) {
        let first_bare = format!("n={},r={}", escape_name(username), nonce);
        let message = format!("{}{first_bare}", binding.header());
        (Scram { nonce: nonce.to_string(), first_bare, binding }, message)
    }

    /// Reads the server's first message and answers it: the final message
    /// with the proof, and what the server must sign.
    pub fn respond(self, server_first: &str, password: &[u8], max_iterations: u32) -> Result<(Awaiting, String), Error> {
        let mut parts = server_first.split(',');
        let nonce = parts.next().and_then(|p| p.strip_prefix("r=")).ok_or(Error::Auth("the server's first message has no nonce"))?;
        let salt = parts.next().and_then(|p| p.strip_prefix("s=")).ok_or(Error::Auth("the server's first message has no salt"))?;
        let count = parts.next().and_then(|p| p.strip_prefix("i=")).ok_or(Error::Auth("the server's first message has no iteration count"))?;
        // Anything after the count is an extension we do not know. A
        // mandatory one starts with `m=`, and the standard says to fail then.
        if parts.any(|p| p.starts_with("m=")) {
            return Err(Error::Auth("the server needs an extension this client does not have"));
        }
        // RFC 5802 section 5.1: the server's nonce is ours with more after it.
        if nonce.len() <= self.nonce.len() || !nonce.starts_with(&self.nonce) {
            return Err(Error::Auth("the server's nonce does not begin with ours"));
        }
        if nonce.bytes().any(|b| !(0x21..=0x7e).contains(&b)) {
            return Err(Error::Auth("the server's nonce has characters that are not allowed"));
        }
        if count.is_empty() || count.len() > 10 || !count.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Error::Auth("the iteration count is not a number"));
        }
        let iterations: u32 = count.parse().map_err(|_| Error::Auth("the iteration count is too large"))?;
        if iterations == 0 {
            return Err(Error::Auth("the iteration count is zero"));
        }
        if iterations > max_iterations {
            return Err(Error::Auth("the server asks for more iterations than the limit"));
        }
        let salt = base64::decode(salt).filter(|s| !s.is_empty() && s.len() <= MAX_SALT).ok_or(Error::Auth("the salt is not valid"))?;

        let salted = pbkdf2_sha256(password, &salt, iterations);
        let client_key = hmac_sha256(&salted, b"Client Key");
        let stored_key = sha256(&client_key);
        let without_proof = format!("c={},r={nonce}", base64::encode(&self.binding.input()));
        let auth_message = format!("{},{},{}", self.first_bare, server_first, without_proof);
        let client_signature = hmac_sha256(&stored_key, auth_message.as_bytes());
        let mut proof = client_key;
        for (p, s) in proof.iter_mut().zip(client_signature.iter()) {
            *p ^= s;
        }
        let server_key = hmac_sha256(&salted, b"Server Key");
        let signature = hmac_sha256(&server_key, auth_message.as_bytes());
        let message = format!("{without_proof},p={}", base64::encode(&proof));
        Ok((Awaiting { signature }, message))
    }
}

impl Awaiting {
    /// Checks the server's last message. Only `Ok` means that the server
    /// knows the password.
    pub fn verify(self, server_final: &str) -> Result<(), Error> {
        if server_final.starts_with("e=") {
            return Err(Error::Auth("the server refused the proof"));
        }
        let given = server_final.strip_prefix("v=").ok_or(Error::Auth("the server's last message has no signature"))?;
        // An extension may follow after a comma (RFC 5802 section 7); it is not ours to read.
        let given = given.split(',').next().unwrap_or("");
        let given = base64::decode(given).ok_or(Error::Auth("the server's signature is not valid base64"))?;
        if ct::eq(&given, &self.signature) {
            Ok(())
        } else {
            Err(Error::Auth("the server's signature is wrong: it may not know the password"))
        }
    }
}
