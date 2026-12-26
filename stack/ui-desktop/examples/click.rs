//! The window that `click.py` clicks in on Windows. The page says where its button is and what each click did to it,
//! and the app prints that. `isTrusted` tells a click of the mouse from one that a script made.
//!
//! Before that the app sends its page a message, which has to arrive whole and must not pass for the user's doing: then
//! a page could open the browser by itself. The page also tries to leave for the site that the program is
//! given, which must not even hear of it. Each click also has the app bring its window to the front, which must
//! not change the size.

use ui::element::{Element, Node};
use ui_desktop::{Config, WindowEvent};
use ui_state::events::{Control, Event};
use ui_state::runtime::{App, Outbox};

struct Click;

#[derive(Default)]
struct State {
    clicks: u32,
    told: String,
}

/// What code in quotes could trip over.
const WORDS: &str = "\"quotes\" \\ ${it} \r\n\u{2028}\u{1} é 日本 🦊";

impl App for Click {
    type State = State;
    type Msg = ();

    fn update(_: &mut State, _: (), _: &mut Outbox<()>) {}

    fn on_event(state: &mut State, name: &str, event: Event<'_>, _: &mut Control, _: &mut Outbox<()>) {
        match (name, event) {
            ("add", _) => {
                state.clicks += 1;
                ui_desktop::this().unwrap().focus();
            }
            ("report", Event::Input { value: "tell me" }) => ui_desktop::this().unwrap().send(WORDS),
            ("told", event) => match WindowEvent::read(&event) {
                Some(WindowEvent::Message { text, .. }) if text == WORDS => state.told = "whole".to_owned(),
                other => state.told = format!("{other:?}"),
            },
            ("report", Event::Input { value }) => println!("{value}"),
            _ => {}
        }
    }

    fn view(state: &State) -> Element {
        let button = Node::new("button").unwrap().attr("data-on-click", "add").unwrap();
        let button = button.child(Element::text(&format!("Clicked {} times", state.clicks))).unwrap();
        let report = Node::new("input").unwrap().attr("data-on-input", "report").unwrap().attr("hidden", "").unwrap();
        let told = Node::new("output").unwrap().child(Element::text(&state.told)).unwrap();
        let main = Node::new("main").unwrap().attr("data-on-window-message", "told").unwrap();
        let main = [button, report, told].into_iter().fold(main, |main, node| main.child(Element::node(node)).unwrap());
        Element::node(main)
    }

    fn message(_: &str) -> Option<()> {
        None
    }
}

const SCRIPT: &str = r#"
const button = () => document.querySelector("button");
function say(text) {
    const report = document.querySelector("input");
    report.value = text;
    report.dispatchEvent(new Event("input", {bubbles: true}));
}
while (!button()) await fetch("/missing");
location.href = SITE;
addEventListener("click", event => {
    const who = event.isTrusted ? "mouse: " : "script: ";
    setTimeout(() => say(who + button().textContent));
});
say("tell me");
const told = () => document.querySelector("output").textContent;
while (!told()) await fetch("/missing");
say(`message: ${told()}, the user ${navigator.userActivation.hasBeenActive ? "did it" : "did nothing yet"}`);
const {x, y, width, height} = button().getBoundingClientRect();
// In pixels of the screen, from the top left of the page.
say([x + width / 2, y + height / 2].map(at => Math.round(at * devicePixelRatio)).join(" "));
"#;

fn main() -> Result<(), ui_desktop::Error> {
    let site = std::env::args().nth(1).unwrap_or_default();
    let head = format!("<script type=\"module\">const SITE = {site:?};{SCRIPT}</script>");
    let window = Config::new("Click").size(420.0, 240.0).head(&head);
    ui_desktop::run::<Click>(&window, State::default)?;
    println!("closed");
    Ok(())
}
