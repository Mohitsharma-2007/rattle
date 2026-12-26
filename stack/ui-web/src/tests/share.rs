use crate::script::ScriptError;
use crate::share::{Outcome, Shared, share, snippet};
use json::Value;

fn sent(shared: &Shared<'_>) -> Value {
    let code = snippet(shared);
    let line = code.lines().find_map(|line| line.strip_prefix("const shared = ")).unwrap().strip_suffix(';').unwrap();
    json::decode(line).unwrap_or_else(|_| panic!("{line}"))
}

#[test]
fn no_shared_text_can_add_code() {
    let hostile = "\"}; alert(1); ({\"\n</script>\u{2028}`${x}`\\";
    let shared = sent(&Shared { title: Some(hostile), text: Some(hostile), url: Some(hostile) });
    for name in ["title", "text", "url"] {
        assert_eq!(shared.get(name), Some(&Value::String(hostile.into())), "{name}");
    }
}

#[test]
fn only_the_given_parts_are_shared() {
    let shared = sent(&Shared { url: Some("/news"), ..Shared::default() });
    assert_eq!(shared, Value::Object([("url".to_owned(), Value::String("/news".into()))].into_iter().collect()));
}

#[test]
fn each_answer_to_sharing_reads_as_one_outcome() {
    for (detail, outcome) in [
        (r#"{"result":"shared"}"#, Outcome::Shared),
        (r#"{"result":"dismissed"}"#, Outcome::Dismissed),
        (r#"{"result":"refused"}"#, Outcome::Refused),
        (r#"{"result":"unsupported"}"#, Outcome::Unsupported),
        (r#"{"error":"why"}"#, Outcome::Failed("why".into())),
    ] {
        assert_eq!(Outcome::read(detail), Some(outcome), "{detail}");
    }
    for other in ["", r#"{"message":"shared"}"#, r#"{"result":"sent"}"#, r#"{"result":null}"#] {
        assert_eq!(Outcome::read(other), None, "{other:?}");
    }
}

#[test]
fn only_a_browser_shares() {
    assert_eq!(share("shared", &Shared::default()), Err(ScriptError::NoPage));
}
