use crate::js::{Answer, CallError, Response, call, call_async, call_snippet, fetch_async, fetch_snippet, is_function_name, ticks_snippet};
use crate::script::ScriptError;
use crate::{PAGE, start, ui_bytes, ui_event, ui_stop};
use json::Value;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use ui::element::{Element, Node};
use ui_state::runtime::{App, Outbox};

#[test]
fn only_dotted_identifiers_name_a_function() {
    for good in ["fetch", "localStorage.getItem", "$", "_a.b$.c9", "document.body.append"] {
        assert!(is_function_name(good), "{good:?}");
    }
    for bad in ["", ".", "a.", ".a", "a..b", "9a", "a b", "a()", "a;b", "a[0]", "a-b", "é", "a.b\n", "alert`1`"] {
        assert!(!is_function_name(bad), "{bad:?}");
        assert_eq!(call_snippet(bad, &[]), Err(CallError::BadName(bad.into())), "{bad:?}");
    }
}

#[test]
fn no_name_can_run_argument_text_as_code() {
    for bad in [
        "eval",
        "Function",
        "setTimeout",
        "setInterval",
        "window.eval",
        "globalThis.Function",
        "window.setTimeout",
        "globalThis.setInterval",
    ] {
        assert!(!is_function_name(bad), "{bad:?}");
        assert_eq!(
            call_snippet(bad, &[Value::String("alert(1)".into())]),
            Err(CallError::BadName(bad.into())),
            "{bad:?}"
        );
    }
}

#[test]
fn a_call_runs_on_its_owner_with_json_arguments() {
    let snippet = call_snippet("document.getElementById", &[Value::String("x".into())]).unwrap();
    assert_eq!(snippet, "const owner = globalThis.document;\nreturn await owner[\"getElementById\"](...[\"x\"]);");
    let snippet = call_snippet("fetch", &[]).unwrap();
    assert_eq!(snippet, "const owner = globalThis;\nreturn await owner[\"fetch\"](...[]);");
}

#[test]
fn no_argument_can_add_code_to_a_snippet() {
    let hostile = "\"); alert(1); (\"\n</script>\u{2028}`${x}`\\";
    let args = [Value::String(hostile.into())];
    let snippet = call_snippet("page.f", &args).unwrap();
    // Everything after the spread is exactly the JSON of the arguments, and
    // that JSON decodes back to the same text: JavaScript reads it as data.
    let json = snippet.strip_prefix("const owner = globalThis.page;\nreturn await owner[\"f\"](...").unwrap().strip_suffix(");").unwrap();
    assert_eq!(json::decode(json).unwrap(), Value::Array(args.to_vec()));
    assert!(!json.contains('\n'), "{json}");
    let snippet = fetch_snippet(hostile, hostile, Some(hostile));
    let first = snippet.split('\n').next().unwrap();
    let inner = first.strip_prefix("const response = await fetch(").unwrap().strip_suffix(");").unwrap();
    let (url, init) = inner.split_at(inner.find("\", {").unwrap() + 1);
    assert_eq!(json::decode(url).unwrap(), Value::String(hostile.into()));
    let init = json::decode(init.strip_prefix(", ").unwrap()).unwrap();
    assert_eq!(init.get("method"), Some(&Value::String(hostile.into())));
    assert_eq!(init.get("body"), Some(&Value::String(hostile.into())));
    assert_eq!(json::decode(fetch_snippet("u", "GET", None).split('\n').next().unwrap()
        .strip_prefix("const response = await fetch(\"u\", ").unwrap().strip_suffix(");").unwrap()).unwrap().get("body"), Some(&Value::Null));
}

#[test]
fn each_detail_the_page_sends_reads_as_one_answer() {
    assert_eq!(Answer::read(r#"{"message":3}"#), Some(Answer::Message(Value::Number(3.0))));
    assert_eq!(Answer::read(r#"{"result":null}"#), Some(Answer::Done(Value::Null)));
    assert_eq!(Answer::read(r#"{"error":"nope"}"#), Some(Answer::Failed("nope".into())));
    for other in ["", "3", "[]", "{}", r#"{"error":3}"#, r#"{"other":1}"#, r#"{"result":1,"message":2}"#, "{\"result\":"] {
        assert_eq!(Answer::read(other), None, "{other:?}");
    }
}

#[test]
fn a_fetch_result_reads_as_a_whole_status_and_a_body() {
    let read = |text: &str| Response::read(&json::decode(text).unwrap());
    assert_eq!(read(r#"{"status":200,"body":"hi"}"#), Some(Response { status: 200, body: "hi".into() }));
    assert_eq!(read(r#"{"status":0,"body":""}"#), Some(Response { status: 0, body: String::new() }));
    for bad in [r#"{"status":200.5,"body":""}"#, r#"{"status":-1,"body":""}"#, r#"{"status":1000,"body":""}"#,
                r#"{"status":"200","body":""}"#, r#"{"status":200}"#, r#"{"status":200,"body":1}"#, "[]"] {
        assert_eq!(read(bad), None, "{bad}");
    }
}

#[test]
fn ticks_count_up_to_the_last_and_return_it() {
    assert_eq!(
        ticks_snippet(10, 3),
        "const sleep = ms => new Promise(done => {\n  if (channel.signal.aborted) return done();\n  let timer;\n  const stop = () => { clearTimeout(timer); done(); };\n  timer = setTimeout(() => { channel.signal.removeEventListener(\"abort\", stop); done(); }, ms);\n  channel.signal.addEventListener(\"abort\", stop, {once: true});\n});\nfor (let i = 1; i <= 3; i++) {\n  await sleep(10);\n  if (channel.signal.aborted) break;\n  channel.send(i);\n}\nreturn 3;"
    );
}

#[test]
fn a_call_outside_a_page_event_is_refused_like_a_script() {
    assert_eq!(call("sum", "f", &[]), Err(CallError::Script(ScriptError::NoPage)));
    assert_eq!(call("click", "f", &[]), Err(CallError::Script(ScriptError::BadChannel("click".into()))));
    assert_eq!(call("sum", "a b", &[]), Err(CallError::BadName("a b".into())));
}

struct Loader;
impl App for Loader {
    type State = String;
    type Msg = String;
    fn message(name: &str) -> Option<String> {
        Some(name.to_owned())
    }
    fn update(shown: &mut String, msg: String, send: &mut Outbox<String>) {
        if msg == "load" {
            send.spawn(async {
                let Ok(url) = call_async("page.url", &[]).await else { return "no url".to_owned() };
                match fetch_async(url.as_str().unwrap_or(""), "GET", None).await {
                    Ok(Response { status, body }) => format!("{status} {body}"),
                    Err(error) => format!("{error:?}"),
                }
            });
            "loading".clone_into(shown);
        } else {
            *shown = msg;
        }
    }
    fn view(shown: &String) -> Element {
        Element::node(Node::new("p").unwrap().attr("data-on-click", "load").unwrap().child(Element::text(shown)).unwrap())
    }
}

fn dispatch(words: &[u32], text: &str) -> String {
    let mut bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    bytes.extend_from_slice(text.as_bytes());
    ui_bytes(bytes.len());
    PAGE.with_borrow_mut(|slot| slot.as_mut().unwrap().bytes = bytes);
    ui_event();
    PAGE.with_borrow(|slot| String::from_utf8(slot.as_ref().unwrap().bytes.clone()).unwrap())
}

/// The number of the one call a frame asks for.
fn asked(frame: &str) -> u32 {
    let (_, rest) = frame.split_once(r#"["ask","#).expect(frame);
    rest.split_once(',').unwrap().0.parse().unwrap()
}

#[test]
fn an_awaited_call_goes_on_with_its_own_answer() {
    assert!(start::<Loader>(String::new()) > 0);
    let frame = dispatch(&[0, 0, 1, 2], "");
    assert!(frame.contains("loading") && frame.contains("url"), "{frame}");
    let first = asked(&frame);
    // Another call's answer changes nothing.
    assert_eq!(dispatch(&[255, first + 9], r#"{"result":"/x"}"#), "[false,false,[]]");
    let frame = dispatch(&[255, first], r#"{"result":"/x"}"#);
    assert!(frame.contains(r#"fetch(\"/x\""#), "{frame}");
    let second = asked(&frame);
    assert_ne!(first, second);
    assert_eq!(dispatch(&[255, first], r#"{"result":"/y"}"#), "[false,false,[]]", "the first call is over");
    let frame = dispatch(&[255, second], r#"{"result":{"status":404,"body":"none"}}"#);
    assert_eq!(frame, r#"[false,false,[["text",[0],"404 none"]]]"#);
    // A failure, and a value that is not JSON, are errors the app can show.
    for (detail, why) in [(r#"{"error":"offline"}"#, "offline"), ("null", "the value is not JSON"), (r#"{"result":1}"#, "not a response")] {
        let call = asked(&dispatch(&[0, 0, 1, 2], ""));
        let fetch = asked(&dispatch(&[255, call], r#"{"result":"/x"}"#));
        assert!(dispatch(&[255, fetch], detail).contains(why), "{detail}");
    }
    let late = asked(&dispatch(&[0, 0, 1, 2], ""));
    ui_stop();
    // An app started later never hears an answer to the one before it.
    assert!(start::<Loader>(String::new()) > 0);
    assert_ne!(asked(&dispatch(&[0, 0, 1, 2], "")), late);
    assert_eq!(dispatch(&[255, late], r#"{"result":"/x"}"#), "[false,false,[]]");
    ui_stop();
}

#[test]
fn an_awaited_call_with_no_page_or_a_bad_name_fails_at_once() {
    let mut cx = Context::from_waker(Waker::noop());
    let refused = |error| Poll::Ready(Err(error));
    assert_eq!(pin!(call_async("f", &[])).poll(&mut cx), refused(CallError::Script(ScriptError::NoPage)));
    assert_eq!(pin!(call_async("a b", &[])).poll(&mut cx), refused(CallError::BadName("a b".into())));
}
