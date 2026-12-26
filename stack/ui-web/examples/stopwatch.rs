use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use ui::element::{Element, Node};
use ui_state::components::{Scope, Tree};
use ui_state::runtime::{App, Outbox};
use ui_state::timers::Timers;

struct Stopwatch;

struct State {
    timers: Timers,
    tree: RefCell<Tree>,
    running: bool,
    ticks: Rc<Cell<u32>>,
}

/// Counts up while it is on the page.
fn hand((timers, ticks): &(Timers, Rc<Cell<u32>>), cx: &mut Scope) -> Element {
    let ticks = Rc::clone(ticks);
    cx.interval(timers, Duration::from_millis(100), move || ticks.set(ticks.get() + 1));
    Element::text("running")
}

/// The hand, or nothing.
fn face((props, running): &((Timers, Rc<Cell<u32>>), bool), cx: &mut Scope) -> Element {
    if *running { cx.child(None, hand, props.clone()) } else { Element::text("stopped") }
}

fn node(tag: &str, child: Element) -> Element {
    Element::node(Node::new(tag).unwrap().child(child).unwrap())
}

impl App for Stopwatch {
    type State = State;
    type Msg = ();

    fn update(state: &mut State, _: (), _: &mut Outbox<()>) {
        state.running = !state.running;
    }

    fn view(state: &State) -> Element {
        let props = ((state.timers.clone(), Rc::clone(&state.ticks)), state.running);
        let face = state.tree.borrow_mut().render(face, props).view;
        let button = Node::new("button").unwrap().attr("data-on-click", "press").unwrap();
        let button = button.child(Element::text("Start or stop")).unwrap();
        let shown = node("output", Element::text(&state.ticks.get().to_string()));
        let page = Node::new("main").unwrap().child(node("p", face)).unwrap();
        Element::node(page.child(shown).unwrap().child(Element::node(button)).unwrap())
    }

    fn message(name: &str) -> Option<()> {
        (name == "press").then_some(())
    }

    // Without this, no timer ever runs.
    fn timers(state: &State) -> Option<&Timers> {
        Some(&state.timers)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_start() -> usize {
    ui_web::start::<Stopwatch>(State {
        timers: Timers::new(),
        tree: RefCell::new(Tree::new()),
        running: true,
        ticks: Rc::default(),
    })
}
