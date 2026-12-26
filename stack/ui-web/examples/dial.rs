// A dial exported as the custom element <rattle-dial value="3">: it shows a
// third-party <x-dial> custom element, listens to its dial-change event,
// takes its value attribute, and emits value-change when the dial turns.
// The browser test (stack/ui-web/tests.js) defines both elements.

use json::Value;
use ui::element::{Element, Node};
use ui_state::events::{Control, Event};
use ui_state::runtime::{App, Outbox};
use ui_web::emit::emit;

struct Dial;

fn number(detail: &str, key: &str) -> Option<f64> {
    let detail = json::decode(detail).ok()?;
    match detail.get(key)? {
        Value::Number(n) => Some(*n),
        Value::String(s) => s.trim().parse().ok(),
        Value::Null => Some(0.0),
        _ => None,
    }
}

impl App for Dial {
    type State = i64;
    type Msg = ();

    fn update(_: &mut i64, _: (), _: &mut Outbox<()>) {}

    fn on_event(value: &mut i64, name: &str, event: Event<'_>, _: &mut Control, _: &mut Outbox<()>) {
        let Event::Custom { detail, .. } = event else { return };
        match name {
            "attribute" => {
                if let Some(n) = number(detail, "value") {
                    *value = n as i64;
                }
            }
            "turn" => {
                if let Some(n) = number(detail, "value") {
                    *value = n as i64;
                    let _ = emit("value-change", Value::Object(vec![("value".into(), Value::Number(n))].into()));
                }
            }
            _ => {}
        }
    }

    fn view(value: &i64) -> Element {
        let text = value.to_string();
        let dial = Node::new("x-dial")
            .unwrap()
            .attr("data-on-dial-change", "turn")
            .unwrap()
            .attr("value", &text)
            .unwrap();
        let output = Node::new("output").unwrap().child(Element::text(&text)).unwrap();
        Element::node(
            Node::new("div")
                .unwrap()
                .attr("data-on-ui-attribute", "attribute")
                .unwrap()
                .child(Element::node(dial))
                .unwrap()
                .child(Element::node(output))
                .unwrap(),
        )
    }

    fn message(_: &str) -> Option<()> {
        None
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_start() -> usize {
    ui_web::start::<Dial>(0)
}
