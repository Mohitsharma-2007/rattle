//! Reading an `http://` or `https://` URL into the pieces a request needs.
//!
//! Owns: `Url` and `Url::parse`.
//! Never absorbs: resolving the host or opening a socket, which is `lib.rs`.
//! The properties it keeps, tested in `tests.rs`: only `http://` and `https://`
//! are read, and `secure` says which (the port is 80 or 443 when absent);
//! user info (`user@host`) is refused; a host is a name, an IPv4 address or
//! an IPv6 address in brackets, and a host that ends in a number (its last
//! label is decimal, or hex after `0x`) but is not a dotted-decimal IPv4
//! address is refused; the port is 1 to 65535 (80 when absent); the
//! fragment is dropped and an empty path becomes `/`; the target holds no
//! byte that could end or split the request line (space, control, non-ASCII).

use crate::Error;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    /// A name or an address; an IPv6 address has no brackets here.
    pub host: String,
    pub port: u16,
    /// `https`: the connection is TLS, and the host is the name that the certificate has to be for.
    pub secure: bool,
    /// The path and query as sent: starts with `/`, has no fragment.
    pub target: String,
}

impl Url {
    /// Whether nobody on the network can read what is sent there: it goes over TLS, or stays on this machine. Ask before
    /// a password, a cookie or a token goes out. A name other than "localhost" is never looked up for this.
    pub fn is_private(&self) -> bool {
        self.secure || self.host.eq_ignore_ascii_case("localhost") || self.host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    }

    pub fn parse(url: &str) -> Result<Url, Error> {
        let bad = Error::BadUrl;
        let (rest, secure) = match url.split_at_checked(7) {
            Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http://") => (rest, false),
            _ => match url.split_at_checked(8) {
                Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https://") => (rest, true),
                _ => return Err(bad("only http:// and https:// URLs are read")),
            },
        };
        let default_port = if secure { 443 } else { 80 };
        let rest = rest.split('#').next().unwrap_or("");
        let (authority, target) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
        if authority.contains('@') {
            return Err(bad("user info (user@host) is refused"));
        }
        let (host, port) = match authority.strip_prefix('[') {
            Some(inner) => {
                let (ip, after) = inner.split_once(']').ok_or(bad("an IPv6 address needs a closing ]"))?;
                ip.parse::<Ipv6Addr>().map_err(|_| bad("not an IPv6 address"))?;
                (ip, after)
            }
            None => {
                let (host, port) = authority.split_at(authority.rfind(':').unwrap_or(authority.len()));
                let name = !host.is_empty()
                    && host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b));
                let number = host.bytes().all(|b| b.is_ascii_digit() || b == b'.') || ends_in_a_number(host);
                if !name || (number && host.parse::<Ipv4Addr>().is_err()) {
                    return Err(bad("not a host name or IPv4 address"));
                }
                (host, port)
            }
        };
        let port = match port.strip_prefix(':') {
            None if port.is_empty() => default_port,
            Some("") => default_port,
            Some(digits) if digits.bytes().all(|b| b.is_ascii_digit()) => {
                digits.parse::<u16>().ok().filter(|p| *p != 0).ok_or(bad("the port is 1 to 65535"))?
            }
            _ => return Err(bad("not a port")),
        };
        let target = if target.starts_with('/') { target.to_string() } else { format!("/{target}") };
        if !target.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
            return Err(bad("the path and query hold a space, control or non-ASCII byte"));
        }
        Ok(Url { host: host.to_string(), port, secure, target })
    }

    /// The value of the `Host` header: the port only when it is not the scheme's own (80 or 443).
    pub fn authority(&self) -> String {
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        if self.port == if self.secure { 443 } else { 80 } { host } else { format!("{host}:{}", self.port) }
    }
}

/// Whether `host` ends in a number, as the WHATWG URL Standard reads a host:
/// its last label (one trailing dot aside) is decimal digits, or `0x` or `0X`
/// and hex digits. Such a host is an IPv4 address or nothing, never a name:
/// the system resolver (`inet_aton`) reads `0x7f.1`, `0x7f000001` and `1.2.3`
/// as 127.0.0.1, 127.0.0.1 and 1.2.0.3, so a caller that checks `Url::host`
/// would see one host while another is dialled.
fn ends_in_a_number(host: &str) -> bool {
    let host = host.strip_suffix('.').unwrap_or(host);
    let last = host.rsplit('.').next().unwrap_or("");
    let hex = last.strip_prefix("0x").or_else(|| last.strip_prefix("0X"));
    match hex {
        Some(digits) => digits.bytes().all(|b| b.is_ascii_hexdigit()),
        None => !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()),
    }
}
