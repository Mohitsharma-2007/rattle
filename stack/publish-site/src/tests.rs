// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0
//! The properties the module docs claim, on folders made here. The store is a map that notes each call, and once
//! `object_store::Store` itself, over a socket, against a bucket that checks each signature.

use super::*;
use object_store::{sigv4, Config, Credentials, ServerError};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A folder that is gone when the test ends.
struct Site(PathBuf);

impl Site {
    fn new(files: &[(&str, &[u8])]) -> Site {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("publish-site-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst));
        let site = Site(std::env::temp_dir().join(name));
        fs::create_dir(&site.0).unwrap();
        files.iter().for_each(|(name, bytes)| site.write(name, bytes));
        site
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A store in memory.
#[derive(Default)]
struct Fake {
    objects: RefCell<BTreeMap<String, Object>>,
    /// The key whose upload is refused.
    refuses: Option<&'static str>,
    asked: RefCell<usize>,
}

fn refusal(status: u16) -> StoreError {
    StoreError::Server(ServerError { status, code: "AccessDenied".to_string(), message: String::new() })
}

impl Target for Fake {
    fn mark(&self, key: &str) -> Result<Option<String>, StoreError> {
        *self.asked.borrow_mut() += 1;
        Ok(self.objects.borrow().get(key).map(Object::mark))
    }

    fn put(&self, key: &str, object: &Object) -> Result<(), StoreError> {
        if self.refuses == Some(key) {
            return Err(refusal(403));
        }
        self.objects.borrow_mut().insert(key.to_string(), object.clone());
        Ok(())
    }
}

const FILES: &[(&str, &[u8])] = &[
    ("index.html", b"<a href=about/>"),
    ("404.html", b"gone"),
    ("about/index.html", b"<img src=/z.png>"),
    ("app.css", b"@font-face{}"),
    ("sitemap.xml", b"<urlset/>"),
    ("z.png", b"picture"),
];

#[test]
fn a_second_run_sends_only_what_changed() {
    let (site, fake) = (Site::new(FILES), Fake::default());
    let first = publish(&site.0, "", &fake).unwrap();
    assert_eq!((first.sent.len(), first.unchanged), (6, 0));
    let again = publish(&site.0, "", &fake).unwrap();
    assert_eq!((again.sent.len(), again.unchanged), (0, 6));
    site.write("about/index.html", b"<img src=/new.png>");
    site.write("new.png", b"another");
    let third = publish(&site.0, "", &fake).unwrap();
    assert_eq!((third.sent, third.unchanged), (vec!["new.png".to_string(), "about/index.html".to_string()], 5));
    assert_eq!(fake.objects.borrow()["about/index.html"].bytes, b"<img src=/new.png>");
}

#[test]
fn what_others_name_is_sent_first_and_the_start_page_after_the_other_pages() {
    let (site, fake) = (Site::new(FILES), Fake::default());
    site.write("team.html", b"us");
    let report = publish(&site.0, "", &fake).unwrap();
    assert_eq!(report.sent, ["z.png", "app.css", "404.html", "about/index.html", "team.html", "index.html", "sitemap.xml"]);
}

#[test]
fn an_error_stops_the_run_and_the_next_run_sends_the_rest() {
    let site = Site::new(FILES);
    let mut fake = Fake { refuses: Some("app.css"), ..Fake::default() };
    let Err(Error::Store { key, error, report }) = publish(&site.0, "", &fake) else { panic!("no error") };
    assert_eq!((key.as_str(), error, report.sent), ("app.css", refusal(403), vec!["z.png".to_string()]));
    assert_eq!(fake.objects.borrow().keys().collect::<Vec<_>>(), ["z.png"]);
    fake.refuses = None;
    let rest = publish(&site.0, "", &fake).unwrap();
    assert_eq!((rest.sent.len(), rest.unchanged), (5, 1));
}

#[test]
fn only_a_name_with_the_hash_of_the_bytes_is_kept_for_a_year() {
    let bytes = b"body{}".to_vec();
    let hash = assets::digest(&bytes);
    for name in [assets::hashed_name("css/app.css", &hash), assets::hashed_name("LICENSE", &hash)] {
        assert_eq!(Object::new(&name, bytes.clone()).cache_control, KEEP, "{name}");
    }
    // The hash of other bytes, a hash that names the folder, and none.
    for name in ["app.0123456789abcdef.css".to_string(), format!("{hash}/app.css"), format!("{hash}.min.css.map"), "app.css".to_string()] {
        assert_eq!(Object::new(&name, bytes.clone()).cache_control, ASK, "{name}");
    }
}

#[test]
fn a_new_content_type_or_cache_time_is_a_change() {
    let object = Object { bytes: b"x".to_vec(), content_type: "text/plain", cache_control: ASK };
    let other_type = Object { content_type: "text/html", ..object.clone() };
    let other_time = Object { cache_control: KEEP, ..object.clone() };
    let other_bytes = Object { bytes: b"y".to_vec(), ..object.clone() };
    let marks = [&object, &other_type, &other_time, &other_bytes].map(Object::mark);
    assert!((0..4).all(|i| (0..i).all(|j| marks[i] != marks[j])), "{marks:?}");
}

#[test]
fn hidden_names_are_left_out_and_reported() {
    let site = Site::new(&[
        ("index.html", b"x"),
        (".env", b"secret"),
        (".git/config", b"x"),
        ("a/.well-known/x", b"x"),
        (".well-known/security.txt", b"x"),
    ]);
    let report = publish(&site.0, "", &Fake::default()).unwrap();
    assert_eq!(report.sent, [".well-known/security.txt", "index.html"]);
    assert_eq!(report.left_out, [".env", ".git", "a/.well-known"]);
}

#[test]
fn keys_start_with_the_prefix() {
    let (site, fake) = (Site::new(&[("a/b.txt", b"x")]), Fake::default());
    assert_eq!(publish(&site.0, "docs/v1", &fake).unwrap().sent, ["docs/v1/a/b.txt"]);
    for prefix in ["/docs", "docs/", "a//b", "../a", "a b"] {
        assert!(matches!(publish(&site.0, prefix, &fake), Err(Error::BadPrefix(p)) if p == prefix), "{prefix}");
    }
}

#[test]
fn a_folder_with_nothing_to_send_is_an_error() {
    let fake = Fake::default();
    assert!(matches!(publish(&Site::new(&[(".env", b"x")]).0, "", &fake), Err(Error::Empty)));
    assert!(matches!(publish(Path::new("/no/such/folder"), "", &fake), Err(Error::Read { .. })));
}

#[test]
fn a_file_that_cannot_be_sent_stops_the_run_before_the_first_request() {
    let fake = Fake::default();
    let site = Site::new(&[("a.txt", b"x")]);
    fs::File::create(site.0.join("large.bin")).unwrap().set_len(MAX_BODY as u64 + 1).unwrap();
    assert!(matches!(publish(&site.0, "", &fake), Err(Error::TooLarge(path)) if path.ends_with("large.bin")));
    fs::File::create(site.0.join("large.bin")).unwrap().set_len(MAX_BODY as u64).unwrap();
    publish(&site.0, "", &Fake::default()).unwrap();

    // The prefix, `/` and five bytes: exactly the longest key. One more is refused.
    let site = Site::new(&[("a.txt", b"x")]);
    let sent = publish(&site.0, &"p".repeat(MAX_KEY - 6), &Fake::default()).unwrap().sent;
    assert_eq!(sent[0].len(), MAX_KEY);
    for length in [MAX_KEY - 5, MAX_KEY + 9] {
        assert!(matches!(publish(&site.0, &"p".repeat(length), &fake), Err(Error::BadName(_))), "{length}");
    }
    assert_eq!(*fake.asked.borrow(), 0);
}

#[cfg(unix)]
#[test]
fn links_and_names_with_control_characters_are_refused() {
    let fake = Fake::default();
    let site = Site::new(&[("a.txt", b"x")]);
    std::os::unix::fs::symlink("/etc/hosts", site.0.join("link.txt")).unwrap();
    assert!(matches!(publish(&site.0, "", &fake), Err(Error::NotAFile(path)) if path.ends_with("link.txt")));
    let site = Site::new(&[("a\nb.txt", b"x")]);
    assert!(matches!(publish(&site.0, "", &fake), Err(Error::BadName(_))));
    assert_eq!(*fake.asked.borrow(), 0);
}

// ---- the real client ----

const DATE: Date = Date { year: 2026, month: 12, day: 23, hour: 9, minute: 30, second: 0 };

fn credentials() -> Credentials {
    Credentials::new("AKIDEXAMPLE", "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY")
}

/// The fields an object was stored with, and its bytes.
type Stored = (Vec<Header>, Vec<u8>);

/// Answers one request the way a bucket does, and returns its method and path: `None` for a connection without one.
fn answer(stream: &mut TcpStream, objects: &mut BTreeMap<String, Stored>, denied: bool) -> Option<String> {
    let mut head = vec![0];
    if stream.read(&mut head).unwrap() == 0 {
        return None;
    }
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap();
    let mut lines = head.trim_end().split("\r\n");
    let mut first = lines.next().unwrap().split(' ');
    let (method, path) = (first.next().unwrap(), first.next().unwrap());
    let fields: Vec<Header> = lines.map(|line| line.split_once(':').unwrap()).map(|(n, v)| Header::new(n, v)).collect();
    let field = |name: &str| fields.iter().find(|h| h.name == name).map(|h| h.value.clone());
    let mut body = vec![0; field("content-length").map_or(0, |n| n.parse().unwrap())];
    stream.read_exact(&mut body).unwrap();
    // The fields that the signature says it covers, but for those that `sign` adds itself.
    let authorization = field("authorization").unwrap();
    let covered = authorization.split("SignedHeaders=").nth(1).unwrap().split(',').next().unwrap();
    let signed: Vec<Header> = covered
        .split(';')
        .filter(|name| !["host", "x-amz-date", "x-amz-content-sha256"].contains(name))
        .map(|name| Header::new(name, &field(name).unwrap()))
        .collect();
    let host = field("host").unwrap();
    let right = sigv4::sign(&credentials(), method, path, "", &signed, &body, &DATE, "eu-central-1", "s3", &host);
    let (status, more) = if denied || right.authorization != authorization {
        ("403 Forbidden", String::new())
    } else if method == "PUT" {
        objects.insert(path.to_string(), (signed, body));
        ("200 OK", String::new())
    } else if let Some((fields, _)) = objects.get(path) {
        ("200 OK", fields.iter().map(|h| format!("{}: {}\r\n", h.name, h.value)).collect())
    } else {
        ("404 Not Found", String::new())
    };
    write!(stream, "HTTP/1.1 {status}\r\n{more}Content-Length: 0\r\n\r\n").unwrap();
    Some(format!("{method} {path}"))
}

/// Runs `publish` against a bucket and returns the requests that it got with the result.
fn over_a_socket(site: &Site, objects: &mut BTreeMap<String, Stored>, denied: bool) -> (Vec<String>, Result<Report, Error>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let config = Config {
        endpoint: address.to_string(),
        region: "eu-central-1".to_string(),
        bucket: "site".to_string(),
        credentials: credentials(),
        service: "s3".to_string(),
    };
    std::thread::scope(|scope| {
        let served = scope.spawn(move || {
            std::iter::from_fn(|| answer(&mut listener.accept().unwrap().0, objects, denied)).collect::<Vec<_>>()
        });
        let result = publish(&site.0, "", &Bucket { store: Store::plain_http(config), now: || DATE });
        // A connection without a request ends the bucket.
        drop(TcpStream::connect(address).unwrap());
        (served.join().unwrap(), result)
    })
}

#[test]
fn a_bucket_gets_each_file_once_with_its_type_and_cache_time() {
    let style = assets::hashed_name("app.css", &assets::digest(b"body{}"));
    let site = Site::new(&[("index.html", b"one"), (&style, b"body{}")]);
    let mut objects = BTreeMap::new();
    let (requests, result) = over_a_socket(&site, &mut objects, false);
    assert_eq!(result.unwrap().sent, [style.as_str(), "index.html"]);
    let [css, page] = [format!("/site/{style}"), "/site/index.html".to_string()];
    assert_eq!(requests, [format!("HEAD {css}"), format!("PUT {css}"), format!("HEAD {page}"), format!("PUT {page}")]);
    for (path, bytes, content_type, cache) in [(&css, "body{}", "text/css; charset=utf-8", KEEP), (&page, "one", "text/html; charset=utf-8", ASK)] {
        let (fields, body) = &objects[path];
        assert_eq!(body, bytes.as_bytes());
        assert!(fields.contains(&Header::new("content-type", content_type)), "{fields:?}");
        assert!(fields.contains(&Header::new("cache-control", cache)), "{fields:?}");
    }
    site.write("index.html", b"two");
    let (requests, result) = over_a_socket(&site, &mut objects, false);
    assert_eq!(result.unwrap().sent, ["index.html"]);
    assert_eq!(requests, [format!("HEAD {css}"), format!("HEAD {page}"), format!("PUT {page}")]);
}

#[test]
fn a_bucket_that_refuses_to_answer_is_not_an_empty_bucket() {
    let site = Site::new(&[("index.html", b"one")]);
    let (requests, result) = over_a_socket(&site, &mut BTreeMap::new(), true);
    assert_eq!(requests, ["HEAD /site/index.html"]);
    assert!(matches!(result, Err(Error::Store { key, error: StoreError::Server(e), .. }) if (key.as_str(), e.status) == ("index.html", 403)));
}
