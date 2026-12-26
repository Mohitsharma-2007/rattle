//! An app that is laid out by its window's size and the user's preferences. `test.py` runs it with `--check`:
//! it resizes its own window, turns it from light to dark or back, prints what it shows each time, and quits.

use ui::element::{Element, Node};
use ui_desktop::Config;
use ui_state::events::{Control, Event};
use ui_state::observe::Size;
use ui_state::runtime::{App, Outbox};
use ui_state::signals::{Reader, Signal};
use ui_state::window::{ColorScheme, Condition, Query, Window};

/// Whoever reads the query below.
const LAYOUT: Reader = 1;

struct Panes;

struct State {
    window: Window,
    narrow: Signal,
    /// How often the layout changed.
    turns: u32,
    check: bool,
    /// How many texts the check has printed.
    printed: u32,
}

fn first(check: bool) -> State {
    let mut window = Window::new(Size { width: 0.0, height: 0.0 });
    ui_desktop::report(&mut window);
    let narrow = window.watch(Query::all([Condition::MaxWidth(500.0)]));
    window.read_query(narrow, LAYOUT);
    State { window, narrow, turns: 0, check, printed: 0 }
}

fn shown(state: &State) -> String {
    let now = state.window.environment();
    let layout = if state.window.peek_query(state.narrow) == Some(true) { "narrow" } else { "wide" };
    let scheme = if now.color_scheme == ColorScheme::Dark { "dark" } else { "light" };
    let motion = if now.reduced_motion { "still" } else { "moving" };
    format!("{} by {}, {layout}, turned {}, {scheme}, {motion}", now.size.width, now.size.height, state.turns)
}

impl App for Panes {
    type State = State;
    type Msg = ();

    fn update(_: &mut State, _: (), _: &mut Outbox<()>) {}

    fn on_event(state: &mut State, name: &str, event: Event<'_>, _: &mut Control, _: &mut Outbox<()>) {
        match (name, event) {
            ("changed", _) => {
                ui_desktop::report(&mut state.window);
                if state.window.take_woken().contains(&LAYOUT) {
                    state.turns += 1;
                    state.window.read_query(state.narrow, LAYOUT);
                }
            }
            // The check's page says which text it shows, then what to do next.
            ("next", Event::Input { value }) if state.check => {
                println!("{value}");
                state.printed += 1;
                let other = match state.window.environment().color_scheme {
                    ColorScheme::Light => ColorScheme::Dark,
                    ColorScheme::Dark => ColorScheme::Light,
                };
                match state.printed {
                    1 => ui_desktop::this().unwrap().set_size(560.0, 400.0),
                    2 => ui_desktop::this().unwrap().set_size(320.0, 400.0),
                    3 => ui_desktop::this().unwrap().set_color_scheme(Some(other)),
                    _ => ui_desktop::quit(),
                }
            }
            _ => {}
        }
    }

    fn view(state: &State) -> Element {
        let text = Node::new("output").unwrap().child(Element::text(&shown(state))).unwrap();
        let next = Node::new("input").unwrap().attr("id", "next").unwrap().attr("data-on-input", "next").unwrap();
        let next = if state.check { next } else { next.attr("hidden", "").unwrap() };
        let root = Node::new("main").unwrap().attr("data-on-window-change", "changed").unwrap();
        Element::node(root.child(Element::node(text)).unwrap().child(Element::node(next)).unwrap())
    }

    fn message(_: &str) -> Option<()> {
        None
    }
}

/// Reports each new text of the page to the app.
const CHECK: &str = r#"
let last = "";
setInterval(() => {
    const text = document.querySelector("output")?.textContent ?? "";
    if (text === last) return;
    last = text;
    const next = document.getElementById("next");
    next.value = text;
    next.dispatchEvent(new Event("input", {bubbles: true}));
}, 10);
"#;

fn main() -> Result<(), ui_desktop::Error> {
    let check = std::env::args().any(|word| word == "--check");
    let mut config = Config::new("Panes").size(640.0, 480.0).head("<style>:root { color-scheme: light dark }</style>");
    if check {
        // On Windows, a page that nobody can see is not told of a change.
        config = config.visible(cfg!(windows)).head(&format!("<script type=\"module\">{CHECK}</script>"));
    }
    assert_eq!(ui_desktop::environment(), None);
    ui_desktop::run::<Panes>(&config, move || first(check))?;
    assert_eq!(ui_desktop::environment(), None);
    Ok(())
}
