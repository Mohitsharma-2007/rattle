//! An app with timers in a window that `test.py` opens off the screen: they tick by themselves, stop with the
//! component that started them, and start again. A script in the page watches, and the app prints what it says.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use ui::element::{Element, Node};
use ui_desktop::Config;
use ui_state::components::{Scope, Tree};
use ui_state::events::{Control, Event};
use ui_state::runtime::{App, Outbox};
use ui_state::timers::Timers;

struct Ticks;

struct State {
    timers: Timers,
    tree: RefCell<Tree>,
    running: bool,
    ticks: Rc<Cell<u32>>,
}

/// Counts up while it is in the window.
fn hand((timers, ticks): &(Timers, Rc<Cell<u32>>), cx: &mut Scope) -> Element {
    let ticks = Rc::clone(ticks);
    cx.interval(timers, Duration::from_millis(100), move || ticks.set(ticks.get() + 1));
    Element::text("running")
}

/// The hand, or nothing.
fn face((props, running): &((Timers, Rc<Cell<u32>>), bool), cx: &mut Scope) -> Element {
    if *running { cx.child(None, hand, props.clone()) } else { Element::text("stopped") }
}

fn node(tag: &str, attrs: &[(&str, &str)], children: Vec<Element>) -> Element {
    let start = Node::new(tag).unwrap();
    let node = attrs.iter().fold(start, |node, (name, value)| node.attr(name, value).unwrap());
    Element::node(node.with_children(children).unwrap())
}

impl App for Ticks {
    type State = State;
    type Msg = ();

    fn update(_: &mut State, _: (), _: &mut Outbox<()>) {}

    fn on_event(state: &mut State, name: &str, event: Event<'_>, _: &mut Control, _: &mut Outbox<()>) {
        match (name, event) {
            ("press", _) => state.running = !state.running,
            ("report", Event::Input { value }) => {
                println!("{value}");
                ui_desktop::quit();
            }
            _ => {}
        }
    }

    fn view(state: &State) -> Element {
        let props = ((state.timers.clone(), Rc::clone(&state.ticks)), state.running);
        let face = state.tree.borrow_mut().render(face, props).view;
        node("main", &[], vec![
            node("p", &[], vec![face]),
            node("output", &[], vec![Element::text(&state.ticks.get().to_string())]),
            node("button", &[("data-on-click", "press")], vec![Element::text("Start or stop")]),
            node("input", &[("data-on-input", "report")], vec![]),
        ])
    }

    fn message(_: &str) -> Option<()> {
        None
    }

    fn timers(state: &State) -> Option<&Timers> {
        Some(&state.timers)
    }
}

// The web view slows the page's timers down when the window is not on the screen, so the ticks here are late and
// this counts them without a clock.
const SCRIPT: &str = r#"
const $ = selector => document.querySelector(selector);
const ticks = () => Number($("output").textContent);
async function until(ok, what) {
    const end = performance.now() + 10000;
    while (!ok() && performance.now() < end) await fetch("/missing");
    if (!ok()) throw new Error(what + "; the page shows " + JSON.stringify(document.body.innerText));
}
async function pass(ms) {
    const end = performance.now() + ms;
    while (performance.now() < end) await fetch("/missing");
}
function report(text) {
    $("input").value = text;
    $("input").dispatchEvent(new Event("input", {bubbles: true}));
}
try {
    await until(() => $("output"), "the app is in the page");
    await until(() => ticks() >= 2, "it ticks by itself");
    $("button").click();
    const shown = ticks();
    await pass(1500);
    if ($("p").textContent !== "stopped" || ticks() !== shown) throw new Error("it ticks on after it stopped");
    $("button").click();
    if (ticks() !== shown) throw new Error("the time it was stopped counts as a tick");
    await until(() => ticks() > shown, "it ticks again");
    report("passed");
} catch (error) {
    report(String(error));
}
"#;

fn main() {
    let config = Config::new("Ticks").visible(false).head(&format!("<script type=\"module\">{SCRIPT}</script>"));
    let state =
        || State { timers: Timers::new(), tree: RefCell::new(Tree::new()), running: true, ticks: Rc::default() };
    ui_desktop::run::<Ticks>(&config, state).unwrap();
}
