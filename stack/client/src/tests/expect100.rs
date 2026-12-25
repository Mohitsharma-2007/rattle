//! `Expect: 100-continue` (RFC 9110 section 10.1.1) in `send`, against a
//! hand-written peer: the head goes first, the body only after a `100
//! Continue` or a short wait; a final status instead of `100` is returned
//! without the body; other interim `1xx` answers are skipped; if no answer
//! arrives in time the body is sent anyway. Bytes read during the wait are
//! kept, so an answer split across the wait is still read whole.

use crate::request::Request;
use crate::{send, Error, Options, CONTINUE_WAIT, MAX_INTERIM};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

fn options() -> Options {
    Options { timeout: Duration::from_secs(10), ..Options::default() }
}

fn bind() -> (TcpListener, SocketAddr) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    (listener, address)
}

/// What a fake server does after reading the request head.
enum Script {
    /// Send `100 Continue`, read the body, then send the final answer.
    Continue(Vec<u8>),
    /// Send a final status at once and close, without reading the body.
    Final(u16),
    /// Send nothing at all; read the body when the client sends it after
    /// its wait, then send the final answer.
    Silent(Vec<u8>),
    /// Send another interim (`103`) before the `100 Continue`.
    EarlyContinue(Vec<u8>),
    /// Send another interim (`103`) before a final status.
    EarlyFinal(u16),
    /// Send `before` other interims, then `100 Continue`, read the body, then
    /// `after` more interims before the final answer.
    Interim { before: usize, after: usize },
    /// Send `before` other interims without a `100 Continue`, read the body
    /// once the wait ends, then `after` more interims and the final answer.
    InterimTimeout { before: usize, after: usize },
}

/// A fake server: reads the request head, acts by `script`, and gives back
/// everything it read from the client (head and, when sent, body).
fn fake_server(script: Script) -> (SocketAddr, std::thread::JoinHandle<Vec<u8>>) {
    let (listener, address) = bind();
    let thread = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_nodelay(true).unwrap();
        // Read the request head, one byte at a time.
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        let text = String::from_utf8_lossy(&head).to_lowercase();
        let length: usize = text
            .split("content-length: ")
            .nth(1)
            .map_or(0, |t| t.split("\r\n").next().unwrap().parse().unwrap());
        let mut received = head;
        match script {
            Script::Continue(final_answer) => {
                stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").unwrap();
                let mut body = vec![0u8; length];
                stream.read_exact(&mut body).unwrap();
                received.extend_from_slice(&body);
                stream.write_all(&final_answer).unwrap();
            }
            Script::Final(status) => {
                let answer = format!("HTTP/1.1 {status} Final\r\nContent-Length: 0\r\n\r\n");
                stream.write_all(answer.as_bytes()).unwrap();
                // The body is never sent; close without reading it.
            }
            Script::Silent(final_answer) => {
                // The client sends the body after its wait for `100`.
                let mut body = vec![0u8; length];
                stream.read_exact(&mut body).unwrap();
                received.extend_from_slice(&body);
                stream.write_all(&final_answer).unwrap();
            }
            Script::EarlyContinue(final_answer) => {
                stream.write_all(b"HTTP/1.1 103 Early Hints\r\n\r\n").unwrap();
                stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").unwrap();
                let mut body = vec![0u8; length];
                stream.read_exact(&mut body).unwrap();
                received.extend_from_slice(&body);
                stream.write_all(&final_answer).unwrap();
            }
            Script::EarlyFinal(status) => {
                stream.write_all(b"HTTP/1.1 103 Early Hints\r\n\r\n").unwrap();
                let answer = format!("HTTP/1.1 {status} Final\r\nContent-Length: 0\r\n\r\n");
                stream.write_all(answer.as_bytes()).unwrap();
            }
            Script::Interim { before, after } => {
                for _ in 0..before {
                    stream.write_all(b"HTTP/1.1 103 Early Hints\r\n\r\n").unwrap();
                }
                stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").unwrap();
                let mut body = vec![0u8; length];
                stream.read_exact(&mut body).unwrap();
                received.extend_from_slice(&body);
                for _ in 0..after {
                    let _ = stream.write_all(b"HTTP/1.1 103 Early Hints\r\n\r\n");
                }
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
            }
            Script::InterimTimeout { before, after } => {
                for _ in 0..before {
                    stream.write_all(b"HTTP/1.1 103 Early Hints\r\n\r\n").unwrap();
                }
                let mut body = vec![0u8; length];
                stream.read_exact(&mut body).unwrap();
                received.extend_from_slice(&body);
                for _ in 0..after {
                    let _ = stream.write_all(b"HTTP/1.1 103 Early Hints\r\n\r\n");
                }
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
            }
        }
        received
    });
    (address, thread)
}

fn post(address: SocketAddr) -> Request {
    Request::new("POST", &format!("http://{address}/upload")).unwrap().body(b"some bytes").expect_continue()
}

/// Reads the request head of one connection, one byte at a time.
fn read_request_head(stream: &mut TcpStream) -> Vec<u8> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    head
}

/// The `Content-Length` of a request head read by `read_request_head`.
fn content_length(head: &[u8]) -> usize {
    let text = String::from_utf8_lossy(head).to_lowercase();
    text.split("content-length: ")
        .nth(1)
        .map_or(0, |t| t.split("\r\n").next().unwrap().parse().unwrap())
}

#[test]
fn the_head_is_written_first_and_the_expect_field_is_sent() {
    let request = Request::new("POST", "http://example.com:8080/a").unwrap().header("X-Id", "7").unwrap().body(b"hello").expect_continue();
    assert!(request.expects_continue());
    assert_eq!(
        String::from_utf8(request.head_bytes()).unwrap(),
        "POST /a HTTP/1.1\r\nHost: example.com:8080\r\nX-Id: 7\r\nExpect: 100-continue\r\n\
         Content-Length: 5\r\nConnection: close\r\n\r\n"
    );
    assert_eq!(request.body_bytes(), b"hello");
    // `to_bytes` is head and body together, as before.
    assert_eq!(
        String::from_utf8(request.to_bytes()).unwrap(),
        "POST /a HTTP/1.1\r\nHost: example.com:8080\r\nX-Id: 7\r\nExpect: 100-continue\r\n\
         Content-Length: 5\r\nConnection: close\r\n\r\nhello"
    );
    // Without the opt-in, no `Expect` field is written.
    let plain = Request::new("POST", "http://example.com:8080/a").unwrap().body(b"hello");
    assert!(!plain.expects_continue());
    assert!(!String::from_utf8(plain.head_bytes()).unwrap().contains("Expect"));
}

#[test]
fn a_100_continue_comes_before_the_body_is_sent() {
    let final_answer = b"HTTP/1.1 201 Created\r\nContent-Length: 2\r\n\r\nok".to_vec();
    let (address, thread) = fake_server(Script::Continue(final_answer));
    let r = send(&post(address), &options()).unwrap();
    assert_eq!((r.status, r.body.as_slice()), (201, &b"ok"[..]));
    // The server read the head and then the body, in that order.
    let received = String::from_utf8(thread.join().unwrap()).unwrap();
    let head_end = received.find("\r\n\r\n").unwrap() + 4;
    assert!(received[..head_end].contains("Expect: 100-continue\r\n"));
    assert_eq!(&received[head_end..], "some bytes");
}

#[test]
fn a_final_status_instead_of_100_is_returned_without_the_body() {
    for status in [401, 417] {
        let (address, thread) = fake_server(Script::Final(status));
        let r = send(&post(address), &options()).unwrap();
        assert_eq!(r.status, status);
        assert!(r.body.is_empty());
        // The server read only the head: the body was never sent.
        let received = thread.join().unwrap();
        assert!(received.ends_with(b"\r\n\r\n"), "{}", String::from_utf8_lossy(&received));
    }
}

#[test]
fn no_answer_in_time_sends_the_body_anyway() {
    let final_answer = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec();
    let (address, thread) = fake_server(Script::Silent(final_answer));
    let started = std::time::Instant::now();
    let r = send(&post(address), &options()).unwrap();
    assert_eq!((r.status, r.body.as_slice()), (200, &b"ok"[..]));
    // The client waited about CONTINUE_WAIT for the 100, then sent the body.
    assert!(started.elapsed() >= CONTINUE_WAIT, "{:?}", started.elapsed());
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    let received = String::from_utf8(thread.join().unwrap()).unwrap();
    let head_end = received.find("\r\n\r\n").unwrap() + 4;
    assert_eq!(&received[head_end..], "some bytes");
}

#[test]
fn other_interim_answers_are_skipped_on_the_way() {
    // A 103 before the 100: the body goes after the 100.
    let final_answer = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec();
    let (address, thread) = fake_server(Script::EarlyContinue(final_answer));
    let r = send(&post(address), &options()).unwrap();
    assert_eq!((r.status, r.body.as_slice()), (200, &b"ok"[..]));
    let received = String::from_utf8(thread.join().unwrap()).unwrap();
    let head_end = received.find("\r\n\r\n").unwrap() + 4;
    assert_eq!(&received[head_end..], "some bytes");

    // A 103 before a final status: the final one is returned without the body.
    let (address, thread) = fake_server(Script::EarlyFinal(417));
    let r = send(&post(address), &options()).unwrap();
    assert_eq!(r.status, 417);
    assert!(r.body.is_empty());
    let received = thread.join().unwrap();
    assert!(received.ends_with(b"\r\n\r\n"));
}

#[test]
fn interim_answers_share_their_limit_across_the_expect_wait() {
    // Eight before the 100 plus one after it is nine: over MAX_INTERIM.
    let (address, thread) = fake_server(Script::Interim { before: MAX_INTERIM, after: 1 });
    assert!(matches!(send(&post(address), &options()), Err(Error::TooLarge(_))));
    thread.join().unwrap();
    // Eight before the 100 and none after is exactly the limit.
    let (address, thread) = fake_server(Script::Interim { before: MAX_INTERIM, after: 0 });
    let r = send(&post(address), &options()).unwrap();
    assert_eq!((r.status, r.body.as_slice()), (200, &b"ok"[..]));
    thread.join().unwrap();
    // Three before and four after is seven, under the limit, and the final
    // answer still arrives whole.
    let (address, thread) = fake_server(Script::Interim { before: 3, after: 4 });
    let r = send(&post(address), &options()).unwrap();
    assert_eq!((r.status, r.body.as_slice()), (200, &b"ok"[..]));
    thread.join().unwrap();
    // The same budget applies when the wait times out without a 100: eight
    // before the wait and one after the body is nine.
    let (address, thread) = fake_server(Script::InterimTimeout { before: MAX_INTERIM, after: 1 });
    assert!(matches!(send(&post(address), &options()), Err(Error::TooLarge(_))));
    thread.join().unwrap();
}

#[test]
fn an_empty_body_with_the_opt_in_takes_the_normal_path() {
    // No body to wait for: the head and the (empty) body go together, and a
    // `100 Continue` from the server is skipped like any other interim.
    let (listener, address) = bind();
    let thread = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        stream
            .write_all(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
            .unwrap();
        head
    });
    let request = Request::new("POST", &format!("http://{address}/empty")).unwrap().expect_continue();
    let r = send(&request, &options()).unwrap();
    assert_eq!((r.status, r.body.as_slice()), (200, &b"ok"[..]));
    let received = String::from_utf8(thread.join().unwrap()).unwrap();
    // RFC 9110 section 10.1.1: never for a request without content.
    assert!(!received.contains("Expect:"), "{received}");
    assert!(received.contains("Content-Length: 0\r\n"));
}

#[test]
fn a_request_without_the_opt_in_is_sent_all_at_once() {
    // No `Expect` field, no two-phase send: the server reads the head and
    // the body together, and its `100 Continue` is skipped by `read_head`.
    let (listener, address) = bind();
    let thread = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut received = Vec::new();
        let mut byte = [0u8; 1];
        while !received.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            received.push(byte[0]);
        }
        let text = String::from_utf8_lossy(&received).to_lowercase();
        let length: usize = text
            .split("content-length: ")
            .nth(1)
            .map_or(0, |t| t.split("\r\n").next().unwrap().parse().unwrap());
        let mut body = vec![0u8; length];
        stream.read_exact(&mut body).unwrap();
        received.extend_from_slice(&body);
        stream
            .write_all(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
            .unwrap();
        received
    });
    let request = Request::new("POST", &format!("http://{address}/plain")).unwrap().body(b"some bytes");
    let r = send(&request, &options()).unwrap();
    assert_eq!((r.status, r.body.as_slice()), (200, &b"ok"[..]));
    let received = String::from_utf8(thread.join().unwrap()).unwrap();
    assert!(!received.contains("Expect"));
    let head_end = received.find("\r\n\r\n").unwrap() + 4;
    assert_eq!(&received[head_end..], "some bytes");
}

#[test]
fn the_wait_for_100_never_passes_the_overall_timeout() {
    // A server that says nothing at all, and an overall timeout shorter than
    // CONTINUE_WAIT: the client gives up on the 100 at the overall deadline
    // and reports a timeout, without sending the body.
    let (listener, address) = bind();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if stream.read_exact(&mut byte).is_err() {
                return head;
            }
            head.push(byte[0]);
        }
        // Say nothing; hold the connection open.
        std::thread::sleep(Duration::from_secs(5));
        head
    });
    let quick = Options { timeout: Duration::from_millis(200), ..options() };
    let started = std::time::Instant::now();
    let request = Request::new("POST", &format!("http://{address}/slow")).unwrap().body(b"some bytes").expect_continue();
    assert_eq!(send(&request, &quick), Err(Error::Timeout));
    // It ends at the overall deadline, not at the end of the wait for 100 (CONTINUE_WAIT is longer).
    assert!(started.elapsed() < CONTINUE_WAIT, "{:?}", started.elapsed());
    server.join().unwrap();
}

#[test]
fn a_final_head_split_across_the_wait_is_not_lost() {
    // The server starts a final answer during the wait, pauses past
    // `CONTINUE_WAIT`, then finishes it. The client sends the body after
    // its wait, as RFC 9110 section 10.1.1 allows, and must still return
    // the 417: the bytes read during the wait are the start of the answer.
    let (listener, address) = bind();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_nodelay(true).unwrap();
        let head = read_request_head(&mut stream);
        let length = content_length(&head);
        stream.write_all(b"HTTP/1.1 417 Ex").unwrap();
        std::thread::sleep(CONTINUE_WAIT + Duration::from_millis(100));
        stream.write_all(b"pectation Failed\r\nContent-Length: 0\r\n\r\n").unwrap();
        let mut body = vec![0u8; length];
        stream.read_exact(&mut body).unwrap();
        let mut received = head;
        received.extend_from_slice(&body);
        received
    });
    let started = std::time::Instant::now();
    let r = send(&post(address), &options()).unwrap();
    assert_eq!(r.status, 417);
    assert!(r.body.is_empty());
    assert!(started.elapsed() >= CONTINUE_WAIT, "{:?}", started.elapsed());
    let received = String::from_utf8(server.join().unwrap()).unwrap();
    let head_end = received.find("\r\n\r\n").unwrap() + 4;
    assert_eq!(&received[head_end..], "some bytes");
}

#[test]
fn a_100_continue_split_across_the_wait_is_not_lost() {
    // The server starts a `100 Continue` during the wait, pauses past
    // `CONTINUE_WAIT`, then finishes it, reads the body the client sends
    // after its wait, and answers. The split head is one interim answer,
    // not a malformed final one.
    let (listener, address) = bind();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_nodelay(true).unwrap();
        let head = read_request_head(&mut stream);
        let length = content_length(&head);
        stream.write_all(b"HTTP/1.1 100 Cont").unwrap();
        std::thread::sleep(CONTINUE_WAIT + Duration::from_millis(100));
        stream.write_all(b"inue\r\n\r\n").unwrap();
        let mut body = vec![0u8; length];
        stream.read_exact(&mut body).unwrap();
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").unwrap();
        let mut received = head;
        received.extend_from_slice(&body);
        received
    });
    let r = send(&post(address), &options()).unwrap();
    assert_eq!((r.status, r.body.as_slice()), (200, &b"ok"[..]));
    let received = String::from_utf8(server.join().unwrap()).unwrap();
    let head_end = received.find("\r\n\r\n").unwrap() + 4;
    assert_eq!(&received[head_end..], "some bytes");
}

#[test]
fn the_final_answer_can_arrive_with_the_100() {
    // The server sends `100 Continue` and the start of its final answer in
    // one segment, during the wait. The bytes after the `100` head are
    // kept, and read as the start of the final answer once the body is sent.
    let (listener, address) = bind();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_nodelay(true).unwrap();
        let head = read_request_head(&mut stream);
        let length = content_length(&head);
        stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Le").unwrap();
        let mut body = vec![0u8; length];
        stream.read_exact(&mut body).unwrap();
        stream.write_all(b"ngth: 2\r\n\r\nok").unwrap();
        let mut received = head;
        received.extend_from_slice(&body);
        received
    });
    let r = send(&post(address), &options()).unwrap();
    assert_eq!((r.status, r.body.as_slice()), (200, &b"ok"[..]));
    let received = String::from_utf8(server.join().unwrap()).unwrap();
    let head_end = received.find("\r\n\r\n").unwrap() + 4;
    assert_eq!(&received[head_end..], "some bytes");
}

#[test]
fn a_final_answer_with_its_body_arrives_during_the_wait() {
    // The server answers with a final status and its body in one segment,
    // during the wait, without waiting for the body. The answer, body
    // included, is returned without the request body being sent.
    let (listener, address) = bind();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_nodelay(true).unwrap();
        let head = read_request_head(&mut stream);
        stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 5\r\n\r\nhello").unwrap();
        head
    });
    let r = send(&post(address), &options()).unwrap();
    assert_eq!((r.status, r.body.as_slice()), (403, &b"hello"[..]));
    // The body was never sent: the server read only the head.
    assert!(server.join().unwrap().ends_with(b"\r\n\r\n"));
}
