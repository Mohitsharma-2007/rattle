//! Tests for each property named in the docs of the modules.

use crate::condition::{evaluate, if_range_holds, tags, Conditions, Tag, Validators, Verdict};
use crate::date;
use crate::mime::content_type;
use crate::path::{self, Refusal};
use crate::plan::{check_method, plan, Meta, Plan};
use crate::range::{select, Selection};
use crate::serve::{self, Files, PIECE};
use http::request::Request;
use http::response::Response;
use http::router::Router;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, UNIX_EPOCH};

/// Sun, 06 Nov 1994 08:49:37 GMT, the example of RFC 9110.
const NOV94: i64 = 784_111_777;
/// Tue, 14 Nov 2023 22:13:20 GMT.
const NOW: i64 = 1_700_000_000;

// ---- paths -----------------------------------------------------------

fn names(target: &str) -> Result<Vec<String>, Refusal> {
    path::resolve("", target, false)
}

fn ok(list: &[&str]) -> Result<Vec<String>, Refusal> {
    Ok(list.iter().map(|s| s.to_string()).collect())
}

#[test]
fn dot_dot_in_any_spelling_never_leaves_the_folder() {
    let spellings = [
        "/..", "/../x", "/a/../x", "/a/..", "/a/../../x", "/./x", "/a/./b", "/%2e%2e/x", "/%2E%2E/x", "/.%2e/x", "/%2e./x",
        "/a/%2e%2e/%2e%2e/x", "/..%2fx", "/%2e%2e%2fx", "/a%2f..%2f..%2fx", "/%2e",
    ];
    // With dotfiles served too, so that the rule for dotfiles is not what stops them.
    for dotfiles in [false, true] {
        for target in spellings {
            assert_eq!(path::resolve("", target, dotfiles), Err(Refusal::Outside), "{target} (dotfiles: {dotfiles})");
        }
    }
    // Decoding happens once: `%252e%252e` is the name `%2e%2e`, not `..`.
    assert_eq!(names("/%252e%252e/x"), ok(&["%2e%2e", "x"]));
}

#[test]
fn absolute_paths_nul_controls_and_backslashes_are_refused() {
    for target in [
        "//etc/passwd", "/%2Fetc%2Fpasswd", "/a//b", "/a/%2f/b", "/\\x", "/a\\b", "/%5Cwindows", "/a%5C..%5Cx", "/%00", "/a%00.txt",
        "/%0a", "/a%0d%0ab", "/%7f", "/%c2%85",
    ] {
        assert_eq!(names(target), Err(Refusal::Outside), "{target}");
    }
    assert_eq!(names("/a/b"), ok(&["a", "b"]));
}

#[test]
fn windows_names_are_refused_on_every_system() {
    for target in [
        "/C:", "/C:/x", "/a.txt::$DATA", "/a.txt:stream", "/nul", "/NUL", "/nul.txt", "/Con", "/prn.x.y", "/aux .txt", "/com1",
        "/COM9.log", "/lpt1", "/LPT9", "/com%c2%b9", "/CONIN$", "/CLOCK$", "/a.txt.", "/a.txt%20", "/a.", "/a%3Fb", "/a%2A", "/a%3Cb",
        "/a%7Cb", "/a%22b", "/dir/nul/x",
    ] {
        assert_eq!(names(target), Err(Refusal::Outside), "{target}");
    }
    for target in ["/console.txt", "/com10", "/nulled", "/aux2", "/lpt", "/a.txt", "/my file.txt", "/com", "/caf%c3%a9.txt"] {
        assert!(names(target).is_ok(), "{target}");
    }
    // `%20` in the middle of a name is a blank in the middle, which is fine.
    assert_eq!(names("/my%20file.txt"), ok(&["my file.txt"]));
}

#[test]
fn names_that_start_with_a_dot_are_hidden_except_well_known_first() {
    for target in ["/.env", "/a/.git/config", "/.git", "/.hidden/", "/.well-known/.secret", "/a/.well-known/x", "/.htpasswd"] {
        assert_eq!(names(target), Err(Refusal::Outside), "{target}");
        assert!(path::resolve("", target, true).is_ok(), "{target} with dotfiles");
    }
    assert_eq!(names("/.well-known/acme-challenge/x"), ok(&[".well-known", "acme-challenge", "x"]));
    assert_eq!(names("/a.b/.c.d"), Err(Refusal::Outside));
    assert_eq!(names("/a.b/c.d"), ok(&["a.b", "c.d"]));
}

#[test]
fn the_prefix_goes_by_whole_names_and_a_trailing_slash_means_the_index() {
    let at = |target| path::resolve("/static", target, false);
    assert_eq!(at("/static/a.txt"), ok(&["a.txt"]));
    assert_eq!(at("/static/d/e.txt"), ok(&["d", "e.txt"]));
    assert_eq!(at("/static"), ok(&["index.html"]));
    assert_eq!(at("/static/"), ok(&["index.html"]));
    assert_eq!(at("/static/d/"), ok(&["d", "index.html"]));
    for target in ["/staticx/a", "/other/a", "/stat", "/", "/Static/a"] {
        assert_eq!(at(target), Err(Refusal::Outside), "{target}");
    }
    assert_eq!(names("/"), ok(&["index.html"]));
    assert_eq!(names(""), ok(&["index.html"]));
    // The longest name that file systems take, and the length limits.
    let long = "a".repeat(255);
    assert_eq!(names(&format!("/{long}")), ok(&[long.as_str()]));
    assert_eq!(names(&format!("/{long}a")), Err(Refusal::Outside));
    assert_eq!(names(&format!("/{}", "a/".repeat(2100))), Err(Refusal::Outside));
}

#[test]
fn percent_decoding_happens_once_and_only_valid_utf8_survives() {
    for target in ["/%zz", "/%4", "/%", "/a%", "/%g1", "/%ff", "/%c3", "/%c0%af"] {
        assert_eq!(names(target), Err(Refusal::BadEncoding), "{target}");
    }
    assert_eq!(names("/%41"), ok(&["A"]));
    assert_eq!(names("/%c3%a9"), ok(&["\u{e9}"]));
    assert_eq!(names("/a+b"), ok(&["a+b"]));
    assert_eq!(names("/a%2Fb"), ok(&["a", "b"]));
}

// ---- dates -----------------------------------------------------------

#[test]
fn http_dates_are_read_in_all_three_formats_and_written_in_one() {
    for text in ["Sun, 06 Nov 1994 08:49:37 GMT", "Sunday, 06-Nov-94 08:49:37 GMT", "Sun Nov  6 08:49:37 1994", "Sun Nov 06 08:49:37 1994"] {
        assert_eq!(date::parse(text, NOW), Some(NOV94), "{text}");
    }
    assert_eq!(date::format(NOV94), "Sun, 06 Nov 1994 08:49:37 GMT");
    // A two-digit year within 50 years of now is that year, or else the one before.
    assert_eq!(date::parse("Friday, 01-Jan-70 00:00:00 GMT", NOW), Some(3_155_760_000));
    assert_eq!(date::parse("Wednesday, 01-Jan-75 00:00:00 GMT", NOW), Some(157_766_400));
    // Leap years: 2000 and 2004 had a 29 February, 1900 and 2100 not.
    assert_eq!(date::parse("Tue, 29 Feb 2000 00:00:00 GMT", NOW), Some(951_782_400));
    assert!(date::parse("Sun, 29 Feb 2004 00:00:00 GMT", NOW).is_some());
    for text in ["Mon, 29 Feb 1900 00:00:00 GMT", "Mon, 29 Feb 2100 00:00:00 GMT", "Sun, 29 Feb 1995 00:00:00 GMT"] {
        assert_eq!(date::parse(text, NOW), None, "{text}");
    }
    // Nothing else is a date.
    for text in [
        "", "garbage", "sun, 06 nov 1994 08:49:37 GMT", "Sun, 06 Nov 1994 08:49:37 UTC", "Sun, 06 Nov 1994 08:49:37 gmt",
        "Sun, 6 Nov 1994 08:49:37 GMT", "Sun, 06 Nov 94 08:49:37 GMT", "Sun, 06 Nov 1994 08:49:37 GMT ", " Sun, 06 Nov 1994 08:49:37 GMT",
        "Sun,  06 Nov 1994 08:49:37 GMT", "Sun, 31 Nov 1994 08:49:37 GMT", "Sun, 00 Nov 1994 08:49:37 GMT", "Sun, 06 Nov 1994 24:00:00 GMT",
        "Sun, 06 Nov 1994 08:60:00 GMT", "Sun, 06 Nov 1994 23:59:60 GMT", "Sun, 06 Nov 1994 8:49:37 GMT", "Sun, 06 Nov 1994 08:49 GMT",
        "Sun, 06 Nov 1994 08:49:37 GMT, Sun, 06 Nov 1994 08:49:37 GMT", "Sunday, 06-Nov-1994 08:49:37 GMT", "Sun, 06 Nov 1994 08-49-37 GMT",
        "Sun, +6 Nov 1994 08:49:37 GMT", "Sun Nov 6 08:49:37 1994", "Funday, 06 Nov 1994 08:49:37 GMT",
    ] {
        assert_eq!(date::parse(text, NOW), None, "{text:?}");
    }
    // What `format` writes, `parse` reads back, across the calendar.
    for t in (0..253_402_300_799i64).step_by(1_234_567).chain([951_782_399, 951_782_400, 1_709_164_800, 253_402_300_799]) {
        assert_eq!(date::parse(&date::format(t), NOW), Some(t), "{t}");
    }
    assert_eq!(date::format(-5), "Thu, 01 Jan 1970 00:00:00 GMT");
    assert_eq!(date::format(i64::MAX), "Fri, 31 Dec 9999 23:59:59 GMT");
}

// ---- validators and preconditions ------------------------------------

fn settled() -> Validators {
    Validators::new(10_000, NOV94, 0, NOW)
}

fn when(secs: i64) -> String {
    date::format(secs)
}

#[test]
fn a_file_changed_a_moment_ago_has_a_weak_etag_and_a_settled_one_a_strong_one() {
    assert_eq!(settled().etag(), format!("\"2710-{NOV94:x}-0\""));
    assert!(Validators::new(5, 1000, 0, 1001).etag().starts_with("W/\""));
    assert!(Validators::new(5, 1000, 0, 1000).etag().starts_with("W/\""));
    assert!(Validators::new(5, 2000, 0, 1000).etag().starts_with("W/\""), "a time ahead of the clock");
    assert!(Validators::new(5, 1000, 0, 1002).etag().starts_with('"'));
    // Length and time, down to the nanosecond, make the tag.
    let tag = |len, secs, nanos| Validators::new(len, secs, nanos, NOW).etag();
    assert_ne!(tag(5, 1000, 0), tag(6, 1000, 0));
    assert_ne!(tag(5, 1000, 0), tag(5, 1001, 0));
    assert_ne!(tag(5, 1000, 0), tag(5, 1000, 1));
    assert_eq!(tag(5, 1000, 7), tag(5, 1000, 7));
    // A date of a file that changed within the last two seconds is not a strong validator.
    let young = Validators::new(10_000, NOV94, 0, NOV94 + 1);
    assert!(!if_range_holds(&when(NOV94), &young, NOV94 + 1));
    assert!(if_range_holds(&when(NOV94), &Validators::new(10_000, NOV94, 0, NOV94 + 2), NOV94 + 2));
}

#[test]
fn a_date_is_a_strong_validator_only_when_the_file_has_no_nanosecond_part() {
    // Two versions, the same length and second, different nanoseconds: `Last-Modified` is the
    // same for both, so it cannot say which one a client holds.
    let (secs, now) = (1000, 1003);
    let first = Validators::new(5, secs, 100_000_000, now);
    let second = Validators::new(5, secs, 900_000_000, now);
    assert_eq!(first.last_modified, second.last_modified);
    assert_ne!(first.etag(), second.etag());
    // The ETag is strong, and the date is not, although the file has settled.
    assert!(!first.etag().starts_with("W/"));
    assert!(!if_range_holds(&when(secs), &second, now));
    // The ETag is still a strong If-Range validator.
    assert!(if_range_holds(&second.etag(), &second, now));
    // A whole second is a strong date once the file has settled.
    assert!(if_range_holds(&when(secs), &Validators::new(5, secs, 0, now), now));
}

#[test]
fn last_modified_is_never_later_than_now_or_before_the_epoch() {
    assert_eq!(Validators::new(1, 5000, 0, 1000).last_modified, 1000);
    assert_eq!(Validators::new(1, -5, 0, 1000).last_modified, 0);
    assert_eq!(Validators::new(1, 500, 0, 1000).last_modified, 500);
}

#[test]
fn entity_tags_are_read_by_the_grammar() {
    let tag = |weak, opaque| Tag { weak, opaque };
    assert_eq!(tags("\"a\""), Some(vec![tag(false, "a")]));
    assert_eq!(tags("W/\"a\", \"b,c\" ,,\"d\""), Some(vec![tag(true, "a"), tag(false, "b,c"), tag(false, "d")]));
    assert_eq!(tags("\"\""), Some(vec![tag(false, "")]));
    assert_eq!(tags(""), Some(vec![]));
    assert_eq!(tags(" , "), Some(vec![]));
    for junk in ["a", "\"a", "\"a\"x", "\"a\" \"b\"", "\"a\"b\"", "w/\"a\"", "W/a", "*", "\"a b\"", "\"a\u{1}\""] {
        assert_eq!(tags(junk), None, "{junk:?}");
    }
}

#[test]
fn etags_compare_strongly_for_if_match_and_if_range_and_weakly_for_if_none_match() {
    let v = settled();
    let e = v.etag();
    let weak = format!("W/{e}");
    let list = format!("\"a,b\", {e}");
    let run = |method: &str, c: Conditions| evaluate(method, &c, &v, NOW);
    let if_match = |s: &str| Conditions { if_match: Some(s.to_string()), ..Conditions::default() };
    let none_match = |s: &str| Conditions { if_none_match: Some(s.to_string()), ..Conditions::default() };
    assert_eq!(run("GET", if_match(&e)), Verdict::Proceed);
    assert_eq!(run("GET", if_match(&list)), Verdict::Proceed);
    assert_eq!(run("GET", if_match("*")), Verdict::Proceed);
    for failing in [weak.as_str(), "\"other\"", "", "junk", "*, *"] {
        assert_eq!(run("GET", if_match(failing)), Verdict::PreconditionFailed, "If-Match: {failing}");
    }
    for matching in [e.as_str(), weak.as_str(), "*", list.as_str()] {
        assert_eq!(run("GET", none_match(matching)), Verdict::NotModified, "If-None-Match: {matching}");
    }
    for passing in ["\"other\"", "", "junk"] {
        assert_eq!(run("GET", none_match(passing)), Verdict::Proceed, "If-None-Match: {passing}");
    }
    // If-Range wants one tag, strongly equal.
    assert!(if_range_holds(&e, &v, NOW));
    for failing in [weak.as_str(), "\"other\"", list.as_str(), "", "*"] {
        assert!(!if_range_holds(failing, &v, NOW), "If-Range: {failing}");
    }
}

#[test]
fn preconditions_are_evaluated_in_the_order_of_13_2_2() {
    let v = settled();
    let e = v.etag();
    let (before, after, same) = (when(NOV94 - 1), when(NOV94 + 100), when(NOV94));
    let twice = format!("{after}, {after}");
    let c = |m: Option<&str>, ius: Option<&str>, inm: Option<&str>, ims: Option<&str>| Conditions {
        if_match: m.map(str::to_string),
        if_unmodified_since: ius.map(str::to_string),
        if_none_match: inm.map(str::to_string),
        if_modified_since: ims.map(str::to_string),
        if_range: None,
    };
    let (failed, not_modified, go) = (Verdict::PreconditionFailed, Verdict::NotModified, Verdict::Proceed);
    let table = [
        // 1. If-Match first: false is 412, whatever else would say.
        ("GET", c(Some("\"x\""), None, Some(&e), None), failed),
        ("GET", c(Some("\"x\""), Some(&same), None, None), failed),
        ("GET", c(Some("*"), None, Some(&e), None), not_modified),
        // 2. If-Unmodified-Since only without If-Match.
        ("GET", c(None, Some(&before), Some(&e), None), failed),
        ("GET", c(Some("*"), Some(&before), None, None), go),
        ("GET", c(None, Some(&same), None, None), go),
        ("GET", c(None, Some("junk"), None, None), go),
        ("GET", c(None, Some(&twice), None, None), go),
        // 3. If-None-Match, which also makes If-Modified-Since moot.
        ("GET", c(None, None, Some("\"x\""), Some(&after)), go),
        ("HEAD", c(None, None, Some(&e), None), not_modified),
        ("PUT", c(None, None, Some(&e), None), failed),
        // 4. If-Modified-Since: equal or later is not modified.
        ("GET", c(None, None, None, Some(&same)), not_modified),
        ("HEAD", c(None, None, None, Some(&after)), not_modified),
        ("GET", c(None, None, None, Some(&before)), go),
        ("GET", c(None, None, None, Some("junk")), go),
        ("GET", c(None, None, None, Some(&twice)), go),
        ("PUT", c(None, None, None, Some(&after)), go),
        ("GET", c(None, None, None, None), go),
    ];
    for (method, conditions, want) in table {
        assert_eq!(evaluate(method, &conditions, &v, NOW), want, "{method} {conditions:?}");
    }
}

#[test]
fn if_range_with_a_date_needs_an_exact_match_while_the_file_is_strong() {
    let v = settled();
    assert!(if_range_holds(&when(NOV94), &v, NOW));
    for failing in [when(NOV94 + 1), when(NOV94 - 1), "junk".to_string(), String::new()] {
        assert!(!if_range_holds(&failing, &v, NOW), "{failing:?}");
    }
}

// ---- ranges ----------------------------------------------------------

fn part(first: u64, last: u64) -> Selection {
    Selection::Partial { first, last }
}

#[test]
fn ranges_pick_the_bytes_the_standard_says() {
    let at = |value: &str| select(value, 10_000);
    for (value, want) in [
        ("bytes=0-499", part(0, 499)),
        ("bytes=500-999", part(500, 999)),
        ("bytes=-500", part(9500, 9999)),
        ("bytes=9500-", part(9500, 9999)),
        ("bytes=0-", part(0, 9999)),
        ("bytes=0-99999", part(0, 9999)),
        ("bytes=9999-9999", part(9999, 9999)),
        ("bytes=-1", part(9999, 9999)),
        ("bytes=-99999", part(0, 9999)),
        ("bytes=0-0", part(0, 0)),
        ("bytes=007-9", part(7, 9)),
        ("bytes= 0-999", part(0, 999)),
        ("bytes=0-999 ", part(0, 999)),
        ("bytes=,0-999,", part(0, 999)),
        ("BYTES=0-9", part(0, 9)),
        ("bytes=10000-", Selection::Unsatisfiable),
        ("bytes=10000-20000", Selection::Unsatisfiable),
        ("bytes=99999-", Selection::Unsatisfiable),
        ("bytes=-0", Selection::Unsatisfiable),
    ] {
        assert_eq!(at(value), want, "{value}");
    }
    // A file of one byte, and none.
    assert_eq!(select("bytes=-5", 1), part(0, 0));
    assert_eq!(select("bytes=1-", 1), Selection::Unsatisfiable);
    assert_eq!(select("bytes=-5", 0), Selection::Whole);
    for value in ["bytes=0-", "bytes=0-0", "bytes=-0"] {
        assert_eq!(select(value, 0), Selection::Unsatisfiable, "{value}");
    }
}

#[test]
fn several_ranges_bad_ranges_and_other_units_get_the_whole_file() {
    for value in [
        "bytes=0-1,5-6", "bytes=0-0,-1", "bytes=0-999, 4500-5499, -1000", "bytes=9-3", "bytes=", "bytes=,", "bytes=-", "bytes=a-b", "bytes=1",
        "bytes=1-2-3", "bytes=0 -5", "bytes=+1-2", "bytes=-5-", "bytes=1-2,x", "items=0-1", "0-1", "", "bytes", "bytes =0-1", "bytes=0x1-2",
        "bytes=\u{663}-5", "bytes=0-1;2-3",
    ] {
        assert_eq!(select(value, 10_000), Selection::Whole, "{value:?}");
    }
}

#[test]
fn numbers_that_overflow_do_not_wrap_or_panic() {
    let at = |value: &str| select(value, 10_000);
    for value in ["bytes=18446744073709551616-", "bytes=18446744073709551615-", "bytes=99999999999999999999999999-"] {
        assert_eq!(at(value), Selection::Unsatisfiable, "{value}");
    }
    assert_eq!(at("bytes=0-18446744073709551616"), part(0, 9999));
    assert_eq!(at("bytes=0-18446744073709551615"), part(0, 9999));
    assert_eq!(at("bytes=-18446744073709551616"), part(0, 9999));
    assert_eq!(at(&format!("bytes={}-", "9".repeat(10_000))), Selection::Unsatisfiable);
    assert_eq!(at(&format!("bytes=-{}", "9".repeat(10_000))), part(0, 9999));
    // The longest possible file.
    assert_eq!(select("bytes=0-", u64::MAX), part(0, u64::MAX - 1));
    assert_eq!(select("bytes=-1", u64::MAX), part(u64::MAX - 1, u64::MAX - 1));
    assert_eq!(select("bytes=18446744073709551615-", u64::MAX), Selection::Unsatisfiable);
}

// ---- content types ---------------------------------------------------

#[test]
fn content_types_come_from_the_last_extension_with_an_honest_default() {
    for (name, want) in [
        ("index.html", "text/html; charset=utf-8"),
        ("INDEX.HTML", "text/html; charset=utf-8"),
        ("a.b.css", "text/css; charset=utf-8"),
        ("app.js", "text/javascript; charset=utf-8"),
        ("data.json", "application/json"),
        ("manifest.webmanifest", "application/manifest+json"),
        ("logo.svg", "image/svg+xml"),
        ("photo.JPG", "image/jpeg"),
        ("font.woff2", "font/woff2"),
        ("a.tar.gz", "application/gzip"),
        ("module.wasm", "application/wasm"),
    ] {
        assert_eq!(content_type(name), want, "{name}");
    }
    for name in ["README", "a.unknownext", "a.", "html", ".html.bak", "a.html.exe", ""] {
        assert_eq!(content_type(name), "application/octet-stream", "{name:?}");
    }
}

// ---- the plan --------------------------------------------------------

fn request(method: &str, path: &str, headers: &[(&str, &str)]) -> Request {
    Request {
        method: method.to_string(),
        path: path.to_string(),
        query: None,
        version: (1, 1),
        headers: headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
    }
}

const META: Meta = Meta { name: "page.html", len: 10_000, secs: NOV94, nanos: 0 };

fn planned(method: &str, headers: &[(&str, &str)]) -> Plan {
    plan(&request(method, "/page.html", headers), &META, NOW)
}

fn field<'a>(plan: &'a Plan, name: &str) -> Option<&'a str> {
    plan.headers.iter().find(|(n, _)| *n == name).map(|(_, v)| v.as_str())
}

#[test]
fn only_get_and_head_are_served_everything_else_is_405_with_allow() {
    for method in ["GET", "HEAD"] {
        assert_eq!(check_method(method), None);
    }
    for method in ["POST", "PUT", "DELETE", "PATCH", "OPTIONS", "TRACE", "CONNECT", "get", "FOO", ""] {
        let refused = check_method(method).unwrap_or_else(|| panic!("{method:?}"));
        assert_eq!((refused.status, field(&refused, "Allow"), refused.body), (405, Some("GET, HEAD"), None), "{method:?}");
    }
}

#[test]
fn a_whole_file_is_200_with_its_type_validators_and_nosniff() {
    let whole = planned("GET", &[]);
    assert_eq!((whole.status, whole.body), (200, Some((0, 10_000))));
    assert_eq!(field(&whole, "Content-Type"), Some("text/html; charset=utf-8"));
    assert_eq!(field(&whole, "X-Content-Type-Options"), Some("nosniff"));
    assert_eq!(field(&whole, "Accept-Ranges"), Some("bytes"));
    assert_eq!(field(&whole, "Last-Modified"), Some("Sun, 06 Nov 1994 08:49:37 GMT"));
    assert_eq!(field(&whole, "ETag"), Some(settled().etag().as_str()));
    assert_eq!(field(&whole, "Content-Range"), None);
    // HEAD says what GET says.
    assert_eq!(planned("HEAD", &[]), whole);
    // An unknown file type is a download, never a page, and an empty file is a whole file.
    let other = plan(&request("GET", "/x", &[]), &Meta { name: "x", len: 0, ..META }, NOW);
    assert_eq!((other.status, other.body, field(&other, "Content-Type")), (200, Some((0, 0)), Some("application/octet-stream")));
}

#[test]
fn one_range_is_206_with_content_range_and_an_unsatisfiable_one_416() {
    let part = planned("GET", &[("Range", "bytes=100-199")]);
    assert_eq!((part.status, part.body), (206, Some((100, 100))));
    assert_eq!(field(&part, "Content-Range"), Some("bytes 100-199/10000"));
    assert_eq!(field(&part, "Content-Type"), Some("text/html; charset=utf-8"));
    assert_eq!(field(&part, "ETag"), Some(settled().etag().as_str()));
    let suffix = planned("GET", &[("Range", "bytes=-500")]);
    assert_eq!((suffix.status, suffix.body), (206, Some((9500, 500))));
    assert_eq!(field(&suffix, "Content-Range"), Some("bytes 9500-9999/10000"));
    let last = planned("GET", &[("Range", "bytes=9999-99999")]);
    assert_eq!((last.body, field(&last, "Content-Range")), (Some((9999, 1)), Some("bytes 9999-9999/10000")));
    let none = planned("GET", &[("Range", "bytes=10000-")]);
    assert_eq!((none.status, none.body), (416, None));
    assert_eq!(none.headers, vec![("Content-Range", "bytes */10000".to_string())]);
}

#[test]
fn several_ranges_are_answered_with_the_whole_file() {
    for value in ["bytes=0-1,5-6", "bytes=9-3", "items=0-1"] {
        let whole = planned("GET", &[("Range", value)]);
        assert_eq!((whole.status, whole.body, field(&whole, "Content-Range")), (200, Some((0, 10_000)), None), "{value}");
    }
    // Two lines of the field are two ranges as well.
    let two = planned("GET", &[("Range", "bytes=0-1"), ("Range", "bytes=5-6")]);
    assert_eq!((two.status, two.body), (200, Some((0, 10_000))));
}

#[test]
fn range_is_for_get_only_and_comes_after_the_preconditions() {
    let e = settled().etag();
    // HEAD has no range (RFC 9110 section 14.2).
    let head = planned("HEAD", &[("Range", "bytes=0-9")]);
    assert_eq!((head.status, head.body, field(&head, "Content-Range")), (200, Some((0, 10_000)), None));
    // A 304 or a 412 comes first.
    let unchanged = planned("GET", &[("Range", "bytes=0-9"), ("If-None-Match", &e)]);
    assert_eq!((unchanged.status, unchanged.body, field(&unchanged, "Content-Range")), (304, None, None));
    assert_eq!(unchanged.headers, vec![("ETag", e.clone()), ("Last-Modified", when(NOV94))]);
    let failed = planned("GET", &[("Range", "bytes=0-9"), ("If-Match", "\"x\"")]);
    assert_eq!((failed.status, failed.body, failed.headers.len()), (412, None, 0));
    // The same for a range nobody can satisfy.
    assert_eq!(planned("GET", &[("Range", "bytes=10000-"), ("If-None-Match", &e)]).status, 304);
    // If-Range: a match lets the range through, a mismatch gives the whole file.
    let resumed = planned("GET", &[("Range", "bytes=0-9"), ("If-Range", &e)]);
    assert_eq!((resumed.status, resumed.body), (206, Some((0, 10))));
    let dated = planned("GET", &[("Range", "bytes=0-9"), ("If-Range", &when(NOV94))]);
    assert_eq!(dated.status, 206);
    let older = when(NOV94 - 5);
    for stale in ["\"old\"", older.as_str(), "junk"] {
        let whole = planned("GET", &[("Range", "bytes=0-9"), ("If-Range", stale)]);
        assert_eq!((whole.status, whole.body), (200, Some((0, 10_000))), "If-Range: {stale}");
    }
    // Without a Range, If-Range is ignored.
    assert_eq!(planned("GET", &[("If-Range", "\"old\"")]).status, 200);
}

// ---- the file system -------------------------------------------------

/// A folder of its own under the temporary folder, removed afterwards.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("files-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir_all(&path).unwrap();
        Dir(path)
    }

    fn write(&self, name: &str, content: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    /// The folder to serve: `site/` inside, so that `..` has somewhere to go.
    fn site(&self) -> Files {
        fs::create_dir_all(self.0.join("site")).unwrap();
        Files::new(self.0.join("site"), "").unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Sets the modification time of a file to a day in 2020.
fn make_old(path: &PathBuf) {
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(1_577_836_800)).unwrap();
}

fn get(files: &Files, path: &str) -> Response {
    files.respond(&request("GET", path, &[]))
}

/// The pieces of a streamed body, up to the error that cut it.
fn pieces(response: &Response) -> Vec<std::io::Result<Vec<u8>>> {
    let mut out = Vec::new();
    while let Some(piece) = response.next_piece() {
        let failed = piece.is_err();
        out.push(piece);
        if failed {
            break;
        }
    }
    out
}

fn body(response: &Response) -> Vec<u8> {
    pieces(response).into_iter().flat_map(|piece| piece.expect("no error")).collect()
}

#[test]
fn a_file_is_sent_in_pieces_and_never_read_whole() {
    let dir = Dir::new();
    let content: Vec<u8> = (0..3 * 1024 * 1024 + 17).map(|i| (i % 251) as u8).collect();
    dir.write("site/big.bin", &content);
    let response = get(&dir.site(), "/big.bin");
    assert_eq!(response.status, 200);
    assert_eq!(response.promised_length(), Some(content.len() as u64));
    assert!(response.body.is_empty() && response.is_streamed());
    let all = pieces(&response);
    assert!(all.len() >= content.len() / PIECE, "{} pieces", all.len());
    assert!(all.iter().all(|piece| piece.as_ref().is_ok_and(|p| !p.is_empty() && p.len() <= PIECE)));
    let joined: Vec<u8> = all.into_iter().flat_map(Result::unwrap).collect();
    assert!(joined == content, "the pieces are the file");
}

#[test]
fn a_file_that_shrinks_while_it_is_sent_is_an_error_and_one_that_grows_is_cut_at_its_length() {
    let dir = Dir::new();
    let path = dir.write("site/shrinks.bin", &vec![7u8; 300_000]);
    let response = get(&dir.site(), "/shrinks.bin");
    assert_eq!(response.promised_length(), Some(300_000));
    fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(1000).unwrap();
    let rest = pieces(&response);
    let error = rest.last().unwrap().as_ref().unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::UnexpectedEof);
    // What was there is sent, then the error.
    let sent: usize = rest.iter().filter_map(|piece| piece.as_ref().ok()).map(Vec::len).sum();
    assert_eq!(sent, 1000);
    // Nothing follows an error.
    assert!(response.next_piece().is_none());

    let path = dir.write("site/grows.bin", &vec![1u8; 100_000]);
    let response = get(&dir.site(), "/grows.bin");
    fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(&vec![2u8; 50_000]).unwrap();
    let sent = body(&response);
    assert_eq!((sent.len(), sent.iter().all(|b| *b == 1)), (100_000, true));
}

#[test]
fn directories_and_missing_files_are_404_and_a_path_ending_in_a_slash_is_its_index() {
    let dir = Dir::new();
    dir.write("site/d/index.html", b"<p>d</p>");
    dir.write("site/d/other.txt", b"o");
    dir.write("site/index.html", b"<p>root</p>");
    let files = dir.site();
    assert_eq!(body(&get(&files, "/d/")), b"<p>d</p>");
    assert_eq!(body(&get(&files, "/")), b"<p>root</p>");
    for path in ["/d", "/missing", "/d/missing.txt", "/d/other.txt/x", "/d/other.txt/", "/%ff"] {
        let want = if path == "/%ff" { 400 } else { 404 };
        let response = get(&files, path);
        assert_eq!(response.status, want, "{path}");
        assert!(response.promised_length().is_none(), "{path}");
    }
    // A folder without an index is not listed.
    fs::create_dir_all(dir.0.join("site/empty")).unwrap();
    assert_eq!(get(&files, "/empty/").status, 404);
    // The method is checked before the path.
    assert_eq!(files.respond(&request("POST", "/missing", &[])).status, 405);
}

// Unix only: a file is made unreadable with `chmod 000`. Windows has no such mode (it takes an access
// list, set through `icacls` or the security API), and a read-only file is still readable there.
#[test]
#[cfg(unix)]
fn a_file_that_may_not_be_read_is_403() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Dir::new();
    let path = dir.write("site/secret.txt", b"s");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::File::open(&path).is_ok() {
        return; // running as root: nothing is forbidden
    }
    assert_eq!(get(&dir.site(), "/secret.txt").status, 403);
}

/// Makes a symbolic link at `link` that points to `target` (a relative target is read from the
/// folder of the link). `false` when the system says no: on Windows a link needs the privilege
/// `SeCreateSymbolicLinkPrivilege` (or developer mode), which a test can't count on.
fn symlink(target: &str, link: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).unwrap();
        true
    }
    #[cfg(windows)]
    {
        // A relative target must use backslashes there, and the call must know a folder from a file.
        let target = target.replace('/', "\\");
        let is_dir = link.parent().unwrap().join(&target).is_dir() || std::path::Path::new(&target).is_dir();
        let made = if is_dir { std::os::windows::fs::symlink_dir(&target, link) } else { std::os::windows::fs::symlink_file(&target, link) };
        match made {
            Ok(()) => true,
            // ERROR_PRIVILEGE_NOT_HELD, whose number Rattle's `std` turns into Linux's `EPERM`.
            Err(e) if e.raw_os_error() == Some(1314) || e.kind() == std::io::ErrorKind::PermissionDenied => false,
            Err(e) => panic!("cannot make a link: {e}"),
        }
    }
}

#[test]
fn a_link_that_leads_out_of_the_folder_is_not_followed_and_one_that_stays_in_is() {
    let dir = Dir::new();
    dir.write("outside/secret.txt", b"secret");
    dir.write("outside/index.html", b"<p>outside</p>");
    dir.write("site/inside/real.txt", b"real");
    dir.write("site/inside/index.html", b"<p>inside</p>");
    let links = [
        (dir.0.join("outside").to_str().unwrap().to_string(), "site/out"),
        ("../outside/secret.txt".to_string(), "site/relative.txt"),
        (dir.0.join("outside/secret.txt").to_str().unwrap().to_string(), "site/absolute.txt"),
        ("inside/real.txt".to_string(), "site/in.txt"),
        ("inside".to_string(), "site/folder"),
    ];
    for (target, name) in &links {
        if !symlink(target, &dir.0.join(name)) {
            return; // Windows without the privilege: the Unix run of this test covers the rule
        }
    }
    let files = dir.site();
    for path in ["/out/secret.txt", "/relative.txt", "/absolute.txt", "/out/", "/out"] {
        assert_eq!(get(&files, path).status, 404, "{path}");
    }
    assert_eq!(body(&get(&files, "/in.txt")), b"real");
    assert_eq!(body(&get(&files, "/folder/real.txt")), b"real");
    // The redirect from /folder to /folder/ obeys the same rule: a link that
    // leads out is 404 even when the folder outside holds an `index.html`, and
    // a link that stays inside redirects like any folder with an index.
    let redirected = dir.site().redirect(true);
    for path in ["/out", "/out/"] {
        let response = get(&redirected, path);
        assert_eq!((response.status, field_of(&response, "Location")), (404, None), "{path}");
    }
    let response = get(&redirected, "/folder");
    assert_eq!((response.status, field_of(&response, "Location")), (301, Some("/folder/")));
}

#[test]
fn a_link_inside_the_folder_cannot_reach_a_hidden_file() {
    let dir = Dir::new();
    dir.write("site/.git/config", b"token");
    dir.write("site/.git/index.html", b"<p>hidden index</p>");
    dir.write("site/.well-known/ok.txt", b"ok");
    if !symlink(".git/config", &dir.0.join("site/config.txt")) || !symlink(".git", &dir.0.join("site/repo")) {
        return; // Windows without the privilege to make links
    }
    let files = dir.site();
    assert_eq!(get(&files, "/config.txt").status, 404);
    assert_eq!(get(&files, "/repo/config").status, 404);
    // Where dotfiles are served, they are served through links too.
    assert_eq!(body(&dir.site().serve_dotfiles(true).respond(&request("GET", "/config.txt", &[]))), b"token");
    assert_eq!(body(&get(&files, "/.well-known/ok.txt")), b"ok");
    // The redirect from /folder to /folder/ obeys the same rule: with dotfiles
    // off, a link to a hidden folder that holds an `index.html` is 404, never
    // a 301 to it; with dotfiles served, the redirect fires like for any folder.
    let redirected = dir.site().redirect(true);
    for path in ["/repo", "/repo/"] {
        let response = get(&redirected, path);
        assert_eq!((response.status, field_of(&response, "Location")), (404, None), "{path}");
    }
    let served = dir.site().serve_dotfiles(true).redirect(true);
    let response = get(&served, "/repo");
    assert_eq!((response.status, field_of(&response, "Location")), (301, Some("/repo/")));
}

/// A junction is the Windows link that needs no privilege (`mklink /J`, a folder only), so this one
/// runs on every Windows machine: a junction that leads out of the folder is not followed.
#[cfg(windows)]
#[test]
fn a_junction_that_leads_out_of_the_folder_is_not_followed_and_one_that_stays_in_is() {
    let dir = Dir::new();
    dir.write("outside/secret.txt", b"secret");
    dir.write("site/inside/real.txt", b"real");
    dir.write("site/.git/config", b"token");
    for (target, name) in [("outside", "site/out"), ("site/inside", "site/folder"), ("site/.git", "site/repo")] {
        let made = std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(dir.0.join(name.replace('/', "\\"))).arg(dir.0.join(target.replace('/', "\\"))).output().unwrap();
        // `mklink` reads a `/` as a switch, so the names get backslashes.
        assert!(made.status.success(), "mklink /J failed: {}{}", String::from_utf8_lossy(&made.stdout), String::from_utf8_lossy(&made.stderr));
    }
    let files = dir.site();
    for path in ["/out/secret.txt", "/out/", "/out", "/repo/config"] {
        assert_eq!(get(&files, path).status, 404, "{path}");
    }
    assert_eq!(body(&get(&files, "/folder/real.txt")), b"real");
}

#[test]
fn a_folder_and_a_prefix_are_checked_when_files_are_made() {
    let dir = Dir::new();
    let file = dir.write("a.txt", b"a");
    assert!(Files::new(&dir.0, "").is_ok() && Files::new(&dir.0, "/static").is_ok() && Files::new(&dir.0, "/a/b").is_ok());
    assert!(Files::new(&file, "").is_err(), "a file is not a folder");
    assert!(Files::new(dir.0.join("missing"), "").is_err());
    for prefix in ["static", "/static/", "/", "/a%20b", "/a?b", "/a#b", "/c:"] {
        assert!(Files::new(&dir.0, prefix).is_err(), "{prefix}");
    }
}

// ---- over a real socket ----------------------------------------------

fn start(files: Files) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let router = files.mount(Router::new());
    std::thread::spawn(move || server::serve(listener, router));
    address
}

/// One request, one answer: the head, and the body bytes after it.
fn fetch(address: SocketAddr, method: &str, path: &str, headers: &str) -> (String, Vec<u8>) {
    let mut stream = TcpStream::connect(address).unwrap();
    write!(stream, "{method} {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n{headers}\r\n").unwrap();
    let mut out = Vec::new();
    stream.read_to_end(&mut out).unwrap();
    let end = out.windows(4).position(|w| w == b"\r\n\r\n").expect("a head") + 4;
    (String::from_utf8(out[..end].to_vec()).unwrap(), out[end..].to_vec())
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().skip(1).find_map(|line| {
        let (n, v) = line.split_once(": ")?;
        n.eq_ignore_ascii_case(name).then_some(v)
    })
}

#[test]
fn files_are_served_over_a_real_socket_with_etag_range_and_conditions() {
    let dir = Dir::new();
    let text = dir.write("site/hello.txt", b"0123456789abcdefghij");
    make_old(&text);
    dir.write("site/sub/deep/page.html", b"<p>deep</p>");
    dir.write("site/sub/index.html", b"<p>index</p>");
    dir.write("secret.txt", b"outside the folder");
    let address = start(Files::new(dir.0.join("site"), "/static").unwrap());

    let (head, got) = fetch(address, "GET", "/static/hello.txt", "");
    assert!(head.starts_with("HTTP/1.1 200 OK\r\n"), "{head}");
    assert_eq!(got, b"0123456789abcdefghij");
    let etag = header(&head, "ETag").expect("an ETag").to_string();
    assert!(etag.starts_with('"') && etag.ends_with('"'), "a file that rested has a strong tag: {etag}");
    assert_eq!(header(&head, "Content-Length"), Some("20"));
    assert_eq!(header(&head, "Content-Type"), Some("text/plain; charset=utf-8"));
    assert_eq!(header(&head, "X-Content-Type-Options"), Some("nosniff"));
    assert_eq!(header(&head, "Accept-Ranges"), Some("bytes"));
    assert_eq!(header(&head, "Last-Modified"), Some("Wed, 01 Jan 2020 00:00:00 GMT"));
    assert!(header(&head, "Date").is_some_and(|d| date::parse(d, NOW).is_some()));
    assert!(!head.contains("Transfer-Encoding"));

    // HEAD: the same head, and no body.
    let (head_only, nothing) = fetch(address, "HEAD", "/static/hello.txt", "");
    assert!(nothing.is_empty() && header(&head_only, "Content-Length") == Some("20") && header(&head_only, "ETag") == Some(etag.as_str()));

    // Unchanged: 304 with the validators and no body.
    let (head, nothing) = fetch(address, "GET", "/static/hello.txt", &format!("If-None-Match: {etag}\r\n"));
    assert!(head.starts_with("HTTP/1.1 304 Not Modified\r\n") && nothing.is_empty(), "{head}");
    assert_eq!(header(&head, "ETag"), Some(etag.as_str()));
    assert!(header(&head, "Content-Length").is_none() && header(&head, "Last-Modified").is_some());
    let (head, _) = fetch(address, "GET", "/static/hello.txt", "If-Modified-Since: Wed, 01 Jan 2020 00:00:00 GMT\r\n");
    assert!(head.starts_with("HTTP/1.1 304"), "{head}");

    // One range: 206 with exactly those bytes; resumed with If-Range; unsatisfiable: 416.
    let (head, got) = fetch(address, "GET", "/static/hello.txt", "Range: bytes=2-5\r\n");
    assert!(head.starts_with("HTTP/1.1 206 Partial Content\r\n"), "{head}");
    assert_eq!((got.as_slice(), header(&head, "Content-Range")), (&b"2345"[..], Some("bytes 2-5/20")));
    assert_eq!(header(&head, "Content-Length"), Some("4"));
    let (head, got) = fetch(address, "GET", "/static/hello.txt", &format!("Range: bytes=-3\r\nIf-Range: {etag}\r\n"));
    assert_eq!((head.starts_with("HTTP/1.1 206"), got.as_slice()), (true, &b"hij"[..]));
    let (head, got) = fetch(address, "GET", "/static/hello.txt", "Range: bytes=20-\r\n");
    assert!(head.starts_with("HTTP/1.1 416 Range Not Satisfiable\r\n") && header(&head, "Content-Range") == Some("bytes */20"), "{head}");
    assert_eq!(got, b"range not satisfiable");

    // A folder deep down, an index, and what is not served.
    assert_eq!(fetch(address, "GET", "/static/sub/deep/page.html", "").1, b"<p>deep</p>");
    assert_eq!(fetch(address, "GET", "/static/sub/", "").1, b"<p>index</p>");
    assert!(fetch(address, "GET", "/static/nothing.txt", "").0.starts_with("HTTP/1.1 404"));
    assert!(fetch(address, "GET", "/hello.txt", "").0.starts_with("HTTP/1.1 404"), "not under the prefix");
    for path in ["/static/../secret.txt", "/static/%2e%2e/secret.txt", "/static/..%2fsecret.txt", "/static/sub/../../secret.txt"] {
        let (head, got) = fetch(address, "GET", path, "");
        assert!(head.starts_with("HTTP/1.1 404") && !String::from_utf8_lossy(&got).contains("outside"), "{path}: {head}");
    }
    // Not a method for a file: `server` answers for the routes it has.
    let (head, _) = fetch(address, "POST", "/static/hello.txt", "Content-Length: 0\r\n");
    assert!(head.starts_with("HTTP/1.1 405") && header(&head, "Allow") == Some("GET"), "{head}");
}

#[test]
fn a_file_that_shrinks_on_the_wire_gives_fewer_bytes_than_its_length_and_a_closed_connection() {
    let dir = Dir::new();
    let path = dir.write("site/big.bin", b"");
    let size: u64 = 64 * 1024 * 1024;
    fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(size).unwrap();
    let address = start(dir.site());
    let mut stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    write!(stream, "GET /big.bin HTTP/1.1\r\nHost: test\r\n\r\n").unwrap();
    // The head is out only when the first piece was read.
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0u8];
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap();
    assert!(head.starts_with("HTTP/1.1 200 OK\r\n") && header(&head, "Content-Length") == Some("67108864"), "{head}");
    // The server cannot have sent it all: nobody has read it. Cut the file short.
    fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(1000).unwrap();
    let mut rest = Vec::new();
    stream.read_to_end(&mut rest).expect("the connection ends instead of hanging");
    assert!((rest.len() as u64) < size, "{} of {size}", rest.len());
}

#[test]
fn an_immutable_folder_says_so_on_each_answer_with_the_file_and_only_there() {
    let dir = Dir::new();
    dir.write("site/app.0123456789abcdef.js", b"export const x = 1;");
    let plain = dir.site();
    let ok = get(&plain, "/app.0123456789abcdef.js");
    assert_eq!((ok.status, field_of(&ok, "Cache-Control")), (200, None), "not by default");
    let files = dir.site().immutable(true);
    let ok = get(&files, "/app.0123456789abcdef.js");
    assert_eq!((ok.status, field_of(&ok, "Cache-Control")), (200, Some(serve::IMMUTABLE)));
    let etag = field_of(&ok, "ETag").unwrap().to_string();
    let unchanged = files.respond(&request("GET", "/app.0123456789abcdef.js", &[("If-None-Match", &etag)]));
    assert_eq!((unchanged.status, field_of(&unchanged, "Cache-Control")), (304, Some(serve::IMMUTABLE)));
    let part = files.respond(&request("GET", "/app.0123456789abcdef.js", &[("Range", "bytes=0-5")]));
    assert_eq!((part.status, field_of(&part, "Cache-Control")), (206, Some(serve::IMMUTABLE)));
    let head = files.respond(&request("HEAD", "/app.0123456789abcdef.js", &[]));
    assert_eq!((head.status, field_of(&head, "Cache-Control")), (200, Some(serve::IMMUTABLE)));
    // A missing file may appear later, and an error may go away.
    for (path, status) in [("/app.js", 404), ("/%ff", 400)] {
        let response = get(&files, path);
        assert_eq!((response.status, field_of(&response, "Cache-Control")), (status, None), "{path}");
    }
    let refused = files.respond(&request("DELETE", "/app.0123456789abcdef.js", &[]));
    assert_eq!((refused.status, field_of(&refused, "Cache-Control")), (405, None));
    let failed = files.respond(&request("GET", "/app.0123456789abcdef.js", &[("If-Match", "\"other\"")]));
    assert_eq!((failed.status, field_of(&failed, "Cache-Control")), (412, None));
}

// ---- the redirect from /folder to /folder/ ---------------------------

#[test]
fn a_folder_with_an_index_redirects_to_its_slash_form_when_redirect_is_on() {
    let dir = Dir::new();
    dir.write("site/d/index.html", b"<p>d</p>");
    dir.write("site/index.html", b"<p>root</p>");
    let plain = dir.site();
    // Without the option, the slash-less form is 404, as before.
    assert_eq!(get(&plain, "/d").status, 404);
    let files = dir.site().redirect(true);
    // The folder with an index redirects.
    let response = get(&files, "/d");
    assert_eq!(response.status, 301);
    assert_eq!(field_of(&response, "Location"), Some("/d/"));
    // The slash form still serves the index.
    assert_eq!(body(&get(&files, "/d/")), b"<p>d</p>");
    // The root folder: `/` already ends in a slash, so no redirect.
    assert_eq!(body(&get(&files, "/")), b"<p>root</p>");
    // A folder without an index is still 404.
    fs::create_dir_all(dir.0.join("site/empty")).unwrap();
    assert_eq!(get(&files, "/empty").status, 404);
    // A file is not a folder: no redirect.
    dir.write("site/a.txt", b"a");
    assert_eq!(get(&files, "/a.txt").status, 200);
    // HEAD redirects too.
    let head = files.respond(&request("HEAD", "/d", &[]));
    assert_eq!((head.status, field_of(&head, "Location")), (301, Some("/d/")));
}

#[test]
fn the_redirect_keeps_the_query_and_never_points_outside_the_site() {
    let dir = Dir::new();
    dir.write("site/d/index.html", b"<p>d</p>");
    let files = dir.site().redirect(true);
    // A query is kept.
    let request = Request {
        method: "GET".to_string(),
        path: "/d".to_string(),
        query: Some("a=1&b=2".to_string()),
        version: (1, 1),
        headers: Vec::new(),
    };
    let response = files.respond(&request);
    assert_eq!(response.status, 301);
    assert_eq!(field_of(&response, "Location"), Some("/d/?a=1&b=2"));
    // The location is the same path with a slash added: it always starts
    // with a single slash, never `//host`.
    assert!(field_of(&response, "Location").unwrap().starts_with('/'));
    assert!(!field_of(&response, "Location").unwrap().starts_with("//"));
}

#[test]
fn the_redirect_works_under_a_prefix() {
    let dir = Dir::new();
    dir.write("site/sub/index.html", b"<p>sub</p>");
    let files = Files::new(dir.0.join("site"), "/static").unwrap().redirect(true);
    let response = get(&files, "/static/sub");
    assert_eq!(response.status, 301);
    assert_eq!(field_of(&response, "Location"), Some("/static/sub/"));
    // A path outside the prefix is not routed here.
    assert_eq!(get(&files, "/sub").status, 404);
}

#[test]
fn redirect_does_not_reveal_a_hidden_folder() {
    let dir = Dir::new();
    dir.write("site/.hidden/index.html", b"<p>secret</p>");
    let files = dir.site().redirect(true);
    // A hidden folder is 404, not a redirect: the answer must not say whether
    // it exists, and with `redirect(true)` it must not redirect to it either.
    // `path::resolve` refuses a hidden first name before the redirect branch is
    // reached, so this test covers that refusal; the branch's own rule for a
    // hidden folder reached through a link is covered by
    // `a_link_inside_the_folder_cannot_reach_a_hidden_file`.
    let response = get(&files, "/.hidden");
    assert_eq!(response.status, 404);
    assert_eq!(field_of(&response, "Location"), None);
    // The slash form is 404 too.
    assert_eq!(get(&files, "/.hidden/").status, 404);
}

// Unix only: a symbolic link needs no privilege there, and the rule is the
// same on every system, so the Unix run covers it.
#[test]
#[cfg(unix)]
fn redirect_does_not_follow_a_link_that_leads_out() {
    let dir = Dir::new();
    // `site/` must exist before the link is made. The folder outside holds no
    // `index.html`: a build that followed links out of the folder would still
    // answer 404 for both forms (no index to redirect to, none to serve), so
    // this test passes there too. The branch's own rule — a link out is 404
    // even when the folder outside holds an `index.html` — is covered by
    // `a_link_that_leads_out_of_the_folder_is_not_followed_and_one_that_stays_in_is`.
    fs::create_dir_all(dir.0.join("site")).unwrap();
    fs::create_dir_all(dir.0.join("outside")).unwrap();
    std::os::unix::fs::symlink(dir.0.join("outside"), dir.0.join("site/out")).unwrap();
    let files = dir.site().redirect(true);
    // A link that leads out of the served folder is 404, not a redirect: the
    // redirect must not point at a folder outside the site.
    let response = get(&files, "/out");
    assert_eq!(response.status, 404);
    assert_eq!(field_of(&response, "Location"), None);
    // The slash form is 404 too.
    assert_eq!(get(&files, "/out/").status, 404);
}

/// The value of the field `name` of `response`.
fn field_of<'a>(response: &'a Response, name: &str) -> Option<&'a str> {
    response.headers().iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

mod listing;
mod location;
mod redirect;

#[test]
fn no_part_of_the_file_server_can_panic_by_construction() {
    // A program built with Rattle aborts on a panic, so a path or a conditional field that a client sent must not have a way to one.
    for (file, source) in [
        ("condition.rs", include_str!("condition.rs")),
        ("date.rs", include_str!("date.rs")),
        ("lib.rs", include_str!("lib.rs")),
        ("listing.rs", include_str!("listing.rs")),
        ("location.rs", include_str!("location.rs")),
        ("mime.rs", include_str!("mime.rs")),
        ("path.rs", include_str!("path.rs")),
        ("plan.rs", include_str!("plan.rs")),
        ("range.rs", include_str!("range.rs")),
        ("serve.rs", include_str!("serve.rs")),
    ] {
        let found = no_panic::sites(source);
        assert!(found.is_empty(), "{file} can panic here: {found:?}");
    }
}
