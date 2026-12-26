//! Typed calls into the page's JavaScript, over `script`: call a function by
//! name with JSON arguments, `fetch` a URL, wait on a timer, and read each
//! answer back as an `Answer` instead of raw JSON, or await it as a `Reply`
//! in a future the app spawned.
//!
//! Owns: the rule for a function's name (dotted JavaScript identifiers from
//! `globalThis`, nothing else), the snippets these calls send, and decoding
//! an answer's detail. Never absorbs: running the snippet or the channel
//! rules, which stay `script`'s, or handles to live JavaScript objects.
//!
//! The properties it keeps, tested in `tests/js.rs` and in the browser by
//! `test.py`: no name or argument a caller passes can add code to a
//! snippet (names are checked, arguments are written as JSON values, which
//! JavaScript reads as data), and every detail `ui.js` sends decodes to one
//! `Answer` while anything else decodes to none.

use crate::script::{ScriptError, run};
use json::{Value, decode, encode};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

/// Why a call was not queued or, when awaited, gave no value.
#[derive(Debug, PartialEq, Eq)]
pub enum CallError {
    /// Not dotted JavaScript identifiers, such as `fetch` or
    /// `localStorage.getItem`.
    BadName(String),
    Script(ScriptError),
    /// The awaited function threw or its promise was rejected.
    Failed(String),
}

impl From<ScriptError> for CallError {
    fn from(error: ScriptError) -> CallError {
        CallError::Script(error)
    }
}

/// What came back on a channel: `channel.send(value)` while the call runs,
/// then its value or why it failed.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Message(Value),
    Done(Value),
    Failed(String),
}

impl Answer {
    /// Reads the detail of the custom event a channel answered with.
    /// `None` when it is not one that `ui.js` sends.
    pub fn read(detail: &str) -> Option<Answer> {
        let Ok(Value::Object(fields)) = decode(detail) else { return None };
        let [(key, value)] = fields.as_slice() else { return None };
        match (key.as_str(), value) {
            ("message", value) => Some(Answer::Message(value.clone())),
            ("result", value) => Some(Answer::Done(value.clone())),
            ("error", Value::String(why)) => Some(Answer::Failed(why.clone())),
            _ => None,
        }
    }
}

/// Functions that run a string as code, now or when a timer fires. A
/// caller's text must never reach them through `call`.
const CODE_RUNNERS: [&str; 4] = ["eval", "Function", "setTimeout", "setInterval"];

/// Whether `name` is one or more JavaScript identifiers joined by `.`, in
/// ASCII: letters, digits, `_` and `$`, not starting with a digit, and none
/// of them a `CODE_RUNNERS` name.
pub fn is_function_name(name: &str) -> bool {
    !name.is_empty()
        && name.split('.').all(|part| {
            let mut chars = part.chars();
            chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
                && !CODE_RUNNERS.contains(&part)
        })
}

/// The snippet `call` sends.
pub fn call_snippet(function: &str, args: &[Value]) -> Result<String, CallError> {
    if !is_function_name(function) {
        return Err(CallError::BadName(function.to_owned()));
    }
    // Call it on its owner, so `document.getElementById` has its `this`.
    let (owner, last) = match function.rsplit_once('.') {
        Some((owner, last)) => (format!("globalThis.{owner}"), last),
        None => ("globalThis".to_owned(), function),
    };
    let args = encode(&Value::Array(args.to_vec()));
    Ok(format!("const owner = {owner};\nreturn await owner[{}](...{args});", encode(&Value::String(last.to_owned()))))
}

/// Calls the page's `function` with `args` once this event is handled. Its
/// value (awaited, if a promise) or its error comes back on `channel` as an
/// `Answer`; a value JSON cannot carry arrives as `null`.
pub fn call(channel: &str, function: &str, args: &[Value]) -> Result<(), CallError> {
    run(channel, &call_snippet(function, args)?)?;
    Ok(())
}

/// The snippet `fetch` sends.
pub fn fetch_snippet(url: &str, method: &str, body: Option<&str>) -> String {
    let init = Value::Object(vec![
        ("method".to_owned(), Value::String(method.to_owned())),
        ("body".to_owned(), body.map_or(Value::Null, |b| Value::String(b.to_owned()))),
    ].into());
    format!(
        "const response = await fetch({}, {});\nreturn {{status: response.status, body: await response.text()}};",
        encode(&Value::String(url.to_owned())),
        encode(&init)
    )
}

/// A response `fetch` gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: String,
}

impl Response {
    /// Reads the value a `fetch` call answered `Done` with.
    pub fn read(value: &Value) -> Option<Response> {
        let status = value.get("status")?.as_f64()?;
        if status.fract() != 0.0 || !(0.0..=999.0).contains(&status) {
            return None;
        }
        Some(Response { status: status as u16, body: value.get("body")?.as_str()?.to_owned() })
    }
}

/// Fetches `url` with `method` and `body`, once this event is handled. The
/// answer is `Done` with a value `Response::read` reads, or `Failed`, as
/// when the network or the page's policy refuses it.
pub fn fetch(channel: &str, url: &str, method: &str, body: Option<&str>) -> Result<(), CallError> {
    run(channel, &fetch_snippet(url, method, body))?;
    Ok(())
}

/// The snippet `ticks` sends. A waiting timer is cleared when `channel.signal`
/// aborts, and no tick is sent after that.
pub fn ticks_snippet(every_ms: u32, count: u32) -> String {
    format!(
        "const sleep = ms => new Promise(done => {{\n  if (channel.signal.aborted) return done();\n  let timer;\n  const stop = () => {{ clearTimeout(timer); done(); }};\n  timer = setTimeout(() => {{ channel.signal.removeEventListener(\"abort\", stop); done(); }}, ms);\n  channel.signal.addEventListener(\"abort\", stop, {{once: true}});\n}});\nfor (let i = 1; i <= {count}; i++) {{\n  await sleep({every_ms});\n  if (channel.signal.aborted) break;\n  channel.send(i);\n}}\nreturn {count};"
    )
}

/// A page timer that calls back `count` times, `every_ms` apart: each
/// tick arrives on `channel` as `Message(n)`, then `Done(count)`.
pub fn ticks(channel: &str, every_ms: u32, count: u32) -> Result<(), CallError> {
    run(channel, &ticks_snippet(every_ms, count))?;
    Ok(())
}

struct Slot {
    waker: Waker,
    /// The JSON as it arrived. The `Reply` reads it, so an app that awaits no
    /// call carries no JSON reader.
    answer: Option<String>,
}

thread_local! {
    /// The calls some `Reply` awaits. A number is never used again, so an
    /// answer that arrives late cannot reach another call.
    static WAITING: RefCell<BTreeMap<u32, Slot>> = const { RefCell::new(BTreeMap::new()) };
    static CALLS: Cell<u32> = const { Cell::new(0) };
}

/// The value of a call into the page, as a future. The call is made when
/// this is first polled, so spawn or await it. Dropping it drops the answer.
#[must_use = "the call is made only when this is awaited"]
pub struct Reply(State);

enum State {
    Ready(Result<String, CallError>),
    Waiting(u32),
    Over,
}

impl Future for Reply {
    type Output = Result<Value, CallError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match std::mem::replace(&mut self.0, State::Over) {
            State::Ready(Err(error)) => Poll::Ready(Err(error)),
            State::Ready(Ok(code)) => {
                let id = CALLS.get();
                if let Err(error) = crate::script::ask(id, &code) {
                    return Poll::Ready(Err(error.into()));
                }
                CALLS.set(id.wrapping_add(1));
                let slot = Slot { waker: cx.waker().clone(), answer: None };
                WAITING.with_borrow_mut(|waiting| waiting.insert(id, slot));
                self.0 = State::Waiting(id);
                Poll::Pending
            }
            State::Waiting(id) => WAITING.with_borrow_mut(|waiting| {
                // On another thread there is no such call, nor a page.
                let Some(slot) = waiting.get_mut(&id) else {
                    return Poll::Ready(Err(ScriptError::NoPage.into()));
                };
                let Some(answer) = slot.answer.take() else {
                    slot.waker.clone_from(cx.waker());
                    self.0 = State::Waiting(id);
                    return Poll::Pending;
                };
                waiting.remove(&id);
                Poll::Ready(match Answer::read(&answer) {
                    Some(Answer::Done(value) | Answer::Message(value)) => Ok(value),
                    Some(Answer::Failed(why)) => Err(CallError::Failed(why)),
                    None => Err(CallError::Failed("the value is not JSON".to_owned())),
                })
            }),
            State::Over => panic!("a Reply was polled after it completed"),
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        if let State::Waiting(id) = self.0 {
            // As a thread ends, its table may be gone already.
            let _ = WAITING.try_with(|waiting| waiting.borrow_mut().remove(&id));
        }
    }
}

/// The answer to call `id` arrived: its `Reply`, if still awaited, goes on.
pub(crate) fn settle(id: u32, detail: &str) {
    let waker = WAITING.with_borrow_mut(|waiting| {
        let slot = waiting.get_mut(&id)?;
        slot.answer = Some(detail.to_owned());
        Some(slot.waker.clone())
    });
    // Outside the borrow: a waker is any code.
    if let Some(waker) = waker {
        waker.wake();
    }
}

/// `call`, awaited: the function's value (awaited, if a promise). Spawn it
/// from a handler with `Outbox::spawn`.
pub fn call_async(function: &str, args: &[Value]) -> Reply {
    Reply(State::Ready(call_snippet(function, args)))
}

/// `fetch`, awaited. A status such as 404 is a response, not an error.
pub fn fetch_async(
    url: &str,
    method: &str,
    body: Option<&str>,
) -> impl Future<Output = Result<Response, CallError>> + Send + use<> {
    let reply = Reply(State::Ready(Ok(fetch_snippet(url, method, body))));
    async move {
        let value = reply.await?;
        Response::read(&value).ok_or_else(|| CallError::Failed("not a response".to_owned()))
    }
}
