//! The window that `test.py` runs: a script in the page uses it as a person would, then reports through the
//! app, which prints the report and quits. `check --show` puts it on the screen.

use json::Value;
use std::rc::Rc;
use ui::element::{Element, Node};
use ui_desktop::menu::{self, Item, Menu, Tray};
use ui_desktop::{Config, Window, WindowEvent, shortcuts};
use ui_state::events::data::Modifiers;
use ui_state::events::{Control, Event};
use ui_state::runtime::{App, Outbox};
use ui_state::shortcuts::Shortcut;
use ui_web::js::{self, CallError};

struct Check;

#[derive(Default)]
struct State {
    clicks: u32,
    name: String,
    saved: u32,
    script: String,
    second: String,
    show: bool,
    panel: Option<Window>,
    heard: Vec<String>,
    chosen: Vec<String>,
    pressed: Vec<String>,
    waited: String,
    _owned: Option<Owned>,
}

/// Prints when the app's state is dropped.
struct Owned;

impl Drop for Owned {
    fn drop(&mut self) {
        println!("dropped");
    }
}

fn node(tag: &str, attrs: &[(&str, &str)], children: Vec<Element>) -> Element {
    let start = Node::new(tag).unwrap();
    let node = attrs.iter().fold(start, |node, (name, value)| node.attr(name, value).unwrap());
    Element::node(children.into_iter().fold(node, |node, child| node.child(child).unwrap()))
}

impl App for Check {
    type State = State;
    /// What a future that waited for the page ended with.
    type Msg = Result<Value, CallError>;

    fn update(state: &mut State, answer: Self::Msg, _: &mut Outbox<Self::Msg>) {
        state.waited = format!("{answer:?}");
    }

    fn on_event(state: &mut State, name: &str, event: Event<'_>, control: &mut Control, send: &mut Outbox<Self::Msg>) {
        match (name, event) {
            ("add", _) => state.clicks += 1,
            ("wait", _) => {
                state.waited = "waiting".to_owned();
                send.spawn(js::call_async("later", &[]));
            }
            ("name", Event::Input { value }) => state.name = value.to_owned(),
            ("save", _) => {
                control.prevent_default();
                state.saved += 1;
            }
            ("script", _) => ui_web::script::run("sum", "return 6 * 7;").unwrap(),
            ("sum", Event::Custom { detail, .. }) => state.script = detail.to_owned(),
            ("second", _) => {
                let refused = ui_desktop::run::<Check>(&Config::new("Second").visible(false), State::default);
                state.second = refused.map_or_else(|error| format!("{error:?}"), |()| "opened".to_owned());
            }
            ("open", _) => {
                let (opener, show) = (ui_desktop::this().unwrap(), state.show);
                let config = Config::new("Panel").size(300.0, 200.0).position(40.0, 60.0).title_bar(false).child(true);
                let config = config.visible(show).head(&format!("<script type=\"module\">{COMMON}{PANEL}</script>"));
                let first = move || Panel { opener, size: String::new(), place: String::new(), asked: 0 };
                state.panel = Some(ui_desktop::open::<Panel>(&config, first).unwrap());
            }
            ("choose", Event::Input { value: "menus" }) => {
                let command = Modifiers { meta: true, ..Modifiers::default() };
                let grow = Item::new("Grow", "grow").shortcut(&Shortcut::new("g", command)).unwrap();
                // After the first choice the menu is another one, in which that item is off.
                let grow = grow.enabled(state.chosen.is_empty()).checked(!state.chosen.is_empty());
                let deep = Menu::new("More").item(Item::new("Deep", "deep"));
                menu::set_menus(vec![Menu::edit(), Menu::new("Tools").item(grow).separator().menu(deep)]);
                let tray = Menu::new("Check").item(Item::new("From the tray", "tray"));
                menu::set_tray(Some(Tray::new("Check", tray).image(b"not an image")));
            }
            ("choose", Event::Input { value }) => menu::choose(value),
            ("keys", Event::Input { value: "register" }) => {
                shortcuts::register("go", &rare("F19")).unwrap();
                shortcuts::register("twice", &rare("F19")).unwrap();
                shortcuts::register("letter", &rare("k")).unwrap();
                shortcuts::register("absent", &rare("字")).unwrap();
                shortcuts::register("held", &rare("F18")).unwrap();
            }
            ("keys", Event::Input { value: "press" }) => ["go", "twice", "letter", "held"].into_iter().for_each(shortcuts::press),
            ("keys", Event::Input { .. }) => {
                shortcuts::unregister("go");
                shortcuts::press("go");
                shortcuts::register("twice", &rare("F19")).unwrap();
                shortcuts::press("twice");
            }
            ("shortcut", event) => state.pressed.push(match WindowEvent::read(&event) {
                Some(WindowEvent::Shortcut { name }) => name,
                Some(WindowEvent::ShortcutRefused { name, why }) => format!("{name}:{why:?}"),
                other => panic!("{other:?}"),
            }),
            ("menu", event) => match WindowEvent::read(&event) {
                Some(WindowEvent::Menu { item }) => state.chosen.push(item),
                other => panic!("{other:?}"),
            },
            ("window", event) => match WindowEvent::read(&event) {
                Some(WindowEvent::Message { from, text }) => {
                    assert_eq!(Some(from), state.panel);
                    if text == "up" {
                        from.set_size(420.0, 240.0);
                        from.set_position(100.0, 120.0);
                        from.set_title("Panel, changed");
                        from.set_zoom(2.0);
                        from.set_on_top(true);
                    }
                    if text.starts_with("Error") {
                        println!("{text}");
                        ui_desktop::quit();
                    }
                    state.heard.push(text);
                }
                Some(WindowEvent::Closed { window }) => {
                    assert_eq!(Some(window), state.panel);
                    window.send("nobody is there");
                    state.heard.push("closed".to_owned());
                }
                other => panic!("{other:?}"),
            },
            ("report", Event::Input { value }) => {
                println!("{value}");
                ui_desktop::quit();
            }
            _ => {}
        }
    }

    fn view(state: &State) -> Element {
        let shown = format!("{} {} {} {}{}", state.clicks, state.name, state.saved, state.script, state.second);
        let heard = [
            ("data-on-window-message", "window"), ("data-on-window-closed", "window"), ("data-on-menu", "menu"),
            ("data-on-sum", "sum"), ("data-on-shortcut", "shortcut"), ("data-on-shortcut-refused", "shortcut"),
        ];
        node("main", &heard, vec![
            node("button", &[("id", "add"), ("data-on-click", "add")], vec![Element::text("Add")]),
            node("button", &[("id", "script"), ("data-on-click", "script")], vec![Element::text("Script")]),
            node("button", &[("id", "wait"), ("data-on-click", "wait")], vec![Element::text("Wait")]),
            node("p", &[("id", "waited")], vec![Element::text(&state.waited)]),
            node("button", &[("id", "second"), ("data-on-click", "second")], vec![Element::text("Second")]),
            node("button", &[("id", "open"), ("data-on-click", "open")], vec![Element::text("Open")]),
            node("p", &[("id", "heard")], vec![Element::text(&state.heard.join(" "))]),
            node("input", &[("id", "choose"), ("data-on-input", "choose")], vec![]),
            node("p", &[("id", "chosen")], vec![Element::text(&state.chosen.join(" "))]),
            node("input", &[("id", "keys"), ("data-on-input", "keys")], vec![]),
            node("p", &[("id", "pressed")], vec![Element::text(&state.pressed.join(" "))]),
            node("form", &[("data-on-submit", "save"), ("action", "/gone")], vec![
                node("input", &[("id", "name"), ("data-on-input", "name")], vec![]),
                node("button", &[("id", "save")], vec![Element::text("Save")]),
            ]),
            node("input", &[("id", "report"), ("data-on-input", "report")], vec![]),
            node("output", &[], vec![Element::text(&shown)]),
        ])
    }

    fn message(_: &str) -> Option<Self::Msg> {
        None
    }
}

/// Keys that nobody has a use for.
fn rare(key: &str) -> Shortcut {
    Shortcut::new(key, Modifiers { shift: true, ctrl: true, alt: true, meta: true })
}

/// Another program, which holds one of the shortcuts that `Check` wants. It says so once it has it.
struct Holder;

impl App for Holder {
    type State = ();
    type Msg = ();

    fn update(_: &mut (), _: (), _: &mut Outbox<()>) {}

    fn on_event(_: &mut (), _: &str, event: Event<'_>, _: &mut Control, _: &mut Outbox<()>) {
        println!("{:?}", WindowEvent::read(&event).unwrap());
    }

    fn view(_: &()) -> Element {
        node("main", &[("data-on-shortcut", "shortcut"), ("data-on-shortcut-refused", "shortcut")], vec![])
    }

    fn message(_: &str) -> Option<()> {
        None
    }
}

/// The second window's app.
struct Panel {
    opener: Window,
    size: String,
    place: String,
    asked: u32,
}

impl Drop for Panel {
    fn drop(&mut self) {
        println!("panel dropped");
    }
}

impl App for Panel {
    type State = Panel;
    type Msg = ();

    fn update(_: &mut Panel, _: (), _: &mut Outbox<()>) {}

    fn on_event(state: &mut Panel, name: &str, event: Event<'_>, control: &mut Control, _: &mut Outbox<()>) {
        match (name, event) {
            ("say", Event::Input { value }) => state.opener.send(value),
            ("ask", _) => ui_desktop::this().unwrap().ask_to_close(),
            ("window", event) => match WindowEvent::read(&event) {
                Some(WindowEvent::Resized { width, height }) => state.size = format!("{width}x{height}"),
                Some(WindowEvent::Moved { x, y }) => state.place = format!("{x},{y}"),
                Some(WindowEvent::CloseAsked) => {
                    state.asked += 1;
                    if state.asked == 1 {
                        control.prevent_default();
                    }
                }
                other => panic!("{other:?}"),
            },
            _ => {}
        }
    }

    fn view(state: &Panel) -> Element {
        let window =
            [("data-on-window-resize", "window"), ("data-on-window-move", "window"), ("data-on-window-close", "window")];
        node("main", &window, vec![
            node("input", &[("id", "say"), ("data-on-input", "say")], vec![]),
            node("button", &[("id", "ask"), ("data-on-click", "ask")], vec![Element::text("Close")]),
            node("output", &[], vec![Element::text(&format!("{} {} {}", state.size, state.place, state.asked))]),
        ])
    }

    fn message(_: &str) -> Option<()> {
        None
    }
}

const PANEL: &str = r#"
try {
    await until(() => $("say"), "the panel's app is in the page");
    type("say", "up");
    await until(() => shown() === "420x240 100,120 0", "the panel hears its new size and place");
    await until(() => innerWidth === 210, "the panel's page is shown at twice its size");
    $("ask").click();
    await until(() => shown().endsWith(" 1"), "the panel is asked before it closes");
    await new Promise(done => setTimeout(done, 200));
    type("say", "kept");
    $("ask").click();
} catch (error) {
    type("say", String(error));
}
"#;

const COMMON: &str = r#"
const $ = id => document.getElementById(id);
const shown = () => document.querySelector("output").textContent;
async function until(ok, what) {
    // A request and not a timer: the web view all but stops the timers of a page that is not on the screen.
    const end = performance.now() + 5000;
    while (!ok() && performance.now() < end) await fetch("/missing");
    if (!ok()) throw new Error(what + "; the page shows " + JSON.stringify(document.body.innerText));
}
function type(id, value) {
    $(id).value = value;
    $(id).dispatchEvent(new Event("input", {bubbles: true}));
}
function check(got, want, what) {
    if (got !== want) throw new Error(what + ": " + JSON.stringify(got));
}
"#;

const SCRIPT: &str = r#"
async function first() {
    await until(() => $("add"), "the app is in the page");
    $("add").click();
    $("add").click();
    check(shown(), "2  0 ", "two clicks, each shown before the next line runs");
    type("name", "東京 🦊");
    check(shown(), "2 東京 🦊 0 ", "typed text reaches the app whole");
    $("save").click();
    check(shown(), "2 東京 🦊 1 ", "a submit is handled");
    check(location.href, "app://localhost/", "a cancelled submit stays on the page");
    $("script").click();
    await until(() => shown().endsWith('{"result":42}'), "a script the app runs answers it");
    // A handler that waits for the page: the window goes on meanwhile, and shows the answer once it is there.
    const waited = () => $("waited").textContent;
    let answer;
    globalThis.later = () => new Promise(done => answer = done);
    $("wait").click();
    check(waited(), "waiting", "what the handler changed is shown before it waits");
    await until(() => answer, "the page is asked");
    $("add").click();
    check(shown().split(" ")[0] + waited(), "3waiting", "a click is handled during the wait");
    answer("late");
    await until(() => waited() !== "waiting", "the handler goes on with the page's answer");
    check(waited(), 'Ok(String("late"))', "what the handler waited for");
    const asset = await fetch("/data.bin");
    check(asset.headers.get("Content-Type"), "application/octet-stream", "an asset's type");
    check(String(new Uint8Array(await asset.arrayBuffer())), "0,255,128", "an asset's bytes");
    check((await fetch("/missing")).status, 404, "a missing asset");
    check(await (await fetch("/my café.txt")).text(), "named", "an asset with a space and an accent in its name");
    $("second").click();
    check(shown().endsWith("}AlreadyRunning"), true, "a second run from a handler is refused");
    // Real items of the program's menu bar and of its icon's menu.
    const chosen = () => $("chosen").textContent;
    type("choose", "menus");
    type("choose", "grow");
    await until(() => chosen() === "grow", "a chosen menu item reaches its handler");
    type("choose", "menus");
    type("choose", "grow");
    type("choose", "deep");
    await until(() => chosen() !== "grow", "an item in a menu inside a menu");
    check(chosen(), "grow deep", "an item that is not enabled does nothing");
    type("choose", "tray");
    await until(() => chosen() === "grow deep tray", "an item of the tray icon's menu");
    // Shortcuts for the whole system. This program is not in front, and another one holds the last of them.
    const pressed = () => $("pressed").textContent;
    type("keys", "register");
    await until(() => pressed().includes("held"), "a shortcut that cannot be had is reported");
    check(pressed(), "twice:Taken absent:NoKey held:Taken", "which shortcuts were refused");
    type("keys", "press");
    await until(() => pressed().endsWith("letter"), "a pressed shortcut reaches its handler");
    type("keys", "give one back");
    await until(() => pressed().endsWith("twice"), "a shortcut that was given back can be had again");
    check(pressed(), "twice:Taken absent:NoKey held:Taken go letter twice", "what was pressed");
    $("open").click();
    await until(() => $("heard").textContent.includes("closed"), "the second window opens and closes");
    check($("heard").textContent, "up kept closed", "what the first window heard of the second");
    $("save").click();
    check(shown().startsWith("3 東京 🦊 2 "), true, "the first window lives on");
    // The page in a frame does not take the app from the page around it.
    const inner = document.createElement("iframe");
    inner.src = "/";
    await new Promise(done => {
        inner.onload = done;
        document.body.append(inner);
    });
    check(shown().split(" ")[0], "3", "the page is still shown");
    $("add").click();
    check(shown().split(" ")[0], "4", "the app still answers the outer page");
    // Neither the page nor a frame in it can go to another site by itself.
    const frame = document.createElement("iframe");
    frame.src = "https://example.invalid/";
    document.body.append(frame);
    location.href = "https://example.invalid/";
    await new Promise(done => setTimeout(done, 300));
    check(location.href, "app://localhost/", "the page went nowhere");
    const start = performance.now();
    for (let i = 0; i < 100; i++) $("add").click();
    check(shown().split(" ")[0], "104", "a hundred clicks more");
    return ((performance.now() - start) / 100).toFixed(2) + " ms for a click";
}
// The script runs again on each page the window shows; the window's name says how far the test is.
const [step, took] = window.name.split(",");
if (window === window.top) try {
    await until(() => $("add"), "the app is in the page");
    if (step === "") {
        window.name = "away," + await first();
        location.href = "/?another";
    } else {
        check(shown().split(" ")[0], "0", "a page starts the app from its first state");
        $("add").click();
        check(shown().split(" ")[0], "1", "the page and the app agree after " + step);
        if (step === "away") {
            window.name = "back," + took;
            history.back();
        } else {
            type("report", "passed, " + took);
        }
    }
} catch (error) {
    type("report", String(error));
}
"#;

fn main() {
    if std::env::args().any(|word| word == "--hold") {
        let start = || {
            shortcuts::register("held", &rare("F18")).unwrap();
            shortcuts::press("held");
        };
        return ui_desktop::run::<Holder>(&Config::new("Holder").visible(false), start).unwrap();
    }
    let show = std::env::args().any(|word| word == "--show");
    let config = Config::new("Check")
        .visible(show)
        .asset("/data.bin", "application/octet-stream", &[0, 255, 128])
        .asset("/my café.txt", "text/plain", b"named")
        .head(&format!("<script type=\"module\">{COMMON}{SCRIPT}</script>"));
    let alive = Rc::new(());
    let held = alive.clone();
    let state = move || {
        let _ = &held;
        State { show, _owned: Some(Owned), ..State::default() }
    };
    ui_desktop::run::<Check>(&config, state).unwrap();
    // The window is gone, and everything the app owned with it.
    println!("closed {}", Rc::strong_count(&alive));
}
