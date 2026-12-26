// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The JSON of the OpenTelemetry protocol. Pure. A 64-bit number is text in it, a trace id is hex, and an enum is its
//! number.
//!
//! What it reads is a line of `log`: a record is `time`, `level`, `msg` and the fields; the line that `log::Requests`
//! writes for a request is also a span, which ends at the time of the line.

use json::Value;
use metrics::snapshot::{Family, Reading};
use std::time::{SystemTime, UNIX_EPOCH};

/// `AGGREGATION_TEMPORALITY_CUMULATIVE`: values count from the start of the app.
const CUMULATIVE: f64 = 2.0;
/// `SPAN_KIND_SERVER`.
const SERVER: f64 = 2.0;
/// `STATUS_CODE_ERROR`.
const FAILED: f64 = 2.0;

fn text(s: &str) -> Value {
    Value::String(s.to_string())
}

fn object<const N: usize>(entries: [(&str, Value); N]) -> Value {
    Value::Object(entries.into_iter().map(|(key, value)| (key.to_string(), value)).collect())
}

fn attribute(key: &str, value: Value) -> Value {
    object([("key", text(key)), ("value", value)])
}

fn string(key: &str, value: &str) -> Value {
    attribute(key, object([("stringValue", text(value))]))
}

/// A number with a fraction; JSON has no other form for these three.
fn double(n: f64) -> Value {
    if n.is_nan() {
        text("NaN")
    } else if n.is_infinite() {
        text(if n > 0.0 { "Infinity" } else { "-Infinity" })
    } else {
        Value::Number(n)
    }
}

/// `{resourceLogs: [{resource, scopeLogs: [{scope, logRecords: items}]}]}`, and the same for the other two.
fn envelope(names: [&str; 3], service: &str, items: Vec<Value>) -> Value {
    let [outer, inner, list] = names;
    let resource = object([("attributes", Value::Array(vec![string("service.name", service)]))]);
    let scope = object([("scope", object([("name", text("rattle"))])), (list, Value::Array(items))]);
    object([(outer, Value::Array(vec![object([("resource", resource), (inner, Value::Array(vec![scope]))])]))])
}

pub(crate) fn logs(service: &str, records: Vec<Value>) -> Value {
    envelope(["resourceLogs", "scopeLogs", "logRecords"], service, records)
}

pub(crate) fn traces(service: &str, spans: Vec<Value>) -> Value {
    envelope(["resourceSpans", "scopeSpans", "spans"], service, spans)
}

/// The time of a line in nanoseconds from 1970; none if it is before that.
fn time_of(line: &Value) -> Option<u64> {
    let time = datetime::DateTime::parse_rfc3339(line.get("time")?.as_str()?)?;
    u64::try_from(time.unix()).ok()?.checked_mul(1_000_000_000)?.checked_add(time.nanos().into())
}

/// The field, if it is an id of `digits` hex digits.
fn id<'a>(line: &'a Value, key: &str, digits: usize) -> Option<&'a str> {
    line.get(key)?.as_str().filter(|id| id.len() == digits && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The log record of a line.
pub(crate) fn record(line: &Value) -> Option<Value> {
    let Value::Object(fields) = line else { return None };
    let level = line.get("level")?.as_str()?;
    let severity = match level {
        "debug" => 5.0,
        "info" => 9.0,
        "warn" => 13.0,
        "error" => 17.0,
        _ => return None,
    };
    let (trace, span) = (id(line, "trace_id", 32), id(line, "span_id", 16));
    let own = |key: &str| {
        matches!(key, "time" | "level" | "msg") || (key == "trace_id" && trace.is_some()) || (key == "span_id" && span.is_some())
    };
    let attributes = fields.iter().filter(|(key, _)| !own(key)).map(|(key, value)| match value {
        Value::String(s) => string(key, s),
        Value::Bool(b) => attribute(key, object([("boolValue", Value::Bool(*b))])),
        // Always a double: a field that is whole now and then would else change its type.
        Value::Number(n) => attribute(key, object([("doubleValue", double(*n))])),
        other => string(key, &json::encode(other)),
    });
    let mut entries = vec![
        ("timeUnixNano", text(&time_of(line)?.to_string())),
        ("severityNumber", Value::Number(severity)),
        ("severityText", text(level)),
        ("body", object([("stringValue", text(line.get("msg")?.as_str()?))])),
        ("attributes", Value::Array(attributes.collect())),
    ];
    entries.extend(trace.map(|id| ("traceId", text(id))));
    entries.extend(span.map(|id| ("spanId", text(id))));
    Some(Value::Object(entries.into_iter().map(|(key, value)| (key.to_string(), value)).collect()))
}

/// The span of a line that `log::Requests` wrote; none for any other line.
pub(crate) fn span(line: &Value) -> Option<Value> {
    if line.get("msg")?.as_str()? != "request" {
        return None;
    }
    let (method, route) = (line.get("method")?.as_str()?, line.get("route")?.as_str()?);
    let (status, duration) = (line.get("status")?.as_f64()?, line.get("duration_ms")?.as_f64()?);
    let end = time_of(line)?;
    let start = end.saturating_sub((duration * 1e6) as u64);
    let code = attribute("http.response.status_code", object([("intValue", text(&status.to_string()))]));
    let attributes = vec![string("http.request.method", method), string("http.route", route), code];
    Some(object([
        ("traceId", text(id(line, "trace_id", 32)?)),
        ("spanId", text(id(line, "span_id", 16)?)),
        ("parentSpanId", text(id(line, "parent_id", 16).unwrap_or(""))),
        ("name", text(&format!("{method} {route}"))),
        ("kind", Value::Number(SERVER)),
        ("startTimeUnixNano", text(&start.to_string())),
        ("endTimeUnixNano", text(&end.to_string())),
        ("attributes", Value::Array(attributes)),
        ("status", if status >= 500.0 { object([("code", Value::Number(FAILED))]) } else { object([]) }),
    ]))
}

fn nanos(time: SystemTime) -> Value {
    text(&time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()).to_string())
}

/// How many points there are, and the message.
pub(crate) fn metrics(service: &str, families: &[Family], started: SystemTime, now: SystemTime) -> (usize, Value) {
    let mut points = 0;
    let all = families.iter().filter_map(|family| {
        points += family.series.len();
        metric(family, started, now)
    });
    let all = all.collect();
    (points, envelope(["resourceMetrics", "scopeMetrics", "metrics"], service, all))
}

/// None for a metric with no series yet.
fn metric(family: &Family, started: SystemTime, now: SystemTime) -> Option<Value> {
    let point = |labels: &[(String, String)], reading: &Reading| {
        let labels = labels.iter().map(|(name, value)| string(name, value)).collect();
        let mut entries = vec![("attributes", Value::Array(labels)), ("startTimeUnixNano", nanos(started)), ("timeUnixNano", nanos(now))];
        match reading {
            // The protocol has a signed number here.
            Reading::Counter(n) => entries.push(("asInt", text(&(*n).min(i64::MAX as u64).to_string()))),
            Reading::Gauge(x) => entries.push(("asDouble", double(*x))),
            Reading::Histogram { bounds, counts, sum } => entries.extend([
                ("count", text(&counts.iter().fold(0u64, |all, n| all.saturating_add(*n)).to_string())),
                ("sum", double(*sum)),
                ("bucketCounts", Value::Array(counts.iter().map(|n| text(&n.to_string())).collect())),
                ("explicitBounds", Value::Array(bounds.iter().map(|b| Value::Number(*b)).collect())),
            ]),
        }
        Value::Object(entries.into_iter().map(|(key, value)| (key.to_string(), value)).collect())
    };
    let points = Value::Array(family.series.iter().map(|series| point(&series.labels, &series.reading)).collect());
    let total = ("aggregationTemporality", Value::Number(CUMULATIVE));
    let data = match family.series.first()?.reading {
        Reading::Counter(_) => ("sum", object([total, ("isMonotonic", Value::Bool(true)), ("dataPoints", points)])),
        Reading::Gauge(_) => ("gauge", object([("dataPoints", points)])),
        Reading::Histogram { .. } => ("histogram", object([total, ("dataPoints", points)])),
    };
    Some(object([("name", text(&family.name)), ("description", text(&family.help)), data]))
}
