//! Intervals and timeouts that live as long as their component.
//!
//! Owns: `Timers` (one app's deadlines and the time it was last told),
//! `Timer` (one running timer, cancelled by dropping it) and the hooks
//! `Scope::interval` and `Scope::timeout`, which keep a `Timer` in the
//! component's state. Never absorbs: a clock, a thread or a sleep. Tested
//! in `tests/timers.rs`.
//!
//! The renderer drives time. It calls `advance` with the time since any
//! fixed start (an `Instant` natively, `performance.now()` in a browser),
//! and sets its own wake-up for `next_deadline`. Time stands still between
//! calls and a new timer counts from the last one, so call `set_now` just
//! before rendering too, the first render included.
//!
//! No timer runs early or during a render. One `advance` runs each due
//! timer once, earliest deadline first: an interval that missed several
//! ticks runs once, skips the rest and keeps its original beat.

use crate::components::Scope;
use crate::props::Callback;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

const NANOS_PER_SEC: u128 = 1_000_000_000;

struct Entry {
    /// `None` when it lies past the largest `Duration`: it never comes.
    deadline: Option<Duration>,
    /// Set for an interval, not for a timeout.
    period: Option<Duration>,
    body: Callback<()>,
}

#[derive(Default)]
struct Inner {
    now: Duration,
    next: u64,
    entries: BTreeMap<u64, Entry>,
}

impl Inner {
    /// Take the body of a timer that is still due at `deadline`, and move
    /// the timer on before the body runs.
    fn begin(&mut self, id: u64, deadline: Duration) -> Option<Callback<()>> {
        let entry = self.entries.get_mut(&id).filter(|entry| entry.deadline == Some(deadline))?;
        if let Some(period) = entry.period {
            entry.deadline = next_tick(deadline, period, self.now);
            return Some(entry.body.clone());
        }
        self.entries.remove(&id).map(|entry| entry.body)
    }
}

/// The first tick after `now` on the beat that `deadline` belongs to.
fn next_tick(deadline: Duration, period: Duration, now: Duration) -> Option<Duration> {
    if period.is_zero() {
        return Some(now);
    }
    let period = period.as_nanos();
    let wait = period - (now - deadline).as_nanos() % period;
    now.checked_add(Duration::new((wait / NANOS_PER_SEC) as u64, (wait % NANOS_PER_SEC) as u32))
}

/// Every timer of one app. The renderer keeps one and passes clones to
/// components as a prop; clones are the same timers and compare equal.
#[derive(Clone, Default)]
pub struct Timers {
    inner: Rc<RefCell<Inner>>,
}

impl PartialEq for Timers {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

impl Eq for Timers {}

/// A running timer. Dropping it cancels the timer and releases its body.
#[must_use = "dropping a timer cancels it"]
pub struct Timer {
    inner: Weak<RefCell<Inner>>,
    id: u64,
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.upgrade() {
            // Bound to a name so the borrow ends before the body drops:
            // the body may itself own another timer.
            let _entry = inner.borrow_mut().entries.remove(&self.id);
        }
    }
}

impl Timers {
    pub fn new() -> Self {
        Self::default()
    }

    /// Calls `body` every `period`, first one period from now, until the
    /// returned timer is dropped. A zero period runs once per `advance`.
    /// In a component, use `Scope::interval`.
    pub fn interval(&self, period: Duration, body: impl Fn() + 'static) -> Timer {
        self.start(period, true, Callback::new(move |()| body()))
    }

    /// Calls `body` once, `delay` from now, unless the returned timer is
    /// dropped first. A zero delay runs at the next `advance`. In a
    /// component, use `Scope::timeout`.
    pub fn timeout(&self, delay: Duration, body: impl Fn() + 'static) -> Timer {
        self.start(delay, false, Callback::new(move |()| body()))
    }

    fn start(&self, wait: Duration, repeats: bool, body: Callback<()>) -> Timer {
        let mut inner = self.inner.borrow_mut();
        let id = inner.next;
        inner.next += 1;
        let deadline = inner.now.checked_add(wait);
        inner.entries.insert(id, Entry { deadline, period: repeats.then_some(wait), body });
        Timer { inner: Rc::downgrade(&self.inner), id }
    }

    /// The time last passed to `advance` or `set_now`.
    pub fn now(&self) -> Duration {
        self.inner.borrow().now
    }

    /// Moves time to `now` and runs nothing: what is due waits for the next
    /// `advance`. A renderer calls this before it handles an event, so that
    /// a timer the event starts counts from the event.
    pub fn set_now(&self, now: Duration) {
        let mut inner = self.inner.borrow_mut();
        inner.now = inner.now.max(now);
    }

    /// Moves time to `now`, runs what is due and returns how many bodies
    /// ran. An earlier time than the last one counts as the last one.
    ///
    /// A body may start and drop timers, or render: a timer it cancels
    /// does not run, and one it starts waits for a later call, even with
    /// no delay. Call this from the renderer, not from a body.
    pub fn advance(&self, now: Duration) -> usize {
        self.set_now(now);
        let mut due: Vec<(Duration, u64)> = {
            let inner = self.inner.borrow();
            let now = inner.now;
            let deadlines = inner.entries.iter().filter_map(|(&id, entry)| Some((entry.deadline?, id)));
            deadlines.filter(|&(deadline, _)| deadline <= now).collect()
        };
        due.sort_unstable();
        let mut ran = 0;
        for (deadline, id) in due {
            // A separate statement, so the borrow ends before the body runs.
            let body = self.inner.borrow_mut().begin(id, deadline);
            if let Some(body) = body {
                body.call(());
                ran += 1;
            }
        }
        ran
    }

    /// When to call `advance` next, on the same scale as its argument;
    /// `None` while nothing is running. Ask again after each render and
    /// each `advance`. With a zero period this is always `now`: wait for
    /// the next frame rather than calling in a loop.
    pub fn next_deadline(&self) -> Option<Duration> {
        self.inner.borrow().entries.values().filter_map(|entry| entry.deadline).min()
    }
}

/// What a timer hook keeps in its component's state. The body is only in
/// the timer's entry, so a timeout that has run holds on to nothing.
struct Running {
    timers: Timers,
    wait: Duration,
    repeats: bool,
    timer: Timer,
}

fn keep(cx: &mut Scope, timers: &Timers, wait: Duration, repeats: bool, body: impl Fn() + 'static) {
    let hook = cx.state(|| RefCell::new(None::<Running>));
    let mut running = cx.get(hook).borrow_mut();
    let same = |it: &&Running| it.timers == *timers && it.wait == wait && it.repeats == repeats;
    if let Some(it) = running.as_ref().filter(same) {
        // A separate statement, so the borrow ends before the old body drops.
        let pending = timers.inner.borrow().entries.get(&it.timer.id).map(|entry| entry.body.clone());
        // A timeout that has run has no entry: the new body is not kept.
        if let Some(pending) = pending {
            pending.update(move |()| body());
        }
        return;
    }
    let timer = timers.start(wait, repeats, Callback::new(move |()| body()));
    *running = Some(Running { timers: timers.clone(), wait, repeats, timer });
}

impl Scope<'_> {
    /// Calls `body` every `period` while this component is mounted, first
    /// one period from now. Removing the component, or any above it,
    /// cancels the interval and releases `body`.
    ///
    /// A rerender or a reorder keeps the beat, and a tick runs the `body`
    /// of the latest render, with the props it captured. A different
    /// `period` or `timers` starts over from now. This is a state hook:
    /// call it in the same order every render.
    pub fn interval(&mut self, timers: &Timers, period: Duration, body: impl Fn() + 'static) {
        keep(self, timers, period, true, body);
    }

    /// Calls `body` once, `delay` after this component mounts, unless the
    /// component or any above it is removed first.
    ///
    /// A rerender neither restarts nor repeats it, and it runs the `body`
    /// of the latest render. A different `delay` or `timers` starts it
    /// over from now, even if it already ran. This is a state hook: call
    /// it in the same order every render.
    pub fn timeout(&mut self, timers: &Timers, delay: Duration, body: impl Fn() + 'static) {
        keep(self, timers, delay, false, body);
    }
}
