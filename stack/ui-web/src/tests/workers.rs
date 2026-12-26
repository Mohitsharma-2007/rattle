use crate::script::ScriptError;
use crate::workers::{Outcome, cancel, serve, snippet, start, ui_work_bytes};

fn shout(input: &str) -> String {
    input.to_uppercase()
}

#[test]
fn each_end_of_the_work_is_told_apart() {
    assert_eq!(Outcome::read(r#"{"result":"42"}"#), Some(Outcome::Done("42".into())));
    assert_eq!(Outcome::read(r#"{"result":null}"#), Some(Outcome::Cancelled));
    assert_eq!(Outcome::read(r#"{"error":"unreachable"}"#), Some(Outcome::Failed("unreachable".into())));
    for other in ["", "null", r#"{"result":42}"#, r#"{"message":"42"}"#, r#"{"message":null}"#] {
        assert_eq!(Outcome::read(other), None, "{other:?}");
    }
}

#[test]
fn no_input_can_add_code_to_the_snippet() {
    assert_eq!(snippet(7, "a\"); alert(\"\n"), r#"return await channel.work(7, "a\"); alert(\"\n");"#);
}

#[test]
fn work_starts_only_where_a_browser_runs_the_app() {
    assert_eq!(start("sum", shout, "x"), Err(ScriptError::NoPage));
    assert_eq!(cancel("sum"), Err(ScriptError::NoPage));
    assert_eq!(start("click", shout, "x"), Err(ScriptError::BadChannel("click".into())));
}

#[test]
fn the_function_gets_the_text_in_the_buffer_and_leaves_its_own() {
    let write = |text: &str| {
        let at = ui_work_bytes(text.len());
        // SAFETY: the buffer has room for this many bytes until the next call.
        unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), at, text.len()) };
    };
    // ß has the longer capital SS, and a shorter text follows a longer one.
    for (input, output) in [("straße ü", "STRASSE Ü"), ("a", "A"), ("", "")] {
        write(input);
        let len = serve(shout);
        let at = ui_work_bytes(len);
        // SAFETY: as above.
        let text = unsafe { std::slice::from_raw_parts(at, len) };
        assert_eq!(std::str::from_utf8(text), Ok(output));
    }
}
