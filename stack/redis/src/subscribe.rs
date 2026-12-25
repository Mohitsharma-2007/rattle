//! Pub/Sub (`SUBSCRIBE`, `UNSUBSCRIBE`), with no I/O: what each thing a
//! subscribed connection receives is, which call a confirmation belongs to,
//! and the bounded queue of the messages that came while a call waited.
//!
//! The wire format is in "Redis Pub/Sub" and in the RESP3 specification of
//! the Redis documentation. A subscribed connection receives items of three
//! elements: the kind, the channel, and then the payload (`message`) or the
//! number of subscriptions the connection has left (`subscribe`,
//! `unsubscribe`). In RESP2 they are arrays and the connection is in a mode
//! of its own, in which `PING` answers with the array `pong`, `""`; in RESP3
//! they are pushes. `classify` goes by the kind and takes either type, so it
//! does not matter which protocol the connection speaks.
//!
//! `SUBSCRIBE a b c` is answered once for each channel, and messages may come
//! in between. `Subscriptions` holds the one call that waits and the
//! channels it still waits for. A confirmation has to name one of them, and
//! its count has to be the number of channels this client knows of; a
//! confirmation, a pong or an error that no call waits for, and a message on
//! a channel that is not subscribed, are protocol errors. So nothing is ever
//! taken for the answer to another call, and a server whose subscriptions are
//! not the ones this client knows of is noticed.
//!
//! Patterns (`PSUBSCRIBE`) and shard channels (`SSUBSCRIBE`) are never asked
//! for; their kinds are protocol errors, not dropped.

use crate::error::Error;
use crate::resp::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

/// One message (`message`): the channel it was published on and its payload.
/// Both are bytes: Redis does not ask for text.
#[derive(Clone, PartialEq, Eq)]
pub struct Message {
    pub channel: Vec<u8>,
    pub payload: Vec<u8>,
}

/// The channel and how long the payload is. The payload itself is the
/// application's and may be a secret, so it is not written out.
impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Message")
            .field("channel", &String::from_utf8_lossy(&self.channel))
            .field("payload_bytes", &self.payload.len())
            .finish()
    }
}

/// How much a `Subscriber` holds of what came while one of its calls waited
/// for its confirmation.
#[derive(Clone, Copy, Debug)]
pub struct QueueLimits {
    /// The most messages held at once.
    pub max_messages: usize,
    /// The most bytes of channel names and payloads held at once.
    pub max_message_bytes: usize,
}

impl Default for QueueLimits {
    fn default() -> QueueLimits {
        QueueLimits { max_messages: 1000, max_message_bytes: 64 * 1024 * 1024 }
    }
}

/// The messages one subscriber holds, oldest first, at most
/// `max_messages` of them and `max_message_bytes` bytes of channel names and
/// payloads. A push past either bound is `Error::TooLarge`: the message does
/// not fit, and rather than dropping it silently the connection is failed.
pub struct Queue {
    items: VecDeque<Message>,
    limits: QueueLimits,
    bytes: usize,
}

impl Queue {
    pub fn new(limits: QueueLimits) -> Queue {
        Queue { items: VecDeque::new(), limits, bytes: 0 }
    }

    /// Holds one message, or refuses when the queue is full.
    pub fn push(&mut self, message: Message) -> Result<(), Error> {
        if self.items.len() >= self.limits.max_messages {
            return Err(Error::TooLarge("the message queue"));
        }
        let size = message.channel.len() + message.payload.len();
        let bytes = self.bytes.checked_add(size).ok_or(Error::TooLarge("the bytes of the message queue"))?;
        if bytes > self.limits.max_message_bytes {
            return Err(Error::TooLarge("the bytes of the message queue"));
        }
        self.bytes = bytes;
        self.items.push_back(message);
        Ok(())
    }

    /// The oldest message, if any.
    pub fn pop(&mut self) -> Option<Message> {
        let message = self.items.pop_front()?;
        self.bytes -= message.channel.len() + message.payload.len();
        Some(message)
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// What one value from the server is, on a connection that subscribes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// `message`, channel, payload.
    Message(Message),
    /// `subscribe`, channel, the subscriptions the connection has now.
    Subscribed { channel: Vec<u8>, count: i64 },
    /// `unsubscribe`, channel, the subscriptions the connection has left.
    Unsubscribed { channel: Vec<u8>, count: i64 },
    /// The answer to `PING`: `+PONG`, or the array `pong`, `""` of a RESP2
    /// connection that has subscriptions.
    Pong,
    /// An error reply: the server refused a command.
    Refused(String),
    /// A RESP3 push that is not Pub/Sub. It is dropped, as `Connection`
    /// drops every push.
    Other,
}

/// The bytes of a string element. A real server sends bulk strings; the
/// RESP3 specification writes its example with simple strings.
fn text(value: Value) -> Option<Vec<u8>> {
    match value {
        Value::BulkString(Some(bytes)) => Some(bytes),
        Value::SimpleString(text) => Some(text.into_bytes()),
        _ => None,
    }
}

/// What `value` is. The kind decides, the first element of an array (RESP2)
/// or of a push (RESP3). A value that a subscriber can never be sent is a
/// protocol error. That includes the kinds of patterns and shard channels: a
/// message of theirs must not be lost without a word.
pub fn classify(value: Value) -> Result<Event, Error> {
    let (items, push) = match value {
        Value::Error(text) => return Ok(Event::Refused(text)),
        Value::BlobError(bytes) => return Ok(Event::Refused(String::from_utf8_lossy(&bytes).into_owned())),
        Value::SimpleString(text) if text == "PONG" => return Ok(Event::Pong),
        Value::Array(Some(items)) => (items, false),
        Value::Push(items) => (items, true),
        _ => return Err(Error::Protocol("a reply that no command of a subscriber has")),
    };
    let mut items = items.into_iter();
    let kind = items.next().and_then(text).ok_or(Error::Protocol("a Pub/Sub item without a kind"))?;
    let second = items.next();
    let third = items.next();
    let more = items.next().is_some();
    match (kind.as_slice(), second, third, more) {
        (b"message", Some(channel), Some(payload), false) => match (text(channel), text(payload)) {
            (Some(channel), Some(payload)) => Ok(Event::Message(Message { channel, payload })),
            _ => Err(Error::Protocol("a message whose channel or payload is not a string")),
        },
        (b"subscribe" | b"unsubscribe", Some(channel), Some(Value::Integer(count)), false) => {
            // `UNSUBSCRIBE` without a channel is answered with a null one when
            // nothing is subscribed. This client always names its channels.
            let channel = text(channel).ok_or(Error::Protocol("a confirmation without a channel"))?;
            if kind.as_slice() == b"subscribe" { Ok(Event::Subscribed { channel, count }) } else { Ok(Event::Unsubscribed { channel, count }) }
        }
        (b"pong", Some(Value::BulkString(Some(echo))), None, false) if echo.is_empty() => Ok(Event::Pong),
        (b"message" | b"subscribe" | b"unsubscribe" | b"pong", ..) => Err(Error::Protocol("a Pub/Sub item of the wrong shape")),
        (b"pmessage" | b"psubscribe" | b"punsubscribe" | b"smessage" | b"ssubscribe" | b"sunsubscribe", ..) => {
            Err(Error::Protocol("a pattern or a shard channel, which this client never asks for"))
        }
        _ if push => Ok(Event::Other),
        _ => Err(Error::Protocol("an array that is not a Pub/Sub item")),
    }
}

/// The commands a subscriber sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Subscribe,
    Unsubscribe,
    Ping,
    /// The `PING` sent after a refused `SUBSCRIBE` or `UNSUBSCRIBE`: its one
    /// reply shows that the server sent nothing else for the refused command.
    Marker,
}

/// The call that waits for the server.
struct Waiting {
    call: Call,
    /// The channels whose confirmation has not come, each with how many
    /// times the command still names it. A count and not a list, so that a
    /// command with many channels does not search a list for each of them.
    left: BTreeMap<Vec<u8>, usize>,
    /// Whether a confirmation of this call has come.
    confirmed: bool,
}

/// What an event means for the subscriber.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// A message for the caller.
    Deliver(Message),
    /// Nothing to do: the call still waits, or the event was not for anyone.
    More,
    /// The call that waited has all its answers.
    Done,
    /// The server refused the call that waited, with this text, before it
    /// confirmed anything.
    Refused(String),
}

/// The channels that the server has confirmed, and the one call that waits.
pub struct Subscriptions {
    channels: BTreeSet<Vec<u8>>,
    waiting: Option<Waiting>,
}

impl Default for Subscriptions {
    fn default() -> Subscriptions {
        Subscriptions::new()
    }
}

impl Subscriptions {
    pub fn new() -> Subscriptions {
        Subscriptions { channels: BTreeSet::new(), waiting: None }
    }

    /// The channels that are subscribed, in the order of their bytes.
    pub fn channels(&self) -> &BTreeSet<Vec<u8>> {
        &self.channels
    }

    /// Notes that `call` was sent, with these channels. One call waits at a
    /// time: the subscriber sends the next only when this one is done.
    pub fn begin(&mut self, call: Call, channels: &[&[u8]]) {
        let mut left = BTreeMap::new();
        for channel in channels {
            *left.entry(channel.to_vec()).or_insert(0) += 1;
        }
        self.waiting = Some(Waiting { call, left, confirmed: false });
    }

    /// Takes one event from the server, in the order it came.
    pub fn take(&mut self, event: Event) -> Result<Step, Error> {
        match event {
            Event::Other => Ok(Step::More),
            // A channel is in the set from its `subscribe` confirmation to its
            // `unsubscribe` confirmation, and the server sends a channel's
            // messages only between the two.
            Event::Message(message) if self.channels.contains(&message.channel) => Ok(Step::Deliver(message)),
            Event::Message(_) => Err(Error::Protocol("a message on a channel that is not subscribed")),
            Event::Subscribed { channel, count } => self.confirm(Call::Subscribe, channel, count),
            Event::Unsubscribed { channel, count } => self.confirm(Call::Unsubscribe, channel, count),
            Event::Pong => match self.waiting.take() {
                Some(Waiting { call: Call::Ping | Call::Marker, .. }) => Ok(Step::Done),
                _ => Err(Error::Protocol("a pong that no PING waits for")),
            },
            Event::Refused(text) => match self.waiting.take() {
                None => Err(Error::Protocol("an error reply that no command waits for")),
                // Part of the command was done and part refused: what is
                // subscribed now is not known.
                Some(Waiting { confirmed: true, .. }) => Err(Error::Protocol("an error reply after a confirmation of the same command")),
                // The marker has its one reply, whatever it says.
                Some(Waiting { call: Call::Marker, .. }) => Ok(Step::Done),
                Some(_) => Ok(Step::Refused(text)),
            },
        }
    }

    fn confirm(&mut self, call: Call, channel: Vec<u8>, count: i64) -> Result<Step, Error> {
        let Some(waiting) = &mut self.waiting else {
            return Err(Error::Protocol("a confirmation that no command waits for"));
        };
        if waiting.call == Call::Marker {
            return Err(Error::Protocol("a confirmation of a command that the server refused"));
        }
        if waiting.call != call {
            return Err(Error::Protocol("a confirmation of another command than the one that waits"));
        }
        let Some(times) = waiting.left.get_mut(&channel) else {
            return Err(Error::Protocol("a confirmation for a channel that the command does not wait for"));
        };
        *times -= 1;
        if *times == 0 {
            waiting.left.remove(&channel);
        }
        waiting.confirmed = true;
        if call == Call::Subscribe {
            self.channels.insert(channel);
        } else {
            self.channels.remove(&channel);
        }
        // The server says how many subscriptions the connection has. Another
        // number than ours means that it has some this client does not know
        // of, or lacks some: their messages would be missing or unexpected.
        if usize::try_from(count) != Ok(self.channels.len()) {
            return Err(Error::Protocol("the server counts other subscriptions than this client"));
        }
        if !waiting.left.is_empty() {
            return Ok(Step::More);
        }
        self.waiting = None;
        Ok(Step::Done)
    }
}
