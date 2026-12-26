//! A single app per WebAssembly instance. The first frame is a tree.
//! Later frames contain just the patches from the existing runtime.
//! Only the JavaScript host touches the DOM.

use json::quote;
use std::cell::RefCell;
use std::time::Duration;
use ui::diff::Patch;
use ui::element::Element;
use ui_state::devtools;
use ui_state::events::{Control, Event, EventResult};
use ui_state::gestures::Gestures;
use ui_state::runtime::{App, Runtime};

mod clock;
pub mod console;
pub mod emit;
pub mod frames;
pub mod geo;
pub mod hydration;
pub mod js;
pub mod languages;
pub mod lazy;
pub mod notify;
pub mod print;
pub mod script;
pub mod share;
#[cfg(not(target_arch = "wasm32"))]
pub mod stream;
mod touch;
mod typed;
pub mod vibrate;
pub mod window;
pub mod workers;

pub use clock::ui_clock;
pub use languages::languages;
pub use window::{environment, report};

/// The browser host, `ui.js`: it mounts an app and draws its frames. A
/// server that sends the page serves this text as `/ui.js`.
pub const UI: &str = include_str!("ui.js");

/// Writes `[a,b,...]`, with `write` writing each item.
pub fn list<T>(items: impl IntoIterator<Item = T>, out: &mut String, mut write: impl FnMut(T, &mut String)) {
    out.push('[');
    for (i, item) in items.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write(item, out);
    }
    out.push(']');
}

fn attributes(attrs: &[(String, String)], out: &mut String) {
    out.push('{');
    for (i, (name, value)) in attrs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        quote(name, out);
        out.push(':');
        quote(value, out);
    }
    out.push('}');
}

// Frames are written as text, not built as `json::Value`s: the numbers in
// them are all whole, and an app that sends no other should not carry the
// code that formats floating point. An app that emits a value brings it.
/// A tree as a frame carries it: a text is a string, a node
/// `[tag, {attrs}, [children]]`. Also what `ui-live` sends.
pub fn tree(element: &Element, out: &mut String) {
    match element {
        Element::Text(s) => quote(s, out),
        Element::Node(n) => {
            out.push('[');
            quote(n.tag(), out);
            out.push(',');
            attributes(n.attrs(), out);
            out.push(',');
            list(n.children(), out, tree);
            out.push(']');
        }
    }
}

// Paths use child-node indices (including text). All wasm32 indices fit
// exactly in a JavaScript number. Keys stay on the Rust side of the diff.
/// One patch as a frame carries it, for `apply` in `ui.js`.
pub fn patch(change: &Patch, out: &mut String) {
    let index = |i: &usize, out: &mut String| out.push_str(&i.to_string());
    let (op, at) = match change {
        Patch::Replace { path, .. } => ("replace", path),
        Patch::SetText { path, .. } => ("text", path),
        Patch::SetAttrs { path, .. } => ("attrs", path),
        Patch::Insert { path, .. } => ("insert", path),
        Patch::Remove { path, .. } => ("remove", path),
        Patch::Move { path, .. } => ("move", path),
    };
    out.push('[');
    quote(op, out);
    out.push(',');
    list(at, out, index);
    out.push(',');
    match change {
        Patch::Replace { with, .. } => tree(with, out),
        Patch::SetText { text, .. } => quote(text, out),
        Patch::SetAttrs { attrs, .. } => attributes(attrs, out),
        Patch::Insert { index: at, child, .. } => {
            index(at, out);
            out.push(',');
            tree(child, out);
        }
        Patch::Remove { index: at, .. } => index(at, out),
        Patch::Move { from, to, .. } => {
            index(from, out);
            out.push(',');
            index(to, out);
        }
    }
    out.push(']');
}

// Read the fixed-width fields directly. Web views send no JSON numbers,
// so this side of the bridge needs no floating-point parser.
fn word(input: &mut &[u8]) -> Option<u32> {
    let (bytes, rest) = input.split_first_chunk::<4>()?;
    *input = rest;
    Some(u32::from_le_bytes(*bytes))
}

/// The events with a frame kind of their own: kind `n` in an event frame
/// is `DELIVERED[n]`. The other events in `ui_state::events::names()`
/// come with their data on the kinds from `TYPED` on.
pub const DELIVERED: &[&str] = &["click", "input", "submit", "keydown"];

/// The standard events this renderer cannot deliver: none. The unit test
/// `every_standard_event_arrives_typed` reads one of each.
pub fn unsupported() -> Vec<&'static str> {
    Vec::new()
}

/// The frame kind of an event that is not a standard one, or that a page
/// made as a `CustomEvent`: a custom element's own, say. Its payload is the
/// name's length as a word, the name, then the detail as JSON.
pub const CUSTOM: u32 = 4;

/// The frame kind of one change of one finger, for `ui_state::gestures`.
/// Its payload is six numbers laid out as for `TYPED`. A gesture is made
/// here, never sent, so the kinds from `TYPED` on stop short of them.
pub const CONTACT: u32 = 1 << 16;

/// The frame kind that runs the app's timers, with no path and no numbers or
/// texts. `ui.js` sends it once the app is on the page, and then when the wait
/// in the last answer is over.
pub const TICK: u32 = 1 << 17;

fn is_tick(mut input: &[u8]) -> bool {
    let mut next = || word(&mut input);
    (next(), next(), next(), next()) == (Some(TICK), Some(0), Some(0), Some(0)) && input.is_empty()
}

/// The first frame kind of the standard events that are not in `DELIVERED`:
/// `TYPED + n` is `ui_state::events::names()[n]`. Its payload is that
/// event's numbers and texts (`typed.rs`).
pub const TYPED: u32 = 5;

fn steps(input: &mut &[u8]) -> Option<Vec<usize>> {
    let count = word(input)? as usize;
    if count > input.len() / 4 {
        return None;
    }
    (0..count).map(|_| Some(word(input)? as usize)).collect()
}

/// Reads an event frame of any kind and hands `then` the target's path and
/// the event. `None` for anything malformed.
pub fn read<R>(bytes: &[u8], then: impl FnOnce(&[usize], Event<'_>) -> R) -> Option<R> {
    let mut input = bytes;
    let Some(at) = word(&mut input)?.checked_sub(TYPED) else {
        let (path, event) = event(bytes)?;
        return Some(then(&path, event));
    };
    let path = steps(&mut input)?;
    typed::read(at as usize, input, |event| then(&path, event))
}

// Kind and path length, then child indices followed by the payload.
// Kinds follow the events array in ui.js. Click coordinates are signed.
/// Reads an event frame: the target's path and the event, or `None`
/// for anything malformed. A frame from `TYPED` on is `read`'s: what its
/// event borrows is not in the frame.
pub fn event(mut input: &[u8]) -> Option<(Vec<usize>, Event<'_>)> {
    let kind = word(&mut input)?;
    let path = steps(&mut input)?;
    let event = match kind {
        0 if input.len() == 8 => Event::Click {
            x: word(&mut input)? as i32,
            y: word(&mut input)? as i32,
        },
        1 => Event::Input {
            value: std::str::from_utf8(input).ok()?,
        },
        2 if input.is_empty() => Event::Submit,
        3 => Event::KeyDown {
            key: std::str::from_utf8(input).ok()?,
        },
        CUSTOM => {
            let length = word(&mut input)? as usize;
            if length > input.len() {
                return None;
            }
            let (name, detail) = input.split_at(length);
            let name = std::str::from_utf8(name).ok()?;
            // The four delivered events always come typed.
            if !emit::is_event_name(name) || DELIVERED.contains(&name) {
                return None;
            }
            Event::Custom {
                name,
                detail: std::str::from_utf8(detail).ok()?,
            }
        }
        _ => return None,
    };
    Some((path, event))
}

/// The frame kind of the answer to an awaited page call (`js::Reply`). The
/// call's number takes the place of the path length; the answer's JSON follows.
const ANSWER: u32 = 255;

fn answer(mut input: &[u8]) -> Option<(u32, &str)> {
    if word(&mut input)? != ANSWER {
        return None;
    }
    Some((word(&mut input)?, std::str::from_utf8(input).ok()?))
}

enum Input<'a, 'b> {
    Event(&'a [usize], Event<'b>),
    Tick,
    Resume,
}

type Dispatch = dyn FnMut(Input<'_, '_>) -> (EventResult, Option<Duration>);

struct Page {
    dispatch: Box<Dispatch>,
    bytes: Vec<u8>,
    gestures: Gestures,
    /// Whether the last wait sent was not null, so the host has a wake-up set.
    waking: bool,
}

thread_local! {
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
}

/// Call from the app's exported ui_start. Returns the initial frame length.
pub fn start<A: App + 'static>(state: A::State) -> usize {
    // Nothing a handler emitted or logged before this app started is its
    // to send. What it logs from now on goes to the page's console.
    emit::take();
    console::take();
    devtools::detach_all();
    devtools::attach(console::Console);
    // The app's time goes on from what its timers say now, so that one in the
    // first state or the first view is not early on a page opened long ago.
    let so_far = A::timers(&state).map_or(Duration::ZERO, |timers| timers.now());
    let begun = clock::now();
    let time = move || clock::now().saturating_sub(begun) + so_far;
    let mut app = Runtime::<A>::new(state);
    let mut frame = String::new();
    tree(app.shown(), &mut frame);
    let len = frame.len();
    PAGE.set(Some(Page {
        dispatch: Box::new(move |input| {
            if !matches!(input, Input::Tick) {
                app.set_now(time());
            }
            let result = match input {
                Input::Event(path, event) => app.event_at(path, event),
                Input::Tick => EventResult { control: Control::default(), patches: app.tick(time()) },
                Input::Resume => EventResult { control: Control::default(), patches: app.resume() },
            };
            (result, app.wait())
        }),
        bytes: frame.into_bytes(),
        gestures: Gestures::default(),
        waking: false,
    }));
    len
}

// The host reads or writes exactly len bytes before its next call. Rust
// owns the buffer throughout, including when WebAssembly memory grows.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn ui_bytes(len: usize) -> *mut u8 {
    PAGE.with_borrow_mut(|slot| {
        let Some(page) = slot else {
            return std::ptr::null_mut();
        };
        page.bytes.resize(len, 0);
        page.bytes.as_mut_ptr()
    })
}

/// Puts `input` in the app's buffer: `ui_bytes` and a write, for a host in the
/// same program (`ui-desktop`), which needs no pointer. False when no app runs.
pub fn fill(input: &[u8]) -> bool {
    PAGE.with_borrow_mut(|slot| {
        slot.as_mut().map(|page| page.bytes = input.to_vec()).is_some()
    })
}

/// A copy of the app's buffer, where `start`, `ui_event` and `ui_log` leave
/// their frames. Empty when no app runs.
pub fn contents() -> Vec<u8> {
    PAGE.with_borrow(|slot| slot.as_ref().map(|page| page.bytes.clone()).unwrap_or_default())
}

/// A running app, its buffer and what it has logged, set aside. Dropping it drops the app's state.
#[derive(Default)]
pub struct Aside {
    page: Option<Page>,
    logged: Vec<devtools::Record>,
}

/// Runs `next` in the place of the app that runs now, and gives that one back. A program with several windows
/// (`ui-desktop`) runs one app for each, and puts it in place while it answers that window. Not from a handler:
/// the app that runs cannot be set aside while it is handling an event.
pub fn exchange(next: Aside) -> Aside {
    Aside { page: PAGE.replace(next.page), logged: console::exchange(next.logged) }
}

// A malformed request returns zero. For a runaway dispatch, the host
// still gets cancellation flags, but the patch list is null.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn ui_event() -> usize {
    PAGE.with_borrow_mut(|slot| {
        let Some(page) = slot else { return 0 };
        let Page { dispatch, bytes, gestures, waking } = page;
        let mut wait = None;
        let mut run = |input: Input<'_, '_>| {
            let (result, next) = script::in_page_event(|| dispatch(input));
            wait = Some(next);
            result
        };
        let result = if is_tick(bytes) {
            Some(run(Input::Tick))
        } else if let Some((id, detail)) = answer(bytes) {
            js::settle(id, detail);
            Some(run(Input::Resume))
        } else {
            match touch::read(bytes) {
                // Most contacts complete no gesture, and nothing runs.
                Some((path, contact)) => Some(match gestures.contact(contact) {
                    Some(event) => run(Input::Event(&path, event)),
                    None => EventResult { control: Control::default(), patches: Ok(Vec::new()) },
                }),
                None => read(bytes, |path, event| run(Input::Event(path, event))),
            }
        };
        let Some(result) = result else { return 0 };
        let flag = |on: bool| if on { "true," } else { "false," };
        let mut answer = String::from("[");
        answer.push_str(flag(result.control.propagation_stopped()));
        answer.push_str(flag(result.control.default_prevented()));
        match result.patches {
            Ok(changes) => list(&changes, &mut answer, patch),
            Err(_) => answer.push_str("null"),
        }
        let raw = |item: String, out: &mut String| out.push_str(&item);
        // Events the handlers emitted leave after the patches, in order.
        // Then the scripts and messages, in the order they were queued.
        let emitted = emit::take();
        let scripts = script::take();
        // Last, the milliseconds until the next timer, or null to stop waiting
        // for one. Left out when no handler ran, or when there is and was none.
        let wait = wait.filter(|next| next.is_some() || *waking);
        if !emitted.is_empty() || !scripts.is_empty() || wait.is_some() {
            answer.push(',');
            list(emitted, &mut answer, raw);
        }
        if !scripts.is_empty() || wait.is_some() {
            answer.push(',');
            list(scripts, &mut answer, raw);
        }
        if let Some(next) = wait {
            *waking = next.is_some();
            answer.push(',');
            answer.push_str(&next.map_or("null".to_owned(), |next| clock::whole_ms(next).to_string()));
        }
        answer.push(']');
        page.bytes = answer.into_bytes();
        page.bytes.len()
    })
}

/// Puts the records logged since the last call in the buffer, for
/// `ui.js` to hand to the console, and returns their length; zero when
/// there are none or no app runs.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn ui_log() -> usize {
    PAGE.with_borrow_mut(|slot| {
        let Some(page) = slot else { return 0 };
        let Some(records) = console::take() else { return 0 };
        page.bytes = records.into_bytes();
        page.bytes.len()
    })
}

#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn ui_stop() {
    hydration::SEED.set(Vec::new());
    languages::clear();
    window::clear();
    emit::take();
    console::take();
    devtools::detach_all();
    PAGE.set(None);
}

#[cfg(test)]
mod tests;
