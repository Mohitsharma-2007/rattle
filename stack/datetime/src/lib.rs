//! `datetime`: calendar dates, times of day, time zones and the date
//! formats of the web (RFC 3339 and HTTP dates). See issue #241 (part of
//! #69).
//!
//! Owns: `calendar` (dates and weekdays), `duration` (ISO 8601 durations),
//! `zone` (offsets, POSIX rules and TZif zone files), `DateTime` here (an
//! instant written in one offset, with RFC 3339 text), `http` (HTTP dates)
//! and `pattern` (a `DateTime` written by a pattern of fields). Never
//! absorbs: reading the clock or the disk; "now" and a zone file's bytes are
//! arguments, so each rule can be tested on its own. No crates and no
//! `unsafe`.
//!
//! The properties `DateTime` keeps, tested in `tests.rs`: an instant and
//! its date and time in any offset convert both ways, across leap days and
//! before 1970; RFC 3339 text is written with four-digit years (0000 to
//! 9999) and a fraction only when there is one, and read strictly (the
//! date must exist, hours below 24, a leap second `:60` refused, `-00:00`
//! read as UTC). `parse(format(x)) == x` when the offset is a whole number
//! of minutes.

pub mod calendar;
pub mod duration;
pub mod http;
pub mod pattern;
pub mod zone;

use calendar::Date;
use zone::{Offset, Zone};

/// An instant, as the date and time it is in one offset from UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateTime {
    date: Date,
    /// Seconds after midnight, below 86 400.
    seconds: u32,
    nanos: u32,
    offset: Offset,
}

/// The first and last days four-digit years can write: 0000-01-01 and 9999-12-31.
const FIRST_DAY: i64 = -719_528;
const LAST_DAY: i64 = 2_932_896;

impl DateTime {
    /// The instant `seconds` and `nanos` after the epoch, as it is at
    /// `offset`, if its year there is 0000 to 9999 and `nanos` is below a
    /// second.
    pub fn from_unix(seconds: i64, nanos: u32, offset: Offset) -> Option<DateTime> {
        let local = seconds.checked_add(i64::from(offset.seconds()))?;
        let days = local.div_euclid(86_400);
        if nanos >= 1_000_000_000 || !(FIRST_DAY..=LAST_DAY).contains(&days) {
            return None;
        }
        Some(DateTime { date: Date::from_days(days), seconds: local.rem_euclid(86_400) as u32, nanos, offset })
    }

    /// The instant as it is in `zone`.
    pub fn in_zone(seconds: i64, nanos: u32, zone: &Zone) -> Option<DateTime> {
        DateTime::from_unix(seconds, nanos, zone.offset(seconds))
    }

    /// A date and time of day at `offset`, if the time exists.
    pub fn new(date: Date, hour: u32, minute: u32, second: u32, nanos: u32, offset: Offset) -> Option<DateTime> {
        let fits = hour < 24 && minute < 60 && second < 60 && nanos < 1_000_000_000;
        let in_range = (FIRST_DAY..=LAST_DAY).contains(&date.days());
        (fits && in_range).then(|| DateTime { date, seconds: hour * 3600 + minute * 60 + second, nanos, offset })
    }

    /// Seconds since the epoch.
    pub fn unix(&self) -> i64 {
        self.date.days() * 86_400 + i64::from(self.seconds) - i64::from(self.offset.seconds())
    }

    pub fn nanos(&self) -> u32 {
        self.nanos
    }

    pub fn date(&self) -> Date {
        self.date
    }

    pub fn offset(&self) -> Offset {
        self.offset
    }

    /// Hour, minute and second.
    pub fn time(&self) -> (u32, u32, u32) {
        (self.seconds / 3600, self.seconds / 60 % 60, self.seconds % 60)
    }

    /// RFC 3339 text: `2024-02-29T23:59:59Z`, `1994-11-06T03:49:37.5-05:00`.
    /// A numeric offset is truncated to whole minutes without changing the
    /// local time. If the offset contains seconds, convert to UTC with
    /// `DateTime::from_unix(self.unix(), self.nanos(), Offset::UTC)` first
    /// to preserve the instant, when the UTC year is 0000 to 9999.
    pub fn rfc3339(&self) -> String {
        let (h, m, s) = self.time();
        let d = self.date;
        let mut out = format!("{:04}-{:02}-{:02}T{h:02}:{m:02}:{s:02}", d.year(), d.month(), d.day());
        if self.nanos > 0 {
            let fraction = format!("{:09}", self.nanos);
            out.push('.');
            out.push_str(fraction.trim_end_matches('0'));
        }
        match self.offset.seconds() {
            0 => out.push('Z'),
            east => {
                let minutes = east.abs() / 60;
                out.push_str(&format!("{}{:02}:{:02}", if east < 0 { '-' } else { '+' }, minutes / 60, minutes % 60));
            }
        }
        out
    }

    /// Read RFC 3339 text (`date-time` of section 5.6). `T` and `Z` may be
    /// lower case; a fraction past nine digits is cut.
    pub fn parse_rfc3339(text: &str) -> Option<DateTime> {
        // RFC 3339 is ASCII-only; rejecting non-ASCII upfront also guarantees
        // that every byte index below is a char boundary, so the `&str`
        // slices cannot panic on multi-byte UTF-8.
        if !text.is_ascii() {
            return None;
        }
        let b = text.as_bytes();
        if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't') || b[13] != b':' || b[16] != b':' {
            return None;
        }
        let date = Date::new(digits(&text[0..4])?.into(), digits(&text[5..7])?, digits(&text[8..10])?)?;
        let (hour, minute, second) = (digits(&text[11..13])?, digits(&text[14..16])?, digits(&text[17..19])?);
        let mut rest = &text[19..];
        let mut nanos = 0;
        if let Some(after) = rest.strip_prefix('.') {
            let end = after.find(|c: char| !c.is_ascii_digit()).unwrap_or(after.len());
            if end == 0 {
                return None;
            }
            let kept = &after[..end.min(9)];
            nanos = digits(kept)? * 10u32.pow(9 - kept.len() as u32);
            rest = &after[end..];
        }
        let offset = match rest {
            "Z" | "z" => 0,
            _ => {
                let sign = match rest.as_bytes().first()? {
                    b'+' => 1,
                    b'-' => -1,
                    _ => return None,
                };
                let r = rest.as_bytes();
                if r.len() != 6 || r[3] != b':' {
                    return None;
                }
                let (h, m) = (digits(&rest[1..3])?, digits(&rest[4..6])?);
                if h > 23 || m > 59 {
                    return None;
                }
                sign * (h * 60 + m) as i32 * 60
            }
        };
        DateTime::new(date, hour, minute, second, nanos, Offset::east(offset)?)
    }
}

/// `text` if it is all ASCII digits.
fn digits(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod duration_tests;
