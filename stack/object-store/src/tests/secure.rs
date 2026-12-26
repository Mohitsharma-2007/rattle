// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The store over https, against a bucket on loopback that speaks real TLS, keeps the objects it is given and
//! refuses a request whose signature is not the one it computes.

use super::*;
use client::Options;
use http::response::Response;
use http::router::Router;
use server::{Call, Handler, Stopper};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Inside {
    objects: Mutex<BTreeMap<String, Vec<u8>>>,
    /// How many requests reached a handler.
    requests: AtomicUsize,
}

struct Bucket {
    inside: Arc<Inside>,
    endpoint: String,
    stopper: Stopper,
    served: Option<JoinHandle<std::io::Result<()>>>,
}

impl Drop for Bucket {
    fn drop(&mut self) {
        self.stopper.stop(Duration::from_secs(5));
        let _ = self.served.take().map(JoinHandle::join);
    }
}

fn refuse(status: u16, code: &str) -> Response {
    Response::text(status, &format!("<Error><Code>{code}</Code></Error>"))
}

impl Inside {
    fn answer(&self, call: &Call) -> Response {
        self.requests.fetch_add(1, Ordering::SeqCst);
        let request = call.request;
        let signed = sigv4::sign(
            &example_credentials(),
            &request.method,
            &request.path,
            "",
            &[],
            call.body,
            &example_date(),
            "us-east-1",
            "s3",
            request.header("Host").unwrap(),
        );
        if request.header("Authorization") != Some(&signed.authorization) {
            return refuse(403, "SignatureDoesNotMatch");
        }
        let mut objects = self.objects.lock().unwrap();
        let key = call.param("key").unwrap().to_string();
        let mut answer = Response::new(200);
        match request.method.as_str() {
            "PUT" => drop(objects.insert(key, call.body.to_vec())),
            "DELETE" => drop(objects.remove(&key)),
            _ => match objects.get(&key) {
                Some(object) => answer.body = object.clone(),
                None => return refuse(404, "NoSuchKey"),
            },
        }
        answer
    }
}

impl Bucket {
    /// A bucket whose certificate is for the address `ip`. It listens on 127.0.0.1.
    fn with_certificate_for(ip: [u8; 4]) -> Bucket {
        let (listener, address) = bind();
        let inside = Arc::new(Inside { objects: Mutex::new(BTreeMap::new()), requests: AtomicUsize::new(0) });
        let mut router = Router::new();
        for method in ["GET", "PUT", "DELETE"] {
            let inside = Arc::clone(&inside);
            router = router.route(method, "/my-bucket/:key", Box::new(move |call: &Call| inside.answer(call)) as Handler);
        }
        let tls = https::Tls::new(vec![certificates::server(ip)], certificates::key(9)).unwrap();
        let running = https::server(listener, tls).unwrap();
        let stopper = running.stopper();
        Bucket { inside, endpoint: address.to_string(), stopper, served: Some(std::thread::spawn(move || running.serve(router))) }
    }

    fn new() -> Bucket {
        Bucket::with_certificate_for([127, 0, 0, 1])
    }

    /// The store of this bucket that trusts the root with key `root`.
    fn store(&self, root: u8) -> Store {
        Store::new(test_config(self.endpoint.clone()), certificates::roots(root))
    }

    fn requests(&self) -> usize {
        self.inside.requests.load(Ordering::SeqCst)
    }
}

#[test]
fn an_object_is_written_read_and_deleted_over_https() {
    let (bucket, date) = (Bucket::new(), example_date());
    let store = bucket.store(1);
    store.put("a note", b"kept", &date).unwrap();
    assert_eq!(bucket.inside.objects.lock().unwrap().get("a note").unwrap(), b"kept");
    assert_eq!(store.get("a note", &date).unwrap(), b"kept");
    let headers = store.head("a note", &date).unwrap();
    assert!(headers.iter().any(|(name, value)| name.eq_ignore_ascii_case("Content-Length") && value == "4"), "{headers:?}");
    store.delete("a note", &date).unwrap();
    let gone = store.get("a note", &date);
    assert!(matches!(&gone, Err(Error::Server(e)) if (e.status, e.code.as_str()) == (404, "NoSuchKey")), "{gone:?}");
    assert_eq!(bucket.requests(), 5);
}

#[test]
fn a_server_with_a_certificate_from_another_root_gets_nothing() {
    let bucket = Bucket::new();
    let refused = bucket.store(2).put("a note", b"secret", &example_date()).unwrap_err();
    assert!(matches!(refused, Error::Tls(_)), "{refused:?}");
    assert!(refused.to_string().starts_with("no secure connection to the object store: "), "{refused}");
    assert_eq!(bucket.requests(), 0);
}

#[test]
fn a_server_with_a_certificate_for_another_host_gets_nothing() {
    let bucket = Bucket::with_certificate_for([127, 0, 0, 2]);
    let refused = bucket.store(1).put("a note", b"secret", &example_date()).unwrap_err();
    assert!(matches!(refused, Error::Tls(_)), "{refused:?}");
    assert_eq!(bucket.requests(), 0);
}

#[test]
fn a_store_over_https_never_speaks_plain_http() {
    let (listener, address) = bind();
    let peer = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut first = [0; 1];
        stream.read_exact(&mut first).unwrap();
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").unwrap();
        first[0]
    });
    let store = Store::new(test_config(address.to_string()), certificates::roots(1));
    let refused = store.put("a note", b"secret", &example_date());
    assert!(matches!(refused, Err(Error::Tls(_))), "{refused:?}");
    // A TLS handshake record, not the start of a method.
    assert_eq!(peer.join().unwrap(), 22);
}

#[test]
fn new_options_keep_the_scheme_and_the_roots() {
    let (bucket, date) = (Bucket::new(), example_date());
    // No roots in the options, or other ones: the store's own stay.
    for tls in [None, Some(certificates::roots(2))] {
        let store = bucket.store(1).with_options(Options { max_body: 4, tls, ..Options::default() });
        store.put("small", b"four", &date).unwrap();
        assert_eq!(store.get("small", &date).unwrap(), b"four");
        store.put("large", b"fives", &date).unwrap();
        assert_eq!(store.get("large", &date), Err(Error::Client("the answer is too large")));
    }
    let plain = Store::plain_http(test_config("localhost:9000".to_string()));
    let plain = plain.with_options(Options { tls: Some(certificates::roots(1)), ..Options::default() });
    assert!(plain.presign_get("key", &date, 60).unwrap().starts_with("http://localhost:9000/"));
}

#[test]
fn a_presigned_address_has_the_scheme_of_the_store() {
    let store = Store::new(test_config("s3.us-east-1.amazonaws.com".to_string()), certificates::roots(1));
    let address = store.presign_get("my key", &example_date(), 60).unwrap();
    assert!(address.starts_with("https://s3.us-east-1.amazonaws.com/my-bucket/my%20key?X-Amz-Algorithm="), "{address}");
}

#[test]
fn an_endpoint_that_is_not_a_host_and_a_port_is_refused() {
    let date = example_date();
    for endpoint in ["https://s3.example", "s3.example/other", "s3.example?a", "s3.example#a", "", "me@s3.example", "s3.example:x"] {
        for store in [Store::new(test_config(endpoint.to_string()), certificates::roots(1)), Store::plain_http(test_config(endpoint.to_string()))] {
            assert!(matches!(store.get("key", &date), Err(Error::BadEndpoint(_))), "{endpoint}");
            assert!(matches!(store.presign_get("key", &date, 60), Err(Error::BadEndpoint(_))), "{endpoint}");
        }
    }
}
