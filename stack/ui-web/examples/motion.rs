// A box that a spring moves and keyframes shake, each a frame at a time.
// The browser test (stack/ui-web/test_motion.py) reads its data-at.

use ui::element::{Element, Node};
use ui_state::events::{Control, Event};
use ui_state::motion::{Ease, Keyframes, Motion, Spring};
use ui_state::runtime::{App, Outbox};
use ui_web::frames;

struct Moving;

impl App for Moving {
    type State = Motion;
    type Msg = ();

    fn update(_: &mut Motion, _: (), _: &mut Outbox<()>) {}

    fn on_event(place: &mut Motion, name: &str, event: Event<'_>, _: &mut Control, _: &mut Outbox<()>) {
        let was_moving = place.is_moving();
        let spring = Spring::new(120.0, 9.0).expect("both are over 0");
        match (name, event) {
            ("right", _) => place.spring_to(300.0, spring),
            ("left", _) => place.spring_to(0.0, spring),
            ("shake", _) => {
                let at = place.value();
                let shake = Keyframes::new().to(at + 20.0, 80, Ease::Out).to(at - 20.0, 160, Ease::InOut);
                place.play(shake.to(at, 80, Ease::In));
            }
            ("halt", _) => place.stop(),
            ("frame", Event::Custom { detail, .. }) => {
                if let Some(frame) = frames::read(detail) {
                    place.advance(frame);
                }
            }
            _ => {}
        }
        // Frames run only while something moves.
        let queued = match (was_moving, place.is_moving()) {
            (false, true) => frames::start("frame"),
            (true, false) => frames::stop("frame"),
            _ => Ok(()),
        };
        // Where no page runs the app there are no frames, so go there now.
        if queued.is_err() {
            *place = Motion::new(place.target());
        }
    }

    fn view(place: &Motion) -> Element {
        let mut root = Node::new("div").unwrap().attr("data-on-frame", "frame").unwrap();
        for name in ["left", "right", "shake", "halt"] {
            let button = Node::new("button").unwrap().attr("data-on-click", name).unwrap().attr("id", name).unwrap();
            root = root.child(Element::node(button.child(Element::text(name)).unwrap())).unwrap();
        }
        let at = place.value().to_string();
        let style = format!("width: 40px; height: 40px; background: teal; transform: translateX({at}px)");
        let moved = Node::new("div").unwrap().attr("id", "box").unwrap().attr("data-at", &at).unwrap();
        Element::node(root.child(Element::node(moved.attr("style", &style).unwrap())).unwrap())
    }

    fn message(_: &str) -> Option<()> {
        None
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_start() -> usize {
    ui_web::start::<Moving>(Motion::new(0.0))
}
