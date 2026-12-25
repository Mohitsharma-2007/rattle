use super::{dispatch, frame};
use crate::clock::whole_ms;
use crate::{ANSWER, TICK, contents, start, ui_clock, ui_stop};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
use ui::element::{Element, Node};
use ui_state::runtime::{App, Outbox};
use ui_state::timers::{Timer, Timers};

/// Shows its ticks. A click starts an interval of 100 ms, or stops it.
struct Clock;

#[derive(Default)]
struct State {
    timers: Timers,
    ticks: Rc<Cell<u32>>,
    running: Option<Timer>,
}

impl State {
    fn press(&mut self) {
        let ticks = Rc::clone(&self.ticks);
        let start = || self.timers.interval(Duration::from_millis(100), move || ticks.set(ticks.get() + 1));
        self.running = if self.running.is_none() { Some(start()) } else { None };
    }
}

impl App for Clock {
    type State = State;
    type Msg = ();

    fn update(state: &mut State, _: (), _: &mut Outbox<()>) {
        state.press();
    }

    fn view(state: &State) -> Element {
        let button = Node::new("button").unwrap().attr("data-on-click", "press").unwrap();
        Element::node(button.child(Element::text(&state.ticks.get().to_string())).unwrap())
    }

    fn message(_: &str) -> Option<()> {
        Some(())
    }

    fn timers(state: &State) -> Option<&Timers> {
        Some(&state.timers)
    }
}

fn answer(ms: f64, input: &[u8]) -> String {
    ui_clock(ms);
    assert!(dispatch(input) > 0);
    String::from_utf8(contents()).unwrap()
}

#[test]
fn each_answer_says_when_the_next_timer_is_due_until_there_is_none() {
    let (tick, click) = (frame(&[TICK, 0, 0, 0], &[]), frame(&[0, 0, 6, 7], &[]));
    ui_clock(60_000.0);
    start::<Clock>(State::default());
    assert_eq!(answer(60_000.0, &tick), "[false,false,[]]");
    // The first tick is a whole period after the click, however long the app was idle.
    assert_eq!(answer(70_000.0, &click), "[false,false,[],[],[],100]");
    assert_eq!(answer(70_099.5, &tick), "[false,false,[],[],[],1]");
    assert_eq!(answer(70_100.0, &tick), r#"[false,false,[["text",[0],"1"]],[],[],100]"#);
    // Once, null tells the host to stop waiting.
    assert_eq!(answer(70_150.0, &click), "[false,false,[],[],[],null]");
    assert_eq!(answer(70_300.0, &tick), "[false,false,[]]");
    ui_stop();
}

#[test]
fn a_page_reply_keeps_the_timer_deadline_without_running_the_timer() {
    ui_clock(0.0);
    start::<Clock>(State::default());
    let click = frame(&[0, 0, 6, 7], &[]);
    assert_eq!(answer(0.0, &click), "[false,false,[],[],[],100]");
    // A late reply can arrive even after its handler has gone away.
    assert_eq!(answer(40.0, &frame(&[ANSWER, 1], b"null")), "[false,false,[],[],[],60]");
    assert_eq!(answer(100.0, &frame(&[ANSWER, 2], b"null")), "[false,false,[],[],[],0]");
    let tick = frame(&[TICK, 0, 0, 0], &[]);
    assert_eq!(answer(100.0, &tick), r#"[false,false,[["text",[0],"1"]],[],[],100]"#);
    ui_stop();
}

#[test]
fn a_timer_in_the_first_state_counts_from_the_start_of_the_app() {
    // The page was open for a minute, and the timers for a second.
    let mut state = State::default();
    state.timers.set_now(Duration::from_secs(1));
    state.press();
    ui_clock(60_000.0);
    start::<Clock>(state);
    let tick = frame(&[TICK, 0, 0, 0], &[]);
    assert_eq!(answer(60_000.0, &tick), "[false,false,[],[],[],100]");
    assert_eq!(answer(60_100.0, &tick), r#"[false,false,[["text",[0],"1"]],[],[],100]"#);
    ui_stop();
}

#[test]
fn a_malformed_tick_is_refused() {
    start::<Clock>(State::default());
    assert_eq!(dispatch(&frame(&[TICK, 1, 0, 0, 0], &[])), 0);
    assert_eq!(dispatch(&frame(&[TICK, 0, 0, 0], &[0])), 0);
    ui_stop();
}

#[test]
fn a_wait_is_whole_milliseconds_never_early_and_fits_the_hosts_timer() {
    assert_eq!(whole_ms(Duration::ZERO), 0);
    assert_eq!(whole_ms(Duration::from_nanos(1)), 1);
    assert_eq!(whole_ms(Duration::from_micros(2_000_001)), 2001);
    assert_eq!(whole_ms(Duration::MAX), 2_147_483_647);
    // What is no time leaves the last one in place.
    for wrong in [f64::NAN, -1.0, f64::INFINITY] {
        ui_clock(250.0);
        ui_clock(wrong);
        assert_eq!(crate::clock::now(), Duration::from_millis(250));
    }
}
