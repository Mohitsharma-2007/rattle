//! One shared copy of what the server answered, by key. Issue #1369.
//!
//! Owns: `Queries`, the answers and the loads that fetch them, and
//! `Change`, a change shown before the server has agreed to it. Never
//! absorbs: the request itself, which the app's `load` makes, and the write,
//! which is an `action::Action`. There is no clock here: an app that wants an
//! answer to grow old calls `invalidate` from a timer.
//!
//! The properties it keeps, tested in `tests/query.rs`: readers of one key
//! share one load; `invalidate` drops a load that is under way, as it may
//! bring the old answer, and starts one new load; a key that nobody reads is
//! loaded again only when somebody reads it; a refused change leaves the
//! newest answer with the other changes still on it; and an accepted change
//! stays on screen until an answer that knows about it has arrived.

use crate::action;
use crate::signals::{Reader, Signal, Signals};
use std::collections::{BTreeMap, BTreeSet};
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll};

type Task<T, E> = Pin<Box<dyn Future<Output = Result<T, E>>>>;

/// What a component shows for one key.
#[derive(Debug, PartialEq, Eq)]
pub struct View<T, E> {
    /// The last answer with the open changes on it. It stays while a new
    /// load runs and when that load fails.
    pub value: Option<Rc<T>>,
    /// Why the last load failed. `invalidate` tries again.
    pub error: Option<Rc<E>>,
    /// Whether a load is under way.
    pub loading: bool,
    /// Whether the value has a change on it that the server has not answered.
    pub unconfirmed: bool,
}

/// A change that is on screen and waits for the server's answer. Give it back
/// with `settle`, `accept` or `refuse`: until then it stays on screen.
#[must_use = "a change stays on screen until it is accepted or refused"]
#[derive(Debug)]
pub struct Change<K> {
    store: u64,
    key: K,
    id: u64,
}

struct Layer<T> {
    id: u64,
    accepted: bool,
    apply: Box<dyn Fn(&T) -> T>,
}

struct Entry<T, E> {
    answer: Option<Rc<T>>,
    shown: Option<Rc<T>>,
    error: Option<Rc<E>>,
    task: Option<Task<T, E>>,
    /// The next reader starts a load.
    stale: bool,
    layers: Vec<Layer<T>>,
    /// Who shows this key now, woken or not.
    users: BTreeSet<Reader>,
    signal: Signal,
}

impl<T, E> Entry<T, E> {
    fn show(&mut self) {
        self.shown = self.answer.clone();
        for layer in &self.layers {
            self.shown = self.shown.as_ref().map(|value| Rc::new((layer.apply)(value)));
        }
    }
}

/// The answers of one kind of query, by key. Keep it in the state of the app,
/// where every component that reads it can reach it.
pub struct Queries<K, T, E> {
    entries: BTreeMap<K, Entry<T, E>>,
    signals: Signals<()>,
    next_change: u64,
    // Fields drop in declaration order: the tasks before the client that
    // the factory captured.
    load: Box<dyn FnMut(&K) -> Task<T, E>>,
}

impl<K: Clone + Ord, T, E> Queries<K, T, E> {
    /// No answers yet. `load` makes the request for a key.
    pub fn new<F>(mut load: impl FnMut(&K) -> F + 'static) -> Self
    where
        F: Future<Output = Result<T, E>> + 'static,
    {
        Queries {
            entries: BTreeMap::new(),
            signals: Signals::new(),
            next_change: 0,
            load: Box::new(move |key| Box::pin(load(key))),
        }
    }

    fn entry(&mut self, key: &K) -> &mut Entry<T, E> {
        let signals = &mut self.signals;
        self.entries.entry(key.clone()).or_insert_with(|| Entry {
            answer: None,
            shown: None,
            error: None,
            task: None,
            stale: true,
            layers: Vec::new(),
            users: BTreeSet::new(),
            signal: signals.create(()),
        })
    }

    /// What to show for `key`, and `reader` is woken when that changes. The
    /// first reader starts the load, so poll after rendering. Read again
    /// after each wake to stay subscribed. The key counts as shown until
    /// `leave` or `unsubscribe`.
    pub fn read(&mut self, key: &K, reader: Reader) -> View<T, E> {
        let entry = self.entry(key);
        entry.users.insert(reader);
        let (signal, start) = (entry.signal, std::mem::take(&mut entry.stale));
        if start {
            let task = (self.load)(key);
            self.entry(key).task = Some(task);
        }
        let _ = self.signals.read(signal, reader);
        self.peek(key).expect("the entry was made above")
    }

    /// What is known for `key`, without subscribing or loading.
    pub fn peek(&self, key: &K) -> Option<View<T, E>> {
        self.entries.get(key).map(|entry| View {
            value: entry.shown.clone(),
            error: entry.error.clone(),
            loading: entry.task.is_some(),
            unconfirmed: entry.layers.iter().any(|layer| !layer.accepted),
        })
    }

    fn wake(&mut self, signal: Signal) {
        self.signals.set(signal, ()).expect("an entry owns its signal");
    }

    /// The answer for `key` is out of date: loads it again when somebody
    /// shows it, and otherwise at the next `read`. The old value stays on
    /// screen meanwhile.
    pub fn invalidate(&mut self, key: &K) {
        let Some(entry) = self.entries.get_mut(key) else { return };
        // Cancel before the replacement can acquire the same resources.
        entry.task = None;
        entry.stale = entry.users.is_empty();
        let (signal, start) = (entry.signal, !entry.stale);
        if start {
            let task = (self.load)(key);
            self.entry(key).task = Some(task);
        }
        self.wake(signal);
    }

    /// Calls `invalidate` for every known key that `which` picks.
    pub fn invalidate_where(&mut self, which: impl Fn(&K) -> bool) {
        let keys: Vec<K> = self.entries.keys().filter(|key| which(key)).cloned().collect();
        for key in &keys {
            self.invalidate(key);
        }
    }

    /// Shows `apply` of the value at once, before the server has agreed.
    /// Start the action that sends it next, and hand its result to `settle`.
    ///
    /// `apply` runs again on every new answer until the change is settled,
    /// and that answer may already contain it. So let it set a value rather
    /// than add to one.
    pub fn change(&mut self, key: &K, apply: impl Fn(&T) -> T + 'static) -> Change<K> {
        let (store, id) = (self.signals.store(), self.next_change);
        self.next_change += 1;
        let entry = self.entry(key);
        entry.layers.push(Layer { id, accepted: false, apply: Box::new(apply) });
        entry.show();
        let signal = entry.signal;
        self.wake(signal);
        Change { store, key: key.clone(), id }
    }

    fn changed(&mut self, change: &Change<K>) -> Option<&mut Entry<T, E>> {
        (change.store == self.signals.store()).then(|| self.entries.get_mut(&change.key))?
    }

    /// The server took the change: it stays on screen, and the key is loaded
    /// again. The next answer replaces it. False when the change belongs to
    /// another `Queries`.
    pub fn accept(&mut self, change: Change<K>) -> bool {
        let Some(entry) = self.changed(&change) else { return false };
        for layer in entry.layers.iter_mut().filter(|layer| layer.id == change.id) {
            layer.accepted = true;
        }
        self.invalidate(&change.key);
        true
    }

    /// The server refused the change, or it was never sent: takes it off the
    /// screen. False when the change belongs to another `Queries`.
    pub fn refuse(&mut self, change: Change<K>) -> bool {
        let Some(entry) = self.changed(&change) else { return false };
        entry.layers.retain(|layer| layer.id != change.id);
        entry.show();
        let signal = entry.signal;
        self.wake(signal);
        true
    }

    /// Accepts or refuses `change` by what `Action::poll` returned for it.
    /// Gives the change back while the action has no result.
    pub fn settle<U, F>(&mut self, change: Change<K>, result: &action::State<U, F>) -> Option<Change<K>> {
        match result {
            action::State::Done(_) => self.accept(change),
            action::State::Failed(_) => self.refuse(change),
            action::State::Idle | action::State::Pending => return Some(change),
        };
        None
    }

    /// Polls every load. Call it after rendering and when the renderer's
    /// waker fires. Returns whether an answer or an error arrived.
    pub fn poll(&mut self, cx: &mut Context<'_>) -> bool {
        let mut arrived = Vec::new();
        for entry in self.entries.values_mut() {
            let Some(task) = &mut entry.task else { continue };
            let Poll::Ready(result) = task.as_mut().poll(cx) else { continue };
            entry.task = None;
            match result {
                Ok(value) => {
                    entry.answer = Some(Rc::new(value));
                    entry.error = None;
                    // An accept starts the load again, so this one began
                    // after every accepted change.
                    entry.layers.retain(|layer| !layer.accepted);
                    entry.show();
                }
                Err(error) => entry.error = Some(Rc::new(error)),
            }
            arrived.push(entry.signal);
        }
        for signal in &arrived {
            self.wake(*signal);
        }
        !arrived.is_empty()
    }

    /// `reader` stops showing `key`. When it was the last one, a load that
    /// is under way is cancelled, and the next reader starts it again.
    pub fn leave(&mut self, key: &K, reader: Reader) {
        let Some(entry) = self.entries.get_mut(key) else { return };
        self.signals.detach(entry.signal, reader);
        if entry.users.remove(&reader) && entry.users.is_empty() && entry.task.take().is_some() {
            entry.stale = true;
        }
    }

    /// `reader` stops showing every key, as when a component goes away.
    pub fn unsubscribe(&mut self, reader: Reader) {
        let keys: Vec<K> = self.entries.keys().cloned().collect();
        for key in &keys {
            self.leave(key, reader);
        }
        self.signals.unsubscribe(reader);
    }

    /// Forgets every answer that nobody shows and no change waits on, and
    /// returns how many. Nothing else ever removes one, so an app with many
    /// keys calls this now and then.
    pub fn forget_unused(&mut self) -> usize {
        let before = self.entries.len();
        let signals = &mut self.signals;
        self.entries.retain(|_, entry| {
            let keep = !entry.users.is_empty() || entry.layers.iter().any(|layer| !layer.accepted);
            if !keep {
                let _ = signals.drop_signal(entry.signal);
            }
            keep
        });
        before - self.entries.len()
    }

    /// The readers woken since the last call, each once.
    pub fn take_woken(&mut self) -> Vec<Reader> {
        self.signals.take_woken()
    }
}
