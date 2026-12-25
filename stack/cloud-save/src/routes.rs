// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The saves of a `Folder` for the people who sign in to your server.
//!
//! | Request | Answer |
//! |---|---|
//! | `GET /saves` | the slots and their versions |
//! | `GET /saves/SLOT` | the versions of one slot |
//! | `GET /saves/SLOT/ID` | the bytes of one version, with `Content-Digest` |
//! | `PUT /saves/SLOT` | saves the body; needs `Save-Seen` and `Content-Digest` |
//! | `DELETE /saves/SLOT` | removes the versions in `Save-Seen` |
//!
//! The person is always the one that `who` names for the request, never part of
//! the address, so there is no address for another person's save. An answer
//! that is no success holds an error as JSON (`crate::Error`).

use crate::folder::Folder;
use crate::{wire, Error, Id, Saves, Slot, Version};
use http::request::Request;
use http::response::Response;
use http::router::Router;
use json::Value;
use server::{fallible, Call, Failure, Handler};
use session::cookie::Cookies;
use session::signed::{self, Keys, Policy};
use session::store::Store;
use std::sync::Arc;

type Answer = Result<Response, Error>;

/// Adds the routes to `router`. `who` gives the id of the account that is signed
/// in on a request, such as `by_session`.
pub fn routes(router: Router<Handler>, folder: Arc<Folder>, who: impl Fn(&Call) -> Option<String> + Send + Sync + 'static) -> Router<Handler> {
    let who = Arc::new(who);
    let on = |answer: fn(&Call, &dyn Saves) -> Answer| {
        let (folder, who) = (Arc::clone(&folder), Arc::clone(&who));
        fallible(move |call: &Call| {
            let person = who(call).ok_or(Error::NotSignedIn);
            let answer = person.and_then(|person| answer(call, &folder.of(&person)?));
            finish(answer)
        })
    };
    router
        .route("GET", "/saves", on(list))
        .route("GET", "/saves/:slot", on(versions))
        .route("GET", "/saves/:slot/:id", on(load))
        .route("PUT", "/saves/:slot", on(save))
        .route("DELETE", "/saves/:slot", on(delete))
}

/// The account in the session that a request's cookie `name` holds, as
/// `session` keeps it: the cookie's payload is the id of a session in
/// `sessions`. `clock` gives the seconds since 1970.
pub fn by_session(
    keys: Keys,
    name: &str,
    policy: Policy,
    sessions: Arc<dyn Store>,
    clock: fn() -> u64,
) -> impl Fn(&Call) -> Option<String> + Send + Sync + 'static {
    let name = name.to_string();
    move |call: &Call| {
        let now = clock();
        let cookie = signed::read(&keys, &name, &Cookies::from_request(call.request), now, &policy).ok()?;
        let id = String::from_utf8(cookie.payload).ok()?;
        sessions.get(&id, now).map(|session| session.user)
    }
}

fn finish(answer: Answer) -> Result<Response, Failure> {
    let response = match answer {
        Ok(response) => response,
        Err(error) => {
            if let Error::Unavailable(_) | Error::Damaged = error {
                eprintln!("cloud_save: {error}");
            }
            let (status, body) = wire::write_error(&error);
            let response = json_answer(status, body)?;
            if status == 401 { response.header("WWW-Authenticate", "Bearer realm=\"saves\"")? } else { response }
        }
    };
    Ok(response.header("Cache-Control", "no-store")?.header("X-Content-Type-Options", "nosniff")?)
}

fn json_answer(status: u16, body: String) -> Result<Response, Failure> {
    let mut response = Response::new(status).header("Content-Type", "application/json")?;
    response.body = body.into_bytes();
    Ok(response)
}

fn success(entries: Vec<(&str, Value)>) -> Answer {
    json_answer(200, wire::body(entries)).map_err(|Failure(why)| Error::Unavailable(why.to_string()))
}

fn slot<'a>(call: &'a Call) -> Result<&'a str, Error> {
    call.param("slot").ok_or(Error::BadName)
}

/// The one field called `name`: two of them could be read in two ways.
fn only<'a>(request: &'a Request, name: &str) -> Result<&'a str, Error> {
    let mut fields = request.headers.iter().filter(|(field, _)| field.eq_ignore_ascii_case(name));
    match (fields.next(), fields.next()) {
        (Some((_, value)), None) => Ok(value),
        _ => Err(Error::Refused(format!("the request needs one {name} field"))),
    }
}

fn seen(request: &Request) -> Result<Vec<Id>, Error> {
    wire::read_seen(only(request, wire::SEEN)?).ok_or_else(|| Error::Refused(format!("{} is not a list of versions", wire::SEEN)))
}

fn list(_: &Call, saves: &dyn Saves) -> Answer {
    let slots = saves.list()?;
    let slot = |slot: &Slot| {
        Value::Object(vec![("name".to_string(), Value::String(slot.name.clone())), ("versions".to_string(), wire::versions(&slot.versions))].into())
    };
    success(vec![("slots", Value::Array(slots.iter().map(slot).collect()))])
}

fn versions(call: &Call, saves: &dyn Saves) -> Answer {
    let versions: Vec<_> = saves.load(slot(call)?)?.into_iter().map(|version| version.info).collect();
    success(vec![("versions", wire::versions(&versions))])
}

fn load(call: &Call, saves: &dyn Saves) -> Answer {
    let versions = saves.load(slot(call)?)?;
    let Some(Version { bytes, .. }) = versions.into_iter().find(|version| Some(version.info.id.as_str()) == call.param("id")) else {
        return Ok(Response::text(404, "no such version"));
    };
    let digest = wire::digest(&bytes)?;
    let mut response = Response::new(200)
        .header("Content-Type", "application/octet-stream")
        .and_then(|response| response.header(wire::DIGEST, &digest))
        .map_err(|_| Error::Unavailable("a header was refused".into()))?;
    response.body = bytes;
    Ok(response)
}

fn save(call: &Call, saves: &dyn Saves) -> Answer {
    let seen = seen(call.request)?;
    if !wire::digest_fits(only(call.request, wire::DIGEST)?, call.body) {
        return Err(Error::Refused("the body is not what Content-Digest says".into()));
    }
    let saved = saves.save(slot(call)?, call.body, &seen)?;
    success(vec![("id", Value::String(saved.id.to_string())), ("versions", wire::versions(&saved.versions))])
}

fn delete(call: &Call, saves: &dyn Saves) -> Answer {
    let left = saves.delete(slot(call)?, &seen(call.request)?)?;
    success(vec![("versions", wire::versions(&left))])
}
