// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Tokens for a server outside Google Cloud, from the key file of a service account: the account signs a statement of
//! who it is and what it wants (a JWT, RFC 7523), and the token endpoint gives a token for it.

use crate::storage::safe;
use crate::token::fetch;
use crate::{json, Error, Token, Tokens};
use client::request::Request;
use client::url::Url;
use client::Roots;
use crypto::rsa::Hash;
use crypto::rsa_sign::PrivateKey;
use session::base64url::encode;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Reads and writes objects, and cannot change who may.
const SCOPE: &str = "https://www.googleapis.com/auth/devstorage.read_write";

/// In seconds, the longest that the endpoint takes.
const LASTS: u64 = 3600;

/// The statement is dated this many seconds back, for an endpoint whose clock is a little behind.
const BEHIND: u64 = 10;

/// What is used of a key file. It has no `Debug`, since it holds the key.
pub(crate) struct Account {
    email: String,
    key: PrivateKey,
    /// Which of the account's keys this is.
    key_id: String,
    endpoint: String,
    /// What the tokens are good for.
    scope: String,
}

impl Tokens {
    /// Of the service account whose key file (JSON) this is the text of. `roots` are the certificates to trust.
    ///
    /// The file is a password that does not end. On Google Cloud, use `of_this_machine` instead, which needs none.
    pub fn of_key_file(text: &str, roots: Option<Arc<Roots>>) -> Result<Tokens, Error> {
        Tokens::of_key_file_for(text, SCOPE, roots)
    }

    /// The same for another service than the storage: the tokens are good for `scope`, such as
    /// `https://www.googleapis.com/auth/cloud-platform`, and for what the account may do there.
    pub fn of_key_file_for(text: &str, scope: &str, roots: Option<Arc<Roots>>) -> Result<Tokens, Error> {
        let account = Account { scope: scope.to_string(), ..Account::read(text)? };
        Ok(Tokens::new(move || account.token(roots.clone())))
    }
}

impl Account {
    pub(crate) fn read(text: &str) -> Result<Account, Error> {
        let file = json(text.as_bytes()).ok_or(Error::BadKeyFile("it is not JSON".into()))?;
        let field = |name: &str| {
            let value = file.get(name).and_then(|v| v.as_str()).filter(|v| !v.is_empty());
            value.ok_or_else(|| Error::BadKeyFile(format!("it has no {name}")))
        };
        if field("type")? != "service_account" {
            return Err(Error::BadKeyFile("it is not the key of a service account".into()));
        }
        let endpoint = field("token_uri")?;
        if !Url::parse(endpoint).is_ok_and(|url| safe(&url)) {
            return Err(Error::BadKeyFile("its token_uri is not an https address".into()));
        }
        Ok(Account {
            email: field("client_email")?.to_string(),
            key: tls::pem::rsa_key(field("private_key")?).map_err(|e| Error::BadKeyFile(e.to_string()))?,
            key_id: field("private_key_id")?.to_string(),
            endpoint: endpoint.to_string(),
            scope: SCOPE.to_string(),
        })
    }

    /// The signed statement, at `now` in seconds since 1970. Whoever has it can get a token with it for an hour.
    pub(crate) fn statement(&self, now: u64) -> Result<String, Error> {
        let from = now.saturating_sub(BEHIND);
        let mut head = String::from(r#"{"alg":"RS256","typ":"JWT","kid":"#);
        ::json::quote(&self.key_id, &mut head);
        head.push('}');
        let mut claims = String::from(r#"{"iss":"#);
        ::json::quote(&self.email, &mut claims);
        // Only the endpoint that is named here can use it, so another one learns nothing of worth.
        claims.push_str(r#","aud":"#);
        ::json::quote(&self.endpoint, &mut claims);
        claims.push_str(r#","scope":"#);
        ::json::quote(&self.scope, &mut claims);
        claims.push_str(&format!(r#","iat":{from},"exp":{}}}"#, from.saturating_add(LASTS)));
        let signed = format!("{}.{}", encode(head.as_bytes()), encode(claims.as_bytes()));
        let signature = self.key.sign_pkcs1_v15(Hash::Sha256, signed.as_bytes());
        let signature = signature.map_err(|_| Error::NoToken("the key could not sign".into()))?;
        Ok(format!("{signed}.{}", encode(&signature)))
    }

    fn token(&self, roots: Option<Arc<Roots>>) -> Result<(Token, Duration), Error> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_err(|_| Error::NoToken("this machine's clock is before 1970".into()))?;
        // The statement has letters, digits, `-`, `_` and `.` only, which stand for themselves in a form.
        let form = format!("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion={}", self.statement(now.as_secs())?);
        let request = Request::new("POST", &self.endpoint).and_then(|r| r.header("Content-Type", "application/x-www-form-urlencoded"));
        fetch("the token endpoint", request.map(|r| r.body(form.as_bytes())), roots)
    }
}
