use super::*;
use crate::host::{Answer, Follow, Host, follow};
use ui::element::{Element, Node};
use ui_state::devtools::{Level, log};
use ui_state::events::{Control, Event};
use ui_state::observe::Size;
use ui_state::runtime::Outbox;
use ui_state::window::{ColorScheme, Condition, Environment, Query};

/// A counter whose clicks are its owner's to read after it is gone.
struct Counter;

impl App for Counter {
    type State = u32;
    type Msg = ();

    fn update(count: &mut u32, _: (), _: &mut Outbox<()>) {
        *count += 1;
        log(Level::Info, "counter", || format!("now {count}"));
    }

    fn on_event(count: &mut u32, name: &str, _: Event<'_>, control: &mut Control, send: &mut Outbox<()>) {
        match name {
            "save" => control.prevent_default(),
            _ => Self::update(count, (), send),
        }
    }

    fn view(count: &u32) -> Element {
        let form = Node::new("form").unwrap().attr("data-on-click", "add").unwrap().attr("data-on-submit", "save").unwrap();
        Element::node(form.child(Element::text(&count.to_string())).unwrap())
    }

    fn message(_: &str) -> Option<()> {
        Some(())
    }
}

const CLICK: [u8; 16] = [0; 16];
const SUBMIT: [u8; 8] = [2, 0, 0, 0, 0, 0, 0, 0];

fn post(host: &Host, call: &str, body: &[u8]) -> (u16, String) {
    let answer = host.answer("POST", &format!("app://localhost/__app/{call}"), body);
    (answer.status, String::from_utf8(answer.body).unwrap())
}

fn get(host: &Host, path: &str) -> Answer {
    host.answer("GET", &format!("app://localhost{path}"), b"")
}

#[test]
fn a_click_in_the_window_runs_the_app_and_answers_its_patches() {
    let host = Host::new::<Counter>(&Config::new("Counter"), || 6);
    let (status, tree) = post(&host, "start", b"");
    assert_eq!((status, tree.as_str()), (200, r#"["form",{"data-on-click":"add","data-on-submit":"save"},["6"]]"#));
    assert_eq!(post(&host, "event", &CLICK), (200, r#"[false,false,[["text",[0],"7"]]]"#.to_owned()));
    assert_eq!(post(&host, "log", b""), (200, r#"[["info","counter","now 7"]]"#.to_owned()));
    assert_eq!(post(&host, "log", b""), (200, String::new()), "each record leaves once");
}

#[test]
fn a_handlers_cancel_is_in_the_answer() {
    let host = Host::new::<Counter>(&Config::new("Counter"), || 0);
    post(&host, "start", b"");
    assert_eq!(post(&host, "event", &SUBMIT), (200, "[false,true,[]]".to_owned()));
}

#[test]
fn a_reload_starts_the_app_again_from_its_first_state() {
    let host = Host::new::<Counter>(&Config::new("Counter"), || 0);
    post(&host, "start", b"");
    post(&host, "event", &CLICK);
    assert!(post(&host, "start", b"").1.ends_with(r#"["0"]]"#));
}

#[test]
fn an_event_that_no_app_can_take_is_refused() {
    let host = Host::new::<Counter>(&Config::new("Counter"), || 0);
    assert_eq!(post(&host, "event", &CLICK).0, 400, "not started");
    post(&host, "start", b"");
    assert_eq!(post(&host, "event", b"?").0, 400, "malformed");
    assert_eq!(post(&host, "event", &CLICK).0, 200);
    assert_eq!(post(&host, "stop", b""), (200, String::new()));
    assert_eq!(post(&host, "event", &CLICK).0, 400, "stopped");
}

/// An app whose state tells when it is dropped.
struct Held;

impl App for Held {
    type State = std::rc::Rc<()>;
    type Msg = ();
    fn update(_: &mut Self::State, _: (), _: &mut Outbox<()>) {}
    fn view(_: &Self::State) -> Element {
        Element::text("held")
    }
    fn message(_: &str) -> Option<()> {
        None
    }
}

#[test]
fn closing_the_window_drops_what_the_app_owns() {
    let owned = std::rc::Rc::new(());
    let state = owned.clone();
    let host = Host::new::<Held>(&Config::new("Held"), move || state.clone());
    post(&host, "start", b"");
    assert_eq!(std::rc::Rc::strong_count(&owned), 3);
    drop(host);
    assert_eq!(std::rc::Rc::strong_count(&owned), 1);
}

/// Opening a second window from a handler is refused, and the refused window is dropped while the first
/// one's app is running.
#[test]
fn a_window_that_never_opened_leaves_the_running_app_alone() {
    let host = Host::new::<Counter>(&Config::new("Counter"), || 6);
    post(&host, "start", b"");
    drop(Host::new::<Counter>(&Config::new("Second"), || 0));
    assert_eq!(post(&host, "event", &CLICK).0, 200);
}

#[test]
fn an_asset_with_a_space_or_an_accent_is_found_by_its_escaped_path() {
    let config = Config::new("Assets").asset("/my file.txt", "text/plain", b"space").asset("/café.txt", "text/plain", b"accent");
    let host = Host::new::<Counter>(&config, || 0);
    assert_eq!(get(&host, "/my%20file.txt").body, b"space");
    assert_eq!(get(&host, "/caf%C3%A9.txt").body, b"accent");
    for missing in ["/my+file.txt", "/my%2520file.txt", "/my%2", "/my%zzfile.txt", "/caf%E9.txt"] {
        assert_eq!(get(&host, missing).status, 404, "{missing}");
    }
}

#[test]
fn the_page_escapes_its_title_and_loads_the_renderer() {
    let config = Config::new("<b> & co").head("<link rel=\"stylesheet\" href=\"/style.css\">");
    let host = Host::new::<Counter>(&config, || 0);
    let page = get(&host, "/?q#top");
    let html = String::from_utf8(page.body).unwrap();
    assert_eq!((page.status, page.content_type.as_str()), (200, "text/html; charset=utf-8"));
    assert!(html.contains("<title>&lt;b&gt; &amp; co</title><link rel=\"stylesheet\" href=\"/style.css\"></head>"), "{html}");
    assert!(html.contains("src=\"/__app/desktop.js\""), "{html}");
    for script in ["/__app/desktop.js", "/__app/ui.js"] {
        let script = get(&host, script);
        assert_eq!((script.status, script.content_type.as_str()), (200, "text/javascript; charset=utf-8"));
        assert!(String::from_utf8(script.body).unwrap().contains("mount("));
    }
}

#[test]
fn an_asset_is_served_at_its_exact_path_and_the_last_one_wins() {
    let config = Config::new("Assets").asset("/a.png", "image/png", b"old").asset("/a.png", "image/png", b"new");
    let host = Host::new::<Counter>(&config, || 0);
    let found = Answer { status: 200, content_type: "image/png".to_owned(), body: b"new".to_vec() };
    assert_eq!(get(&host, "/a.png?v=2"), found);
    for missing in ["/a.pn", "/a.png/", "/b/../a.png", "/A.png", "/__app/a.png", "/__app/event"] {
        assert_eq!(get(&host, missing).status, 404, "{missing}");
    }
    assert_eq!(host.answer("GET", "app://elsewhere/a.png", b"").status, 404);
    assert_eq!(host.answer("POST", "app://localhost/a.png", b"").status, 404);
}

#[test]
fn only_the_programs_own_pages_open_in_the_window() {
    assert_eq!(follow("app://localhost/", false), Follow::Here);
    assert_eq!(follow("app://localhost/about#x", true), Follow::Here);
    for site in ["https://example.com/", "HTTP://example.com/", "mailto:a@example.com"] {
        assert_eq!(follow(site, true), Follow::Outside, "{site}");
        assert_eq!(follow(site, false), Follow::Refuse, "nobody clicked {site}");
    }
    for other in ["file:///etc/passwd", "javascript:alert(1)", "data:text/html,x", "about:srcdoc", "tel:1", "",
                  "app://localhost.example.com/", "app://other/", "https"] {
        assert_eq!(follow(other, true), Follow::Refuse, "{other}");
    }
}

#[test]
fn a_window_is_never_smaller_than_a_point() {
    let config = Config::new("Small").size(f64::NAN, -5.0).min_size(f64::NAN, 300.0);
    assert_eq!((config.size, config.min_size), ((1.0, 1.0), (0.0, 300.0)));
}

/// An app that shows what its window said when its first state was made, and what it says at each click.
struct Seen;

impl App for Seen {
    type State = Option<Environment>;
    type Msg = ();
    fn update(_: &mut Self::State, _: (), _: &mut Outbox<()>) {}
    fn on_event(seen: &mut Self::State, _: &str, _: Event<'_>, _: &mut Control, _: &mut Outbox<()>) {
        *seen = environment();
    }
    fn view(seen: &Self::State) -> Element {
        let text = seen.map_or("nothing".to_owned(), |now| {
            format!("{} {} {:?} {}", now.size.width, now.size.height, now.color_scheme, now.reduced_motion)
        });
        Element::node(Node::new("p").unwrap().attr("data-on-click", "look").unwrap().child(Element::text(&text)).unwrap())
    }
    fn message(_: &str) -> Option<()> {
        None
    }
}

/// The text that this change or this first page shows.
fn shows(host: &Host, call: &str, text: &str) {
    let answer = post(host, call, if call == "event" { &CLICK } else { b"" });
    assert!(answer.0 == 200 && answer.1.contains(&format!("\"{text}\"")), "{text}: {answer:?}");
}

#[test]
fn the_app_knows_its_window_from_its_first_state() {
    let host = Host::new::<Seen>(&Config::new("Seen"), environment);
    shows(&host, "start", "nothing");
    assert_eq!(post(&host, "window", b"800 600.5 dark reduce"), (200, String::new()));
    shows(&host, "start", "800 600.5 Dark true");
    post(&host, "window", b"320 200 light no-preference");
    shows(&host, "event", "320 200 Light false");
    assert_eq!(environment(), None, "no app is running");
}

#[test]
fn each_window_tells_its_own_app() {
    let (left, right) = (Host::new::<Seen>(&Config::new("Left"), environment), Host::new::<Seen>(&Config::new("Right"), environment));
    post(&left, "window", b"800 600 dark reduce");
    shows(&left, "start", "800 600 Dark true");
    shows(&right, "start", "nothing");
    post(&right, "window", b"320 200 light no-preference");
    shows(&right, "event", "320 200 Light false");
    post(&left, "window", b"700 600 dark reduce");
    shows(&left, "event", "700 600 Dark true");
    drop(right);
    shows(&left, "start", "700 600 Dark true");
}

#[test]
fn a_report_that_is_not_a_windows_is_refused_and_changes_nothing() {
    let host = Host::new::<Seen>(&Config::new("Seen"), environment);
    post(&host, "window", b"800 600 dark reduce");
    for wrong in ["", "800 600 dark", "800 600 dark reduce ", "-1 600 dark reduce", "800 NaN dark reduce",
                  "inf 600 dark reduce", "800 600 blue reduce", "800 600 dark maybe"] {
        assert_eq!(post(&host, "window", wrong.as_bytes()).0, 400, "{wrong:?}");
    }
    assert_eq!(post(&host, "window", b"\xff").0, 400);
    shows(&host, "start", "800 600 Dark true");
}

#[test]
fn a_report_wakes_the_readers_of_what_changed() {
    let mut window = ui_state::window::Window::new(Size { width: 800.0, height: 600.0 });
    report(&mut window);
    assert_eq!(window.peek_size(), Size { width: 800.0, height: 600.0 }, "no app is running");
    let queries = [Condition::MaxWidth(500.0), Condition::ColorScheme(ColorScheme::Dark), Condition::ReducedMotion(true)];
    let signals = queries.map(|condition| window.watch(Query::all([condition])));
    for (body, woken) in [("400 600 light no-preference", 0), ("400 600 dark no-preference", 1), ("400 600 dark reduce", 2)] {
        for (reader, signal) in (0..).zip(signals) {
            window.read_query(signal, reader);
        }
        environment::exchange(environment::read(body.as_bytes()));
        report(&mut window);
        assert_eq!(window.take_woken(), [woken], "{body}");
    }
}

/// Tests run off the main thread, so this opens nothing. On Windows it would: there any thread can have windows.
#[cfg(not(windows))]
#[test]
fn a_window_that_cannot_open_is_an_error() {
    let opened = std::thread::spawn(|| run::<Counter>(&Config::new("Counter"), || 0)).join().unwrap();
    let expected = if cfg!(target_os = "macos") { Error::NotMainThread } else { Error::Unsupported };
    assert_eq!(opened, Err(expected));
    quit();
}

#[test]
fn a_place_that_is_not_a_number_is_no_place() {
    assert_eq!(Config::new("Here").position(1.0, 2.0).position, Some((1.0, 2.0)));
    assert_eq!(Config::new("Nowhere").position(f64::NAN, 2.0).position, None);
}

mod several {
    use super::*;
    use crate::menu::Menu;
    use crate::shortcuts::Refusal;
    use crate::windows::{Act, Happened, Windows};

    /// Opens windows and says what it hears. `count` is its number of clicks.
    struct Desk;

    #[derive(Default)]
    struct Heard {
        count: u32,
        heard: Vec<WindowEvent>,
        opened: Vec<Window>,
        owned: std::rc::Rc<()>,
    }

    impl App for Desk {
        type State = Heard;
        type Msg = ();
        fn update(_: &mut Heard, _: (), _: &mut Outbox<()>) {}
        fn on_event(state: &mut Heard, name: &str, event: Event<'_>, control: &mut Control, _: &mut Outbox<()>) {
            match name {
                "add" => {
                    state.count += 1;
                    log(Level::Info, "desk", || format!("now {}", state.count));
                }
                "open" => {
                    let owned = state.owned.clone();
                    let first = move || Heard { owned: owned.clone(), ..Heard::default() };
                    let config = Config::new("Panel").child(state.opened.is_empty()).position(3.0, 4.0);
                    state.opened.push(open::<Desk>(&config, first).unwrap());
                }
                "act" => {
                    let window = state.opened[0];
                    window.set_title("New");
                    window.set_size(f64::NAN, 50.0);
                    window.set_position(f64::NAN, 1.0);
                    window.set_position(5.0, 6.0);
                    window.set_zoom(f64::NAN);
                    window.set_zoom(99.0);
                    window.set_color_scheme(Some(ColorScheme::Dark));
                    window.set_color_scheme(Some(ColorScheme::Light));
                    window.set_color_scheme(None);
                    window.set_on_top(true);
                    window.set_full_screen(true);
                    window.set_minimized(false);
                    window.focus();
                    window.ask_to_close();
                    window.close();
                }
                "send" => state.opened[0].send("say \"hi\" </script>"),
                "refuse" => control.prevent_default(),
                "choose" => assert_eq!(crate::native::call(crate::dialog::OpenFile::new("opened")), Ok(Ok(()))),
                _ => state.heard.extend(WindowEvent::read(&event)),
            }
        }
        fn view(state: &Heard) -> Element {
            let names = ["add", "open", "act", "send", "refuse", "hear", "choose"];
            let button = |name| Element::node(Node::new("button").unwrap().attr("data-on-click", name).unwrap());
            let main = names.into_iter().fold(Node::new("main").unwrap(), |main, name| main.child(button(name)).unwrap());
            Element::node(main.child(Element::text(&format!("{} {:?}", state.count, state.heard))).unwrap())
        }
        fn message(_: &str) -> Option<()> {
            None
        }
    }

    fn desk() -> Windows {
        let config = Config::new("Desk");
        let mut windows = Windows::new(&config, Host::new::<Desk>(&config, Heard::default));
        assert_eq!(windows.next().unwrap(), (1, Act::Bar(vec![Menu::edit(), Menu::window()])), "a menu bar comes first");
        assert_eq!(windows.next().unwrap(), (1, Act::Open { config: Box::new(config), above: None }));
        ask(&mut windows, 1, "start", b"");
        windows
    }

    pub fn ask(windows: &mut Windows, window: u64, call: &str, body: &[u8]) -> (u16, String) {
        let answer = windows.answer(window, "POST", &format!("app://localhost/__app/{call}"), body);
        (answer.status, String::from_utf8(answer.body).unwrap())
    }

    /// Clicks the button with this place in `names`.
    fn click(windows: &mut Windows, window: u64, button: u32) -> String {
        let words = [0, 1, button, 0, 0].map(u32::to_le_bytes);
        let (status, answer) = ask(windows, window, "event", words.as_flattened());
        assert_eq!(status, 200);
        answer
    }

    pub fn acts(windows: &mut Windows) -> Vec<(u64, Act)> {
        std::iter::from_fn(|| windows.next()).collect()
    }

    /// The scripts that wait to run, without the name they all call.
    pub fn scripts(windows: &mut Windows) -> Vec<(u64, String)> {
        let script = |act| match act {
            Act::Script(code) => String::from(code.strip_prefix("globalThis.__app?.").unwrap()),
            other => format!("{other:?}"),
        };
        acts(windows).into_iter().map(|(window, act)| (window, script(act))).collect()
    }

    #[test]
    fn each_window_runs_its_own_app_and_logs_its_own_records() {
        let mut windows = desk();
        click(&mut windows, 1, 0);
        click(&mut windows, 1, 1);
        ask(&mut windows, 2, "start", b"");
        assert!(click(&mut windows, 2, 0).contains("\"1 []\""));
        assert!(click(&mut windows, 1, 0).contains("\"2 []\""));
        assert_eq!(ask(&mut windows, 2, "log", b"").1, r#"[["info","desk","now 1"]]"#);
        assert_eq!(ask(&mut windows, 1, "log", b"").1, r#"[["info","desk","now 1"],["info","desk","now 2"]]"#);
        assert_eq!(ask(&mut windows, 2, "stop", b"").0, 200);
        click(&mut windows, 1, 0);
        assert_eq!(ask(&mut windows, 1, "log", b"").1, r#"[["info","desk","now 3"]]"#, "the other window still logs");
        assert_eq!(ask(&mut windows, 9, "start", b"").0, 404);
    }

    #[test]
    fn what_a_handler_asks_of_a_window_is_done_in_order() {
        let mut windows = desk();
        click(&mut windows, 1, 1);
        let config = Box::new(Config::new("Panel").child(true).position(3.0, 4.0));
        assert_eq!(acts(&mut windows), [(2, Act::Open { config, above: Some(1) }), (2, Act::Position(3.0, 4.0))]);
        click(&mut windows, 1, 2);
        assert_eq!(acts(&mut windows), [
            Act::Title("New".to_owned()), Act::Size(1.0, 50.0), Act::Position(5.0, 6.0), Act::Zoom(10.0),
            Act::Dark(Some(true)), Act::Dark(Some(false)), Act::Dark(None),
            Act::OnTop(true), Act::FullScreen(true), Act::Minimized(false), Act::Focus, Act::AskToClose, Act::Close,
        ].map(|act| (2, act)));
        assert_eq!(open::<Desk>(&Config::new("Lost"), Heard::default), Err(Error::NotRunning));
        assert_eq!(this(), None);
    }

    #[test]
    fn events_wait_for_the_app_and_text_arrives_as_text() {
        let mut windows = desk();
        click(&mut windows, 1, 1);
        acts(&mut windows);
        windows.happened(2, Happened::Focused);
        windows.happened(2, Happened::Resized(300.5, 200.0));
        click(&mut windows, 1, 3);
        assert_eq!(acts(&mut windows), []);
        ask(&mut windows, 2, "start", b"");
        windows.happened(2, Happened::Moved(-1.0, 2.0));
        windows.happened(2, Happened::Blurred);
        let expected = [
            r#"("window-focus", {}, false)"#, r#"("window-resize", {"width":300.5,"height":200}, false)"#,
            r#"("window-message", {"from":1,"text":"say \"hi\" </script>"}, false)"#,
            r#"("window-move", {"x":-1,"y":2}, false)"#, r#"("window-blur", {}, false)"#,
        ];
        assert_eq!(scripts(&mut windows), expected.map(|script| (2, script.to_owned())));
    }

    #[test]
    fn a_window_closes_unless_its_app_keeps_it() {
        let mut windows = desk();
        let asked = [(1, r#"("window-close", {}, true)"#.to_owned())];
        windows.happened(1, Happened::CloseAsked);
        assert_eq!(scripts(&mut windows), asked);
        assert_eq!(ask(&mut windows, 1, "keep", b"").0, 200);
        windows.happened(1, Happened::CloseAsked);
        assert_eq!(scripts(&mut windows), asked);
        assert_eq!(windows.answer(1, "GET", "app://localhost/__app/close", b"").status, 404);
        assert_eq!(acts(&mut windows), []);
        assert_eq!(ask(&mut windows, 1, "close", b"").0, 200);
        assert_eq!(acts(&mut windows), [(1, Act::Close)]);
    }

    #[test]
    fn a_page_that_cannot_answer_does_not_keep_its_window_open() {
        let mut windows = desk();
        windows.happened(1, Happened::CloseAsked);
        acts(&mut windows);
        windows.happened(1, Happened::CloseAsked);
        assert_eq!(acts(&mut windows), [(1, Act::Close)], "it never answered the first time");
        click(&mut windows, 1, 1);
        acts(&mut windows);
        windows.happened(2, Happened::CloseAsked);
        assert_eq!(acts(&mut windows), [(2, Act::Close)], "its app has not started");
        ask(&mut windows, 1, "start", b"");
        windows.happened(1, Happened::CloseAsked);
        assert_eq!(scripts(&mut windows)[0].1, r#"("window-close", {}, true)"#, "a new page is asked again");
    }

    #[test]
    fn a_closed_window_drops_its_app_takes_its_dialogs_and_tells_its_opener() {
        let owned = std::rc::Rc::new(());
        let state = owned.clone();
        let config = Config::new("Desk");
        let first = move || Heard { owned: state.clone(), ..Heard::default() };
        let mut windows = Windows::new(&config, Host::new::<Desk>(&config, first));
        ask(&mut windows, 1, "start", b"");
        click(&mut windows, 1, 1); // 2, a child
        click(&mut windows, 1, 1); // 3, not one
        ask(&mut windows, 3, "start", b"");
        click(&mut windows, 3, 1); // 4, a child of 3
        click(&mut windows, 1, 1); // 5, no child
        acts(&mut windows);
        // The closure and the app of 1, the closures of the other four, and the app of 3.
        assert_eq!(std::rc::Rc::strong_count(&owned), 8);
        windows.happened(3, Happened::Closed);
        assert_eq!(std::rc::Rc::strong_count(&owned), 6);
        assert_eq!(scripts(&mut windows), [
            (4, "Close".to_owned()), (1, r#"("window-closed", {"window":3}, false)"#.to_owned()),
        ]);
        windows.happened(3, Happened::Closed);
        windows.happened(4, Happened::Closed);
        assert_eq!(acts(&mut windows), [], "nobody is left to hear of the closed window's own");
        windows.happened(1, Happened::Closed);
        assert_eq!(acts(&mut windows), [(2, Act::Close)]);
        drop(windows);
        assert_eq!(std::rc::Rc::strong_count(&owned), 1);
    }

    #[test]
    fn a_panels_answer_goes_to_the_window_that_asked() {
        crate::dialog::answer_with(|_| vec!["/a".into()]);
        let mut windows = desk();
        click(&mut windows, 1, 1);
        ask(&mut windows, 2, "start", b"");
        acts(&mut windows);
        for window in [2, 1] {
            click(&mut windows, window, 6);
            assert_eq!(scripts(&mut windows), [(window, r#"("opened", ["/a"])"#.to_owned())]);
        }
    }

    #[test]
    fn a_second_run_that_is_refused_leaves_the_windows_alone() {
        let mut windows = desk();
        let config = Config::new("Second");
        drop(Windows::new(&config, Host::new::<Desk>(&config, Heard::default)));
        click(&mut windows, 1, 0);
        assert_eq!(ask(&mut windows, 1, "log", b"").1, r#"[["info","desk","now 1"]]"#);
    }

    #[test]
    fn each_event_is_read_and_no_other_is() {
        let read = |name, detail| WindowEvent::read(&Event::Custom { name, detail });
        let resized = WindowEvent::Resized { width: 3.5, height: 2.0 };
        assert_eq!(read("window-resize", r#"{"width":3.5,"height":2}"#), Some(resized));
        assert_eq!(read("window-move", r#"{"x":-1,"y":2}"#), Some(WindowEvent::Moved { x: -1.0, y: 2.0 }));
        assert_eq!(read("window-change", "{}"), Some(WindowEvent::Changed));
        assert_eq!(read("window-focus", "{}"), Some(WindowEvent::Focused));
        assert_eq!(read("window-blur", "{}"), Some(WindowEvent::Blurred));
        assert_eq!(read("window-close", "{}"), Some(WindowEvent::CloseAsked));
        let read_text = format!("{:?}", read("window-message", r#"{"from":4,"text":"a"}"#));
        assert_eq!(read_text, r#"Some(Message { from: Window(4), text: "a" })"#);
        assert_eq!(read("menu", r#"{"item":"save"}"#), Some(WindowEvent::Menu { item: "save".to_owned() }));
        assert_eq!(read("shortcut", r#"{"name":"find"}"#), Some(WindowEvent::Shortcut { name: "find".to_owned() }));
        for (detail, why) in [
            (r#"{"name":"find","why":"taken"}"#, Refusal::Taken), (r#"{"name":"find","why":"no-key"}"#, Refusal::NoKey),
            (r#"{"name":"find","why":"failed"}"#, Refusal::Failed),
        ] {
            let refused = WindowEvent::ShortcutRefused { name: "find".to_owned(), why };
            assert_eq!(read("shortcut-refused", detail), Some(refused));
        }
        assert_eq!(format!("{:?}", read("window-closed", r#"{"window":2}"#)), "Some(Closed { window: Window(2) })");
        for (name, detail) in [("window-resize", "{}"), ("window-move", "null"), ("window-closed", "?"), ("menu", "{}"), ("shortcut", "{}"), ("other", "{}")] {
            assert_eq!(read(name, detail), None, "{name}");
        }
        assert_eq!(WindowEvent::read(&Event::Input { value: "{}" }), None);
    }
}

/// A plugin that needs both permissions and says when it runs.
struct Record<'a>(&'a std::cell::Cell<u32>);

impl native::Plugin for Record<'_> {
    type Answer = &'static str;
    const NEEDS: &'static [native::Permission] = &[native::Permission::Camera, native::Permission::Microphone];

    fn run(self) -> &'static str {
        self.0.set(self.0.get() + 1);
        "recorded"
    }
}

#[test]
fn a_plugin_runs_only_when_all_it_needs_is_allowed() {
    use native::{Access, Denied, Permission};
    let ran = std::cell::Cell::new(0);
    for access in [Access::Undeclared, Access::NotAsked, Access::Refused, Access::Blocked, Access::Unsupported] {
        for missing in [Permission::Camera, Permission::Microphone] {
            let state = |asked| if asked == missing { access } else { Access::Allowed };
            assert_eq!(native::call_with(Record(&ran), state), Err(Denied { permission: missing, access }));
        }
    }
    assert_eq!(ran.get(), 0, "it ran without a permission");
    assert_eq!(native::call_with(Record(&ran), |_| Access::Allowed), Ok("recorded"));
    assert_eq!(ran.get(), 1);
}

#[test]
fn a_permission_without_a_reason_in_the_metadata_is_undeclared_whatever_the_system_says() {
    use native::{Access, access_of};
    for status in 0..5 {
        assert_eq!(access_of(false, Some(status)), Access::Undeclared);
    }
    let read = [0, 1, 2, 3, 4].map(|status| access_of(true, Some(status)));
    assert_eq!(read, [Access::NotAsked, Access::Blocked, Access::Refused, Access::Allowed, Access::Blocked]);
    assert_eq!(access_of(true, None), Access::Unsupported);
}

/// This test program is not in an app, so nothing is declared; asking must not stop it, and shows nothing.
#[test]
fn outside_an_app_nothing_is_asked_and_a_plugin_says_why() {
    use native::{Access, Badge, Permission, access, ask, call};
    let expected = if cfg!(target_os = "macos") { Access::Undeclared } else { Access::Unsupported };
    for permission in [Permission::Camera, Permission::Microphone] {
        ask(permission);
        assert_eq!(access(permission), expected);
    }
    let denied = call(Record(&std::cell::Cell::new(0))).unwrap_err();
    assert_eq!((denied.permission, denied.access), (Permission::Camera, expected));
    let said = denied.to_string();
    assert!(said.starts_with("camera: ") && (said.contains("app.json") || !cfg!(target_os = "macos")), "{said}");
    assert_eq!(call(Badge("3".into())), Ok(None), "no window is open");
}

/// `test.py` sends the same script through a real page.
#[test]
fn the_paths_reach_the_app_as_they_were_chosen() {
    let chosen = ["/tmp/a \"b\" \\ é\u{2028}.png", "/tmp/日本.jpg"];
    for paths in [&chosen[..], &chosen[..1], &[]] {
        let script = dialog::script("opened", paths.iter().map(|&path| path.to_owned()).collect());
        let detail = script.strip_prefix("globalThis.__app?.(\"opened\", ").unwrap().strip_suffix(')').unwrap();
        let read = dialog::paths(&Event::Custom { name: "opened", detail }).unwrap();
        assert_eq!(read, paths.iter().map(std::path::PathBuf::from).collect::<Vec<_>>());
    }
}

#[test]
fn an_event_that_answers_no_panel_has_no_paths() {
    for detail in ["null", "{}", "\"/tmp/a\"", "[1]", "[\"/tmp/a\", null]", "[", ""] {
        assert_eq!(dialog::paths(&Event::Custom { name: "opened", detail }), None, "{detail}");
    }
    assert_eq!(dialog::paths(&Event::Input { value: "[]" }), None);
}

#[test]
fn a_panel_needs_a_window_and_an_event_of_the_apps_own() {
    use dialog::{NotShown, OpenFile, SaveFile, answer_with};
    let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let heard = asked.clone();
    for _ in 0..2 {
        assert_eq!(native::call(OpenFile::new("opened")), Ok(Err(NotShown::NoWindow)));
        assert_eq!(native::call(SaveFile::new("saved", "a.txt")), Ok(Err(NotShown::NoWindow)));
        for name in ["", "click", "input", "Opened", "a b", "a\"b"] {
            assert_eq!(native::call(OpenFile::new(name)), Ok(Err(NotShown::BadEvent)), "{name}");
            assert_eq!(native::call(SaveFile::new(name, "a.txt")), Ok(Err(NotShown::BadEvent)), "{name}");
        }
        // The second time round with a stand-in for the user, which only hears of what can be answered.
        let heard = heard.clone();
        answer_with(move |event| {
            heard.borrow_mut().push(event.to_owned());
            Vec::new()
        });
    }
    assert_eq!(*asked.borrow(), ["opened", "saved"]);
}

#[test]
fn a_dot_before_an_extension_is_left_out_and_an_empty_one_is_no_extension() {
    let expected = dialog::OpenFile::new("opened").extensions(&["png", "tar.gz"]);
    assert_eq!(dialog::OpenFile::new("opened").extensions(&[".png", "", ".", "tar.gz"]), expected);
    assert_ne!(expected, dialog::OpenFile::new("opened"));
}

#[test]
fn a_picture_that_cannot_be_taken_is_an_error() {
    let taken = std::thread::spawn(|| picture::<Counter>(&Config::new("Counter"), || 0)).join().unwrap();
    let expected = if cfg!(target_os = "macos") { Error::NotMainThread } else { Error::Unsupported };
    assert_eq!(taken, Err(expected));
}

/// `picture.js` builds these two paths from the names it holds.
#[test]
fn the_page_can_say_that_it_is_ready_for_a_picture() {
    let host = Host::new::<Counter>(&Config::new("Counter"), || 0);
    let script = get(&host, "/__app/picture.js");
    assert_eq!((script.status, script.content_type.as_str()), (200, "text/javascript; charset=utf-8"));
    let script = String::from_utf8(script.body).unwrap();
    for url in [host::READY, host::FAILED] {
        let name = url.strip_prefix("app://localhost/__app/").unwrap();
        assert!(script.contains(&format!("tell(\"{name}\")")), "{name}");
    }
}

#[test]
fn a_pixel_is_found_by_its_column_and_row() {
    let picture = Picture { width: 2, height: 2, rgba: (0..16).collect() };
    assert_eq!(picture.pixel(1, 0), Some([4, 5, 6, 7]));
    assert_eq!(picture.pixel(0, 1), Some([8, 9, 10, 11]));
    for (x, y) in [(2, 0), (0, 2), (usize::MAX, 0), (1, usize::MAX)] {
        assert_eq!(picture.pixel(x, y), None, "{x},{y}");
    }
}

/// Read here with the PNG specification's own layout; `test.py` reads real pictures with other programs.
#[test]
fn a_png_holds_every_row_with_its_check_sums() {
    let picture = Picture { width: 1, height: 2, rgba: vec![1, 2, 3, 255, 4, 5, 6, 255] };
    let png = picture.png();
    let mut rest = png.strip_prefix(b"\x89PNG\r\n\x1a\n").unwrap();
    let mut chunks = Vec::new();
    while let Some((length, more)) = rest.split_first_chunk::<4>() {
        let (body, more) = more.split_at(4 + u32::from_be_bytes(*length) as usize);
        let (check, more) = more.split_first_chunk::<4>().unwrap();
        assert_eq!(u32::from_be_bytes(*check), compress::crc32(body));
        chunks.push((&body[..4], &body[4..]));
        rest = more;
    }
    let kinds: Vec<_> = chunks.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(kinds, [b"IHDR", b"sRGB", b"IDAT", b"IEND"]);
    assert_eq!(chunks[0].1, [0, 0, 0, 1, 0, 0, 0, 2, 8, 6, 0, 0, 0]);
    let data = chunks[2].1;
    let (stream, sum) = data[2..].split_last_chunk::<4>().unwrap();
    assert_eq!(compress::inflate(stream, 100).unwrap(), [0, 1, 2, 3, 255, 0, 4, 5, 6, 255]);
    // The two sums of RFC 1950: one more than the sum of the bytes, and the sum of those sums.
    assert_eq!(u32::from_be_bytes(*sum), 1884 << 16 | 532);
    assert_eq!(u16::from_be_bytes([data[0], data[1]]) % 31, 0);
}

#[test]
fn an_offscreen_app_that_cannot_open_is_an_error() {
    let opened = std::thread::spawn(|| offscreen::Offscreen::open::<Counter>(&Config::new("Counter"), || 0).err());
    let expected = if cfg!(target_os = "macos") { Error::NotMainThread } else { Error::Unsupported };
    assert_eq!(opened.join().unwrap(), Some(expected));
}

#[test]
fn text_is_typed_as_one_key_for_each_character() {
    let typed = |text| offscreen::keys(text).map(|(character, _)| character).collect::<String>();
    assert_eq!(typed("a \u{e9}\u{1f600}"), "a \u{e9}\u{1f600}");
    // A new line is Enter however it is written, and what is no key is left out.
    assert_eq!(typed("a\nb\r\nc\rd\n\ne\t"), "a\rb\rc\rd\r\re\t");
    assert_eq!(typed("\0a\u{1b}\u{7f}\u{f702}\u{9f}b"), "ab");
    let enter = offscreen::Key::Enter.event();
    assert_eq!(offscreen::keys("\n").collect::<Vec<_>>(), [enter]);
}

#[test]
fn input_reaches_the_page_in_the_order_it_was_given() {
    use offscreen::{Input, Line};
    let go = |line: &mut Line| std::iter::from_fn(|| line.next()).collect::<Vec<_>>();
    let (press, release, key) = (Input::Press(1.0, 1.0), Input::Release(1.0, 1.0), Input::Key('a', 0));
    let mut line = Line::default();
    for input in [press, release, key, key, press] {
        line.push(input);
    }
    assert_eq!(go(&mut line), [press, release]);
    line.drawn();
    assert_eq!(go(&mut line), [], "the release may still be on its way");
    line.drawn();
    assert_eq!(go(&mut line), [key, key]);
    for _ in 0..3 {
        line.drawn();
        assert_eq!(go(&mut line), [], "each key goes down and up");
    }
    line.drawn();
    assert_eq!(go(&mut line), [press]);
}

/// A game passes on every move, many for each picture; a key must not wait for them all.
#[test]
fn moves_in_a_row_hold_up_a_key_for_two_pictures() {
    use offscreen::{Input, Line};
    let mut line = Line::default();
    for x in 0..100 {
        line.push(Input::Move(f64::from(x), 0.0));
        assert!(line.next().is_some());
    }
    line.push(Input::Key('a', 0));
    line.push(Input::Move(0.0, 0.0));
    for _ in 0..2 {
        assert_eq!(line.next(), None);
        line.drawn();
    }
    assert_eq!(line.next(), Some(Input::Key('a', 0)));
}

mod menus {
    use super::several::{acts, ask, scripts};
    use super::*;
    use crate::menu::{Entry, Item, Menu, Tray, choose, set_menus, set_tray, show_menu};
    use crate::windows::{Act, Happened, Windows};
    use ui_state::events::data::Modifiers;
    use ui_state::reactive::Reactive;
    use ui_state::shortcuts::Shortcut;
    use ui_state::signals::Signal;

    /// An editor whose File menu follows a signal. A typed word is what to do.
    struct Editor;

    struct Draft {
        graph: Reactive<bool>,
        dirty: Signal,
        chosen: Vec<String>,
    }

    fn file(dirty: bool) -> Menu {
        let save = Item::new("Save", "save").shortcut(&Shortcut::new("S", COMMAND)).unwrap().enabled(dirty);
        let more = Menu::new("More").item(Item::new("Wrap lines", "wrap").checked(dirty));
        Menu::new("File").item(save).separator().menu(more)
    }

    const COMMAND: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, meta: true };

    fn one(name: &str) -> Menu {
        Menu::new("One").item(Item::new("One", name))
    }

    fn draft() -> Draft {
        let mut graph = Reactive::new();
        let dirty = graph.signal(false);
        graph.effect(move |cx| {
            set_menus(vec![file(*cx.read(dirty)?), Menu::edit()]);
            None
        });
        graph.after_apply().unwrap();
        Draft { graph, dirty, chosen: Vec::new() }
    }

    impl App for Editor {
        type State = Draft;
        type Msg = ();
        fn update(_: &mut Draft, _: (), _: &mut Outbox<()>) {}
        fn on_event(state: &mut Draft, _: &str, event: Event<'_>, _: &mut Control, _: &mut Outbox<()>) {
            if let Some(WindowEvent::Menu { item }) = WindowEvent::read(&event) {
                return state.chosen.push(item);
            }
            let Event::Input { value } = event else { return };
            match value {
                "same" => set_menus(vec![file(false), Menu::edit()]),
                "type" => state.graph.set(state.dirty, true).unwrap(),
                "tray" => set_tray(Some(Tray::new("Editor", one("tray")).image(b"png"))),
                "no tray" => set_tray(None),
                "point" => show_menu(one("point")),
                "open" => _ = open::<Editor>(&Config::new("Other"), draft).unwrap(),
                name => choose(name),
            }
            state.graph.after_apply().unwrap();
        }
        fn view(state: &Draft) -> Element {
            let main = Node::new("main").unwrap().attr("data-on-input", "do").unwrap().attr("data-on-menu", "menu").unwrap();
            Element::node(main.child(Element::text(&state.chosen.join(" "))).unwrap())
        }
        fn message(_: &str) -> Option<()> {
            None
        }
    }

    /// An editor in window 1, and what its start asked for.
    fn editor() -> (Windows, Vec<(u64, Act)>) {
        let config = Config::new("Editor");
        let mut windows = Windows::new(&config, Host::new::<Editor>(&config, draft));
        acts(&mut windows);
        ask(&mut windows, 1, "start", b"");
        let first = acts(&mut windows);
        (windows, first)
    }

    /// Types `word` in the window and says what it asked for.
    fn say(windows: &mut Windows, window: u64, word: &str) -> Vec<(u64, Act)> {
        let body = [[1, 0].map(u32::to_le_bytes).as_flattened(), word.as_bytes()].concat();
        assert_eq!(ask(windows, window, "event", &body).0, 200, "{word}");
        acts(windows)
    }

    /// The name and number of each item.
    fn numbers(menus: &[Menu]) -> Vec<(String, u64)> {
        let mut found = Vec::new();
        for menu in &mut menus.to_vec() {
            menu.items(&mut |item| found.push((item.name.clone(), item.number)));
        }
        found
    }

    fn bar(acts: &[(u64, Act)]) -> &[Menu] {
        let [(_, Act::Bar(menus))] = acts else { panic!("{acts:?}") };
        menus
    }

    /// Without the numbers, which are never the same twice.
    fn plain(mut menus: Vec<Menu>) -> Vec<Menu> {
        menus.iter_mut().for_each(|menu| menu.items(&mut |item| item.number = 0));
        menus
    }

    #[test]
    fn a_chosen_item_reaches_the_handler_of_the_app_that_set_the_menu() {
        let (mut windows, first) = editor();
        let save = numbers(bar(&first))[0].clone();
        assert_eq!(save.0, "save");
        windows.chosen(save.1);
        assert_eq!(scripts(&mut windows), [(1, r#"("menu", {"item":"save"}, false)"#.to_owned())]);
        // What the page then sends.
        let name = "menu";
        let words = [4, 0, name.len() as u32].map(u32::to_le_bytes);
        let body = [words.as_flattened(), name.as_bytes(), br#"{"item":"save"}"#].concat();
        let (status, answer) = ask(&mut windows, 1, "event", &body);
        assert_eq!(status, 200);
        assert!(answer.contains("save"), "the handler ran, and the page shows what it did: {answer}");
        windows.chosen(save.1 + 1000);
        assert_eq!(acts(&mut windows), [], "no such item");
    }

    #[test]
    fn a_menu_follows_the_signals_it_reads() {
        let (mut windows, first) = editor();
        assert_eq!(plain(bar(&first).to_vec()), [file(false), Menu::edit()]);
        assert_eq!(say(&mut windows, 1, "nothing"), [], "no signal changed");
        assert_eq!(say(&mut windows, 1, "same"), [], "the menu that is there already");
        let old = numbers(bar(&first));
        let changed = say(&mut windows, 1, "type");
        assert_eq!(plain(bar(&changed).to_vec()), [file(true), Menu::edit()], "Save is on, and Wrap lines checked");
        windows.chosen(old[0].1);
        assert_eq!(acts(&mut windows), [], "an item of the menu that was there before");
        windows.chosen(numbers(bar(&changed))[1].1);
        assert_eq!(scripts(&mut windows), [(1, r#"("menu", {"item":"wrap"}, false)"#.to_owned())]);
        ask(&mut windows, 1, "start", b"");
        let again = acts(&mut windows);
        assert_eq!(plain(bar(&again).to_vec()), [file(false), Menu::edit()], "a new page starts from the first state");
    }

    #[test]
    fn the_tray_and_a_menu_at_the_pointer_have_items_of_their_own() {
        let (mut windows, first) = editor();
        let shown = say(&mut windows, 1, "tray");
        let [(1, Act::Tray(Some(tray)))] = &shown[..] else { panic!("{shown:?}") };
        assert_eq!((tray.title.as_str(), tray.image.as_deref()), ("Editor", Some(&b"png"[..])));
        assert_eq!(say(&mut windows, 1, "tray"), [], "the same tray again");
        let pointed = say(&mut windows, 1, "point");
        let [(1, Act::Popup(menu))] = &pointed[..] else { panic!("{pointed:?}") };
        let each = [numbers(bar(&first))[0].1, numbers(&[tray.menu.clone()])[0].1, numbers(&[menu.clone()])[0].1];
        each.iter().for_each(|number| windows.chosen(*number));
        let expected = ["save", "tray", "point"].map(|name| (1, format!(r#"("menu", {{"item":"{name}"}}, false)"#)));
        assert_eq!(scripts(&mut windows), expected);
        assert_eq!(say(&mut windows, 1, "no tray"), [(1, Act::Tray(None))]);
        windows.chosen(each[1]);
        assert_eq!(acts(&mut windows), [], "its icon is gone");
        assert_eq!(say(&mut windows, 1, "no tray"), []);
    }

    #[test]
    fn a_test_chooses_an_item_by_its_name() {
        let (mut windows, first) = editor();
        let shown = say(&mut windows, 1, "tray");
        let [(1, Act::Tray(Some(tray)))] = &shown[..] else { panic!("{shown:?}") };
        assert_eq!(say(&mut windows, 1, "wrap"), [(1, Act::Choose(numbers(bar(&first))[1].1))]);
        assert_eq!(say(&mut windows, 1, "tray"), [], "a word of its own here");
        assert_eq!(say(&mut windows, 1, "Save"), [], "a label is not a name");
        choose("tray");
        assert_eq!(say(&mut windows, 1, "none"), [(1, Act::Choose(numbers(&[tray.menu.clone()])[0].1))]);
    }

    #[test]
    fn a_closed_window_takes_its_menus_with_it() {
        let (mut windows, first) = editor();
        let other = say(&mut windows, 1, "open")[0].0;
        say(&mut windows, 1, "tray");
        ask(&mut windows, other, "start", b"");
        let second = acts(&mut windows);
        assert_eq!(second[0].0, other, "the app that set the bar last has it");
        windows.chosen(numbers(bar(&first))[0].1);
        assert_eq!(acts(&mut windows), []);
        windows.happened(other, Happened::Closed);
        let default = Act::Bar(vec![Menu::edit(), Menu::window()]);
        let closed = acts(&mut windows);
        assert_eq!(closed[0], (other, default), "the bar is the first one again, and the tray of 1 is still there");
        assert!(matches!(closed[1..], [(1, Act::Script(_))]), "{closed:?}");
        windows.chosen(numbers(bar(&second))[0].1);
        assert_eq!(acts(&mut windows), []);
        let again = say(&mut windows, 1, "type");
        assert_eq!(plain(bar(&again).to_vec()), [file(true), Menu::edit()]);
        windows.happened(1, Happened::Closed);
        assert!(matches!(acts(&mut windows)[..], [(1, Act::Bar(_)), (1, Act::Tray(None))]));
    }

    #[test]
    fn outside_of_an_app_there_is_no_menu_to_set() {
        let (mut windows, _) = editor();
        set_menus(vec![one("lost")]);
        set_tray(Some(Tray::new("Lost", one("lost"))));
        show_menu(one("lost"));
        assert_eq!(say(&mut windows, 1, "nothing"), []);
    }

    #[test]
    fn a_shortcut_has_the_key_that_the_system_knows() {
        let key = |name: &str| Item::new("", "").shortcut(&Shortcut::new(name, COMMAND)).map(|item| item.key);
        for (name, expected) in [
            ("s", "s"), ("S", "s"), ("É", "é"), (",", ","), (" ", " "), ("Enter", "\r"), ("Tab", "\t"),
            ("Escape", "\u{1b}"), ("Backspace", "\u{8}"), ("Delete", "\u{7f}"), ("ArrowUp", "\u{f700}"),
            ("ArrowDown", "\u{f701}"), ("ArrowLeft", "\u{f702}"), ("ArrowRight", "\u{f703}"), ("F1", "\u{f704}"),
            ("F12", "\u{f70f}"), ("F20", "\u{f717}"), ("Home", "\u{f729}"), ("End", "\u{f72b}"),
            ("PageUp", "\u{f72c}"), ("PageDown", "\u{f72d}"),
        ] {
            assert_eq!(key(name).as_deref(), Ok(expected), "{name}");
        }
        for name in ["", "\n", "Shift", "F0", "F21", "Fn", "Dead", "ss"] {
            assert_eq!(key(name), Err(Error::NoSuchKey), "{name:?}");
        }
        let held = Modifiers { shift: true, ..COMMAND };
        assert_eq!(Item::new("", "").shortcut(&Shortcut::new("Z", held)).unwrap().held, held);
    }

    #[test]
    fn an_item_is_on_unless_told_and_the_usual_menus_are_the_systems() {
        let item = Item::new("One", "one");
        assert_eq!((item.enabled, item.checked), (true, false));
        let item = item.enabled(false).checked(true);
        assert_eq!((item.enabled, item.checked), (false, true));
        for menu in [Menu::edit(), Menu::window()] {
            assert!(menu.entries.iter().all(|entry| matches!(entry, Entry::System(_) | Entry::Separator)));
        }
    }
}

mod keys {
    use super::several::{acts, ask, scripts};
    use super::*;
    use crate::shortcuts::{Keys, Refusal, press, register, unregister};
    use crate::windows::{Act, Happened, Windows};
    use ui_state::events::data::Modifiers;
    use ui_state::shortcuts::Shortcut;

    const OPTION: Modifiers = Modifiers { shift: false, ctrl: false, alt: true, meta: false };

    /// An app that holds Option-F as "find", and shows what it hears. A typed word is what to do.
    struct Finder;

    impl App for Finder {
        type State = Vec<WindowEvent>;
        type Msg = ();
        fn update(_: &mut Self::State, _: (), _: &mut Outbox<()>) {}
        fn on_event(heard: &mut Self::State, _: &str, event: Event<'_>, _: &mut Control, _: &mut Outbox<()>) {
            heard.extend(WindowEvent::read(&event));
            let Event::Input { value } = event else { return };
            match value {
                "press" => press("find"),
                "end" => unregister("find"),
                "open" => _ = open::<Finder>(&Config::new("Other"), start).unwrap(),
                key => register("find", &Shortcut::new(key, OPTION)).unwrap(),
            }
        }
        fn view(heard: &Self::State) -> Element {
            let main = Node::new("main").unwrap().attr("data-on-input", "do").unwrap();
            let main = main.attr("data-on-shortcut", "keys").unwrap();
            Element::node(main.child(Element::text(&format!("{heard:?}"))).unwrap())
        }
        fn message(_: &str) -> Option<()> {
            None
        }
    }

    fn start() -> Vec<WindowEvent> {
        register("find", &Shortcut::new("F", OPTION)).unwrap();
        Vec::new()
    }

    /// A finder in window 1, and the number of its shortcut.
    fn finder() -> (Windows, u64) {
        let config = Config::new("Finder");
        let mut windows = Windows::new(&config, Host::new::<Finder>(&config, start));
        acts(&mut windows);
        ask(&mut windows, 1, "start", b"");
        let first = acts(&mut windows);
        let [(1, Act::Hold(number, Keys { key: 'f', held: OPTION }))] = first[..] else { panic!("{first:?}") };
        (windows, number)
    }

    /// Types `word` in the window and says what it asked for.
    fn say(windows: &mut Windows, window: u64, word: &str) -> Vec<(u64, Act)> {
        let body = [[1, 0].map(u32::to_le_bytes).as_flattened(), word.as_bytes()].concat();
        assert_eq!(ask(windows, window, "event", &body).0, 200, "{word}");
        acts(windows)
    }

    #[test]
    fn a_registered_shortcut_is_triggered_and_unregistered() {
        let (mut windows, find) = finder();
        assert_eq!(say(&mut windows, 1, "press"), [(1, Act::Press(find))]);
        windows.pressed(find);
        assert_eq!(scripts(&mut windows), [(1, r#"("shortcut", {"name":"find"}, false)"#.to_owned())]);
        // What the page then sends.
        let words = [4, 0, "shortcut".len() as u32].map(u32::to_le_bytes);
        let body = [words.as_flattened(), b"shortcut", br#"{"name":"find"}"#].concat();
        let (_, answer) = ask(&mut windows, 1, "event", &body);
        assert!(answer.contains("Shortcut { name:"), "the handler ran, and the page shows it: {answer}");
        assert_eq!(say(&mut windows, 1, "end"), [(1, Act::LetGo(find))]);
        assert_eq!(say(&mut windows, 1, "end"), []);
        assert_eq!(say(&mut windows, 1, "press"), []);
        windows.pressed(find);
        assert_eq!(acts(&mut windows), [], "a press from before it was given back");
    }

    #[test]
    fn a_shortcut_that_is_taken_is_reported_and_can_be_asked_for_again() {
        let (mut windows, find) = finder();
        windows.refused(find + 1, Refusal::Failed);
        assert_eq!(acts(&mut windows), []);
        let mut number = find;
        for (why, word) in [(Refusal::Taken, "taken"), (Refusal::NoKey, "no-key"), (Refusal::Failed, "failed")] {
            windows.refused(number, why);
            let expected = format!(r#"("shortcut-refused", {{"name":"find","why":"{word}"}}, false)"#);
            assert_eq!(scripts(&mut windows), [(1, expected)]);
            assert_eq!(say(&mut windows, 1, "end"), [], "there is nothing to give back");
            let again = say(&mut windows, 1, "f");
            let [(1, Act::Hold(new, _))] = again[..] else { panic!("{again:?}") };
            number = new;
        }
    }

    #[test]
    fn a_name_has_one_shortcut_and_the_same_one_again_changes_nothing() {
        let (mut windows, find) = finder();
        assert_eq!(say(&mut windows, 1, "f"), []);
        let changed = say(&mut windows, 1, "F2");
        let [(1, Act::LetGo(old)), (1, Act::Hold(new, keys))] = changed[..] else { panic!("{changed:?}") };
        assert_eq!((old, keys), (find, Keys { key: '\u{f705}', held: OPTION }));
        windows.pressed(new);
        assert_eq!(scripts(&mut windows).len(), 1);
    }

    #[test]
    fn a_closed_window_gives_back_its_own_shortcuts() {
        let (mut windows, find) = finder();
        let other = say(&mut windows, 1, "open")[0].0;
        ask(&mut windows, other, "start", b"");
        let asked = acts(&mut windows);
        let [(_, Act::Hold(second, _))] = asked[..] else { panic!("{asked:?}") };
        assert_eq!(say(&mut windows, other, "press"), [(other, Act::Press(second))], "each app has its own names");
        windows.pressed(second);
        assert_eq!(scripts(&mut windows)[0].0, other);
        windows.happened(other, Happened::Closed);
        assert_eq!(acts(&mut windows)[0], (other, Act::LetGo(second)));
        windows.pressed(find);
        assert_eq!(scripts(&mut windows).len(), 1, "the other window's still works");
    }

    #[test]
    fn a_shortcut_needs_a_key_and_an_app() {
        assert_eq!(register("find", &Shortcut::new("Shift", OPTION)), Err(Error::NoSuchKey));
        let (mut windows, _) = finder();
        register("lost", &Shortcut::new("l", OPTION)).unwrap();
        unregister("find");
        press("find");
        windows.happened(1, Happened::Focused);
        assert_eq!(say(&mut windows, 1, "f").len(), 1, "only the window's own event");
    }
}

mod tasks {
    use super::several::{ask, scripts};
    use super::*;
    use crate::task::{DONE, NotStarted, Panicked, Task, start};
    use crate::windows::{Happened, Windows};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// An app that asks for something slow. A typed word is what to do.
    struct Asker;

    #[derive(Default)]
    struct Asked {
        /// The work can't end while a test holds this.
        gate: Arc<Mutex<()>>,
        task: Option<Task<String>>,
        answer: Option<Result<String, Panicked>>,
    }

    impl Asked {
        fn ask(&mut self, word: &str) {
            let (gate, word) = (self.gate.clone(), word.to_owned());
            let work = move || {
                drop(gate.lock());
                assert_ne!(word, "panic", "this message is part of the test");
                format!("done: {word}")
            };
            self.task = Some(start("answered", work).unwrap());
        }
    }

    impl App for Asker {
        type State = Asked;
        type Msg = ();
        fn update(_: &mut Asked, _: (), _: &mut Outbox<()>) {}
        fn on_event(state: &mut Asked, name: &str, event: Event<'_>, _: &mut Control, _: &mut Outbox<()>) {
            match (name, event) {
                ("done", _) => state.answer = state.task.as_ref().and_then(Task::take),
                (_, Event::Input { value: "forget" }) => state.task = None,
                (_, Event::Input { value: "open" }) => _ = open::<Asker>(&Config::new("Other"), Asked::default).unwrap(),
                (_, Event::Input { value }) => state.ask(value),
                _ => {}
            }
        }
        fn view(state: &Asked) -> Element {
            let main = Node::new("main").unwrap().attr("data-on-input", "do").unwrap();
            let main = main.attr("data-on-answered", "done").unwrap();
            Element::node(main.child(Element::text(&format!("{:?}", state.answer))).unwrap())
        }
        fn message(_: &str) -> Option<()> {
            None
        }
    }

    /// An asker in window 1, whose first state `first` changes, and what holds up its work.
    fn asker(first: fn(&mut Asked)) -> (Windows, Arc<Mutex<()>>) {
        let config = Config::new("Asker");
        let gate = Arc::new(Mutex::new(()));
        let held = gate.clone();
        let state = move || {
            let mut state = Asked { gate: held.clone(), ..Asked::default() };
            first(&mut state);
            state
        };
        let mut windows = Windows::new(&config, Host::new::<Asker>(&config, state));
        several::acts(&mut windows);
        (windows, gate)
    }

    /// Types `word` in the window and gives the answer of its app.
    fn say(windows: &mut Windows, window: u64, word: &str) -> String {
        let body = [[1, 0].map(u32::to_le_bytes).as_flattened(), word.as_bytes()].concat();
        let (status, answer) = ask(windows, window, "event", &body);
        assert_eq!(status, 200, "{word}");
        answer
    }

    /// Waits until this many pieces of work are done that no app has heard of.
    fn wait_for(count: usize) {
        let (done, end) = (DONE.with_borrow(Arc::clone), Instant::now() + Duration::from_secs(5));
        while done.lock().unwrap().len() < count {
            assert!(Instant::now() < end, "the work is not done");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn told(window: u64) -> Vec<(u64, String)> {
        vec![(window, r#"("answered", {}, false)"#.to_owned())]
    }

    /// What the page sends when it is told, and what the app then shows.
    fn hear(windows: &mut Windows, window: u64) -> String {
        let words = [4, 0, "answered".len() as u32].map(u32::to_le_bytes);
        ask(windows, window, "event", &[words.as_flattened(), b"answered", b"{}"].concat()).1
    }

    #[test]
    fn a_handler_returns_while_the_work_goes_on_and_the_app_hears_when_it_is_done() {
        let (mut windows, gate) = asker(|_| {});
        ask(&mut windows, 1, "start", b"");
        let held = gate.lock().unwrap();
        say(&mut windows, 1, "slow");
        assert_eq!(scripts(&mut windows), []);
        hear(&mut windows, 1);
        drop(held);
        wait_for(1);
        assert_eq!(scripts(&mut windows), told(1));
        assert_eq!(scripts(&mut windows), [], "once");
        let answer = hear(&mut windows, 1);
        assert!(answer.contains("done: slow"), "{answer}");
        assert!(!hear(&mut windows, 1).contains("done: slow"), "an answer is taken once");
    }

    #[test]
    fn the_window_that_asked_is_told_and_no_other() {
        let (mut windows, _gate) = asker(|_| {});
        ask(&mut windows, 1, "start", b"");
        say(&mut windows, 1, "open");
        ask(&mut windows, 2, "start", b"");
        several::acts(&mut windows);
        for window in [2, 1] {
            say(&mut windows, window, "x");
            wait_for(1);
            assert_eq!(scripts(&mut windows), told(window));
        }
        say(&mut windows, 2, "x");
        wait_for(1);
        windows.happened(2, Happened::Closed);
        assert_eq!(scripts(&mut windows), [(1, r#"("window-closed", {"window":2}, false)"#.to_owned())]);
    }

    #[test]
    fn work_from_the_first_state_is_told_once_the_app_has_started() {
        let (mut windows, _gate) = asker(|state| state.ask("early"));
        ask(&mut windows, 1, "start", b"");
        wait_for(1);
        assert_eq!(scripts(&mut windows), told(1));
        let answer = hear(&mut windows, 1);
        assert!(answer.contains("done: early"), "{answer}");
    }

    #[test]
    fn work_that_panics_is_an_answer() {
        let (mut windows, _gate) = asker(|_| {});
        ask(&mut windows, 1, "start", b"");
        say(&mut windows, 1, "panic");
        wait_for(1);
        assert_eq!(scripts(&mut windows), told(1));
        let answer = hear(&mut windows, 1);
        assert!(answer.contains("Err(Panicked)"), "{answer}");
    }

    #[test]
    fn nobody_is_told_of_a_task_that_was_dropped() {
        let (mut windows, gate) = asker(|_| {});
        ask(&mut windows, 1, "start", b"");
        let held = gate.lock().unwrap();
        say(&mut windows, 1, "x");
        say(&mut windows, 1, "forget");
        drop(held);
        wait_for(1);
        assert_eq!(scripts(&mut windows), []);
    }

    #[test]
    fn a_task_needs_a_window_and_an_event_of_the_apps_own() {
        assert_eq!(start("answered", || ()).unwrap_err(), NotStarted::NoWindow);
        for event in ["click", "Answered", "", "a\"b"] {
            assert_eq!(start(event, || ()).unwrap_err(), NotStarted::BadEvent, "{event}");
        }
    }
}
