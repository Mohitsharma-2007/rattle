// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The properties the crate doc claims: on real files, and through a real
//! server and the real client.

use crate::{by_session, id_of, routes, wire, Error, Folder, Id, Info, Limits, Remote, Saved, Saves, Version, MAX_BYTES, MAX_VERSIONS};
use http::router::Router;
use server::{Server, Stopper};
use session::signed::{self, Keys, Policy};
use session::store::{Memory, Store};
use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

const NOW: u64 = 1_800_000_000;

fn clock() -> u64 {
    NOW
}

/// A folder of its own for one test, removed at the end.
struct Place(PathBuf);

impl Place {
    fn new() -> Place {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!("cloud-save-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst)));
        let _ = fs::remove_dir_all(&path);
        Place(path)
    }

    fn open(&self, limits: Limits) -> Folder {
        Folder::open(&self.0, limits, clock).unwrap()
    }

    /// The one file that ends in `ending`.
    fn file(&self, ending: &str) -> PathBuf {
        let people = fs::read_dir(&self.0).unwrap().map(|entry| entry.unwrap().path());
        let files = people.flat_map(|person| fs::read_dir(person).unwrap().map(|entry| entry.unwrap().path()));
        let found: Vec<PathBuf> = files.filter(|path| path.to_string_lossy().ends_with(ending)).collect();
        assert_eq!(found.len(), 1, "{found:?}");
        found.into_iter().next().unwrap()
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn bytes(versions: &[Version]) -> Vec<&[u8]> {
    versions.iter().map(|version| version.bytes.as_slice()).collect()
}

fn ids(versions: &[Info]) -> Vec<Id> {
    versions.iter().map(|version| version.id.clone()).collect()
}

fn seen(versions: &[Version]) -> Vec<Id> {
    versions.iter().map(|version| version.info.id.clone()).collect()
}

/// What two devices of one person see, whatever keeps the saves.
fn two_devices(one: &dyn Saves, two: &dyn Saves) {
    assert_eq!(one.load("main"), Ok(vec![]));
    let first = one.save("main", b"level 1", &[]).unwrap();
    assert!(!first.conflict());
    let loaded = two.load("main").unwrap();
    assert_eq!(bytes(&loaded), [b"level 1"]);
    assert_eq!(loaded[0].info, Info { id: first.id.clone(), size: 7, saved: NOW });

    // Both go on from the same version, and both save.
    let left = one.save("main", b"level 2, left", std::slice::from_ref(&first.id)).unwrap();
    assert!(!left.conflict());
    let right = two.save("main", b"level 2, right", &seen(&loaded)).unwrap();
    assert!(right.conflict());
    assert_eq!(ids(&right.versions), [left.id.clone(), right.id.clone()]);

    // Each of them finds both.
    for device in [one, two] {
        let both = device.load("main").unwrap();
        assert_eq!(bytes(&both), [b"level 2, left".as_slice(), b"level 2, right"]);
        assert_eq!(device.list().unwrap()[0].versions, right.versions);
    }

    // The first device saves again without having looked: its own version is replaced, the other stays.
    let again = one.save("main", b"level 3, left", std::slice::from_ref(&left.id)).unwrap();
    assert!(again.conflict());
    let both = two.load("main").unwrap();
    assert_eq!(bytes(&both), [b"level 2, right".as_slice(), b"level 3, left"]);

    // The choice replaces both.
    let chosen = two.save("main", b"level 3, joined", &seen(&both)).unwrap();
    assert!(!chosen.conflict());
    assert_eq!(bytes(&one.load("main").unwrap()), [b"level 3, joined"]);
}

#[test]
fn two_devices_that_saved_at_once_both_find_both_versions() {
    let place = Place::new();
    let folder = place.open(Limits::default());
    two_devices(&folder.of("ann").unwrap(), &folder.of("ann").unwrap());
}

#[test]
fn saves_are_there_after_the_folder_is_opened_again() {
    let place = Place::new();
    let saved = place.open(Limits::default()).of("ann").unwrap().save("main", b"\x00\n\xff", &[]).unwrap();
    let folder = place.open(Limits::default());
    let ann = folder.of("ann").unwrap();
    assert_eq!(ann.load("main"), Ok(vec![Version { info: Info { id: saved.id, size: 3, saved: NOW }, bytes: b"\x00\n\xff".to_vec() }]));
    ann.save("empty", b"", &[]).unwrap();
    assert_eq!(bytes(&ann.load("empty").unwrap()), [b""]);
    let names: Vec<String> = ann.list().unwrap().into_iter().map(|slot| slot.name).collect();
    assert_eq!(names, ["empty", "main"]);
}

#[test]
fn a_save_that_is_sent_again_is_the_same_version() {
    let place = Place::new();
    let folder = place.open(Limits::default());
    let ann = folder.of("ann").unwrap();
    let first = ann.save("main", b"1", &[]).unwrap();
    assert_eq!(ann.save("main", b"1", &[]), Ok(first.clone()));
    // Another device already went on from it: sent again, it does not come back.
    let next = ann.save("main", b"2", std::slice::from_ref(&first.id)).unwrap();
    let late = ann.save("main", b"1", &[]).unwrap();
    assert_eq!(late, Saved { id: first.id, versions: next.versions });
    assert!(late.conflict());
    assert_eq!(bytes(&ann.load("main").unwrap()), [b"2"]);
    // The order of `seen` makes no difference, and the bytes and `seen` both do.
    let (a, b) = (Id::parse("a").unwrap(), Id::parse("b").unwrap());
    assert_eq!(id_of(b"1", &[a.clone(), b.clone()]), id_of(b"1", &[b.clone(), a.clone(), b.clone()]));
    assert_ne!(id_of(b"1", std::slice::from_ref(&a)), id_of(b"1", &[b]));
    assert_ne!(id_of(b"1", std::slice::from_ref(&a)), id_of(b"2", &[a]));
}

#[test]
fn delete_removes_only_what_the_device_has_seen() {
    let place = Place::new();
    let folder = place.open(Limits::default());
    let ann = folder.of("ann").unwrap();
    let one = ann.save("main", b"1", &[]).unwrap();
    let two = ann.save("main", b"2", &[]).unwrap();
    assert_eq!(ids(&ann.delete("main", std::slice::from_ref(&one.id)).unwrap()), std::slice::from_ref(&two.id));
    assert_eq!(bytes(&ann.load("main").unwrap()), [b"2"]);
    assert_eq!(ann.delete("main", &[two.id]), Ok(vec![]));
    assert_eq!(ann.delete("main", &[one.id]), Ok(vec![]));
    assert_eq!(ann.list(), Ok(vec![]));
    assert_eq!(ann.load("main"), Ok(vec![]));
}

#[test]
fn a_person_reaches_only_their_own_saves() {
    let place = Place::new();
    let folder = place.open(Limits::default());
    let ann = folder.of("ann").unwrap();
    let saved = ann.save("main", b"ann's", &[]).unwrap();
    for other in ["bob", "Ann", "ann ", "../ann", "ann/main", "\0"] {
        let other = folder.of(other).unwrap();
        assert_eq!(other.list(), Ok(vec![]));
        assert_eq!(other.load("main"), Ok(vec![]));
        assert_eq!(other.delete("main", std::slice::from_ref(&saved.id)), Ok(vec![]));
        // Another person's version is nothing that a save can replace.
        assert!(!other.save("main", b"theirs", std::slice::from_ref(&saved.id)).unwrap().conflict());
    }
    assert_eq!(bytes(&ann.load("main").unwrap()), [b"ann's"]);
    assert_eq!(folder.of("").err(), Some(Error::NotSignedIn));

    folder.forget("ann").unwrap();
    folder.forget("ann").unwrap();
    assert_eq!(ann.list(), Ok(vec![]));
    assert_eq!(bytes(&folder.of("bob").unwrap().load("main").unwrap()), [b"theirs"]);
}

#[test]
fn a_slot_has_a_plain_name() {
    let place = Place::new();
    let folder = place.open(Limits::default());
    let ann = folder.of("ann").unwrap();
    let long = "a".repeat(65);
    for name in ["", "Main", "a/b", "..", "a.b", "a b", "\u{e9}", "a\\b", "a:b", long.as_str()] {
        assert_eq!(ann.load(name), Err(Error::BadName), "{name:?}");
        assert_eq!(ann.save(name, b"", &[]), Err(Error::BadName), "{name:?}");
        assert_eq!(ann.delete(name, &[]), Err(Error::BadName), "{name:?}");
    }
    for name in ["a", "slot-1_b", &long[..64]] {
        ann.save(name, b"", &[]).unwrap();
    }
}

#[test]
fn a_save_the_slots_and_the_versions_each_have_a_limit() {
    let place = Place::new();
    let folder = place.open(Limits { bytes: 4, slots: 2 });
    let ann = folder.of("ann").unwrap();
    let first = ann.save("one", b"1234", &[]).unwrap();
    assert_eq!(ann.save("one", b"12345", std::slice::from_ref(&first.id)), Err(Error::TooLarge { max: 4 }));
    ann.save("two", b"", &[]).unwrap();
    assert_eq!(ann.save("three", b"", &[]), Err(Error::TooManySlots { max: 2 }));
    // The limit is each person's own, and a slot that is there can always be saved again.
    folder.of("bob").unwrap().save("three", b"", &[]).unwrap();
    let mut saved = ann.save("one", b"1", &[first.id]).unwrap();
    for n in 1..MAX_VERSIONS {
        saved = ann.save("one", &[n as u8], &[]).unwrap();
        assert_eq!(saved.versions.len(), n + 1);
    }
    assert_eq!(ann.save("one", b"more", &[]), Err(Error::TooManyVersions));
    assert_eq!(ann.load("one").unwrap().len(), MAX_VERSIONS);
    let mut all = ids(&saved.versions);
    all.push(Id::parse("another").unwrap());
    assert_eq!(ann.save("one", b"all", &all), Err(Error::TooManyVersions));
    all.pop();
    assert!(!ann.save("one", b"all", &all).unwrap().conflict());

    let place = Place::new();
    let folder = place.open(Limits { bytes: usize::MAX, slots: 1 });
    assert_eq!(folder.of("ann").unwrap().save("one", &vec![0; MAX_BYTES + 1], &[]), Err(Error::TooLarge { max: MAX_BYTES as u64 }));
}

#[test]
fn a_damaged_file_is_told_and_left_as_it_is() {
    let place = Place::new();
    let folder = place.open(Limits::default());
    let ann = folder.of("ann").unwrap();
    let saved = ann.save("main", b"precious", &[]).unwrap();
    ann.save("other", b"fine", &[]).unwrap();
    let path = place.file("main.save");
    let good = fs::read(&path).unwrap();
    let mut changed = good.clone();
    *changed.last_mut().unwrap() ^= 1;
    let mut longer = good.clone();
    longer.push(b'!');
    let no_line = good.iter().filter(|byte| **byte != b'\n').copied().collect::<Vec<u8>>();
    let elsewhere = String::from_utf8(good.clone()).unwrap().replace("\"slot\":\"main\"", "\"slot\":\"mine\"").into_bytes();
    let newer = String::from_utf8(good.clone()).unwrap().replace("\"format\":1", "\"format\":2").into_bytes();
    let nothing = b"{\"format\":1,\"slot\":\"main\",\"versions\":[]}\n";
    for damaged in [&changed[..], &longer, &good[..good.len() - 1], &no_line, b"", b"{}\n", nothing, &elsewhere, &newer] {
        fs::write(&path, damaged).unwrap();
        assert_eq!(ann.load("main"), Err(Error::Damaged), "{:?}", String::from_utf8_lossy(damaged));
        assert_eq!(ann.save("main", b"new", std::slice::from_ref(&saved.id)), Err(Error::Damaged));
        assert_eq!(ann.delete("main", std::slice::from_ref(&saved.id)), Err(Error::Damaged));
        assert_eq!(fs::read(&path).unwrap(), damaged);
        assert_eq!(bytes(&ann.load("other").unwrap()), [b"fine"]);
        assert_eq!(ann.list().unwrap().len(), 2);
    }
    // The last one's first line can't be read: the slot is still listed, with no version.
    assert_eq!(ann.list().unwrap()[0].versions, []);
    fs::write(&path, good).unwrap();
    assert_eq!(bytes(&ann.load("main").unwrap()), [b"precious"]);
}

#[test]
fn what_a_crash_left_unfinished_is_no_save() {
    let place = Place::new();
    let folder = place.open(Limits { bytes: 100, slots: 1 });
    let ann = folder.of("ann").unwrap();
    let saved = ann.save("main", b"whole", &[]).unwrap();
    let partial = place.file("main.save").with_file_name("main.partial");
    fs::write(&partial, b"half of a").unwrap();
    assert_eq!(ann.list().unwrap().len(), 1);
    assert_eq!(bytes(&ann.load("main").unwrap()), [b"whole"]);
    ann.save("main", b"next", &[saved.id]).unwrap();
    assert!(!partial.exists());
    // A save that the disk refuses leaves the one before it.
    fs::create_dir(&partial).unwrap();
    assert!(matches!(ann.save("main", b"lost", &[]), Err(Error::Unavailable(_))));
    assert_eq!(bytes(&ann.load("main").unwrap()), [b"next"]);
}

#[test]
fn saves_at_the_same_moment_are_all_kept() {
    let place = Place::new();
    let folder = place.open(Limits::default());
    std::thread::scope(|scope| {
        for n in 0..MAX_VERSIONS {
            let folder = &folder;
            scope.spawn(move || folder.of("ann").unwrap().save("main", &[n as u8], &[]).unwrap());
        }
    });
    let mut found: Vec<Vec<u8>> = folder.of("ann").unwrap().load("main").unwrap().into_iter().map(|version| version.bytes).collect();
    found.sort();
    assert_eq!(found, (0..MAX_VERSIONS).map(|n| vec![n as u8]).collect::<Vec<_>>());
}

// ---- through the server ---------------------------------------------------------------------------

const COOKIE: &str = "__Host-session";
const KEY: [u8; 32] = [7; 32];

struct Site {
    address: String,
    sessions: Arc<Memory>,
    folder: Arc<Folder>,
    stopper: Stopper,
    _place: Place,
}

impl Site {
    fn new() -> Site {
        let place = Place::new();
        let folder = Arc::new(place.open(Limits { bytes: 1000, slots: 2 }));
        let sessions = Arc::new(Memory::with_default_max());
        let who = by_session(Keys::new(&[&KEY]).unwrap(), COOKIE, Policy::new(3600), sessions.clone(), clock);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let server = Server::new(listener).unwrap();
        let stopper = server.stopper();
        let router = routes(Router::new(), folder.clone(), who);
        std::thread::spawn(move || server.serve(router));
        Site { address, sessions, folder, stopper, _place: place }
    }

    /// The cookie of a new session of `person`.
    fn cookie(&self, person: &str) -> String {
        let id = self.sessions.create(person, NOW, 3600).unwrap();
        format!("{COOKIE}={}", signed::sign(&Keys::new(&[&KEY]).unwrap(), COOKIE, id.as_bytes(), NOW).unwrap())
    }

    fn remote(&self, cookie: &str) -> Remote {
        let options = client::Options { timeout: Duration::from_secs(20), ..client::Options::default() };
        Remote::new(&format!("http://{}/", self.address), ("Cookie", cookie), options).unwrap()
    }

    /// Sends `request` as it is, ends the sending side, and gives the whole answer.
    fn raw(&self, request: &str) -> String {
        let mut stream = TcpStream::connect(&self.address).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        stream.shutdown(Shutdown::Write).unwrap();
        let mut answer = Vec::new();
        let _ = stream.read_to_end(&mut answer);
        String::from_utf8_lossy(&answer).into_owned()
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        self.stopper.stop(Duration::from_secs(1));
    }
}

#[test]
fn two_devices_in_conflict_over_the_network() {
    let site = Site::new();
    two_devices(&site.remote(&site.cookie("ann")), &site.remote(&site.cookie("ann")));
}

#[test]
fn an_upload_that_is_cut_short_changes_nothing() {
    let site = Site::new();
    let cookie = site.cookie("ann");
    let ann = site.remote(&cookie);
    let saved = ann.save("main", b"whole", &[]).unwrap();
    let next = "a longer save that replaces it";
    let put = |digest: &str, body: &str| {
        let length = next.len();
        site.raw(&format!(
            "PUT /saves/main HTTP/1.1\r\nHost: x\r\nCookie: {cookie}\r\nSave-Seen: {}\r\nContent-Digest: {digest}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}",
            saved.id
        ))
    };
    let digest = wire::digest(next.as_bytes()).unwrap();
    // Cut on the way.
    assert!(!put(&digest, &next[..10]).starts_with("HTTP/1.1 200"));
    assert_eq!(bytes(&ann.load("main").unwrap()), [b"whole"]);
    // As long as it says, but not what was sent.
    let changed = next.replace("longer", "langer");
    assert!(put(&digest, &changed).starts_with("HTTP/1.1 400"));
    assert!(put("sha-512=:AAAA:", next).starts_with("HTTP/1.1 400"));
    assert_eq!(bytes(&ann.load("main").unwrap()), [b"whole"]);
    // The same request, whole, is the save.
    assert!(put(&digest, next).starts_with("HTTP/1.1 200"));
    assert_eq!(bytes(&ann.load("main").unwrap()), [next.as_bytes()]);
}

#[test]
fn a_person_asking_for_anothers_save_gets_nothing() {
    let site = Site::new();
    let ann = site.remote(&site.cookie("ann"));
    let saved = ann.save("main", b"ann's", &[]).unwrap();
    let bobs = site.cookie("bob");
    let bob = site.remote(&bobs);
    assert_eq!(bob.list(), Ok(vec![]));
    assert_eq!(bob.load("main"), Ok(vec![]));
    assert_eq!(bob.delete("main", std::slice::from_ref(&saved.id)), Ok(vec![]));
    let get = |cookie: &str| site.raw(&format!("GET /saves/main/{} HTTP/1.1\r\nHost: x\r\n{cookie}Connection: close\r\n\r\n", saved.id));
    let answer = get(&format!("Cookie: {bobs}\r\n"));
    assert!(answer.starts_with("HTTP/1.1 404") && !answer.contains("ann's"), "{answer}");
    let answer = get("");
    assert!(answer.starts_with("HTTP/1.1 401") && !answer.contains("ann's"), "{answer}");
    assert_eq!(bytes(&ann.load("main").unwrap()), [b"ann's"]);

    // Nobody signed in, a cookie that we did not sign, and a session that has ended.
    let ended = site.cookie("ann");
    assert_eq!(site.sessions.delete_all("ann"), 2);
    for cookie in ["a=b", "__Host-session=ann", &ended] {
        let nobody = site.remote(cookie);
        assert_eq!(nobody.list(), Err(Error::NotSignedIn));
        assert_eq!(nobody.load("main"), Err(Error::NotSignedIn));
        assert_eq!(nobody.save("main", b"", &[]), Err(Error::NotSignedIn));
        assert_eq!(nobody.delete("main", std::slice::from_ref(&saved.id)), Err(Error::NotSignedIn));
    }
    assert_eq!(bytes(&site.folder.of("ann").unwrap().load("main").unwrap()), [b"ann's"]);
}

#[test]
fn a_change_has_to_say_what_it_has_seen() {
    let site = Site::new();
    let cookie = site.cookie("ann");
    let ann = site.remote(&cookie);
    let saved = ann.save("main", b"1", &[]).unwrap();
    let digest = wire::digest(b"2").unwrap();
    for fields in ["", "Save-Seen: a b\r\n", "Save-Seen: a,\r\n", "Save-Seen: a\r\nSave-Seen: b\r\n"] {
        for method in ["PUT", "DELETE"] {
            let answer = site.raw(&format!(
                "{method} /saves/main HTTP/1.1\r\nHost: x\r\nCookie: {cookie}\r\n{fields}Content-Digest: {digest}\r\nContent-Length: 1\r\nConnection: close\r\n\r\n2"
            ));
            assert!(answer.starts_with("HTTP/1.1 400"), "{method} {fields:?}: {answer}");
        }
    }
    assert_eq!(seen(&ann.load("main").unwrap()), [saved.id]);
}

#[test]
fn the_app_hears_why_a_save_was_refused() {
    let site = Site::new();
    let ann = site.remote(&site.cookie("ann"));
    assert_eq!(ann.save("Main", b"", &[]), Err(Error::BadName));
    assert_eq!(ann.save("main", &[0; 1001], &[]), Err(Error::TooLarge { max: 1000 }));
    assert_eq!(ann.save("main", &vec![0; MAX_BYTES + 1], &[]), Err(Error::TooLarge { max: MAX_BYTES as u64 }));
    ann.save("one", b"", &[]).unwrap();
    ann.save("two", b"", &[]).unwrap();
    assert_eq!(ann.save("three", b"", &[]), Err(Error::TooManySlots { max: 2 }));
    for n in 1..MAX_VERSIONS {
        ann.save("one", &[n as u8], &[]).unwrap();
    }
    assert_eq!(ann.save("one", b"more", &[]), Err(Error::TooManyVersions));
    let path = site._place.file("two.save");
    fs::write(&path, b"").unwrap();
    assert_eq!(ann.load("two"), Err(Error::Damaged));
    // The disk's own words stay on the server.
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(ann.load("two"), Err(Error::Unavailable("status 503".into())));

    // With nothing in front of our routes the errors come back as they were; from anything else, the status decides.
    for error in [Error::NotSignedIn, Error::BadName, Error::TooLarge { max: 5 }, Error::TooManySlots { max: 5 }, Error::TooManyVersions, Error::Damaged, Error::Refused("the body is not what Content-Digest says".into())] {
        let (status, body) = wire::write_error(&error);
        assert_eq!(wire::read_error(status, body.as_bytes()), error);
    }
    assert_eq!(wire::read_error(400, br#"{"error":"refused"}"#), Error::Refused("status 400".into()));
    assert_eq!(wire::read_error(400, br#"{"error":"refused","why":7}"#), Error::Refused("status 400".into()));
    assert_eq!(wire::read_error(503, br#"{"error":"refused","why":"x"}"#), Error::Unavailable("status 503".into()));
    assert_eq!(wire::read_error(429, br#"{"error":"refused","why":"x"}"#), Error::Unavailable("status 429".into()));
    assert_eq!(wire::read_error(502, b"<html>"), Error::Unavailable("status 502".into()));
    assert_eq!(wire::read_error(429, b""), Error::Unavailable("status 429".into()));
    assert_eq!(wire::read_error(413, b"too large"), Error::Refused("status 413".into()));
    site.stopper.stop(Duration::from_secs(1));
    assert!(matches!(ann.load("one"), Err(Error::Unavailable(_))));
}

/// The saves of a server that gives `answers` in this order, whatever it is asked: a status, one header field and a body.
fn scripted(answers: Vec<(u16, String, String)>) -> Remote {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for (status, field, body) in answers {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            // A connection closed before the body was read looks like one that broke.
            let head = String::from_utf8(request).unwrap().to_lowercase();
            let length = head.split("content-length: ").nth(1).map_or(0, |rest| rest.split('\r').next().unwrap().parse().unwrap());
            stream.read_exact(&mut vec![0; length]).unwrap();
            let length = body.len();
            write!(stream, "HTTP/1.1 {status} x\r\n{field}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}").unwrap();
        }
    });
    Remote::new(&address, ("Cookie", "a=b"), client::Options::default()).unwrap()
}

#[test]
fn a_refused_save_keeps_the_servers_reason() {
    let why = "the body is not what Content-Digest says";
    let body = format!("{{\"error\":\"refused\",\"why\":\"{why}\"}}");
    let server = scripted(vec![(400, "Content-Type: application/json".into(), body)]);
    assert_eq!(server.save("main", b"one", &[]), Err(Error::Refused(why.into())));
}

#[test]
fn a_slot_that_changes_while_it_is_read_is_read_again() {
    let versions = |ids: &[&str]| {
        let versions: Vec<String> = ids.iter().map(|id| format!("{{\"id\":\"{id}\",\"size\":1,\"saved\":5}}")).collect();
        (200, "X: y".to_string(), format!("{{\"id\":\"new\",\"versions\":[{}]}}", versions.join(",")))
    };
    let bytes = |bytes: &str| (200, format!("Content-Digest: {}", wire::digest(bytes.as_bytes()).unwrap()), bytes.to_string());
    let gone = || (404, "X: y".to_string(), String::new());
    // The second of two versions is gone when it is asked for: both are read again.
    let changing = scripted(vec![versions(&["a", "b"]), bytes("1"), gone(), versions(&["c"]), bytes("3")]);
    assert_eq!(self::bytes(&changing.load("main").unwrap()), [b"3"]);
    let changing = scripted(vec![versions(&["a"]), gone(), versions(&["b"]), gone(), versions(&["c"]), bytes("3")]);
    assert_eq!(self::bytes(&changing.load("main").unwrap()), [b"3"]);
    // Not for ever.
    let changing = scripted(vec![versions(&["a"]), gone(), versions(&["b"]), gone(), versions(&["c"]), gone()]);
    assert_eq!(changing.load("main"), Err(Error::Unavailable("another device keeps changing this slot".into())));
    // A download that is not what its digest says, and one without a digest.
    for field in [bytes("2").1, "X: y".to_string()] {
        let changed = scripted(vec![versions(&["a"]), (200, field, "1".to_string())]);
        assert_eq!(changed.load("main"), Err(Error::Unavailable("a save that is not what its digest says".into())));
    }
    // A server that says it kept something else, or nothing that makes sense.
    assert_eq!(scripted(vec![versions(&[])]).delete("main", &[]), Ok(vec![]));
    assert_eq!(scripted(vec![versions(&["a"])]).save("main", b"1", &[]), Err(Error::Refused("the server kept something else".into())));
    assert_eq!(scripted(vec![(200, "X: y".into(), "<html>".into())]).list(), Err(Error::Refused("an answer that is not about saves".into())));
}

#[test]
fn who_is_signed_in_is_never_sent_in_the_clear() {
    let new = |address: &str| Remote::new(address, ("Cookie", "secret"), client::Options::default()).err();
    for address in ["http://game.example", "http://localhost.example", "http://10.0.0.1:8080", "http://127.0.0.1.example"] {
        assert_eq!(new(address), Some(Error::Refused("the saves of a person go over https:// only".into())), "{address}");
    }
    for address in ["https://game.example", "http://localhost:8080", "http://127.0.0.1:8080/", "http://[::1]:80"] {
        assert_eq!(new(address), None, "{address}");
    }
    for address in ["ftp://game.example", "game.example", "https://game.example/?a=b", "https://game.example/#a"] {
        let error = new(address);
        assert!(matches!(&error, Some(Error::Refused(why)) if !why.contains("secret")), "{address}: {error:?}");
    }
}
