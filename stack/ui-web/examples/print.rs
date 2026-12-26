// A page that scrolls inside itself, and a bill that prints alone.
// The browser test (stack/ui-web/test_print.py) reads the text of #answer.

use ui::element::{Element, Node};
use ui_state::events::{Control, Event};
use ui_state::runtime::{App, Outbox};
use ui_web::js::Answer;
use ui_web::print;

struct Bills;

fn node(tag: &str, id: &str, children: Vec<Element>) -> Element {
    let start = Node::new(tag).unwrap().attr("id", id).unwrap();
    Element::node(children.into_iter().fold(start, |node, child| node.child(child).unwrap()))
}

fn button(name: &str) -> Element {
    let button = Node::new("button").unwrap().attr("data-on-click", name).unwrap().attr("id", name).unwrap();
    Element::node(button.child(Element::text(name)).unwrap())
}

impl App for Bills {
    type State = String;
    type Msg = ();

    fn update(_: &mut String, _: (), _: &mut Outbox<()>) {}

    fn on_event(answer: &mut String, name: &str, event: Event<'_>, _: &mut Control, _: &mut Outbox<()>) {
        let queued = match (name, event) {
            ("all", _) => print::page("printed"),
            ("one", _) => print::part("printed", "bill"),
            ("none", _) => print::part("printed", "nothing"),
            ("printed", Event::Custom { detail, .. }) => {
                *answer = match Answer::read(detail) {
                    Some(Answer::Done(_)) => "closed".to_owned(),
                    other => format!("{other:?}"),
                };
                return;
            }
            _ => return,
        };
        *answer = match queued {
            Ok(()) => "open".to_owned(),
            Err(error) => format!("{error:?}"),
        };
    }

    fn view(answer: &String) -> Element {
        let menu = node("nav", "menu", vec![button("all"), button("one"), button("none")]);
        let rows = (1..=200).map(|n| node("p", &format!("row{n}"), vec![Element::text(&format!("Order {n}"))]));
        let bill = node("section", "bill", vec![node("h2", "total", vec![Element::text("Total: 42")])]);
        let list = node("div", "list", rows.chain([bill]).collect());
        let frame = node("div", "frame", vec![list]);
        let output = node("output", "answer", vec![Element::text(answer)]);
        let root = Node::new("div").unwrap().attr("id", "app").unwrap().attr("data-on-printed", "printed").unwrap();
        Element::node([menu, output, frame].into_iter().fold(root, |root, child| root.child(child).unwrap()))
    }

    fn message(_: &str) -> Option<()> {
        None
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_start() -> usize {
    ui_web::start::<Bills>("none".to_owned())
}
