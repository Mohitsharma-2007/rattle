// Three components under a finger: an area with a long-press menu, a scroll
// area in a page that scrolls itself, and a list to pull down. What the app
// heard is in #log; the browser test (stack/ui-primitives/test_touch.py)
// reads it and the DOM. The components know no renderer, so `listen` puts
// the app's listeners on their parts.

use ui::element::{Element, Node};
use ui_primitives::context_menu::{ContextMenu, Point};
use ui_primitives::pull_to_refresh::PullToRefresh;
use ui_primitives::roving::Orientation;
use ui_primitives::scroll_area::ScrollArea;
use ui_state::events::data::{GestureKind, MouseKind, PointerKind};
use ui_state::events::{Control, Event};
use ui_state::runtime::{App, Outbox};

/// (name of the part, event, handler). A handler `#` is the part's own id.
type Listener = (&'static str, &'static str, &'static str);

struct Touch {
    menu: ContextMenu,
    area: ScrollArea,
    list: PullToRefresh,
    log: Vec<String>,
}

fn listen(element: Element, listeners: &[Listener]) -> Element {
    let Element::Node(node) = element else { return element };
    let value = |name| node.attrs().iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
    let part = value("data-part").unwrap_or("");
    let mut out = Node::new(node.tag()).unwrap();
    for (name, value) in node.attrs() {
        out = out.attr(name, value).unwrap();
    }
    for (_, event, handler) in listeners.iter().filter(|(on, ..)| *on == part) {
        let handler = if *handler == "#" { value("id").unwrap_or("") } else { handler };
        out = out.attr(&format!("data-on-{event}"), handler).unwrap();
    }
    Element::node(out.with_children(node.children().iter().map(|child| listen(child.clone(), listeners))).unwrap())
}

fn section(id: &str, children: Vec<Element>) -> Element {
    Element::node(Node::new("section").unwrap().attr("id", id).unwrap().with_children(children).unwrap())
}

fn tall(text: &str) -> Element {
    let node = Node::new("p").unwrap().attr("style", "height:2000px;margin:0").unwrap();
    Element::node(node.child(Element::text(text)).unwrap())
}

impl App for Touch {
    type State = Touch;
    type Msg = ();

    fn update(_: &mut Touch, _: (), _: &mut Outbox<()>) {}

    fn on_event(app: &mut Touch, name: &str, event: Event<'_>, control: &mut Control, _: &mut Outbox<()>) {
        match (name, event) {
            ("page", Event::Pointer(PointerKind::Down, _)) => app.menu.press(),
            ("page", _) => app.menu.click_outside(),
            ("area", Event::Mouse(MouseKind::ContextMenu, mouse)) => {
                control.prevent_default();
                app.menu.open(Point { x: mouse.x as i32, y: mouse.y as i32 });
            }
            ("area", Event::Gesture(GestureKind::LongPress, press)) => {
                app.menu.hold(Point { x: press.x as i32, y: press.y as i32 });
                app.log.push("held".into());
            }
            ("area", Event::Gesture(..)) => app.log.push("tapped".into()),
            ("scroll", Event::Scroll(_, at)) => {
                app.area.scroll(at.top as u64);
            }
            ("list", Event::Scroll(_, at)) => app.list.scroll(at.top as u64),
            ("list", Event::Pointer(kind, finger)) if finger.primary => match kind {
                PointerKind::Down => app.list.press(finger.y as i32),
                PointerKind::Move => app.list.drag(finger.y as i32),
                PointerKind::Up => {
                    if app.list.release() {
                        app.log.push("pulled".into());
                    }
                }
                _ => app.list.cancel(),
            },
            ("refresh", _) => {
                if app.list.refresh() {
                    app.log.push("asked".into());
                }
            }
            ("loaded", _) => app.list.done(),
            (item, _) => {
                control.stop_propagation();
                let at = item.trim_start_matches("menu-").parse().unwrap();
                if let Some(chosen) = app.menu.click(at).chose {
                    app.log.push(format!("chose {chosen}"));
                }
            }
        }
    }

    fn view(app: &Touch) -> Element {
        let log = Node::new("output").unwrap().attr("id", "log").unwrap();
        let loaded = Node::new("button").unwrap().attr("id", "loaded").unwrap().attr("data-on-click", "loaded").unwrap();
        let menu = [("area", "contextmenu", "area"), ("area", "longpress", "area"), ("area", "tap", "area"), ("item", "click", "#")];
        let list = [
            ("viewport", "scroll", "list"),
            ("viewport", "pointerdown", "list"),
            ("viewport", "pointermove", "list"),
            ("viewport", "pointerup", "list"),
            ("viewport", "pointercancel", "list"),
            ("refresh", "click", "refresh"),
        ];
        let page = Node::new("div").unwrap().attr("data-on-pointerdown", "page").unwrap().attr("data-on-click", "page").unwrap();
        let children = vec![
            Element::node(log.child(Element::text(&app.log.join(", "))).unwrap()),
            section("held", vec![
                listen(app.menu.area("Photo", vec![Element::text("hold here")]).unwrap(), &menu),
                listen(app.menu.view("Photo actions").unwrap(), &menu),
            ]),
            section("scrolled", vec![listen(app.area.view("Terms", vec![tall("terms")]).unwrap(), &[("viewport", "scroll", "scroll")])]),
            section("pulled", vec![
                listen(app.list.view("Mail", "Refresh", "Loading mail", vec![tall("mail")]).unwrap(), &list),
                Element::node(loaded.child(Element::text("loaded")).unwrap()),
            ]),
            tall("the page itself scrolls"),
        ];
        Element::node(page.with_children(children).unwrap())
    }

    fn message(_: &str) -> Option<()> {
        None
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_start() -> usize {
    let mut area = ScrollArea::new("terms", Orientation::Vertical);
    area.resize(2000, 150);
    ui_web::start::<Touch>(Touch {
        menu: ContextMenu::new("menu", &[("Copy", false), ("Delete", false)]),
        area,
        list: PullToRefresh::new("mail"),
        log: Vec::new(),
    })
}
