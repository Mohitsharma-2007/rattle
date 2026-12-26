// Tabs, a slider, two panels and a scroll area in a page that is in English
// or in Arabic. All that changes with the language is the page's `dir`, and
// that keys and pointer positions go through its direction. The browser test
// (stack/ui-primitives/test_rtl.py) looks where things are on the screen.

use ui::element::{Element, Node};
use ui::i18n::Catalog;
use ui_primitives::resizable_panels::ResizablePanels;
use ui_primitives::roving::Orientation;
use ui_primitives::scroll_area::ScrollArea;
use ui_primitives::slider::Slider;
use ui_primitives::tabs::Tabs;
use ui_primitives::Key;
use ui_state::events::data::PointerKind;
use ui_state::events::{Control, Event};
use ui_state::i18n::Translations;
use ui_state::runtime::{App, Outbox};

/// The width of the page, in pixels.
const WIDTH: f64 = 400.0;

struct Page {
    messages: Translations,
    tabs: Tabs,
    slider: Slider,
    panels: ResizablePanels,
    held: bool,
    area: ScrollArea,
}

/// Adds listeners, (name of the part, event, handler), to the parts of a
/// component, which knows no renderer.
fn listen(element: Element, listeners: &[(&str, &str, &str)]) -> Element {
    let Element::Node(node) = element else { return element };
    let part = node.attrs().iter().find(|(key, _)| key == "data-part").map_or("", |(_, value)| value.as_str());
    let mut out = Node::new(node.tag()).unwrap();
    for (name, value) in node.attrs() {
        out = out.attr(name, value).unwrap();
    }
    for (_, event, handler) in listeners.iter().filter(|(on, ..)| *on == part) {
        out = out.attr(&format!("data-on-{event}"), handler).unwrap();
    }
    Element::node(out.with_children(node.children().iter().map(|child| listen(child.clone(), listeners))).unwrap())
}

fn wide() -> Element {
    let node = Node::new("p").unwrap().attr("style", "width:1000px;margin:0").unwrap();
    Element::node(node.child(Element::text("...")).unwrap())
}

impl App for Page {
    type State = Page;
    type Msg = ();

    fn update(_: &mut Page, _: (), _: &mut Outbox<()>) {}

    fn on_event(page: &mut Page, name: &str, event: Event<'_>, _: &mut Control, _: &mut Outbox<()>) {
        let direction = page.messages.direction();
        match (name, event) {
            ("language", _) => {
                let next = if page.messages.locale() == "ar" { "en" } else { "ar" };
                page.messages.set_locale(next);
            }
            (name, Event::KeyDown { key }) => {
                let Some(key) = Key::from_name(key, false) else { return };
                let key = key.in_direction(direction);
                match name {
                    "tabs" => {
                        page.tabs.key(key);
                    }
                    "slider" => {
                        page.slider.key(key);
                    }
                    _ => {
                        page.panels.key(0, key);
                    }
                }
            }
            ("divider", Event::Pointer(..)) => page.held = true,
            ("panels", Event::Pointer(PointerKind::Move, pointer)) if page.held => {
                page.panels.drag(0, direction.from_start(pointer.x, WIDTH) as i64);
            }
            ("panels", Event::Pointer(PointerKind::Up, _)) => page.held = false,
            // From right to left the browser counts down from zero.
            ("area", Event::Scroll(_, at)) => {
                page.area.scroll(at.left.abs() as u64);
            }
            _ => {}
        }
    }

    fn view(page: &Page) -> Element {
        let text = |key| Element::text(page.messages.text(key));
        let button = Node::new("button").unwrap().attr("id", "language").unwrap().attr("data-on-click", "language").unwrap();
        let tabs = page.tabs.view("Pages", vec![text("one"), text("two"), text("three")]).unwrap();
        let panels = page.panels.view(vec![text("one"), text("two")]).unwrap();
        let panel_events = [
            ("divider", "keydown", "divider"),
            ("divider", "pointerdown", "divider"),
            ("root", "pointermove", "panels"),
            ("root", "pointerup", "panels"),
        ];
        let area = page.area.view("Wide", vec![wide()]).unwrap();
        let children = vec![
            Element::node(button.child(text("language")).unwrap()),
            listen(tabs, &[("tab", "keydown", "tabs")]),
            listen(page.slider.view("Volume", None).unwrap(), &[("slider", "keydown", "slider")]),
            listen(panels, &panel_events),
            listen(area, &[("viewport", "scroll", "area")]),
        ];
        let root = Node::new("div").unwrap().attr("id", "page").unwrap().attr("lang", page.messages.locale()).unwrap();
        Element::node(root.attr("dir", page.messages.direction().as_str()).unwrap().with_children(children).unwrap())
    }

    fn message(_: &str) -> Option<()> {
        None
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_start() -> usize {
    let catalog = Catalog::new("en")
        .with("en", "language", "العربية")
        .with("en", "one", "One")
        .with("en", "two", "Two")
        .with("en", "three", "Three")
        .with("ar", "language", "English")
        .with("ar", "one", "واحد")
        .with("ar", "two", "اثنان")
        .with("ar", "three", "ثلاثة");
    let mut area = ScrollArea::new("wide", Orientation::Horizontal);
    area.resize(1000, WIDTH as u32);
    ui_web::start::<Page>(Page {
        messages: Translations::new(catalog, "en"),
        tabs: Tabs::new("pages", &[("1", false), ("2", false), ("3", false)]),
        slider: Slider::new(0, 10, 1, 5),
        // The divider takes the last ten pixels.
        panels: ResizablePanels::new("panels", Orientation::Horizontal, &[("List", 150, 50), ("Text", 240, 50)]),
        held: false,
        area,
    })
}
