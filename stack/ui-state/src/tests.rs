//! The properties the module docs claim, checked here until they are
//! contracts: signals against a plain model over generated runs, and the
//! runtime on small apps.

mod action;
mod after_suspense;
mod boundary;
mod components;
mod context;
mod coroutine;
mod devtools;
mod effects;
mod event_data;
mod events;
mod files;
mod forms;
mod globals;
mod i18n;
mod keyed;
mod layouts;
mod lifecycle;
mod gestures;
mod links;
// Left out of a build with Rattle, which refuses the type `Mapped<User, str>`: `str` has no size. `panic` is
// "abort" there, and "unwind" with rustc.
#[cfg(panic = "unwind")]
mod mapped;
mod motion;
mod mounted;
mod observe;
mod memos;
mod props;
mod query;
mod render_writes;
mod resource;
mod root_context;
mod router;
mod shortcuts;
mod sorted;
mod selector;
mod stores;
mod styling;
mod suspense;
mod testing;
mod timers;
mod transfer;
mod window;

use crate::runtime::{App, Outbox, Runaway, Runtime, MAX_MESSAGES};
use crate::signals::{Dropped, Reader, Signal, Signals};
use ui::diff::apply;
use ui::element::{Element, Node};

/// A small deterministic generator, so a failure reproduces from its seed.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

/// The model: for each signal ever made, its value if live, and its readers.
struct Model {
    values: Vec<Option<u32>>,
    readers: Vec<Vec<Reader>>,
    woken: Vec<Reader>,
}

#[test]
fn signals_wake_exactly_their_readers_in_order() {
    for seed in 1..400u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut signals = Signals::new();
        let mut handles: Vec<Signal> = Vec::new();
        let mut model = Model { values: Vec::new(), readers: Vec::new(), woken: Vec::new() };
        for _ in 0..200 {
            let pick = |rng: &mut Rng, n: usize| rng.below(n as u64) as usize;
            match rng.below(6) {
                0 => {
                    let v = rng.below(100) as u32;
                    handles.push(signals.create(v));
                    model.values.push(Some(v));
                    model.readers.push(Vec::new());
                }
                _ if handles.is_empty() => {}
                1 => {
                    let k = pick(&mut rng, handles.len());
                    let who = rng.below(5) as Reader;
                    assert_eq!(signals.read(handles[k], who).copied(), model.values[k], "seed {seed}");
                    if model.values[k].is_some() && !model.readers[k].contains(&who) {
                        model.readers[k].push(who);
                    }
                }
                2 | 3 => {
                    let k = pick(&mut rng, handles.len());
                    let v = rng.below(100) as u32;
                    let got = signals.set(handles[k], v);
                    match model.values[k] {
                        Some(_) => {
                            assert_eq!(got, Ok(()));
                            model.values[k] = Some(v);
                            for r in std::mem::take(&mut model.readers[k]) {
                                if !model.woken.contains(&r) {
                                    model.woken.push(r);
                                }
                            }
                        }
                        None => assert_eq!(got, Err(Dropped(handles[k]))),
                    }
                }
                4 => {
                    let k = pick(&mut rng, handles.len());
                    assert_eq!(signals.drop_signal(handles[k]).ok(), model.values[k]);
                    model.values[k] = None;
                    model.readers[k].clear();
                }
                _ => assert_eq!(signals.take_woken(), std::mem::take(&mut model.woken), "seed {seed}"),
            }
            for (k, &h) in handles.iter().enumerate() {
                assert_eq!(signals.peek(h).copied(), model.values[k], "seed {seed}");
            }
        }
    }
}

#[test]
fn a_dropped_handle_never_reads_the_value_that_reused_its_slot() {
    let mut signals = Signals::new();
    let old = signals.create("old");
    signals.drop_signal(old).unwrap();
    let new = signals.create("new");
    assert_eq!(signals.peek(old), None);
    assert_eq!(signals.set(old, "x"), Err(Dropped(old)));
    assert_eq!(signals.peek(new), Some(&"new"));
}

#[test]
fn a_foreign_handle_cannot_mutate_or_drop_the_same_slot() {
    let mut first = Signals::new();
    let mut second = Signals::new();
    let a = first.create("one");
    let b = second.create("two");
    assert_eq!(first.set(b, "x"), Err(Dropped(b)));
    assert_eq!(second.drop_signal(a), Err(Dropped(a)));
    assert_eq!(first.peek(a), Some(&"one"));
    assert_eq!(second.peek(b), Some(&"two"));
}

#[test]
fn update_applies_a_pure_function_and_unsubscribe_forgets_a_reader() {
    let mut signals = Signals::new();
    let s = signals.create(1u32);
    signals.read(s, 7);
    signals.read(s, 8);
    signals.unsubscribe(7);
    signals.update(s, |n| n + 41).unwrap();
    assert_eq!(signals.peek(s), Some(&42));
    assert_eq!(signals.take_woken(), vec![8]);
    assert_eq!(signals.take_woken(), Vec::<Reader>::new());
}

#[test]
fn signals_can_be_shared_between_threads() {
    use std::sync::{Arc, Mutex};
    use std::thread;

    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Signals<u32>>();

    let mut signals = Signals::new();
    let first = signals.create(0u32);
    let second = signals.create(10u32);
    let signals = Arc::new(Mutex::new(signals));
    let cases = [(first, 0u32, 1u32, 7usize), (second, 10u32, 20u32, 8usize)];
    let mut threads = Vec::new();
    for (signal, initial, value, reader) in cases {
        let signals = Arc::clone(&signals);
        threads.push(thread::spawn(move || {
            let mut signals = signals.lock().unwrap();
            assert_eq!(signals.read(signal, reader).copied(), Some(initial));
            signals.set(signal, value).unwrap();
        }));
    }
    for thread in threads {
        thread.join().unwrap();
    }

    let mut signals = signals.lock().unwrap();
    assert_eq!(signals.peek(first).copied(), Some(1));
    assert_eq!(signals.peek(second).copied(), Some(20));
    let mut woken = signals.take_woken();
    woken.sort_unstable();
    assert_eq!(woken, vec![7, 8]);
}

/// A counter whose `add` also logs, through a follow-up message.
struct Counter;

enum CounterMsg {
    Add(u32),
    Log(&'static str),
    Echo,
}

struct CounterState {
    n: u32,
    log: Vec<&'static str>,
}

impl App for Counter {
    type State = CounterState;
    type Msg = CounterMsg;

    fn update(state: &mut CounterState, msg: CounterMsg, send: &mut Outbox<CounterMsg>) {
        match msg {
            CounterMsg::Add(by) => {
                state.n += by;
                send.send(CounterMsg::Log("first"));
                send.send(CounterMsg::Log("second"));
            }
            CounterMsg::Log(line) => state.log.push(line),
            CounterMsg::Echo => send.send(CounterMsg::Echo),
        }
    }

    fn view(state: &CounterState) -> Element {
        let mut list = Node::new("ul").unwrap().key("log");
        for line in &state.log {
            list = list.child(Element::node(Node::new("li").unwrap().child(Element::text(line)).unwrap())).unwrap();
        }
        let button = Node::new("button").unwrap().attr("data-on-click", "add").unwrap();
        let root = Node::new("div").unwrap();
        let root = root.child(Element::text(&state.n.to_string())).unwrap();
        let root = root.child(Element::node(button.child(Element::text("+1")).unwrap())).unwrap();
        Element::node(root.child(Element::node(list)).unwrap())
    }

    fn message(name: &str) -> Option<CounterMsg> {
        match name {
            "add" => Some(CounterMsg::Add(1)),
            "echo" => Some(CounterMsg::Echo),
            _ => None,
        }
    }
}

#[test]
fn patches_turn_what_was_shown_into_the_new_view() {
    let mut app: Runtime<Counter> = Runtime::new(CounterState { n: 0, log: Vec::new() });
    let mut screen = app.shown().clone();
    for _ in 0..5 {
        let patches = app.event("add").unwrap().unwrap();
        assert!(!patches.is_empty());
        apply(&mut screen, &patches).unwrap();
        assert_eq!(&screen, app.shown());
        assert_eq!(screen, Counter::view(app.state()));
    }
    assert_eq!(app.state().n, 5);
}

#[test]
fn follow_up_messages_run_first_in_first_out() {
    let mut app: Runtime<Counter> = Runtime::new(CounterState { n: 0, log: Vec::new() });
    app.dispatch(CounterMsg::Add(2)).unwrap();
    app.dispatch(CounterMsg::Log("third")).unwrap();
    assert_eq!(app.state().log, ["first", "second", "third"]);
}

#[test]
fn an_unknown_event_changes_nothing() {
    let mut app: Runtime<Counter> = Runtime::new(CounterState { n: 3, log: Vec::new() });
    let before = app.shown().clone();
    assert!(app.event("nope").is_none());
    assert_eq!(app.shown(), &before);
    assert_eq!(app.state().n, 3);
}

#[test]
fn a_run_that_never_settles_stops_and_shows_nothing_new() {
    let mut app: Runtime<Counter> = Runtime::new(CounterState { n: 0, log: Vec::new() });
    let before = app.shown().clone();
    assert_eq!(app.event("echo"), Some(Err(Runaway)));
    assert_eq!(app.shown(), &before);
    const { assert!(MAX_MESSAGES > 0) };
}
