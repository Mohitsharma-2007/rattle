# datetime

Calendar dates, UTC offsets, time zones, RFC 3339 and HTTP dates in plain Rust, for cookies, logs and anything that shows a time to a person. Tracking: [#241](https://github.com/openrattleorg/rattle/issues/241).

| Module | What | Notes |
|---|---|---|
| `calendar` | `Date`, `Weekday`, `is_leap`, `days_in_month`, `days_from_civil`, `civil_from_days` | The proleptic Gregorian calendar; `Date::new` refuses days that do not exist; `nth_weekday` finds "the second Sunday of March" (5 means the last) |
| `duration` | `Duration` | ISO 8601 durations `PnYnMnDTnHnMnS` (and `PnW` alone): parse and format, seconds only without years and months, added to a date with the month's end clamped |
| `zone` | `Offset`, `Zone`, `Local`, `ZoneError` | `Zone::tzif` reads a compiled zone file (version 1 to 4); `Zone::posix` reads a rule such as `EST5EDT,M3.2.0,M11.1.0`; `Zone::fixed` is one offset |
| `http` | `format`, `parse` | HTTP dates (RFC 9110 section 5.6.7), all three formats read, one written. Moved here from `files`, which re-exports it |
| `pattern` | `format`, `parse` | A `DateTime` written by a pattern of strftime-like fields; unknown fields, out-of-range values and trailing text are refused |
| (root) | `DateTime` | An instant with its offset: `from_unix`, `in_zone`, `new`, `unix`, `date`, `time`, `rfc3339`, `parse_rfc3339` |

## Time zones

The zone database is not bundled. Read the system's copy, for example `/usr/share/zoneinfo/Europe/Paris`, and pass its bytes to `Zone::tzif`. A zone file lists its changes up to some year; after the last one the rule in its footer gives the offset, so a file stays right for years after it was written. Before the first change the first local time type applies, as `zic` intends.

A rule names each of its two days in one of three ways: `Mm.w.d` (weekday `d`, 0 for Sunday, in week `w` of month `m`; week 5 is the last), `Jn` (day 1 to 365, never counting 29 February, so `J60` is always 1 March) or `n` (day 0 to 365, counting it, so `59` is 29 February in a leap year and 1 March otherwise). POSIX does not say what day `365` is in a year of 365 days; here it is 1 January of the next year. Each may be followed by `/time`, from `-167` to `167` hours, with minutes and seconds if wanted. A day or time out of range, or written any other way, is `ZoneError::BadRule`; a number has at most three digits.

A rule may put daylight time across the new year (the southern hemisphere), give names in angle brackets (`<+0330>-3:30`), and leave out the daylight offset (one hour ahead) or the change time (02:00).

## RFC 3339

`parse_rfc3339` takes only the strict form: `T` (or `t`) between date and time, `Z` or `±hh:mm`, and at most nanoseconds (more digits are cut, not rounded). A leap second (`:60`) and `+24:00` are refused; `-00:00` reads as UTC. `rfc3339` writes the fraction without trailing zeros.

RFC 3339 numeric offsets have minute precision. For offsets with seconds, `rfc3339` drops the offset seconds without adjusting the local clock time, so parsing its output yields a different instant. Convert to UTC first to preserve the instant. This returns `None` if the UTC date is outside years 0000–9999.

```rust
use datetime::{zone::Offset, DateTime};

fn utc_text(value: &DateTime) -> Option<String> {
    DateTime::from_unix(value.unix(), value.nanos(), Offset::UTC)
        .map(|utc| utc.rfc3339())
}
```

Parse a timestamp and read it in a fixed zone:

```rust
use datetime::{zone::{Offset, Zone}, DateTime};

fn main() {
    let dt = DateTime::parse_rfc3339("2024-02-29T23:59:59Z").unwrap();
    let cet = Zone::fixed("CET", Offset::east(3600).unwrap());
    let local = DateTime::in_zone(dt.unix(), dt.nanos(), &cet).unwrap();
    assert_eq!(local.rfc3339(), "2024-03-01T00:59:59+01:00");
}
```
## Patterns

`pattern::format` and `pattern::parse` write and read a `DateTime` by a
pattern of literal text and strftime-like fields. `%%` is a literal `%`.
The fields, all in English:

| Field | Writes | Reads |
|---|---|---|
| `%Y` | the year, four digits | exactly four digits |
| `%m` | the month, `01`–`12` | two digits |
| `%d` | the day of the month, `01`–`31` | two digits |
| `%H` | the hour, `00`–`23` | two digits |
| `%M` | the minute, `00`–`59` | two digits |
| `%S` | the second, `00`–`59` | two digits |
| `%f` | the fraction of a second: one to nine digits, trailing zeros cut, `0` when there is none | one to nine digits, scaled to nanoseconds |
| `%z` | `Z`, or `±hh:mm` | `Z` or `z`, or `±hh:mm` |
| `%a` / `%A` | the weekday name, `Sun` / `Sunday` | one of the seven |
| `%b` / `%B` | the month name, `Nov` / `November` | one of the twelve |

A pattern is refused — `format` and `parse` return `None` — when it names
an unknown field, ends in a `%`, or names the same information twice
(`%m` with `%B`, `%a` with `%A`). `parse` also refuses text that does not
match, a value out of range (a day that does not exist, hour 24, a leap
second `:60`, an offset of a day or more), a weekday name that is not the
weekday of the date the other fields give, and text left over after the
pattern is read. Matching is case sensitive, and a fraction reads as many
digits as it can, up to nine, so a digit after `%f` in the pattern would be
swallowed. Fields the pattern does not name read as 1970-01-01 00:00:00
UTC, so `parse("06/11/1994", "%d/%m/%Y")` is midnight on 1994-11-06. An
offset with seconds is written in whole minutes, its seconds dropped, as
`rfc3339` does; convert to UTC first to keep the instant, and the round
trip `parse(format(t)) == t` then holds for whole-minute offsets.

## Durations

`duration` reads and writes ISO 8601 durations: `PnYnMnDTnHnMnS`, or `PnW`
alone, with an optional fraction on the seconds (`.` or `,` when reading,
cut past nine digits) and an optional leading `-`. The designators are upper
case, the fields come in order and each at most once, `T` needs a time field
after it, and a number too large for a `u64` is refused, so `P`, `PT` and a
bare `T` are refused too. A zero duration is never negative and is written
`PT0S`.

The years, months, weeks, days and time of day stay in separate fields,
because a year or a month has no fixed length: `Duration::to_seconds` is
`None` when years or months are present, and `Duration::add_to_date` applies
the years and months to a `Date` first, clamping the day to the end of the
month when it does not exist there (31 January plus `P1M` is the last day of
February), then adds the weeks and days. A duration with a time of day cannot
be added to a date, nor can years or months whose day total does not fit
in an `i64`.

## What it does not do

- **Leap seconds.** A zone file that lists them is refused, as with Unix time.
- **Years before 0000 or after 9999** in `DateTime`: RFC 3339 has four digits for the year. `Date` itself has no limit.
- **Month and weekday names in other languages** (only English names are known).

## Tests

`stack/test.sh datetime`. They check every day from 0000-01-01 to 9999-12-31 against a count and the weekday, RFC 3339 against fixed instants, malformed text, and a round trip across the calendar and offsets, a hand-built zone file to the second around each change and under its rule, northern and southern rules, `Jn` and `n` days against a count of every day of a leap year and another, half-hour and quoted offsets, the system's New York file when there is one, and that zone files that are wrong anywhere (magic, length, indices, order, offsets, leap seconds, footer) are refused. The patterns are checked in `pattern/tests.rs` against the RFC 3339 examples, the field limits, malformed patterns and text, and a round trip over the calendar. The duration tests check the standard's examples, malformed text and the overflow limit, round trips, and adding to a date with the month's end clamped and huge year and month counts refused.
