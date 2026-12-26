//! JavaScript an app runs in the page, and messages both ways while it
//! runs. A handler calls `run(channel, code)`; `ui.js` runs `code` as a
//! function body with one argument, `channel`, after the event's patches
//! and emitted events. The snippet answers through `channel.send(value)`
//! and by returning (or resolving to) a value, or by throwing; each reaches
//! the app as `Event::Custom { name: channel, .. }` on its root element,
//! with detail `{"message": value}`, `{"result": value}` or
//! `{"error": text}`. Until its result, a handler can `post(channel,
//! value)` to it, which calls `channel.onmessage(value)`.
//!
//! Owns the queue, the channel name rule and the rule that only a running
//! `ui-web` page takes scripts. Never absorbs running them, which stays in
//! `ui.js`.

use json::{Value, encode, quote};
use std::cell::{Cell, RefCell};

use crate::emit::is_event_name;

thread_local! {
    // Each as the frame carries it, `["op","channel",value]`, or `["ask",number,code]`.
    static QUEUE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static PAGE_EVENT: Cell<bool> = const { Cell::new(false) };
}

/// Why a script or a message was not queued.
#[derive(Debug, PartialEq, Eq)]
pub enum ScriptError {
    /// A channel is named as an event is (`emit::is_event_name`), and not
    /// as one of the events the renderer delivers typed (`DELIVERED`), so
    /// its answers arrive as `Event::Custom`.
    BadChannel(String),
    /// No browser is running this app: it is not handling an event that
    /// `ui-web` delivered (a server render, `ui-live`, a native test of the
    /// runtime alone). Nothing runs JavaScript there.
    NoPage,
}

/// Queue `code`, a JavaScript function body, to run in the page once the
/// current event has been handled. A new run on a channel replaces the
/// earlier one's place: later posts reach only the new snippet.
pub fn run(channel: &str, code: &str) -> Result<(), ScriptError> {
    queue(channel, "run", |out| quote(code, out))
}

/// Queue `message` for the snippet running on `channel`, delivered after
/// the current event as `channel.onmessage(message)`. A channel with no
/// snippet running drops it.
pub fn post(channel: &str, message: Value) -> Result<(), ScriptError> {
    queue(channel, "post", |out| out.push_str(&encode(&message)))
}

/// Queue `code` to run once the current event has been handled, and give its
/// one answer to the waiting `js::Reply` that `id` names.
pub(crate) fn ask(id: u32, code: &str) -> Result<(), ScriptError> {
    push(|out| {
        out.push_str(&format!("\"ask\",{id},"));
        quote(code, out);
    })
}

fn queue(channel: &str, op: &str, value: impl FnOnce(&mut String)) -> Result<(), ScriptError> {
    if !is_event_name(channel) || crate::DELIVERED.contains(&channel) {
        return Err(ScriptError::BadChannel(channel.to_owned()));
    }
    push(|out| {
        for text in [op, channel] {
            quote(text, out);
            out.push(',');
        }
        value(out);
    })
}

fn push(fill: impl FnOnce(&mut String)) -> Result<(), ScriptError> {
    if !PAGE_EVENT.get() {
        return Err(ScriptError::NoPage);
    }
    let mut entry = String::from("[");
    fill(&mut entry);
    entry.push(']');
    QUEUE.with_borrow_mut(|queue| queue.push(entry));
    Ok(())
}

/// Runs `handle` as an event `ui-web` delivered, in which scripts may be
/// queued.
pub(crate) fn in_page_event<T>(handle: impl FnOnce() -> T) -> T {
    PAGE_EVENT.set(true);
    let result = handle();
    PAGE_EVENT.set(false);
    result
}

/// Every queued script and message, oldest first, emptying the queue.
pub(crate) fn take() -> Vec<String> {
    QUEUE.take()
}
