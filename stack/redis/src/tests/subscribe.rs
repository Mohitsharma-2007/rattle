//! Subscribing: the pure parts of `subscribe` on values, then `Subscriber` against the fake server, over plain TCP,
//! Unix sockets and, where the transport matters, TLS.
//!
//! What is kept: a message is delivered or the caller gets an error, never neither; a confirmation is taken only
//! for the call that waits for it; a wait that runs out of time is not an error and loses no byte; a connection
//! that is lost is an error; and the ordinary `Connection` sends what it sent before.

use super::secure::{serve, short, wait_for_the_end, Pki, Secure};
use super::*;
use crate::subscribe::{classify, Call, Event, Queue, Step, Subscriptions};
use crate::{Message, QueueLimits, Subscriber};
use std::io;
use std::time::Instant;

// ---- helpers for bytes ----

fn item(kind: &str, channel: &[u8], last: Vec<u8>) -> Vec<u8> {
    array(&[bulk(kind.as_bytes()), bulk(channel), last])
}

fn subscribed(channel: &[u8], count: i64) -> Vec<u8> {
    item("subscribe", channel, integer(count))
}

fn unsubscribed(channel: &[u8], count: i64) -> Vec<u8> {
    item("unsubscribe", channel, integer(count))
}

fn message(channel: &[u8], payload: &[u8]) -> Vec<u8> {
    item("message", channel, bulk(payload))
}

/// The answer to `PING` of a RESP2 connection that has subscriptions.
fn pong() -> Vec<u8> {
    array(&[bulk(b"pong"), bulk(b"")])
}

/// The same item as a RESP3 push.
fn push(mut item: Vec<u8>) -> Vec<u8> {
    assert_eq!(item[0], b'*');
    item[0] = b'>';
    item
}

fn args(words: &[&[u8]]) -> Vec<Vec<u8>> {
    words.iter().map(|word| word.to_vec()).collect()
}

fn told(channel: &[u8], payload: &[u8]) -> Message {
    Message { channel: channel.to_vec(), payload: payload.to_vec() }
}

fn value(bytes: &[u8]) -> Value {
    let mut values = parse_all(bytes, Limits::default()).unwrap();
    assert_eq!(values.len(), 1);
    values.remove(0)
}

fn subscriber(fake: &Fake) -> Subscriber {
    connect(fake).into_subscriber(QueueLimits::default())
}

const WAIT: Duration = Duration::from_secs(5);

/// Runs the scenario on both socket kinds, and over TLS.
fn over_both(options: Options, script: fn(&mut Peer), check: fn(Subscriber)) {
    over_tcp_and_tls(&options, script, check);
    #[cfg(unix)]
    check_socket(SocketKind::Unix, &options, script, check);
}

/// Clock-sensitive scenarios keep their existing transports.
fn over_tcp_and_tls(options: &Options, script: fn(&mut Peer), check: fn(Subscriber)) {
    check_socket(SocketKind::Tcp, options, script, check);
    let pki = Pki::new();
    let roots = pki.roots();
    let fake = serve(pki, script);
    check(fake.connect(&fake.config().tls(roots), options).unwrap().into_subscriber(QueueLimits::default()));
    fake.finish();
}

fn check_socket(socket: SocketKind, options: &Options, script: fn(&mut Peer), check: fn(Subscriber)) {
    let fake = socket.start(script);
    check(fake.connect(&fake.config(), options).unwrap().into_subscriber(QueueLimits::default()));
    fake.finish();
}

// ---- the pure parts ----

#[test]
fn the_queue_refuses_what_is_over_its_count_or_its_bytes() {
    let mut queue = Queue::new(QueueLimits { max_messages: 2, max_message_bytes: 10 });
    queue.push(told(b"a", b"1234")).unwrap();
    queue.push(told(b"a", b"1234")).unwrap();
    // The third is one too many, though its bytes would fit.
    assert_eq!(queue.push(told(b"", b"")), Err(Error::TooLarge("the message queue")));
    assert_eq!(queue.len(), 2);
    // A message that is taken makes room for its count and for its bytes, the channel's included.
    assert_eq!(queue.pop(), Some(told(b"a", b"1234")));
    assert_eq!(queue.push(told(b"ab", b"1234")), Err(Error::TooLarge("the bytes of the message queue")));
    queue.push(told(b"a", b"1234")).unwrap();
    assert_eq!(queue.pop(), Some(told(b"a", b"1234")));
    assert_eq!(queue.pop(), Some(told(b"a", b"1234")));
    assert_eq!(queue.pop(), None);
    assert!(queue.is_empty());
    // Exactly the limit fits.
    queue.push(told(b"abcde", b"12345")).unwrap();
    // What the README says a subscriber holds unless told otherwise.
    let limits = QueueLimits::default();
    assert_eq!((limits.max_messages, limits.max_message_bytes), (1000, 64 * 1024 * 1024));
}

#[test]
fn every_kind_is_told_apart_as_an_array_and_as_a_push() {
    let kinds: Vec<(Vec<u8>, Event)> = vec![
        (message(b"news", b"hello"), Event::Message(told(b"news", b"hello"))),
        (subscribed(b"news", 2), Event::Subscribed { channel: b"news".to_vec(), count: 2 }),
        (unsubscribed(b"news", 0), Event::Unsubscribed { channel: b"news".to_vec(), count: 0 }),
    ];
    for (bytes, event) in kinds {
        assert_eq!(classify(value(&bytes)), Ok(event.clone()));
        assert_eq!(classify(value(&push(bytes))), Ok(event));
    }
    // Bytes that are not text, and that look like the protocol, stay as they are.
    let odd = b"\xff\x00\r\n$3\r\n";
    assert_eq!(classify(value(&message(odd, odd))), Ok(Event::Message(told(odd, odd))));
    // The example of the RESP3 specification is written with simple strings.
    assert_eq!(classify(value(b">3\r\n+message\r\n+somechannel\r\n+this is the message\r\n")), Ok(Event::Message(told(b"somechannel", b"this is the message"))));
    // `PING`: the simple string, and the array of a RESP2 connection with subscriptions.
    assert_eq!(classify(value(&simple("PONG"))), Ok(Event::Pong));
    assert_eq!(classify(value(&pong())), Ok(Event::Pong));
    // An error reply, simple or blob.
    assert_eq!(classify(value(&err("NOPERM no"))), Ok(Event::Refused("NOPERM no".to_string())));
    assert_eq!(classify(value(b"!9\r\nNOPERM no\r\n")), Ok(Event::Refused("NOPERM no".to_string())));
    // A push that is not Pub/Sub is not for the subscriber, as on a `Connection`.
    assert_eq!(classify(value(b">2\r\n$10\r\ninvalidate\r\n*1\r\n$3\r\nkey\r\n")), Ok(Event::Other));
}

#[test]
fn what_a_subscriber_can_never_be_sent_is_a_protocol_error() {
    let cases: Vec<Vec<u8>> = vec![
        simple("OK"),                                              // a reply of another command
        bulk(b"PONG"),
        integer(1),
        null_array(),
        array(&[]),                                                // no kind
        array(&[integer(1), bulk(b"a"), bulk(b"b")]),              // a kind that is not a string
        array(&[bulk(b"invalidate"), bulk(b"key")]),               // an array of no Pub/Sub kind
        array(&[bulk(b"message"), bulk(b"a")]),                    // too short
        array(&[bulk(b"message"), bulk(b"a"), bulk(b"b"), bulk(b"c")]), // too long
        array(&[bulk(b"message"), bulk(b"a"), integer(1)]),        // a payload that is not a string
        array(&[bulk(b"message"), null_bulk(), bulk(b"b")]),       // no channel
        array(&[bulk(b"subscribe"), bulk(b"a"), bulk(b"1")]),      // a count that is not an integer
        // `UNSUBSCRIBE` with no channel, with nothing subscribed: never sent by this client.
        array(&[bulk(b"unsubscribe"), null_bulk(), integer(0)]),
        array(&[bulk(b"pong"), bulk(b"other")]),                   // an echo of something we did not send
        array(&[bulk(b"pong")]),
        // Patterns and shard channels: a message of theirs is refused, as an array and as a push.
        array(&[bulk(b"pmessage"), bulk(b"n*"), bulk(b"news"), bulk(b"hello")]),
        push(array(&[bulk(b"pmessage"), bulk(b"n*"), bulk(b"news"), bulk(b"hello")])),
        item("psubscribe", b"n*", integer(1)),
        item("punsubscribe", b"n*", integer(0)),
        array(&[bulk(b"smessage"), bulk(b"news"), bulk(b"hello")]),
        push(array(&[bulk(b"smessage"), bulk(b"news"), bulk(b"hello")])),
        item("ssubscribe", b"news", integer(1)),
        item("sunsubscribe", b"news", integer(0)),
    ];
    for bytes in cases {
        let result = classify(value(&bytes));
        assert!(matches!(result, Err(Error::Protocol(_))), "{:?}: {result:?}", String::from_utf8_lossy(&bytes));
    }
}

fn confirmed(channel: &[u8], count: i64) -> Event {
    Event::Subscribed { channel: channel.to_vec(), count }
}

fn left(channel: &[u8], count: i64) -> Event {
    Event::Unsubscribed { channel: channel.to_vec(), count }
}

/// A state with `a` and `b` subscribed and no call waiting.
fn two_channels() -> Subscriptions {
    let mut state = Subscriptions::new();
    state.begin(Call::Subscribe, &[b"a", b"b"]);
    assert_eq!(state.take(confirmed(b"a", 1)), Ok(Step::More));
    assert_eq!(state.take(confirmed(b"b", 2)), Ok(Step::Done));
    state
}

fn protocol_error(result: Result<Step, Error>, what: &'static str) {
    assert_eq!(result, Err(Error::Protocol(what)));
}

#[test]
fn a_call_is_done_when_each_of_its_channels_is_confirmed() {
    let mut state = Subscriptions::new();
    // In another order than asked, with a message of the first in between, and one channel named twice.
    state.begin(Call::Subscribe, &[b"a", b"b", b"a"]);
    assert_eq!(state.take(confirmed(b"b", 1)), Ok(Step::More));
    assert_eq!(state.take(Event::Message(told(b"b", b"early"))), Ok(Step::Deliver(told(b"b", b"early"))));
    assert_eq!(state.take(confirmed(b"a", 2)), Ok(Step::More));
    assert_eq!(state.take(Event::Other), Ok(Step::More));
    assert_eq!(state.take(confirmed(b"a", 2)), Ok(Step::Done));
    assert_eq!(state.channels().iter().cloned().collect::<Vec<_>>(), args(&[b"a", b"b"]));

    // A channel that is not subscribed is confirmed too, and the count stays.
    state.begin(Call::Unsubscribe, &[b"zz", b"a"]);
    assert_eq!(state.take(left(b"zz", 2)), Ok(Step::More));
    // A message of `a` that was on its way before the server took the command.
    assert_eq!(state.take(Event::Message(told(b"a", b"late"))), Ok(Step::Deliver(told(b"a", b"late"))));
    assert_eq!(state.take(left(b"a", 1)), Ok(Step::Done));
    assert_eq!(state.channels().iter().cloned().collect::<Vec<_>>(), args(&[b"b"]));

    state.begin(Call::Ping, &[]);
    assert_eq!(state.take(Event::Message(told(b"b", b"first"))), Ok(Step::Deliver(told(b"b", b"first"))));
    assert_eq!(state.take(Event::Pong), Ok(Step::Done));
}

#[test]
fn a_confirmation_that_no_call_waits_for_is_a_protocol_error() {
    protocol_error(two_channels().take(confirmed(b"c", 3)), "a confirmation that no command waits for");
    protocol_error(two_channels().take(left(b"a", 1)), "a confirmation that no command waits for");
    // After the call is done, a second confirmation of its channel is one too many.
    let mut state = Subscriptions::new();
    state.begin(Call::Subscribe, &[b"a"]);
    assert_eq!(state.take(confirmed(b"a", 1)), Ok(Step::Done));
    protocol_error(state.take(confirmed(b"a", 1)), "a confirmation that no command waits for");
}

#[test]
fn a_confirmation_of_another_command_or_channel_is_a_protocol_error() {
    let mut state = two_channels();
    state.begin(Call::Subscribe, &[b"c"]);
    protocol_error(state.take(left(b"c", 1)), "a confirmation of another command than the one that waits");
    let mut state = two_channels();
    state.begin(Call::Unsubscribe, &[b"a"]);
    protocol_error(state.take(confirmed(b"a", 2)), "a confirmation of another command than the one that waits");
    let mut state = two_channels();
    state.begin(Call::Ping, &[]);
    protocol_error(state.take(confirmed(b"c", 3)), "a confirmation of another command than the one that waits");

    let mut state = two_channels();
    state.begin(Call::Subscribe, &[b"c", b"d"]);
    protocol_error(state.take(confirmed(b"e", 3)), "a confirmation for a channel that the command does not wait for");
    // Named once, confirmed twice.
    let mut state = two_channels();
    state.begin(Call::Subscribe, &[b"c", b"d"]);
    assert_eq!(state.take(confirmed(b"c", 3)), Ok(Step::More));
    protocol_error(state.take(confirmed(b"c", 3)), "a confirmation for a channel that the command does not wait for");
}

#[test]
fn a_count_that_is_not_ours_is_a_protocol_error() {
    // The server has a subscription that this client does not know of.
    let mut state = Subscriptions::new();
    state.begin(Call::Subscribe, &[b"a"]);
    protocol_error(state.take(confirmed(b"a", 2)), "the server counts other subscriptions than this client");
    // Or lacks one.
    let mut state = two_channels();
    state.begin(Call::Subscribe, &[b"c"]);
    protocol_error(state.take(confirmed(b"c", 2)), "the server counts other subscriptions than this client");
    // The same when unsubscribing: 0 would say that nothing is left, and one channel is.
    let mut state = two_channels();
    state.begin(Call::Unsubscribe, &[b"a"]);
    protocol_error(state.take(left(b"a", 0)), "the server counts other subscriptions than this client");
    let mut state = two_channels();
    state.begin(Call::Unsubscribe, &[b"a"]);
    protocol_error(state.take(left(b"a", -1)), "the server counts other subscriptions than this client");
}

#[test]
fn a_message_on_a_channel_that_is_not_subscribed_is_a_protocol_error() {
    let mut state = two_channels();
    protocol_error(state.take(Event::Message(told(b"c", b"x"))), "a message on a channel that is not subscribed");
    // Not yet: the confirmation comes before the first message of a channel.
    let mut state = two_channels();
    state.begin(Call::Subscribe, &[b"c"]);
    protocol_error(state.take(Event::Message(told(b"c", b"x"))), "a message on a channel that is not subscribed");
    // No longer: after the confirmation nothing of the channel comes.
    let mut state = two_channels();
    state.begin(Call::Unsubscribe, &[b"a"]);
    assert_eq!(state.take(left(b"a", 1)), Ok(Step::Done));
    protocol_error(state.take(Event::Message(told(b"a", b"x"))), "a message on a channel that is not subscribed");
}

#[test]
fn a_pong_or_an_error_that_no_call_waits_for_is_a_protocol_error() {
    protocol_error(two_channels().take(Event::Pong), "a pong that no PING waits for");
    let mut state = two_channels();
    state.begin(Call::Subscribe, &[b"c"]);
    protocol_error(state.take(Event::Pong), "a pong that no PING waits for");
    protocol_error(two_channels().take(Event::Refused("ERR".to_string())), "an error reply that no command waits for");
}

#[test]
fn an_error_refuses_the_whole_call_or_is_a_protocol_error() {
    // Before any confirmation: the call is refused, and nothing waits any more.
    let mut state = two_channels();
    state.begin(Call::Subscribe, &[b"c", b"d"]);
    assert_eq!(state.take(Event::Refused("NOPERM".to_string())), Ok(Step::Refused("NOPERM".to_string())));
    assert_eq!(state.channels().len(), 2);
    protocol_error(state.take(confirmed(b"d", 3)), "a confirmation that no command waits for");
    // The same for a `PING`.
    let mut state = two_channels();
    state.begin(Call::Ping, &[]);
    assert_eq!(state.take(Event::Refused("ERR".to_string())), Ok(Step::Refused("ERR".to_string())));

    // After one: a part was done and a part was not.
    let mut state = two_channels();
    state.begin(Call::Subscribe, &[b"c", b"d"]);
    assert_eq!(state.take(confirmed(b"c", 3)), Ok(Step::More));
    protocol_error(state.take(Event::Refused("NOPERM".to_string())), "an error reply after a confirmation of the same command");
}

#[test]
fn the_marker_after_a_refusal_takes_one_reply_and_no_confirmation() {
    // Its reply is a pong or an error: either is the one reply of the `PING`.
    for reply in [Event::Pong, Event::Refused("ERR".to_string())] {
        let mut state = two_channels();
        state.begin(Call::Marker, &[]);
        assert_eq!(state.take(Event::Message(told(b"a", b"x"))), Ok(Step::Deliver(told(b"a", b"x"))));
        assert_eq!(state.take(reply), Ok(Step::Done));
    }
    // A confirmation before it belongs to the command that was refused.
    let mut state = two_channels();
    state.begin(Call::Marker, &[]);
    protocol_error(state.take(confirmed(b"c", 3)), "a confirmation of a command that the server refused");
    let mut state = two_channels();
    state.begin(Call::Marker, &[]);
    protocol_error(state.take(left(b"a", 1)), "a confirmation of a command that the server refused");
}

#[test]
fn the_debug_forms_show_no_payload() {
    over_sockets(|socket| {
        let text = format!("{:?}", told(b"news", b"pencil"));
        assert_eq!(text, "Message { channel: \"news\", payload_bytes: 6 }");
        let fake = socket.start(|p| {
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"news"]));
            p.send(&[subscribed(b"news", 1), message(b"news", b"pencil")].concat());
            assert_eq!(p.read_command(), args(&[b"PING"]));
            p.send(&pong());
            assert!(p.closed());
        });
        let mut sub = subscriber(&fake);
        sub.subscribe(&[b"news"]).unwrap();
        sub.ping().unwrap();
        assert_eq!(format!("{sub:?}"), "Subscriber { channels: 1, pending_messages: 1, usable: true }");
        drop(sub);
        fake.finish();
    });
}

// ---- several channels ----

#[test]
fn several_channels_are_confirmed_one_by_one_and_a_message_in_between_is_kept_over_both() {
    over_both(
        options(),
        |p| {
            // A name that is not text, and one that looks like the protocol.
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"news", b"\xff\x00", b"a\r\n$1"]));
            p.send(&subscribed(b"news", 1));
            p.send(&message(b"news", b"early"));
            p.send(&subscribed(b"\xff\x00", 2));
            p.send(&subscribed(b"a\r\n$1", 3));
            p.send(&message(b"a\r\n$1", b"\x00\xff\r\n"));
            p.send(&message(b"\xff\x00", b""));
            p.send(&message(b"news", &vec![b'v'; 200_000]));
            assert!(p.closed());
        },
        |mut sub| {
            sub.subscribe(&[b"news", b"\xff\x00", b"a\r\n$1"]).unwrap();
            assert_eq!(sub.channels(), args(&[b"a\r\n$1", b"news", b"\xff\x00"]));
            // The message that came between two confirmations was kept, and is the first.
            assert_eq!(sub.pending_messages(), 1);
            assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"news", b"early"))));
            assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"a\r\n$1", b"\x00\xff\r\n"))));
            assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"\xff\x00", b""))));
            // More than one TLS record.
            assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"news", &vec![b'v'; 200_000]))));
            assert!(sub.is_usable());
            sub.close().unwrap();
        },
    );
}

#[test]
fn resp3_confirmations_and_messages_are_pushes() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            assert_eq!(p.read_command(), args(&[b"HELLO", b"3"]));
            p.send(b"%1\r\n$5\r\nproto\r\n:3\r\n");
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a", b"b"]));
            p.send(&push(subscribed(b"a", 1)));
            p.send(&push(message(b"a", b"early")));
            p.send(&push(subscribed(b"b", 2)));
            // A push of another feature, and attributes in front of a message.
            p.send(b">2\r\n$10\r\ninvalidate\r\n*1\r\n$3\r\nkey\r\n");
            p.send(b"|1\r\n+ttl\r\n:3600\r\n");
            p.send(&push(message(b"b", b"second")));
            // RESP3 answers `PING` as always, subscribed or not.
            assert_eq!(p.read_command(), args(&[b"PING"]));
            p.send(&simple("PONG"));
            assert_eq!(p.read_command(), args(&[b"UNSUBSCRIBE", b"a"]));
            p.send(&push(unsubscribed(b"a", 1)));
            assert!(p.closed());
        });
        let mut sub = fake.connect(&fake.config().resp3(), &options()).unwrap().into_subscriber(QueueLimits::default());
        sub.subscribe(&[b"a", b"b"]).unwrap();
        assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"a", b"early"))));
        assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"b", b"second"))));
        sub.ping().unwrap();
        sub.unsubscribe(&[b"a"]).unwrap();
        assert_eq!(sub.channels(), args(&[b"b"]));
        drop(sub);
        fake.finish();
    });
}

// ---- unsubscribing, and leaving ----

#[test]
fn unsubscribing_ends_one_channel_and_then_all_and_gives_the_connection_back() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a", b"b", b"c"]));
            p.send(&[subscribed(b"a", 1), subscribed(b"b", 2), subscribed(b"c", 3)].concat());
            assert_eq!(p.read_command(), args(&[b"UNSUBSCRIBE", b"b"]));
            // A message of `b` that was on its way, then the confirmation, then the other channels go on.
            p.send(&[message(b"b", b"last of b"), unsubscribed(b"b", 2), message(b"a", b"still a")].concat());
            // All: by name, never the bare command.
            assert_eq!(p.read_command(), args(&[b"UNSUBSCRIBE", b"a", b"c"]));
            p.send(&[unsubscribed(b"a", 1), unsubscribed(b"c", 0)].concat());
            // The server is out of its subscribed mode. One `PING` shows that nothing else was on its way, and
            // the connection is an ordinary one again.
            assert_eq!(p.read_command(), args(&[b"PING"]));
            p.send(&simple("PONG"));
            assert_eq!(p.read_command(), args(&[b"GET", b"name"]));
            p.send(&bulk(b"alice"));
            assert!(p.closed());
        });
        let mut sub = subscriber(&fake);
        sub.subscribe(&[b"a", b"b", b"c"]).unwrap();
        sub.unsubscribe(&[b"b"]).unwrap();
        assert_eq!(sub.channels(), args(&[b"a", b"c"]));
        assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"b", b"last of b"))));
        assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"a", b"still a"))));
        sub.unsubscribe_all().unwrap();
        assert!(sub.channels().is_empty());
        let mut conn = sub.into_connection().expect("nothing is subscribed, queued or unread");
        assert_eq!(conn.get("name").unwrap(), Some(b"alice".to_vec()));
        drop(conn);
        fake.finish();
    });
}

#[test]
fn a_subscriber_does_not_become_a_connection_while_something_can_be_on_its_way() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a"]));
            p.send(&subscribed(b"a", 1));
            assert_eq!(p.read_command(), args(&[b"UNSUBSCRIBE", b"a"]));
            p.send(&[message(b"a", b"last"), unsubscribed(b"a", 0)].concat());
            // Only now is the server asked. In one write: its answer, and a byte that nothing accounts for.
            assert_eq!(p.read_command(), args(&[b"PING"]));
            p.send(&[simple("PONG"), b"+".to_vec()].concat());
            wait_for_the_end(p);
        });
        let mut sub = subscriber(&fake);
        sub.subscribe(&[b"a"]).unwrap();
        let (mut sub, why) = sub.into_connection().err().expect("a channel is subscribed");
        assert_eq!(why, Error::BadRequest("channels are still subscribed"));
        sub.unsubscribe(&[b"a"]).unwrap();
        let (mut sub, why) = sub.into_connection().err().expect("a message waits");
        assert_eq!(why, Error::BadRequest("messages are still in the queue"));
        // The subscriber that came back lost nothing.
        assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"a", b"last"))));
        // Now the server was asked, and the answer was not all it sent: no second try, which could take what
        // is left for its own answer.
        let (mut sub, why) = sub.into_connection().err().expect("a byte is unread");
        assert_eq!(why, Error::Protocol("bytes after the answer to PING"));
        assert!(!sub.is_usable());
        assert_eq!(sub.ping(), Err(Error::Unusable));
        drop(sub);
        fake.finish();
    });
}

#[test]
fn something_on_its_way_after_the_last_confirmation_ends_the_way_back() {
    over_sockets(|socket| {
        // A server that sends something after it has confirmed that no channel is left. The client cannot see
        // what is still on the network, so it asks: the answer to its `PING` has to be the next thing to come.
        let fake = socket.start(|p| {
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a"]));
            p.send(&subscribed(b"a", 1));
            assert_eq!(p.read_command(), args(&[b"UNSUBSCRIBE", b"a"]));
            p.send(&unsubscribed(b"a", 0));
            assert_eq!(p.read_command(), args(&[b"PING"]));
            // What a later `GET` would have taken for its reply.
            p.send(&[bulk(b"not yours"), simple("PONG")].concat());
            wait_for_the_end(p);
        });
        let mut sub = subscriber(&fake);
        sub.subscribe(&[b"a"]).unwrap();
        sub.unsubscribe(&[b"a"]).unwrap();
        let (sub, why) = sub.into_connection().err().expect("a reply that nobody asked for");
        assert_eq!(why, Error::Protocol("a reply that no command of a subscriber has"));
        assert!(!sub.is_usable());
        drop(sub);
        fake.finish();

        // An error in front of the answer: taken alone it is a refused `PING`, which a subscriber survives. Here
        // it must not: the second try would take the pong that follows for its own.
        let fake = socket.start(|p| {
            assert_eq!(p.read_command(), args(&[b"PING"]));
            p.send(&[err("ERR not yours"), simple("PONG")].concat());
            wait_for_the_end(p);
        });
        let (sub, why) = subscriber(&fake).into_connection().err().expect("the PING was refused");
        assert_eq!(why, Error::Server("ERR not yours".to_string()));
        assert!(!sub.is_usable());
        drop(sub);
        fake.finish();
    });
}

#[test]
fn a_call_without_a_channel_sends_nothing() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            // Nothing arrives but the `PING` of the way back, and the end.
            assert_eq!(p.read_command(), args(&[b"PING"]));
            p.send(&simple("PONG"));
            assert!(p.closed());
        });
        let mut sub = subscriber(&fake);
        assert_eq!(sub.subscribe(&[]), Err(Error::BadRequest("no channel is named")));
        assert_eq!(sub.unsubscribe(&[]), Err(Error::BadRequest("no channel is named")));
        // Nothing is subscribed: there is nothing to say, and a bare `UNSUBSCRIBE` is never sent.
        assert_eq!(sub.unsubscribe_all(), Ok(()));
        assert!(sub.is_usable());
        // A subscriber that never subscribed can be a connection again.
        drop(sub.into_connection().expect("nothing is subscribed"));
        fake.finish();
    });
}

// ---- an error of the server ----

#[test]
fn a_refused_subscribe_is_the_servers_error_and_shifts_nothing() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            // Before anything is subscribed: a RESP2 server answers the marker with a simple string.
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"open", b"secret"]));
            p.send(&err("NOPERM No permissions to access a channel"));
            assert_eq!(p.read_command(), args(&[b"PING"]));
            p.send(&simple("PONG"));
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"open"]));
            p.send(&subscribed(b"open", 1));
            // With a subscription: a message between the error and the answer to the marker, which is an array now.
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"secret"]));
            p.send(&err("NOPERM No permissions to access a channel"));
            p.send(&message(b"open", b"in between"));
            assert_eq!(p.read_command(), args(&[b"PING"]));
            p.send(&pong());
            // And a refused `UNSUBSCRIBE`, whose marker is refused as well: still one reply each.
            assert_eq!(p.read_command(), args(&[b"UNSUBSCRIBE", b"open"]));
            p.send(&err("ERR first"));
            assert_eq!(p.read_command(), args(&[b"PING"]));
            p.send(&err("ERR second"));
            assert_eq!(p.read_command(), args(&[b"UNSUBSCRIBE", b"open"]));
            p.send(&unsubscribed(b"open", 0));
            assert!(p.closed());
        });
        let mut sub = subscriber(&fake);
        assert_eq!(sub.subscribe(&[b"open", b"secret"]), Err(Error::Server("NOPERM No permissions to access a channel".to_string())));
        assert!(sub.is_usable());
        assert!(sub.channels().is_empty());
        sub.subscribe(&[b"open"]).unwrap();
        assert_eq!(sub.subscribe(&[b"secret"]), Err(Error::Server("NOPERM No permissions to access a channel".to_string())));
        assert_eq!(sub.channels(), args(&[b"open"]));
        assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"open", b"in between"))));
        assert_eq!(sub.unsubscribe(&[b"open"]), Err(Error::Server("ERR first".to_string())));
        assert_eq!(sub.channels(), args(&[b"open"]));
        sub.unsubscribe(&[b"open"]).unwrap();
        assert!(sub.is_usable());
        drop(sub);
        fake.finish();
    });
}

#[test]
fn a_confirmation_after_a_refusal_is_not_given_to_the_next_call() {
    over_sockets(|socket| {
        // A server that refuses the command and subscribes one of its channels all the same. The next call names
        // that channel: without the marker it would take the stray confirmation for its own.
        let fake = socket.start(|p| {
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"open", b"secret"]));
            p.send(&err("NOPERM No permissions to access a channel"));
            p.send(&subscribed(b"open", 1));
            assert_eq!(p.read_command(), args(&[b"PING"]));
            // The stray confirmation ends the call before a PONG can be used.
            wait_for_the_end(p);
        });
        let mut sub = subscriber(&fake);
        assert_eq!(sub.subscribe(&[b"open", b"secret"]), Err(Error::Protocol("a confirmation of a command that the server refused")));
        assert!(!sub.is_usable());
        assert_eq!(sub.subscribe(&[b"open"]), Err(Error::Unusable));
        drop(sub);
        fake.finish();
    });
}

#[test]
fn an_answer_that_does_not_fit_the_call_makes_the_subscriber_unusable() {
    over_sockets(|socket| {
        // One case over the socket; `subscribe` decides, and its tests have the others.
        let fake = socket.start(|p| {
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a"]));
            p.send(&subscribed(b"b", 1));
            wait_for_the_end(p);
        });
        let mut sub = subscriber(&fake);
        assert_eq!(sub.subscribe(&[b"a"]), Err(Error::Protocol("a confirmation for a channel that the command does not wait for")));
        assert!(!sub.is_usable());
        assert_eq!(sub.next_message(WAIT), Err(Error::Unusable));
        assert_eq!(sub.ping(), Err(Error::Unusable));
        assert_eq!(sub.unsubscribe_all(), Err(Error::Unusable));
        let (sub, why) = sub.into_connection().err().expect("it is unusable");
        assert_eq!(why, Error::Unusable);
        drop(sub);
        fake.finish();
    });
}

#[test]
fn something_that_is_not_a_message_while_waiting_is_a_protocol_error() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a"]));
            p.send(&subscribed(b"a", 1));
            // Nobody asked for this.
            p.send(&subscribed(b"b", 2));
            wait_for_the_end(p);
        });
        let mut sub = subscriber(&fake);
        sub.subscribe(&[b"a"]).unwrap();
        assert_eq!(sub.next_message(WAIT), Err(Error::Protocol("a confirmation that no command waits for")));
        assert!(!sub.is_usable());
        drop(sub);
        fake.finish();
    });
}

// ---- the queue, and a reader that is slow ----

#[test]
fn a_full_queue_is_an_error_and_what_it_holds_can_still_be_taken() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a"]));
            p.send(&subscribed(b"a", 1));
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"b"]));
            // Three messages before the confirmation, and the queue holds two.
            p.send(&[message(b"a", b"1"), message(b"a", b"2"), message(b"a", b"3"), subscribed(b"b", 2)].concat());
            wait_for_the_end(p);
        });
        let mut sub = connect(&fake).into_subscriber(QueueLimits { max_messages: 2, ..QueueLimits::default() });
        sub.subscribe(&[b"a"]).unwrap();
        // The caller is told, and the connection is given up: the third message is lost, and not silently.
        assert_eq!(sub.subscribe(&[b"b"]), Err(Error::TooLarge("the message queue")));
        assert!(!sub.is_usable());
        assert_eq!(sub.pending_messages(), 2);
        assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"a", b"1"))));
        assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"a", b"2"))));
        assert_eq!(sub.next_message(WAIT), Err(Error::Unusable));
        drop(sub);
        fake.finish();
    });
}

#[test]
fn waiting_takes_one_message_at_a_time_and_holds_no_queue_of_its_own() {
    over_sockets(|socket| {
        // `next_message` gives each message as it reads it: with a queue for one message, any number can come.
        let fake = socket.start(|p| {
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a"]));
            p.send(&subscribed(b"a", 1));
            for n in 0..100u8 {
                p.send(&message(b"a", &[n; 1000]));
            }
            assert!(p.closed());
        });
        let mut sub = connect(&fake).into_subscriber(QueueLimits { max_messages: 1, max_message_bytes: 1001 });
        sub.subscribe(&[b"a"]).unwrap();
        for n in 0..100u8 {
            assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"a", &[n; 1000]))));
            assert_eq!(sub.pending_messages(), 0);
        }
        drop(sub);
        fake.finish();
    });
}

#[test]
fn a_reader_the_server_gave_up_on_gets_what_was_sent_and_then_the_error_over_both() {
    // Redis closes a subscriber whose unread messages pass `client-output-buffer-limit pubsub`. What it sent
    // before is delivered in order; then the caller is told, and does not wait for ever.
    over_tcp_and_tls(
        &options(),
        |p| {
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a"]));
            p.send(&subscribed(b"a", 1));
            for n in 0..50u8 {
                p.send(&message(b"a", &[n; 100]));
            }
            p.stream.cut();
            wait_for_the_end(p);
        },
        |mut sub| {
            sub.subscribe(&[b"a"]).unwrap();
            // Slow: everything has been sent, and the server is gone, before the first read.
            std::thread::sleep(Duration::from_millis(300));
            for n in 0..50u8 {
                assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"a", &[n; 100]))));
            }
            let started = Instant::now();
            assert_eq!(sub.next_message(WAIT), Err(Error::Io(io::ErrorKind::UnexpectedEof)));
            assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
            assert!(!sub.is_usable());
            assert_eq!(sub.next_message(WAIT), Err(Error::Unusable));
        },
    );
}

// ---- waiting ----

#[test]
fn a_wait_that_runs_out_of_time_is_not_an_error_over_both() {
    over_tcp_and_tls(
        &options(),
        |p| {
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a"]));
            p.send(&subscribed(b"a", 1));
            std::thread::sleep(Duration::from_millis(1500));
            p.send(&message(b"a", b"late"));
            // The subscriber can still send.
            assert_eq!(p.read_command(), args(&[b"PING"]));
            p.send(&pong());
            assert!(p.closed());
        },
        |mut sub| {
            sub.subscribe(&[b"a"]).unwrap();
            assert_eq!(sub.next_message(Duration::from_millis(200)), Ok(None));
            assert!(sub.is_usable());
            // No wait at all gives what is there, which is nothing yet.
            assert_eq!(sub.next_message(Duration::ZERO), Ok(None));
            assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"a", b"late"))));
            sub.ping().unwrap();
        },
    );
}

#[test]
fn a_message_cut_by_the_deadline_is_read_on_by_the_next_wait_over_both() {
    over_tcp_and_tls(
        &options(),
        |p| {
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a"]));
            p.send(&subscribed(b"a", 1));
            let whole = [message(b"a", b"in two parts"), message(b"a", b"next")].concat();
            // The cut is inside the payload.
            p.send(&whole[..30]);
            std::thread::sleep(Duration::from_millis(1500));
            p.send(&whole[30..]);
            assert!(p.closed());
        },
        |mut sub| {
            sub.subscribe(&[b"a"]).unwrap();
            assert_eq!(sub.next_message(Duration::from_millis(200)), Ok(None));
            assert!(sub.is_usable());
            assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"a", b"in two parts"))));
            assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"a", b"next"))));
        },
    );
}

#[test]
fn a_server_that_sends_a_byte_now_and_then_cannot_hold_a_wait() {
    // One deadline covers the whole wait, and what came of the message is kept for the next one.
    let fake = Fake::start(|p| {
        assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a"]));
        p.send(&subscribed(b"a", 1));
        // Twenty bytes over a second, each in time for a wait that reset its clock at every byte; then the rest.
        let whole = message(b"a", b"slowly");
        for byte in &whole[..20] {
            std::thread::sleep(Duration::from_millis(50));
            p.send(&[*byte]);
        }
        p.send(&whole[20..]);
        assert!(p.closed());
    });
    let mut sub = subscriber(&fake);
    sub.subscribe(&[b"a"]).unwrap();
    let started = Instant::now();
    assert_eq!(sub.next_message(Duration::from_millis(400)), Ok(None));
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"a", b"slowly"))));
    drop(sub);
    fake.finish();
}

#[test]
fn a_tls_record_cut_by_the_deadline_is_read_on_by_the_next_wait() {
    // As above, with the cut inside one TLS record: the half that came is not yet a byte of the reply.
    let pki = Pki::new();
    let roots = pki.roots();
    let fake = Fake::raw(move |tcp| {
        let mut secure = Secure::new(tcp, &pki);
        secure.handshake().unwrap();
        let mut parser = Parser::new(Limits::default());
        let mut chunk = [0u8; 4096];
        let asked = loop {
            if let Some(asked) = parser.next_value().unwrap() {
                break asked;
            }
            let n = secure.read(&mut chunk).unwrap();
            parser.feed(&chunk[..n]);
        };
        assert_eq!(asked, value(b"*2\r\n$9\r\nSUBSCRIBE\r\n$1\r\na\r\n"));
        secure.write_all(&subscribed(b"a", 1)).unwrap();
        // One record with the message, made here and given to the socket in two halves.
        secure.conn.write(&message(b"a", b"one record")).unwrap();
        let record = secure.conn.output();
        secure.tcp.write_all(&record[..record.len() / 2]).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        secure.tcp.write_all(&record[record.len() / 2..]).unwrap();
        assert!(Peer::new(secure).closed());
    });
    let mut sub = Connection::connect(&fake.config().tls(roots), &options()).unwrap().into_subscriber(QueueLimits::default());
    sub.subscribe(&[b"a"]).unwrap();
    assert_eq!(sub.next_message(Duration::from_millis(200)), Ok(None));
    assert!(sub.is_usable());
    assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"a", b"one record"))));
    drop(sub);
    fake.finish();
}

// ---- PING, and a connection that is lost ----

#[test]
fn ping_is_answered_in_both_forms_and_a_message_before_the_pong_is_kept() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            // Without a subscription a RESP2 server answers as always.
            assert_eq!(p.read_command(), args(&[b"PING"]));
            p.send(&simple("PONG"));
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a"]));
            p.send(&subscribed(b"a", 1));
            // With one, with an array; and a message is sent first.
            assert_eq!(p.read_command(), args(&[b"PING"]));
            p.send(&[message(b"a", b"before the pong"), pong()].concat());
            // A refused `PING` is one command with one reply: no marker follows it.
            assert_eq!(p.read_command(), args(&[b"PING"]));
            p.send(&err("ERR not now"));
            assert!(p.closed());
        });
        let mut sub = subscriber(&fake);
        sub.ping().unwrap();
        sub.subscribe(&[b"a"]).unwrap();
        sub.ping().unwrap();
        assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"a", b"before the pong"))));
        assert_eq!(sub.ping(), Err(Error::Server("ERR not now".to_string())));
        assert!(sub.is_usable());
        drop(sub);
        fake.finish();
    });
}

#[test]
fn a_call_that_is_not_confirmed_in_time_ends_the_subscriber() {
    // One deadline covers a call. A confirmation that comes later could be taken for the next call's, so
    // there is no next call.
    let fake = Fake::start(|p| {
        assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a", b"b"]));
        p.send(&subscribed(b"a", 1));
        wait_for_the_end(p);
    });
    let mut sub = Connection::connect(&fake.config(), &short(Duration::from_secs(1))).unwrap().into_subscriber(QueueLimits::default());
    let started = Instant::now();
    assert_eq!(sub.subscribe(&[b"a", b"b"]), Err(Error::Timeout));
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    assert!(!sub.is_usable());
    // What the server did confirm is known.
    assert_eq!(sub.channels(), args(&[b"a"]));
    assert_eq!(sub.subscribe(&[b"b"]), Err(Error::Unusable));
    // And it is no connection to go back to: not "a channel is left", which a caller could act on.
    let (sub, why) = sub.into_connection().err().expect("it is unusable");
    assert_eq!(why, Error::Unusable);
    drop(sub);
    fake.finish();

    // The same when the marker after a refusal is not answered: the refusal alone does not show that the
    // connection is in step.
    let fake = Fake::start(|p| {
        assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a"]));
        p.send(&err("NOPERM No permissions to access a channel"));
        assert_eq!(p.read_command(), args(&[b"PING"]));
        wait_for_the_end(p);
    });
    let mut sub = Connection::connect(&fake.config(), &short(Duration::from_secs(1))).unwrap().into_subscriber(QueueLimits::default());
    assert_eq!(sub.subscribe(&[b"a"]), Err(Error::Timeout));
    assert!(!sub.is_usable());
    drop(sub);
    fake.finish();
}

#[test]
fn a_wait_too_long_to_be_a_time_is_refused_and_changes_nothing() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            assert_eq!(p.read_command(), args(&[b"PING"]));
            p.send(&simple("PONG"));
            assert!(p.closed());
        });
        let mut sub = subscriber(&fake);
        assert_eq!(sub.next_message(Duration::MAX), Err(Error::BadRequest("the timeout is too long")));
        assert!(sub.is_usable());
        sub.ping().unwrap();
        drop(sub);
        fake.finish();
    });
}

#[test]
fn a_server_that_is_gone_without_a_word_is_found_by_ping_over_both() {
    over_tcp_and_tls(
        &short(Duration::from_secs(1)),
        |p| {
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a"]));
            p.send(&subscribed(b"a", 1));
            // Reads and never answers, as a machine that lost its power looks from here.
            wait_for_the_end(p);
        },
        |mut sub| {
            sub.subscribe(&[b"a"]).unwrap();
            // A wait cannot tell this from a quiet channel.
            assert_eq!(sub.next_message(Duration::from_millis(100)), Ok(None));
            let started = Instant::now();
            assert_eq!(sub.ping(), Err(Error::Timeout));
            assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
            assert!(!sub.is_usable());
            assert_eq!(sub.next_message(WAIT), Err(Error::Unusable));
        },
    );
}

#[test]
fn a_connection_lost_in_the_middle_of_a_message_is_an_error_and_never_a_short_message_over_both() {
    over_both(
        options(),
        |p| {
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a"]));
            p.send(&subscribed(b"a", 1));
            let whole = message(b"a", b"never whole");
            p.send(&whole[..whole.len() - 4]);
            p.stream.cut();
            wait_for_the_end(p);
        },
        |mut sub| {
            sub.subscribe(&[b"a"]).unwrap();
            assert_eq!(sub.next_message(WAIT), Err(Error::Io(io::ErrorKind::UnexpectedEof)));
            assert!(!sub.is_usable());
            // It stays lost: nothing connects again behind the caller's back.
            assert_eq!(sub.next_message(WAIT), Err(Error::Unusable));
            assert_eq!(sub.subscribe(&[b"a"]), Err(Error::Unusable));
        },
    );
}

#[test]
fn a_connection_lost_while_a_call_waits_is_an_error_and_the_messages_before_it_are_kept() {
    over_sockets(|socket| {
        let fake = socket.start(|p| {
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"a"]));
            p.send(&subscribed(b"a", 1));
            assert_eq!(p.read_command(), args(&[b"SUBSCRIBE", b"b"]));
            p.send(&message(b"a", b"came whole"));
            p.stream.cut();
            wait_for_the_end(p);
        });
        let mut sub = subscriber(&fake);
        sub.subscribe(&[b"a"]).unwrap();
        assert_eq!(sub.subscribe(&[b"b"]), Err(Error::Io(io::ErrorKind::UnexpectedEof)));
        assert_eq!(sub.channels(), args(&[b"a"]));
        assert_eq!(sub.next_message(WAIT), Ok(Some(told(b"a", b"came whole"))));
        assert_eq!(sub.next_message(WAIT), Err(Error::Unusable));
        drop(sub);
        fake.finish();
    });
}

// ---- the ordinary connection ----

#[test]
fn the_ordinary_connection_sends_the_bytes_it_sent_before() {
    over_sockets(|socket| {
        // Every byte of a session, written out here by hand. The replies are all sent ahead, so the server only
        // has to collect.
        let (sent, received) = std::sync::mpsc::channel();
        let fake = socket.start(move |p| {
            let replies = [
                simple("OK"),                    // AUTH
                simple("OK"),                    // SELECT
                bulk(b"alice"),                  // GET
                simple("OK"),                    // SET
                integer(2),                      // DEL
                integer(43),                     // INCR
                integer(1),                      // EXPIRE
                bulk(b"first"),                  // the pipeline
                integer(7),
                subscribed(b"news", 1),          // SUBSCRIBE, as a RESP2 server answers it
            ];
            p.send(&replies.concat());
            let mut got = Vec::new();
            p.stream.read_to_end(&mut got).unwrap();
            sent.send(got).unwrap();
        });
        let config = fake.config().password("pencil").database(2);
        let mut conn = fake.connect(&config, &options()).unwrap();
        assert_eq!(conn.get("name").unwrap(), Some(b"alice".to_vec()));
        conn.set("name", b"bob", Some(Duration::from_millis(5000))).unwrap();
        assert_eq!(conn.del(&["a", "b"]).unwrap(), 2);
        assert_eq!(conn.incr("counter").unwrap(), 43);
        assert!(conn.expire("name", 60).unwrap());
        assert_eq!(conn.pipe(&[&[b"GET", b"a"], &[b"INCR", b"n"]]).unwrap().len(), 2);
        // Subscribing through `command` is as unsupported as it was: the command goes out as any other, and the
        // first confirmation of a RESP2 server comes back as its reply. The connection does not know that it is
        // subscribed; `into_subscriber` is the way.
        let reply = conn.command(&[b"SUBSCRIBE", b"news"]).unwrap();
        assert_eq!(reply, value(&subscribed(b"news", 1)));
        drop(conn);
        let expected: &[&[u8]] = &[
            b"*2\r\n$4\r\nAUTH\r\n$6\r\npencil\r\n",
            b"*2\r\n$6\r\nSELECT\r\n$1\r\n2\r\n",
            b"*2\r\n$3\r\nGET\r\n$4\r\nname\r\n",
            b"*5\r\n$3\r\nSET\r\n$4\r\nname\r\n$3\r\nbob\r\n$2\r\nPX\r\n$4\r\n5000\r\n",
            b"*3\r\n$3\r\nDEL\r\n$1\r\na\r\n$1\r\nb\r\n",
            b"*2\r\n$4\r\nINCR\r\n$7\r\ncounter\r\n",
            b"*3\r\n$6\r\nEXPIRE\r\n$4\r\nname\r\n$2\r\n60\r\n",
            b"*2\r\n$3\r\nGET\r\n$1\r\na\r\n*2\r\n$4\r\nINCR\r\n$1\r\nn\r\n",
            b"*2\r\n$9\r\nSUBSCRIBE\r\n$4\r\nnews\r\n",
        ];
        fake.finish();
        let got = received.try_recv().unwrap();
        assert_eq!(String::from_utf8_lossy(&got), String::from_utf8_lossy(&expected.concat()));
    });
}

// ---- a real server ----

/// The user that the test below adds to a real server. It is deleted when this is dropped, so also when an
/// assertion fails on the way. After a timeout `admin` sends nothing more, so a delete that fails is tried once
/// over a new connection. Nothing here panics: the failure to report is the test's own.
struct TestUser {
    admin: Connection,
    config: Config,
    name: String,
}

impl Drop for TestUser {
    fn drop(&mut self) {
        let words: [&[u8]; 3] = [b"ACL", b"DELUSER", self.name.as_bytes()];
        if self.admin.command(&words).is_err() {
            let _ = Connection::connect(&self.config, &options()).and_then(|mut admin| admin.command(&words));
        }
    }
}

/// Sixteen hex digits that no other run has.
fn random_hex() -> String {
    let mut bytes = [0u8; 8];
    crypto::random::fill(&mut bytes).expect("random bytes");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What the fake server plays is taken from Redis's documentation. This asks a real server the same things, in
/// RESP2 and in RESP3: the count in a confirmation, both answers to `PING`, a channel named twice, one that is not
/// subscribed, a message while a call waits, a refusal by an ACL, and the way back to a `Connection`.
///
/// `REDIS_HOST` (and `REDIS_PORT`) name a server of version 6.2 or later, without a password, whose default user
/// may manage users: `redis-tests --ignored`. Use a server that is there for tests. Everything this test touches
/// has a name that begins with `rattle-1782-` and sixteen random hex digits, new for each run: the channels it
/// publishes on, one key, which it sets for five seconds, and one user. The user has a random password, may only
/// subscribe, unsubscribe and ping, on one channel, and is deleted at the end, also when the test fails.
#[test]
#[ignore = "needs a Redis server: REDIS_HOST, REDIS_PORT; run with --ignored"]
fn a_real_server_confirms_delivers_refuses_and_lets_go() {
    let host = std::env::var("REDIS_HOST").expect("REDIS_HOST");
    let port = std::env::var("REDIS_PORT").map_or(6379, |port| port.parse().expect("REDIS_PORT"));
    for resp3 in [false, true] {
        let run = format!("rattle-1782-{}", random_hex());
        let name = |end: &[u8]| [run.as_bytes(), b"-", end].concat();
        let (a, odd, never, open, closed) = (name(b"a"), name(b"\xff\x00\r\n"), name(b"never"), name(b"open"), name(b"closed"));
        let config = if resp3 { Config::new(&host, port).resp3() } else { Config::new(&host, port) };
        let mut other = Connection::connect(&config, &options()).unwrap();
        let mut publish = |channel: &[u8], payload: &[u8]| other.command(&[b"PUBLISH", channel, payload]).unwrap();
        let mut sub = Connection::connect(&config, &options()).unwrap().into_subscriber(QueueLimits::default());

        sub.ping().unwrap();
        sub.subscribe(&[&a, &odd, &a]).unwrap();
        assert_eq!(sub.channels(), args(&[&a, &odd]));
        sub.ping().unwrap();
        assert_eq!(publish(&a, b"one"), Value::Integer(1));
        assert_eq!(publish(&odd, b"\x00\xff\r\n"), Value::Integer(1));
        assert_eq!(sub.next_message(WAIT), Ok(Some(told(&a, b"one"))));
        assert_eq!(sub.next_message(WAIT), Ok(Some(told(&odd, b"\x00\xff\r\n"))));
        assert_eq!(sub.next_message(Duration::from_millis(200)), Ok(None));

        // A message that is sent before the call, and read by it.
        assert_eq!(publish(&a, b"two"), Value::Integer(1));
        std::thread::sleep(Duration::from_millis(200));
        sub.unsubscribe(&[&odd, &never]).unwrap();
        assert_eq!(sub.pending_messages(), 1);
        assert_eq!(sub.next_message(WAIT), Ok(Some(told(&a, b"two"))));
        assert_eq!(publish(&odd, b"nobody"), Value::Integer(0));

        // A user that may use one channel only. The server refuses the whole command.
        let admin = Connection::connect(&config, &options()).unwrap();
        let mut user = TestUser { admin, config: config.clone(), name: run.clone() };
        let password = format!(">{}{}", random_hex(), random_hex());
        let allowed = [b"&".as_slice(), &open].concat();
        let words: [&[u8]; 11] = [
            b"ACL", b"SETUSER", run.as_bytes(), b"on", password.as_bytes(), b"resetchannels", &allowed, b"-@all",
            b"+subscribe", b"+unsubscribe", b"+ping",
        ];
        user.admin.command(&words).unwrap();
        let mut limited = Connection::connect(&config, &options()).unwrap();
        limited.command(&[b"AUTH", run.as_bytes(), &password.as_bytes()[1..]]).unwrap();
        let mut limited = limited.into_subscriber(QueueLimits::default());
        let refused = limited.subscribe(&[&open, &closed]);
        assert!(matches!(&refused, Err(Error::Server(text)) if text.starts_with("NOPERM")), "{refused:?}");
        assert!(limited.is_usable());
        assert!(limited.channels().is_empty());
        assert_eq!(publish(&open, b"nobody"), Value::Integer(0));
        limited.subscribe(&[&open]).unwrap();
        let refused = limited.subscribe(&[&closed]);
        assert!(matches!(&refused, Err(Error::Server(text)) if text.starts_with("NOPERM")), "{refused:?}");
        assert_eq!(publish(&open, b"three"), Value::Integer(1));
        assert_eq!(limited.next_message(WAIT), Ok(Some(told(&open, b"three"))));
        drop(limited);
        drop(user);
        let mut admin = Connection::connect(&config, &options()).unwrap();
        let gone = admin.command(&[b"ACL", b"GETUSER", run.as_bytes()]).unwrap();
        assert!(matches!(gone, Value::BulkString(None) | Value::Array(None) | Value::Null), "the user is deleted: {gone:?}");

        sub.unsubscribe_all().unwrap();
        let mut conn = sub.into_connection().expect("nothing is subscribed");
        let key = format!("{run}-key");
        conn.set(&key, b"value", Some(Duration::from_secs(5))).unwrap();
        assert_eq!(conn.get(&key).unwrap(), Some(b"value".to_vec()));
    }
}
