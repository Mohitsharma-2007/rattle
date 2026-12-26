//! JSON Pointer (RFC 6901): the examples of the RFC and the edges.

use crate::pointer::{index, parse, resolve, resolve_mut, unescape, PointerError};
use crate::Value;

fn obj(entries: Vec<(&str, Value)>) -> Value {
    Value::Object(entries.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn arr(items: Vec<Value>) -> Value {
    Value::Array(items)
}

fn s(text: &str) -> Value {
    Value::String(text.to_string())
}

#[test]
fn the_empty_pointer_names_the_whole_document() {
    let doc = obj(vec![("a", Value::Number(1.0))]);
    assert_eq!(resolve(&doc, ""), Ok(&doc));
}

#[test]
fn object_keys_and_array_indices_are_walked() {
    let doc = obj(vec![
        ("foo", s("bar")),
        ("baz", arr(vec![s("qux"), s("quux")])),
    ]);
    assert_eq!(resolve(&doc, "/foo"), Ok(&s("bar")));
    assert_eq!(resolve(&doc, "/baz"), Ok(&arr(vec![s("qux"), s("quux")])));
    assert_eq!(resolve(&doc, "/baz/0"), Ok(&s("qux")));
    assert_eq!(resolve(&doc, "/baz/1"), Ok(&s("quux")));
}

#[test]
fn escaped_tokens_name_keys_with_tildes_and_slashes() {
    let doc = obj(vec![
        ("a/b", s("slash")),
        ("m~n", s("tilde")),
        ("", s("empty")),
    ]);
    assert_eq!(resolve(&doc, "/a~1b"), Ok(&s("slash")));
    assert_eq!(resolve(&doc, "/m~0n"), Ok(&s("tilde")));
    assert_eq!(resolve(&doc, "/"), Ok(&s("empty")));
}

// RFC 6901 section 5's example document and every pointer the RFC
// evaluates against it: `/foo` is the array, `/foo/0` is "bar", the empty
// pointer is the whole document, `/` names the empty key, and the escaped
// tokens name the keys that need them.
#[test]
fn rfc6901_section_5_examples() {
    let doc = obj(vec![
        ("foo", arr(vec![s("bar"), s("baz")])),
        ("", Value::Number(0.0)),
        ("a/b", Value::Number(1.0)),
        ("c%d", Value::Number(2.0)),
        ("e^f", Value::Number(3.0)),
        ("g|h", Value::Number(4.0)),
        ("i\\j", Value::Number(5.0)),
        ("k\"l", Value::Number(6.0)),
        (" ", Value::Number(7.0)),
        ("m~n", Value::Number(8.0)),
    ]);
    assert_eq!(resolve(&doc, "/foo"), Ok(&arr(vec![s("bar"), s("baz")])));
    assert_eq!(resolve(&doc, "/foo/0"), Ok(&s("bar")));
    assert_eq!(resolve(&doc, ""), Ok(&doc));
    assert_eq!(resolve(&doc, "/"), Ok(&Value::Number(0.0)));
    assert_eq!(resolve(&doc, "/a~1b"), Ok(&Value::Number(1.0)));
    assert_eq!(resolve(&doc, "/c%d"), Ok(&Value::Number(2.0)));
    assert_eq!(resolve(&doc, "/e^f"), Ok(&Value::Number(3.0)));
    assert_eq!(resolve(&doc, "/g|h"), Ok(&Value::Number(4.0)));
    assert_eq!(resolve(&doc, "/i\\j"), Ok(&Value::Number(5.0)));
    assert_eq!(resolve(&doc, "/k\"l"), Ok(&Value::Number(6.0)));
    assert_eq!(resolve(&doc, "/ "), Ok(&Value::Number(7.0)));
    assert_eq!(resolve(&doc, "/m~0n"), Ok(&Value::Number(8.0)));
}

#[test]
fn what_is_not_a_pointer_is_refused() {
    let doc = obj(vec![("a", Value::Number(1.0))]);
    assert_eq!(resolve(&doc, "a"), Err(PointerError("a pointer starts with /")));
    assert_eq!(resolve(&doc, "/a~2b"), Err(PointerError("bad ~ escape in pointer")));
    assert_eq!(resolve(&doc, "/a~"), Err(PointerError("bad ~ escape in pointer")));
}

#[test]
fn a_missing_key_or_index_is_refused() {
    let doc = obj(vec![
        ("a", arr(vec![Value::Number(1.0)])),
        ("b", s("text")),
    ]);
    assert_eq!(resolve(&doc, "/c"), Err(PointerError("no value at this token")));
    assert_eq!(resolve(&doc, "/a/1"), Err(PointerError("no value at this token")));
    assert_eq!(resolve(&doc, "/b/c"), Err(PointerError("no value at this token")));
    assert_eq!(resolve(&doc, "/a/-"), Err(PointerError("'-' does not name an array element")));
}

#[test]
fn array_indices_are_decimal_without_leading_zeros() {
    assert_eq!(index("0"), Ok(0));
    assert_eq!(index("42"), Ok(42));
    assert_eq!(index("01"), Err(PointerError("leading zero in array index")));
    assert_eq!(index(""), Err(PointerError("empty array index")));
    assert_eq!(index("-1"), Err(PointerError("array index is not a number")));
    assert_eq!(index("1.5"), Err(PointerError("array index is not a number")));
    assert_eq!(index("999999999999999999999999"), Err(PointerError("array index too large")));
}

#[test]
fn parse_splits_and_unescapes_tokens() {
    assert_eq!(parse(""), Ok(vec![]));
    assert_eq!(parse("/a/b"), Ok(vec!["a".to_string(), "b".to_string()]));
    assert_eq!(parse("/a~1b/c~0d"), Ok(vec!["a/b".to_string(), "c~d".to_string()]));
    assert_eq!(parse("a"), Err(PointerError("a pointer starts with /")));
}

#[test]
fn unescape_only_recognises_0_and_1() {
    assert_eq!(unescape("plain"), Ok("plain".to_string()));
    assert_eq!(unescape("a~0b"), Ok("a~b".to_string()));
    assert_eq!(unescape("a~1b"), Ok("a/b".to_string()));
    assert_eq!(unescape("~"), Err(PointerError("bad ~ escape in pointer")));
    assert_eq!(unescape("~2"), Err(PointerError("bad ~ escape in pointer")));
}

#[test]
fn resolve_mut_changes_the_value_named() {
    let mut doc = obj(vec![("a", arr(vec![s("x"), s("y")]))]);
    *resolve_mut(&mut doc, "/a/1").expect("the path exists") = s("z");
    assert_eq!(resolve(&doc, "/a/1"), Ok(&s("z")));
    assert!(resolve_mut(&mut doc, "/a/-").is_err());
    assert!(resolve_mut(&mut doc, "/missing").is_err());
}

#[test]
fn resolve_mut_walks_a_deep_document_as_a_loop() {
    // Two hundred thousand levels deep: a recursive walk would overflow the
    // stack here, a loop does not care how deep the document is.
    let mut doc = Value::Null;
    for _ in 0..200_000 {
        doc = Value::Object(vec![("a".into(), doc)].into());
    }
    let path = "/a".repeat(200_000);
    assert!(resolve_mut(&mut doc, &path).is_ok());
    // Dropping a value this deep would recurse as well; leak it instead.
    std::mem::forget(doc);
}
