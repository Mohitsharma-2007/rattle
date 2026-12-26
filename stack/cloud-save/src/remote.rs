// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The saves of the person who is signed in to your server, from the app.

use crate::{check_slot, id_of, wire, Error, Id, Info, Saved, Saves, Slot, Version, MAX_BYTES, MAX_VERSIONS};
use client::request::Request;
use client::url::Url;
use client::{Options, Response};
use json::Value;
use std::net::IpAddr;

/// How often `load` starts again when another device changes the slot between
/// its requests.
const TRIES: usize = 3;

/// The routes of `crate::routes`, for one person.
pub struct Remote {
    /// With no slash at the end.
    address: String,
    /// The field that says who is signed in. It is in no error and has no `Debug`.
    credential: (String, String),
    options: Options,
}

impl Remote {
    /// The saves at `address`, where the routes are (`https://game.example`).
    /// `credential` is the field that shows the server who is signed in:
    /// `("Cookie", "__Host-session=...")` or `("Authorization", "Bearer ...")`.
    /// It is a secret, so plain `http://` is only taken for this machine.
    pub fn new(address: &str, credential: (&str, &str), options: Options) -> Result<Remote, Error> {
        let url = Url::parse(address).map_err(|error| Error::Refused(format!("{error:?}")))?;
        let here = url.host == "localhost" || url.host.parse::<IpAddr>().is_ok_and(|address| address.is_loopback());
        if !url.secure && !here {
            return Err(Error::Refused("the saves of a person go over https:// only".into()));
        }
        if address.contains(['?', '#']) {
            return Err(Error::Refused("the address has a query or a fragment".into()));
        }
        let options = Options { max_body: options.max_body.max(MAX_BYTES), ..options };
        let (name, value) = credential;
        Ok(Remote { address: address.trim_end_matches('/').to_string(), credential: (name.to_string(), value.to_string()), options })
    }

    fn request(&self, method: &str, path: &str) -> Result<Request, Error> {
        let (name, value) = &self.credential;
        Request::new(method, &format!("{}/saves{path}", self.address)).and_then(|request| request.header(name, value)).map_err(not_sent)
    }

    /// The answer, whatever its status.
    fn send(&self, request: &Request) -> Result<Response, Error> {
        client::send(request, &self.options).map_err(|error| Error::Unavailable(format!("{error:?}")))
    }

    /// What `read` finds in the JSON of a 200.
    fn ask<T>(&self, request: &Request, read: impl Fn(&Value) -> Option<T>) -> Result<T, Error> {
        let response = self.send(request)?;
        if response.status != 200 {
            return Err(wire::read_error(response.status, &response.body));
        }
        let value = std::str::from_utf8(&response.body).ok().and_then(|body| json::decode(body).ok());
        value.as_ref().and_then(read).ok_or_else(|| Error::Refused("an answer that is not about saves".into()))
    }

    /// The bytes of a version, or `None` when it is gone.
    fn bytes(&self, slot: &str, info: &Info) -> Result<Option<Vec<u8>>, Error> {
        let response = self.send(&self.request("GET", &format!("/{slot}/{}", info.id))?)?;
        match response.status {
            200 => {}
            404 => return Ok(None),
            status => return Err(wire::read_error(status, &response.body)),
        }
        let whole = response.header(wire::DIGEST).is_some_and(|digest| wire::digest_fits(digest, &response.body));
        if whole { Ok(Some(response.body)) } else { Err(Error::Unavailable("a save that is not what its digest says".into())) }
    }
}

fn not_sent(error: client::Error) -> Error {
    Error::Refused(format!("{error:?}"))
}

fn read_slot(value: &Value) -> Option<Slot> {
    Some(Slot { name: value.get("name")?.as_str()?.to_string(), versions: wire::read_versions(value)? })
}

impl Saves for Remote {
    fn list(&self) -> Result<Vec<Slot>, Error> {
        self.ask(&self.request("GET", "")?, |value| wire::array(value.get("slots"))?.iter().map(read_slot).collect())
    }

    fn load(&self, slot: &str) -> Result<Vec<Version>, Error> {
        check_slot(slot)?;
        for _ in 0..TRIES {
            let infos = self.ask(&self.request("GET", &format!("/{slot}"))?, wire::read_versions)?;
            let mut versions = Vec::new();
            for info in &infos {
                let Some(bytes) = self.bytes(slot, info)? else { break };
                versions.push(Version { info: info.clone(), bytes });
            }
            if versions.len() == infos.len() {
                return Ok(versions);
            }
        }
        Err(Error::Unavailable("another device keeps changing this slot".into()))
    }

    fn save(&self, slot: &str, bytes: &[u8], seen: &[Id]) -> Result<Saved, Error> {
        check_slot(slot)?;
        if bytes.len() > MAX_BYTES {
            return Err(Error::TooLarge { max: MAX_BYTES as u64 });
        }
        if seen.len() > MAX_VERSIONS {
            return Err(Error::TooManyVersions);
        }
        let digest = wire::digest(bytes)?;
        let request = self
            .request("PUT", &format!("/{slot}"))?
            .header(wire::SEEN, &wire::write_seen(seen))
            .and_then(|request| request.header("Content-Type", "application/octet-stream"))
            .and_then(|request| request.header(wire::DIGEST, &digest))
            .map_err(not_sent)?;
        let read = |value: &Value| Some(Saved { id: Id::parse(value.get("id")?.as_str()?)?, versions: wire::read_versions(value)? });
        let saved = self.ask(&request.body(bytes), read)?;
        if saved.id == id_of(bytes, seen) { Ok(saved) } else { Err(Error::Refused("the server kept something else".into())) }
    }

    fn delete(&self, slot: &str, seen: &[Id]) -> Result<Vec<Info>, Error> {
        check_slot(slot)?;
        let request = self.request("DELETE", &format!("/{slot}"))?.header(wire::SEEN, &wire::write_seen(seen)).map_err(not_sent)?;
        self.ask(&request, wire::read_versions)
    }
}
