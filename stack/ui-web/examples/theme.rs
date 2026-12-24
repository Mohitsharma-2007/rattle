//! A page that follows the window's size, dark mode and wish for less motion.
//! The browser test (stack/ui-web/test_theme.py) changes all three while it
//! runs and reads its data-* attributes and computed styles.

use ui::element::{Element, Node};
use ui_state::events::{Control, Event};
use ui_state::observe::Size;
use ui_state::runtime::{App, Outbox};
use ui_state::signals::{Reader, Signal};
use ui_state::window::{ColorScheme, Condition, Query, Window};

const SCHEME: Reader = 1;
const CALM: Reader = 2;
const NARROW: Reader = 3;

struct Theme;

struct State {
    window: Window,
    dark: Signal,
    calm: Signal,
    narrow: Signal,
    /// How often one of the watched queries changed.
    turns: u32,
}

fn first() -> State {
    let mut window = Window::new(Size { width: 0.0, height: 0.0 });
    ui_web::report(&mut window);
    let dark = window.watch(Query::all([Condition::ColorScheme(ColorScheme::Dark)]));
    let calm = window.watch(Query::all([Condition::ReducedMotion(true)]));
    let narrow = window.watch(Query::all([Condition::MaxWidth(400.0)]));
    window.read_query(dark, SCHEME);
    window.read_query(calm, CALM);
    window.read_query(narrow, NARROW);
    State { window, dark, calm, narrow, turns: 0 }
}

impl App for Theme {
    type State = State;
    type Msg = ();

    fn update(_: &mut State, _: (), _: &mut Outbox<()>) {}

    fn on_event(state: &mut State, name: &str, _: Event<'_>, _: &mut Control, _: &mut Outbox<()>) {
        if name == "changed" {
            ui_web::report(&mut state.window);
            let woken = state.window.take_woken();
            if !woken.is_empty() {
                state.turns += 1;
            }
            // A woken reader is no longer subscribed: read all again to stay live.
            state.window.read_query(state.dark, SCHEME);
            state.window.read_query(state.calm, CALM);
            state.window.read_query(state.narrow, NARROW);
        }
    }

    fn view(state: &State) -> Element {
        let now = state.window.environment();
        let dark = now.color_scheme == ColorScheme::Dark;
        let calm = now.reduced_motion;
        let narrow = state.window.peek_query(state.narrow) == Some(true);
        let scheme = if dark { "dark" } else { "light" };
        let motion = if calm { "reduce" } else { "no-preference" };
        let yes = |on: bool| if on { "yes" } else { "no" };
        let style = if dark {
            "color-scheme: dark; background: #111111; color: #eeeeee"
        } else {
            "color-scheme: light; background: #ffffff; color: #000000"
        };
        let size = format!("{}x{}", now.size.width, now.size.height);
        let label = format!(
            "{scheme}, {motion}, {}, {size}, turned {}",
            if narrow { "narrow" } else { "wide" },
            state.turns
        );
        let root = Node::new("main")
            .unwrap()
            .attr("id", "theme")
            .unwrap()
            .attr("data-on-window-change", "changed")
            .unwrap()
            .attr("data-scheme", scheme)
            .unwrap()
            .attr("data-calm", yes(calm))
            .unwrap()
            .attr("data-narrow", yes(narrow))
            .unwrap()
            .attr("data-size", &size)
            .unwrap()
            .attr("data-turns", &state.turns.to_string())
            .unwrap()
            .attr("style", style)
            .unwrap();
        Element::node(root.child(Element::text(&label)).unwrap())
    }

    fn message(_: &str) -> Option<()> {
        None
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_start() -> usize {
    ui_web::start::<Theme>(first())
}
