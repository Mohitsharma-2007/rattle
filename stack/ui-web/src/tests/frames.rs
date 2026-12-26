use crate::frames::{read, start, stop};
use crate::script::ScriptError;
use ui_state::motion::Frame;

#[test]
fn a_frame_is_read_and_nothing_else_is() {
    let detail = |ms, reduced| format!(r#"{{"message":{{"ms":{ms},"reduced":{reduced}}}}}"#);
    assert_eq!(read(&detail("16.7", "false")), Some(Frame { ms: 16.7, reduced: false }));
    assert_eq!(read(&detail("0", "true")), Some(Frame { ms: 0.0, reduced: true }));
    let ended = r#"{"result":null}"#;
    let other = r#"{"result":{"ms":1,"reduced":false}}"#;
    for no_frame in [ended, other, "", r#"{"message":null}"#, &detail("null", "true"), &detail("1", "null")] {
        assert_eq!(read(no_frame), None, "{no_frame:?}");
    }
}

#[test]
fn frames_come_only_where_a_browser_runs_the_app() {
    assert_eq!(start("move"), Err(ScriptError::NoPage));
    assert_eq!(stop("move"), Err(ScriptError::NoPage));
    assert_eq!(start("click"), Err(ScriptError::BadChannel("click".into())));
}
