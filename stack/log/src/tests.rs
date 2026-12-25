//! The properties the crate doc claims: the time stamp, the text of a line,
//! the sink, and the request line, first through `server::handle` on an
//! in-memory stream and then over a real loopback socket.

use crate::{field, parse_traceparent, rfc3339, IdSource, Level, Logger, Requests, Routed, Secret, Sink, Span};
use http::response::Response;
use http::router::Router;
use json::Value;
use server::{handle, serve, Call, Handler};
use std::io::{self, Cursor, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// ---- the time stamp

fn at_ms(ms: u64) -> String {
    rfc3339(UNIX_EPOCH + Duration::from_millis(ms))
}

#[test]
fn time_is_rfc3339_in_utc_with_milliseconds_cut_not_rounded() {
    assert_eq!(at_ms(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(at_ms(1_700_000_000_000), "2023-11-14T22:13:20.000Z");
    assert_eq!(at_ms(1_709_251_199_123), "2024-02-29T23:59:59.123Z");
    assert_eq!(at_ms(2_147_483_648_000), "2038-01-19T03:14:08.000Z");
    assert_eq!(rfc3339(UNIX_EPOCH + Duration::from_nanos(1_999_999_999)), "1970-01-01T00:00:01.999Z");
}

#[test]
fn the_calendar_is_right_on_every_day_from_year_0_to_9999() {
    // The leap rule (every 4th year, not every 100th, but every 400th), at
    // the seconds on both sides of the day.
    for (second, text) in [
        (951_782_399i64, "2000-02-28T23:59:59"),
        (951_782_400, "2000-02-29T00:00:00"),
        (-2_203_891_201, "1900-02-28T23:59:59"),
        (-2_203_891_200, "1900-03-01T00:00:00"),
        (4_107_542_399, "2100-02-28T23:59:59"),
        (4_107_542_400, "2100-03-01T00:00:00"),
        (-11_670_998_400, "1600-02-29T00:00:00"),
        (13_601_001_600, "2400-12-31T00:00:00"),
    ] {
        let time = if second >= 0 { UNIX_EPOCH.checked_add(Duration::from_secs(second as u64)) } else { UNIX_EPOCH.checked_sub(Duration::from_secs(-second as u64)) };
        // A `SystemTime` on Windows starts at 1601-01-01, so 1600 can't be made there; the loop
        // below checks the leap day of 1600 through `civil`.
        let Some(time) = time else { continue };
        assert_eq!(rfc3339(time), format!("{text}.000Z"));
    }
    // Every day, from a count that knows only the length of the months.
    let (mut year, mut month, mut day) = (0i64, 1u32, 1u32);
    for days in -719_528..=2_932_896i64 {
        assert_eq!(crate::time::civil(days), (year, month, day), "day {days}");
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let length = match month {
            2 if leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        if day < length {
            day += 1;
        } else if month < 12 {
            (month, day) = (month + 1, 1);
        } else {
            (year, month, day) = (year + 1, 1, 1);
        }
    }
    assert_eq!((year, month, day), (10_000, 1, 1));
}

#[test]
fn before_1970_the_time_is_rounded_down() {
    assert_eq!(rfc3339(UNIX_EPOCH - Duration::from_millis(1)), "1969-12-31T23:59:59.999Z");
    // Windows counts in 100 ns, so one nanosecond is no step there.
    #[cfg(not(windows))]
    assert_eq!(rfc3339(UNIX_EPOCH - Duration::from_nanos(1)), "1969-12-31T23:59:59.999Z");
    assert_eq!(rfc3339(UNIX_EPOCH - Duration::from_nanos(100)), "1969-12-31T23:59:59.999Z");
    assert_eq!(rfc3339(UNIX_EPOCH - Duration::from_micros(1500)), "1969-12-31T23:59:59.998Z");
    assert_eq!(rfc3339(UNIX_EPOCH - Duration::from_secs(1)), "1969-12-31T23:59:59.000Z");
}

#[test]
fn a_time_outside_years_0000_to_9999_is_held_at_the_end() {
    let after = |secs| UNIX_EPOCH.checked_add(Duration::from_secs(secs)).unwrap();
    assert_eq!(rfc3339(after(253_402_300_799)), "9999-12-31T23:59:59.000Z");
    assert_eq!(rfc3339(after(253_402_300_800)), "9999-12-31T23:59:59.999Z");
    // A `SystemTime` on Windows ends in the year 30828, so there the far time can't be made.
    if let Some(time) = UNIX_EPOCH.checked_add(Duration::from_secs(1_000_000_000_000)) {
        assert_eq!(rfc3339(time), "9999-12-31T23:59:59.999Z");
    }
    // A `SystemTime` on Windows can't go before 1601, so there nothing reaches the first end.
    for secs in [62_167_219_200, 62_167_219_201, 1_000_000_000_000] {
        if let Some(time) = UNIX_EPOCH.checked_sub(Duration::from_secs(secs)) {
            assert_eq!(rfc3339(time), "0000-01-01T00:00:00.000Z");
        }
    }
}

// ---- the text of a line

/// A writer into memory that tests read back.
#[derive(Clone, Default)]
struct Mem(Arc<Mutex<Vec<u8>>>);

impl Write for Mem {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Mem {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }

    /// Each line, read by the `json` decoder.
    fn lines(&self) -> Vec<Value> {
        let text = self.text();
        assert!(text.is_empty() || text.ends_with('\n'));
        text.lines().map(|line| json::decode(line).unwrap_or_else(|e| panic!("{line}: {e:?}"))).collect()
    }
}

fn fixed() -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(1_709_251_199_123)
}

fn logger(min: Level) -> (Logger, Mem) {
    let mem = Mem::default();
    (Logger::new(Sink::new(mem.clone()), min).with_clock(fixed), mem)
}

fn text<'a>(line: &'a Value, key: &str) -> &'a str {
    line.get(key).and_then(Value::as_str).unwrap_or_else(|| panic!("no text {key} in {line:?}"))
}

#[test]
fn levels_are_ordered_and_read_in_any_case() {
    assert!(Level::Debug < Level::Info && Level::Info < Level::Warn && Level::Warn < Level::Error);
    assert_eq!(Level::parse("WaRn"), Some(Level::Warn));
    assert_eq!(Level::parse("error"), Some(Level::Error));
    assert_eq!(Level::parse("trace"), None);
}

#[test]
fn a_line_is_time_level_message_then_the_fields() {
    let (log, mem) = logger(Level::Debug);
    log.log(Level::Info, "hello", || vec![field("who", "ann"), field("n", -5), field("ok", true), field("t", 1.5)]);
    log.with(vec![field("job", 7u32)]).log(Level::Warn, "again", || vec![field("n", 1usize)]);
    assert_eq!(
        mem.text(),
        "{\"time\":\"2024-02-29T23:59:59.123Z\",\"level\":\"info\",\"msg\":\"hello\",\"who\":\"ann\",\"n\":-5,\"ok\":true,\"t\":1.5}\n\
         {\"time\":\"2024-02-29T23:59:59.123Z\",\"level\":\"warn\",\"msg\":\"again\",\"job\":7,\"n\":1}\n"
    );
    assert_eq!(mem.lines().len(), 2);
}

#[test]
fn a_number_a_json_reader_would_round_is_written_as_text() {
    let (log, mem) = logger(Level::Debug);
    let exact = (1u64 << 53) - 1;
    log.log(Level::Info, "n", || {
        vec![
            field("a", exact),
            field("b", exact + 1),
            field("c", -(exact as i64)),
            field("d", i64::MIN),
            field("e", u64::MAX),
            field("f", f64::NAN),
        ]
    });
    let line = &mem.lines()[0];
    assert_eq!(line.get("a").and_then(Value::as_f64), Some(exact as f64));
    assert_eq!(line.get("c").and_then(Value::as_f64), Some(-(exact as f64)));
    assert_eq!(text(line, "b"), "9007199254740992");
    assert_eq!(text(line, "d"), "-9223372036854775808");
    assert_eq!(text(line, "e"), "18446744073709551615");
    assert_eq!(line.get("f"), Some(&Value::Null));
}

#[test]
fn a_level_below_the_minimum_writes_nothing_and_never_computes_its_fields() {
    let (log, mem) = logger(Level::Warn);
    let computed = AtomicBool::new(false);
    let fields = || {
        computed.store(true, Ordering::SeqCst);
        vec![field("a", 1)]
    };
    assert!(!log.enabled(Level::Info) && log.enabled(Level::Warn) && log.enabled(Level::Error));
    log.log(Level::Debug, "no", fields);
    log.log(Level::Info, "no", fields);
    assert!(!computed.load(Ordering::SeqCst));
    assert_eq!(mem.text(), "");
    log.log(Level::Warn, "yes", fields);
    assert!(computed.load(Ordering::SeqCst));
    assert_eq!(mem.lines().len(), 1);
}

#[test]
fn fields_named_as_secret_are_hidden_in_any_case() {
    let (log, mem) = logger(Level::Debug);
    let log = log.hiding(&["x-session-token"]);
    log.with(vec![field("Cookie", "sid=SECRET1")]).log(Level::Info, "m", || {
        vec![
            field("AUTHORIZATION", "Bearer SECRET2"),
            field("password", "SECRET3"),
            field("x-session-token", "SECRET4"),
            field("user", "ann"),
            field("limit", 5),
        ]
    });
    assert!(!mem.text().contains("SECRET"), "{}", mem.text());
    let line = &mem.lines()[0];
    for key in ["Cookie", "AUTHORIZATION", "password", "x-session-token"] {
        assert_eq!(text(line, key), "[hidden]", "{key}");
    }
    assert_eq!(text(line, "user"), "ann");
    assert_eq!(line.get("limit").and_then(Value::as_f64), Some(5.0));
}

#[test]
fn a_secret_value_is_hidden_in_debug_display_and_fields() {
    let secret = Secret("SECRET5".to_string());
    assert_eq!(format!("{secret:?}"), "Secret([hidden])");
    assert_eq!(format!("{secret}"), "[hidden]");
    let (log, mem) = logger(Level::Debug);
    log.log(Level::Info, "m", || vec![field("anything", secret.clone()), field("n", Secret(5))]);
    assert!(!mem.text().contains("SECRET5") && !mem.text().contains("\"n\":5"));
    assert_eq!(text(&mem.lines()[0], "anything"), "[hidden]");
    assert_eq!(text(&mem.lines()[0], "n"), "[hidden]");
}

#[test]
fn a_field_named_like_a_fixed_key_cannot_forge_or_repeat_it() {
    let (log, mem) = logger(Level::Debug);
    log.with(vec![field("a", 1)]).log(Level::Info, "real", || {
        vec![field("level", "fatal"), field("msg", "forged"), field("time", "never"), field("a", 2), field("a", 3)]
    });
    // `json::decode` refuses a key twice, so reading the line is the check.
    let line = &mem.lines()[0];
    assert_eq!((text(line, "level"), text(line, "msg")), ("info", "real"));
    assert_eq!(text(line, "level_"), "fatal");
    assert_eq!(text(line, "msg_"), "forged");
    assert_eq!(text(line, "time_"), "never");
    assert_eq!(line.get("a").and_then(Value::as_f64), Some(1.0));
    assert_eq!(line.get("a_").and_then(Value::as_f64), Some(2.0));
    assert_eq!(line.get("a__").and_then(Value::as_f64), Some(3.0));
}

#[test]
fn nothing_in_a_message_key_or_value_ends_a_line_forges_one_or_reaches_a_terminal() {
    let nasty = [
        "a\nb",
        "a\r\nb",
        "\u{1b}[2J\u{1b}]0;title\u{7}",
        "\u{9b}31m",
        "\u{85}next line",
        "del\u{7f}",
        "x\u{2028}y\u{2029}z",
        "\u{202e}txt.exe",
        "\u{2066}a\u{2069}\u{200f}\u{061c}",
        "\"},{\"level\":\"error\",\"msg\":\"forged\"}\n{\"level\":\"error\"",
        "back\\slash\" quote \0 nul",
        "plain ünïcödé 日本語 😀",
    ];
    for s in nasty {
        let (log, mem) = logger(Level::Debug);
        log.log(Level::Info, s, || vec![field(s, s)]);
        let out = mem.text();
        assert!(out.ends_with('\n') && out.matches('\n').count() == 1, "{s:?} -> {out:?}");
        let body = &out[..out.len() - 1];
        let bad = |c: char| c.is_control() || matches!(c as u32, 0x2028 | 0x2029 | 0x200e | 0x200f | 0x061c | 0x202a..=0x202e | 0x2066..=0x2069);
        assert!(!body.chars().any(bad), "{s:?} -> {out:?}");
        // The data is the same text after reading it back.
        let line = &mem.lines()[0];
        assert_eq!(text(line, "msg"), s);
        assert_eq!(text(line, s), s);
        assert_eq!(line.get("error"), None);
    }
}

// ---- the sink

/// Takes one byte at a time, letting others run in between.
struct Slow(Mem);

impl Write for Slow {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        for byte in buf {
            self.0.write_all(&[*byte])?;
            std::thread::yield_now();
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn lines_from_many_threads_are_whole_and_in_each_threads_order() {
    let mem = Mem::default();
    let log = Logger::new(Sink::new(Slow(mem.clone())), Level::Info);
    let threads: Vec<_> = (0..8u32)
        .map(|thread| {
            let log = log.clone();
            std::thread::spawn(move || {
                for n in 0..100u32 {
                    log.log(Level::Info, "work", || vec![field("thread", thread), field("n", n)]);
                }
            })
        })
        .collect();
    threads.into_iter().for_each(|t| t.join().unwrap());
    let lines = mem.lines();
    assert_eq!(lines.len(), 800);
    let mut next = [0u32; 8];
    for line in &lines {
        let (thread, n) = (line.get("thread").unwrap().as_f64().unwrap() as usize, line.get("n").unwrap().as_f64().unwrap() as u32);
        assert_eq!(n, next[thread]);
        next[thread] += 1;
    }
}

/// Takes at most `step` bytes of each write.
struct Short(Mem, usize);

impl Write for Short {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = buf.len().min(self.1);
        self.0.write(&buf[..n])
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_writer_that_takes_part_of_a_line_is_given_the_rest() {
    let mem = Mem::default();
    let sink = Sink::new(Short(mem.clone(), 3));
    sink.write_line("{\"a\":1}");
    sink.write_line("{\"b\":2}");
    assert_eq!(mem.text(), "{\"a\":1}\n{\"b\":2}\n");
    assert_eq!(sink.lost(), 0);
}

/// Fails every write with `kind`, after taking `take` bytes of the first
/// `times` of them.
struct Failing {
    mem: Mem,
    kind: io::ErrorKind,
    take: usize,
    times: usize,
}

impl Write for Failing {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.times == 0 {
            return self.mem.write(buf);
        }
        self.times -= 1;
        self.mem.write_all(&buf[..self.take.min(buf.len())])?;
        Err(io::Error::from(self.kind))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_writer_that_fails_loses_the_line_counts_it_and_never_reaches_the_caller() {
    for kind in [io::ErrorKind::BrokenPipe, io::ErrorKind::StorageFull, io::ErrorKind::WriteZero, io::ErrorKind::WouldBlock] {
        let mem = Mem::default();
        let (log, sink) = {
            let sink = Sink::new(Failing { mem: mem.clone(), kind, take: 0, times: usize::MAX });
            (Logger::new(sink.clone(), Level::Info), sink)
        };
        for _ in 0..3 {
            log.log(Level::Error, "gone", Vec::new);
        }
        assert_eq!((sink.lost(), mem.text()), (3, String::new()), "{kind:?}");
    }
    // A real full disk: /dev/full answers every write with "no space left on device".
    #[cfg(target_os = "linux")]
    {
        let sink = Sink::new(std::fs::OpenOptions::new().write(true).open("/dev/full").unwrap());
        Logger::new(sink.clone(), Level::Info).log(Level::Info, "one", Vec::new);
        sink.write_line("two");
        assert_eq!(sink.lost(), 2);
    }
}

#[test]
fn a_line_that_was_cut_is_never_joined_to_the_next() {
    let mem = Mem::default();
    let sink = Sink::new(Failing { mem: mem.clone(), kind: io::ErrorKind::StorageFull, take: 4, times: 1 });
    sink.write_line("{\"a\":1}");
    sink.write_line("{\"b\":2}");
    sink.write_line("{\"c\":3}");
    assert_eq!(mem.text(), "{\"a\"\n{\"b\":2}\n{\"c\":3}\n");
}

struct Panicking(Mem, bool);

impl Write for Panicking {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if std::mem::take(&mut self.1) {
            panic!("the writer is broken");
        }
        self.0.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_writer_that_panics_is_a_lost_line_and_the_sink_goes_on() {
    let mem = Mem::default();
    let sink = Sink::new(Panicking(mem.clone(), true));
    sink.write_line("{\"a\":1}");
    sink.write_line("{\"b\":2}");
    assert_eq!(mem.text().trim_start(), "{\"b\":2}\n");
}

// ---- requests

struct Counting(AtomicUsize);

impl IdSource for Counting {
    fn fill(&self, bytes: &mut [u8]) {
        let n = self.0.fetch_add(1, Ordering::SeqCst) as u8;
        bytes.iter_mut().enumerate().for_each(|(i, b)| *b = n + i as u8);
    }
}

fn app(log: Logger) -> Router<Handler> {
    let requests = Requests::new(log, Counting(AtomicUsize::new(1)));
    let routed = |f: fn(&Call, &crate::Ctx) -> Response| Box::new(f) as Routed;
    let router = Router::new();
    let router = requests.route(
        router,
        "GET",
        "/users/:id",
        routed(|call, ctx| {
            let id = call.param("id").unwrap().to_string();
            ctx.logger.log(Level::Info, "lookup", || vec![field("id", id.as_str())]);
            Response::text(200, "found")
        }),
    );
    let router = requests.route(router, "GET", "/busy", Box::new(|_: &Call, _: &crate::Ctx| Response::text(503, "busy")) as Routed);
    let router = requests.route(router, "GET", "/missing", routed(|_, _| Response::text(404, "no")));
    requests.route(router, "GET", "/panic", routed(|_, _| panic!("handler bug")))
}

struct Pipe(Cursor<Vec<u8>>, Vec<u8>);

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.1.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What the server answers to `target`, as text.
fn get(router: &Router<Handler>, target: &str) -> String {
    get_with(router, target, "")
}

/// `extra` is header lines, each ending in CR LF.
fn get_with(router: &Router<Handler>, target: &str, extra: &str) -> String {
    let request = format!("GET {target} HTTP/1.1\r\nHost: a\r\n{extra}Connection: close\r\n\r\n");
    let mut pipe = Pipe(Cursor::new(request.into_bytes()), Vec::new());
    handle(&mut pipe, router).unwrap();
    String::from_utf8(pipe.1).unwrap()
}

#[test]
fn a_request_line_has_method_route_pattern_status_duration_and_id() {
    let (log, mem) = logger(Level::Info);
    let router = app(log);
    assert!(get(&router, "/users/42?x=1").starts_with("HTTP/1.1 200"));
    let lines = mem.lines();
    assert_eq!(lines.len(), 2, "{}", mem.text());
    let line = &lines[1];
    assert_eq!((text(line, "msg"), text(line, "level")), ("request", "info"));
    assert_eq!((text(line, "method"), text(line, "route")), ("GET", "/users/:id"));
    assert_eq!(line.get("status").and_then(Value::as_f64), Some(200.0));
    assert!(line.get("duration_ms").and_then(Value::as_f64).is_some_and(|ms| ms >= 0.0));
    assert!(!mem.text().contains("/users/42"), "the path is not logged");
    // The handler's own line has the same id.
    assert_eq!(text(line, "request_id"), "0102030405060708");
    assert_eq!(text(&lines[0], "request_id"), "0102030405060708");
    assert_eq!(text(&lines[0], "msg"), "lookup");
    // A second request gets another one.
    get(&router, "/busy");
    assert_eq!(text(&mem.lines()[2], "request_id"), "0405060708090a0b");
}

#[test]
fn a_5xx_is_an_error_line_and_a_panic_is_500_and_goes_on_to_the_server() {
    let (log, mem) = logger(Level::Info);
    let router = app(log);
    assert!(get(&router, "/busy").starts_with("HTTP/1.1 503"));
    assert!(get(&router, "/missing").starts_with("HTTP/1.1 404"));
    assert!(get(&router, "/panic").starts_with("HTTP/1.1 500"));
    let lines = mem.lines();
    let seen: Vec<(&str, f64)> = lines.iter().map(|l| (text(l, "level"), l.get("status").unwrap().as_f64().unwrap())).collect();
    assert_eq!(seen, [("error", 503.0), ("info", 404.0), ("error", 500.0)]);
}

#[test]
fn a_request_that_reaches_no_handler_is_not_logged() {
    let (log, mem) = logger(Level::Debug);
    let router = app(log);
    assert!(get(&router, "/nowhere").starts_with("HTTP/1.1 404"));
    assert_eq!(mem.text(), "");
}

#[test]
fn a_request_over_a_loopback_socket_logs_one_line_that_text_from_the_client_cannot_forge() {
    let (log, mem) = logger(Level::Info);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || serve(listener, app(log)));

    // The id is: a CR LF, an escape sequence and a forged line.
    let id = "a%0D%0A%1B%5B31m%7B%22level%22%3A%22error%22%7D";
    let mut client = TcpStream::connect(address).unwrap();
    write!(client, "GET /users/{id} HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n").unwrap();
    let mut answer = String::new();
    client.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");

    let raw = mem.0.lock().unwrap().clone();
    assert_eq!(raw.iter().filter(|b| **b == b'\n').count(), 2, "one line for the handler, one for the request");
    assert!(!raw.contains(&0x1b));
    let lines = mem.lines();
    assert_eq!(text(&lines[0], "id"), "a\r\n\u{1b}[31m{\"level\":\"error\"}");
    assert_eq!((text(&lines[0], "level"), text(&lines[1], "level")), ("info", "info"));
    assert_eq!(text(&lines[1], "msg"), "request");
}

// ---- traces (W3C Trace Context, level 1, section 3.2)

const TRACE: &str = "0af7651916cd43dd8448eb211c80319c";
const PARENT: &str = "b7ad6b7169203331";

fn header(version: &str, trace: &str, parent: &str, flags: &str) -> String {
    format!("{version}-{trace}-{parent}-{flags}")
}

#[test]
fn the_example_of_the_standard_is_read_and_written_back_the_same() {
    let text = header("00", TRACE, PARENT, "01");
    let read = parse_traceparent(&text).unwrap();
    assert_eq!(read.trace_id[..2], [0x0a, 0xf7]);
    assert_eq!(read.parent_id, [0xb7, 0xad, 0x6b, 0x71, 0x69, 0x20, 0x33, 0x31]);
    assert!(read.sampled);
    assert_eq!(read.header(), text);
    assert!(!parse_traceparent(&header("00", TRACE, PARENT, "00")).unwrap().sampled);
}

#[test]
fn a_traceparent_the_standard_does_not_allow_is_ignored() {
    let zeros = |n: usize| "0".repeat(n);
    let upper = TRACE.to_uppercase();
    let refused = [
        String::new(),
        header("00", TRACE, PARENT, "01") + "-00",
        header("00", TRACE, PARENT, "01") + " ",
        format!(" {}", header("00", TRACE, PARENT, "01")),
        header("00", TRACE, PARENT, "1"),
        header("00", &TRACE[1..], PARENT, "01"),
        header("0", TRACE, PARENT, "01"),
        header("ff", TRACE, PARENT, "01"),
        header("00", &zeros(32), PARENT, "01"),
        header("00", TRACE, &zeros(16), "01"),
        header("00", &upper, PARENT, "01"),
        header("00", TRACE, &PARENT.to_uppercase(), "01"),
        header("0A", TRACE, PARENT, "01"),
        header("00", TRACE, PARENT, "0A"),
        header("00", "0af7651916cd43dd8448eb211c80319g", PARENT, "01"),
        header("0x", TRACE, PARENT, "01"),
        header("00", "0af7651916cd43dd8448eb211c80319\u{e9}", PARENT, "01"),
        format!("00_{TRACE}-{PARENT}-01"),
        format!("00-{TRACE}_{PARENT}-01"),
        format!("00-{TRACE}-{PARENT}_01"),
        format!("00-{TRACE}-{PARENT}-+1"),
    ];
    for text in refused {
        assert_eq!(parse_traceparent(&text), None, "{text:?}");
    }
}

#[test]
fn a_higher_version_is_read_by_its_first_four_fields_and_a_long_header_is_ignored() {
    let ok = header("01", TRACE, PARENT, "01");
    assert_eq!(parse_traceparent(&ok).unwrap().header(), header("00", TRACE, PARENT, "01"));
    assert!(parse_traceparent(&format!("{ok}-what-ever-comes-next")).is_some());
    assert!(parse_traceparent(&format!("cc{}-", &ok[2..])).is_some());
    assert_eq!(parse_traceparent(&format!("{ok}x")), None, "the fields must end at a dash or the end");
    assert_eq!(parse_traceparent(&ok[..54]), None);
    assert!(parse_traceparent(&format!("{ok}-{}", "a".repeat(400))).is_some());
    assert_eq!(parse_traceparent(&format!("{ok}-{}", "a".repeat(600))), None);
}

#[test]
fn only_the_sampled_bit_is_read_and_reserved_bits_are_written_as_zero() {
    for (flags, sampled) in [("00", false), ("01", true), ("ff", true), ("fe", false), ("04", false), ("05", true)] {
        let read = parse_traceparent(&header("00", TRACE, PARENT, flags)).unwrap();
        assert_eq!(read.sampled, sampled, "{flags}");
        assert!(read.header().ends_with(if sampled { "-01" } else { "-00" }), "{flags}");
    }
}

fn request_with(headers: &[(&str, &str)]) -> http::request::Request {
    http::request::Request {
        method: "GET".into(),
        path: "/".into(),
        query: None,
        version: (1, 1),
        headers: headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
    }
}

/// Ids 1, 2, 3 ... for each byte, so each id differs from the last.
fn ids() -> impl IdSource {
    Counting(AtomicUsize::new(0x10))
}

#[test]
fn a_request_with_a_valid_header_continues_its_trace_with_a_span_of_its_own() {
    let text = header("00", TRACE, PARENT, "01");
    let span = Span::begin(&request_with(&[("TraceParent", &text)]), &ids());
    let read = parse_traceparent(&text).unwrap();
    assert_eq!((span.trace_id, span.parent_id, span.sampled), (read.trace_id, Some(read.parent_id), true));
    assert_ne!(span.span_id, read.parent_id);
    // What it sends on names this span as the parent, in the same trace.
    let sent = parse_traceparent(&span.traceparent()).unwrap();
    assert_eq!((sent.trace_id, sent.parent_id, sent.sampled), (read.trace_id, span.span_id, true));
}

#[test]
fn a_request_without_a_usable_header_starts_a_trace() {
    let good = header("00", TRACE, PARENT, "01");
    let bad = header("00", TRACE, PARENT, "0g");
    for headers in [vec![], vec![("traceparent", bad.as_str())], vec![("traceparent", good.as_str()), ("traceparent", good.as_str())]] {
        let span = Span::begin(&request_with(&headers), &ids());
        assert_eq!((span.parent_id, span.sampled), (None, false), "{headers:?}");
        assert_eq!(span.trace_id[..2], [0x10, 0x11]);
        assert_ne!(span.trace_id[..8], span.span_id);
    }
}

#[test]
fn an_id_source_that_gives_zeros_still_makes_valid_ids() {
    let span = Span::begin(&request_with(&[]), &|bytes: &mut [u8]| bytes.fill(0));
    assert_eq!(span.trace_id, [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    assert_eq!(span.span_id, [0, 0, 0, 0, 0, 0, 0, 1]);
    assert!(parse_traceparent(&span.traceparent()).is_some());
}

#[test]
fn every_line_of_a_request_carries_its_trace_and_span_and_the_request_line_its_parent() {
    let (log, mem) = logger(Level::Info);
    let router = app(log);
    get_with(&router, "/users/1", &format!("traceparent: {}\r\n", header("00", TRACE, PARENT, "01")));
    get(&router, "/users/2");
    let lines = mem.lines();
    assert_eq!(lines.len(), 4);
    for line in &lines[..2] {
        assert_eq!(text(line, "trace_id"), TRACE);
    }
    assert_eq!(text(&lines[0], "span_id"), text(&lines[1], "span_id"));
    assert_ne!(text(&lines[0], "span_id"), PARENT);
    assert_eq!(text(&lines[1], "parent_id"), PARENT);
    // The second request began a trace: its own ids, and no parent.
    assert_ne!(text(&lines[2], "trace_id"), TRACE);
    assert_eq!(text(&lines[2], "trace_id"), text(&lines[3], "trace_id"));
    assert_eq!(lines[3].get("parent_id"), None);
}

#[test]
fn a_header_that_is_ignored_leaves_no_trace_of_its_text_in_the_log() {
    let (log, mem) = logger(Level::Info);
    let router = app(log);
    get_with(&router, "/busy", "traceparent: 00-PWNED{\"level\":\"error\"}-not-a-trace-parent-at-all-0000000000000\r\n");
    assert!(!mem.text().contains("PWNED"), "{}", mem.text());
    assert_eq!(mem.lines().len(), 1);
}

#[test]
fn a_trace_sent_over_a_loopback_socket_is_in_the_line_that_the_server_writes() {
    let (log, mem) = logger(Level::Info);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || serve(listener, app(log)));
    let mut client = TcpStream::connect(address).unwrap();
    let sent = header("00", TRACE, PARENT, "01");
    write!(client, "GET /users/7 HTTP/1.1\r\nHost: a\r\ntraceparent: {sent}\r\nConnection: close\r\n\r\n").unwrap();
    let mut answer = String::new();
    client.read_to_string(&mut answer).unwrap();
    let lines = mem.lines();
    assert_eq!((text(&lines[0], "trace_id"), text(&lines[1], "trace_id")), (TRACE, TRACE));
}
