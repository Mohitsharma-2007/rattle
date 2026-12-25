//! `Wire`, `record!`, `to_string` and `from_str`: a declared type reads
//! back only from values of its own shape.

use crate::{from_str, to_string, Mismatch, Unreadable, Value, Wire};

crate::record! {
    /// A pin on a map.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Pin {
        pub label: String,
        pub at: (f64, f64),
        pub count: u32,
        note: Option<String>,
        pub kind: Kind,
    }
}

crate::record! {
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Kind { Cafe, Park }
}

crate::record! {
    #[derive(Debug, PartialEq)]
    pub struct RequiredValue { pub value: Value }
}

crate::record! {
    #[derive(Debug, PartialEq)]
    pub struct RequiredUnit { pub unit: () }
}

crate::record! {
    #[derive(Debug, PartialEq)]
    pub struct OptionalValue { pub value: Option<Value> }
}

crate::record! {
    #[derive(Debug, PartialEq)]
    pub struct RawFields {
        pub r#type: String,
        pub r#ref: Option<String>,
        pub name: String,
    }
}

crate::record! {
    #[derive(Debug, PartialEq)]
    #[allow(non_camel_case_types)]
    pub enum RawVariant { r#match }
}

fn pin() -> Pin {
    Pin { label: "Elm".into(), at: (1.5, -2.0), count: 3, note: None, kind: Kind::Park }
}

#[test]
fn a_record_writes_its_fields_in_order_and_reads_them_back() {
    let text = to_string(&pin());
    assert_eq!(text, r#"{"label":"Elm","at":[1.5,-2],"count":3,"note":null,"kind":"Park"}"#);
    assert_eq!(from_str::<Pin>(&text), Ok(pin()));
    // An Option field may be left out; nothing else may.
    let short = r#"{"label":"Elm","at":[1.5,-2],"count":3,"kind":"Park"}"#;
    assert_eq!(from_str::<Pin>(short), Ok(pin()));
    let noted = Pin { note: Some("open late".into()), ..pin() };
    assert_eq!(from_str::<Pin>(&to_string(&noted)), Ok(noted));
    assert_eq!(from_str::<Vec<Kind>>(r#"["Cafe","Park"]"#), Ok(vec![Kind::Cafe, Kind::Park]));
}

#[test]
fn records_read_back_only_their_own_shape() {
    let shape = |text: &str| match from_str::<Pin>(text) {
        Err(Unreadable::Shape(Mismatch(why))) => why,
        other => panic!("{text} read as {other:?}"),
    };
    assert_eq!(shape(r#"{"label":"Elm","at":[1.5,-2],"count":3,"kind":"Park","extra":1}"#), "a key that Pin does not have");
    // The key is named even when another is missing or null.
    assert_eq!(
        from_str::<RequiredValue>(r#"{"extra":null}"#),
        Err(Unreadable::Shape(Mismatch("a key that RequiredValue does not have"))),
    );
    assert_eq!(
        from_str::<OptionalValue>(r#"{"value":null,"extra":1}"#),
        Err(Unreadable::Shape(Mismatch("a key that OptionalValue does not have"))),
    );
    assert_eq!(shape(r#"{"at":[1.5,-2],"count":3,"kind":"Park"}"#), "missing field");
    assert_eq!(shape(r#"{"label":"Elm","at":[1.5],"count":3,"kind":"Park"}"#), "expected an array of 2");
    assert_eq!(shape(r#"{"label":"Elm","at":[1.5,-2,0],"count":3,"kind":"Park"}"#), "expected an array of 2");
    assert_eq!(shape(r#"{"label":"Elm","at":[1.5,-2],"count":3.5,"kind":"Park"}"#), "not a whole number that fits u32");
    assert_eq!(shape(r#"{"label":"Elm","at":[1.5,-2],"count":-1,"kind":"Park"}"#), "not a whole number that fits u32");
    assert_eq!(shape(r#"{"label":"Elm","at":[1.5,-2],"count":3,"kind":"park"}"#), "not a variant of Kind");
    assert_eq!(shape(r#"[]"#), "expected an object for Pin");
    assert!(matches!(from_str::<Pin>(r#"{"label":}"#), Err(Unreadable::Text(_))));

    let n = Value::Number;
    assert_eq!(u8::from_value(&n(255.0)), Ok(255));
    assert!(u8::from_value(&n(256.0)).is_err());
    assert_eq!(i64::from_value(&n(-9_007_199_254_740_992.0)), Err(Mismatch("a whole number beyond 2^53 - 1, which a JSON number may round")));
    assert_eq!(u64::from_value(&n(-1.0)), Err(Mismatch("not a whole number that fits u64")));
    assert!(i32::from_value(&n(0.5)).is_err());
    assert_eq!(Option::<u8>::from_value(&Value::Null), Ok(None));
}

#[test]
fn raw_identifiers_write_and_read_plain_json_names() {
    let raw = RawFields { r#type: "article".into(), r#ref: Some("source".into()), name: "Elm".into() };
    let text = to_string(&raw);
    assert_eq!(text, r#"{"type":"article","ref":"source","name":"Elm"}"#);
    assert_eq!(from_str::<RawFields>(&text), Ok(raw));

    let short = RawFields { r#type: "article".into(), r#ref: None, name: "Elm".into() };
    assert_eq!(from_str::<RawFields>(r#"{"type":"article","name":"Elm"}"#), Ok(short));
    assert!(from_str::<RawFields>(r#"{"r#type":"article","name":"Elm"}"#).is_err());

    assert_eq!(to_string(&RawVariant::r#match), r#""match""#);
    assert_eq!(from_str::<RawVariant>(r#""match""#), Ok(RawVariant::r#match));
    assert_eq!(
        from_str::<RawVariant>(r#""r#match""#),
        Err(Unreadable::Shape(Mismatch("not a variant of RawVariant"))),
    );
}

#[test]
fn missing_keys_are_not_explicit_null() {
    let missing = Unreadable::Shape(Mismatch("missing field"));
    assert_eq!(from_str::<RequiredValue>("{}"), Err(missing));
    assert_eq!(
        from_str::<RequiredValue>(r#"{"value":null}"#),
        Ok(RequiredValue { value: Value::Null }),
    );
    assert_eq!(
        from_str::<RequiredValue>(r#"{"value":1}"#),
        Ok(RequiredValue { value: Value::Number(1.0) }),
    );

    assert_eq!(from_str::<RequiredUnit>("{}"), Err(missing));
    assert_eq!(
        from_str::<RequiredUnit>(r#"{"unit":null}"#),
        Ok(RequiredUnit { unit: () }),
    );
    assert_eq!(
        from_str::<RequiredUnit>(r#"{"unit":1}"#),
        Err(Unreadable::Shape(Mismatch("expected null"))),
    );

    assert_eq!(from_str::<OptionalValue>("{}"), Ok(OptionalValue { value: None }));
    assert_eq!(
        from_str::<OptionalValue>(r#"{"value":null}"#),
        Ok(OptionalValue { value: None }),
    );
    assert_eq!(
        from_str::<OptionalValue>(r#"{"value":1}"#),
        Ok(OptionalValue { value: Some(Value::Number(1.0)) }),
    );
}

#[test]
fn an_integer_that_two_texts_could_mean_is_refused() {
    // 2^53 - 1 is the last whole number that no other whole number is read as.
    assert_eq!(from_str::<u64>("9007199254740991"), Ok(9_007_199_254_740_991));
    assert_eq!(from_str::<i64>("9007199254740991"), Ok(9_007_199_254_740_991));
    assert_eq!(from_str::<i64>("-9007199254740991"), Ok(-9_007_199_254_740_991));
    // 2^53 + 1 is read as 2^53, so neither can be told from the other.
    let mut taken = Vec::new();
    for text in ["9007199254740993", "9007199254740992", "18446744073709551615"] {
        taken.extend(from_str::<u64>(text).ok().map(|n| format!("{text} as u64 {n}")));
    }
    for text in ["9007199254740993", "-9007199254740993", "9007199254740992", "-9007199254740992", "-9223372036854775808"] {
        taken.extend(from_str::<i64>(text).ok().map(|n| format!("{text} as i64 {n}")));
    }
    assert!(taken.is_empty(), "{taken:#?}");
}
