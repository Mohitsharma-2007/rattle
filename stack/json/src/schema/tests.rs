//! The keywords, the refusal of what is not supported, and the limits,
//! checked here until they are contracts.

use super::{Issue, Refused, Schema, MAX_ERRORS, MAX_SCHEMA_DEPTH, MAX_WORK};
use crate::{decode, Value};

fn read(text: &str) -> Result<Schema, Refused> {
    Schema::read(&decode(text).unwrap())
}

fn schema(text: &str) -> Schema {
    read(text).unwrap()
}

fn refused(text: &str) -> Refused {
    read(text).unwrap_err()
}

fn validate(schema: &Schema, instance: &str) -> Vec<Issue> {
    schema.validate(&decode(instance).unwrap())
}

fn issue(path: &str, keyword: &'static str, why: &str) -> Issue {
    Issue { path: path.to_string(), keyword, why: why.to_string() }
}

#[test]
fn type_keyword() {
    let s = schema(r##"{"type":"string"}"##);
    assert!(validate(&s, r#""text""#).is_empty());
    assert_eq!(validate(&s, "5"), vec![issue("", "type", "expected string, found number")]);

    let s = schema(r##"{"type":["string","null"]}"##);
    assert!(validate(&s, r#""text""#).is_empty());
    assert!(validate(&s, "null").is_empty());
    assert_eq!(validate(&s, "5"), vec![issue("", "type", "expected string or null, found number")]);

    let s = schema(r##"{"type":"integer"}"##);
    assert!(validate(&s, "3").is_empty());
    assert!(validate(&s, "-2").is_empty());
    assert_eq!(validate(&s, "1.5"), vec![issue("", "type", "expected integer, found number")]);

    let s = schema(r##"{"type":"number"}"##);
    assert!(validate(&s, "1.5").is_empty());

    // The path names the place in the instance that failed.
    let s = schema(r##"{"properties":{"a":{"type":"string"}}}"##);
    assert_eq!(validate(&s, r#"{"a":5}"#), vec![issue("/a", "type", "expected string, found number")]);
}

#[test]
fn enum_and_const() {
    let s = schema(r##"{"enum":["red","green",1]}"##);
    assert!(validate(&s, r#""red""#).is_empty());
    assert!(validate(&s, "1").is_empty());
    assert_eq!(validate(&s, r#""blue""#), vec![issue("", "enum", "value is not in enum")]);
    assert_eq!(validate(&s, "true"), vec![issue("", "enum", "value is not in enum")]);

    // Object members compare without key order; numbers compare as f64.
    let s = schema(r##"{"const":{"a":1,"b":[2]}}"##);
    assert!(validate(&s, r#"{"b":[2],"a":1}"#).is_empty());
    assert!(validate(&s, r#"{"a":1,"b":[2]}"#).is_empty());
    assert_eq!(validate(&s, r#"{"a":1}"#), vec![issue("", "const", "value is not equal to const")]);

    let s = schema(r##"{"const":1}"##);
    assert!(validate(&s, "1.0").is_empty());
    assert_eq!(validate(&s, r#""1""#), vec![issue("", "const", "value is not equal to const")]);
}

#[test]
fn properties_required_and_additional_properties() {
    let s = schema(r##"{
        "type":"object",
        "properties":{"name":{"type":"string"},"age":{"type":"integer"}},
        "required":["name"],
        "additionalProperties":false
    }"##);
    assert!(validate(&s, r#"{"name":"Ann","age":3}"#).is_empty());
    assert_eq!(
        validate(&s, r#"{"age":3}"#),
        vec![issue("", "required", "missing required property \"name\"")]
    );
    assert_eq!(
        validate(&s, r#"{"name":"Ann","extra":1}"#),
        vec![issue("/extra", "additionalProperties", "false schema")]
    );
    assert_eq!(
        validate(&s, r#"{"name":5}"#),
        vec![issue("/name", "type", "expected string, found number")]
    );

    // additionalProperties as a schema checks the extra keys.
    let s = schema(r##"{"properties":{"a":{}},"additionalProperties":{"type":"string"}}"##);
    assert!(validate(&s, r#"{"a":1,"b":"x"}"#).is_empty());
    assert_eq!(
        validate(&s, r#"{"a":1,"b":2}"#),
        vec![issue("/b", "type", "expected string, found number")]
    );

    // Without `properties`, every key is additional.
    let s = schema(r##"{"additionalProperties":false}"##);
    assert_eq!(
        validate(&s, r#"{"a":1}"#),
        vec![issue("/a", "additionalProperties", "false schema")]
    );

    // Object keywords do not apply to a non-object instance.
    let s = schema(r##"{"properties":{"a":{"type":"string"}},"required":["a"],"additionalProperties":false}"##);
    assert!(validate(&s, "5").is_empty());
    assert!(validate(&s, r#""text""#).is_empty());
}

#[test]
fn array_keywords() {
    let s = schema(r##"{"prefixItems":[{"type":"string"},{"type":"number"}],"items":{"type":"boolean"}}"##);
    assert!(validate(&s, r#"["a",1,true]"#).is_empty());
    assert!(validate(&s, r#"["a"]"#).is_empty());
    assert_eq!(
        validate(&s, r#"["a",1,1]"#),
        vec![issue("/2", "type", "expected boolean, found number")]
    );
    // Past prefixItems, `items` applies.
    assert_eq!(
        validate(&s, r#"["a",1,true,5]"#),
        vec![issue("/3", "type", "expected boolean, found number")]
    );

    let s = schema(r##"{"items":{"type":"string"}}"##);
    assert_eq!(validate(&s, r#"["a",1]"#), vec![issue("/1", "type", "expected string, found number")]);

    // Boolean schemas.
    let s = schema(r##"{"items":true}"##);
    assert!(validate(&s, r#"[1,2]"#).is_empty());
    let s = schema(r##"{"items":false}"##);
    assert_eq!(validate(&s, r#"[1]"#), vec![issue("/0", "items", "false schema")]);

    let s = schema(r##"{"minItems":2}"##);
    assert_eq!(validate(&s, "[1]"), vec![issue("", "minItems", "array length 1 is less than minItems 2")]);
    let s = schema(r##"{"maxItems":1}"##);
    assert_eq!(validate(&s, "[1,2]"), vec![issue("", "maxItems", "array length 2 is greater than maxItems 1")]);

    // Array keywords do not apply to a non-array instance.
    let s = schema(r##"{"items":{"type":"string"},"minItems":2,"maxItems":1}"##);
    assert!(validate(&s, r#""text""#).is_empty());
    assert!(validate(&s, "5").is_empty());
}

#[test]
fn string_keywords_count_characters() {
    let s = schema(r##"{"minLength":2,"maxLength":3}"##);
    assert!(validate(&s, r#""ab""#).is_empty());
    // Two characters, not bytes: é and 😀 are one character each.
    assert!(validate(&s, r#""é😀""#).is_empty());
    assert_eq!(
        validate(&s, r#""é""#),
        vec![issue("", "minLength", "string length 1 is less than minLength 2")]
    );
    assert_eq!(
        validate(&s, r#""abcd""#),
        vec![issue("", "maxLength", "string length 4 is greater than maxLength 3")]
    );

    // String keywords do not apply to a non-string instance.
    let s = schema(r##"{"minLength":5,"maxLength":1}"##);
    assert!(validate(&s, "5").is_empty());
    assert!(validate(&s, "[]").is_empty());
}

#[test]
fn number_keywords() {
    let s = schema(r##"{"minimum":1,"maximum":5}"##);
    assert!(validate(&s, "1").is_empty());
    assert!(validate(&s, "5").is_empty());
    assert_eq!(validate(&s, "0"), vec![issue("", "minimum", "number 0 is less than minimum 1")]);
    assert_eq!(validate(&s, "6"), vec![issue("", "maximum", "number 6 is greater than maximum 5")]);

    let s = schema(r##"{"exclusiveMinimum":1,"exclusiveMaximum":5}"##);
    assert!(validate(&s, "3").is_empty());
    assert!(validate(&s, "1.5").is_empty());
    assert_eq!(
        validate(&s, "1"),
        vec![issue("", "exclusiveMinimum", "number 1 is not greater than exclusiveMinimum 1")]
    );
    assert_eq!(
        validate(&s, "5"),
        vec![issue("", "exclusiveMaximum", "number 5 is not less than exclusiveMaximum 5")]
    );

    // Number keywords do not apply to a non-number instance.
    let s = schema(r##"{"minimum":5,"maximum":1}"##);
    assert!(validate(&s, r#""text""#).is_empty());
    assert!(validate(&s, "[]").is_empty());
}

#[test]
fn combinators() {
    let s = schema(r##"{"allOf":[{"type":"number"},{"minimum":0}]}"##);
    assert!(validate(&s, "3").is_empty());
    assert_eq!(validate(&s, "-1"), vec![issue("", "minimum", "number -1 is less than minimum 0")]);
    assert_eq!(validate(&s, r#""x""#), vec![issue("", "type", "expected number, found string")]);

    let s = schema(r##"{"anyOf":[{"type":"string"},{"type":"number"}]}"##);
    assert!(validate(&s, r#""a""#).is_empty());
    assert!(validate(&s, "1").is_empty());
    assert_eq!(validate(&s, "true"), vec![issue("", "anyOf", "no anyOf schema matched")]);

    let s = schema(r##"{"oneOf":[{"type":"string"},{"type":"number"}]}"##);
    assert!(validate(&s, r#""a""#).is_empty());
    assert!(validate(&s, "1").is_empty());
    assert_eq!(validate(&s, "true"), vec![issue("", "oneOf", "no oneOf schema matched")]);
    let s = schema(r##"{"oneOf":[{"type":"number"},{"minimum":0}]}"##);
    assert!(validate(&s, "-1").is_empty());
    assert_eq!(
        validate(&s, "3"),
        vec![issue("", "oneOf", "more than one oneOf schema matched")]
    );

    let s = schema(r##"{"not":{"type":"string"}}"##);
    assert!(validate(&s, "1").is_empty());
    assert_eq!(validate(&s, r#""a""#), vec![issue("", "not", "value matches the negated schema")]);
}

#[test]
fn local_refs_to_defs() {
    let s = schema(r##"{
        "$defs":{"positive":{"type":"number","exclusiveMinimum":0}},
        "properties":{"n":{"$ref":"#/$defs/positive"}}
    }"##);
    assert!(validate(&s, r#"{"n":1}"#).is_empty());
    assert_eq!(
        validate(&s, r#"{"n":-1}"#),
        vec![issue("/n", "exclusiveMinimum", "number -1 is not greater than exclusiveMinimum 0")]
    );

    // A recursive schema over a linked list.
    let s = schema(r##"{
        "$defs":{"node":{"type":"object","properties":{"value":{"type":"number"},"next":{"$ref":"#/$defs/node"}}}},
        "$ref":"#/$defs/node"
    }"##);
    assert!(validate(&s, r#"{"value":1,"next":{"value":2}}"#).is_empty());
    assert_eq!(
        validate(&s, r#"{"value":1,"next":{"value":"x"}}"#),
        vec![issue("/next/value", "type", "expected number, found string")]
    );
    assert_eq!(
        validate(&s, r#"{"value":1,"next":null}"#),
        vec![issue("/next", "type", "expected object, found null")]
    );

    // A boolean schema as a property's schema.
    let s = schema(r##"{"properties":{"a":false,"b":true}}"##);
    assert_eq!(
        validate(&s, r#"{"a":1,"b":1}"#),
        vec![issue("/a", "properties", "false schema")]
    );
}

#[test]
fn ref_refusals() {
    assert_eq!(refused(r##"{"$ref":5}"##).why, "$ref must be a string");
    for text in [
        r##"{"$ref":"http://example.com/s.json"}"##,
        r##"{"$ref":"other.json#"}"##,
        r##"{"$ref":"#/other"}"##,
        r##"{"$ref":"#/$defs/missing"}"##,
    ] {
        assert_eq!(
            refused(text).why,
            "unsupported or unresolved $ref: only \"#\" and \"#/$defs/name\" are local",
            "{text}"
        );
    }
    assert_eq!(refused(r##"{"$ref":"#/$defs/x","$defs":{"x":5}}"##).why, "$ref target is not a schema");

    // A name with a pointer escape resolves.
    assert!(read(r##"{"$defs":{"a/b":{}},"$ref":"#/$defs/a~1b"}"##).is_ok());
}

#[test]
fn unsupported_keywords_are_refused() {
    for (text, keyword) in [
        (r##"{"pattern":"^a"}"##, "pattern"),
        (r##"{"format":"email"}"##, "format"),
        (r##"{"uniqueItems":true}"##, "uniqueItems"),
        (r##"{"contains":{"type":"string"}}"##, "contains"),
        (r##"{"if":{},"then":{}}"##, "if"),
        (r##"{"frobnicate":1}"##, "frobnicate"),
    ] {
        assert_eq!(refused(text).why, format!("unsupported keyword \"{keyword}\""), "{text}");
    }

    // Annotation keywords are read and ignored.
    assert!(read(
        r##"{"$schema":"https://json-schema.org/draft/2020-12/schema","$id":"x","$comment":"c","title":"T","description":"d","default":null,"examples":[1],"deprecated":true,"readOnly":true,"writeOnly":false}"##
    )
    .is_ok());
}

#[test]
fn an_empty_required_asks_for_nothing() {
    // Draft 2020-12 validation, section 6.5.3: the same as leaving it out.
    let s = schema(r##"{"type":"object","properties":{"a":{"type":"string"}},"required":[]}"##);
    assert_eq!(validate(&s, "{}"), vec![]);
    assert_eq!(validate(&s, r##"{"a":"x"}"##), vec![]);
    assert_eq!(validate(&s, r##"{"a":1}"##).len(), 1);
}

#[test]
fn malformed_schemas_are_refused() {
    assert_eq!(refused("5").why, "schema document must be an object");
    assert_eq!(refused(r##"{"type":5}"##).why, "type must be a string or an array of strings");
    assert_eq!(refused(r##"{"type":"strng"}"##).why, "unknown type \"strng\"");
    assert_eq!(refused(r##"{"type":["string","string"]}"##).why, "type lists a name twice");
    assert_eq!(refused(r##"{"type":[]}"##).why, "type must not be an empty array");
    assert_eq!(refused(r##"{"enum":[]}"##).why, "enum must be a non-empty array");
    assert_eq!(refused(r##"{"enum":"x"}"##).why, "enum must be a non-empty array");
    assert_eq!(refused(r##"{"required":"a"}"##).why, "required must be an array of strings");
    assert_eq!(refused(r##"{"required":[1]}"##).why, "required must be an array of strings");
    assert_eq!(refused(r##"{"required":["a","a"]}"##).why, "required lists a property twice");
    assert_eq!(refused(r##"{"properties":5}"##).why, "properties must be an object of schemas");
    assert_eq!(refused(r##"{"properties":{"a":5}}"##).why, "not a schema: expected an object or a boolean");
    assert_eq!(refused(r##"{"additionalProperties":5}"##).why, "not a schema: expected an object or a boolean");
    assert_eq!(refused(r##"{"items":5}"##).why, "not a schema: expected an object or a boolean");
    assert_eq!(refused(r##"{"not":5}"##).why, "not a schema: expected an object or a boolean");
    assert_eq!(refused(r##"{"prefixItems":5}"##).why, "prefixItems must be an array of schemas");
    assert_eq!(refused(r##"{"prefixItems":[5]}"##).why, "not a schema: expected an object or a boolean");
    assert_eq!(refused(r##"{"allOf":[]}"##).why, "must not be an empty array");
    assert_eq!(refused(r##"{"allOf":{}}"##).why, "expected an array of schemas");
    assert_eq!(refused(r##"{"allOf":[5]}"##).why, "not a schema: expected an object or a boolean");
    assert_eq!(refused(r##"{"minItems":-1}"##).why, "expected a non-negative integer");
    assert_eq!(refused(r##"{"minItems":1.5}"##).why, "expected a non-negative integer");
    assert_eq!(refused(r##"{"minLength":"2"}"##).why, "expected a non-negative integer");
    assert_eq!(refused(r##"{"maximum":"5"}"##).why, "expected a number");
    assert_eq!(refused(r##"{"$defs":5}"##).why, "$defs must be an object of schemas");
    assert_eq!(refused(r##"{"$defs":{"a":5}}"##).why, "not a schema: expected an object or a boolean");
}

#[test]
fn error_paths_are_json_pointers() {
    let s = schema(r##"{"properties":{"a/b":{"type":"string"},"~x":{"type":"string"}}}"##);
    let errors = validate(&s, r#"{"a/b":1,"~x":2}"#);
    assert_eq!(errors.len(), 2);
    assert_eq!(errors[0].path, "/a~1b");
    assert_eq!(errors[1].path, "/~0x");
    assert!(errors.iter().all(|e| e.keyword == "type"));

    let s = schema(r##"{"properties":{"a":{"items":{"type":"string"}}}}"##);
    let errors = validate(&s, r#"{"a":[0,[1]]}"#);
    assert_eq!(errors.len(), 2);
    assert_eq!(errors[0].path, "/a/0");
    assert_eq!(errors[1].path, "/a/1");
}

#[test]
fn rfc_style_examples() {
    let s = schema(r##"{
        "type":"object",
        "properties":{
            "name":{"type":"string"},
            "age":{"type":"integer","minimum":0},
            "tags":{"type":"array","items":{"type":"string"},"minItems":1}
        },
        "required":["name"]
    }"##);
    assert!(validate(&s, r#"{"name":"Ann","age":30,"tags":["a","b"]}"#).is_empty());
    assert!(validate(&s, r#"{"name":"Ann"}"#).is_empty());
    let errors = validate(&s, r#"{"age":-1,"tags":[]}"#);
    assert!(errors.iter().any(|e| e.path == "/age" && e.keyword == "minimum"), "{errors:?}");
    assert!(errors.iter().any(|e| e.path == "" && e.keyword == "required"), "{errors:?}");
    assert!(errors.iter().any(|e| e.path == "/tags" && e.keyword == "minItems"), "{errors:?}");
}

#[test]
fn limits_stop_runaway_schemas_and_instances() {
    // Schema nesting is capped when the schema is read. `not` adds one
    // level of JSON nesting per wrapper, so the text stays within the
    // decoder's own nesting limit.
    fn wrapped_not(n: usize, inner: &str) -> String {
        let mut text = inner.to_string();
        for _ in 0..n {
            text = format!(r##"{{"not":{text}}}"##);
        }
        text
    }
    assert!(read(&wrapped_not(MAX_SCHEMA_DEPTH, r##"{"type":"null"}"##)).is_ok());
    assert_eq!(
        read(&wrapped_not(MAX_SCHEMA_DEPTH + 1, r##"{"type":"null"}"##)).unwrap_err().why,
        "schema nested too deep"
    );

    // At most MAX_ERRORS issues are reported.
    let s = schema(r##"{"items":{"type":"string"}}"##);
    let instance = format!("[{}]", vec!["1"; 100].join(","));
    assert_eq!(validate(&s, &instance).len(), MAX_ERRORS);

    // Cyclic $ref is stopped by the ref limit, not a hang.
    let s = schema(r##"{"$defs":{"a":{"$ref":"#/$defs/b"},"b":{"$ref":"#/$defs/a"}},"$ref":"#/$defs/a"}"##);
    let errors = validate(&s, "null");
    assert!(
        errors.iter().any(|e| e.keyword == "$ref" && e.why == "ref recursion limit reached"),
        "{errors:?}"
    );

    // A self-referencing schema wrapped deep enough hits the check depth.
    // `allOf` passes errors through to the caller, so the limit issue is
    // reported; `not` now fails closed on the limit itself, tested below.
    fn wrapped_all_of(n: usize, inner: &str) -> String {
        let mut text = inner.to_string();
        for _ in 0..n {
            text = format!(r##"{{"allOf":[{text}]}}"##);
        }
        text
    }
    let s = schema(&wrapped_all_of(MAX_SCHEMA_DEPTH - 1, r##"{"$ref":"#"}"##));
    let errors = validate(&s, "null");
    assert!(errors.iter().any(|e| e.why == "validation depth limit reached"), "{errors:?}");
}

#[test]
fn a_recursive_schema_reads_a_list_longer_than_the_ref_limit() {
    let s = schema(
        r##"{"$defs":{"node":{"properties":{"value":{"type":"number"},"next":{"$ref":"#/$defs/node"}}}},"$ref":"#/$defs/node"}"##,
    );
    let list = |nodes: usize, last: &str| {
        let mut text = format!(r##"{{"value":{last}}}"##);
        for _ in 1..nodes {
            text = format!(r##"{{"value":1,"next":{text}}}"##);
        }
        text
    };
    assert_eq!(validate(&s, &list(50, "1")), vec![]);
    // The wrong value at the bottom is found, not hidden behind a limit.
    let errors = validate(&s, &list(50, "true"));
    assert!(errors.len() == 1 && errors[0].keyword == "type", "{errors:?}");
}

#[test]
fn not_fails_closed_when_a_limit_is_hit() {
    // The $ref recursion limit trips inside `not`'s trial vector. Whether
    // the instance matches the negated schema is then unknown, so `not`
    // reports the limit instead of passing.
    let s = schema(r##"{"not":{"$ref":"#"}}"##);
    assert_eq!(
        validate(&s, "null"),
        vec![issue("", "not", "limit reached while checking the negated schema")]
    );

    // The same when the check depth limit trips, with `allOf` carrying the
    // limit issue towards the trial vector.
    let mut inner = r##"{"$ref":"#"}"##.to_string();
    for _ in 0..MAX_SCHEMA_DEPTH - 2 {
        inner = format!(r##"{{"allOf":[{inner}]}}"##);
    }
    let s = schema(&format!(r##"{{"not":{inner}}}"##));
    assert_eq!(
        validate(&s, "null"),
        vec![issue("", "not", "limit reached while checking the negated schema")]
    );
}

#[test]
fn combinators_fail_closed_when_a_branch_hits_a_limit() {
    // A branch that hit the $ref recursion limit cannot count as a match,
    // so the combinator reports the limit rather than a wrong verdict.
    let s = schema(r##"{"anyOf":[{"$ref":"#"}]}"##);
    assert_eq!(
        validate(&s, "null"),
        vec![issue("", "anyOf", "limit reached; no anyOf schema is known to match")]
    );

    let s = schema(r##"{"oneOf":[{"$ref":"#"}]}"##);
    assert_eq!(
        validate(&s, "null"),
        vec![issue("", "oneOf", "limit reached; cannot count the matching schemas")]
    );

    // A clean match elsewhere does not save `oneOf`: the limited branch
    // might have matched too.
    let s = schema(r##"{"oneOf":[{"type":"string"},{"$ref":"#"}]}"##);
    assert_eq!(
        validate(&s, r#""x""#),
        vec![issue("", "oneOf", "limit reached; cannot count the matching schemas")]
    );
}

#[test]
fn work_limit_stops_multiplied_validation() {
    // Every `allOf` branch checks every element of the instance, so
    // branches times elements checks would otherwise run without a cap.
    let n = (MAX_WORK as f64).sqrt() as usize + 2;
    let subs = vec![r##"{"items":true}"##; n].join(",");
    let s = schema(&format!(r##"{{"allOf":[{subs}]}}"##));
    let instance = format!("[{}]", vec!["0"; n].join(","));
    let errors = validate(&s, &instance);
    assert!(
        errors.iter().any(|e| e.why == "validation work limit reached"),
        "{errors:?}"
    );
}

#[test]
fn work_limit_stops_multiplied_comparison() {
    // `const` compares objects key by key, so a large object pair is
    // quadratic without a work budget.
    let body = (0..450).map(|i| format!("\"k{i}\":{i}")).collect::<Vec<_>>().join(",");
    let s = schema(&format!(r##"{{"const":{{{body}}}}}"##));
    let errors = validate(&s, &format!("{{{body}}}"));
    assert!(
        errors.iter().any(|e| e.why == "limit reached while comparing"),
        "{errors:?}"
    );
}

#[test]
fn ref_percent_escapes_are_uri_fragment_escapes() {
    // `%20` decodes to a space before the name is looked up, so this names
    // `a b` (false), not the literal key `a%20b` (true).
    let s = schema(r##"{"$defs":{"a b":false,"a%20b":true},"$ref":"#/$defs/a%20b"}"##);
    assert_eq!(validate(&s, "null"), vec![issue("", "$ref", "false schema")]);

    // The decoded name validates normally.
    let s = schema(r##"{"$defs":{"a b":{"type":"string"}},"$ref":"#/$defs/a%20b"}"##);
    assert!(validate(&s, r#""x""#).is_empty());
    assert_eq!(
        validate(&s, "5"),
        vec![issue("", "type", "expected string, found number")]
    );

    // Pointer escapes are undone after percent-decoding: `~1` names `/`.
    let s = schema(r##"{"$defs":{"a/b c":{"type":"string"}},"$ref":"#/$defs/a~1b%20c"}"##);
    assert!(validate(&s, r#""x""#).is_empty());
    assert_eq!(
        validate(&s, "5"),
        vec![issue("", "type", "expected string, found number")]
    );

    // Broken escapes and bytes that are not UTF-8 are refused.
    for text in [
        r##"{"$defs":{"a":{}},"$ref":"#/$defs/a%"}"##,
        r##"{"$defs":{"a":{}},"$ref":"#/$defs/a%2"}"##,
        r##"{"$defs":{"a":{}},"$ref":"#/$defs/a%zz"}"##,
        r##"{"$defs":{"a":{}},"$ref":"#/$defs/%FF"}"##,
        r##"{"$defs":{"a":{}},"$ref":"#/$defs/%C0%AF"}"##,
    ] {
        assert_eq!(
            refused(text).why,
            "unsupported or unresolved $ref: only \"#\" and \"#/$defs/name\" are local",
            "{text}"
        );
    }
}

#[test]
fn ref_decoded_slash_separates_segments() {
    // `%2F` is decoded before splitting on `/`, so it is a segment
    // separator like a plain `/`, not part of the flat key `a/b`.
    for text in [
        r##"{"$defs":{"a/b":{}},"$ref":"#/$defs/a%2Fb"}"##,
        r##"{"$defs":{"a":{"not":{}}},"$ref":"#/$defs/a%2Fb"}"##,
    ] {
        assert_eq!(
            refused(text).why,
            "unsupported or unresolved $ref: only \"#\" and \"#/$defs/name\" are local",
            "{text}"
        );
    }
    // `~1` is how the flat key with a slash is named.
    assert!(read(r##"{"$defs":{"a/b":{}},"$ref":"#/$defs/a~1b"}"##).is_ok());
}

#[test]
fn ref_name_is_one_pointer_segment() {
    // A raw `/` in a `$ref` would name a further pointer segment, which
    // this subset does not support; it is refused instead of being read as
    // the flat key that `#/$defs/a~1b` names, or as a walked path.
    for text in [
        // A whole-remainder lookup would read the flat key `a/b`.
        r##"{"$defs":{"a/b":{}},"$ref":"#/$defs/a/b"}"##,
        // A segment-walking lookup would read `not` inside the def; `not`
        // keeps that def a valid schema, so the `$ref` is what is refused.
        r##"{"$defs":{"a":{"not":{}}},"$ref":"#/$defs/a/not"}"##,
    ] {
        assert_eq!(
            refused(text).why,
            "unsupported or unresolved $ref: only \"#\" and \"#/$defs/name\" are local",
            "{text}"
        );
    }
    // The escaped form still names the flat key.
    assert!(read(r##"{"$defs":{"a/b":{}},"$ref":"#/$defs/a~1b"}"##).is_ok());
}

#[test]
fn deep_values_are_refused_when_the_schema_is_read() {
    // `decode` caps nesting, but a `Value` built in code can go deeper;
    // `read` refuses it rather than cloning it recursively.
    let mut deep = Value::Null;
    for _ in 0..1000 {
        deep = Value::Array(vec![deep]);
    }
    let doc = Value::Object(vec![("const".to_string(), deep)].into());
    assert_eq!(Schema::read(&doc).unwrap_err().why, "value nested too deep");
}
