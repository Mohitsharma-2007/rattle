// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The properties the module docs claim. The queue is one of our own, over a socket on this machine, that does what the
//! service's reference says: it hides a job that it gave out, and shows it again later. Its clock is moved by the
//! tests.

use crate::schedule::{check, Caller, Forged};
use crate::sqs::{Error, Outcome, Queue, MAX_BODY};
use crate::{Job, Once, Recent};
use auth::id_token::Failure;
use auth::jwk::KeySet;
use aws::Keys;
use client::Roots;
use crypto::p256;
use http::request::Request;
use json::Value;
use session::base64url;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ZERO: Duration = Duration::ZERO;

// ---- the queue ----

struct Stored {
    id: String,
    body: String,
    tries: u32,
    /// Hidden before this second.
    from: u64,
    receipt: String,
}

#[derive(Default)]
struct Service {
    jobs: Mutex<Vec<Stored>>,
    now: AtomicU64,
    given: AtomicU64,
    /// Answers a delete, and delivers the job again all the same, as the real one may.
    keeps_deleted: AtomicBool,
    /// Every request: its action and what it asked.
    asked: Mutex<Vec<(String, Value)>>,
    /// Answers all with this instead.
    says: Mutex<Option<(u16, String)>>,
    over: AtomicBool,
}

impl Service {
    fn answer(&self, action: &str, asked: &Value) -> (u16, String) {
        if let Some(said) = self.says.lock().unwrap().clone() {
            return said;
        }
        let (word, now) = (|name| asked.get(name).and_then(|v| v.as_str()).unwrap(), self.now.load(SeqCst));
        let number = |name| asked.get(name).and_then(|v| v.as_f64()).unwrap() as u64;
        let mut jobs = self.jobs.lock().unwrap();
        let given = self.given.fetch_add(1, SeqCst);
        match action {
            "SendMessage" => {
                let id = format!("job-{given}");
                let answer = format!(r#"{{"MD5OfMessageBody":"","MessageId":"{id}"}}"#);
                jobs.push(Stored { id, body: word("MessageBody").to_string(), tries: 0, from: now + number("DelaySeconds"), receipt: String::new() });
                (200, answer)
            }
            "ReceiveMessage" => {
                let Some(job) = jobs.iter_mut().find(|job| job.from <= now) else { return (200, "{}".to_string()) };
                (job.tries, job.from, job.receipt) = (job.tries + 1, now + number("VisibilityTimeout"), format!("receipt-{given}"));
                (200, message(&job.id, &job.body, &job.tries.to_string(), &job.receipt))
            }
            "DeleteMessage" => {
                if self.keeps_deleted.load(SeqCst) {
                    jobs.iter_mut().for_each(|job| job.from = now);
                } else {
                    jobs.retain(|job| job.receipt != word("ReceiptHandle"));
                }
                (200, String::new())
            }
            "ChangeMessageVisibility" => {
                let job = jobs.iter_mut().find(|job| job.receipt == word("ReceiptHandle")).unwrap();
                job.from = now + number("VisibilityTimeout");
                (200, String::new())
            }
            other => panic!("{other}"),
        }
    }

    fn serve(&self, mut stream: TcpStream) {
        let (mut head, mut byte) = (Vec::new(), [0]);
        while !head.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        let head = String::from_utf8(head).unwrap();
        let field = |name: &str| head.split("\r\n").filter_map(|line| line.split_once(':')).find(|(n, _)| n.eq_ignore_ascii_case(name)).unwrap().1.trim();
        assert!(field("authorization").contains("/eu-central-1/sqs/aws4_request"));
        assert_eq!(field("content-type"), "application/x-amz-json-1.0");
        let mut body = vec![0; field("content-length").parse().unwrap()];
        stream.read_exact(&mut body).unwrap();
        let asked = json::decode(std::str::from_utf8(&body).unwrap()).unwrap();
        let action = field("x-amz-target").strip_prefix("AmazonSQS.").unwrap();
        let (status, answer) = self.answer(action, &asked);
        self.asked.lock().unwrap().push((action.to_string(), asked));
        // The client may have closed already, when the answer is over its limit.
        let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n{answer}", answer.len());
    }

    fn actions(&self) -> Vec<String> {
        self.asked.lock().unwrap().drain(..).map(|(action, _)| action).collect()
    }
}

/// The answer of the reference to `ReceiveMessage`.
fn message(id: &str, body: &str, tries: &str, receipt: &str) -> String {
    let mut quoted = String::new();
    json::quote(body, &mut quoted);
    format!(r#"{{"Messages":[{{"Attributes":{{"ApproximateReceiveCount":"{tries}"}},"Body":{quoted},"MD5OfBody":"","MessageId":"{id}","ReceiptHandle":"{receipt}"}}]}}"#)
}

/// Ends the thread of the service, also when a test fails.
struct Over<'a>(&'a Service, SocketAddr);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.over.store(true, SeqCst);
        let _ = TcpStream::connect(self.1);
    }
}

fn with_queue(test: impl FnOnce(&Queue, &Service)) {
    let (listener, service) = (TcpListener::bind("127.0.0.1:0").unwrap(), Service::default());
    let address = listener.local_addr().unwrap();
    std::thread::scope(|scope| {
        let _over = Over(&service, address);
        let service = &service;
        scope.spawn(move || {
            for stream in listener.incoming() {
                if service.over.load(SeqCst) {
                    return;
                }
                service.serve(stream.unwrap());
            }
        });
        test(&queue(&format!("http://{address}/123456789012/jobs")).unwrap(), service);
    });
}

fn queue(url: &str) -> Result<Queue, Error> {
    // The example key of the AWS documentation.
    let keys = Keys::new("AKIDEXAMPLE", "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", None).unwrap();
    Queue::new(url, "eu-central-1", keys, Arc::new(Roots::new()))
}

/// Runs one job that must not run.
fn never(_: &Job) -> Result<(), String> {
    panic!("it ran")
}

#[test]
fn a_job_is_deleted_only_after_it_succeeded() {
    with_queue(|queue, service| {
        let id = queue.send("mail \"1\"\né", ZERO).unwrap();
        let run = |job: &Job| {
            assert_eq!((job.id.as_str(), job.body.as_str(), job.tries), (id.as_str(), "mail \"1\"\né", 1));
            // It is still in the queue, and hidden from the others.
            assert_eq!(service.actions(), ["SendMessage", "ReceiveMessage"]);
            assert_eq!(service.jobs.lock().unwrap().len(), 1);
            assert_eq!(queue.receive(ZERO), Ok(None));
            Ok(())
        };
        assert_eq!(queue.work(ZERO, &Recent::new(10), run), Ok(Some(Outcome::Done)));
        assert!(service.jobs.lock().unwrap().is_empty());
        assert_eq!(queue.work(ZERO, &Recent::new(10), never), Ok(None));
    });
}

#[test]
fn a_job_that_fails_comes_back_after_a_wait_that_doubles() {
    with_queue(|queue, service| {
        queue.send("report", ZERO).unwrap();
        let once = Recent::new(10);
        for (tries, wait) in [(1, 10), (2, 20), (3, 40)] {
            let failed = queue.work(ZERO, &once, |job| {
                assert_eq!((job.body.as_str(), job.tries), ("report", tries));
                if tries == 2 { panic!("a test") } else { Err("no disk".to_string()) }
            });
            let why = if tries == 2 { "it panicked" } else { "no disk" };
            assert_eq!(failed, Ok(Some(Outcome::Failed(why.to_string(), Duration::from_secs(wait)))));
            service.now.fetch_add(wait - 1, SeqCst);
            assert_eq!(queue.work(ZERO, &once, never), Ok(None), "too early");
            service.now.fetch_add(1, SeqCst);
        }
        assert_eq!(queue.work(ZERO, &once, |_| Ok(())), Ok(Some(Outcome::Done)));
        assert!(service.jobs.lock().unwrap().is_empty());
        // Never longer than an hour, however often it fails.
        for (tries, wait) in [("9", 2560), ("10", 3600), ("40", 3600), ("4294967295", 3600)] {
            let was = service.says.lock().unwrap().replace((200, message("job", "b", tries, "r")));
            assert!(was.is_none() || tries != "9");
            let failed = queue.work(ZERO, &once, |_| Err(String::new()));
            assert_eq!(failed, Ok(Some(Outcome::Failed(String::new(), Duration::from_secs(wait)))), "{tries}");
        }
    });
}

#[test]
fn a_job_whose_machine_stops_comes_back() {
    with_queue(|queue, service| {
        let queue = queue.clone().hold(Duration::from_secs(60));
        queue.send("report", ZERO).unwrap();
        let first = queue.receive(ZERO).unwrap().unwrap();
        service.now.store(59, SeqCst);
        assert_eq!(queue.receive(ZERO), Ok(None));
        // A job that takes longer says so.
        queue.keep(&first, Duration::from_secs(60)).unwrap();
        service.now.store(118, SeqCst);
        assert_eq!(queue.receive(ZERO), Ok(None));
        service.now.store(119, SeqCst);
        assert_eq!(queue.receive(ZERO).unwrap().unwrap().tries, 2);
    });
}

#[test]
fn a_job_delivered_twice_runs_once() {
    with_queue(|queue, service| {
        let (once, runs) = (Recent::new(10), AtomicU64::new(0));
        queue.send("pay", ZERO).unwrap();
        let work = || {
            queue.work(ZERO, &once, |_| {
                runs.fetch_add(1, SeqCst);
                Ok(())
            })
        };
        service.keeps_deleted.store(true, SeqCst);
        assert_eq!(work(), Ok(Some(Outcome::Done)));
        service.keeps_deleted.store(false, SeqCst);
        assert_eq!(work(), Ok(Some(Outcome::Repeated)));
        assert_eq!((runs.load(SeqCst), service.jobs.lock().unwrap().len()), (1, 0));
    });
}

#[test]
fn recent_remembers_the_last_jobs_only() {
    let once = Recent::new(2);
    for id in ["1", "2", "3"] {
        assert_eq!(once.is_done(id), Ok(false));
        once.set_done(id).unwrap();
    }
    assert_eq!(["1", "2", "3"].map(|id| once.is_done(id).unwrap()), [false, true, true]);
}

/// A database that fails to say, or to keep, what was done.
struct Broken(bool);

impl Once for Broken {
    fn is_done(&self, _: &str) -> Result<bool, String> {
        if self.0 { Err("no database".to_string()) } else { Ok(false) }
    }

    fn set_done(&self, _: &str) -> Result<(), String> {
        Err("no database".to_string())
    }
}

#[test]
fn a_job_waits_when_nobody_can_say_whether_it_was_done() {
    with_queue(|queue, service| {
        queue.send("pay", ZERO).unwrap();
        let failed = Err(Error::Once("no database".to_string()));
        assert_eq!(queue.work(ZERO, &Broken(true), never), failed);
        assert_eq!(service.jobs.lock().unwrap().len(), 1);
        // One that succeeded is deleted: it would only run again.
        service.now.store(300, SeqCst);
        assert_eq!(queue.work(ZERO, &Broken(false), |_| Ok(())), failed);
        assert_eq!(service.jobs.lock().unwrap().len(), 0);
    });
}

#[test]
fn a_request_asks_for_what_was_meant() {
    with_queue(|queue, service| {
        queue.send("b", Duration::from_millis(1500)).unwrap();
        queue.clone().hold(Duration::from_secs(1 << 40)).receive(Duration::from_secs(60)).unwrap();
        queue.clone().hold(ZERO).receive(ZERO).unwrap();
        let asked: Vec<String> = service.asked.lock().unwrap().iter().map(|(_, asked)| json::encode(asked)).collect();
        let url = format!("{queue:?}").split('"').find(|part| part.ends_with("/jobs")).unwrap().to_string();
        let receive = |wait, hidden| {
            format!(r#"{{"MaxNumberOfMessages":1,"WaitTimeSeconds":{wait},"VisibilityTimeout":{hidden},"AttributeNames":["ApproximateReceiveCount"],"QueueUrl":"{url}"}}"#)
        };
        let send = format!(r#"{{"MessageBody":"b","DelaySeconds":2,"QueueUrl":"{url}"}}"#);
        assert_eq!(asked, [send, receive(20, 43200), receive(0, 1)]);
    });
}

#[test]
fn a_job_that_the_queue_would_refuse_is_not_sent() {
    with_queue(|queue, service| {
        for bad in ["".to_string(), "b".repeat(MAX_BODY + 1), "a\0".to_string(), "\u{1b}".to_string(), "\u{ffff}".to_string()] {
            assert!(matches!(queue.send(&bad, ZERO), Err(Error::BadJob(_))), "{}", bad.len());
        }
        assert!(matches!(queue.send("b", Duration::from_millis(900_001)), Err(Error::BadJob(_))));
        assert!(service.actions().is_empty());
        queue.send(&"\t".repeat(MAX_BODY), Duration::from_secs(900)).unwrap();
        queue.send("\r\n\u{7f}\u{fffd}\u{10ffff}", ZERO).unwrap();
        // The longest comes back whole.
        service.now.store(900, SeqCst);
        assert_eq!(queue.receive(ZERO).unwrap().unwrap().body.len(), MAX_BODY);
    });
}

#[test]
fn an_answer_that_cannot_be_read_is_an_error() {
    with_queue(|queue, service| {
        let good = message("i", "SECRET-BODY", "1", "r");
        let two = good.replace("]}", ",{}]}");
        for bad in ["", "[]", r#"{"Messages":{}}"#, &two, &good.replace(r#""1""#, r#""x""#), &good.replace("ReceiptHandle", "R"), &good.replace("MessageId", "M"), &good.replace(r#""Body""#, r#""B""#)] {
            *service.says.lock().unwrap() = Some((200, bad.to_string()));
            assert_eq!(queue.receive(ZERO), Err(Error::Unreadable), "{bad}");
        }
        for empty in ["{}", r#"{"Messages":[]}"#] {
            *service.says.lock().unwrap() = Some((200, empty.to_string()));
            assert_eq!(queue.receive(ZERO), Ok(None));
            assert_eq!(queue.send("b", ZERO), Err(Error::Unreadable));
        }
        let refused = r#"{"__type":"com.amazonaws.sqs#QueueDoesNotExist","message":"no"}"#;
        *service.says.lock().unwrap() = Some((400, refused.to_string()));
        let error = Error::Service(400, "QueueDoesNotExist".to_string());
        assert_eq!(queue.receive(ZERO), Err(error.clone()));
        // A delete that was refused is no success.
        let job = Job { id: "i".into(), body: "SECRET-BODY".into(), tries: 1, receipt: "r".into() };
        assert_eq!((queue.delete(&job), queue.keep(&job, ZERO)), (Err(error.clone()), Err(error)));
        assert_eq!(format!("{job:?}"), r#"Job("i", delivered 1 times)"#);
        *service.says.lock().unwrap() = Some((200, " ".repeat(7 * 1024 * 1024 + 1)));
        assert!(matches!(queue.receive(ZERO), Err(Error::Connection(client::Error::TooLarge(_)))));
    });
}

#[test]
fn a_queue_is_reached_over_https_only() {
    assert!(queue("https://sqs.eu-central-1.amazonaws.com/123456789012/jobs").is_ok());
    for bad in ["http://sqs.eu-central-1.amazonaws.com/123456789012/jobs", "https://sqs.eu-central-1.amazonaws.com/", "jobs"] {
        assert!(matches!(queue(bad), Err(Error::BadQueue(_))), "{bad}");
    }
    let printed = format!("{:?}", queue("https://sqs.eu-central-1.amazonaws.com/123456789012/jobs"));
    assert!(!printed.contains("EXAMPLE"), "{printed}");
}

// ---- scheduled calls ----

const NOW: u64 = 1_550_182_400;
/// The claims in Google's own example of such a token.
const CLAIMS: &str = r#"{"aud":"https://example.com","azp":"113774264463038321964","email":"gae-gcp@appspot.gserviceaccount.com","sub":"113774264463038321964","email_verified":true,"exp":1550185935,"iat":1550182335,"iss":"https://accounts.google.com"}"#;
const CALLER: Caller<'static> = Caller { audience: "https://example.com", account: "113774264463038321964" };

fn signer(secret: u8) -> p256::SigningKey {
    p256::SigningKey::from_bytes(&[secret; 32]).unwrap()
}

/// A key set as Google publishes one, with a key of our own.
fn keys() -> KeySet {
    let point = signer(7).public_key();
    let (x, y) = (base64url::encode(&point[1..33]), base64url::encode(&point[33..]));
    KeySet::from_json(&format!(r#"{{"keys":[{{"kty":"EC","crv":"P-256","kid":"k1","x":"{x}","y":"{y}"}}]}}"#)).unwrap()
}

fn token(secret: u8, claims: &str) -> String {
    let input = format!("{}.{}", base64url::encode(br#"{"alg":"ES256","kid":"k1"}"#), base64url::encode(claims.as_bytes()));
    let signature = signer(secret).sign(input.as_bytes()).to_bytes();
    format!("{input}.{}", base64url::encode(&signature))
}

fn call(fields: &[(&str, &str)], now: u64) -> Result<Option<String>, Forged> {
    let headers = fields.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect();
    let request = Request { method: "POST".to_string(), path: "/tasks/daily".to_string(), query: None, version: (1, 1), headers };
    check(&request, &keys(), now, &CALLER)
}

fn call_with(token: &str, now: u64) -> Result<Option<String>, Forged> {
    call(&[("Authorization", &format!("Bearer {token}"))], now)
}

#[test]
fn a_scheduled_call_is_known_and_has_a_name() {
    let good = token(7, CLAIMS);
    assert_eq!(call_with(&good, NOW), Ok(None));
    let field = format!("Bearer {good}");
    let all = [("Authorization", field.as_str()), ("X-CloudScheduler-JobName", "daily"), ("X-CloudScheduler-ScheduleTime", "2026-12-23T00:00:00Z")];
    // The same for each try, so a run that was done is known.
    let once = Recent::new(10);
    for done in [false, true] {
        let name = call(&all, NOW).unwrap().unwrap();
        assert_eq!((name.as_str(), once.is_done(&name)), ("daily 2026-12-23T00:00:00Z", Ok(done)));
        once.set_done(&name).unwrap();
    }
    assert_eq!(call(&all[..2], NOW), Ok(None));
}

#[test]
fn a_forged_scheduled_call_is_refused() {
    // Fields that anyone can send.
    let fields = [("X-CloudScheduler", "true"), ("X-CloudScheduler-JobName", "daily"), ("X-CloudScheduler-ScheduleTime", "t")];
    assert_eq!(call(&fields, NOW), Err(Forged::NoToken));
    assert_eq!(call(&[("Authorization", "Basic YTpi")], NOW), Err(Forged::NoToken));
    // Signed by another.
    assert_eq!(call_with(&token(8, CLAIMS), NOW), Err(Forged::Token(Failure::BadSignature)));
    // Signed by Google for something else.
    let with = |old: &str, new: &str| {
        assert!(CLAIMS.contains(old));
        call_with(&token(7, &CLAIMS.replace(old, new)), NOW)
    };
    assert_eq!(with("https://example.com", "https://other.example"), Err(Forged::Token(Failure::Audience)));
    assert_eq!(with("https://accounts.google.com", "https://accounts.example"), Err(Forged::Token(Failure::Issuer)));
    // Of another account: also one that calls itself by the same address.
    assert_eq!(with("113774264463038321964", "2"), Err(Forged::Token(Failure::Audience)));
    assert_eq!(with(r#""azp":"113774264463038321964","#, ""), Ok(None));
    assert_eq!(with(r#""sub":"113774264463038321964""#, r#""sub":"2""#), Err(Forged::Account));
    // An old one.
    assert_eq!(call_with(&token(7, CLAIMS), 1_550_185_935 + 30), Err(Forged::Token(Failure::Expired)));
}
