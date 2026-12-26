//! The properties the crate doc claims: the registry and its text, many
//! threads, health, the wrapper, and the whole of it over a real socket.

use crate::expose::CONTENT_TYPE;
use crate::{Error, Health, Instrument, Registry, MAX_LABEL_VALUE};
use http::request::{parse, Parsed};
use http::response::Response;
use http::router::Router;
use server::{serve, Call, Handler};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const HELP: &str = "A help text.";

/// One request over a fresh connection: status, head and body.
fn get(address: SocketAddr, path: &str) -> (u16, String, String) {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(stream, "GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head[9..12].parse().unwrap(), head.to_string(), body.to_string())
}

fn start(router: Router<Handler>) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || serve(listener, router));
    address
}

#[test]
fn names_and_labels_the_format_forbids_cannot_be_registered() {
    let r = Registry::new();
    for name in ["", "1a", "a-b", "a b", "ä", "a.b"] {
        assert_eq!(r.counter(name, HELP).unwrap_err(), Error::BadName(name.to_string()), "{name:?}");
    }
    for name in ["a:b", "_x", "X9"] {
        r.gauge(name, HELP).unwrap();
    }
    for label in ["", "1", "a-b", "a:b", "__x", "ä"] {
        let e = r.counter_vec("c_total", HELP, &[label]).err();
        assert_eq!(e, Some(Error::BadLabel(label.to_string())), "{label:?}");
    }
    assert!(r.counter_vec("d_total", HELP, &["a", "a"]).is_err(), "twice");
    // `le` belongs to histograms, so it is refused only there.
    assert_eq!(r.histogram_vec("h", HELP, &["le"], &[1.0]).err(), Some(Error::BadLabel("le".into())));
    r.counter_vec("e_total", HELP, &["le"]).unwrap();
    assert_eq!(r.counter("f_total", "").unwrap_err(), Error::EmptyHelp("f_total".into()));
    for bounds in [vec![f64::NAN], vec![f64::INFINITY], vec![1.0, 1.0], vec![2.0, 1.0], vec![f64::NEG_INFINITY]] {
        assert!(matches!(r.histogram("g", HELP, &bounds), Err(Error::BadBuckets(_))), "{bounds:?}");
    }
    r.histogram("g", HELP, &[]).unwrap();
}

#[test]
fn a_name_taken_is_refused_when_made_also_as_a_histogram_sample_name() {
    let r = Registry::new();
    r.counter("a_total", HELP).unwrap();
    assert_eq!(r.counter("a_total", HELP).unwrap_err(), Error::Taken("a_total".into()));
    assert!(r.gauge("a_total", HELP).is_err(), "not even as another kind");
    r.histogram("h", HELP, &[1.0]).unwrap();
    for name in ["h", "h_bucket", "h_sum", "h_count"] {
        assert_eq!(r.counter(name, HELP).unwrap_err(), Error::Taken(name.into()));
    }
    r.counter("x_count", HELP).unwrap();
    assert_eq!(r.histogram("x", HELP, &[]).unwrap_err(), Error::Taken("x_count".into()));
    assert!(r.counter("metrics_refused_series_total", HELP).is_err(), "the registry's own");
    // A refused metric takes no name.
    assert!(r.histogram("z", HELP, &[2.0, 1.0]).is_err());
    r.counter("z", HELP).unwrap();
}

#[test]
fn labels_are_fixed_and_a_value_is_needed_for_each() {
    let r = Registry::new();
    let v = r.counter_vec("c_total", HELP, &["a", "b"]).unwrap();
    assert_eq!(v.with(&["1"]).unwrap_err(), Error::LabelCount { want: 2, got: 1 });
    assert_eq!(v.with(&["1", "2", "3"]).unwrap_err(), Error::LabelCount { want: 2, got: 3 });
    v.with(&["1", "2"]).unwrap().add(3);
    assert_eq!(v.with(&["1", "2"]).unwrap().get(), 3, "the same labels, the same counter");
    assert_eq!(v.with(&["2", "1"]).unwrap().get(), 0);
}

#[test]
fn a_counter_at_the_top_stays_there_and_never_wraps() {
    let r = Registry::new();
    let c = r.counter("c_total", HELP).unwrap();
    c.add(u64::MAX - 1);
    c.inc();
    assert_eq!(c.get(), u64::MAX);
    c.inc();
    c.add(1000);
    assert_eq!(c.get(), u64::MAX);
    assert!(r.render().contains("c_total 18446744073709551615\n"));
}

#[test]
fn gauges_go_up_and_down_and_take_any_float() {
    let r = Registry::new();
    let g = r.gauge_vec("g", HELP, &["k"]).unwrap();
    let a = g.with(&["a"]).unwrap();
    a.set(2.5);
    a.inc();
    a.inc();
    a.dec();
    a.add(-0.5);
    assert_eq!(a.get(), 3.0);
    g.with(&["nan"]).unwrap().set(f64::NAN);
    g.with(&["inf"]).unwrap().set(f64::INFINITY);
    g.with(&["ninf"]).unwrap().set(f64::NEG_INFINITY);
    g.with(&["small"]).unwrap().set(0.000_000_1);
    let text = r.render();
    for line in ["g{k=\"a\"} 3\n", "g{k=\"nan\"} NaN\n", "g{k=\"inf\"} +Inf\n", "g{k=\"ninf\"} -Inf\n", "g{k=\"small\"} 1e-7\n"] {
        assert!(text.contains(line), "{line}\n{text}");
    }
}

#[test]
fn a_histogram_counts_up_to_and_including_its_bound_and_its_buckets_add_up() {
    let r = Registry::new();
    let h = r.histogram("latency_seconds", HELP, &[1.0, 5.0]).unwrap();
    for x in [0.5, 1.0, 2.0, 5.0, 100.0, f64::NAN] {
        h.observe(x);
    }
    assert_eq!((h.count(), h.sum()), (5, 108.5), "a NaN is not observed");
    let text = r.render();
    for line in [
        "latency_seconds_bucket{le=\"1\"} 2\n",
        "latency_seconds_bucket{le=\"5\"} 4\n",
        "latency_seconds_bucket{le=\"+Inf\"} 5\n",
        "latency_seconds_sum 108.5\n",
        "latency_seconds_count 5\n",
    ] {
        assert!(text.contains(line), "{line}\n{text}");
    }
}

#[test]
fn the_text_is_exact_and_the_same_whatever_order_things_were_made_in() {
    let render = |reverse: bool| {
        let r = Registry::new();
        let mut makers: Vec<Box<dyn Fn()>> = vec![
            Box::new({
                let r = r.clone();
                move || {
                    let v = r.counter_vec("requests_total", "Requests.", &["code", "kind"]).unwrap();
                    v.with(&["500", "b"]).unwrap().add(2);
                    v.with(&["200", "z"]).unwrap().inc();
                    v.with(&["200", "a"]).unwrap().add(7);
                }
            }),
            Box::new({
                let r = r.clone();
                move || r.gauge("in_flight", "Open requests.").unwrap().set(2.5)
            }),
            Box::new({
                let r = r.clone();
                move || {
                    let h = r.histogram_vec("size_bytes", "Sizes.", &["path"], &[10.0, 100.0]).unwrap();
                    h.with(&["/b"]).unwrap().observe(50.0);
                    h.with(&["/a"]).unwrap().observe(5.0);
                }
            }),
        ];
        if reverse {
            makers.reverse();
        }
        makers.iter().for_each(|make| make());
        r.render()
    };
    let want = "\
# HELP in_flight Open requests.
# TYPE in_flight gauge
in_flight 2.5
# HELP metrics_refused_series_total Label combinations refused because a metric had too many series.
# TYPE metrics_refused_series_total counter
metrics_refused_series_total 0
# HELP requests_total Requests.
# TYPE requests_total counter
requests_total{code=\"200\",kind=\"a\"} 7
requests_total{code=\"200\",kind=\"z\"} 1
requests_total{code=\"500\",kind=\"b\"} 2
# HELP size_bytes Sizes.
# TYPE size_bytes histogram
size_bytes_bucket{path=\"/a\",le=\"10\"} 1
size_bytes_bucket{path=\"/a\",le=\"100\"} 1
size_bytes_bucket{path=\"/a\",le=\"+Inf\"} 1
size_bytes_sum{path=\"/a\"} 5
size_bytes_count{path=\"/a\"} 1
size_bytes_bucket{path=\"/b\",le=\"10\"} 0
size_bytes_bucket{path=\"/b\",le=\"100\"} 1
size_bytes_bucket{path=\"/b\",le=\"+Inf\"} 1
size_bytes_sum{path=\"/b\"} 50
size_bytes_count{path=\"/b\"} 1
";
    assert_eq!(render(false), want);
    assert_eq!(render(true), want);
}

#[test]
fn help_texts_and_label_values_are_escaped_as_the_format_says() {
    let r = Registry::new();
    let v = r.counter_vec("x_total", "back\\slash and\nline", &["v"]).unwrap();
    v.with(&["q\"uote \\ and\nline"]).unwrap().inc();
    let text = r.render();
    assert!(text.contains("# HELP x_total back\\\\slash and\\nline\n"), "{text}");
    assert!(text.contains("x_total{v=\"q\\\"uote \\\\ and\\nline\"} 1\n"), "{text}");
    // Every line is one line.
    assert!(text.lines().all(|l| l.starts_with('#') || l.starts_with("x_total") || l.starts_with("metrics_")));
}

#[test]
fn series_and_label_values_are_capped_and_the_refusals_are_counted() {
    let r = Registry::with_max_series(3);
    let v = r.counter_vec("c_total", HELP, &["path"]).unwrap();
    for p in ["/a", "/b", "/c"] {
        v.with(&[p]).unwrap().inc();
    }
    assert_eq!(v.with(&["/d"]).unwrap_err(), Error::TooManySeries("c_total".into()));
    assert_eq!(v.with(&["/a"]).unwrap().get(), 1, "what exists stays usable");
    assert_eq!(r.refused_series(), 1);
    let long = "x".repeat(MAX_LABEL_VALUE + 1);
    let w = r.counter_vec("w_total", HELP, &["path"]).unwrap();
    assert_eq!(w.with(&[&long]).unwrap_err(), Error::ValueTooLong("w_total".into()));
    w.with(&[&"x".repeat(MAX_LABEL_VALUE)]).unwrap();
    assert_eq!(r.refused_series(), 2);
    assert!(r.render().contains("metrics_refused_series_total 2\n"));
    assert!(!r.render().contains("/d"));
}

#[test]
fn many_threads_count_and_nothing_is_lost() {
    const THREADS: usize = 8;
    const EACH: u64 = 20_000;
    let r = Registry::new();
    let counter = r.counter("c_total", HELP).unwrap();
    let gauge = r.gauge("g", HELP).unwrap();
    let histogram = r.histogram("h", HELP, &[0.5, 2.0]).unwrap();
    let labelled = r.counter_vec("l_total", HELP, &["k"]).unwrap();
    let threads: Vec<_> = (0..THREADS)
        .map(|t| {
            let (counter, gauge, histogram, labelled) = (counter.clone(), gauge.clone(), histogram.clone(), labelled.clone());
            std::thread::spawn(move || {
                for i in 0..EACH {
                    counter.inc();
                    gauge.add(1.0);
                    histogram.observe(if i % 2 == 0 { 0.25 } else { 1.0 });
                    // The lookup too, from every thread, for four labels.
                    labelled.with(&[&(t % 4).to_string()]).unwrap().inc();
                }
            })
        })
        .collect();
    threads.into_iter().for_each(|t| t.join().unwrap());
    let total = THREADS as u64 * EACH;
    assert_eq!(counter.get(), total);
    assert_eq!(gauge.get(), total as f64);
    assert_eq!(histogram.count(), total);
    assert_eq!(histogram.sum(), total as f64 / 2.0 * 1.25);
    let text = r.render();
    assert!(text.contains(&format!("h_bucket{{le=\"0.5\"}} {}\n", total / 2)), "{text}");
    assert!(text.contains(&format!("h_bucket{{le=\"2\"}} {total}\n")), "{text}");
    for k in 0..4 {
        assert!(text.contains(&format!("l_total{{k=\"{k}\"}} {}\n", total / 4)), "{text}");
    }
}

#[test]
fn a_scrape_in_the_middle_of_updates_still_adds_up() {
    let r = Registry::new();
    let histogram = r.histogram("h", HELP, &[1.0, 2.0, 3.0]).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let workers: Vec<_> = (0..4)
        .map(|t| {
            let (histogram, stop) = (histogram.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut i = t;
                while !stop.load(Ordering::Relaxed) {
                    histogram.observe((i % 5) as f64);
                    i += 1;
                }
            })
        })
        .collect();
    for _ in 0..300 {
        let text = r.render();
        let cumulative: Vec<u64> = text.lines().filter(|l| l.starts_with("h_bucket")).map(|l| l.rsplit(' ').next().unwrap().parse().unwrap()).collect();
        let count: u64 = text.lines().find(|l| l.starts_with("h_count")).unwrap().rsplit(' ').next().unwrap().parse().unwrap();
        assert_eq!(cumulative.len(), 4);
        assert!(cumulative.windows(2).all(|w| w[0] <= w[1]), "{text}");
        assert_eq!(*cumulative.last().unwrap(), count, "{text}");
    }
    stop.store(true, Ordering::Relaxed);
    workers.into_iter().for_each(|w| w.join().unwrap());
}

#[test]
fn a_snapshot_has_the_values_of_each_bucket_alone() {
    use crate::snapshot::{Family, Reading, Series};
    let r = Registry::new();
    r.counter_vec("c_total", HELP, &["route"]).unwrap().with(&["/"]).unwrap().add(2);
    r.gauge("g", HELP).unwrap().set(-0.5);
    let h = r.histogram("h", HELP, &[1.0, 5.0]).unwrap();
    [0.5, 2.0, 3.0, 9.0].iter().for_each(|x| h.observe(*x));
    let of = |name: &str, labels, reading| Family { name: name.into(), help: HELP.into(), series: vec![Series { labels, reading }] };
    let expected = [
        of("c_total", vec![("route".to_string(), "/".to_string())], Reading::Counter(2)),
        of("g", Vec::new(), Reading::Gauge(-0.5)),
        of("h", Vec::new(), Reading::Histogram { bounds: vec![1.0, 5.0], counts: vec![1, 2, 1], sum: 14.5 }),
    ];
    let mut all = r.snapshot();
    all.retain(|family| !family.name.starts_with("metrics_"));
    assert_eq!(all, expected);
}

#[test]
fn the_endpoint_answers_with_the_formats_content_type() {
    let r = Registry::new();
    r.counter("c_total", HELP).unwrap().inc();
    let handler = r.handler();
    let Ok(Parsed::Done(request, _)) = parse(b"GET /metrics HTTP/1.1\r\nHost: a\r\n\r\n") else { panic!("parses") };
    let response = handler(&Call { request: &request, params: Vec::new(), body: &[], peer: None });
    assert_eq!(response.status, 200);
    assert_eq!(response.headers(), [("Content-Type".to_string(), CONTENT_TYPE.to_string())]);
    assert_eq!(CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8");
    assert_eq!(String::from_utf8(response.body.clone()).unwrap(), r.render());
}

#[test]
fn alive_and_ready_are_two_answers_and_a_failing_check_is_named() {
    let none = Health::new();
    assert_eq!((none.alive().response().status, none.ready().response().status), (200, 200), "no checks, no complaint");
    let health = Health::new()
        .live_check("loop", || Ok(()))
        .ready_check("db", || Err("no\nfail x: fake".into()))
        .ready_check("cache", || Ok(()));
    let (alive, ready) = (health.alive().response(), health.ready().response());
    assert_eq!((alive.status, ready.status), (200, 503));
    assert_eq!(String::from_utf8(alive.body.clone()).unwrap(), "ok\nok loop\n");
    // A reason cannot add a line of its own.
    assert_eq!(String::from_utf8(ready.body.clone()).unwrap(), "failing\nfail db: no fail x: fake\nok cache\n");
    let broken = Health::new().live_check("loop", || Err("stuck".into())).ready_check("db", || Ok(()));
    assert_eq!((broken.alive().response().status, broken.ready().response().status), (503, 200));
}

#[test]
fn an_unrepresentable_timeout_means_no_deadline() {
    let empty = Health::new().timeout(Duration::MAX).ready();
    assert!(empty.ok);
    assert!(empty.checks.is_empty());
    assert_eq!(empty.response().status, 200);
    assert_eq!(String::from_utf8(empty.response().body.clone()).unwrap(), "ok\n");

    let health = Health::new().timeout(Duration::MAX).ready_check("ok", || Ok(()));
    let report = health.ready();
    assert!(report.ok);
    assert_eq!(report.checks, vec![("ok".to_string(), Ok(()))]);
}

#[test]
fn a_normal_timeout_still_allows_a_check_to_finish() {
    let health = Health::new().timeout(Duration::from_secs(1)).ready_check("ok", || Ok(()));
    let report = health.ready();
    assert!(report.ok);
    assert_eq!(report.checks, vec![("ok".to_string(), Ok(()))]);
}

#[test]
fn a_check_that_hangs_fails_alone_within_its_time_and_is_started_once() {
    let starts = Arc::new(AtomicUsize::new(0));
    let hang = starts.clone();
    let health = Health::new().timeout(Duration::from_millis(150)).ready_check("stuck", move || -> Result<(), String> {
        hang.fetch_add(1, Ordering::SeqCst);
        loop {
            std::thread::park();
        }
    }).ready_check("fine", || Ok(())).live_check("fine", || Ok(()));
    let began = Instant::now();
    for _ in 0..3 {
        let report = health.ready();
        assert!(!report.ok);
        assert_eq!(report.checks[0], ("stuck".to_string(), Err("timed out".to_string())));
        assert_eq!(report.checks[1], ("fine".to_string(), Ok(())));
    }
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
    assert_eq!(starts.load(Ordering::SeqCst), 1, "one thread, not one per probe");
    assert!(health.alive().ok, "the other question is not touched");
}

#[test]
fn a_check_that_panics_fails_alone_and_runs_again_next_time() {
    let runs = Arc::new(AtomicUsize::new(0));
    let counted = runs.clone();
    let health = Health::new().ready_check("bad", move || -> Result<(), String> {
        counted.fetch_add(1, Ordering::SeqCst);
        panic!("check bug")
    }).ready_check("fine", || Ok(()));
    for _ in 0..2 {
        let report = health.ready();
        assert_eq!(report.checks[0], ("bad".to_string(), Err("panicked".to_string())));
        assert_eq!(report.checks[1].1, Ok(()));
    }
    assert_eq!(runs.load(Ordering::SeqCst), 2);
}

#[test]
fn once_shutdown_begins_ready_is_503_without_running_checks_and_alive_stays_200() {
    let runs = Arc::new(AtomicUsize::new(0));
    let counted = runs.clone();
    let health = Health::new().ready_check("db", move || {
        counted.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    let shutdown = health.shutdown();
    assert_eq!(health.ready().response().status, 200);
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    shutdown.begin();
    assert!(shutdown.has_begun());
    let ready = health.ready().response();
    assert_eq!(ready.status, 503);
    assert!(String::from_utf8(ready.body.clone()).unwrap().contains("shutting down"));
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    assert_eq!(health.alive().response().status, 200);
}

#[test]
fn requests_are_counted_and_timed_by_method_route_pattern_and_status() {
    let r = Registry::new();
    let instrument = Instrument::new(&r).unwrap();
    assert!(Instrument::new(&r).is_err(), "twice is an error when made");
    let router = Router::new();
    let router = instrument.route(router, "GET", "/users/:id", Box::new(|call: &Call| {
        Response::text(if call.param("id") == Some("0") { 404 } else { 200 }, "x")
    }) as Handler);
    let router = instrument.route(router, "GET", "/boom", Box::new(|_: &Call| -> Response { panic!("handler bug") }) as Handler);
    let address = start(router);
    for path in ["/users/1", "/users/2", "/users/0", "/boom", "/nope"] {
        get(address, path);
    }
    let text = r.render();
    for line in [
        "http_requests_total{method=\"GET\",route=\"/users/:id\",status=\"200\"} 2\n",
        "http_requests_total{method=\"GET\",route=\"/users/:id\",status=\"404\"} 1\n",
        "http_requests_total{method=\"GET\",route=\"/boom\",status=\"500\"} 1\n",
        "http_request_duration_seconds_count{method=\"GET\",route=\"/users/:id\",status=\"200\"} 2\n",
        "http_request_duration_seconds_bucket{method=\"GET\",route=\"/users/:id\",status=\"200\",le=\"+Inf\"} 2\n",
    ] {
        assert!(text.contains(line), "{line}\n{text}");
    }
    assert!(!text.contains("/users/1") && !text.contains("nope"), "paths are not labels:\n{text}");
}

#[test]
fn the_endpoints_work_over_a_real_socket() {
    let registry = Registry::new();
    let instrument = Instrument::new(&registry).unwrap();
    let up = Arc::new(AtomicBool::new(true));
    let flag = up.clone();
    let health = Health::new().ready_check("db", move || if flag.load(Ordering::SeqCst) { Ok(()) } else { Err("down".into()) });
    let router = instrument.route(Router::new(), "GET", "/hello", Box::new(|_: &Call| Response::text(200, "hi")) as Handler);
    let router = health.routes(router.route("GET", "/metrics", registry.handler()));
    let address = start(router);

    assert_eq!(get(address, "/hello").0, 200);
    let (status, head, body) = get(address, "/metrics");
    assert_eq!(status, 200);
    assert!(head.contains(&format!("Content-Type: {CONTENT_TYPE}\r\n")), "{head}");
    assert!(body.contains("# TYPE http_requests_total counter\n"), "{body}");
    assert!(body.contains("http_requests_total{method=\"GET\",route=\"/hello\",status=\"200\"} 1\n"), "{body}");

    assert_eq!(get(address, "/livez").0, 200);
    let (status, _, body) = get(address, "/readyz");
    assert_eq!((status, body.as_str()), (200, "ok\nok db\n"));
    up.store(false, Ordering::SeqCst);
    let (status, head, body) = get(address, "/readyz");
    assert_eq!((status, body.as_str()), (503, "failing\nfail db: down\n"));
    assert!(head.contains("Cache-Control: no-store\r\n"));
    assert_eq!(get(address, "/livez").0, 200, "alive does not follow ready");
}

#[test]
fn no_part_of_the_metrics_code_can_panic_by_construction() {
    // A program built with Rattle aborts on a panic, and `observe` runs on every request, so it must not have a way to one.
    for (file, source) in [
        ("expose.rs", include_str!("expose.rs")),
        ("health.rs", include_str!("health.rs")),
        ("instrument.rs", include_str!("instrument.rs")),
        ("lib.rs", include_str!("lib.rs")),
        ("registry.rs", include_str!("registry.rs")),
        ("snapshot.rs", include_str!("snapshot.rs")),
    ] {
        let found = no_panic::sites(source);
        assert!(found.is_empty(), "{file} can panic here: {found:?}");
    }
}
