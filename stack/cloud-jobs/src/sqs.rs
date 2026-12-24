// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Amazon SQS: `SendMessage`, `ReceiveMessage`, `DeleteMessage` and `ChangeMessageVisibility` on one standard queue.
//!
//! The queue hides a job from others when it gives it out, and shows it again after a time if nobody deleted it. So a
//! job whose machine stops in the middle is not lost.

use crate::{Job, Once};
use aws::{Api, Keys};
use client::url::Url;
use client::Roots;
use json::Value;
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::time::Duration;

const TYPE: &str = "application/x-amz-json-1.0";

/// The longest job, in bytes, by the service's reference.
pub const MAX_BODY: usize = 1024 * 1024;

/// One job, each byte as six in JSON, and what stands around it.
const MAX_ANSWER: usize = 7 * 1024 * 1024;

/// By the service's reference: the longest that a job can be hidden, that a new one can wait, and that a request can
/// wait for one.
const MAX_HIDDEN: Duration = Duration::from_secs(12 * 3600);
const MAX_DELAY: Duration = Duration::from_secs(900);
const MAX_WAIT: Duration = Duration::from_secs(20);

/// Why a request was not done. No text in it is or holds a job or a key of the account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The address of the queue, the region or the account's key is not one that is used here. Says why.
    BadQueue(&'static str),
    /// The queue would not take this job. Says why. Nothing was sent.
    BadJob(&'static str),
    /// The queue refused: the status, and its word for it if there is one.
    Service(u16, String),
    /// No answer. A job may have been sent.
    Connection(client::Error),
    /// The answer is not what the service sends.
    Unreadable,
    /// `Once` did not work: its text.
    Once(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadQueue(why) | Error::BadJob(why) => f.write_str(why),
            Error::Service(status, word) => write!(f, "the queue answered {status} {word}"),
            Error::Connection(error) => write!(f, "no answer: {error:?}"),
            Error::Unreadable => f.write_str("the answer cannot be read"),
            Error::Once(why) => write!(f, "cannot tell which jobs were done: {why}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<aws::Error> for Error {
    fn from(error: aws::Error) -> Error {
        match error {
            aws::Error::BadAddress(why) | aws::Error::BadKey(why) => Error::BadQueue(why),
            aws::Error::Refused(status, word) => Error::Service(status, word),
            aws::Error::Connection(error) => Error::Connection(error),
            aws::Error::Unreadable => Error::Unreadable,
        }
    }
}

/// What came of one job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It succeeded, and is deleted.
    Done,
    /// It was done before and delivered again. It did not run, and is deleted.
    Repeated,
    /// It failed or panicked: why, and after which time it comes back.
    Failed(String, Duration),
}

/// One queue.
#[derive(Clone, Debug)]
pub struct Queue {
    api: Api,
    url: String,
    hold: Duration,
    retry: Duration,
}

impl Queue {
    /// The queue at `url`, as the service gives it: `https://sqs.REGION.amazonaws.com/ACCOUNT/NAME`. Requests go to that
    /// host, over https, or to this machine. Its certificate has to chain to one of `roots`.
    pub fn new(url: &str, region: &str, keys: Keys, roots: Arc<Roots>) -> Result<Queue, Error> {
        let at = Url::parse(url).map_err(|_| Error::BadQueue("the address is not a URL"))?;
        if at.target == "/" {
            return Err(Error::BadQueue("the address has no name of a queue"));
        }
        let address = format!("{}://{}", if at.secure { "https" } else { "http" }, at.authority());
        let api = Api::at(&address, "sqs", TYPE, region, keys, roots)?;
        // Longer than the queue waits for a job.
        let api = api.limits(MAX_WAIT + Duration::from_secs(10), MAX_ANSWER);
        Ok(Queue { api, url: url.to_string(), hold: Duration::from_secs(300), retry: Duration::from_secs(10) })
    }

    /// How long a job may run before the queue gives it to another machine too: five minutes without this, at least a
    /// second, at most 12 hours. `keep` gives a running job more.
    pub fn hold(mut self, hold: Duration) -> Queue {
        self.hold = hold.clamp(Duration::from_secs(1), MAX_HIDDEN);
        self
    }

    /// How long a job waits after it failed for the first time: ten seconds without this. Each time it fails again the
    /// wait doubles, up to an hour.
    pub fn retry(mut self, retry: Duration) -> Queue {
        self.retry = retry;
        self
    }

    /// Sends a job, to run after `delay` at the earliest, at most 15 minutes. Gives the queue's name for it. After
    /// `Error::Connection` it may be in the queue all the same, and sent again it is another job.
    pub fn send(&self, body: &str, delay: Duration) -> Result<String, Error> {
        if body.is_empty() || body.len() > MAX_BODY {
            return Err(Error::BadJob("a job has 1 byte to 1 MiB"));
        }
        if !body.chars().all(|c| matches!(c, '\t' | '\n' | '\r' | ' '..='\u{fffd}' | '\u{10000}'..)) {
            return Err(Error::BadJob("a job has a character that the queue refuses"));
        }
        if delay > MAX_DELAY {
            return Err(Error::BadJob("a job waits for 15 minutes at most"));
        }
        let asked = self.ask(vec![field("MessageBody", text(body)), field("DelaySeconds", seconds(delay))]);
        let answer = self.api.call("AmazonSQS.SendMessage", &asked)?;
        answer.get("MessageId").and_then(|id| id.as_str()).map(str::to_string).ok_or(Error::Unreadable)
    }

    /// Waits for a job, 20 seconds at most, and hides it from others for the time of `hold`. The caller then has to
    /// `delete` it or `give_back`; `work` does it all.
    pub fn receive(&self, wait: Duration) -> Result<Option<Job>, Error> {
        let asked = self.ask(vec![
            // One, since the others would wait hidden until this one is done, and come back meanwhile.
            field("MaxNumberOfMessages", Value::Number(1.0)),
            field("WaitTimeSeconds", seconds(wait.min(MAX_WAIT))),
            field("VisibilityTimeout", seconds(self.hold)),
            field("AttributeNames", Value::Array(vec![text("ApproximateReceiveCount")])),
        ]);
        read(&self.api.call("AmazonSQS.ReceiveMessage", &asked)?).ok_or(Error::Unreadable)
    }

    /// Takes the job out of the queue for good.
    pub fn delete(&self, job: &Job) -> Result<(), Error> {
        let asked = self.ask(vec![field("ReceiptHandle", text(&job.receipt))]);
        Ok(self.api.tell("AmazonSQS.DeleteMessage", &asked)?)
    }

    /// Lets a job that still runs stay hidden for `time` from now on, at most 12 hours in all.
    pub fn keep(&self, job: &Job, time: Duration) -> Result<(), Error> {
        let asked = self.ask(vec![field("ReceiptHandle", text(&job.receipt)), field("VisibilityTimeout", seconds(time.min(MAX_HIDDEN)))]);
        Ok(self.api.tell("AmazonSQS.ChangeMessageVisibility", &asked)?)
    }

    /// Lets the job come back after `time`.
    pub fn give_back(&self, job: &Job, time: Duration) -> Result<(), Error> {
        self.keep(job, time)
    }

    /// Waits for one job, runs it, and deletes it if it succeeded. `None`: there was none. An app calls this in a loop,
    /// on as many threads as jobs may run at once.
    ///
    /// `run` can still run twice for one job: when the machine stops between the end of `run` and `Once::set_done`, or
    /// when it takes longer than `hold`.
    pub fn work(&self, wait: Duration, once: &dyn Once, run: impl FnOnce(&Job) -> Result<(), String>) -> Result<Option<Outcome>, Error> {
        let Some(job) = self.receive(wait)? else { return Ok(None) };
        // If this fails, the job comes back after `hold`.
        if once.is_done(&job.id).map_err(Error::Once)? {
            self.delete(&job)?;
            return Ok(Some(Outcome::Repeated));
        }
        match catch_unwind(AssertUnwindSafe(|| run(&job))).unwrap_or_else(|_| Err("it panicked".to_string())) {
            Ok(()) => {
                // First this: if the job is not deleted after all, it comes back and is known.
                let known = once.set_done(&job.id);
                self.delete(&job)?;
                known.map_err(Error::Once)?;
                Ok(Some(Outcome::Done))
            }
            Err(why) => {
                let time = self.wait_after(job.tries);
                self.give_back(&job, time)?;
                Ok(Some(Outcome::Failed(why, time)))
            }
        }
    }

    fn wait_after(&self, tries: u32) -> Duration {
        let doubled = 1u32.checked_shl(tries.saturating_sub(1)).unwrap_or(u32::MAX);
        self.retry.saturating_mul(doubled).min(Duration::from_secs(3600))
    }

    fn ask(&self, mut fields: Vec<(String, Value)>) -> Value {
        fields.push(field("QueueUrl", text(&self.url)));
        Value::Object(fields.into())
    }
}

fn field(name: &str, value: Value) -> (String, Value) {
    (name.to_string(), value)
}

fn text(text: &str) -> Value {
    Value::String(text.to_string())
}

/// Whole seconds, rounded up, so that nothing happens too early.
fn seconds(time: Duration) -> Value {
    Value::Number(time.as_secs_f64().ceil())
}

/// The one job in the answer. The outer `None`: it cannot be read.
fn read(answer: &Value) -> Option<Option<Job>> {
    let Value::Object(_) = answer else { return None };
    let Some(messages) = answer.get("Messages") else { return Some(None) };
    let Value::Array(messages) = messages else { return None };
    let message = match messages.as_slice() {
        [] => return Some(None),
        [message] => message,
        _ => return None,
    };
    let word = |name: &str| message.get(name)?.as_str().map(str::to_string);
    let tries = message.get("Attributes")?.get("ApproximateReceiveCount")?.as_str()?.parse().ok()?;
    Some(Some(Job { id: word("MessageId")?, body: word("Body")?, tries, receipt: word("ReceiptHandle")? }))
}
