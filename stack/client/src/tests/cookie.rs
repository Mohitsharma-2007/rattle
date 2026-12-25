//! The properties the `cookie` module doc claims: the storage model of
//! RFC 6265bis, on a jar with a clock the test moves.

use crate::cookie::{Cookie, Jar, Limits};
use crate::public_suffix::PublicSuffixList;
use super::public_suffix::whole;
use std::sync::Arc;

const NOW: u64 = 1_000_000;

fn new_jar() -> Jar {
    Jar::new(Limits::default())
}

fn small() -> Jar {
    Jar::new(Limits { per_host: 2, total: 3 })
}

// Storing and sending a host-only cookie.

#[test]
fn a_cookie_without_domain_is_sent_only_to_the_exact_host() {
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["sid=abc"]);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW), Some("sid=abc".to_string()));
    // Not to a subdomain, not to a sibling, not to another host.
    assert_eq!(jar.cookie_header("www.example.com", "/", false, NOW), None);
    assert_eq!(jar.cookie_header("other.com", "/", false, NOW), None);
    // The host is matched without regard to case.
    assert_eq!(jar.cookie_header("EXAMPLE.COM", "/", false, NOW), Some("sid=abc".to_string()));
}

#[test]
fn a_cookie_is_stored_from_each_set_cookie_field() {
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["a=1", "b=2", "c=3"]);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW), Some("a=1; b=2; c=3".to_string()));
    assert_eq!(jar.cookies().len(), 3);
}

// The Domain attribute.

#[test]
fn a_domain_attribute_shares_the_cookie_with_subdomains() {
    let mut jar = new_jar();
    jar.store("www.example.com", "/", false, NOW, &["sid=abc; Domain=example.com"]);
    // The exact host and its subdomains get it.
    assert_eq!(jar.cookie_header("www.example.com", "/", false, NOW), Some("sid=abc".to_string()));
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW), Some("sid=abc".to_string()));
    assert_eq!(jar.cookie_header("a.b.example.com", "/", false, NOW), Some("sid=abc".to_string()));
    // Not a sibling or a suffix that is not a dot-boundary.
    assert_eq!(jar.cookie_header("notexample.com", "/", false, NOW), None);
    assert_eq!(jar.cookie_header("example.com.evil.com", "/", false, NOW), None);
}

#[test]
fn a_domain_attribute_must_cover_the_request_host() {
    // A Domain that does not domain-match the request host is refused.
    let mut jar = new_jar();
    jar.store("www.example.com", "/", false, NOW, &["sid=abc; Domain=other.com"]);
    assert_eq!(jar.cookies().len(), 0);
    // A Domain that is a suffix but not at a dot boundary is refused.
    jar.store("www.example.com", "/", false, NOW, &["sid=abc; Domain=mple.com"]);
    assert_eq!(jar.cookies().len(), 0);
    // A leading dot is ignored, and the domain is matched without case.
    jar.store("WWW.Example.COM", "/", false, NOW, &["sid=abc; Domain=.EXAMPLE.com"]);
    assert_eq!(jar.cookies().len(), 1);
    assert_eq!(jar.cookie_header("www.example.com", "/", false, NOW), Some("sid=abc".to_string()));
}

#[test]
fn a_single_label_domain_is_refused_no_public_suffix_list() {
    // Without a public suffix list, a Domain that is a single label such as
    // `com` cannot be told from a public suffix and is refused.
    let mut jar = new_jar();
    jar.store("www.example.com", "/", false, NOW, &["sid=abc; Domain=com"]);
    assert_eq!(jar.cookies().len(), 0);
    jar.store("www.example.com", "/", false, NOW, &["sid=abc; Domain=localhost"]);
    assert_eq!(jar.cookies().len(), 0);
    // A domain with a dot is not a single label.
    jar.store("www.example.com", "/", false, NOW, &["sid=abc; Domain=example.com"]);
    assert_eq!(jar.cookies().len(), 1);
}

#[test]
fn a_domain_attribute_with_an_empty_label_is_refused() {
    let mut jar = new_jar();
    jar.store("a..com", "/", false, NOW, &["sid=abc; Domain=..com"]);
    jar.store("a.b..com", "/", false, NOW, &["sid=abc; Domain=b..com"]);
    assert_eq!(jar.cookies().len(), 0);
}

#[test]
fn a_domain_attribute_that_ends_in_a_dot_is_refused() {
    // `com.` holds a dot, so without a check it would pass the single-label
    // rule and domain-match every host under `com`, the trailing-dot ones
    // included (`bank.com.` resolves to `bank.com` and is a valid URL here).
    let mut jar = new_jar();
    jar.store("evil.com.", "/", false, NOW, &["sid=abc; Domain=com."]);
    assert_eq!(jar.cookies().len(), 0);
    // A longer domain, and a leading dot before a trailing one, are refused
    // too; both would domain-match the trailing-dot request host.
    jar.store("www.example.com.", "/", false, NOW, &["sid=abc; Domain=example.com."]);
    assert_eq!(jar.cookies().len(), 0);
    jar.store("evil.com.", "/", false, NOW, &["sid=abc; Domain=.com."]);
    assert_eq!(jar.cookies().len(), 0);
    // The same name without the trailing dot is stored.
    jar.store("www.example.com", "/", false, NOW, &["sid=abc; Domain=example.com"]);
    assert_eq!(jar.cookies().len(), 1);
}

#[test]
fn an_empty_domain_attribute_is_ignored() {
    // RFC 6265bis section 5.2.3: an empty attribute-value means the
    // attribute is ignored, so the cookie is stored host-only, like
    // `Domain` with no `=` at all.
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["sid=abc; Domain="]);
    assert_eq!(jar.cookies().len(), 1);
    let cookie = &jar.cookies()[0];
    assert!(cookie.host_only);
    assert_eq!(cookie.domain, "example.com");
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW), Some("sid=abc".to_string()));
    assert_eq!(jar.cookie_header("www.example.com", "/", false, NOW), None);
}

#[test]
fn an_ip_address_cannot_have_a_domain_attribute() {
    let mut jar = new_jar();
    jar.store("127.0.0.1", "/", false, NOW, &["sid=abc; Domain=127.0.0.1"]);
    assert_eq!(jar.cookies().len(), 0);
    // Without a Domain attribute, an IP host is a normal host-only cookie.
    jar.store("127.0.0.1", "/", false, NOW, &["sid=abc"]);
    assert_eq!(jar.cookie_header("127.0.0.1", "/", false, NOW), Some("sid=abc".to_string()));
    assert_eq!(jar.cookie_header("127.0.0.2", "/", false, NOW), None);
}

// The public suffix list.

/// Rules in the format of the published list; `cloud.example.com` stands for
/// a service that gives each customer a name (`s3.amazonaws.com`).
const SUFFIXES: &str = "com\nuk\nco.uk\ncloud.example.com\n*.ck\n!www.ck\n";

fn suffixes(rules: &str) -> Arc<PublicSuffixList> {
    Arc::new(PublicSuffixList::parse(&whole(rules)).unwrap())
}

fn jar_with_suffixes() -> Jar {
    let mut jar = new_jar();
    jar.set_public_suffixes(suffixes(SUFFIXES));
    jar
}

/// What `jar` keeps of a cookie that `host` sets over https with `Domain=domain`:
/// nothing, or the domain and whether it is for the exact host only.
fn kept(mut jar: Jar, host: &str, domain: &str) -> Option<(String, bool)> {
    jar.store(host, "/", true, NOW, &[&format!("sid=abc; Domain={domain}")]);
    jar.cookies().first().map(|c| (c.domain.clone(), c.host_only))
}

#[test]
fn without_a_public_suffix_list_a_domain_with_a_dot_is_accepted() {
    let mut jar = new_jar();
    jar.store("evil.co.uk", "/", true, NOW, &["sid=evil; Domain=co.uk"]);
    assert_eq!(jar.cookie_header("bank.co.uk", "/", true, NOW), Some("sid=evil".to_string()));
    // The host itself too: the cookie is for all that is under it.
    assert_eq!(kept(new_jar(), "co.uk", "co.uk"), Some(("co.uk".to_string(), false)));
}

#[test]
fn a_public_suffix_is_refused_as_the_domain_of_a_cookie() {
    let refused = [
        ("evil.co.uk", "co.uk"),
        ("a.evil.co.uk", "co.uk"),
        ("evil.co.uk", ".co.uk"),
        ("Evil.CO.uk", "Co.Uk"),
        ("evil.any.ck", "any.ck"),
        ("evil.cloud.example.com", "cloud.example.com"),
    ];
    for (host, domain) in refused {
        assert!(kept(new_jar(), host, domain).is_some(), "Domain={domain} from {host}, no list");
        assert_eq!(kept(jar_with_suffixes(), host, domain), None, "Domain={domain} from {host}");
    }
    let shared = [
        ("www.shop.co.uk", "shop.co.uk"),
        ("shop.co.uk", "shop.co.uk"),
        ("WWW.Shop.co.UK", ".SHOP.co.uk"),
        ("a.shop.any.ck", "shop.any.ck"),
        ("a.www.ck", "www.ck"),
        ("a.my.cloud.example.com", "my.cloud.example.com"),
        // No host name by the rules, but one that a URL here may have.
        ("a_b.shop.co.uk", "shop.co.uk"),
        // A name that the list does not have: its last label is the suffix.
        ("a.api.internal", "api.internal"),
    ];
    for (host, domain) in shared {
        let name = domain.trim_start_matches('.').to_lowercase();
        assert_eq!(kept(jar_with_suffixes(), host, domain), Some((name, false)), "Domain={domain} from {host}");
    }
}

#[test]
fn a_domain_above_the_public_suffix_of_the_host_is_refused() {
    // `example.com` and `jobs.example.com` are no public suffixes, and a
    // cookie for them would still reach every customer of the service.
    let list = "com\ncloud.example.com\n*.jobs.example.com\n";
    for (host, domain) in [
        ("evil.cloud.example.com", "example.com"),
        ("evil.any.jobs.example.com", "jobs.example.com"),
        ("evil.any.jobs.example.com", "example.com"),
        // The suffix itself is not under `example.com` either.
        ("cloud.example.com", "example.com"),
    ] {
        let mut jar = new_jar();
        jar.set_public_suffixes(suffixes(list));
        assert_eq!(kept(jar, host, domain), None, "Domain={domain} from {host}");
    }
    // `example.com` may share its own cookies, as RFC 6265bis has it.
    let mut jar = new_jar();
    jar.set_public_suffixes(suffixes(list));
    jar.store("www.example.com", "/", true, NOW, &["sid=abc; Domain=example.com"]);
    assert_eq!(jar.cookie_header("my.cloud.example.com", "/", true, NOW), Some("sid=abc".to_string()));
}

#[test]
fn a_host_that_is_a_public_suffix_gets_a_cookie_for_itself_only() {
    for (host, domain) in [("co.uk", "co.uk"), ("CO.uk", ".co.UK"), ("any.ck", "any.ck"), ("cloud.example.com", "cloud.example.com")] {
        let mut jar = jar_with_suffixes();
        jar.store(host, "/", true, NOW, &[&format!("sid=abc; Domain={domain}")]);
        assert_eq!(jar.cookie_header(host, "/", true, NOW), Some("sid=abc".to_string()), "{host}");
        assert_eq!(jar.cookie_header(&format!("evil.{host}"), "/", true, NOW), None, "{host}");
    }
}

#[test]
fn a_public_suffix_list_allows_nothing_that_was_refused_without_it() {
    let long = format!("a.{}com", "b.".repeat(200));
    for (host, domain) in [
        // One label, and the host of that name is no exception.
        ("evil.com", "com"),
        ("evil.co.uk", "uk"),
        ("com", "com"),
        ("localhost", "localhost"),
        // An address, a dot at the end, an empty label, another host.
        ("127.0.0.1", "127.0.0.1"),
        ("127.0.0.1", "0.0.1"),
        ("::1", "::1"),
        ("example.com.", "example.com."),
        ("co.uk.", "co.uk."),
        ("evil.co.uk.", "co.uk."),
        ("evil.co.uk.", "co.uk"),
        ("a..com", "..com"),
        ("a.example.com", "b.example.com"),
    ] {
        assert_eq!(kept(new_jar(), host, domain), None, "Domain={domain} from {host}, no list");
        assert_eq!(kept(jar_with_suffixes(), host, domain), None, "Domain={domain} from {host}");
    }
    // A host whose public suffix cannot be told shares nothing.
    assert_eq!(kept(jar_with_suffixes(), &long, "b.com"), None);
    assert_eq!(kept(jar_with_suffixes(), &long, &long), Some((long.clone(), true)));
    // The cookie of a public suffix is for that host only, and it still
    // came with a `Domain`, which `__Host-` forbids.
    let field = "__Host-sid=abc; Secure; Path=/";
    let mut jar = jar_with_suffixes();
    jar.store("co.uk", "/", true, NOW, &[&format!("{field}; Domain=co.uk")]);
    assert!(jar.cookies().is_empty());
    jar.store("co.uk", "/", true, NOW, &[field]);
    assert_eq!(jar.cookies().len(), 1);
}

#[test]
fn a_cookie_without_domain_does_not_ask_the_public_suffix_list() {
    for host in ["co.uk", "localhost", "127.0.0.1", "::1", "shop.co.uk", "shop.co.uk."] {
        let mut jar = jar_with_suffixes();
        jar.store(host, "/", true, NOW, &["sid=abc", "other=1; Domain="]);
        assert_eq!(jar.cookie_header(host, "/", true, NOW), Some("sid=abc; other=1".to_string()), "{host}");
    }
}

fn names(jar: &Jar) -> Vec<&str> {
    jar.cookies().iter().map(|c| c.name.as_str()).collect()
}

#[test]
fn a_public_suffix_list_drops_the_cookies_that_it_refuses() {
    let mut jar = new_jar();
    jar.store("evil.co.uk", "/", true, NOW, &["a=1; Domain=co.uk"]);
    jar.store("co.uk", "/", true, NOW, &["b=1; Domain=co.uk", "c=1"]);
    jar.store("www.shop.co.uk", "/", true, NOW, &["d=1; Domain=shop.co.uk", "e=1"]);
    // Two cookies for one domain: what counts is who set each, and that is
    // the last one who did.
    jar.store("evil.cloud.example.com", "/", true, NOW, &["f=1; Domain=example.com", "g=1; Domain=example.com"]);
    jar.store("www.example.com", "/", true, NOW, &["g=2; Domain=example.com", "h=1; Domain=example.com"]);
    jar.store("evil.cloud.example.com", "/", true, NOW, &["h=2; Domain=example.com"]);
    jar.set_public_suffixes(suffixes(SUFFIXES));
    assert_eq!(names(&jar), ["c", "d", "e", "g"]);
}

#[test]
fn a_newer_public_suffix_list_takes_the_place_of_the_old_one() {
    let mut jar = new_jar();
    jar.set_public_suffixes(suffixes("com\n"));
    jar.store("a.pages.com", "/", true, NOW, &["a=1; Domain=pages.com", "b=1"]);
    jar.store("evil.any.jobs.example.com", "/", true, NOW, &["c=1; Domain=jobs.example.com", "d=1; Domain=example.com"]);
    jar.store("www.example.com", "/", true, NOW, &["e=1; Domain=example.com"]);
    jar.set_public_suffixes(suffixes("com\npages.com\n*.jobs.example.com\n"));
    assert_eq!(names(&jar), ["b", "e"]);
    // From here on the newer list counts, in a copy of the jar too.
    let mut copy = jar.clone();
    for jar in [&mut jar, &mut copy] {
        jar.store("a.pages.com", "/", true, NOW, &["a=1; Domain=pages.com"]);
        assert_eq!(names(jar), ["b", "e"]);
    }
}

// The Path attribute and path matching.

#[test]
fn the_default_path_comes_from_the_request_path() {
    // RFC 6265bis section 5.1.4: up to but not including the last `/`.
    let cases = [
        ("/", "/"),
        ("/abc", "/"),
        ("/abc/def", "/abc"),
        ("/abc/def/ghi", "/abc/def"),
        ("/a/b/c/d", "/a/b/c"),
    ];
    for (set_at, want_path) in cases {
        let mut jar = new_jar();
        jar.store("example.com", set_at, false, NOW, &["sid=abc"]);
        let cookie = &jar.cookies()[0];
        assert_eq!(cookie.path, want_path, "set at {set_at}");
        assert!(cookie.host_only);
    }
}

#[test]
fn a_path_attribute_is_used_when_it_starts_with_slash() {
    // An attribute that starts with `/` is used as is.
    let mut jar = new_jar();
    jar.store("example.com", "/abc/def", false, NOW, &["sid=abc; Path=/xyz"]);
    assert_eq!(jar.cookies()[0].path, "/xyz");
    // A Path that does not start with `/` is replaced by the default.
    // A fresh jar each time: a different path is a different cookie, so
    // storing beside the first one would leave it at index 0.
    let mut jar = new_jar();
    jar.store("example.com", "/abc/def", false, NOW, &["sid=abc; Path=xyz"]);
    assert_eq!(jar.cookies()[0].path, "/abc");
    // An empty Path is replaced by the default too.
    let mut jar = new_jar();
    jar.store("example.com", "/abc/def", false, NOW, &["sid=abc; Path="]);
    assert_eq!(jar.cookies()[0].path, "/abc");
}

#[test]
fn path_matching_follows_the_rfc() {
    // RFC 6265bis section 5.1.4, examples.
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["root=1; Path=/"]);
    jar.store("example.com", "/", false, NOW, &["abc=1; Path=/abc"]);
    jar.store("example.com", "/", false, NOW, &["abcslash=1; Path=/abc/"]);
    // Longest path first, RFC 6265bis section 5.4: `/abc/` (abcslash)
    // before `/abc` (abc) before `/` (root).
    // Identical.
    assert_eq!(jar.cookie_header("example.com", "/abc", false, NOW), Some("abc=1; root=1".to_string()));
    // Prefix at a `/` boundary.
    assert_eq!(jar.cookie_header("example.com", "/abc/def", false, NOW), Some("abcslash=1; abc=1; root=1".to_string()));
    // Prefix without a `/` boundary does not match.
    assert_eq!(jar.cookie_header("example.com", "/abcdef", false, NOW), Some("root=1".to_string()));
    // A cookie path ending in `/` matches its prefix.
    assert_eq!(jar.cookie_header("example.com", "/abc/", false, NOW), Some("abcslash=1; abc=1; root=1".to_string()));
    // The query is ignored for path matching.
    assert_eq!(jar.cookie_header("example.com", "/abc/def?x=1", false, NOW), Some("abcslash=1; abc=1; root=1".to_string()));
}

#[test]
fn the_longest_path_is_sent_first() {
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["root=1; Path=/"]);
    jar.store("example.com", "/", false, NOW, &["mid=1; Path=/a"]);
    jar.store("example.com", "/", false, NOW, &["deep=1; Path=/a/b"]);
    // Longest path first, whatever the order they were stored in.
    assert_eq!(jar.cookie_header("example.com", "/a/b/c", false, NOW), Some("deep=1; mid=1; root=1".to_string()));
}

// Secure cookies.

#[test]
fn a_secure_cookie_is_stored_only_from_https_and_sent_only_over_https() {
    // From plain http, a Secure cookie is refused.
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["sid=abc; Secure"]);
    assert_eq!(jar.cookies().len(), 0);
    // From https, it is stored.
    jar.store("example.com", "/", true, NOW, &["sid=abc; Secure"]);
    assert_eq!(jar.cookies().len(), 1);
    // And sent only over https.
    assert_eq!(jar.cookie_header("example.com", "/", true, NOW), Some("sid=abc".to_string()));
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW), None);
    // A cookie without Secure is sent over both.
    jar.store("example.com", "/", false, NOW, &["plain=1"]);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW), Some("plain=1".to_string()));
    assert_eq!(jar.cookie_header("example.com", "/", true, NOW), Some("sid=abc; plain=1".to_string()));
}

// Max-Age and Expires, with the caller's clock.

#[test]
fn max_age_expires_the_cookie_at_the_callers_clock() {
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["sid=abc; Max-Age=100"]);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW + 99), Some("sid=abc".to_string()));
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW + 100), None);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW + 1000), None);
    // `expire` drops it from the jar too.
    jar.expire(NOW + 100);
    assert_eq!(jar.cookies().len(), 0);
}

#[test]
fn expires_is_read_as_a_cookie_date() {
    // Sun, 06 Nov 1994 08:49:37 GMT is 784111777 seconds after 1970.
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["sid=abc; Expires=Sun, 06 Nov 1994 08:49:37 GMT"]);
    assert_eq!(jar.cookies()[0].expires, Some(784_111_777));
    // A date in the past is already expired: `later` is a clock past that
    // date, so the cookie deletes instead of being kept, and everything
    // that had expired by then is dropped from the jar.
    let later = 800_000_000;
    jar.store("example.com", "/", false, later, &["old=1; Expires=Sun, 06 Nov 1994 08:49:37 GMT"]);
    assert_eq!(jar.cookie_header("example.com", "/", false, later), None);
    // A malformed date is ignored: the cookie becomes a session cookie.
    jar.store("example.com", "/", false, later, &["sess=1; Expires=not a date"]);
    assert_eq!(jar.cookies().iter().find(|c| c.name == "sess").unwrap().expires, None);
}

#[test]
fn expires_accepts_the_common_cookie_date_formats() {
    // The cookie-date algorithm finds the fields in each of these orders,
    // regardless of the day name and zone. All three name the same instant,
    // 784111777 seconds after 1970.
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["fix=1; Expires=Sun, 06 Nov 1994 08:49:37 GMT"]);
    jar.store("example.com", "/", false, NOW, &["obs=1; Expires=Sun, 06 Nov 94 08:49:37 GMT"]);
    jar.store("example.com", "/", false, NOW, &["asc=1; Expires=Sun Nov  6 08:49:37 1994"]);
    assert_eq!(jar.cookies().len(), 3);
    for cookie in jar.cookies() {
        assert_eq!(cookie.expires, Some(784_111_777), "{}", cookie.name);
    }
}

#[test]
fn a_two_digit_cookie_date_year_follows_the_rfc_rule() {
    // RFC 6265 section 5.1.1: 70 to 99 mean 1970 to 1999, and 0 to 69 mean
    // 2000 to 2069. With a clock in November 2023, `94` reads as 1994,
    // already past, so the cookie deletes the one it replaces.
    let later = 1_700_000_000; // November 2023
    let mut jar = new_jar();
    jar.store("example.com", "/", false, later, &["sid=abc"]);
    jar.store("example.com", "/", false, later, &["sid=x; Expires=Sun, 06 Nov 94 08:49:37 GMT"]);
    assert_eq!(jar.cookies().len(), 0);
    // `50` is 2050 and stays in the future.
    jar.store("example.com", "/", false, later, &["keep=1; Expires=Sun, 06 Nov 50 08:49:37 GMT"]);
    let keep = jar.cookies().iter().find(|c| c.name == "keep").unwrap();
    assert!(keep.expires.is_some_and(|e| e > later));
}

#[test]
fn the_cookie_date_spellings_servers_use_for_deletion_delete_a_cookie() {
    for date in [
        "Thu, 01-Jan-1970 00:00:01 GMT",
        "Thu, 01-Jan-70 00:00:01 GMT",
        "Thursday, 01-Jan-70 00:00:01 GMT",
        "thu, 01 jan 1970 00:00:01 gmt",
        "00:00:01 GMT 1970 Jan Thu 01",
        // The first year that is a date.
        "Mon, 01-Jan-1601 00:00:00 GMT",
    ] {
        let mut jar = new_jar();
        jar.store("example.com", "/", false, NOW, &["sid=abc"]);
        jar.store("example.com", "/", false, NOW, &[&format!("sid=deleted; Expires={date}")]);
        assert_eq!(jar.cookies().len(), 0, "{date}");
    }
}

#[test]
fn a_cookie_date_is_seconds_since_1970() {
    for date in [
        "Wed, 20-Jan-2027 08:00:00 GMT",
        // Each range of delimiters separates the fields.
        "Wed~20@Jan_2027\t08:00:00",
        // The first match of each field wins.
        "Wed, 20-Jan-2027 08:00:00 GMT 09:30:00 Feb 2030",
    ] {
        let mut jar = new_jar();
        jar.store("example.com", "/", false, NOW, &[&format!("sid=abc; Expires={date}")]);
        assert_eq!(jar.cookies()[0].expires, Some(1_800_432_000), "{date}");
    }
}

#[test]
fn a_cookie_date_ignores_non_ascii_text_and_time_suffixes() {
    for (name, date) in [
        ("emoji", "Wed, 20-Jan-2027 08:00:00 GMT 🍪"),
        ("adjacent", "Wed, 20-Jan-2027 08:00:00é GMT"),
        ("suffix", "Wed, 20-Jan-2027 08:00:00x:1 GMT"),
    ] {
        let mut jar = new_jar();
        jar.store("example.com", "/", false, NOW, &[&format!("{name}=1; Expires={date}")]);
        assert_eq!(jar.cookies()[0].expires, Some(1_800_432_000), "{date}");
    }
}

#[test]
fn the_cookie_date_two_digit_year_boundary_is_69_and_70() {
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["future=1; Expires=Wed, 01-Jan-69 00:00:00 GMT"]);
    assert_eq!(jar.cookies()[0].expires, Some(3_124_224_000));
    let mut jar = new_jar();
    jar.store("example.com", "/", false, 0, &["past=1; Expires=Thu, 01-Jan-70 00:00:01 GMT"]);
    assert_eq!(jar.cookies()[0].expires, Some(1));
}

#[test]
fn an_invalid_cookie_date_is_ignored() {
    for date in [
        "Thu, 01-Jan-1970 GMT",
        "Thu, 01-Jan 00:00:01 GMT",
        "Thu, 30-Feb-2027 00:00:01 GMT",
        "Thu, 01-Jan-2027 24:00:00 GMT",
        "Thu, 01-Jan-2027 00:60:00 GMT",
        "Thu, 01-Jan-2027 00:00:60 GMT",
        "Thu, 01-Jan-2027 01x:00:00 GMT",
        "Thu, 01-Jan-2027 01:00x:00 GMT",
        "Thu, 01-Jan-1600 00:00:01 GMT",
        "Thu, 01-Jan-7 00:00:01 GMT",
        "Thu, 001-Jan-2027 00:00:01 GMT",
        "Thu, 00-Jan-2027 00:00:01 GMT",
    ] {
        let mut jar = new_jar();
        jar.store("example.com", "/", false, NOW, &[&format!("sid=abc; Expires={date}")]);
        assert_eq!(jar.cookies().len(), 1, "{date}");
        assert_eq!(jar.cookies()[0].expires, None, "{date}");
        assert_eq!(jar.cookie_header("example.com", "/", false, NOW), Some("sid=abc".to_string()), "{date}");
    }
}

#[test]
fn a_pre_1970_expires_date_deletes_instead_of_becoming_a_session_cookie() {
    // Wed, 01 Jan 1969 00:00:00 GMT is a valid cookie-date, but before
    // 1970: the cookie is already expired, so it deletes the one it
    // replaces (RFC 6265bis section 5.3) instead of being kept forever
    // as a session cookie.
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["sid=abc"]);
    jar.store("example.com", "/", false, NOW, &["sid=x; Expires=Wed, 01 Jan 1969 00:00:00 GMT"]);
    assert_eq!(jar.cookies().len(), 0);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW), None);
}

#[test]
fn max_age_wins_over_expires() {
    let mut jar = new_jar();
    // Max-Age=100 and an Expires far in the future: Max-Age wins.
    jar.store("example.com", "/", false, NOW, &["sid=abc; Max-Age=100; Expires=Sun, 06 Nov 2094 08:49:37 GMT"]);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW + 100), None);
    // Max-Age=0 deletes, whatever Expires says.
    jar.store("example.com", "/", false, NOW, &["sid=abc; Max-Age=0; Expires=Sun, 06 Nov 2094 08:49:37 GMT"]);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW), None);
}

#[test]
fn a_non_positive_max_age_deletes_the_cookie() {
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["sid=abc"]);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW), Some("sid=abc".to_string()));
    // Max-Age=0 deletes it.
    jar.store("example.com", "/", false, NOW, &["sid=; Max-Age=0"]);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW), None);
    assert_eq!(jar.cookies().len(), 0);
    // A negative Max-Age deletes it too.
    jar.store("example.com", "/", false, NOW, &["sid=abc"]);
    jar.store("example.com", "/", false, NOW, &["sid=; Max-Age=-1"]);
    assert_eq!(jar.cookies().len(), 0);
}

#[test]
fn a_max_age_value_outside_the_rfc_grammar_is_ignored() {
    // RFC 6265bis section 5.2.2: the first character is a DIGIT or `-`,
    // the remainder DIGITs. A `+` sign is outside the grammar, so the
    // attribute is ignored and the cookie is a session cookie.
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["sid=abc; Max-Age=+100"]);
    assert_eq!(jar.cookies()[0].expires, None);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW + 1000), Some("sid=abc".to_string()));
}

#[test]
fn a_max_age_value_that_overflows_saturates_instead_of_being_ignored() {
    // All DIGITs after the `-`, so the RFC reads the value as an integer:
    // a huge negative Max-Age expires the cookie at once and deletes the
    // one it replaces; a huge positive one never expires within the clock.
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["sid=abc"]);
    jar.store("example.com", "/", false, NOW, &["sid=; Max-Age=-99999999999999999999"]);
    assert_eq!(jar.cookies().len(), 0);
    jar.store("example.com", "/", false, NOW, &["sid=abc; Max-Age=99999999999999999999"]);
    assert_eq!(jar.cookies().len(), 1);
    assert!(jar.cookies()[0].expires.is_some_and(|e| e > NOW + 1_000_000_000));
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW + 1_000_000_000), Some("sid=abc".to_string()));
}

// Replacement and the sending order.

#[test]
fn a_cookie_with_the_same_name_domain_and_path_is_replaced() {
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["sid=one"]);
    jar.store("example.com", "/", false, NOW + 10, &["sid=two"]);
    assert_eq!(jar.cookies().len(), 1);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW + 10), Some("sid=two".to_string()));
    // The creation time is kept, so the order among equal paths is kept.
    assert_eq!(jar.cookies()[0].creation, NOW);
    // A different path is a different cookie.
    jar.store("example.com", "/", false, NOW + 10, &["sid=three; Path=/other"]);
    assert_eq!(jar.cookies().len(), 2);
}

#[test]
fn among_equal_paths_the_earliest_creation_is_sent_first() {
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["first=1"]);
    jar.store("example.com", "/", false, NOW + 1, &["second=2"]);
    jar.store("example.com", "/", false, NOW + 2, &["third=3"]);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW + 2), Some("first=1; second=2; third=3".to_string()));
    // Replacing `second` keeps its creation time.
    jar.store("example.com", "/", false, NOW + 3, &["second=two"]);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW + 3), Some("first=1; second=two; third=3".to_string()));
}

// The limits.

#[test]
fn the_per_host_limit_evicts_the_oldest_cookie_of_that_host() {
    let mut jar = small();
    jar.store("example.com", "/", false, NOW, &["a=1"]);
    jar.store("example.com", "/", false, NOW + 1, &["b=2"]);
    jar.store("example.com", "/", false, NOW + 2, &["c=3"]);
    // `per_host` is 2: `a` was evicted.
    assert_eq!(jar.cookies().len(), 2);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW + 2), Some("b=2; c=3".to_string()));
}

#[test]
fn the_total_limit_evicts_the_oldest_cookie_overall() {
    let mut jar = small();
    jar.store("a.com", "/", false, NOW, &["a=1"]);
    jar.store("b.com", "/", false, NOW + 1, &["b=2"]);
    jar.store("c.com", "/", false, NOW + 2, &["c=3"]);
    jar.store("d.com", "/", false, NOW + 3, &["d=4"]);
    // `total` is 3: `a` was evicted.
    assert_eq!(jar.cookies().len(), 3);
    assert_eq!(jar.cookie_header("a.com", "/", false, NOW + 3), None);
    assert_eq!(jar.cookie_header("d.com", "/", false, NOW + 3), Some("d=4".to_string()));
}

#[test]
fn a_zero_limit_stores_nothing() {
    let mut jar = Jar::new(Limits { per_host: 0, total: 0 });
    jar.store("example.com", "/", false, NOW, &["a=1"]);
    assert_eq!(jar.cookies().len(), 0);
}

// Malformed input.

#[test]
fn a_field_that_is_not_well_formed_is_ignored_and_the_rest_is_stored() {
    let mut jar = new_jar();
    jar.store(
        "example.com",
        "/",
        false,
        NOW,
        &[
            "good=1",
            "novalue",
            "=nameless",
            "bad name=1",
            "bad;value=1",
            "bad\tvalue=1",
            "also=2",
        ],
    );
    let names: Vec<&str> = jar.cookies().iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["good", "also"]);
}

#[test]
fn only_wsp_is_trimmed_around_the_name_value_and_attributes() {
    // RFC 6265bis section 5.2 removes leading and trailing WSP (space and
    // tab) only. A vertical tab is not WSP and not a cookie octet either,
    // so a value that ends in one is refused rather than cleaned up.
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["sid=abc\x0B"]);
    assert_eq!(jar.cookies().len(), 0);
    // The same applies to an attribute value: the Domain does not match
    // the host and the cookie is refused.
    jar.store("example.com", "/", false, NOW, &["sid=abc; Domain=example.com\x0B"]);
    assert_eq!(jar.cookies().len(), 0);
    // Spaces and tabs around the pair are still removed.
    jar.store("example.com", "/", false, NOW, &["  sid=abc\t"]);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW), Some("sid=abc".to_string()));
}

#[test]
fn a_value_with_quotes_is_kept_with_them() {
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["sid=\"abc\""]);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW), Some("sid=\"abc\"".to_string()));
    // A stray quote is not cookie octets: the field is refused.
    jar.store("example.com", "/", false, NOW, &["bad=a\"b"]);
    assert_eq!(jar.cookies().len(), 1);
    // A space is not a cookie octet either, quoted or not: the grammar is
    // the one `session::cookie` uses, cookie octets between the quotes.
    jar.store("example.com", "/", false, NOW, &["other=\"a b\""]);
    assert_eq!(jar.cookies().len(), 1);
}

#[test]
fn unknown_attributes_are_ignored() {
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["sid=abc; HttpOnly; SameSite=Lax; Priority=High; Unknown=x"]);
    assert_eq!(jar.cookie_header("example.com", "/", false, NOW), Some("sid=abc".to_string()));
    assert_eq!(jar.cookies().len(), 1);
}

// The cookie itself.

#[test]
fn a_cookie_records_its_domain_path_and_expiry() {
    let mut jar = new_jar();
    jar.store("WWW.Example.COM", "/a/b", true, NOW, &["sid=abc; Domain=example.com; Path=/x; Secure; Max-Age=60"]);
    let cookie: &Cookie = &jar.cookies()[0];
    assert_eq!(cookie.name, "sid");
    assert_eq!(cookie.value, "abc");
    assert_eq!(cookie.domain, "example.com");
    assert!(!cookie.host_only);
    assert_eq!(cookie.set_by, "www.example.com");
    assert_eq!(cookie.path, "/x");
    assert!(cookie.secure);
    assert_eq!(cookie.expires, Some(NOW + 60));
    assert_eq!(cookie.creation, NOW);
}

// Secure cookies and plain http.

#[test]
fn a_plain_http_answer_cannot_replace_or_delete_a_secure_cookie() {
    let mut jar = new_jar();
    jar.store("example.com", "/", true, NOW, &["sid=GOOD; Secure"]);
    jar.store("example.com", "/", false, NOW, &["sid=EVIL"]);
    jar.store("example.com", "/", false, NOW, &["sid=x; Max-Age=0"]);
    jar.store("example.com", "/deeper/page", false, NOW, &["sid=EVIL; Path=/deeper"]);
    jar.store("www.example.com", "/", false, NOW, &["sid=EVIL; Domain=example.com"]);
    assert_eq!(jar.cookie_header("example.com", "/deeper/page", true, NOW), Some("sid=GOOD".to_string()));
    assert_eq!(jar.cookies().len(), 1);
    // Another name is stored, and https may still replace the value.
    jar.store("example.com", "/", false, NOW, &["theme=dark"]);
    jar.store("example.com", "/", true, NOW, &["sid=NEW; Secure"]);
    assert_eq!(jar.cookie_header("example.com", "/", true, NOW), Some("sid=NEW; theme=dark".to_string()));
}

#[test]
fn the_name_prefixes_are_enforced() {
    let mut jar = new_jar();
    jar.store("example.com", "/", false, NOW, &["__Host-a=1; Path=/", "__Secure-b=1"]);
    jar.store(
        "www.example.com",
        "/x/y",
        true,
        NOW,
        &[
            "__Secure-c=1",
            "__host-d=1; Secure",
            "__Host-e=1; Secure; Path=/x",
            "__Host-f=1; Secure; Path=/; Domain=example.com",
        ],
    );
    assert!(jar.cookies().is_empty(), "{:?}", jar.cookies());
    jar.store("example.com", "/", true, NOW, &["__Host-g=1; Secure; Path=/", "__Secure-h=1; Secure"]);
    assert_eq!(jar.cookies().len(), 2);
}

#[test]
fn a_limit_of_zero_evicts_nothing() {
    let mut jar = Jar::new(Limits { per_host: 0, total: 3 });
    jar.store("example.com", "/", false, NOW, &["a=1"]);
    assert!(jar.cookies().is_empty());
}
