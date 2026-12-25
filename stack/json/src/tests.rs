//! The properties the crate doc claims, checked here until they are
//! contracts: round trips over generated values, and the RFC 8259 edges.

use crate::{decode, encode, Object, Value, MAX_DEPTH};

/// A small deterministic generator, so a failure reproduces from its seed.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

fn arbitrary(rng: &mut Rng, depth: u32) -> Value {
    let pieces = ["a", "é", "\"", "\\", "\n", "\u{1}", "😀", "/", " ", "\u{7f}", "\u{2028}"];
    let text = |rng: &mut Rng| (0..rng.below(5)).map(|_| pieces[rng.below(pieces.len() as u64) as usize]).collect::<String>();
    match rng.below(if depth == 0 { 4 } else { 6 }) {
        0 => Value::Null,
        1 => Value::Bool(rng.below(2) == 1),
        2 => {
            let numbers = [0.0, -0.0, 1.5, -2.0, 1e300, 5e-324, 0.1, 123456789.0, f64::MAX, -1e-7];
            Value::Number(numbers[rng.below(numbers.len() as u64) as usize] * if rng.below(2) == 0 { 1.0 } else { 0.5 })
        }
        3 => Value::String(text(rng)),
        4 => Value::Array((0..rng.below(4)).map(|_| arbitrary(rng, depth - 1)).collect()),
        _ => {
            let mut entries: Vec<(String, Value)> = Vec::new();
            for _ in 0..rng.below(4) {
                let key = text(rng);
                if !entries.iter().any(|(k, _)| *k == key) {
                    entries.push((key, arbitrary(rng, depth - 1)));
                }
            }
            Value::Object(entries.into())
        }
    }
}

#[test]
fn decode_reads_back_what_encode_wrote() {
    for seed in 1..=500u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let value = arbitrary(&mut rng, 4);
        let text = encode(&value);
        assert_eq!(decode(&text), Ok(value), "seed {seed}: {text}");
    }
}

#[test]
fn escapes_and_whitespace_are_read() {
    let value = decode(" { \"a\" : [ 1 , -0.5e+2 , true , null ] ,\n\t\"b\\u00e9\\ud83d\\ude00\\/\" : \"x\\ty\" } ").unwrap();
    assert_eq!(
        value,
        Value::Object(vec![
            ("a".into(), Value::Array(vec![Value::Number(1.0), Value::Number(-50.0), Value::Bool(true), Value::Null])),
            ("bé😀/".into(), Value::String("x\ty".into())),
        ].into())
    );
    assert_eq!(value.get("a").and_then(|a| if let Value::Array(v) = a { v[1].as_f64() } else { None }), Some(-50.0));
    assert_eq!(encode(&Value::String("\u{1}\"".into())), "\"\\u0001\\\"\"");
    // A number with no JSON form is written as null, as JSON.stringify does.
    assert_eq!(encode(&Value::Array(vec![Value::Number(f64::INFINITY), Value::Number(f64::NAN)])), "[null,null]");
}

#[test]
fn string_runs_stop_at_escapes_controls_and_end_of_input() {
    let run = "aé中🙂".repeat(4096);
    let text = format!(r#""{run}\n{run}\"終""#);
    assert_eq!(decode(&text), Ok(Value::String(format!("{run}\n{run}\"終"))));

    let prefix = r#""é\t中🙂"#;
    for control in '\0'..='\u{1f}' {
        let err = decode(&format!("{prefix}{control}end\"")).unwrap_err();
        assert_eq!((err.at, err.why), (prefix.len(), "control character in string"));
    }
    let err = decode(prefix).unwrap_err();
    assert_eq!((err.at, err.why), (prefix.len(), "unclosed string"));
}

#[test]
fn what_is_not_json_is_refused() {
    let bad = [
        "", " ", "[1,]", "{\"a\":1,}", "01", "-", "1.", ".5", "1e", "+1", "[1 2]", "{a:1}",
        "\"\\ud800\"", "\"\\udc00\"", "\"\\ud800\\u0041\"", "\"\\x\"", "\"abc", "\"a\nb\"",
        "nul", "truex", "[1]x", "{\"a\":1,\"a\":2}", "1e400", "NaN", "[", "{\"a\"}",
    ];
    for text in bad {
        assert!(decode(text).is_err(), "{text:?} was accepted as {:?}", decode(text));
    }
    assert_eq!(decode("{\"k\":1,\"k\":2}").unwrap_err().why, "repeated key");
}

#[test]
fn nesting_stops_at_the_limit() {
    let nest = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
    assert!(decode(&nest(MAX_DEPTH)).is_ok());
    assert_eq!(decode(&nest(MAX_DEPTH + 1)).unwrap_err().why, "nested too deep");
    // Far past the limit is refused, not a stack overflow.
    assert!(decode(&"[".repeat(1_000_000)).is_err());
    let objects = format!("{}1{}", "{\"a\":".repeat(MAX_DEPTH + 1), "}".repeat(MAX_DEPTH + 1));
    assert_eq!(decode(&objects).unwrap_err().why, "nested too deep");
}

#[test]
fn many_unique_keys_are_read_in_one_pass() {
    // A duplicate check that searches the keys read so far takes the square
    // of their count: 50,000 keys took tens of seconds. A map makes it one
    // pass, and the object keeps the order it was written in.
    let n = 50_000;
    let mut text = String::from("{");
    for i in 0..n {
        if i > 0 {
            text.push(',');
        }
        text.push_str(&format!("\"key{i}\":{i}"));
    }
    text.push('}');
    let started = std::time::Instant::now();
    let value = decode(&text).expect("50,000 unique keys are JSON");
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(5), "50,000 unique keys took {took:?}: the duplicate check walks what came before");
    let Value::Object(entries) = &value else { panic!("not an object") };
    assert_eq!(entries.len(), n);
    assert_eq!(entries[0].0, "key0");
    assert_eq!(entries[n - 1].0, format!("key{}", n - 1));
    // A lookup is indexed too, so it does not walk the object either.
    let started = std::time::Instant::now();
    for i in 0..n {
        assert_eq!(value.get(&format!("key{i}")).and_then(Value::as_f64), Some(i as f64), "key{i}");
    }
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(5), "50,000 lookups took {took:?}");
}

#[test]
fn a_repeated_key_is_refused_among_many() {
    // The map that makes reading one pass still refuses a second key, at
    // the byte where it starts.
    let mut text = String::from("{");
    for i in 0..1_000 {
        if i > 0 {
            text.push(',');
        }
        text.push_str(&format!("\"key{i}\":{i}"));
    }
    let at = text.len() + 1;
    text.push_str(",\"key500\":0}");
    let err = decode(&text).unwrap_err();
    assert_eq!((err.at, err.why), (at, "repeated key"));
}

#[test]
fn an_object_keeps_its_order_and_its_index_through_changes() {
    let mut object = Object::new();
    for i in 0..100 {
        object.push((format!("k{i}"), Value::Number(i as f64)));
    }
    assert_eq!(object[3].0, "k3");
    assert_eq!(object.get("k37"), Some(&Value::Number(37.0)));
    object.remove(3);
    assert_eq!(object.get("k3"), None);
    assert_eq!(object.get("k37"), Some(&Value::Number(37.0)));
    assert_eq!(object.pop().map(|(key, _)| key), Some("k99".to_string()));
    assert_eq!(object.len(), 98);
    assert_eq!(object[3].0, "k4");
}
