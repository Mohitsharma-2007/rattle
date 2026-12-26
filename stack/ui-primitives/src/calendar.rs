//! A calendar: one month of days to choose from. Left and Right move by a
//! day, Up and Down by a week, Page Up and Page Down by a month (from 31
//! January to the last day of February), and Home and End to the ends of the
//! week. Moving past the month shows the next one. Enter or Space chooses.
//! A disabled day can be reached, so that it is announced, but not chosen;
//! nothing moves out of the limits.
//!
//! `Target::Item` and `Reply::chose` count the days of the month shown from
//! 0: item 0 is the first of the month.

use crate::part::{bool_text, Part};
use crate::week::first_day;
use crate::{Key, Reply, Target};
use datetime::calendar::{days_in_month, Date, Weekday};
use ui::element::{BuildError, Element};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Calendar {
    id: String,
    /// The day that has or takes focus; its month is the one shown.
    focused: Date,
    chosen: Option<Date>,
    first: Date,
    last: Date,
    closed: Vec<Weekday>,
    taken: Vec<Date>,
    week_start: Weekday,
}

/// The words of a calendar, in the user's language.
pub struct Words<'a> {
    /// The days of the week from Sunday: short for the column ("Mo"), and whole.
    pub weekdays: [(&'a str, &'a str); 7],
    /// The title over a year and month (1 to 12): "February 2028".
    pub month: &'a dyn Fn(i64, u32) -> String,
    /// A day as it is announced: "Tuesday 29 February 2028".
    pub day: &'a dyn Fn(Date) -> String,
    pub previous: &'a str,
    pub next: &'a str,
}

impl Calendar {
    /// A calendar showing the month of `start`, with nothing chosen and the
    /// years 1 to 9999. The week starts where `locale` says.
    pub fn new(id: &str, start: Date, locale: &str) -> Calendar {
        let everything = Calendar {
            id: id.to_string(),
            focused: start,
            chosen: None,
            first: start,
            last: start,
            closed: Vec::new(),
            taken: Vec::new(),
            week_start: first_day(locale),
        };
        match (Date::new(1, 1, 1), Date::new(9999, 12, 31)) {
            (Some(first), Some(last)) => everything.between(first, last),
            _ => everything,
        }
    }

    /// The same calendar, kept to `first..=last`. A `last` before `first`
    /// is taken as `first`.
    pub fn between(mut self, first: Date, last: Date) -> Calendar {
        self.first = first;
        self.last = last.max(first);
        self.focus(self.focused);
        self
    }

    /// The same calendar with these days of every week disabled.
    pub fn closed_on(mut self, weekdays: &[Weekday]) -> Calendar {
        self.closed = weekdays.to_vec();
        self
    }

    /// The same calendar with these days disabled.
    pub fn without(mut self, days: &[Date]) -> Calendar {
        self.taken = days.to_vec();
        self
    }

    pub fn chosen(&self) -> Option<Date> {
        self.chosen
    }

    pub fn focused(&self) -> Date {
        self.focused
    }

    pub fn is_disabled(&self, day: Date) -> bool {
        day < self.first || day > self.last || self.closed.contains(&day.weekday()) || self.taken.contains(&day)
    }

    /// Chooses `day` and shows its month, unless it is disabled. Returns
    /// whether it did.
    pub fn choose(&mut self, day: Date) -> bool {
        let free = !self.is_disabled(day);
        if free {
            self.chosen = Some(day);
            self.focused = day;
        }
        free
    }

    pub fn clear(&mut self) {
        self.chosen = None;
    }

    /// Shows the month `months` later, or earlier for a negative number.
    pub fn turn(&mut self, months: i64) {
        self.focus(months_later(self.focused, months));
    }

    /// The day at `item` of the month shown was clicked.
    pub fn click(&mut self, item: usize) -> Reply {
        let day = u32::try_from(item + 1).ok().and_then(|day| Date::new(self.focused.year(), self.focused.month(), day));
        match day {
            Some(day) if self.choose(day) => Reply { focus: Some(Target::Item(item)), chose: Some(item) },
            _ => Reply::default(),
        }
    }

    /// A key on a day.
    pub fn key(&mut self, key: Key) -> Reply {
        let column = self.column(self.focused);
        let to = match key {
            Key::Left => self.focused.add_days(-1),
            Key::Right => self.focused.add_days(1),
            Key::Up => self.focused.add_days(-7),
            Key::Down => self.focused.add_days(7),
            Key::PageUp => months_later(self.focused, -1),
            Key::PageDown => months_later(self.focused, 1),
            Key::Home => self.focused.add_days(-column),
            Key::End => self.focused.add_days(6 - column),
            Key::Enter | Key::Space => return self.click(self.item()),
            _ => return Reply::default(),
        };
        self.focus(to);
        Reply::focus(Target::Item(self.item()))
    }

    fn focus(&mut self, day: Date) {
        self.focused = day.clamp(self.first, self.last);
    }

    /// The item of the focused day.
    pub(crate) fn item(&self) -> usize {
        self.focused.day() as usize - 1
    }

    /// The column of `day`, 0 to 6 from the start of the week.
    fn column(&self, day: Date) -> i64 {
        i64::from((7 + day.weekday().from_sunday() - self.week_start.from_sunday()) % 7)
    }

    /// The month as a grid under its title, between the buttons that turn
    /// it. `today` is marked as the current date.
    pub fn view(&self, today: Date, words: &Words) -> Result<Element, BuildError> {
        let title = format!("{}-title", self.id);
        let (year, month) = (self.focused.year(), self.focused.month());
        let days = i64::from(days_in_month(year, month));
        let first = self.focused.add_days(1 - i64::from(self.focused.day()));
        let turn = |part: &str, name: &str, off: bool| {
            Part::new("button", part)
                .attr("type", "button")
                .attr("aria-label", name)
                .attr("aria-controls", &self.id)
                // Not `disabled`, which would drop focus from a button in use.
                .attr_if(off, "aria-disabled", "true")
                .build()
        };
        let head = (0..7).map(|column| {
            let (short, whole) = words.weekdays[(self.week_start.from_sunday() as usize + column) % 7];
            Part::new("th", "weekday").attr("scope", "col").attr("aria-label", whole).text(short).build()
        });
        let blank = self.column(first);
        let weeks = (0..(blank + days + 6) / 7).map(|week| {
            let cells = (0..7).map(|column| {
                let at = week * 7 + column - blank;
                if (0..days).contains(&at) { self.cell(first.add_days(at), today, words) } else { Part::new("td", "blank").build() }
            });
            Part::new("tr", "week").children(cells).build()
        });
        Part::new("div", "calendar")
            .child(turn("previous", words.previous, first <= self.first))
            .child(
                Part::new("div", "title").attr("id", &title).attr("aria-live", "polite").text(&(words.month)(year, month)).build(),
            )
            .child(turn("next", words.next, first.add_days(days) > self.last))
            .child(
                Part::new("table", "grid")
                    .attr("role", "grid")
                    .attr("id", &self.id)
                    .attr("aria-labelledby", &title)
                    .child(Part::new("thead", "head").child(Part::new("tr", "weekdays").children(head).build()).build())
                    .child(Part::new("tbody", "days").children(weeks).build())
                    .build(),
            )
            .build()
    }

    fn cell(&self, day: Date, today: Date, words: &Words) -> Result<Element, BuildError> {
        Part::new("td", "day")
            .attr("role", "gridcell")
            .attr("tabindex", if day == self.focused { "0" } else { "-1" })
            .attr("aria-label", (words.day)(day))
            .attr("aria-selected", bool_text(self.chosen == Some(day)))
            .attr_if(self.is_disabled(day), "aria-disabled", "true")
            .attr_if(day == today, "aria-current", "date")
            .text(&day.day().to_string())
            .build()
    }
}

/// The same day `months` later, or the last day of a month too short for it.
fn months_later(day: Date, months: i64) -> Date {
    let count = day.year() * 12 + i64::from(day.month()) - 1 + months;
    let (year, month) = (count.div_euclid(12), count.rem_euclid(12) as u32 + 1);
    Date::new(year, month, day.day().min(days_in_month(year, month))).unwrap_or(day)
}
