// Work that takes seconds, in a browser worker: the page stays responsive.
// The browser test (stack/ui-web/test_work.py) reads the text of #answer.

use ui::element::{Element, Node};
use ui_state::events::{Control, Event};
use ui_state::runtime::{App, Outbox};
use ui_web::workers::{self, Outcome};

struct Heavy;

/// A number that takes `rounds` steps to find.
fn scramble(rounds: &str) -> String {
    let rounds: u32 = rounds.parse().expect("the number of rounds");
    let mut state = 0x9E37_79B9_u32;
    for _ in 0..rounds {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
    }
    format!("{rounds} rounds gave {state}")
}

impl App for Heavy {
    /// The rounds asked for, and the last answer.
    type State = (String, String);
    type Msg = ();

    fn update(_: &mut Self::State, _: (), _: &mut Outbox<()>) {}

    fn on_event(state: &mut Self::State, name: &str, event: Event<'_>, _: &mut Control, _: &mut Outbox<()>) {
        let (rounds, answer) = state;
        let queued = match (name, event) {
            ("rounds", Event::Input { value }) => {
                *rounds = value.to_owned();
                Ok(())
            }
            ("worker", _) => {
                *answer = "working".to_owned();
                workers::start("scramble", scramble, rounds)
            }
            ("page", _) => {
                *answer = scramble(rounds);
                Ok(())
            }
            ("cancel", _) => workers::cancel("scramble"),
            ("scramble", Event::Custom { detail, .. }) => {
                *answer = match Outcome::read(detail) {
                    Some(Outcome::Done(text)) => text,
                    other => format!("{other:?}"),
                };
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(error) = queued {
            *answer = format!("{error:?}");
        }
    }

    fn view((rounds, answer): &Self::State) -> Element {
        let mut root = Node::new("div").unwrap().attr("data-on-scramble", "scramble").unwrap();
        let field = Node::new("input").unwrap().attr("data-on-input", "rounds").unwrap();
        let field = field.attr("aria-label", "Rounds").unwrap().attr("value", rounds).unwrap();
        root = root.child(Element::node(field)).unwrap();
        for name in ["worker", "page", "cancel"] {
            let button = Node::new("button").unwrap().attr("data-on-click", name).unwrap().attr("id", name).unwrap();
            root = root.child(Element::node(button.child(Element::text(name)).unwrap())).unwrap();
        }
        let output = Node::new("output").unwrap().attr("id", "answer").unwrap();
        Element::node(root.child(Element::node(output.child(Element::text(answer)).unwrap())).unwrap())
    }

    fn message(_: &str) -> Option<()> {
        None
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_start() -> usize {
    ui_web::start::<Heavy>(("1000".to_owned(), "none".to_owned()))
}
