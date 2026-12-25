//! JSON Schema validation, a subset of draft 2020-12.
//!
//! Owns: reading a schema (`Schema::read`), which refuses any keyword it
//! does not know instead of ignoring it, and checking an instance
//! (`Schema::validate`), which reports every failure as an `Issue` naming
//! the instance path as a JSON Pointer and the keyword that failed.
//! Never absorbs: JSON text, which is `decode.rs`.
//!
//! Supported keywords: `type`, `enum`, `const`, `properties`, `required`,
//! `additionalProperties`, `items`, `prefixItems`, `minItems`, `maxItems`,
//! `minLength`, `maxLength` (counted in characters), `minimum`, `maximum`,
//! `exclusiveMinimum`, `exclusiveMaximum`, `allOf`, `anyOf`, `oneOf`, `not`,
//! and a local `$ref` of the form `#` or `#/$defs/name`, where the fragment
//! is percent-decoded as UTF-8 (RFC 6901 section 6) and the name is one
//! pointer segment (`~0` and `~1` escapes; a raw or `%2F`-decoded `/` is
//! refused as a further segment). The annotation keywords `$schema`, `$id`,
//! `$comment`, `title`, `description`, `default`, `examples`, `deprecated`,
//! `readOnly` and `writeOnly` are read
//! and ignored. Any other keyword — `pattern`, `format`, `if`, and so on —
//! is refused when the schema is read, so a constraint is never silently
//! dropped. A schema position holds an object or a boolean; the schema
//! document itself must be an object.
//!
//! Five limits keep a hostile schema or instance from hanging or
//! overflowing the stack: when the schema is read, no value in the document
//! nests deeper than `decode` reads and no schema position nests deeper
//! than `MAX_SCHEMA_DEPTH`; a validation descends at most `MAX_CHECK_DEPTH`
//! deep, follows at most `MAX_REF_DEPTH` `$ref` hops on one value, and
//! spends at most `MAX_WORK` units of work; and at most `MAX_ERRORS` issues
//! are reported. Hitting a limit is reported as an issue, so validation
//! fails closed: a combinator whose trial vector hit a limit reports the
//! limit instead of guessing.

use crate::{Value, MAX_DEPTH};
use std::cell::Cell;

/// The deepest schema nesting `Schema::read` accepts.
pub const MAX_SCHEMA_DEPTH: usize = 64;
/// The deepest validation descent, over schema and instance together.
pub const MAX_CHECK_DEPTH: usize = 256;
/// The most `$ref` hops on one value, without going down into it. A
/// recursive schema over a long list takes one hop per node, not one chain.
pub const MAX_REF_DEPTH: usize = 32;
/// The most issues `validate` reports.
pub const MAX_ERRORS: usize = 64;
/// The most work `validate` performs, counted in schema checks, object key
/// scans and equality steps: combinator branches are otherwise re-checked
/// against the whole instance without bound.
pub const MAX_WORK: usize = 100_000;

/// Why a schema is refused, and the JSON Pointer into the schema document
/// where that was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub at: String,
    pub why: String,
}

/// Why an instance failed: the JSON Pointer into the instance (`""` for the
/// whole instance) and the keyword that failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub path: String,
    pub keyword: &'static str,
    pub why: String,
}

/// A read schema, ready to check instances against.
#[derive(Clone, Debug)]
pub struct Schema {
    root: Value,
}

impl Schema {
    /// Reads a schema value, refusing any keyword it does not support and
    /// any value nested deeper than `decode` reads (the derived `Clone`
    /// of `Value` recurses).
    pub fn read(schema: &Value) -> Result<Schema, Refused> {
        if !matches!(schema, Value::Object(_)) {
            return Err(refused("", "schema document must be an object"));
        }
        check_value_depth(schema)?;
        check_schema(schema, schema, "", 0)?;
        Ok(Schema { root: schema.clone() })
    }

    /// Every way `instance` fails the schema; empty means valid. At most
    /// `MAX_ERRORS` issues are reported.
    pub fn validate(&self, instance: &Value) -> Vec<Issue> {
        let validator = Validator {
            root: &self.root,
            depth: Cell::new(0),
            refs: Cell::new((std::ptr::null(), 0)),
            hits: Cell::new(0),
            work: Cell::new(MAX_WORK),
        };
        let mut errors = Vec::new();
        // The root is an object (`read` refuses otherwise), so `via` is
        // never used for it.
        validator.check(&self.root, instance, "", "schema", &mut errors);
        errors
    }
}

fn refused(at: &str, why: &str) -> Refused {
    Refused { at: at.to_string(), why: why.to_string() }
}

/// `path` extended with one JSON Pointer segment, `~` and `/` escaped.
fn child_path(path: &str, segment: &str) -> String {
    let mut out = String::with_capacity(path.len() + segment.len() + 1);
    out.push_str(path);
    out.push('/');
    for c in segment.chars() {
        match c {
            '~' => out.push_str("~0"),
            '/' => out.push_str("~1"),
            c => out.push(c),
        }
    }
    out
}

/// The target of a local `$ref`: `#` is the whole document, `#/$defs/name`
/// an entry of the document's `$defs`. The fragment is percent-decoded as
/// UTF-8 first, as RFC 6901 section 6 requires, and then split on `/`; a
/// decoded `/` is thus a segment separator, not part of the name. The name
/// is one JSON Pointer segment, unescaped (`~0`, `~1`); a further segment is
/// not supported, so it is refused.
fn resolve_ref<'a>(root: &'a Value, r: &str) -> Option<&'a Value> {
    let decoded = percent_decode(r.strip_prefix('#')?)?;
    if decoded.is_empty() {
        return Some(root);
    }
    let name = unescape(decoded.strip_prefix("/$defs/")?)?;
    root.get("$defs")?.get(name.as_str())
}

/// Percent-decodes a URI fragment as UTF-8; a broken `%` escape or bytes that
/// are not UTF-8 are refused.
fn percent_decode(fragment: &str) -> Option<String> {
    fn hex(b: u8) -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    }
    let bytes = fragment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = hex(*bytes.get(i + 1)?)?;
            let lo = hex(*bytes.get(i + 2)?)?;
            out.push(hi * 16 + lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn unescape(segment: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = segment.chars();
    while let Some(c) = chars.next() {
        match c {
            '~' => match chars.next() {
                Some('0') => out.push('~'),
                Some('1') => out.push('/'),
                _ => return None,
            },
            // A raw `/` is another pointer segment, not part of the name.
            '/' => return None,
            c => out.push(c),
        }
    }
    Some(out)
}

fn type_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn matches_type(name: &str, value: &Value) -> bool {
    match name {
        "null" => matches!(value, Value::Null),
        "boolean" => matches!(value, Value::Bool(_)),
        "object" => matches!(value, Value::Object(_)),
        "array" => matches!(value, Value::Array(_)),
        "number" => matches!(value, Value::Number(_)),
        "integer" => matches!(value, Value::Number(n) if n.is_finite() && n.fract() == 0.0),
        "string" => matches!(value, Value::String(_)),
        _ => false,
    }
}

fn is_non_negative_integer(value: &Value) -> bool {
    matches!(value, Value::Number(n) if n.is_finite() && n.fract() == 0.0 && *n >= 0.0)
}

const TYPE_NAMES: [&str; 7] = ["null", "boolean", "object", "array", "number", "integer", "string"];

/// Every array and object in the schema document, iteratively, at most as
/// deep as `decode` reads. The derived `Clone` of `Value` recurses, so a
/// value built in code beyond that depth is refused here instead of
/// overflowing the stack in `read`'s clone.
fn check_value_depth(value: &Value) -> Result<(), Refused> {
    let mut stack = vec![(value, 1usize)];
    while let Some((v, depth)) = stack.pop() {
        match v {
            Value::Array(items) => {
                if depth > MAX_DEPTH {
                    return Err(refused("", "value nested too deep"));
                }
                for item in items {
                    stack.push((item, depth + 1));
                }
            }
            Value::Object(entries) => {
                if depth > MAX_DEPTH {
                    return Err(refused("", "value nested too deep"));
                }
                for (_, v) in entries {
                    stack.push((v, depth + 1));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Reading a schema: every schema position is walked once, so anything
/// validation can reach has been checked here.
fn check_schema(root: &Value, schema: &Value, ptr: &str, depth: usize) -> Result<(), Refused> {
    if depth > MAX_SCHEMA_DEPTH {
        return Err(refused(ptr, "schema nested too deep"));
    }
    let entries = match schema {
        Value::Bool(_) => return Ok(()),
        Value::Object(entries) => entries,
        _ => return Err(refused(ptr, "not a schema: expected an object or a boolean")),
    };
    for (key, value) in entries {
        let at = child_path(ptr, key);
        match key.as_str() {
            "type" => check_type(value, &at)?,
            "enum" => match value {
                Value::Array(items) if !items.is_empty() => {}
                _ => return Err(refused(&at, "enum must be a non-empty array")),
            },
            "const" => {}
            "properties" => {
                let Value::Object(props) = value else {
                    return Err(refused(&at, "properties must be an object of schemas"));
                };
                for (k, sub) in props {
                    check_schema(root, sub, &child_path(&at, k), depth + 1)?;
                }
            }
            "required" => {
                let Value::Array(names) = value else {
                    return Err(refused(&at, "required must be an array of strings"));
                };
                if names.is_empty() {
                    return Err(refused(&at, "required must not be an empty array"));
                }
                let mut seen: Vec<&str> = Vec::new();
                for name in names {
                    let Value::String(s) = name else {
                        return Err(refused(&at, "required must be an array of strings"));
                    };
                    if seen.contains(&s.as_str()) {
                        return Err(refused(&at, "required lists a property twice"));
                    }
                    seen.push(s);
                }
            }
            "additionalProperties" | "items" | "not" => {
                check_schema(root, value, &at, depth + 1)?;
            }
            "prefixItems" => {
                let Value::Array(subs) = value else {
                    return Err(refused(&at, "prefixItems must be an array of schemas"));
                };
                for (i, sub) in subs.iter().enumerate() {
                    check_schema(root, sub, &child_path(&at, &i.to_string()), depth + 1)?;
                }
            }
            "allOf" | "anyOf" | "oneOf" => {
                let Value::Array(subs) = value else {
                    return Err(refused(&at, "expected an array of schemas"));
                };
                if subs.is_empty() {
                    return Err(refused(&at, "must not be an empty array"));
                }
                for (i, sub) in subs.iter().enumerate() {
                    check_schema(root, sub, &child_path(&at, &i.to_string()), depth + 1)?;
                }
            }
            "minItems" | "maxItems" | "minLength" | "maxLength" => {
                if !is_non_negative_integer(value) {
                    return Err(refused(&at, "expected a non-negative integer"));
                }
            }
            "minimum" | "maximum" | "exclusiveMinimum" | "exclusiveMaximum" => {
                if !matches!(value, Value::Number(_)) {
                    return Err(refused(&at, "expected a number"));
                }
            }
            "$ref" => check_ref(root, value, &at)?,
            "$defs" => {
                let Value::Object(defs) = value else {
                    return Err(refused(&at, "$defs must be an object of schemas"));
                };
                for (k, sub) in defs {
                    check_schema(root, sub, &child_path(&at, k), depth + 1)?;
                }
            }
            "$schema" | "$id" | "$comment" | "title" | "description" | "default"
            | "examples" | "deprecated" | "readOnly" | "writeOnly" => {}
            _ => return Err(refused(&at, &format!("unsupported keyword \"{key}\""))),
        }
    }
    Ok(())
}

fn check_type(value: &Value, at: &str) -> Result<(), Refused> {
    let names: Vec<&str> = match value {
        Value::String(s) => vec![s.as_str()],
        Value::Array(items) => {
            let mut names = Vec::new();
            for item in items {
                let Value::String(s) = item else {
                    return Err(refused(at, "type must be a string or an array of strings"));
                };
                names.push(s.as_str());
            }
            names
        }
        _ => return Err(refused(at, "type must be a string or an array of strings")),
    };
    if names.is_empty() {
        return Err(refused(at, "type must not be an empty array"));
    }
    for (i, name) in names.iter().enumerate() {
        if !TYPE_NAMES.contains(name) {
            return Err(refused(at, &format!("unknown type \"{name}\"")));
        }
        if names[..i].contains(name) {
            return Err(refused(at, "type lists a name twice"));
        }
    }
    Ok(())
}

fn check_ref(root: &Value, value: &Value, at: &str) -> Result<(), Refused> {
    let Value::String(r) = value else {
        return Err(refused(at, "$ref must be a string"));
    };
    let Some(target) = resolve_ref(root, r) else {
        return Err(refused(at, "unsupported or unresolved $ref: only \"#\" and \"#/$defs/name\" are local"));
    };
    if !matches!(target, Value::Object(_) | Value::Bool(_)) {
        return Err(refused(at, "$ref target is not a schema"));
    }
    Ok(())
}

struct Validator<'a> {
    root: &'a Value,
    depth: Cell<usize>,
    /// The value the last `$ref` hop was on, and how many hops it has had.
    refs: Cell<(*const Value, usize)>,
    /// How many limits have tripped during this validation. A combinator
    /// snapshots it around a trial vector: if it moved, the trial's verdict
    /// is unreliable.
    hits: Cell<usize>,
    /// Work left in the `MAX_WORK` budget.
    work: Cell<usize>,
}

impl Validator<'_> {
    fn push(&self, errors: &mut Vec<Issue>, path: &str, keyword: &'static str, why: impl Into<String>) {
        if errors.len() < MAX_ERRORS {
            errors.push(Issue { path: path.to_string(), keyword, why: why.into() });
        }
    }

    /// A limit tripped: counted in `hits`, so a combinator running a trial
    /// vector knows its verdict is unreliable, and reported as an issue.
    fn limit(&self, errors: &mut Vec<Issue>, path: &str, via: &'static str, why: &'static str) {
        self.hits.set(self.hits.get() + 1);
        self.push(errors, path, via, why);
    }

    /// One unit of the work budget; false once `MAX_WORK` units are spent.
    fn spend(&self) -> bool {
        let work = self.work.get();
        if work == 0 {
            return false;
        }
        self.work.set(work - 1);
        true
    }

    /// JSON equality for `enum` and `const`: objects ignore key order, numbers
    /// compare as `f64`. Iterative, so a deeply nested value cannot overflow
    /// the stack; each step spends from the work budget, and running out of
    /// it reports `false` with the limit counted, so the caller fails closed.
    fn json_equal(&self, a: &Value, b: &Value) -> bool {
        let mut stack = vec![(a, b)];
        while let Some((x, y)) = stack.pop() {
            if !self.spend() {
                self.hits.set(self.hits.get() + 1);
                return false;
            }
            match (x, y) {
                (Value::Null, Value::Null) => {}
                (Value::Bool(p), Value::Bool(q)) if p == q => {}
                (Value::Number(p), Value::Number(q)) if p == q => {}
                (Value::String(p), Value::String(q)) if p == q => {}
                (Value::Array(p), Value::Array(q)) if p.len() == q.len() => {
                    stack.extend(p.iter().zip(q.iter()));
                }
                (Value::Object(p), Value::Object(q)) if p.len() == q.len() => {
                    for (k, v) in p {
                        let mut found = None;
                        for (qk, w) in q {
                            if !self.spend() {
                                self.hits.set(self.hits.get() + 1);
                                return false;
                            }
                            if qk == k {
                                found = Some(w);
                                break;
                            }
                        }
                        let Some(w) = found else { return false };
                        stack.push((v, w));
                    }
                }
                _ => return false,
            }
        }
        true
    }

    fn check(&self, schema: &Value, instance: &Value, path: &str, via: &'static str, errors: &mut Vec<Issue>) {
        if errors.len() >= MAX_ERRORS {
            return;
        }
        let depth = self.depth.get();
        if depth >= MAX_CHECK_DEPTH {
            self.limit(errors, path, via, "validation depth limit reached");
            return;
        }
        if !self.spend() {
            self.limit(errors, path, via, "validation work limit reached");
            return;
        }
        self.depth.set(depth + 1);
        match schema {
            Value::Bool(true) => {}
            Value::Bool(false) => self.push(errors, path, via, "false schema"),
            Value::Object(entries) => self.object(entries, instance, path, errors),
            // `read` refuses anything but an object or a boolean here.
            _ => self.push(errors, path, via, "not a schema"),
        }
        self.depth.set(depth);
    }

    fn object(&self, entries: &[(String, Value)], instance: &Value, path: &str, errors: &mut Vec<Issue>) {
        // `additionalProperties` and `items` look at sibling keywords of the
        // same schema object, so collect them before the loop.
        let props: Option<&[(String, Value)]> = entries
            .iter()
            .find(|(k, _)| k.as_str() == "properties")
            .and_then(|(_, v)| match v {
                Value::Object(p) => Some(p.as_slice()),
                _ => None,
            });
        let prefix_len = entries
            .iter()
            .find(|(k, _)| k.as_str() == "prefixItems")
            .and_then(|(_, v)| match v {
                Value::Array(p) => Some(p.len()),
                _ => None,
            })
            .unwrap_or(0);
        for (key, kw) in entries {
            if errors.len() >= MAX_ERRORS {
                return;
            }
            match key.as_str() {
                "type" => {
                    let names: Vec<&str> = match kw {
                        Value::String(s) => vec![s.as_str()],
                        Value::Array(items) => items.iter().filter_map(|v| v.as_str()).collect(),
                        _ => Vec::new(),
                    };
                    if !names.iter().any(|t| matches_type(t, instance)) {
                        self.push(errors, path, "type", format!("expected {}, found {}", names.join(" or "), type_of(instance)));
                    }
                }
                "enum" => {
                    if let Value::Array(candidates) = kw {
                        let hits = self.hits.get();
                        let found = candidates.iter().any(|c| self.json_equal(c, instance));
                        if self.hits.get() != hits {
                            self.push(errors, path, "enum", "limit reached while comparing");
                        } else if !found {
                            self.push(errors, path, "enum", "value is not in enum");
                        }
                    }
                }
                "const" => {
                    let hits = self.hits.get();
                    let equal = self.json_equal(kw, instance);
                    if self.hits.get() != hits {
                        self.push(errors, path, "const", "limit reached while comparing");
                    } else if !equal {
                        self.push(errors, path, "const", "value is not equal to const");
                    }
                }
                "properties" => {
                    if let (Value::Object(schema_props), Value::Object(inst)) = (kw, instance) {
                        for (k, v) in inst {
                            if errors.len() >= MAX_ERRORS {
                                break;
                            }
                            let mut found = None;
                            for (pk, sub) in schema_props {
                                if !self.spend() {
                                    self.limit(errors, path, "properties", "validation work limit reached");
                                    break;
                                }
                                if pk.as_str() == k.as_str() {
                                    found = Some(sub);
                                    break;
                                }
                            }
                            if let Some(sub) = found {
                                self.check(sub, v, &child_path(path, k), "properties", errors);
                            }
                        }
                    }
                }
                "required" => {
                    if let (Value::Array(names), Value::Object(inst)) = (kw, instance) {
                        for name in names {
                            let Value::String(s) = name else { continue };
                            let mut present = false;
                            let mut exhausted = false;
                            for (k, _) in inst {
                                if !self.spend() {
                                    self.limit(errors, path, "required", "validation work limit reached");
                                    exhausted = true;
                                    break;
                                }
                                if k.as_str() == s.as_str() {
                                    present = true;
                                    break;
                                }
                            }
                            if exhausted {
                                continue;
                            }
                            if !present {
                                self.push(errors, path, "required", format!("missing required property \"{s}\""));
                            }
                        }
                    }
                }
                "additionalProperties" => {
                    if let Value::Object(inst) = instance {
                        for (k, v) in inst {
                            if errors.len() >= MAX_ERRORS {
                                break;
                            }
                            let mut known = false;
                            let mut exhausted = false;
                            if let Some(p) = props {
                                for (pk, _) in p {
                                    if !self.spend() {
                                        self.limit(errors, path, "additionalProperties", "validation work limit reached");
                                        exhausted = true;
                                        break;
                                    }
                                    if pk.as_str() == k.as_str() {
                                        known = true;
                                        break;
                                    }
                                }
                            }
                            if exhausted {
                                continue;
                            }
                            if !known {
                                self.check(kw, v, &child_path(path, k), "additionalProperties", errors);
                            }
                        }
                    }
                }
                "items" => {
                    if let Value::Array(items) = instance {
                        for (i, item) in items.iter().enumerate().skip(prefix_len) {
                            if errors.len() >= MAX_ERRORS {
                                break;
                            }
                            self.check(kw, item, &child_path(path, &i.to_string()), "items", errors);
                        }
                    }
                }
                "prefixItems" => {
                    if let (Value::Array(subs), Value::Array(items)) = (kw, instance) {
                        for (i, sub) in subs.iter().enumerate() {
                            if errors.len() >= MAX_ERRORS {
                                break;
                            }
                            let Some(item) = items.get(i) else { break };
                            self.check(sub, item, &child_path(path, &i.to_string()), "prefixItems", errors);
                        }
                    }
                }
                "minItems" => {
                    if let (Value::Number(min), Value::Array(items)) = (kw, instance) {
                        if (items.len() as f64) < *min {
                            self.push(errors, path, "minItems", format!("array length {} is less than minItems {min}", items.len()));
                        }
                    }
                }
                "maxItems" => {
                    if let (Value::Number(max), Value::Array(items)) = (kw, instance) {
                        if (items.len() as f64) > *max {
                            self.push(errors, path, "maxItems", format!("array length {} is greater than maxItems {max}", items.len()));
                        }
                    }
                }
                "minLength" => {
                    if let (Value::Number(min), Value::String(s)) = (kw, instance) {
                        let len = s.chars().count();
                        if (len as f64) < *min {
                            self.push(errors, path, "minLength", format!("string length {len} is less than minLength {min}"));
                        }
                    }
                }
                "maxLength" => {
                    if let (Value::Number(max), Value::String(s)) = (kw, instance) {
                        let len = s.chars().count();
                        if (len as f64) > *max {
                            self.push(errors, path, "maxLength", format!("string length {len} is greater than maxLength {max}"));
                        }
                    }
                }
                "minimum" => {
                    if let (Value::Number(min), Value::Number(n)) = (kw, instance) {
                        if n < min {
                            self.push(errors, path, "minimum", format!("number {n} is less than minimum {min}"));
                        }
                    }
                }
                "maximum" => {
                    if let (Value::Number(max), Value::Number(n)) = (kw, instance) {
                        if n > max {
                            self.push(errors, path, "maximum", format!("number {n} is greater than maximum {max}"));
                        }
                    }
                }
                "exclusiveMinimum" => {
                    if let (Value::Number(min), Value::Number(n)) = (kw, instance) {
                        if n <= min {
                            self.push(errors, path, "exclusiveMinimum", format!("number {n} is not greater than exclusiveMinimum {min}"));
                        }
                    }
                }
                "exclusiveMaximum" => {
                    if let (Value::Number(max), Value::Number(n)) = (kw, instance) {
                        if n >= max {
                            self.push(errors, path, "exclusiveMaximum", format!("number {n} is not less than exclusiveMaximum {max}"));
                        }
                    }
                }
                "allOf" => {
                    if let Value::Array(subs) = kw {
                        for sub in subs {
                            if errors.len() >= MAX_ERRORS {
                                break;
                            }
                            self.check(sub, instance, path, "allOf", errors);
                        }
                    }
                }
                "anyOf" => {
                    if let Value::Array(subs) = kw {
                        let mut matched = false;
                        let mut unknown = false;
                        for sub in subs {
                            let hits = self.hits.get();
                            let mut trial = Vec::new();
                            self.check(sub, instance, path, "anyOf", &mut trial);
                            if self.hits.get() != hits {
                                // A limit tripped inside the branch, so its
                                // verdict is unknown and it cannot count as
                                // a match.
                                unknown = true;
                            } else if trial.is_empty() {
                                matched = true;
                                break;
                            }
                        }
                        if !matched {
                            if unknown {
                                self.push(errors, path, "anyOf", "limit reached; no anyOf schema is known to match");
                            } else {
                                self.push(errors, path, "anyOf", "no anyOf schema matched");
                            }
                        }
                    }
                }
                "oneOf" => {
                    if let Value::Array(subs) = kw {
                        let mut matched = 0;
                        let mut unknown = false;
                        for sub in subs {
                            let hits = self.hits.get();
                            let mut trial = Vec::new();
                            self.check(sub, instance, path, "oneOf", &mut trial);
                            if self.hits.get() != hits {
                                unknown = true;
                            } else if trial.is_empty() {
                                matched += 1;
                            }
                        }
                        if unknown {
                            self.push(errors, path, "oneOf", "limit reached; cannot count the matching schemas");
                        } else if matched == 0 {
                            self.push(errors, path, "oneOf", "no oneOf schema matched");
                        } else if matched > 1 {
                            self.push(errors, path, "oneOf", "more than one oneOf schema matched");
                        }
                    }
                }
                "not" => {
                    let hits = self.hits.get();
                    let mut trial = Vec::new();
                    self.check(kw, instance, path, "not", &mut trial);
                    if self.hits.get() != hits {
                        // A limit tripped inside, so whether the instance
                        // matches the negated schema is unknown: fail closed.
                        self.push(errors, path, "not", "limit reached while checking the negated schema");
                    } else if trial.is_empty() {
                        self.push(errors, path, "not", "value matches the negated schema");
                    }
                }
                "$ref" => {
                    if let Value::String(r) = kw {
                        let root = self.root;
                        match resolve_ref(root, r) {
                            Some(target) => {
                                let before = self.refs.get();
                                let hops = if std::ptr::eq(before.0, instance) { before.1 } else { 0 };
                                if hops >= MAX_REF_DEPTH {
                                    self.limit(errors, path, "$ref", "ref recursion limit reached");
                                } else {
                                    self.refs.set((instance, hops + 1));
                                    self.check(target, instance, path, "$ref", errors);
                                    self.refs.set(before);
                                }
                            }
                            // `read` refuses an unresolvable `$ref`.
                            None => self.push(errors, path, "$ref", "unresolved $ref"),
                        }
                    }
                }
                // Annotations and `$defs` constrain nothing; any other key was
                // refused when the schema was read.
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests;
