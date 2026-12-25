// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The properties the module docs claim, with a collector on this machine that keeps what it receives.

use crate::queue::BATCH;
use crate::send::{judge, Sent};
use crate::{otlp, Error, Exporter, Settings, MAX_LINE, MAX_LINES, MAX_QUEUE};
use client::Response;
use http::request::{parse, Parsed};
use json::Value;
use log::{field, Level, Logger, Requests, Routed, Secret, Sink};
use metrics::Registry;
use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const LONG: Duration = Duration::from_secs(60);
const TRACE: &str = "0af7651916cd43dd8448eb211c80319c";

/// One request that the collector received.
struct Got {
    path: String,
    head: String,
    body: Value,
}

/// A collector that takes metrics, and gives these answers to the rest in turn, and then the last one for good.
fn collector(answers: &'static [(u16, &'static str)]) -> (String, Receiver<Got>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (address, (send, got)) = (format!("http://{}", listener.local_addr().unwrap()), channel());
    std::thread::spawn(move || {
        let mut turn = 0;
        loop {
            let (mut stream, _) = listener.accept().unwrap();
            let (mut head, mut byte) = (Vec::new(), [0]);
            while !head.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                head.push(byte[0]);
            }
            let head = String::from_utf8(head).unwrap();
            let length = head.lines().find_map(|line| line.to_lowercase().strip_prefix("content-length:")?.trim().parse().ok());
            let mut body = vec![0; length.unwrap()];
            stream.read_exact(&mut body).unwrap();
            let path = head.split(' ').nth(1).unwrap().to_string();
            let mut reply = (200, "");
            if path != "/v1/metrics" {
                reply = answers[turn.min(answers.len() - 1)];
                turn += 1;
            }
            let (status, answer) = reply;
            let body = json::decode(std::str::from_utf8(&body).unwrap()).unwrap();
            // Before the answer, so that a test that waits for the exporter finds it.
            if send.send(Got { path, head, body }).is_err() {
                break;
            }
            write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n{answer}", answer.len()).unwrap();
        }
    });
    (address, got)
}

/// Sends nothing by itself in the time of a test.
fn settings(address: &str) -> Settings {
    Settings { interval: LONG, retry: Duration::from_millis(1), ..Settings::new(address, "shop") }
}

/// What was dropped: logs, traces, metrics.
fn dropped(registry: &Registry) -> [u64; 3] {
    let text = registry.render();
    ["logs", "traces", "metrics"].map(|kind| {
        let name = format!("telemetry_dropped_total{{kind=\"{kind}\"}} ");
        text.lines().find_map(|line| line.strip_prefix(&name)).unwrap().parse().unwrap()
    })
}

/// A place for the log that the test can read.
#[derive(Clone, Default)]
struct Shelf(Arc<Mutex<Vec<u8>>>);

impl Write for Shelf {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn line(text: &str) -> Value {
    json::decode(text).unwrap()
}

/// The value at a JSON pointer, as JSON text.
fn at(value: &Value, pointer: &str) -> String {
    json::encode(json::pointer::resolve(value, pointer).unwrap_or(&Value::Null))
}

#[test]
fn a_collector_receives_logs_spans_and_metrics() {
    let (address, got) = collector(&[(200, "{}")]);
    let (registry, shelf) = (Registry::new(), Shelf::default());
    registry.counter("orders_total", "Orders.").unwrap().add(3);
    let sign = Arc::new(|url: &str, body: &[u8]| vec![("X-Key".to_string(), format!("{}-{}", url.len(), body.len()))]);
    let exporter = Exporter::start(Settings { sign, ..settings(&address) }, &registry).unwrap();
    let logger = Logger::new(Sink::new(exporter.copy(shelf.clone())), Level::Info);
    let requests = Requests::new(logger.clone(), |bytes: &mut [u8]| bytes.fill(7));
    let handler = Box::new(|_: &server::Call, ctx: &log::Ctx| {
        ctx.logger.log(Level::Warn, "low stock", || vec![field("left", 2), field("token", Secret("EXAMPLE-TOKEN"))]);
        http::response::Response::text(503, "no")
    }) as Routed;
    let head = format!("GET /items/5 HTTP/1.1\r\nHost: a\r\ntraceparent: 00-{TRACE}-00f067aa0ba902b7-01\r\n\r\n");
    let Ok(Parsed::Done(request, _)) = parse(head.as_bytes()) else { panic!("parses") };
    requests.wrap("/items/:id", handler)(&server::Call { request: &request, params: Vec::new(), body: &[], peer: None });
    assert!(exporter.shutdown(LONG));

    let all: Vec<Got> = got.try_iter().collect();
    assert_eq!(all.iter().map(|got| got.path.as_str()).collect::<Vec<_>>(), ["/v1/logs", "/v1/traces", "/v1/metrics"]);
    for got in &all {
        assert!(got.head.to_lowercase().contains("content-type: application/json\r\n"), "{}", got.head);
        let key = format!("x-key: {}-{}\r\n", address.len() + got.path.len(), json::encode(&got.body).len());
        assert!(got.head.to_lowercase().contains(&key), "{}", got.head);
    }
    let service = r#"[{"key":"service.name","value":{"stringValue":"shop"}}]"#;
    let record = "/resourceLogs/0/scopeLogs/0/logRecords/0";
    assert_eq!(at(&all[0].body, "/resourceLogs/0/resource/attributes"), service);
    assert_eq!(at(&all[0].body, &format!("{record}/body/stringValue")), r#""low stock""#);
    assert_eq!(at(&all[0].body, &format!("{record}/traceId")), format!("\"{TRACE}\""));
    assert!(!json::encode(&all[0].body).contains("EXAMPLE-TOKEN"));
    let span = "/resourceSpans/0/scopeSpans/0/spans/0";
    assert_eq!(at(&all[1].body, &format!("{span}/name")), r#""GET /items/:id""#);
    assert_eq!(at(&all[1].body, &format!("{span}/parentSpanId")), r#""00f067aa0ba902b7""#);
    assert_eq!(at(&all[1].body, "/resourceSpans/0/scopeSpans/0/spans/1"), "null");
    let metrics = at(&all[2].body, "/resourceMetrics/0/scopeMetrics/0/metrics");
    assert!(metrics.contains(r#""name":"orders_total""#) && metrics.contains(r#""asInt":"3""#), "{metrics}");
    assert_eq!(dropped(&registry), [0, 0, 0]);
    // The log also went to where it went before.
    let kept = String::from_utf8(shelf.0.lock().unwrap().clone()).unwrap();
    assert_eq!(kept.lines().map(|l| line(l).get("msg").unwrap().as_str().unwrap().to_string()).collect::<Vec<_>>(), ["low stock", "request"]);
}

#[test]
fn a_collector_that_hangs_does_not_slow_the_app() {
    // It takes connections and never answers.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (registry, shelf) = (Registry::new(), Shelf::default());
    let exporter = Exporter::start(settings(&format!("http://{}", listener.local_addr().unwrap())), &registry).unwrap();
    let logger = Logger::new(Sink::new(exporter.copy(shelf.clone())), Level::Info);
    let (start, lines) = (Instant::now(), MAX_LINES + 2 * BATCH);
    for _ in 0..lines {
        logger.log(Level::Info, "still here", Vec::new);
    }
    // One request waits ten seconds for its answer.
    assert!(start.elapsed() < Duration::from_secs(8), "{:?}", start.elapsed());
    assert_eq!(shelf.0.lock().unwrap().iter().filter(|b| **b == b'\n').count(), lines);
    // The queue is full, and at most one batch is on its way.
    let lost = dropped(&registry)[0] as usize;
    assert!((BATCH..=2 * BATCH).contains(&lost), "{lost}");
    assert!(!exporter.shutdown(Duration::from_millis(10)));
}

#[test]
fn what_never_arrives_is_counted() {
    // It closes each connection without an answer.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || listener.incoming().for_each(drop));
    let registry = Registry::new();
    let exporter = Exporter::start(settings(&address), &registry).unwrap();
    let logger = Logger::new(Sink::new(exporter.copy(io::sink())), Level::Info);
    let ids = vec![field("trace_id", TRACE), field("span_id", "00f067aa0ba902b7")];
    let request = vec![field("method", "GET"), field("route", "/"), field("status", 200), field("duration_ms", 1.5)];
    logger.with(ids).log(Level::Info, "request", || request);
    logger.log(Level::Info, "two", Vec::new);
    assert!(exporter.shutdown(LONG));
    // The three series of the counter itself, and that of the registry's own metric.
    assert_eq!(dropped(&registry), [2, 1, 4]);
    // After the end nobody sends.
    logger.log(Level::Info, "late", Vec::new);
    assert_eq!(dropped(&registry)[0], 3);
}

/// Sends one line to a collector with these answers and waits for that many requests. How many came, and what was
/// dropped.
fn tries(answers: &'static [(u16, &'static str)], wanted: usize) -> (usize, [u64; 3]) {
    let (address, got) = collector(answers);
    let registry = Registry::new();
    let exporter = Exporter::start(Settings { interval: Duration::from_millis(1), ..settings(&address) }, &registry).unwrap();
    Sink::new(exporter.copy(io::sink())).write_line(r#"{"time":"2026-12-23T09:30:00.125Z","level":"info","msg":"a"}"#);
    let is_log = |got: &Got| got.path == "/v1/logs";
    let logs = got.iter().filter(is_log).take(wanted).count();
    // The end would cut a next try short.
    let start = Instant::now();
    while answers[answers.len() - 1].0 != 200 && dropped(&registry)[0] == 0 && start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(exporter.shutdown(LONG));
    (logs + got.try_iter().filter(is_log).count(), dropped(&registry))
}

#[test]
fn a_passing_problem_is_tried_again_but_not_for_ever() {
    const BUSY: (u16, &str) = (503, "");
    assert_eq!(tries(&[BUSY, BUSY, (200, "")], 3), (3, [0, 0, 0]));
    assert_eq!(tries(&[BUSY], 5), (5, [1, 0, 0]));
}

#[test]
fn shutdown_during_a_retry_wait_sends_nothing_more() {
    const BUSY: (u16, &str) = (503, "");
    let (address, got) = collector(&[BUSY]);
    let registry = Registry::new();
    let exporter = Exporter::start(Settings {
        interval: Duration::from_millis(1),
        retry: Duration::from_secs(60),
        ..settings(&address)
    }, &registry).unwrap();
    Sink::new(exporter.copy(io::sink())).write_line(r#"{"time":"2026-12-23T09:30:00.125Z","level":"info","msg":"a"}"#);
    // The metrics may be sent first.
    while got.recv_timeout(Duration::from_secs(10)).unwrap().path != "/v1/logs" {}
    // The worker has the 503 and is waiting its retry of a minute, which no slow machine reaches.
    std::thread::sleep(Duration::from_millis(250));
    let _ = exporter.shutdown(Duration::from_millis(200));
    std::thread::sleep(Duration::from_millis(100));
    let more = got.try_iter().filter(|got| got.path == "/v1/logs").count();
    assert_eq!(more, 0, "shutdown sent another request while a retry waited");
}

#[test]
fn a_line_that_is_no_log_line_is_counted() {
    let ((address, _got), registry) = (collector(&[(200, "")]), Registry::new());
    let exporter = Exporter::start(settings(&address), &registry).unwrap();
    exporter.copy(io::sink()).write_all(b"{}\nnot json\n\xff\n").unwrap();
    assert!(exporter.shutdown(LONG));
    assert_eq!(dropped(&registry), [3, 0, 0]);
}

#[test]
fn a_refusal_is_not_tried_again() {
    assert_eq!(tries(&[(400, "")], 1), (1, [1, 0, 0]));
}

#[test]
fn an_answer_is_judged_as_the_protocol_says() {
    let answer = |status, headers: &[(&str, &str)], body: &str| {
        let headers = headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect();
        judge(&Response { status, headers, body: body.as_bytes().to_vec() })
    };
    for status in [408, 429, 502, 503, 504] {
        assert_eq!(answer(status, &[], ""), Sent::Later(None), "{status}");
    }
    assert_eq!(answer(429, &[("retry-after", "7")], ""), Sent::Later(Some(Duration::from_secs(7))));
    for status in [301, 400, 401, 404, 413, 500, 501] {
        assert_eq!(answer(status, &[], ""), Sent::Never, "{status}");
    }
    for (body, refused) in [
        ("", 0),
        ("{}", 0),
        (r#"{"partialSuccess":{"errorMessage":"old field"}}"#, 0),
        (r#"{"partialSuccess":{"rejectedLogRecords":"3"}}"#, 3),
        (r#"{"partialSuccess":{"rejectedSpans":2}}"#, 2),
        (r#"{"partialSuccess":{"rejectedDataPoints":"1"}}"#, 1),
    ] {
        assert_eq!(answer(200, &[], body), Sent::Taken(refused), "{body}");
    }
}

#[test]
fn what_the_service_refuses_is_counted_and_never_more_than_was_sent() {
    assert_eq!(tries(&[(200, r#"{"partialSuccess":{"rejectedLogRecords":"900"}}"#)], 1), (1, [1, 0, 0]));
}

#[test]
fn a_line_becomes_a_record() {
    let full = line(&format!(
        r#"{{"time":"2026-12-23T09:30:00.125Z","level":"error","msg":"a \"b\"","n":2,"ok":true,"s":"x","none":null,"trace_id":"{TRACE}","span_id":"abc"}}"#
    ));
    let expected = format!(
        r#"{{"timeUnixNano":"1798018200125000000","severityNumber":17,"severityText":"error","body":{{"stringValue":"a \"b\""}},"attributes":[{{"key":"n","value":{{"doubleValue":2}}}},{{"key":"ok","value":{{"boolValue":true}}}},{{"key":"s","value":{{"stringValue":"x"}}}},{{"key":"none","value":{{"stringValue":"null"}}}},{{"key":"span_id","value":{{"stringValue":"abc"}}}}],"traceId":"{TRACE}"}}"#
    );
    assert_eq!(json::encode(&otlp::record(&full).unwrap()), expected);
    for (level, number) in [("debug", "5"), ("info", "9"), ("warn", "13")] {
        let record = otlp::record(&line(&format!(r#"{{"time":"2026-12-23T09:30:00Z","level":"{level}","msg":""}}"#))).unwrap();
        assert_eq!(at(&record, "/severityNumber"), number);
    }
    for other in [r#"[]"#, r#"{"level":"info","msg":"no time"}"#, r#"{"time":"2026-12-23T09:30:00Z","level":"loud","msg":""}"#] {
        assert_eq!(otlp::record(&line(other)), None, "{other}");
    }
}

#[test]
fn the_line_of_a_request_becomes_a_span() {
    let with = |status: u16, parent: &str| {
        line(&format!(
            r#"{{"time":"2026-12-23T09:30:00.125Z","level":"info","msg":"request","trace_id":"{TRACE}","span_id":"00f067aa0ba902b7","method":"GET","route":"/a/:id","status":{status},"duration_ms":25.5{parent}}}"#
        ))
    };
    let span = otlp::span(&with(200, "")).unwrap();
    let expected = format!(
        r#"{{"traceId":"{TRACE}","spanId":"00f067aa0ba902b7","parentSpanId":"","name":"GET /a/:id","kind":2,"startTimeUnixNano":"1798018200099500000","endTimeUnixNano":"1798018200125000000","attributes":[{{"key":"http.request.method","value":{{"stringValue":"GET"}}}},{{"key":"http.route","value":{{"stringValue":"/a/:id"}}}},{{"key":"http.response.status_code","value":{{"intValue":"200"}}}}],"status":{{}}}}"#
    );
    assert_eq!(json::encode(&span), expected);
    let failed = otlp::span(&with(500, r#","parent_id":"b7ad6b7169203331""#)).unwrap();
    assert_eq!((at(&failed, "/status/code"), at(&failed, "/parentSpanId")), ("2".to_string(), r#""b7ad6b7169203331""#.to_string()));
    let Value::Object(mut fields) = with(200, "") else { unreachable!() };
    *fields.value_mut(2).expect("three fields") = Value::String("lookup".to_string());
    assert_eq!(otlp::span(&Value::Object(fields)), None);
}

#[test]
fn each_kind_of_metric_has_its_form() {
    let registry = Registry::new();
    registry.counter_vec("c", "Count.", &["l"]).unwrap().with(&["v"]).unwrap().add(u64::MAX);
    let gauge = registry.gauge_vec("g", "Gauge.", &["l"]).unwrap();
    for (label, value) in [("a", 1.5), ("b", f64::NAN), ("c", f64::INFINITY), ("d", f64::NEG_INFINITY)] {
        gauge.with(&[label]).unwrap().set(value);
    }
    registry.gauge_vec("empty", "No series.", &["l"]).unwrap();
    let histogram = registry.histogram("h", "Histogram.", &[1.0, 2.5]).unwrap();
    [0.5, 1.0, 2.0, 9.0].iter().for_each(|x| histogram.observe(*x));
    let (started, now) = (UNIX_EPOCH + Duration::from_secs(1), UNIX_EPOCH + Duration::new(2, 5));
    let families: Vec<_> = registry.snapshot().into_iter().filter(|family| family.name.len() < 6).collect();
    let (points, message) = otlp::metrics("shop", &families, started, now);
    assert_eq!(points, 6);
    let times = r#""startTimeUnixNano":"1000000000","timeUnixNano":"2000000005""#;
    let label = |v: &str| format!(r#""attributes":[{{"key":"l","value":{{"stringValue":"{v}"}}}}]"#);
    let gauges = [("a", "1.5"), ("b", r#""NaN""#), ("c", r#""Infinity""#), ("d", r#""-Infinity""#)];
    let gauges = gauges.map(|(l, x)| format!(r#"{{{},{times},"asDouble":{x}}}"#, label(l))).join(",");
    let expected = [
        format!(r#"{{"name":"c","description":"Count.","sum":{{"aggregationTemporality":2,"isMonotonic":true,"dataPoints":[{{{},{times},"asInt":"9223372036854775807"}}]}}}}"#, label("v")),
        format!(r#"{{"name":"g","description":"Gauge.","gauge":{{"dataPoints":[{gauges}]}}}}"#),
        format!(r#"{{"name":"h","description":"Histogram.","histogram":{{"aggregationTemporality":2,"dataPoints":[{{"attributes":[],{times},"count":"4","sum":12.5,"bucketCounts":["2","1","1"],"explicitBounds":[1,2.5]}}]}}}}"#),
    ];
    assert_eq!(at(&message, "/resourceMetrics/0/scopeMetrics/0/metrics"), format!("[{}]", expected.join(",")));
}

#[test]
fn the_queue_has_limits() {
    let queue = crate::queue::Queue::new();
    assert!(!queue.push(&"x".repeat(MAX_LINE + 1)));
    let long = "x".repeat(MAX_LINE);
    assert_eq!((0..MAX_QUEUE / MAX_LINE + 1).filter(|_| queue.push(&long)).count(), MAX_QUEUE / MAX_LINE);
    // A request is about a megabyte at most, and what is taken makes room.
    assert_eq!(queue.take().len(), 1024 * 1024 / MAX_LINE);
    assert!(queue.push(&long));
    let queue = crate::queue::Queue::new();
    assert_eq!((0..MAX_LINES + 1).filter(|_| queue.push("x")).count(), MAX_LINES);
    assert_eq!(queue.take().len(), BATCH);
}

#[test]
fn a_full_batch_does_not_wait_for_the_interval() {
    let (address, got) = collector(&[(200, "")]);
    let exporter = Exporter::start(settings(&address), &Registry::new()).unwrap();
    let logger = Logger::new(Sink::new(exporter.copy(io::sink())), Level::Info);
    for _ in 0..BATCH {
        logger.log(Level::Info, "a", Vec::new);
    }
    let first = got.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_ne!(at(&first.body, &format!("/resourceLogs/0/scopeLogs/0/logRecords/{}", BATCH - 1)), "null");
}

#[test]
fn a_sign_function_that_panics_ends_only_the_exporter() {
    let registry = Registry::new();
    let sign = Arc::new(|_: &str, _: &[u8]| -> Vec<(String, String)> { panic!("no token") });
    let exporter = Exporter::start(Settings { sign, interval: Duration::from_millis(1), ..settings("http://127.0.0.1:1") }, &registry).unwrap();
    let sink = Sink::new(exporter.copy(io::sink()));
    let start = Instant::now();
    while dropped(&registry)[0] == 0 && start.elapsed() < LONG {
        sink.write_line("x");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(exporter.shutdown(LONG) && sink.lost() == 0);
}

#[test]
fn only_https_leaves_this_machine() {
    let start = |address: &str, roots| Exporter::start(Settings { roots, ..settings(address) }, &Registry::new()).map(|_| ());
    let roots = || Some(Arc::new(client::Roots::new()));
    for address in ["http://127.0.0.1:1", "http://localhost:1", "http://[::1]:1/otlp", "https://a.example/otlp/"] {
        assert_eq!(start(address, roots()), Ok(()), "{address}");
    }
    for address in ["http://a.example", "http://10.0.0.1:4318", "http://localhost.example", "a.example", "http://localhost:1/?a=b"] {
        assert!(matches!(start(address, roots()), Err(Error::BadAddress(_))), "{address}");
    }
    assert_eq!(start("https://a.example", None), Err(Error::BadAddress("https needs the certificates to trust")));
    // The same registry twice: the counter would be ambiguous.
    let registry = Registry::new();
    let first = Exporter::start(settings("http://127.0.0.1:1"), &registry);
    assert!(first.is_ok() && matches!(Exporter::start(settings("http://127.0.0.1:1"), &registry), Err(Error::Metric(_))));
}

#[test]
fn a_time_before_1970_is_no_record() {
    assert!(otlp::record(&line(r#"{"time":"1969-12-31T23:59:59Z","level":"info","msg":""}"#)).is_none());
    assert_eq!(otlp::metrics("a", &[], UNIX_EPOCH, SystemTime::now()).0, 0);
}

#[test]
fn no_part_of_the_code_can_panic_by_construction() {
    // A program built with Rattle aborts on a panic, also on one of the exporter's thread.
    for (file, source) in [
        ("lib.rs", include_str!("lib.rs")),
        ("otlp.rs", include_str!("otlp.rs")),
        ("queue.rs", include_str!("queue.rs")),
        ("send.rs", include_str!("send.rs")),
    ] {
        let found = no_panic::sites(source);
        assert!(found.is_empty(), "{file} can panic here: {found:?}");
    }
}
