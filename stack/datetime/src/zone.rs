//! Time zones: fixed offsets, POSIX `TZ` rules and the compiled zone files
//! (TZif, RFC 8536) that systems keep in `/usr/share/zoneinfo`.
//!
//! Owns: the offset from UTC at an instant. Never absorbs: finding or
//! reading a zone file (the caller passes its bytes), or the calendar.
//!
//! The properties it keeps, tested in `tests.rs`: a TZif file is read in
//! its 64-bit part (version 2 and later) or its only part (version 1); a
//! file whose counts, indices or order are wrong is refused, never read in
//! part; an instant before the first change has the first local time type
//! and one at or after the last change follows the footer's POSIX rule;
//! a POSIX rule `STDoffset[DST[offset][,start[/time],end[/time]]]` with
//! `Mm.w.d`, `Jn` or `n` days changes the clocks at the local time it
//! names, north and south of the equator. Leap-second files (`right/`) are
//! refused.

use crate::calendar::{days_from_civil, is_leap, Date, Weekday};

/// Seconds east of UTC, at most a day either way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Offset(i32);

impl Offset {
    pub const UTC: Offset = Offset(0);

    /// The offset `seconds` east of UTC, if it is less than a day.
    pub fn east(seconds: i32) -> Option<Offset> {
        (-86_400 < seconds && seconds < 86_400).then_some(Offset(seconds))
    }

    pub fn seconds(self) -> i32 {
        self.0
    }
}

/// Why a zone could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneError {
    NotTzif,
    Truncated,
    /// A count, index or offset out of range, or changes out of order.
    Malformed,
    /// The file counts leap seconds; use the plain (`posix/`) file.
    LeapSeconds,
    /// The POSIX rule cannot be read.
    BadRule,
}

/// One local time: its offset, whether it is daylight saving time, and
/// its abbreviation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Local {
    pub offset: Offset,
    pub dst: bool,
    pub abbreviation: String,
}

/// The day of a year on which a POSIX rule changes the clocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Day {
    /// `Mm.w.d`: the `week`th `weekday` of `month`.
    Weekday { month: u32, week: u32, weekday: Weekday },
    /// `Jn`: 1 to 365, never counting 29 February.
    Julian(u32),
    /// `n`: 0 to 365, counting 29 February. Day 365 of a year of 365 days
    /// is 1 January of the next.
    Counted(u32),
}

impl Day {
    /// The day in `year`, in days since 1970-01-01.
    fn days(self, year: i64) -> Option<i64> {
        let new_year = days_from_civil(year, 1, 1);
        match self {
            Day::Weekday { month, week, weekday } => Date::nth_weekday(year, month, week, weekday).map(Date::days),
            Day::Julian(n) => Some(new_year + i64::from(n) - 1 + i64::from(n >= 60 && is_leap(year))),
            Day::Counted(n) => Some(new_year + i64::from(n)),
        }
    }
}

/// A change of the clocks, once a year.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Change {
    day: Day,
    /// Seconds after local midnight.
    at: i32,
}

/// A POSIX `TZ` rule: standard time, and daylight saving time between two
/// changes each year.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    standard: Local,
    daylight: Option<(Local, Change, Change)>,
}

/// A time zone: the changes a zone file lists, then its rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zone {
    changes: Vec<(i64, usize)>,
    types: Vec<Local>,
    rule: Option<Rule>,
}

impl Zone {
    /// A zone that is always `offset`, named `name`.
    pub fn fixed(name: &str, offset: Offset) -> Zone {
        let local = Local { offset, dst: false, abbreviation: name.to_owned() };
        Zone { changes: Vec::new(), types: vec![local], rule: None }
    }

    /// A zone from a POSIX `TZ` rule such as `EST5EDT,M3.2.0,M11.1.0`.
    pub fn posix(rule: &str) -> Result<Zone, ZoneError> {
        let rule = Rule::parse(rule).ok_or(ZoneError::BadRule)?;
        Ok(Zone { changes: Vec::new(), types: vec![rule.standard.clone()], rule: Some(rule) })
    }

    /// A zone from the bytes of a TZif file.
    pub fn tzif(bytes: &[u8]) -> Result<Zone, ZoneError> {
        let mut input = Input(bytes);
        let (version, counts) = header(&mut input)?;
        if version == 0 {
            return block(&mut input, counts, 4);
        }
        input.take(block_len(counts, 4)?)?;
        let (_, counts) = header(&mut input)?;
        let mut zone = block(&mut input, counts, 8)?;
        let footer = input.0;
        let footer = footer.strip_prefix(b"\n").ok_or(ZoneError::Malformed)?;
        let end = footer.iter().position(|&b| b == b'\n').ok_or(ZoneError::Truncated)?;
        let text = std::str::from_utf8(&footer[..end]).map_err(|_| ZoneError::BadRule)?;
        if !text.is_empty() {
            zone.rule = Some(Rule::parse(text).ok_or(ZoneError::BadRule)?);
        }
        Ok(zone)
    }

    /// The local time at `t` seconds since the epoch.
    pub fn at(&self, t: i64) -> Local {
        let after_last = self.changes.last().is_none_or(|&(last, _)| t >= last);
        if let (true, Some(rule)) = (after_last, &self.rule) {
            return rule.at(t);
        }
        let before = self.changes.partition_point(|&(at, _)| at <= t);
        match before {
            0 => self.types[0].clone(),
            n => self.types[self.changes[n - 1].1].clone(),
        }
    }

    /// The offset from UTC at `t`.
    pub fn offset(&self, t: i64) -> Offset {
        self.at(t).offset
    }
}

impl Rule {
    fn parse(text: &str) -> Option<Rule> {
        let mut text = Text(text);
        let name = text.name()?;
        // POSIX offsets are west of UTC: EST5 is five hours behind.
        let standard_offset = -text.time()?;
        let standard = Local { offset: Offset::east(standard_offset)?, dst: false, abbreviation: name };
        if text.0.is_empty() {
            return Some(Rule { standard, daylight: None });
        }
        let name = text.name()?;
        let daylight_offset = if text.0.starts_with(',') { standard_offset + 3600 } else { -text.time()? };
        let daylight = Local { offset: Offset::east(daylight_offset)?, dst: true, abbreviation: name };
        text.eat(',')?;
        let start = text.change()?;
        text.eat(',')?;
        let end = text.change()?;
        text.0.is_empty().then_some(Rule { standard, daylight: Some((daylight, start, end)) })
    }

    fn at(&self, t: i64) -> Local {
        let Some((daylight, start, end)) = &self.daylight else { return self.standard.clone() };
        let standard = i64::from(self.standard.offset.0);
        // Work in the year of t's local standard time. A rule whose daylight
        // time spans New Year has a change in the year before or after that
        // one, so pair each start with its own end across those years. A day
        // 365 with a time past midnight can put a start in the year after its
        // own, so the year two before counts too.
        // Checked arithmetic keeps an extreme t from overflowing here.
        let Some(local) = t.checked_add(standard) else { return self.standard.clone() };
        let year = Date::from_days(local.div_euclid(86_400)).year();
        // Each change is at a local time: the start in standard time, the end in daylight time.
        let instant = |year: i64, change: &Change, offset: i64| -> Option<i64> {
            let seconds = change.day.days(year)?.checked_mul(86_400)?.checked_add(i64::from(change.at))?;
            seconds.checked_sub(offset)
        };
        let daylight_offset = i64::from(daylight.offset.0);
        let in_daylight = [year - 2, year - 1, year, year + 1].into_iter().any(|year| {
            let Some(starts) = instant(year, start, standard) else { return false };
            // An end that is not after the start belongs to the next year.
            let ends = instant(year, end, daylight_offset)
                .filter(|&ends| ends > starts)
                .or_else(|| instant(year + 1, end, daylight_offset));
            starts <= t && ends.is_some_and(|ends| t < ends)
        });
        if in_daylight { daylight.clone() } else { self.standard.clone() }
    }
}

struct Text<'a>(&'a str);

impl Text<'_> {
    fn eat(&mut self, c: char) -> Option<()> {
        self.0 = self.0.strip_prefix(c)?;
        Some(())
    }

    /// A zone name: three or more letters, or anything in `<...>`.
    fn name(&mut self) -> Option<String> {
        let (name, rest) = if let Some(rest) = self.0.strip_prefix('<') {
            let end = rest.find('>')?;
            (&rest[..end], &rest[end + 1..])
        } else {
            let end = self.0.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(self.0.len());
            self.0.split_at(end)
        };
        let ok = name.len() >= 3 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'-');
        self.0 = rest;
        ok.then(|| name.to_owned())
    }

    fn number(&mut self, max: i32) -> Option<i32> {
        let end = self.0.find(|c: char| !c.is_ascii_digit()).unwrap_or(self.0.len());
        if end == 0 || end > 3 {
            return None;
        }
        let n: i32 = self.0[..end].parse().ok()?;
        self.0 = &self.0[end..];
        (n <= max).then_some(n)
    }

    /// `[+-]hh[:mm[:ss]]`, in seconds.
    fn time(&mut self) -> Option<i32> {
        let sign = match self.0.as_bytes().first() {
            Some(b'-') => -1,
            Some(b'+') => 1,
            _ => 0,
        };
        if sign != 0 {
            self.0 = &self.0[1..];
        }
        let mut seconds = self.number(167)? * 3600;
        for unit in [60, 1] {
            if self.eat(':').is_none() {
                break;
            }
            seconds += self.number(59)? * unit;
        }
        Some(if sign == -1 { -seconds } else { seconds })
    }

    /// `Mm.w.d`, `Jn` or `n`, each with an optional `/time`.
    fn change(&mut self) -> Option<Change> {
        let day = if self.eat('M').is_some() {
            self.weekday_of_month()?
        } else if self.eat('J').is_some() {
            Day::Julian(self.number(365).filter(|&n| n >= 1)? as u32)
        } else {
            Day::Counted(self.number(365)? as u32)
        };
        let at = if self.eat('/').is_some() { self.time()? } else { 7200 };
        Some(Change { day, at })
    }

    /// `m.w.d`, after the `M`.
    fn weekday_of_month(&mut self) -> Option<Day> {
        let month = self.number(12)? as u32;
        self.eat('.')?;
        let week = self.number(5)? as u32;
        self.eat('.')?;
        let weekday = self.number(6)? as usize;
        let weekday = [
            Weekday::Sunday,
            Weekday::Monday,
            Weekday::Tuesday,
            Weekday::Wednesday,
            Weekday::Thursday,
            Weekday::Friday,
            Weekday::Saturday,
        ][weekday];
        (month >= 1 && week >= 1).then_some(Day::Weekday { month, week, weekday })
    }
}

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], ZoneError> {
        if self.0.len() < n {
            return Err(ZoneError::Truncated);
        }
        let (taken, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(taken)
    }

    fn u32(&mut self) -> Result<u32, ZoneError> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn time(&mut self, width: usize) -> Result<i64, ZoneError> {
        let b = self.take(width)?;
        Ok(match width {
            4 => i64::from(i32::from_be_bytes([b[0], b[1], b[2], b[3]])),
            _ => i64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]),
        })
    }
}

/// isutcnt, isstdcnt, leapcnt, timecnt, typecnt, charcnt.
type Counts = [usize; 6];

fn header(input: &mut Input) -> Result<(u8, Counts), ZoneError> {
    if input.take(4).map_err(|_| ZoneError::NotTzif)? != b"TZif" {
        return Err(ZoneError::NotTzif);
    }
    let version = match input.take(1)?[0] {
        0 => 0,
        b @ b'2'..=b'4' => b,
        _ => return Err(ZoneError::NotTzif),
    };
    input.take(15)?;
    let mut counts = [0; 6];
    for count in &mut counts {
        *count = input.u32()? as usize;
    }
    Ok((version, counts))
}

fn block_len(counts: Counts, width: usize) -> Result<usize, ZoneError> {
    let [isutc, isstd, leap, time, types, chars] = counts;
    let parts = [time * width, time, types * 6, chars, leap * (width + 4), isstd, isutc];
    parts.iter().try_fold(0usize, |sum, part| sum.checked_add(*part)).ok_or(ZoneError::Truncated)
}

fn block(input: &mut Input, counts: Counts, width: usize) -> Result<Zone, ZoneError> {
    let [isutc, isstd, leap, time, types, chars] = counts;
    if leap > 0 {
        return Err(ZoneError::LeapSeconds);
    }
    let fits = types >= 1 && chars >= 1 && (isstd == 0 || isstd == types) && (isutc == 0 || isutc == types);
    if !fits {
        return Err(ZoneError::Malformed);
    }
    let mut times = Vec::with_capacity(time.min(input.0.len()));
    for _ in 0..time {
        times.push(input.time(width)?);
    }
    if times.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(ZoneError::Malformed);
    }
    let indices = input.take(time)?;
    let mut raw = Vec::new();
    for _ in 0..types {
        let offset = input.u32()? as i32;
        let field = input.take(2)?;
        raw.push((offset, field[0], usize::from(field[1])));
    }
    let names = input.take(chars)?;
    input.take(isstd + isutc)?;
    let mut locals = Vec::new();
    for (offset, dst, at) in raw {
        let name = names.get(at..).ok_or(ZoneError::Malformed)?;
        let end = name.iter().position(|&b| b == 0).ok_or(ZoneError::Malformed)?;
        let abbreviation = String::from_utf8(name[..end].to_vec()).map_err(|_| ZoneError::Malformed)?;
        let offset = Offset::east(offset).ok_or(ZoneError::Malformed)?;
        if dst > 1 {
            return Err(ZoneError::Malformed);
        }
        locals.push(Local { offset, dst: dst == 1, abbreviation });
    }
    let mut changes = Vec::new();
    for (at, &index) in times.into_iter().zip(indices) {
        if usize::from(index) >= types {
            return Err(ZoneError::Malformed);
        }
        changes.push((at, usize::from(index)));
    }
    Ok(Zone { changes, types: locals, rule: None })
}
