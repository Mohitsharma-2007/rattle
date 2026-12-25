//! Cookies: a jar that stores `Set-Cookie` answers and sends `Cookie` on
//! later requests to matching hosts and paths, following the storage model
//! of RFC 6265bis (`draft-ietf-httpbis-rfc6265bis`).
//!
//! Owns: `Jar`, which holds cookies until they expire or the jar is
//! dropped. The jar is off unless the caller creates one: nothing here
//! runs on its own, and `send` and `open` never touch it.
//! Never absorbs: the clock (every method takes `now`, seconds since
//! 1970), the network, or the public suffix list, which the caller gives
//! (`Jar::set_public_suffixes`, read by `public_suffix`). A jar without one
//! refuses a `Domain` that is a single label such as `com`, and accepts
//! `Domain=co.uk` from any host under `co.uk`.
//!
//! The name and value grammar is the one `session::cookie` uses (a token
//! name, cookie octets as the value, quotes kept); `client` does not depend
//! on `session`, so the small predicates are repeated here.
//!
//! The properties it keeps, tested in `tests/cookie.rs`: a cookie set
//! without `Domain` is sent only to the exact host that set it;
//! `Domain` must domain-match the request host (RFC 6265bis 5.1.3) or the
//! cookie is refused; an IP address cannot have one, nor can a single
//! label such as `com` or a name that ends in a dot; the path matches
//! as 5.1.4 says, with the default path taken from the request path; with a
//! public suffix list, a `Domain` that is the public suffix of the request
//! host (RFC 6265bis 5.7 step 9) or above it is refused, so a host sets no
//! cookie for all the names under its public suffix, and a host of several
//! labels that is a public suffix itself and names itself gets a cookie for
//! that host only; a
//! `Secure` cookie is stored only from an `https` request and sent only
//! over `https`, and an `http` answer cannot replace or delete it; the
//! `__Secure-` and `__Host-` name prefixes are enforced; `Max-Age` wins over `Expires`, and a non-positive
//! `Max-Age` deletes the cookie; cookies are sent longest path first,
//! then earliest creation; the per-host and total limits are kept by
//! evicting the oldest cookies; a field that is not well formed is
//! ignored and the rest are still stored.

use crate::public_suffix::PublicSuffixList;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::Arc;

/// The limits of a jar: how many cookies it holds per host and in total.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The most cookies one domain may hold. When a new cookie of the same
    /// domain would pass it, the oldest cookies of that domain are evicted.
    pub per_host: usize,
    /// The most cookies the jar holds in total. When a new cookie would
    /// pass it, the oldest cookies are evicted, preferring ones of the
    /// same domain.
    pub total: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { per_host: 50, total: 200 }
    }
}

/// A cookie in the jar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// The domain the cookie belongs to. For a host-only cookie this is
    /// the exact host that set it, lowercased.
    pub domain: String,
    /// True when set without a `Domain` attribute, or by a host that is a
    /// public suffix and named itself: only the exact host gets it, never
    /// its subdomains.
    pub host_only: bool,
    /// The host that set the cookie, lowercased: `domain` itself or a host
    /// below it. A new public suffix list judges the cookie by it.
    pub set_by: String,
    pub path: String,
    /// True when the `Secure` attribute was present: the cookie is sent
    /// only over `https`.
    pub secure: bool,
    /// Seconds since 1970 when the cookie ends, or `None` for a session
    /// cookie (it ends with the session).
    pub expires: Option<u64>,
    /// When the cookie was first stored, for the sending order. Replacing
    /// a cookie keeps the old creation time (RFC 6265bis section 5.3).
    pub creation: u64,
}

/// A cookie jar. Off unless the caller creates one.
#[derive(Clone, Debug, Default)]
pub struct Jar {
    cookies: Vec<Cookie>,
    limits: Limits,
    public_suffixes: Option<Arc<PublicSuffixList>>,
}

impl Jar {
    /// A jar with no cookies and the given limits, and no public suffix list.
    pub fn new(limits: Limits) -> Jar {
        Jar { cookies: Vec::new(), limits, public_suffixes: None }
    }

    /// Refuses from now on a cookie for a whole public suffix, such as
    /// `co.uk` or `github.io`, or for a domain above the public suffix of
    /// the host that sets it. Cookies that the jar holds already are judged
    /// by the same rule, and those that `list` refuses are dropped. So a
    /// newer list can take the place of this one at any time.
    pub fn set_public_suffixes(&mut self, list: Arc<PublicSuffixList>) {
        self.cookies.retain(|c| c.host_only || !covers_a_suffix(&list, &c.set_by, &c.domain));
        self.public_suffixes = Some(list);
    }

    /// Stores the `Set-Cookie` fields of an answer to a request for `host`
    /// and `target`, received over `secure` (`https`) or plain `http`.
    /// `now` is the caller's clock, in seconds since 1970. `target` is the
    /// request target (path and query); the query is ignored for the path.
    ///
    /// Each field is parsed as RFC 6265bis section 5.2 says. A field that
    /// is not well formed, whose `Domain` does not domain-match `host`,
    /// whose `Domain` is a single label or ends in a dot, whose `Domain` is
    /// the public suffix of `host` or above it (with `set_public_suffixes`,
    /// and unless it is `host` itself), or whose `Secure` attribute came
    /// over plain `http` is ignored; the rest are still stored.
    pub fn store(&mut self, host: &str, target: &str, secure: bool, now: u64, fields: &[&str]) {
        let path = target.split('?').next().unwrap_or(target);
        for field in fields {
            if let Some(cookie) = parse(field, host, path, secure, now, self.public_suffixes.as_deref()) {
                self.put(cookie, secure, now);
            }
        }
        self.expire(now);
    }

    /// The value of the `Cookie` field for a request to `host` and
    /// `target`, or `None` when no cookie matches. `secure` says whether
    /// the request is over `https`; `now` is the caller's clock.
    ///
    /// Cookies are sent longest path first, then earliest creation
    /// (RFC 6265bis section 5.4). A `Secure` cookie is sent only over
    /// `https`. Expired cookies are not sent.
    pub fn cookie_header(&self, host: &str, target: &str, secure: bool, now: u64) -> Option<String> {
        let path = target.split('?').next().unwrap_or(target);
        let host = host.to_ascii_lowercase();
        let mut matching: Vec<&Cookie> = self
            .cookies
            .iter()
            .filter(|c| !is_expired(c, now))
            .filter(|c| if c.host_only { c.domain == host } else { domain_match(&host, &c.domain) })
            .filter(|c| path_match(path, &c.path))
            .filter(|c| !c.secure || secure)
            .collect();
        matching.sort_by(|a, b| b.path.len().cmp(&a.path.len()).then(a.creation.cmp(&b.creation)));
        if matching.is_empty() {
            return None;
        }
        let pairs: Vec<String> = matching.iter().map(|c| format!("{}={}", c.name, c.value)).collect();
        Some(pairs.join("; "))
    }

    /// Drops the cookies that have expired by `now`.
    pub fn expire(&mut self, now: u64) {
        self.cookies.retain(|c| !is_expired(c, now));
    }

    /// The cookies in the jar, for inspection.
    pub fn cookies(&self) -> &[Cookie] {
        &self.cookies
    }

    /// Stores `cookie`, replacing one with the same name, domain and path
    /// (keeping its creation time). A cookie that is already expired by
    /// `now` deletes instead. The per-host and total limits are kept: when
    /// one would be passed, the oldest cookies are evicted. `secure_request`
    /// says whether the answer came over `https`.
    fn put(&mut self, cookie: Cookie, secure_request: bool, now: u64) {
        // Leave `Secure` cookies alone (RFC 6265bis section 5.7): an `http`
        // answer, which anyone on the path can write, sets or deletes no
        // cookie that would stand beside or in place of one of them.
        let shadows = |old: &Cookie| {
            old.secure
                && !is_expired(old, now)
                && old.name == cookie.name
                && (domain_match(&old.domain, &cookie.domain) || domain_match(&cookie.domain, &old.domain))
                && path_match(&cookie.path, &old.path)
        };
        if !secure_request && !cookie.secure && self.cookies.iter().any(shadows) {
            return;
        }
        // A cookie that is already expired (Max-Age <= 0) deletes instead.
        if is_expired(&cookie, now) {
            self.cookies
                .retain(|c| !(c.name == cookie.name && c.domain == cookie.domain && c.path == cookie.path));
            return;
        }
        // Replace one with the same name, domain and path, keeping its
        // creation time (RFC 6265bis section 5.3).
        if let Some(index) = self
            .cookies
            .iter()
            .position(|c| c.name == cookie.name && c.domain == cookie.domain && c.path == cookie.path)
        {
            let creation = self.cookies[index].creation;
            self.cookies[index] = Cookie { creation, ..cookie };
            return;
        }
        // No room can be made: evicting would only lose other cookies.
        if self.limits.total == 0 || self.limits.per_host == 0 {
            return;
        }
        // Evict the oldest cookies until there is room for the new one.
        while self.cookies.len() + 1 > self.limits.total
            || self.cookies.iter().filter(|c| c.domain == cookie.domain).count() + 1 > self.limits.per_host
        {
            // Prefer evicting a cookie of the same domain; otherwise the
            // oldest cookie overall.
            let victim = self
                .cookies
                .iter()
                .enumerate()
                .filter(|(_, c)| c.domain == cookie.domain)
                .min_by_key(|(_, c)| c.creation)
                .or_else(|| self.cookies.iter().enumerate().min_by_key(|(_, c)| c.creation));
            let Some((index, _)) = victim else { return };
            self.cookies.remove(index);
        }
        self.cookies.push(cookie);
    }
}

/// Parses one `Set-Cookie` field for a request to `host` and `path`,
/// received over `secure` (`https`) at `now`. Returns the cookie to store,
/// or `None` when the field is refused.
fn parse(field: &str, host: &str, request_path: &str, secure: bool, now: u64, public_suffixes: Option<&PublicSuffixList>) -> Option<Cookie> {
    let host = host.to_ascii_lowercase();
    let mut parts = field.split(';');
    let pair = parts.next()?;
    let (name, value) = pair.split_once('=')?;
    let (name, value) = (trim(name), trim(value));
    if !is_token(name) || !is_value(value) {
        return None;
    }
    let mut domain_attr: Option<String> = None;
    let mut path_attr: Option<String> = None;
    let mut secure_attr = false;
    let mut max_age: Option<i64> = None;
    let mut expires: Option<u64> = None;
    for attr in parts {
        let attr = trim(attr);
        if attr.is_empty() {
            continue;
        }
        let (attr_name, attr_value) = match attr.split_once('=') {
            Some((n, v)) => (trim(n), Some(trim(v))),
            None => (attr, None),
        };
        if attr_name.eq_ignore_ascii_case("domain") {
            // An empty value ignores the attribute (RFC 6265bis section
            // 5.2.3), so the cookie is stored host-only.
            if let Some(v) = attr_value {
                if !v.is_empty() {
                    domain_attr = Some(v.to_string());
                }
            }
        } else if attr_name.eq_ignore_ascii_case("path") {
            if let Some(v) = attr_value {
                path_attr = Some(v.to_string());
            }
        } else if attr_name.eq_ignore_ascii_case("secure") {
            secure_attr = true;
        } else if attr_name.eq_ignore_ascii_case("max-age") {
            if let Some(v) = attr_value {
                // RFC 6265bis section 5.2.2: a DIGIT or `-` first, then
                // DIGITs; any other shape ignores the attribute.
                if let Some(n) = parse_max_age(v) {
                    max_age = Some(n);
                }
            }
        } else if attr_name.eq_ignore_ascii_case("expires") {
            if let Some(v) = attr_value {
                if let Some(t) = parse_cookie_date(v) {
                    expires = Some(t);
                }
            }
        }
        // `HttpOnly`, `SameSite` and unknown attributes are read and
        // ignored: they do not change what a non-browser client sends.
    }
    // A `Secure` cookie from a plain-http request is refused.
    if secure_attr && !secure {
        return None;
    }
    // The domain and the host-only flag.
    let names_a_domain = domain_attr.is_some();
    let (domain, host_only) = match domain_attr {
        Some(d) => {
            // A leading dot is ignored (RFC 6265bis section 5.2.3).
            let d = d.strip_prefix('.').unwrap_or(&d).to_ascii_lowercase();
            // A name that ends in a dot is refused: `com.` holds a dot, so
            // without this check it would pass the single-label rule below
            // and domain-match every host under `com`.
            if d.ends_with('.') {
                return None;
            }
            // An empty label is no host name: `..com` would pass the
            // single-label rule below.
            if d.starts_with('.') || d.contains("..") {
                return None;
            }
            // A single-label domain is refused, with a public suffix list or
            // without one, and also from the host of that name.
            if !d.contains('.') {
                return None;
            }
            // The request host must domain-match the Domain attribute.
            if !domain_match(&host, &d) {
                return None;
            }
            // An IP address cannot have a Domain attribute.
            if is_ip(&host) {
                return None;
            }
            // No cookie for a whole public suffix, but a host that is one
            // may name itself: the cookie is then for that host only (RFC
            // 6265bis section 5.7, step 9).
            let covers = public_suffixes.is_some_and(|list| covers_a_suffix(list, &host, &d));
            if covers && d != host {
                return None;
            }
            (d, covers)
        }
        None => (host.clone(), true),
    };
    // The name prefixes (RFC 6265bis section 4.1.3), in any case: both ask
    // for `Secure`, and `__Host-` also for no `Domain` and `Path=/`. A host
    // that is a public suffix and names itself has given a `Domain` too.
    let has_prefix = |prefix: &str| name.get(..prefix.len()).is_some_and(|start| start.eq_ignore_ascii_case(prefix));
    if has_prefix("__Secure-") && !secure_attr {
        return None;
    }
    if has_prefix("__Host-") && !(secure_attr && !names_a_domain && path_attr.as_deref() == Some("/")) {
        return None;
    }
    // The path: an attribute that is empty or does not start with `/` is
    // replaced by the default path (RFC 6265bis section 5.2.4).
    let path = match path_attr {
        Some(p) if p.starts_with('/') => p,
        _ => default_path(request_path),
    };
    // The expiry: `Max-Age` wins over `Expires` (RFC 6265bis section
    // 5.2.2). A non-positive `Max-Age` is already expired.
    let expires = match max_age {
        Some(n) if n <= 0 => Some(0),
        Some(n) => Some(now.saturating_add(n as u64)),
        None => expires,
    };
    Some(Cookie { name: name.to_string(), value: value.to_string(), domain, host_only, set_by: host, path, secure: secure_attr, expires, creation: now })
}

/// Whether a cookie that `host` sets for `domain`, itself or a name above
/// it, would reach every name under a public suffix: `domain` is the public
/// suffix of `host` or above that. RFC 6265bis asks only for the first, but
/// `amazonaws.com` from a host under the suffix `s3.amazonaws.com` covers
/// all of that suffix too, and browsers refuse both. True also when the
/// suffix of `host` cannot be told.
fn covers_a_suffix(list: &PublicSuffixList, host: &str, domain: &str) -> bool {
    // Both are ends of `host`, so the longer one has more labels.
    list.public_suffix(host).is_none_or(|suffix| domain.len() <= suffix.len())
}

/// RFC 6265bis section 5.2.2: the `Max-Age` value, a DIGIT or `-`
/// followed by DIGITs, as an integer that saturates instead of
/// overflowing, so a huge negative still expires the cookie and a huge
/// positive one never does within the clock. `None` for any other shape.
fn parse_max_age(v: &str) -> Option<i64> {
    let (negative, digits) = match v.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, v),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut n: i64 = 0;
    for b in digits.bytes() {
        n = n.saturating_mul(10).saturating_add(i64::from(b - b'0'));
    }
    Some(if negative { -n } else { n })
}

/// RFC 6265bis section 5.1.3: does `host` domain-match `domain`?
fn domain_match(host: &str, domain: &str) -> bool {
    if host == domain {
        return true;
    }
    if !host.ends_with(domain) {
        return false;
    }
    let prefix = host.len() - domain.len();
    if prefix == 0 || host.as_bytes()[prefix - 1] != b'.' {
        return false;
    }
    // The domain string must be a host name, not an IP address.
    is_host_name(domain) && !is_ip(domain)
}

/// RFC 6265bis section 5.1.4: does `request_path` path-match `cookie_path`?
fn path_match(request_path: &str, cookie_path: &str) -> bool {
    if request_path == cookie_path {
        return true;
    }
    if !request_path.starts_with(cookie_path) {
        return false;
    }
    if cookie_path.ends_with('/') {
        return true;
    }
    request_path[cookie_path.len()..].starts_with('/')
}

/// RFC 6265bis section 5.1.4: the default path of a cookie set from
/// `request_path`.
fn default_path(request_path: &str) -> String {
    if !request_path.starts_with('/') {
        return "/".to_string();
    }
    match request_path.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(i) => request_path[..i].to_string(),
    }
}

fn is_expired(cookie: &Cookie, now: u64) -> bool {
    cookie.expires.is_some_and(|e| e <= now)
}

/// True if `s` is an IP address.
fn is_ip(s: &str) -> bool {
    s.parse::<Ipv4Addr>().is_ok() || s.parse::<Ipv6Addr>().is_ok()
}

/// True if `s` could be a host name in a URL, by the rule `url.rs` uses:
/// letters, digits, `-`, `.`, `_`, and if it is only digits and dots, it
/// must be a valid IPv4 address.
fn is_host_name(s: &str) -> bool {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b)) {
        return false;
    }
    let number = s.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    !number || s.parse::<Ipv4Addr>().is_ok()
}

/// RFC 9110 section 5.6.2 `token`, used by a cookie name.
fn is_token(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn is_cookie_octet(b: &u8) -> bool {
    matches!(b, 0x21 | 0x23..=0x2b | 0x2d..=0x3a | 0x3c..=0x5b | 0x5d..=0x7e)
}

/// `cookie-value`: cookie octets, or cookie octets between two quotes.
/// The quotes are part of the value.
fn is_value(value: &str) -> bool {
    let bytes = value.as_bytes();
    let inner = match bytes {
        [b'"', inner @ .., b'"'] => inner,
        _ => bytes,
    };
    inner.iter().all(is_cookie_octet)
}

/// Removes leading and trailing WSP (space and tab), as RFC 6265bis
/// section 5.2 says around the name, the value and each attribute.
/// `str::trim` would also remove other Unicode whitespace, which is not
/// WSP: a vertical tab around a value is not trimmed away but makes the
/// value fail the cookie octets.
fn trim(s: &str) -> &str {
    s.trim_matches(|c| c == ' ' || c == '\t')
}

/// The month names whose first three bytes a cookie-date recognizes.
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// Parses a cookie-date (RFC 6265bis section 5.1.1) into seconds since
/// 1970. The fields may appear in any order; the day name and time zone
/// text are not read, and the result is UTC. A date before 1970 is already
/// past: it is clamped to 0, which every clock reads as expired, so such a
/// cookie deletes the one it replaces instead of being kept as a session
/// cookie. `None` when a field is missing or outside the RFC's limits.
fn parse_cookie_date(s: &str) -> Option<u64> {
    let mut time: Option<(i64, i64, i64)> = None;
    let mut day: Option<u32> = None;
    let mut month: Option<u32> = None;
    let mut year: Option<i64> = None;
    for token in s.as_bytes().split(|b| is_date_delimiter(*b)) {
        if time.is_none() {
            if let Some(t) = time_of_day(token) {
                time = Some(t);
                continue;
            }
        }
        if day.is_none() {
            if let Some((n, _)) = number(token, 2) {
                day = Some(n);
                continue;
            }
        }
        if month.is_none() {
            if let Some(n) = month_number(token) {
                month = Some(n);
                continue;
            }
        }
        if year.is_none() {
            if let Some((n, digits)) = number(token, 4) {
                if digits >= 2 {
                    year = Some(match n {
                        0..=69 => n as i64 + 2000,
                        70..=99 => n as i64 + 1900,
                        _ => n as i64,
                    });
                }
            }
        }
    }
    let (h, m, sec) = time?;
    let day = day?;
    let month = month?;
    let year = year?;
    if year < 1601 || h > 23 || m > 59 || sec > 59 || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    Some(total_seconds(year, month, day, h, m, sec).max(0) as u64)
}

/// The time of day, three fields of one or two digits joined by `:`.
/// Anything may follow a non-digit after the seconds.
fn time_of_day(token: &[u8]) -> Option<(i64, i64, i64)> {
    let mut fields = token.splitn(3, |b| *b == b':');
    let hour = fields.next()?;
    let minute = fields.next()?;
    let second = fields.next()?;
    let (h, h_len) = number(hour, 2)?;
    let (m, m_len) = number(minute, 2)?;
    let (sec, _) = number(second, 2)?;
    if h_len != hour.len() || m_len != minute.len() {
        return None;
    }
    Some((h as i64, m as i64, sec as i64))
}

/// The number of a month name in any letter case. Anything may follow the
/// first three bytes.
fn month_number(token: &[u8]) -> Option<u32> {
    let name = token.get(..3)?;
    MONTHS.iter().position(|m| m.as_bytes().eq_ignore_ascii_case(name)).map(|i| i as u32 + 1)
}

/// A date-token delimiter (RFC 6265bis section 5.1.1).
fn is_date_delimiter(b: u8) -> bool {
    matches!(b, 0x09 | 0x20..=0x2f | 0x3b..=0x40 | 0x5b..=0x60 | 0x7b..=0x7e)
}

/// One to `max` leading digits, followed by the end or a non-digit. The
/// second return value is the number of digits read.
fn number(token: &[u8], max: usize) -> Option<(u32, usize)> {
    let digits = token.iter().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 || digits > max {
        return None;
    }
    let n = token[..digits].iter().fold(0, |n, b| n * 10 + u32::from(b - b'0'));
    Some((n, digits))
}

/// Seconds since 1970 of a validated date and time, saturating instead of
/// overflowing.
fn total_seconds(year: i64, month: u32, day: u32, h: i64, m: i64, sec: i64) -> i64 {
    days_from_civil(year, month, day)
        .saturating_mul(86_400)
        .saturating_add(h * 3600)
        .saturating_add(m * 60)
        .saturating_add(sec)
}

/// Days from 1970-01-01 to `year`-`month`-`day`, by the Gregorian
/// calendar. `month` is 1 to 12, `day` is 1 to 31. After Howard Hinnant's
/// `days_from_civil`.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400; // [0, 399]
    let mp = (month as i64 + 9) % 12; // [0, 11]
    let doy = (153 * mp + 2) / 5 + day as i64 - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146097 + doe - 719468
}

/// The number of days in `month` of `year`.
fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn is_leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}
