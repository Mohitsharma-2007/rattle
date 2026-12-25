use crate::components::{Scope, Tree};
use crate::props::Callback;
use crate::runtime::{App, Outbox, Runtime};
use crate::timers::{Timer, Timers};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use ui::element::{Element, Node};

type Log = Rc<RefCell<Vec<&'static str>>>;

fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

fn tag(name: &str, children: Vec<Element>) -> Element {
    Element::node(Node::new(name).unwrap().with_children(children).unwrap())
}

/// One component with one timer that logs `says`.
#[derive(Clone, PartialEq)]
struct Row {
    timers: Timers,
    log: Log,
    key: &'static str,
    says: &'static str,
    wait: Duration,
}

impl Row {
    fn new(timers: &Timers, log: &Log, key: &'static str, wait: Duration) -> Row {
        Row { timers: timers.clone(), log: Rc::clone(log), key, says: key, wait }
    }
}

fn ticker(props: &Row, cx: &mut Scope) -> Element {
    let (log, says) = (Rc::clone(&props.log), props.says);
    cx.interval(&props.timers, props.wait, move || log.borrow_mut().push(says));
    tag("li", vec![Element::text(props.says)])
}

fn notice(props: &Row, cx: &mut Scope) -> Element {
    let (log, says) = (Rc::clone(&props.log), props.says);
    cx.timeout(&props.timers, props.wait, move || log.borrow_mut().push(says));
    tag("li", vec![Element::text(props.says)])
}

fn tickers(rows: &Vec<Row>, cx: &mut Scope) -> Element {
    let rows = rows.iter().map(|row| cx.child(Some(row.key), ticker, row.clone())).collect();
    tag("ul", rows)
}

/// Shows a notice inside a section, or nothing.
fn page(shown: &Option<Row>, cx: &mut Scope) -> Element {
    fn section(row: &Row, cx: &mut Scope) -> Element {
        let inner = cx.child(None, notice, row.clone());
        let list = cx.child(None, tickers, vec![row.clone()]);
        tag("section", vec![inner, list])
    }
    let shown = shown.iter().map(|row| cx.child(None, section, row.clone())).collect();
    tag("main", shown)
}

#[test]
fn an_interval_ticks_while_mounted() {
    let (timers, log) = (Timers::new(), Log::default());
    let mut tree = Tree::new();
    // The renderer's clock need not start at zero.
    timers.advance(ms(1000));
    tree.render(tickers, vec![Row::new(&timers, &log, "a", ms(100))]);
    assert_eq!(timers.next_deadline(), Some(ms(1100)));
    assert_eq!(timers.advance(ms(1099)), 0);
    assert_eq!(timers.advance(ms(1100)), 1);
    assert_eq!(timers.advance(ms(1100)), 0, "one tick per deadline");
    assert_eq!(timers.advance(ms(1200)), 1);
    assert_eq!(*log.borrow(), ["a", "a"]);
}

#[test]
fn removing_a_parent_cancels_its_descendants_timers_and_releases_their_bodies() {
    let (timers, log) = (Timers::new(), Log::default());
    let mut tree = Tree::new();
    tree.render(page, Some(Row::new(&timers, &log, "a", ms(100))));
    assert!(Rc::strong_count(&log) > 1);

    tree.render(page, None);
    assert_eq!(timers.next_deadline(), None);
    assert_eq!(Rc::strong_count(&log), 1, "no body is kept after unmount");
    assert_eq!(timers.advance(ms(500)), 0);

    // Dropping the whole tree unmounts everything too.
    tree.render(page, Some(Row::new(&timers, &log, "a", ms(100))));
    drop(tree);
    assert_eq!(timers.advance(ms(1000)), 0);
    assert_eq!(Rc::strong_count(&log), 1);
    assert!(log.borrow().is_empty());
}

#[test]
fn a_rerender_and_a_reorder_keep_the_beat_and_tick_with_the_latest_props() {
    let (timers, log) = (Timers::new(), Log::default());
    let a = Row::new(&timers, &log, "a", ms(100));
    let b = Row::new(&timers, &log, "b", ms(100));
    let mut tree = Tree::new();
    tree.render(tickers, vec![a.clone(), b.clone()]);

    timers.advance(ms(60));
    tree.render(tickers, vec![b.clone(), Row { says: "new a", ..a }]);
    assert_eq!(timers.next_deadline(), Some(ms(100)));
    assert_eq!(timers.advance(ms(100)), 2);
    assert_eq!(*log.borrow(), ["new a", "b"]);

    // Removing one row leaves its sibling's timer alone.
    tree.render(tickers, vec![b]);
    assert_eq!(timers.advance(ms(200)), 1);
    assert_eq!(*log.borrow(), ["new a", "b", "b"]);
}

#[test]
fn a_different_period_or_clock_starts_the_interval_over() {
    let (timers, log) = (Timers::new(), Log::default());
    let row = Row::new(&timers, &log, "a", ms(100));
    let mut tree = Tree::new();
    tree.render(tickers, vec![row.clone()]);
    timers.advance(ms(60));
    let faster = Row { wait: ms(50), ..row };
    tree.render(tickers, vec![faster.clone()]);
    assert_eq!(timers.advance(ms(100)), 0, "the old deadline is gone");
    assert_eq!(timers.advance(ms(110)), 1);

    let other = Timers::new();
    tree.render(tickers, vec![Row { timers: other.clone(), ..faster }]);
    assert_eq!(timers.next_deadline(), None);
    assert_eq!(other.advance(ms(50)), 1);
}

#[test]
fn a_late_interval_runs_once_skips_missed_ticks_and_keeps_its_beat() {
    let (timers, log) = (Timers::new(), Log::default());
    let mut tree = Tree::new();
    tree.render(tickers, vec![Row::new(&timers, &log, "a", ms(100))]);
    assert_eq!(timers.advance(ms(350)), 1);
    assert_eq!(timers.next_deadline(), Some(ms(400)));
    assert_eq!(timers.advance(ms(400)), 1);
    assert_eq!(timers.next_deadline(), Some(ms(500)));

    // Time never goes back.
    assert_eq!(timers.advance(ms(10)), 0);
    assert_eq!(timers.now(), ms(400));
    assert_eq!(timers.next_deadline(), Some(ms(500)));
}

#[test]
fn a_timeout_runs_once_and_a_different_delay_starts_it_over() {
    let (timers, log) = (Timers::new(), Log::default());
    let row = Row::new(&timers, &log, "first", ms(100));
    let mut tree = Tree::new();
    tree.render(notice, row.clone());
    timers.advance(ms(50));
    tree.render(notice, Row { says: "second", ..row.clone() });
    assert_eq!(timers.advance(ms(100)), 1);
    tree.render(notice, Row { says: "third", ..row.clone() });
    assert_eq!(timers.next_deadline(), None);
    assert_eq!(timers.advance(ms(1000)), 0);
    assert_eq!(*log.borrow(), ["second"]);

    tree.render(notice, Row { says: "again", wait: ms(30), ..row });
    assert_eq!(timers.next_deadline(), Some(ms(1030)));
    assert_eq!(timers.advance(ms(1030)), 1);
    assert_eq!(*log.borrow(), ["second", "again"]);
}

#[test]
fn a_timeout_that_ran_releases_its_body_and_keeps_no_later_one() {
    let (timers, log) = (Timers::new(), Log::default());
    let mut tree = Tree::new();
    tree.render(notice, Row::new(&timers, &log, "a", ms(100)));
    tree.render(notice, Row { says: "b", ..Row::new(&timers, &log, "a", ms(100)) });
    assert_eq!(Rc::strong_count(&log), 3, "the test, the props and the latest body");

    assert_eq!(timers.advance(ms(100)), 1);
    assert_eq!(Rc::strong_count(&log), 2, "the body is released at once");
    tree.render(notice, Row { says: "c", ..Row::new(&timers, &log, "a", ms(100)) });
    assert_eq!(Rc::strong_count(&log), 2, "a later body is not kept");
    assert_eq!(timers.next_deadline(), None);
    assert_eq!(*log.borrow(), ["b"]);
}

#[test]
fn a_timeout_that_rerenders_its_own_component_keeps_no_body() {
    #[derive(Clone, PartialEq)]
    struct Actor {
        timers: Timers,
        held: Rc<()>,
        act: Callback<()>,
    }
    fn actor(props: &Actor, cx: &mut Scope) -> Element {
        let (held, act) = (Rc::clone(&props.held), props.act.clone());
        cx.timeout(&props.timers, ms(10), move || {
            let _held = &held;
            act.call(());
        });
        tag("i", vec![])
    }

    let (timers, held) = (Timers::new(), Rc::new(()));
    let tree = Rc::new(RefCell::new(Tree::new()));
    let later = Actor { timers: timers.clone(), held: Rc::clone(&held), act: Callback::new(|()| {}) };
    let (shown, next) = (Rc::clone(&tree), later.clone());
    let act = Callback::new(move |()| {
        shown.borrow_mut().render(actor, next.clone());
    });
    tree.borrow_mut().render(actor, Actor { act, ..later });

    assert_eq!(timers.advance(ms(10)), 1);
    assert_eq!(timers.next_deadline(), None, "it is not started again");
    assert_eq!(Rc::strong_count(&held), 2, "the test and the latest props");
}

#[test]
fn a_zero_wait_runs_once_per_advance_and_never_during_a_render() {
    let (timers, log) = (Timers::new(), Log::default());
    let mut tree = Tree::new();
    tree.render(page, Some(Row::new(&timers, &log, "a", Duration::ZERO)));
    assert!(log.borrow().is_empty());
    assert_eq!(timers.next_deadline(), Some(Duration::ZERO));
    assert_eq!(timers.advance(Duration::ZERO), 2, "the timeout and the interval");
    assert_eq!(timers.advance(Duration::ZERO), 1, "the interval alone");
    assert_eq!(timers.advance(ms(5)), 1);
    assert_eq!(timers.next_deadline(), Some(ms(5)));
}

#[test]
fn a_deadline_past_the_largest_duration_never_comes() {
    let timers = Timers::new();
    let ran = Rc::new(Cell::new(0));
    let count = Rc::clone(&ran);
    // Its first tick is the last moment there is; the second would overflow.
    let _interval = timers.interval(Duration::MAX, move || count.set(count.get() + 1));
    assert_eq!(timers.next_deadline(), Some(Duration::MAX));
    timers.advance(ms(1));
    let _timeout = timers.timeout(Duration::MAX, || panic!("due after the end of time"));
    assert_eq!(timers.advance(Duration::MAX), 1);
    assert_eq!(timers.next_deadline(), None);
    assert_eq!(timers.advance(Duration::MAX), 0);
    assert_eq!(ran.get(), 1);
}

#[test]
fn a_body_can_unmount_a_timer_that_is_due_and_start_one_for_later() {
    let (timers, log) = (Timers::new(), Log::default());
    let tree = Rc::new(RefCell::new(Tree::new()));
    let started: Rc<RefCell<Option<Timer>>> = Rc::default();
    let (shown, slot, clock) = (Rc::clone(&tree), Rc::clone(&started), timers.clone());
    let _first = timers.timeout(ms(100), move || {
        shown.borrow_mut().render(tickers, Vec::new());
        *slot.borrow_mut() = Some(clock.timeout(Duration::ZERO, || {}));
    });
    tree.borrow_mut().render(tickers, vec![Row::new(&timers, &log, "a", ms(100))]);

    assert_eq!(timers.advance(ms(100)), 1, "the row was due but is gone");
    assert!(log.borrow().is_empty());
    assert_eq!(timers.advance(ms(100)), 1, "the new timer waited for this call");
    assert_eq!(timers.next_deadline(), None);
}

#[test]
fn an_interval_can_cancel_itself() {
    let timers = Timers::new();
    let own: Rc<RefCell<Option<Timer>>> = Rc::default();
    let slot = Rc::clone(&own);
    *own.borrow_mut() = Some(timers.interval(ms(10), move || drop(slot.take())));
    assert_eq!(timers.advance(ms(10)), 1);
    assert_eq!(timers.advance(ms(20)), 0);
    assert_eq!(Rc::strong_count(&own), 1, "its body is released");
}

/// Shows how often its interval of 100 ms ticked, and `m` starts a timeout of 100 ms.
struct Counted;

struct Counts {
    timers: Timers,
    ticks: Rc<Cell<u32>>,
    views: Cell<u32>,
    running: Vec<Timer>,
}

impl App for Counted {
    type State = Counts;
    type Msg = bool;

    fn update(state: &mut Counts, start: bool, _: &mut Outbox<bool>) {
        let ticks = Rc::clone(&state.ticks);
        state.running.clear();
        if start {
            state.running.push(state.timers.timeout(ms(100), move || ticks.set(ticks.get() + 1)));
        }
    }

    fn view(state: &Counts) -> Element {
        state.views.set(state.views.get() + 1);
        Element::text(&state.ticks.get().to_string())
    }

    fn message(_: &str) -> Option<bool> {
        None
    }

    fn timers(state: &Counts) -> Option<&Timers> {
        Some(&state.timers)
    }
}

#[test]
fn a_runtime_runs_the_timers_its_app_names_and_says_when_to_come_back() {
    let state = Counts { timers: Timers::new(), ticks: Rc::default(), views: Cell::new(0), running: Vec::new() };
    let mut app = Runtime::<Counted>::new(state);
    assert_eq!(app.wait(), None);
    // A timer that an event starts counts from the event, not from the last tick.
    app.set_now(ms(5000));
    assert!(app.dispatch(true).unwrap().is_empty());
    assert_eq!(app.wait(), Some(ms(100)));
    // An event tells the time and runs nothing, even what is due.
    app.set_now(ms(5100));
    assert_eq!((app.state().ticks.get(), app.wait()), (0, Some(ms(0))));
    assert_eq!(app.tick(ms(5100)).unwrap().len(), 1);
    assert_eq!(app.shown(), &Element::text("1"));
    // The view is made again only when a timer ran.
    let views = app.state().views.get();
    assert!(app.tick(ms(9000)).unwrap().is_empty());
    assert_eq!((app.state().views.get(), app.wait()), (views, None));
    app.dispatch(true).unwrap();
    app.dispatch(false).unwrap();
    assert_eq!(app.wait(), None);
}
