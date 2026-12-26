// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! A job that Google Cloud Scheduler starts: it sends a request to an address of the app at the times that are set
//! there. Anyone can send such a request, so the app has to check who did. The scheduler adds an ID token that Google
//! signed, if the schedule is made with a service account ("Add OIDC token").
//!
//! No I/O and no clock: the request, the keys and the time are arguments.
//! <https://docs.cloud.google.com/scheduler/docs/http-target-auth>

use auth::bearer;
use auth::id_token::{self, Expected, Failure, Issuer};
use auth::jwk::KeySet;
use http::request::Request;

/// Where Google publishes the keys for `check`. They change from time to time, so read them again when `check` says
/// `Failure::UnknownKey`, but not more often than every few minutes: a forged token can name a key that never was.
pub const KEYS: &str = "https://www.googleapis.com/oauth2/v3/certs";

/// Who may start the job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caller<'a> {
    /// The audience that is set for the schedule: the full address of this job. A token for another address, which
    /// whoever runs that address could pass on, is refused.
    pub audience: &'a str,
    /// The unique id of the service account, a number of about 21 digits. Not its email address: that can be given to
    /// another account once this one is deleted.
    pub account: &'a str,
}

/// Why a request was refused. For the log; the caller gets no more than a 401.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forged {
    /// No token, or not one.
    NoToken,
    /// Not signed by Google, or not for this address, or not for now.
    Token(Failure),
    /// A token that Google signed for somebody else.
    Account,
}

/// Whether `request` comes from the scheduler, at the time `now` (seconds since 1970). `keys` are those at `KEYS`.
///
/// Gives the name of this run, if the request has one: the schedule and its time. The scheduler sends the same again
/// when it got no good answer, so `Once` can tell whether the run was done.
pub fn check(request: &Request, keys: &KeySet, now: u64, caller: &Caller<'_>) -> Result<Option<String>, Forged> {
    let token = bearer::token(request).map_err(|_| Forged::NoToken)?;
    let expected = Expected {
        issuer: Issuer::OneOf(&["https://accounts.google.com", "accounts.google.com"]),
        client_id: caller.audience,
        nonce: None,
        leeway: 30,
        max_age: None,
        // These tokens name the account a second time, in `azp`.
        authorized_parties: &[caller.account],
    };
    let token = id_token::verify(keys, token, now, &expected).map_err(Forged::Token)?;
    if token.subject() != caller.account {
        return Err(Forged::Account);
    }
    let field = |name| request.header(name);
    Ok(field("X-CloudScheduler-JobName").zip(field("X-CloudScheduler-ScheduleTime")).map(|(name, time)| format!("{name} {time}")))
}
