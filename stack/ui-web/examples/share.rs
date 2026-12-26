// A link to share and a phone to shake. The browser test
// (stack/ui-web/test_share.py) reads the text of #answer.

use ui::element::{Element, Node};
use ui_state::events::{Control, Event};
use ui_state::runtime::{App, Outbox};
use ui_web::share::{self, Shared};
use ui_web::vibrate;

struct Device;

fn button(name: &str) -> Element {
    let button = Node::new("button").unwrap().attr("data-on-click", name).unwrap().attr("id", name).unwrap();
    Element::node(button.child(Element::text(name)).unwrap())
}

impl App for Device {
    type State = String;
    type Msg = ();

    fn update(_: &mut String, _: (), _: &mut Outbox<()>) {}

    fn on_event(answer: &mut String, name: &str, event: Event<'_>, _: &mut Control, _: &mut Outbox<()>) {
        let queued = match (name, event) {
            ("share", _) => {
                share::share("shared", &Shared { title: Some("News"), text: Some("Read \"this\""), url: Some("/news?a=1&b=2") })
            }
            ("nothing", _) => share::share("shared", &Shared::default()),
            ("shake", _) => vibrate::pattern("shaken", &[200, 100, 200]),
            ("stop", _) => vibrate::stop("shaken"),
            ("shared", Event::Custom { detail, .. }) => {
                *answer = format!("{:?}", share::Outcome::read(detail));
                return;
            }
            ("shaken", Event::Custom { detail, .. }) => {
                *answer = format!("{:?}", vibrate::Outcome::read(detail));
                return;
            }
            _ => return,
        };
        *answer = match queued {
            Ok(()) => "asked".to_owned(),
            Err(error) => format!("{error:?}"),
        };
    }

    fn view(answer: &String) -> Element {
        let output = Node::new("output").unwrap().attr("id", "answer").unwrap().child(Element::text(answer)).unwrap();
        let root = Node::new("div").unwrap().attr("data-on-shared", "shared").unwrap().attr("data-on-shaken", "shaken").unwrap();
        let children = ["share", "nothing", "shake", "stop"].map(button).into_iter().chain([Element::node(output)]);
        Element::node(root.with_children(children).unwrap())
    }

    fn message(_: &str) -> Option<()> {
        None
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_start() -> usize {
    ui_web::start::<Device>("none".to_owned())
}
