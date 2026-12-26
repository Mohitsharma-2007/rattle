//! Dates, zones and RFC 3339 text against instants worked out by hand.

use crate::calendar::{is_leap, Date, Weekday};
use crate::zone::{Offset, Zone, ZoneError};
use crate::DateTime;

fn east(seconds: i32) -> Offset {
    Offset::east(seconds).unwrap()
}

#[test]
fn offset_east_accepts_only_less_than_a_day_without_overflow() {
    for seconds in [i32::MIN, -86_401, -86_400, 86_400, 86_401, i32::MAX] {
        assert_eq!(Offset::east(seconds), None, "{seconds}");
    }
    for seconds in [-86_399, -1, 0, 1, 86_399] {
        assert_eq!(Offset::east(seconds).unwrap().seconds(), seconds, "{seconds}");
    }
}

#[test]
fn the_calendar_counts_every_day_from_year_0_to_9999() {
    // Every day, from a count that knows only the length of the months.
    let (mut year, mut month, mut day) = (0i64, 1u32, 1u32);
    let mut weekday = 6; // 0000-01-01 was a Saturday
    for days in -719_528..=2_932_896i64 {
        let date = Date::new(year, month, day).unwrap();
        assert_eq!(Date::from_days(days), date, "day {days}");
        assert_eq!((date.days(), date.weekday().from_sunday()), (days, weekday), "{date:?}");
        let length = match month {
            2 if is_leap(year) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        assert_eq!(Date::new(year, month, length + 1), None);
        weekday = (weekday + 1) % 7;
        if day < length {
            day += 1;
        } else if month < 12 {
            (month, day) = (month + 1, 1);
        } else {
            (year, month, day) = (year + 1, 1, 1);
        }
    }
    assert_eq!((year, month, day), (10_000, 1, 1));
    assert!(is_leap(2000) && is_leap(2024) && !is_leap(1900) && !is_leap(2100) && !is_leap(2023));
    assert_eq!((Date::new(2024, 0, 1), Date::new(2024, 13, 1), Date::new(2024, 1, 0)), (None, None, None));
    assert_eq!(Date::new(2024, 2, 28).unwrap().add_days(1), Date::new(2024, 2, 29).unwrap());
    assert_eq!(Date::new(2024, 3, 1).unwrap().add_days(-1), Date::new(2024, 2, 29).unwrap());
    // The second Sunday of March 2024, the first of November, the last of October.
    let nth = |y, m, w| Date::nth_weekday(y, m, w, Weekday::Sunday).unwrap();
    assert_eq!(nth(2024, 3, 2), Date::new(2024, 3, 10).unwrap());
    assert_eq!(nth(2024, 11, 1), Date::new(2024, 11, 3).unwrap());
    assert_eq!(nth(2024, 10, 5), Date::new(2024, 10, 27).unwrap());
    assert_eq!(nth(2024, 9, 5), Date::new(2024, 9, 29).unwrap());
    assert_eq!(Date::nth_weekday(2024, 3, 0, Weekday::Sunday), None);
}

#[test]
fn rfc3339_text_is_written_and_read_strictly() {
    let at = |t, nanos, offset| DateTime::from_unix(t, nanos, east(offset)).unwrap();
    assert_eq!(at(784_111_777, 0, 0).rfc3339(), "1994-11-06T08:49:37Z");
    assert_eq!(at(784_111_777, 500_000_000, -5 * 3600).rfc3339(), "1994-11-06T03:49:37.5-05:00");
    assert_eq!(at(951_782_399, 123_456_789, 0).rfc3339(), "2000-02-28T23:59:59.123456789Z");
    assert_eq!(at(1_720_094_400, 0, 5 * 3600 + 1800).rfc3339(), "2024-07-04T17:30:00+05:30");
    assert_eq!(at(-1, 0, 0).rfc3339(), "1969-12-31T23:59:59Z");
    assert_eq!(at(-62_167_219_200, 0, 0).rfc3339(), "0000-01-01T00:00:00Z");
    assert_eq!(at(253_402_300_799, 0, 0).rfc3339(), "9999-12-31T23:59:59Z");
    assert_eq!(DateTime::from_unix(253_402_300_800, 0, Offset::UTC), None);
    assert_eq!(DateTime::from_unix(253_402_300_799, 0, east(1)), None);
    assert_eq!(DateTime::from_unix(0, 1_000_000_000, Offset::UTC), None);
    let time = at(784_111_777, 0, -5 * 3600);
    assert_eq!((time.unix(), time.time(), time.date()), (784_111_777, (3, 49, 37), Date::new(1994, 11, 6).unwrap()));

    let read = |text: &str| DateTime::parse_rfc3339(text).map(|t| (t.unix(), t.nanos(), t.offset().seconds()));
    assert_eq!(read("1994-11-06T08:49:37Z"), Some((784_111_777, 0, 0)));
    assert_eq!(read("1994-11-06t03:49:37.5-05:00"), Some((784_111_777, 500_000_000, -18_000)));
    assert_eq!(read("1994-11-06T08:49:37.1234567891z"), Some((784_111_777, 123_456_789, 0)));
    assert_eq!(read("1994-11-06T08:49:37-00:00"), Some((784_111_777, 0, 0)));
    assert_eq!(read("2024-02-29T00:00:00+14:00"), Some((1_709_164_800 - 14 * 3600, 0, 50_400)));
    for text in [
        "", "1994-11-06", "1994-11-06T08:49:37", "1994-11-06 08:49:37Z", "1994-11-06T08:49:60Z", "1994-11-06T24:00:00Z",
        "1994-11-31T08:49:37Z", "2023-02-29T00:00:00Z", "1994-1-06T08:49:37Z", "1994-11-06T08:49:37.Z", "1994-11-06T08:49:37+5:00",
        "1994-11-06T08:49:37+24:00", "1994-11-06T08:49:37+05:60", "1994-11-06T08:49:37+0500", "1994-11-06T08:49:37ZZ",
        "+994-11-06T08:49:37Z", "1994-11-06T08:49:37 Z",
    ] {
        assert_eq!(read(text), None, "{text:?}");
    }
    // What is written is read back, across the calendar and the offsets.
    for t in (-62_167_132_800i64..253_402_200_000).step_by(98_765_431) {
        for (nanos, offset) in [(0, 0), (1, -3600), (999_999_999, 45 * 60), (250_000_000, -(9 * 3600 + 30 * 60))] {
            let time = at(t, nanos, offset);
            assert_eq!(DateTime::parse_rfc3339(&time.rfc3339()), Some(time), "{t}");
        }
    }
}

#[test]
fn rfc3339_rejects_non_ascii_without_panicking() {
    // RFC 3339 is ASCII-only. Non-ASCII input must return None, never panic
    // on a mid-char byte slice. Regression: "2024-02-29T23:59:5éZ" panicked
    // with "end byte index 19 is not a char boundary".
    let read = |text: &str| DateTime::parse_rfc3339(text);
    for text in [
        // The exact regression input: é is 2 bytes at offset 18..20, so
        // &text[17..19] used to panic on byte 19.
        "2024-02-29T23:59:5éZ",
        // Multi-byte char at each structural position.
        "2024-02-29T23:59:5é+00:00",       // é in the seconds field
        "2024-02-29T23:59:5é.5Z",          // é then a fraction
        "2024-02-29T23:59:5.5éZ",          // é in the fraction
        "2024-02-29T23:59:5.5+00:0é",      // é in the offset minutes
        "2024-02-29T23:59:5+00:0éZ",       // é in the offset
        "2024-02-29T23:59:5Zé",            // é after Z
        "2024-02-29T23:59:é5Z",            // é in the seconds (different position)
        "2024-02-29T23:5é:59Z",            // é in the minutes
        "2024-02-29T2é:59:59Z",            // é in the hours
        "2024-02-29éT23:59:59Z",           // é after the day
        "2024-02é9T23:59:59Z",             // é in the day
        "2024-0é-29T23:59:59Z",            // é in the month
        "202é-02-29T23:59:59Z",            // é in the year
        // 3-byte and 4-byte UTF-8 characters.
        "2024-02-29T23:59:5€Z",            // € is 3 bytes
        "2024-02-29T23:59:5🦀Z",           // 🦀 is 4 bytes
        // Multi-byte char right at the 19-byte boundary.
        "2024-02-29T23:59:5é",             // truncated, é at the end
        "2024-02-29T23:59:5é+",
        // Non-ASCII whitespace and control chars.
        "2024-02-29T23:59:5\u{00A0}Z",     // non-breaking space
        "2024-02-29T23:59:5\u{2028}Z",     // line separator
    ] {
        assert_eq!(read(text), None, "{text:?}");
    }
    // Valid ASCII input still parses strictly.
    assert!(read("2024-02-29T23:59:59Z").is_some());
    assert!(read("2024-02-29T23:59:59.123Z").is_some());
    assert!(read("2024-02-29T23:59:59+05:30").is_some());
}

/// A TZif file: a version 1 part with the same data, then the 64-bit part
/// and the footer, as `zic` writes them.
fn tzif(changes: &[(i64, u8)], types: &[(i32, u8, u8)], chars: &[u8], leaps: u32, footer: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for width in [4, 8] {
        out.extend(b"TZif2");
        out.extend([0; 15]);
        for count in [0, 0, leaps, changes.len() as u32, types.len() as u32, chars.len() as u32] {
            out.extend(count.to_be_bytes());
        }
        for &(at, _) in changes {
            match width {
                4 => out.extend((at.clamp(i32::MIN.into(), i32::MAX.into()) as i32).to_be_bytes()),
                _ => out.extend(at.to_be_bytes()),
            }
        }
        out.extend(changes.iter().map(|&(_, index)| index));
        for &(offset, dst, name) in types {
            out.extend(offset.to_be_bytes());
            out.extend([dst, name]);
        }
        out.extend(chars);
        out.extend(std::iter::repeat_n(0, leaps as usize * (width + 4)));
    }
    out.extend(format!("\n{footer}\n").bytes());
    out
}

const YORK_TYPES: [(i32, u8, u8); 3] = [(-17_762, 0, 0), (-14_400, 1, 4), (-18_000, 0, 8)];
const YORK_CHARS: &[u8] = b"LMT\0EDT\0EST\0";

fn york() -> Vec<u8> {
    tzif(&[(-2_717_650_800, 2), (1_710_054_000, 1), (1_730_613_600, 2)], &YORK_TYPES, YORK_CHARS, 0, "EST5EDT,M3.2.0,M11.1.0")
}

#[test]
fn a_zone_file_and_its_rule_give_the_offset_at_each_instant() {
    let zone = Zone::tzif(&york()).unwrap();
    let local = |t| {
        let local = zone.at(t);
        (local.offset.seconds(), local.dst, local.abbreviation)
    };
    // Before the first change: the first type, local mean time.
    assert_eq!(local(-2_717_650_801), (-17_762, false, "LMT".into()));
    assert_eq!(local(-2_717_650_800), (-18_000, false, "EST".into()));
    // The listed changes of 2024, to the second.
    assert_eq!(local(1_710_053_999), (-18_000, false, "EST".into()));
    assert_eq!(local(1_710_054_000), (-14_400, true, "EDT".into()));
    assert_eq!(local(1_730_613_599), (-14_400, true, "EDT".into()));
    // From the last change on, the footer's rule: 2025's changes are not listed.
    assert_eq!(local(1_730_613_600), (-18_000, false, "EST".into()));
    assert_eq!(local(1_741_503_599).0, -18_000);
    assert_eq!(local(1_741_503_600), (-14_400, true, "EDT".into()));
    assert_eq!(local(1_762_063_199).0, -14_400);
    assert_eq!(local(1_762_063_200).0, -18_000);
    let summer = DateTime::in_zone(1_720_094_400, 0, &zone).unwrap();
    assert_eq!(summer.rfc3339(), "2024-07-04T08:00:00-04:00");
    assert_eq!(summer.unix(), 1_720_094_400);

    // South of the equator, daylight time spans the new year.
    let sydney = Zone::posix("AEST-10AEDT,M10.1.0,M4.1.0/3").unwrap();
    for (t, offset) in [(1_743_868_799, 39_600), (1_743_868_800, 36_000), (1_759_593_599, 36_000), (1_759_593_600, 39_600), (1_735_689_600, 39_600)] {
        assert_eq!(sydney.offset(t).seconds(), offset, "{t}");
    }
    // A zone with no daylight time, a quoted name, and a fixed zone.
    let india = Zone::posix("IST-5:30").unwrap();
    assert_eq!((india.offset(0).seconds(), india.at(0).abbreviation), (19_800, "IST".into()));
    assert_eq!(Zone::posix("<+0330>-3:30").unwrap().offset(0).seconds(), 12_600);
    assert_eq!(Zone::fixed("UTC", Offset::UTC).offset(1_720_094_400), Offset::UTC);

    // The system's own file, where there is one, agrees.
    if let Ok(bytes) = std::fs::read("/usr/share/zoneinfo/America/New_York") {
        let system = Zone::tzif(&bytes).unwrap();
        for t in [-2_717_650_801, 0, 1_710_053_999, 1_710_054_000, 1_720_094_400, 1_741_503_600, 1_762_063_200, 4_102_444_800 + 180 * 86_400] {
            assert_eq!(system.offset(t), zone.offset(t), "{t}");
        }
    }
}

#[test]
fn a_zone_file_that_is_wrong_anywhere_is_refused() {
    let good = york();
    for cut in [0, 3, 20, 44, 60, good.len() - 30, good.len() - 1] {
        assert!(Zone::tzif(&good[..cut]).is_err(), "cut at {cut}");
    }
    let mut magic = good.clone();
    magic[0] = b'X';
    assert_eq!(Zone::tzif(&magic), Err(ZoneError::NotTzif));
    let bad_index = tzif(&[(0, 3)], &YORK_TYPES, YORK_CHARS, 0, "EST5");
    assert_eq!(Zone::tzif(&bad_index), Err(ZoneError::Malformed));
    let unordered = tzif(&[(10, 1), (10, 2)], &YORK_TYPES, YORK_CHARS, 0, "EST5");
    assert_eq!(Zone::tzif(&unordered), Err(ZoneError::Malformed));
    let bad_name = tzif(&[], &[(0, 0, 12)], YORK_CHARS, 0, "");
    assert_eq!(Zone::tzif(&bad_name), Err(ZoneError::Malformed));
    let day_long = tzif(&[], &[(86_400, 0, 0)], YORK_CHARS, 0, "");
    assert_eq!(Zone::tzif(&day_long), Err(ZoneError::Malformed));
    let leaps = tzif(&[], &YORK_TYPES, YORK_CHARS, 1, "EST5");
    assert_eq!(Zone::tzif(&leaps), Err(ZoneError::LeapSeconds));
    let rule = tzif(&[], &YORK_TYPES, YORK_CHARS, 0, "EST5EDT,M3.2.0");
    assert_eq!(Zone::tzif(&rule), Err(ZoneError::BadRule));
    for text in ["", "E5", "EST", "EST5EDT,M13.2.0,M11.1.0", "EST5EDT,M3.0.0,M11.1.0", "EST5EDT,M3.2.7,M11.1.0", "EST5x"] {
        assert_eq!(Zone::posix(text), Err(ZoneError::BadRule), "{text:?}");
    }
    // An empty footer leaves the last listed type in force.
    let fixed = tzif(&[(0, 1)], &YORK_TYPES, YORK_CHARS, 0, "");
    assert_eq!(Zone::tzif(&fixed).unwrap().offset(4_000_000_000).seconds(), -14_400);
}

#[test]
fn a_rule_whose_daylight_time_spans_new_year_uses_the_right_year() {
    // Daylight time ends on 2022-12-31T23:00Z: the first Sunday of January
    // 2023 at 00:00 local daylight (+01:00), not January 2022.
    let ends_at_new_year = Zone::posix("STD0DST,M3.2.0,M1.1.0/0").unwrap();
    let local = |zone: &Zone, t| {
        let local = zone.at(t);
        (local.offset.seconds(), local.dst, local.abbreviation)
    };
    assert_eq!(local(&ends_at_new_year, 167_252_7599), (3600, true, "DST".into()));
    assert_eq!(local(&ends_at_new_year, 167_252_7600), (0, false, "STD".into()));
    assert_eq!(local(&ends_at_new_year, 167_252_9400), (0, false, "STD".into()));
    // The other way round: daylight time begins on 2023-01-01T00:00Z.
    let starts_at_new_year = Zone::posix("STD0DST,M1.1.0/0,M3.2.0").unwrap();
    assert_eq!(local(&starts_at_new_year, 167_253_1199), (0, false, "STD".into()));
    assert_eq!(local(&starts_at_new_year, 167_253_1200), (3600, true, "DST".into()));
    assert_eq!(local(&starts_at_new_year, 167_858_2799), (3600, true, "DST".into()));
    assert_eq!(local(&starts_at_new_year, 167_858_2800), (0, false, "STD".into()));

    // Write out the changes of 1990 to 2038 in a zone file, and compare each
    // rule with it at every transition (one second either side) and between.
    let day = |year, month, week| Date::nth_weekday(year, month, week, Weekday::Sunday).unwrap().days() * 86_400;
    let mut ends = Vec::new();
    let mut starts = Vec::new();
    for year in 1988..=2039 {
        ends.push((day(year, 1, 1) - 3600, 0));   // M1.1.0/0 in +01:00
        ends.push((day(year, 3, 2) + 7200, 1));   // M3.2.0/2 in +00:00
        starts.push((day(year, 1, 1), 1));        // M1.1.0/0 in +00:00
        starts.push((day(year, 3, 2) + 3600, 0)); // M3.2.0/2 in +01:00
    }
    // Before the first January end, daylight time was already in force
    // from the March start of the previous year.
    ends.push((day(1987, 3, 2) + 7200, 1));
    ends.sort_by_key(|&(t, _)| t);
    starts.sort_by_key(|&(t, _)| t);
    let types = [(0, 0, 0), (3600, 1, 4)];
    let explicit_ends = Zone::tzif(&tzif(&ends, &types, b"STD\0DST\0", 0, "")).unwrap();
    let explicit_starts = Zone::tzif(&tzif(&starts, &types, b"STD\0DST\0", 0, "")).unwrap();
    for (rule, explicit, changes) in [
        (&ends_at_new_year, &explicit_ends, &ends),
        (&starts_at_new_year, &explicit_starts, &starts),
    ] {
        for &(t, _) in changes {
            for t in [t - 1, t] {
                assert_eq!(rule.offset(t), explicit.offset(t), "{t}");
                assert_eq!(rule.at(t), explicit.at(t), "{t}");
            }
        }
        for year in 1990..=2038 {
            for month in 1..=12 {
                let t = Date::new(year, month, 15).unwrap().days() * 86_400;
                assert_eq!(rule.offset(t), explicit.offset(t), "{year}-{month}");
            }
        }
    }
}

#[test]
fn rules_whose_daylight_overlaps_or_repeats_a_change_stay_in_daylight_all_year() {
    let local = |zone: &Zone, t| {
        let local = zone.at(t);
        (local.offset.seconds(), local.dst, local.abbreviation)
    };
    // Rule::parse accepts a rule whose daylight time runs past the next start,
    // and one whose start and end are the same instant. Pairing each start with
    // its own end keeps both in daylight time all year.
    for (text, daylight) in [
        ("STD0DST,M1.1.0/-3,M12.5.0/167", (3600, true, "DST".into())),
        ("EST5EDT,M1.1.0/0,M1.1.0/1", (-14_400, true, "EDT".into())),
    ] {
        let zone = Zone::posix(text).unwrap();
        let from = Date::new(1990, 1, 1).unwrap().days() * 86_400;
        let to = Date::new(2039, 1, 1).unwrap().days() * 86_400;
        for t in (from..to).step_by(3600) {
            assert_eq!(local(&zone, t), daylight, "{text} at {t}");
        }
    }
}

/// Midnight UTC at the start of a date.
fn midnight(year: i64, month: u32, day: u32) -> i64 {
    Date::new(year, month, day).unwrap().days() * 86_400
}

/// That `rule` goes from standard to daylight time, or back, exactly at `t`.
fn changes_at(rule: &str, t: i64, to_daylight: bool) {
    let zone = Zone::posix(rule).unwrap();
    assert_eq!((zone.at(t - 1).dst, zone.at(t).dst), (!to_daylight, to_daylight), "{rule} at {t}");
}

#[test]
fn jn_never_counts_29_february_and_n_does() {
    for (day, leap, other) in [
        ("J59", (2, 28), (2, 28)),
        ("J60", (3, 1), (3, 1)),
        ("J060", (3, 1), (3, 1)),
        ("58", (2, 28), (2, 28)),
        ("59", (2, 29), (3, 1)),
        ("60", (3, 1), (3, 2)),
    ] {
        for (year, (month, of_month)) in [(2024, leap), (2023, other)] {
            let t = midnight(year, month, of_month);
            changes_at(&format!("STD0DST,{day}/0,J300"), t, true);
            // The end is read in daylight time, an hour ahead.
            changes_at(&format!("STD0DST,J1,{day}/1"), t, false);
        }
    }
}

#[test]
fn every_jn_and_n_day_of_a_leap_year_and_another_matches_a_plain_count() {
    for year in [2023, 2024] {
        // Every day of the year and the 1 January after it, with the count of
        // days before it, and its number if 29 February is left out.
        let mut days = Vec::new();
        let mut julian = 0;
        for month in 1..=12 {
            for day in 1..=crate::calendar::days_in_month(year, month) {
                let leap_day = (month, day) == (2, 29);
                julian += u32::from(!leap_day);
                days.push((midnight(year, month, day), days.len(), (!leap_day).then_some(julian)));
            }
        }
        assert_eq!((days.len(), julian), (if year == 2024 { 366 } else { 365 }, 365));
        days.push((midnight(year + 1, 1, 1), days.len(), None));
        let rules = (1..=365).map(|n| (format!("J{n}"), None, Some(n)));
        let rules = rules.chain((0..=365).map(|n| (n.to_string(), Some(n), None)));
        for (text, counted, julian) in rules {
            // Daylight time from 00:00 to 11:00 UTC of the one day.
            let zone = Zone::posix(&format!("STD0DST,{text}/0,{text}/12")).unwrap();
            // The year before has its day 365 on 1 January of this one if it has 365 days.
            let spills = counted == Some(365) && !is_leap(year - 1);
            for &(t, count, number) in &days[..days.len() - 1] {
                let named = counted == Some(count) || julian.is_some() && julian == number;
                let expected = named || spills && count == 0;
                for (t, dst) in [(t - 1, false), (t, expected), (t + 39_599, expected), (t + 39_600, false)] {
                    assert_eq!(zone.at(t).dst, dst, "{text} in {year} at {t}");
                }
            }
            if counted == Some(365) && !is_leap(year) {
                changes_at(&format!("STD0DST,{text}/0,{text}/12"), days[365].0, true);
            }
        }
    }
}

#[test]
fn jn_and_n_days_take_a_time_of_any_sign_and_mix_with_each_other_and_with_m() {
    // The time defaults to 02:00 and may be negative or past a day.
    changes_at("STD0DST,J60,J300", midnight(2024, 3, 1) + 7200, true);
    changes_at("STD0DST,59,J300", midnight(2024, 2, 29) + 7200, true);
    changes_at("STD0DST,J60/-1,J300", midnight(2024, 2, 29) + 23 * 3600, true);
    changes_at("STD0DST,59/49:30:15,J300", midnight(2024, 3, 2) + 3600 + 1815, true);
    changes_at("STD0DST,J1,59/-167", midnight(2024, 2, 22) + 3600 - 3600, false);
    changes_at("STD0DST,J1,J60/167", midnight(2024, 3, 7) + 23 * 3600 - 3600, false);
    for (rule, start, end) in [
        ("EST5EDT,M3.2.0,J300", (3, 10), (10, 27)),
        ("EST5EDT,59,M11.1.0", (2, 29), (11, 3)),
        ("EST5EDT,J60,300", (3, 1), (10, 27)),
    ] {
        changes_at(rule, midnight(2024, start.0, start.1) + 7 * 3600, true);
        changes_at(rule, midnight(2024, end.0, end.1) + 6 * 3600, false);
    }
    // South of the equator, daylight time spans the new year.
    let south = "AEST-10AEDT,J274,90/3";
    for year in [2023, 2024] {
        changes_at(south, midnight(year, 10, 1) - 8 * 3600, true);
    }
    changes_at(south, midnight(2023, 4, 1) - 8 * 3600, false);
    changes_at(south, midnight(2024, 3, 31) - 8 * 3600, false);
    assert!(Zone::posix(south).unwrap().at(midnight(2024, 1, 1)).dst);
}

#[test]
fn a_jn_or_n_change_at_the_turn_of_the_year_is_found_in_the_next_or_last_year() {
    // 00:00 on 1 January east of Greenwich is still December in UTC, and
    // 23:00 on 31 December west of it is already January.
    changes_at("NZST-12NZDT,J1/0,J100", midnight(2024, 1, 1) - 12 * 3600, true);
    changes_at("NZST-12NZDT,J100,0/0", midnight(2024, 1, 1) - 13 * 3600, false);
    changes_at("AAA12BBB,J365/23,J100", midnight(2024, 1, 1) + 11 * 3600, true);
    changes_at("AAA12BBB,J100,J365/23", midnight(2024, 1, 1) + 10 * 3600, false);
    // Daylight time all year, as RFC 8536 writes it.
    let always = Zone::posix("EST5EDT,0/0,J365/25").unwrap();
    for t in (midnight(1999, 1, 1)..midnight(2030, 1, 1)).step_by(3600) {
        assert!(always.at(t).dst, "{t}");
    }
    // The start named by 2022 is on 1 January 2023, and its end on 1 January
    // 2024: just before that end, the start two years back is the one that holds.
    let late = "AAA12BBB,J365/25,365/2";
    assert!(Zone::posix(late).unwrap().at(midnight(2024, 1, 1) + 13 * 3600 - 1).dst);
    // Day 365 of the leap year 2024 is its 31 December: one day of standard time.
    changes_at(late, midnight(2024, 12, 31) + 13 * 3600, false);
    changes_at(late, midnight(2025, 1, 1) + 13 * 3600, true);
}

#[test]
fn a_jn_or_n_day_out_of_range_or_badly_written_is_refused() {
    let long = format!("J{}", "9".repeat(100_000));
    for day in ["J0", "J366", "366", "J", "", "-1", "+1", "J-1", "J+1", "j60", "J0060", "0059", "J60.", "60J", "JJ60", "J 60", "J60/", "59/168", "99999999999999999999", &long] {
        for rule in [format!("EST5EDT,{day},J300"), format!("EST5EDT,J60,{day}")] {
            assert_eq!(Zone::posix(&rule), Err(ZoneError::BadRule), "{:?}", &rule[..rule.len().min(40)]);
        }
    }
}

#[test]
fn a_zone_file_footer_may_name_days_of_the_year() {
    let file = tzif(&[], &YORK_TYPES, YORK_CHARS, 0, "EST5EDT,J60,300");
    let zone = Zone::tzif(&file).unwrap();
    let t = midnight(2024, 3, 1) + 7 * 3600;
    assert_eq!((zone.offset(t - 1).seconds(), zone.offset(t).seconds()), (-18_000, -14_400));
}

#[test]
fn new_rejects_out_of_range_time_without_overflow() {
    let day = Date::new(2024, 2, 29).unwrap();
    assert_eq!(DateTime::new(day, 24, 0, 0, 0, Offset::UTC), None);
    for (hour, minute, second, nanos) in [
        (u32::MAX, 0, 0, 0),
        (0, u32::MAX, 0, 0),
        (0, 0, u32::MAX, 0),
        (0, 0, 0, u32::MAX),
        (24, u32::MAX, u32::MAX, u32::MAX),
        (u32::MAX, u32::MAX, u32::MAX, u32::MAX),
    ] {
        assert_eq!(DateTime::new(day, hour, minute, second, nanos, Offset::UTC), None, "{hour} {minute} {second} {nanos}");
    }
    assert_eq!(DateTime::new(day, 23, 59, 59, 999_999_999, Offset::UTC).unwrap().rfc3339(), "2024-02-29T23:59:59.999999999Z");
}

#[test]
fn extreme_instants_in_a_zone_return_none_without_panicking() {
    // Both east and west rules, and a fixed zone either way, at the ends of i64.
    let cet = Zone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
    let est = Zone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap();
    let east_zone = Zone::fixed("EAST", east(39_600));
    let west_zone = Zone::fixed("WEST", east(-43_200));
    let york = Zone::tzif(&york()).unwrap();
    for zone in [&cet, &est, &east_zone, &west_zone, &york] {
        for t in [i64::MIN, i64::MAX] {
            assert_eq!(DateTime::in_zone(t, 0, zone), None, "{t}");
            assert_eq!(DateTime::in_zone(t, 999_999_999, zone), None, "{t}");
            // Zone::at and Zone::offset are public too: neither may panic.
            assert_eq!(zone.offset(t), zone.at(t).offset, "{t}");
        }
    }
    assert_eq!(DateTime::from_unix(i64::MIN, 0, Offset::UTC), None);
    assert_eq!(DateTime::from_unix(i64::MAX, 0, Offset::UTC), None);
}

#[test]
fn an_offset_with_seconds_is_written_in_whole_minutes_and_utc_keeps_the_instant() {
    // The seconds of the offset (+01:01:01) are dropped, with no change to the local time.
    let time = DateTime::from_unix(784_111_777, 0, east(3661)).unwrap();
    assert_eq!(time.rfc3339(), "1994-11-06T09:50:38+01:01");
    assert_eq!(DateTime::parse_rfc3339(&time.rfc3339()).map(|t| t.unix()), Some(time.unix() + 1));
    // Writing it in UTC first keeps the instant.
    let utc = DateTime::from_unix(time.unix(), time.nanos(), Offset::UTC).unwrap();
    assert_eq!(DateTime::parse_rfc3339(&utc.rfc3339()).map(|t| t.unix()), Some(time.unix()));
}
