//! Work that takes a while, such as a call to a server, beside the app instead of in it (issue 1160).
//!
//! A handler that waits holds up its page. `start` runs the work on a thread of its own and returns; when it is done,
//! the app gets an event with the name it gave, on its root element, and takes the answer from its `Task`.
//!
//! Owns which work is done and which window asked for it. Never absorbs how the main thread hears of it, which is
//! `foreign::webview::wake`, or what the work is: this crate knows nothing of servers.

use crate::windows::this;
use std::any::Any;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

/// The window that asked, the event it wants, and the `Task`, which is gone if the app let go of it.
type Done = (u64, String, Weak<dyn Any + Send + Sync>);

thread_local! {
    /// Work that is done and that its app has not heard of. Filled by the threads this one started.
    pub(crate) static DONE: RefCell<Arc<Mutex<Vec<Done>>>> = RefCell::default();
}

/// Work that an app started. Keep it in the app's state: dropping it means that nobody waits for the answer, and no
/// event comes. The work itself goes on, since a thread can't be stopped from outside.
#[derive(Debug)]
pub struct Task<T>(Arc<Mutex<Option<Result<T, Panicked>>>>);

impl<T> Task<T> {
    /// The answer, once: `None` while the work goes on, and after it was taken.
    pub fn take(&self) -> Option<Result<T, Panicked>> {
        lock(&self.0).take()
    }
}

/// The work panicked, so there is no answer. The message is on the program's standard error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Panicked;

impl std::fmt::Display for Panicked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the work panicked")
    }
}

impl std::error::Error for Panicked {}

/// Why the work did not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotStarted {
    /// Not called from an app in a window.
    NoWindow,
    /// Not a name that an app can give an event of its own: `click` is the browser's, and `Added` has a capital.
    BadEvent,
    /// The system has no thread to spare.
    NoThread,
}

impl std::fmt::Display for NotStarted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoWindow => "no app in a window asked for this",
            Self::BadEvent => "this is not a name for an event of the app",
            Self::NoThread => "the system has no thread to spare",
        })
    }
}

impl std::error::Error for NotStarted {}

/// Runs `work` on a thread of its own, from a handler or while the app makes its first state. When it is done, the
/// app gets `event`: `data-on-added` for `added`, on its root element. Work that is not done when the program ends
/// is cut off.
pub fn start<T: std::any::Any + Send>(event: &str, work: impl FnOnce() -> T + Send + 'static) -> Result<Task<T>, NotStarted> {
    if !ui_web::emit::is_event_name(event) || ui_web::DELIVERED.contains(&event) {
        return Err(NotStarted::BadEvent);
    }
    let window = this().ok_or(NotStarted::NoWindow)?.0;
    let task = Arc::new(Mutex::new(None));
    let (event, answer, done) = (event.to_owned(), task.clone(), DONE.with_borrow(Arc::clone));
    let run = move || {
        let outcome = catch_unwind(AssertUnwindSafe(work)).map_err(|_| Panicked);
        *lock(&answer) = Some(outcome);
        // From here on only the app keeps the answer.
        let kept = Arc::downgrade(&answer);
        drop(answer);
        lock(&done).push((window, event, kept));
        #[cfg(any(target_os = "macos", windows))]
        foreign::webview::wake();
    };
    std::thread::Builder::new().spawn(run).map_err(|_| NotStarted::NoThread)?;
    Ok(Task(task))
}

/// The windows and events of the work that was done since the last call, without that which nobody waits for.
pub(crate) fn done() -> Vec<(u64, String)> {
    let done = DONE.with_borrow(|done| std::mem::take(&mut *lock(done)));
    done.into_iter().filter(|(.., task)| task.strong_count() > 0).map(|(window, event, _)| (window, event)).collect()
}

/// Nothing here panics while it holds a lock, and a value is whole at every step.
fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}
