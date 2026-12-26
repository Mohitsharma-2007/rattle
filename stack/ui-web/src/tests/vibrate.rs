use crate::script::ScriptError;
use crate::vibrate::{Outcome, pattern, snippet, stop};

#[test]
fn a_pattern_keeps_its_times_in_order_and_stopping_has_none() {
    assert!(snippet(&[200, 100, 65535]).contains("navigator.vibrate([200,100,65535])"));
    assert!(snippet(&[]).contains("navigator.vibrate([])"));
}

#[test]
fn each_answer_to_vibrating_reads_as_one_outcome() {
    for (detail, outcome) in [
        (r#"{"result":"accepted"}"#, Some(Outcome::Accepted)),
        (r#"{"result":"refused"}"#, Some(Outcome::Refused)),
        (r#"{"result":"unsupported"}"#, Some(Outcome::Unsupported)),
        (r#"{"result":true}"#, None),
        (r#"{"message":"accepted"}"#, None),
        (r#"{"error":"why"}"#, None),
    ] {
        assert_eq!(Outcome::read(detail), outcome, "{detail}");
    }
}

#[test]
fn only_a_browser_vibrates() {
    assert_eq!(pattern("buzz", &[200]), Err(ScriptError::NoPage));
    assert_eq!(stop("buzz"), Err(ScriptError::NoPage));
}
