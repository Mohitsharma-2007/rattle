use crate::print::{page, part, snippet};
use crate::script::ScriptError;

#[test]
fn no_id_can_add_code_to_the_snippet() {
    let code = snippet(Some("a\"; alert(1); \"\n"));
    let line = code.lines().find(|line| line.starts_with("const id = "));
    assert_eq!(line, Some(r#"const id = "a\"; alert(1); \"\n";"#));
    assert!(!snippet(None).contains("const id"));
}

#[test]
fn only_a_browser_prints() {
    assert_eq!(page("print"), Err(ScriptError::NoPage));
    assert_eq!(part("print", "bill"), Err(ScriptError::NoPage));
    assert_eq!(page("click"), Err(ScriptError::BadChannel("click".into())));
}
