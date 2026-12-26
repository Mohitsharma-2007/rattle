//! Heavy work off the page's main thread: a pure function runs in a browser
//! worker, and typing, scrolling and animations go on meanwhile.
//!
//! Owns: `Work`, starting and cancelling it on a channel, reading its
//! `Outcome`, and the exports that a worker calls. Never absorbs: making the
//! worker, which is `work.js`, or the channel rules, which stay `script`'s.
//!
//! A worker gets its own instance of the app's Wasm, with its own memory. So
//! the function sees its input and nothing else: no signal, no DOM and no
//! `thread_local` or `static` that the page has set.
//!
//! The property it keeps, tested in `tests/workers.rs`: a detail reads as an
//! outcome only if it is one that a worker sends.

use crate::js::Answer;
use crate::script::{ScriptError, run};
use json::{Value, quote};
use std::cell::RefCell;

/// A function that a worker can run. It takes and gives text, JSON for
/// instance, and has nothing captured, so the worker needs only its index.
pub type Work = fn(&str) -> String;

/// How the work on a channel ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// What the function returned.
    Done(String),
    /// `cancel` ended it.
    Cancelled,
    /// The function panicked, or the page can start no worker.
    Failed(String),
}

impl Outcome {
    /// Reads the detail of a custom event on the channel. `None` when it is
    /// not one that a worker sends.
    pub fn read(detail: &str) -> Option<Outcome> {
        match Answer::read(detail)? {
            Answer::Done(Value::String(output)) => Some(Outcome::Done(output)),
            Answer::Done(Value::Null) => Some(Outcome::Cancelled),
            Answer::Failed(why) => Some(Outcome::Failed(why)),
            Answer::Done(_) | Answer::Message(_) => None,
        }
    }
}

/// The snippet `start` sends for the function at `index`.
pub fn snippet(index: usize, input: &str) -> String {
    let mut code = format!("return await channel.work({index}, ");
    quote(input, &mut code);
    code.push_str(");");
    code
}

/// Runs `work` on `input` in a new worker once this event is handled. One
/// `Outcome` comes back on `channel`. Work that still runs on that channel
/// is stopped without an outcome, and so is all work when the app stops.
pub fn start(channel: &str, work: Work, input: &str) -> Result<(), ScriptError> {
    // Rattle casts no function pointer to an integer.
    // SAFETY: `Work` is a plain function pointer, which has the size of a `usize`; `ui_work` turns it back.
    let index = unsafe { std::mem::transmute::<Work, usize>(work) };
    run(channel, &snippet(index, input))
}

/// Stops the work on `channel`, which answers `Cancelled`.
pub fn cancel(channel: &str) -> Result<(), ScriptError> {
    run(channel, "return null;")
}

thread_local! {
    // The input, then the output, of the one function a worker runs.
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Room for `len` bytes of input, or the output of that length.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn ui_work_bytes(len: usize) -> *mut u8 {
    TEXT.with_borrow_mut(|text| {
        text.resize(len, 0);
        text.as_mut_ptr()
    })
}

/// Runs `work` on the text in the buffer, leaves its output there and
/// returns the length.
pub fn serve(work: Work) -> usize {
    let input = String::from_utf8(TEXT.take()).expect("work.js writes UTF-8");
    let output = work(&input).into_bytes();
    let len = output.len();
    TEXT.set(output);
    len
}

/// `serve` for the function at `index` in the module's table.
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn ui_work(index: usize) -> usize {
    assert!(index != 0, "no function has the index 0");
    // SAFETY: on wasm32 a function pointer is an index in the module's table,
    // and `start` made this one from a `Work` of the same module. A call
    // through any other index traps, as WebAssembly checks the signature.
    serve(unsafe { std::mem::transmute::<usize, Work>(index) })
}
