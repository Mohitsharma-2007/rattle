use super::*;
use json::Value;
use ui::element::Node;
use ui_state::runtime::Outbox;

fn written<T>(item: &T, write: impl Fn(&T, &mut String)) -> String {
    let mut out = String::new();
    write(item, &mut out);
    out
}

#[test]
fn the_first_frame_keeps_text_separate_from_markup_and_keys() {
    let child = Node::new("input").unwrap().key("local");
    let parent = Node::new("label")
        .unwrap()
        .attr("title", "Go \"Δ\"")
        .unwrap()
        .child(Element::text("<b>\n"))
        .unwrap()
        .child(Element::node(child))
        .unwrap();
    assert_eq!(
        written(&Element::node(parent), tree),
        r#"["label",{"title":"Go \"Δ\""},["<b>\n",["input",{},[]]]]"#
    );
}

#[test]
fn frames_preserve_the_paths_and_arguments_of_each_patch() {
    let path = vec![2, 0];
    let changes = [
        Patch::Replace {
            path: vec![],
            with: Element::text("a"),
        },
        Patch::SetText {
            path: path.clone(),
            text: "abc".into(),
        },
        Patch::SetAttrs {
            path: vec![2],
            attrs: vec![("id".into(), "a".into())],
        },
        Patch::Insert {
            path: path.clone(),
            index: 3,
            child: Element::text("abc"),
        },
        Patch::Remove {
            path: path.clone(),
            index: 4,
        },
        Patch::Move {
            path,
            from: 3,
            to: 2,
        },
    ];
    let actual: Vec<_> = changes
        .iter()
        .map(|change| written(change, patch))
        .collect();
    assert_eq!(
        actual,
        [
            r#"["replace",[],"a"]"#,
            r#"["text",[2,0],"abc"]"#,
            r#"["attrs",[2],{"id":"a"}]"#,
            r#"["insert",[2,0],3,"abc"]"#,
            r#"["remove",[2,0],4]"#,
            r#"["move",[2,0],3,2]"#,
        ]
    );
}

struct Counter;
impl App for Counter {
    type State = usize;
    type Msg = bool;
    fn message(name: &str) -> Option<bool> {
        match name {
            "＋" => Some(false),
            "loop" => Some(true),
            _ => None,
        }
    }

    fn update(count: &mut usize, repeat: bool, outbox: &mut Outbox<bool>) {
        if repeat {
            outbox.send(true);
        } else {
            *count += 1;
        }
    }

    fn view(count: &usize) -> Element {
        Element::node(
            Node::new("button")
                .unwrap()
                .attr("data-on-click", "＋")
                .unwrap()
                .attr("data-on-keydown", "loop")
                .unwrap()
                .child(Element::text(&count.to_string()))
                .unwrap(),
        )
    }
}

fn frame(words: &[u32], text: &[u8]) -> Vec<u8> {
    let mut bytes: Vec<_> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    bytes.extend_from_slice(text);
    bytes
}

#[test]
fn event_frames_keep_signed_coordinates_and_utf8_payloads() {
    let click = frame(&[0, 2, 7, 1, u32::MAX, 42], &[]);
    assert_eq!(
        event(&click),
        Some((vec![7, 1], Event::Click { x: -1, y: 42 }))
    );
    for end in 0..click.len() {
        assert!(event(&click[..end]).is_none());
    }
    let value = "one\n東京🦊";
    let input = frame(&[1, 0], value.as_bytes());
    assert_eq!(event(&input), Some((vec![], Event::Input { value })));
    assert!(event(&frame(&[1, u32::MAX], &[])).is_none());
    assert!(event(&frame(&[1, 0], &[0xff])).is_none());
    assert!(event(&frame(&[2, 0], b"extra")).is_none());
    assert!(event(&frame(&[4, 0], &[])).is_none());
}

#[test]
fn each_frame_kind_is_the_event_it_names() {
    let payloads: [&[u8]; 4] = [&[0; 8], b"v", b"", b"Enter"];
    for (kind, name) in DELIVERED.iter().enumerate() {
        let bytes = frame(&[kind as u32, 0], payloads[kind]);
        assert_eq!(event(&bytes).map(|(_, event)| event.name()), Some(*name));
    }
}

fn dispatch(bytes: &[u8]) -> usize {
    ui_bytes(bytes.len());
    PAGE.with_borrow_mut(|slot| slot.as_mut().unwrap().bytes.copy_from_slice(bytes));
    ui_event()
}

#[test]
fn one_event_yields_only_its_own_patches() {
    assert!(start::<Counter>(0) > 0);
    let expected = br#"[false,false,[["text",[0],"1"]]]"#;
    assert_eq!(dispatch(&frame(&[0, 0, 6, 7], &[])), expected.len());
    PAGE.with_borrow(|slot| assert_eq!(slot.as_ref().unwrap().bytes, expected));
    assert_eq!(dispatch(&frame(&[2, 0], &[])), b"[false,false,[]]".len());
    assert_eq!(dispatch(&[0xff]), 0);
    assert_eq!(dispatch(&frame(&[0, 1, 9, 6], &[])), 0);
    assert_eq!(dispatch(&frame(&[1, 1], b"x")), 0);
    assert_eq!(
        dispatch(&frame(&[3, 0], b"Escape")),
        b"[false,false,null]".len()
    );
    ui_stop();
    assert!(ui_bytes(1).is_null());
    assert_eq!(ui_event(), 0);
}

fn custom(path: &[u32], name: &str, detail: &str) -> Vec<u8> {
    let mut words = vec![CUSTOM, path.len() as u32];
    words.extend_from_slice(path);
    words.push(name.len() as u32);
    let mut text = name.as_bytes().to_vec();
    text.extend_from_slice(detail.as_bytes());
    frame(&words, &text)
}

#[test]
fn a_custom_frame_names_its_event_and_carries_the_detail() {
    let detail = r#"{"value":7,"label":"東京"}"#;
    assert_eq!(
        event(&custom(&[1], "dial-change", detail)),
        Some((vec![1], Event::Custom { name: "dial-change", detail }))
    );
    assert_eq!(event(&custom(&[], "x", "")), Some((vec![], Event::Custom { name: "x", detail: "" })));
    // The name's length cannot run past the frame.
    let mut long = frame(&[CUSTOM, 0, 4], b"abc");
    assert!(event(&long).is_none());
    long.push(b'd');
    assert!(event(&long).is_some());
    for bad in ["", "Dial", "dial_change", "1dial", "dial change", "click", "input", "submit", "keydown"] {
        assert!(event(&custom(&[], bad, "null")).is_none(), "{bad:?} was let through");
    }
    assert!(event(&frame(&[CUSTOM, 0, 1], &[b'a', 0xff])).is_none());
}

struct Dial;
impl App for Dial {
    type State = i64;
    type Msg = ();
    fn message(_: &str) -> Option<()> {
        None
    }
    fn update(_: &mut i64, _: (), _: &mut Outbox<()>) {}
    fn on_event(value: &mut i64, name: &str, event: Event<'_>, _: &mut ui_state::events::Control, _: &mut Outbox<()>) {
        let Event::Custom { detail, .. } = event else { return };
        let Some(turned) = json::decode(detail).ok().and_then(|d| d.get("value").and_then(Value::as_f64)) else {
            return;
        };
        *value = turned as i64;
        if name == "turn" {
            emit::emit("value-change", Value::Object(vec![("value".into(), Value::Number(turned))].into())).unwrap();
            if turned > 5.0 {
                emit::emit("value-change", Value::Null).unwrap();
            }
        }
    }
    fn view(value: &i64) -> Element {
        Element::node(
            Node::new("x-dial")
                .unwrap()
                .attr("data-on-dial-change", "turn")
                .unwrap()
                .attr("data-on-dial-set", "set")
                .unwrap()
                .attr("value", &value.to_string())
                .unwrap(),
        )
    }
}

#[test]
fn a_handler_emits_events_that_leave_after_the_patches() {
    assert!(start::<Dial>(3) > 0);
    let answer = |len: usize| PAGE.with_borrow(|slot| String::from_utf8(slot.as_ref().unwrap().bytes[..len].to_vec()).unwrap());
    let len = dispatch(&custom(&[], "dial-change", r#"{"value":7}"#));
    assert_eq!(
        answer(len),
        r#"[false,false,[["attrs",[],{"data-on-dial-change":"turn","data-on-dial-set":"set","value":"7"}]],[["value-change",{"value":7}],["value-change",null]]]"#
    );
    let len = dispatch(&custom(&[], "dial-change", r#"{"value":2}"#));
    assert!(answer(len).ends_with(r#"[["value-change",{"value":2}]]]"#), "{}", answer(len));
    // A listener that emits nothing answers with three parts, as before.
    let len = dispatch(&custom(&[], "dial-set", r#"{"value":9}"#));
    assert_eq!(answer(len), r#"[false,false,[["attrs",[],{"data-on-dial-change":"turn","data-on-dial-set":"set","value":"9"}]]]"#);
    ui_stop();
}

#[test]
fn an_emitted_event_needs_a_name_a_listener_can_use_and_a_new_app_starts_empty() {
    for bad in ["", "Value", "value_change", "9lives", "a b"] {
        assert_eq!(emit::emit(bad, Value::Null), Err(emit::EmitError::BadName(bad.into())));
    }
    // Queued outside any dispatch: the next app must not send it.
    emit::emit("stale", Value::Null).unwrap();
    assert!(start::<Dial>(0) > 0);
    let len = dispatch(&custom(&[], "dial-set", r#"{"value":1}"#));
    let text = PAGE.with_borrow(|slot| String::from_utf8(slot.as_ref().unwrap().bytes[..len].to_vec()).unwrap());
    assert!(!text.contains("stale"), "{text}");
    ui_stop();
}

struct Asker;

impl App for Asker {
    type State = ();
    type Msg = ();
    fn message(_: &str) -> Option<()> {
        None
    }
    fn update(_: &mut (), _: (), _: &mut Outbox<()>) {}
    fn on_event(_: &mut (), name: &str, event: Event<'_>, _: &mut ui_state::events::Control, _: &mut Outbox<()>) {
        match (name, event) {
            ("ask", _) => {
                script::run("sum", "return 1;").unwrap();
                script::post("sum", Value::Number(2.0)).unwrap();
            }
            ("answer", Event::Custom { detail, .. }) => {
                emit::emit("heard", Value::Null).unwrap();
                script::post("sum", Value::String(detail.into())).unwrap();
            }
            _ => {}
        }
    }
    fn view(_: &()) -> Element {
        Element::node(Node::new("div").unwrap().attr("data-on-click", "ask").unwrap().attr("data-on-sum", "answer").unwrap())
    }
}

#[test]
fn scripts_and_messages_leave_in_order_after_the_emitted_events() {
    assert!(start::<Asker>(()) > 0);
    let answer = |len: usize| PAGE.with_borrow(|slot| String::from_utf8(slot.as_ref().unwrap().bytes[..len].to_vec()).unwrap());
    // Nothing emitted: an empty list keeps the scripts in fifth place.
    let len = dispatch(&frame(&[0, 0, 1, 2], &[]));
    assert_eq!(answer(len), r#"[false,false,[],[],[["run","sum","return 1;"],["post","sum",2]]]"#);
    let len = dispatch(&custom(&[], "sum", r#"{"result":1}"#));
    assert_eq!(answer(len), r#"[false,false,[],[["heard",null]],[["post","sum","{\"result\":1}"]]]"#);
    ui_stop();
}

#[test]
fn a_script_needs_a_custom_channel_and_a_page_to_run_in() {
    for bad in ["", "Sum", "two words", "click", "input", "submit", "keydown"] {
        assert_eq!(script::run(bad, "1"), Err(script::ScriptError::BadChannel(bad.into())), "{bad:?}");
        assert_eq!(script::post(bad, Value::Null), Err(script::ScriptError::BadChannel(bad.into())), "{bad:?}");
    }
    // Outside an event ui-web delivered, nothing runs JavaScript: a server
    // render or ui-live gets an error rather than a script that never runs.
    assert_eq!(script::run("sum", "1"), Err(script::ScriptError::NoPage));
    assert_eq!(script::post("sum", Value::Null), Err(script::ScriptError::NoPage));
    assert!(start::<Asker>(()) > 0);
    assert_eq!(script::run("sum", "1"), Err(script::ScriptError::NoPage));
    // Each answer to a page event carries only its own scripts.
    let len = dispatch(&frame(&[0, 0, 1, 2], &[]));
    let text = PAGE.with_borrow(|slot| String::from_utf8(slot.as_ref().unwrap().bytes[..len].to_vec()).unwrap());
    assert_eq!(text.matches("\"run\"").count(), 1, "{text}");
    assert_eq!(script::run("sum", "1"), Err(script::ScriptError::NoPage), "the event is over");
    ui_stop();
}

#[test]
fn a_lazy_part_is_a_keyed_placeholder_from_the_apps_own_site() {
    let settings = lazy::chunk("chunks/settings.wasm").unwrap();
    assert_eq!(written(&settings, tree), r#"["ui-lazy",{"src":"chunks/settings.wasm"},[]]"#);
    // Another part replaces the element, so the old part's app stops.
    let profile = lazy::chunk("profile.wasm").unwrap();
    assert!(matches!(ui::diff::diff(&settings, &profile)[..], [Patch::Replace { .. }]));
    for bad in ["", "settings.js", "/settings.wasm", "../settings.wasm", "a/../b.wasm", "https://x.test/a.wasm",
                "//x.test/a.wasm", "a b.wasm", "a?.wasm", "a//b.wasm", "a.wasm.js"] {
        assert_eq!(lazy::chunk(bad), Err(lazy::LazyError::BadSource(bad.into())), "{bad:?}");
    }
}

impl hydration::Hydrate for Counter {
    fn save(value: &usize) -> Value {
        Value::String(format!("<{value}>"))
    }

    fn restore(data: &Value) -> Option<usize> {
        data.as_str()?
            .strip_prefix('<')?
            .strip_suffix('>')?
            .parse()
            .ok()
    }
}

#[test]
fn the_server_snapshot_is_escaped_and_consumed_once() {
    let html = hydration::render::<Counter>(&41);
    assert!(html.starts_with(r#"<div data-ui-state="&quot;&lt;41&gt;&quot;">"#));
    let data = br#""<41>""#;
    hydration::ui_seed(data.len());
    hydration::SEED.with_borrow_mut(|seed| seed.copy_from_slice(data));
    assert!(hydration::resume::<Counter>() > 0);
    assert_eq!(hydration::resume::<Counter>(), 0);
    ui_stop();
}

#[test]
fn an_island_is_the_view_and_the_escaped_snapshot_of_its_app() {
    let page = ui::markup!(div { island: hydration::island::<Counter>("islands.wasm", "counter", &41) }).unwrap();
    let html = ui::render::render_to_string(&page);
    let view = ui::render::render_to_string(&Counter::view(&41));
    assert_eq!(
        html,
        format!(
            r#"<div data-ui-island="counter" data-ui-src="islands.wasm" data-ui-state="&quot;&lt;41&gt;&quot;">{view}</div>"#
        )
    );
}

/// The table that `test_islands.py` gives to `islands.js`, so that the server
/// and the browser take the same files.
#[test]
fn an_island_takes_the_files_that_the_browser_takes() {
    let mut seen = [0, 0];
    let table = include_str!("tests/sources.txt").lines().filter(|line| !line.starts_with('#'));
    for line in table.chain(["no\t"]) {
        let (wanted, source) = line.split_once('\t').unwrap();
        let taken = hydration::island::<Counter>(source, "counter", &1);
        match wanted {
            "yes" => assert!(taken.is_ok(), "{source:?}: {taken:?}"),
            _ => assert!(
                matches!(&taken, Err(ui::element::BuildError::Island(why)) if why.contains("is no file for an island")),
                "{source:?}: {taken:?}"
            ),
        }
        seen[usize::from(wanted == "yes")] += 1;
    }
    assert!(seen[0] > 10 && seen[1] > 2, "{seen:?}");
}

#[test]
fn malformed_snapshots_do_not_start_an_app() {
    for data in [b"{" as &[u8], b"42", b"\"bad\"", &[0xff]] {
        hydration::ui_seed(data.len());
        hydration::SEED.with_borrow_mut(|seed| seed.copy_from_slice(data));
        assert_eq!(hydration::resume::<Counter>(), 0);
        assert!(ui_bytes(1).is_null());
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod clock;
#[cfg(not(target_arch = "wasm32"))]
mod frames;
#[cfg(not(target_arch = "wasm32"))]
mod geo;
mod js;
mod notify;
mod print;
mod share;
mod stream;
mod typed;
mod vibrate;
mod window;
mod workers;

struct Chatty;
impl App for Chatty {
    type State = usize;
    type Msg = ();
    fn message(name: &str) -> Option<()> {
        (name == "add").then_some(())
    }
    fn update(count: &mut usize, _: (), _: &mut Outbox<()>) {
        *count += 1;
        devtools::log(devtools::Level::Warn, "chatty", || format!("count %c{count}"));
    }
    fn view(count: &usize) -> Element {
        devtools::log(devtools::Level::Debug, "view", || format!("shown {count}"));
        let button = Node::new("button").unwrap().attr("data-on-click", "add").unwrap();
        Element::node(button.child(Element::text(&count.to_string())).unwrap())
    }
}

fn logged() -> Option<String> {
    let length = ui_log();
    (length > 0).then(|| PAGE.with_borrow(|slot| String::from_utf8(slot.as_ref().unwrap().bytes.clone()).unwrap()))
}

#[test]
fn what_a_component_logs_reaches_the_console_frame_once() {
    devtools::log(devtools::Level::Error, "before", || "not this app's".to_owned());
    assert_eq!(ui_log(), 0, "no app runs");
    assert!(start::<Chatty>(0) > 0);
    assert_eq!(logged().as_deref(), Some(r#"[["debug","view","shown 0"]]"#));
    assert_eq!(logged(), None, "each record leaves once");
    assert!(dispatch(&frame(&[0, 0, 1, 1], &[])) > 0);
    assert_eq!(
        logged().as_deref(),
        Some(r#"[["warn","chatty","count %c1"],["debug","view","shown 1"]]"#)
    );
    ui_stop();
    devtools::log(devtools::Level::Error, "after", || "unheard".to_owned());
    assert_eq!(ui_log(), 0);
    assert!(start::<Chatty>(5) > 0);
    assert_eq!(logged().as_deref(), Some(r#"[["debug","view","shown 5"]]"#), "nothing from after the stop");
    ui_stop();
}

#[test]
fn the_browsers_languages_are_there_before_the_app_starts_and_go_with_it() {
    assert_eq!(languages(), Vec::<String>::new());
    languages::hand_over(b"pl-PL\nen");
    assert_eq!(languages(), ["pl-PL", "en"]);
    assert!(start::<Counter>(0) > 0);
    assert_eq!(languages(), ["pl-PL", "en"]);
    languages::hand_over(b"de");
    assert_eq!(languages(), ["de"]);
    ui_stop();
    assert_eq!(languages(), Vec::<String>::new());
    for nothing in [&b""[..], b"\n\n", b"\xff"] {
        languages::hand_over(nothing);
        assert_eq!(languages(), Vec::<String>::new());
    }
}

#[test]
fn the_host_script_is_the_text_that_a_server_can_send() {
    assert!(UI.contains("export function mount(host, app,"));
    assert!(UI.contains("export {apply, build, childSpace, inputValue, syncField};"));
}

#[test]
fn a_host_in_the_same_program_fills_and_reads_the_buffer_without_a_pointer() {
    assert!(!fill(b"early"), "no app runs");
    assert!(contents().is_empty());
    let len = start::<Counter>(0);
    assert_eq!(contents().len(), len);
    let click = frame(&[0, 0, 6, 7], &[]);
    assert!(fill(&click));
    assert_eq!(contents(), click);
    ui_event();
    assert_eq!(contents(), br#"[false,false,[["text",[0],"1"]]]"#);
    ui_stop();
    assert!(contents().is_empty());
}

#[test]
fn an_app_that_is_set_aside_goes_on_where_it_was() {
    let click = frame(&[0, 0, 6, 7], &[]);
    start::<Counter>(5);
    let first = exchange(Aside::default());
    assert!(contents().is_empty(), "no app runs");
    start::<Counter>(0);
    let second = exchange(first);
    assert!(fill(&click));
    ui_event();
    assert_eq!(contents(), br#"[false,false,[["text",[0],"6"]]]"#);
    exchange(second);
    assert!(fill(&click));
    ui_event();
    assert_eq!(contents(), br#"[false,false,[["text",[0],"1"]]]"#);
}
