//! Tests for notifications: pure quoting and queue limits, then the whole
//! client against scripted loopback servers.

use crate::error::Error;
use crate::message::TxStatus;
use crate::notify::{is_listen_statement, quote_channel, quote_literal, Notification, Queue};
use crate::{Config, Connection, Options, Pool, PoolOptions};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::JoinHandle;
use std::time::Duration;

fn frame(ty: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![ty];
    out.extend_from_slice(&((body.len() + 4) as i32).to_be_bytes());
    out.extend_from_slice(body);
    out
}

fn cstr(text: &str) -> Vec<u8> {
    let mut bytes = text.as_bytes().to_vec();
    bytes.push(0);
    bytes
}

fn ready(status: u8) -> Vec<u8> {
    frame(b'Z', &[status])
}

fn error_body(fields: &[(u8, &str)]) -> Vec<u8> {
    let mut body = Vec::new();
    for (code, value) in fields {
        body.push(*code);
        body.extend(cstr(value));
    }
    body.push(0);
    body
}

fn notification(pid: i32, channel: &str, payload: &str) -> Vec<u8> {
    let mut body = pid.to_be_bytes().to_vec();
    body.extend(cstr(channel));
    body.extend(cstr(payload));
    frame(b'A', &body)
}

/// The server side of one scripted connection.
struct Peer {
    stream: TcpStream,
}

impl Peer {
    fn read_exact(&mut self, n: usize) -> Vec<u8> {
        let mut bytes = vec![0; n];
        self.stream.read_exact(&mut bytes).expect("the client sent less than the script expects");
        bytes
    }

    fn startup(&mut self) {
        let length = self.read_exact(4);
        let length = i32::from_be_bytes([length[0], length[1], length[2], length[3]]) as usize;
        let _ = self.read_exact(length - 4);
    }

    fn msg(&mut self) -> (u8, Vec<u8>) {
        let head = self.read_exact(5);
        let length = i32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
        (head[0], self.read_exact(length - 4))
    }

    fn send(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).unwrap();
    }

    /// Signs in without SCRAM: AuthenticationOk, then ReadyForQuery.
    fn trust_login(&mut self) {
        self.startup();
        let auth = frame(b'R', &0i32.to_be_bytes());
        self.send(&auth);
        self.send(&ready(b'I'));
    }

    /// Reads Parse, Bind, Describe, Execute and Sync and returns the SQL.
    fn query(&mut self) -> String {
        let frames: Vec<(u8, Vec<u8>)> = (0..5).map(|_| self.msg()).collect();
        let types: Vec<u8> = frames.iter().map(|frame| frame.0).collect();
        assert_eq!(types, b"PBDES");
        let parse = &frames[0].1;
        let sql_end = parse[1..].iter().position(|&b| b == 0).unwrap() + 1;
        String::from_utf8(parse[1..sql_end].to_vec()).unwrap()
    }

    /// A successful no-row answer, with asynchronous bytes before its tag.
    fn answer(&mut self, tag: &str, extra: &[u8]) {
        self.answer_status(tag, b'I', extra);
    }

    /// A successful no-row answer whose `ReadyForQuery` carries `status`
    /// (`b'I'`, `b'T'` or `b'E'`), with asynchronous bytes before its tag.
    fn answer_status(&mut self, tag: &str, status: u8, extra: &[u8]) {
        let mut out = frame(b'1', &[]);
        out.extend(frame(b'2', &[]));
        out.extend(frame(b'n', &[]));
        out.extend_from_slice(extra);
        out.extend(frame(b'C', &cstr(tag)));
        out.extend(ready(status));
        self.send(&out);
    }

    /// A non-fatal error, then ReadyForQuery with `status`.
    fn fail(&mut self, code: &str, message: &str, status: u8) {
        let body = error_body(&[(b'S', "ERROR"), (b'V', "ERROR"), (b'C', code), (b'M', message)]);
        let mut out = frame(b'E', &body);
        out.extend(ready(status));
        self.send(&out);
    }

    fn expect_terminate(&mut self) {
        assert_eq!(self.msg(), (b'X', vec![]));
    }

    fn closed(&mut self) -> bool {
        self.stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut one = [0u8; 1];
        matches!(self.stream.read(&mut one), Ok(0) | Err(_))
    }
}

struct Fake {
    port: u16,
    thread: JoinHandle<()>,
}

impl Fake {
    fn start(script: impl FnOnce(&mut Peer) + Send + 'static) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let thread = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            script(&mut Peer { stream });
        });
        Fake { port, thread }
    }

    /// Two sessions on one listener, for the pool's listening-connection test.
    fn start_pool() -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let thread = std::thread::spawn(move || {
            for n in 0..2 {
                let (stream, _) = listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut peer = Peer { stream };
                peer.trust_login();
                if n == 0 {
                    assert_eq!(peer.query(), "LISTEN \"chan\"");
                    peer.answer("LISTEN", &[]);
                    peer.expect_terminate();
                } else {
                    assert_eq!(peer.query(), "SELECT 1");
                    peer.answer("SELECT 1", &[]);
                    peer.expect_terminate();
                }
            }
        });
        Fake { port, thread }
    }

    fn config(&self) -> Config {
        Config::new("127.0.0.1", self.port, "alice")
    }

    fn finish(self) {
        self.thread.join().expect("the script of the fake server failed");
    }
}

fn options() -> Options {
    Options { connect_timeout: Duration::from_secs(2), timeout: Duration::from_secs(2), ..Options::default() }
}

#[test]
fn channel_names_and_payloads_are_quoted_safely() {
    assert_eq!(quote_channel("plain").unwrap(), "\"plain\"");
    assert_eq!(quote_channel("a\"b").unwrap(), "\"a\"\"b\"");
    assert_eq!(quote_literal("it's").unwrap(), "E'it''s'");
    // An E'...' literal delivers a backslash exactly, with standard
    // conforming strings on or off.
    assert_eq!(quote_literal("a\\b").unwrap(), "E'a\\\\b'");
    assert_eq!(quote_literal("x\\").unwrap(), "E'x\\\\'");
    assert!(matches!(quote_channel(""), Err(Error::BadRequest(_))));
    assert!(matches!(quote_channel("a\0b"), Err(Error::BadRequest(_))));
    assert!(matches!(quote_channel(&"x".repeat(64)), Err(Error::BadRequest(_))));
    assert!(matches!(quote_literal("a\0b"), Err(Error::BadRequest(_))));
}

#[test]
fn the_queue_is_bounded_and_oldest_first() {
    let note = |pid| Notification { pid, channel: "chan".into(), payload: "payload".into() };
    let mut queue = Queue::new(2, usize::MAX);
    queue.push(note(1)).unwrap();
    queue.push(note(2)).unwrap();
    assert!(matches!(queue.push(note(3)), Err(Error::TooLarge(_))));
    assert_eq!(queue.pop(), Some(note(1)));
    assert_eq!(queue.pop(), Some(note(2)));
    assert_eq!(queue.pop(), None);
    assert!(queue.is_empty());
    let mut zero = Queue::new(0, usize::MAX);
    assert!(matches!(zero.push(note(4)), Err(Error::TooLarge(_))));
}

#[test]
fn notifications_during_a_query_are_delivered_and_sql_is_quoted() {
    let fake = Fake::start(|peer| {
        peer.trust_login();
        assert_eq!(peer.query(), "LISTEN \"a\"\"b\"");
        peer.answer("LISTEN", &notification(7, "a\"b", "hello"));
        assert_eq!(peer.query(), "NOTIFY \"a\"\"b\", E'it''s'");
        peer.answer("NOTIFY", &[]);
        peer.expect_terminate();
    });
    let mut conn = Connection::connect(&fake.config(), &options()).unwrap();
    conn.listen("a\"b").unwrap();
    assert!(conn.is_listening());
    assert_eq!(conn.pending_notifications(), 1);
    assert_eq!(
        conn.next_notification(Duration::ZERO).unwrap(),
        Some(Notification { pid: 7, channel: "a\"b".into(), payload: "hello".into() })
    );
    conn.notify("a\"b", "it's").unwrap();
    drop(conn);
    fake.finish();
}

#[test]
fn next_notification_waits_for_the_socket() {
    let fake = Fake::start(|peer| {
        peer.trust_login();
        std::thread::sleep(Duration::from_millis(50));
        peer.send(&notification(8, "chan", "later"));
        peer.expect_terminate();
    });
    let mut conn = Connection::connect(&fake.config(), &options()).unwrap();
    assert_eq!(
        conn.next_notification(Duration::from_secs(2)).unwrap(),
        Some(Notification { pid: 8, channel: "chan".into(), payload: "later".into() })
    );
    drop(conn);
    fake.finish();
}

#[test]
fn a_wait_that_gets_nothing_leaves_the_connection_usable() {
    let fake = Fake::start(|peer| {
        peer.trust_login();
        // The first wait runs out of time with nothing on the wire. The
        // connection stays usable, so dropping it sends Terminate.
        std::thread::sleep(Duration::from_millis(300));
        peer.send(&notification(8, "chan", "later"));
        peer.expect_terminate();
    });
    let mut conn = Connection::connect(&fake.config(), &options()).unwrap();
    assert_eq!(conn.next_notification(Duration::from_millis(100)), Ok(None));
    assert!(conn.is_usable());
    // The peer sends a notification after the wait ended: the next wait
    // returns it.
    assert_eq!(
        conn.next_notification(Duration::from_secs(2)).unwrap(),
        Some(Notification { pid: 8, channel: "chan".into(), payload: "later".into() })
    );
    drop(conn);
    fake.finish();
}

#[test]
fn a_query_after_a_wait_that_got_nothing_works() {
    let fake = Fake::start(|peer| {
        peer.trust_login();
        assert_eq!(peer.query(), "SELECT 1");
        // The answer is delayed past the short read timeout the wait left
        // on the socket: the query only works if the next read sets its own
        // deadline again.
        std::thread::sleep(Duration::from_millis(300));
        peer.answer("SELECT 1", &[]);
        peer.expect_terminate();
    });
    let mut conn = Connection::connect(&fake.config(), &options()).unwrap();
    assert_eq!(conn.next_notification(Duration::from_millis(100)), Ok(None));
    assert!(conn.is_usable());
    assert_eq!(conn.query("SELECT 1", &[]).unwrap().len(), 0);
    drop(conn);
    fake.finish();
}

#[test]
fn a_notification_split_across_a_wait_is_delivered_whole() {
    let fake = Fake::start(|peer| {
        peer.trust_login();
        // The first half of a notification arrives while the client waits;
        // the wait runs out of time with only part of the message read, and
        // the decoder keeps those bytes. The rest arrives later.
        let whole = notification(9, "chan", "split");
        let half = whole.len() / 2;
        peer.send(&whole[..half]);
        std::thread::sleep(Duration::from_millis(500));
        peer.send(&whole[half..]);
        peer.expect_terminate();
    });
    let mut conn = Connection::connect(&fake.config(), &options()).unwrap();
    // The first half is read, then the wait ends: nothing complete arrived.
    assert_eq!(conn.next_notification(Duration::from_millis(200)), Ok(None));
    assert!(conn.is_usable());
    // The rest arrives: the next wait returns the whole notification.
    assert_eq!(
        conn.next_notification(Duration::from_secs(2)).unwrap(),
        Some(Notification { pid: 9, channel: "chan".into(), payload: "split".into() })
    );
    drop(conn);
    fake.finish();
}

#[test]
fn a_timeout_while_draining_a_server_error_makes_the_connection_unusable() {
    let fake = Fake::start(|peer| {
        peer.trust_login();
        // A non-fatal error, but no ReadyForQuery: the client is still
        // skipping when its wait runs out of time, the state of the answer
        // is unknown, and the connection becomes unusable.
        let body = error_body(&[(b'S', "ERROR"), (b'V', "ERROR"), (b'C', "42P01"), (b'M', "no such table")]);
        peer.send(&frame(b'E', &body));
        assert!(peer.closed());
    });
    let mut conn = Connection::connect(&fake.config(), &options()).unwrap();
    assert_eq!(conn.next_notification(Duration::from_millis(100)), Err(Error::Timeout));
    assert!(!conn.is_usable());
    drop(conn);
    fake.finish();
}

#[test]
fn a_pool_does_not_reuse_a_connection_that_listens() {
    let fake = Fake::start_pool();
    let pool = Pool::new(
        &fake.config(),
        &options(),
        &PoolOptions { max_size: 1, checkout_timeout: Duration::from_secs(2), ..PoolOptions::default() },
    )
    .unwrap();
    {
        let mut db = pool.get().unwrap();
        db.listen("chan").unwrap();
        assert!(db.is_listening());
    }
    {
        let mut db = pool.get().unwrap();
        assert_eq!(db.query("SELECT 1", &[]).unwrap().len(), 0);
    }
    pool.close();
    fake.finish();
}

#[test]
fn a_server_error_while_waiting_is_drained_to_ready_for_query() {
    let fake = Fake::start(|peer| {
        peer.trust_login();
        // While the client waits for a notification, the server reports a
        // non-fatal error and then ReadyForQuery. The client must read on to
        // ReadyForQuery before returning the error, so the next query works.
        peer.fail("42P01", "no such table", b'I');
        assert_eq!(peer.query(), "SELECT 1");
        peer.answer("SELECT 1", &[]);
        peer.expect_terminate();
    });
    let mut conn = Connection::connect(&fake.config(), &options()).unwrap();
    let Err(Error::Server(e)) = conn.next_notification(Duration::from_secs(2)) else { panic!("no error") };
    assert_eq!(e.sqlstate, "42P01");
    assert!(conn.is_usable());
    // The ReadyForQuery was drained: the next query gets its answer.
    assert_eq!(conn.query("SELECT 1", &[]).unwrap().len(), 0);
    drop(conn);
    fake.finish();
}

#[test]
fn unlisten_stops_listening_and_is_reflected_in_is_listening() {
    let fake = Fake::start(|peer| {
        peer.trust_login();
        assert_eq!(peer.query(), "LISTEN \"chan\"");
        peer.answer("LISTEN", &[]);
        assert_eq!(peer.query(), "UNLISTEN \"chan\"");
        peer.answer("UNLISTEN", &[]);
        peer.expect_terminate();
    });
    let mut conn = Connection::connect(&fake.config(), &options()).unwrap();
    conn.listen("chan").unwrap();
    assert!(conn.is_listening());
    conn.unlisten("chan").unwrap();
    assert!(!conn.is_listening());
    drop(conn);
    fake.finish();
}

#[test]
fn listen_and_unlisten_are_refused_while_a_transaction_is_open() {
    let fake = Fake::start(|peer| {
        peer.trust_login();
        assert_eq!(peer.query(), "BEGIN");
        peer.answer_status("BEGIN", b'T', &[]);
        // The refused calls sent nothing: the next thing on the wire is the
        // ROLLBACK.
        assert_eq!(peer.query(), "ROLLBACK");
        peer.answer_status("ROLLBACK", b'I', &[]);
        assert_eq!(peer.query(), "LISTEN \"chan\"");
        peer.answer("LISTEN", &[]);
        peer.expect_terminate();
    });
    let mut conn = Connection::connect(&fake.config(), &options()).unwrap();
    conn.query("BEGIN", &[]).unwrap();
    assert_eq!(conn.tx_status(), TxStatus::InTransaction);
    // Refused before anything is sent, and the record is unchanged: a
    // rollback could otherwise undo a LISTEN or leave an UNLISTEN undone
    // while the server still listens.
    assert!(matches!(conn.listen("chan"), Err(Error::BadRequest(_))));
    assert!(matches!(conn.unlisten("chan"), Err(Error::BadRequest(_))));
    assert!(!conn.is_listening());
    assert!(conn.is_usable());
    conn.query("ROLLBACK", &[]).unwrap();
    assert_eq!(conn.tx_status(), TxStatus::Idle);
    // Outside a transaction listen works again.
    conn.listen("chan").unwrap();
    assert!(conn.is_listening());
    drop(conn);
    fake.finish();
}

#[test]
fn a_server_error_on_listen_means_the_channel_is_not_listened() {
    let fake = Fake::start(|peer| {
        peer.trust_login();
        assert_eq!(peer.query(), "LISTEN \"chan\"");
        // The server refused LISTEN: the session does not listen, and the
        // connection is drained to ReadyForQuery and stays usable.
        peer.fail("42501", "permission denied", b'I');
        assert_eq!(peer.query(), "SELECT 1");
        peer.answer("SELECT 1", &[]);
        peer.expect_terminate();
    });
    let mut conn = Connection::connect(&fake.config(), &options()).unwrap();
    assert!(matches!(conn.listen("chan"), Err(Error::Server(_))));
    assert!(!conn.is_listening());
    assert!(conn.is_usable());
    assert_eq!(conn.query("SELECT 1", &[]).unwrap().len(), 0);
    drop(conn);
    fake.finish();
}

#[test]
fn a_notification_over_the_queue_bound_fails_the_query() {
    let fake = Fake::start(|peer| {
        peer.trust_login();
        assert_eq!(peer.query(), "SELECT 1");
        // Two notifications with a queue bound of one: the second overflows.
        let mut extra = Vec::new();
        extra.extend(notification(1, "chan", "one"));
        extra.extend(notification(2, "chan", "two"));
        peer.answer("SELECT 1", &extra);
        // The queue overflow made the connection unusable: dropping it
        // shuts the socket without a Terminate message.
        assert!(peer.closed());
    });
    let mut conn = Connection::connect(&fake.config(), &Options { max_notifications: 1, ..options() }).unwrap();
    assert!(matches!(conn.query("SELECT 1", &[]), Err(Error::TooLarge(_))));
    assert!(!conn.is_usable());
    drop(conn);
    fake.finish();
}

#[test]
fn a_notification_during_sign_in_is_queued() {
    let fake = Fake::start(|peer| {
        peer.startup();
        // A notification arrives before the sign-in completes.
        peer.send(&notification(5, "chan", "early"));
        let auth = frame(b'R', &0i32.to_be_bytes());
        peer.send(&auth);
        peer.send(&ready(b'I'));
        peer.expect_terminate();
    });
    let mut conn = Connection::connect(&fake.config(), &options()).unwrap();
    assert_eq!(conn.pending_notifications(), 1);
    assert_eq!(
        conn.next_notification(Duration::ZERO).unwrap(),
        Some(Notification { pid: 5, channel: "chan".into(), payload: "early".into() })
    );
    drop(conn);
    fake.finish();
}

#[test]
fn raw_listen_and_unlisten_are_refused_in_query() {
    // The first keyword, after whitespace and comments, decides.
    assert!(is_listen_statement("LISTEN \"chan\""));
    assert!(is_listen_statement("listen \"chan\""));
    assert!(is_listen_statement("  UNLISTEN \"chan\""));
    assert!(is_listen_statement("-- a comment\nLISTEN \"chan\""));
    assert!(is_listen_statement("/* a /* nested */ comment */ UNLISTEN \"chan\""));
    assert!(!is_listen_statement("SELECT 1"));
    assert!(!is_listen_statement("NOTIFY \"chan\", 'x'"));
    assert!(!is_listen_statement("LISTEN2 \"chan\""));
    assert!(!is_listen_statement(""));
}

#[test]
fn a_carriage_return_ends_a_line_comment_before_the_keyword() {
    // PostgreSQL ends a `--` comment at `\r` as well as `\n`, so a statement
    // after a bare-CR comment still starts with its keyword: the guard must
    // see it and refuse, or the server runs it while the client's record of
    // what the connection listens on stays empty.
    assert!(is_listen_statement("--x\rLISTEN \"chan\""));
    assert!(is_listen_statement("--x\rUNLISTEN \"chan\""));
    assert!(is_listen_statement("--x\r\nLISTEN \"chan\""));
    // A comment with nothing after it still has no keyword.
    assert!(!is_listen_statement("--x\r"));
}

#[test]
fn a_raw_listen_in_query_is_refused_and_sends_nothing() {
    let fake = Fake::start(|peer| {
        peer.trust_login();
        // Both statements were refused before anything was sent, so the only
        // thing the server sees is the Terminate on drop.
        peer.expect_terminate();
    });
    let mut conn = Connection::connect(&fake.config(), &options()).unwrap();
    assert!(matches!(conn.query("LISTEN \"chan\"", &[]), Err(Error::BadRequest(_))));
    assert!(matches!(conn.query("UNLISTEN *", &[]), Err(Error::BadRequest(_))));
    // A bare carriage return ends the comment for PostgreSQL too.
    assert!(matches!(conn.query("--x\rLISTEN \"chan\"", &[]), Err(Error::BadRequest(_))));
    assert!(matches!(conn.query("--x\rUNLISTEN \"chan\"", &[]), Err(Error::BadRequest(_))));
    assert!(!conn.is_listening());
    drop(conn);
    fake.finish();
}

#[test]
fn a_refused_raw_listen_leaves_the_connection_reusable_by_the_pool() {
    let fake = Fake::start(|peer| {
        peer.trust_login();
        assert_eq!(peer.query(), "SELECT 1");
        peer.answer("SELECT 1", &[]);
        peer.expect_terminate();
    });
    let pool = Pool::new(
        &fake.config(),
        &options(),
        &PoolOptions { max_size: 1, checkout_timeout: Duration::from_secs(2), ..PoolOptions::default() },
    )
    .unwrap();
    {
        let mut db = pool.get().unwrap();
        // Refused before anything was sent: the session never listens, so the
        // connection goes back to the pool and is handed out again.
        assert!(matches!(db.query("LISTEN \"chan\"", &[]), Err(Error::BadRequest(_))));
        assert!(!db.is_listening());
    }
    {
        let mut db = pool.get().unwrap();
        assert_eq!(db.query("SELECT 1", &[]).unwrap().len(), 0);
    }
    pool.close();
    fake.finish();
}

#[test]
fn the_queue_is_bounded_in_bytes_too() {
    let note = |payload: &str| Notification { pid: 1, channel: "chan".into(), payload: payload.into() };
    let mut queue = Queue::new(10, 10);
    // "chan" (4 bytes) + "12345" (5) = 9: in. One more notification would
    // pass the byte bound of 10.
    queue.push(note("12345")).unwrap();
    assert!(matches!(queue.push(note("1")), Err(Error::TooLarge(_))));
    assert_eq!(queue.pop(), Some(note("12345")));
    // Popping frees the bytes again.
    queue.push(note("12345")).unwrap();
    assert_eq!(queue.len(), 1);
}

#[test]
fn a_notification_over_the_byte_bound_fails_the_query() {
    let fake = Fake::start(|peer| {
        peer.trust_login();
        assert_eq!(peer.query(), "SELECT 1");
        // One notification whose channel and payload are over the byte
        // bound: the queue refuses it and the connection becomes unusable.
        peer.answer("SELECT 1", &notification(1, "chan", &"x".repeat(100)));
        assert!(peer.closed());
    });
    let mut conn = Connection::connect(&fake.config(), &Options { max_notification_bytes: 10, ..options() }).unwrap();
    assert!(matches!(conn.query("SELECT 1", &[]), Err(Error::TooLarge(_))));
    assert!(!conn.is_usable());
    drop(conn);
    fake.finish();
}

#[test]
fn a_payload_with_a_backslash_is_quoted_for_any_standard_conforming_strings_setting() {
    let fake = Fake::start(|peer| {
        peer.trust_login();
        // An E'...' literal processes backslash escapes whether or not
        // standard conforming strings are on, so the payload is delivered
        // exactly: `a\b'c` travels as E'a\\b''c'.
        assert_eq!(peer.query(), "NOTIFY \"chan\", E'a\\\\b''c'");
        peer.answer("NOTIFY", &[]);
        peer.expect_terminate();
    });
    let mut conn = Connection::connect(&fake.config(), &options()).unwrap();
    conn.notify("chan", "a\\b'c").unwrap();
    drop(conn);
    fake.finish();
}

#[test]
fn a_pooled_connection_does_not_hand_on_notifications() {
    let fake = Fake::start(|peer| {
        peer.trust_login();
        assert_eq!(peer.query(), "LISTEN \"pq\"");
        peer.answer("LISTEN", &[]);
        assert_eq!(peer.query(), "SELECT 1");
        peer.answer("SELECT 1", &notification(7, "pq", "secret of the first caller"));
        assert_eq!(peer.query(), "UNLISTEN \"pq\"");
        peer.answer("UNLISTEN", &[]);
        // A notification nobody listened for, on the next caller's query.
        assert_eq!(peer.query(), "SELECT 2");
        peer.answer("SELECT 1", &notification(7, "pq", "late"));
        peer.expect_terminate();
    });
    let pool = Pool::new(
        &fake.config(),
        &options(),
        &PoolOptions { max_size: 1, checkout_timeout: Duration::from_secs(2), ..PoolOptions::default() },
    )
    .unwrap();
    {
        let mut first = pool.get().unwrap();
        first.listen("pq").unwrap();
        first.query("SELECT 1", &[]).unwrap();
        assert_eq!(first.pending_notifications(), 1);
        first.unlisten("pq").unwrap();
        assert_eq!(first.pending_notifications(), 0);
    }
    {
        let mut second = pool.get().unwrap();
        second.query("SELECT 2", &[]).unwrap();
    }
    {
        let third = pool.get().unwrap();
        assert_eq!(third.pending_notifications(), 0);
    }
    pool.close();
    fake.finish();
}
