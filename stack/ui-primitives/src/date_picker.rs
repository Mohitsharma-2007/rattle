//! A date picker: a button showing the chosen day that opens a calendar.
//! Opening puts focus on the chosen day, or on the one the calendar starts
//! at; choosing a day closes it and gives focus back to the button, as
//! Escape does without choosing. Down on the button opens it too.

use crate::calendar::{Calendar, Words};
use crate::part::{bool_text, open_text, Part};
use crate::{Key, Reply, Target};
use datetime::calendar::Date;
use ui::element::{BuildError, Element};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatePicker {
    id: String,
    calendar: Calendar,
    open: bool,
}

impl DatePicker {
    /// A closed picker over `calendar`, which needs an id of its own.
    pub fn new(id: &str, calendar: Calendar) -> DatePicker {
        DatePicker { id: id.to_string(), calendar, open: false }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn chosen(&self) -> Option<Date> {
        self.calendar.chosen()
    }

    /// The calendar, to turn its month or to set or clear the day.
    pub fn calendar(&mut self) -> &mut Calendar {
        &mut self.calendar
    }

    /// The button was pressed: opens or closes.
    pub fn toggle(&mut self) -> Reply {
        if self.open {
            return self.close();
        }
        self.open = true;
        // The user may have turned the month before they closed it.
        if let Some(day) = self.calendar.chosen() {
            self.calendar.choose(day);
        }
        Reply::focus(Target::Item(self.calendar.item()))
    }

    /// A click landed outside the button and the calendar.
    pub fn click_outside(&mut self) {
        self.open = false;
    }

    /// The day at `item` of the month shown was clicked.
    pub fn click(&mut self, item: usize) -> Reply {
        let reply = self.calendar.click(item);
        self.after(reply)
    }

    /// A key while focus is `at` the button or a day, or `None` for the
    /// buttons that turn the month, which only Escape leaves.
    pub fn key(&mut self, at: Option<Target>, key: Key) -> Reply {
        match (at, key) {
            (Some(Target::Trigger), Key::Down) if !self.open => self.toggle(),
            (_, Key::Escape) if self.open => self.close(),
            (Some(Target::Item(_)), key) if self.open => {
                let reply = self.calendar.key(key);
                self.after(reply)
            }
            _ => Reply::default(),
        }
    }

    fn close(&mut self) -> Reply {
        self.open = false;
        Reply::focus(Target::Trigger)
    }

    /// Choosing a day closes the calendar.
    fn after(&mut self, reply: Reply) -> Reply {
        if reply.chose.is_some() { Reply { chose: reply.chose, ..self.close() } } else { reply }
    }

    /// The button, named by `label` and what it shows (the chosen day, or
    /// `placeholder`), and the calendar, `hidden` while closed.
    pub fn view(&self, label: &str, placeholder: &str, today: Date, words: &Words) -> Result<Element, BuildError> {
        let part = |name: &str| format!("{}-{name}", self.id);
        let shown = self.chosen().map_or(placeholder.to_string(), |day| (words.day)(day));
        Part::new("div", "root")
            .child(Part::new("span", "label").attr("id", part("label")).text(label).build())
            .child(
                Part::new("button", "trigger")
                    .attr("type", "button")
                    .attr("id", part("trigger"))
                    .attr("aria-labelledby", format!("{} {}", part("label"), part("trigger")))
                    .attr("aria-haspopup", "dialog")
                    .attr("aria-expanded", bool_text(self.open))
                    .attr("aria-controls", &self.id)
                    .attr("data-state", open_text(self.open))
                    .text(&shown)
                    .build(),
            )
            .child(
                Part::new("div", "panel")
                    .attr("role", "dialog")
                    .attr("id", &self.id)
                    .attr("aria-labelledby", part("label"))
                    .attr("data-state", open_text(self.open))
                    .attr_if(!self.open, "hidden", "")
                    .child(self.calendar.view(today, words))
                    .build(),
            )
            .build()
    }
}
