// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Google Cloud Storage: get, put, head and delete an object over its JSON API, with a short-lived access token.
//!
//! `token` gets the tokens and keeps each until it is about to end, `service_account` gets them with a key file
//! outside Google Cloud, `storage` sends the requests, and `checksum` is the CRC32C that both sides compare.
//!
//! What it keeps, tested in `tests.rs`:
//!
//! - a token is never printed, by `Debug` or in an error, and goes out over TLS or to this machine only;
//! - the same holds for an account's key and what it signs, which is good for one address, one scope and one hour;
//! - a token is replaced before it ends, and once when the service refuses it; many threads cause one renewal;
//! - an object that arrives cut or changed is an error on both ways, by its CRC32C;
//! - an object's name cannot reach another object, bucket or query;
//! - a write can be made to fail when somebody else wrote in the meantime.

pub mod checksum;
mod service_account;
pub mod storage;
pub mod token;

pub use storage::{Bucket, Info, Object};
pub use token::{Token, Tokens};

use std::fmt;

/// Why something was not done. No text in it is or holds a token or a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The name of the bucket or the object, or the address, is not one that is used here. Says why.
    BadName(&'static str),
    /// The object is larger than `Options::max_body`.
    TooLarge,
    /// No token could be had. Says why.
    NoToken(String),
    /// The key file of a service account cannot be used. Says why.
    BadKeyFile(String),
    /// The service refused the token, and a new one too.
    TokenRefused,
    /// The account may not do this. The service also says so for some things that do not exist.
    Forbidden,
    /// There is no such object, or no such bucket.
    NotFound,
    /// The object is not of the generation that the write asked for.
    Changed,
    /// The data that arrived is not the data that is stored, or the answer to a write does not say that the service
    /// stored what was sent.
    Damaged,
    /// Any other refusal: its status, and the reason in one word if there is one. For 429 and from 500 on, the same
    /// request may work after a while.
    Service(u16, String),
    /// No answer, or not one that can be read. Whether a write or a delete was done is not known.
    Connection(client::Error),
    /// The answer is not what the service sends. Whether a write was done is not known.
    Unreadable,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadName(why) => f.write_str(why),
            Error::TooLarge => f.write_str("the object is too large"),
            Error::NoToken(why) => write!(f, "no access token: {why}"),
            Error::BadKeyFile(why) => write!(f, "the key file cannot be used: {why}"),
            Error::TokenRefused => f.write_str("the service refused the access token"),
            Error::Forbidden => f.write_str("the account may not do this"),
            Error::NotFound => f.write_str("no such object or bucket"),
            Error::Changed => f.write_str("the object was changed in the meantime"),
            Error::Damaged => f.write_str("the object arrived cut or changed"),
            Error::Service(status, reason) => write!(f, "the service answered {status} {reason}"),
            Error::Connection(error) => write!(f, "no answer: {error:?}"),
            Error::Unreadable => f.write_str("the answer cannot be read"),
        }
    }
}

impl std::error::Error for Error {}

fn json(body: &[u8]) -> Option<json::Value> {
    json::decode(std::str::from_utf8(body).ok()?).ok()
}

#[cfg(test)]
mod tests;
