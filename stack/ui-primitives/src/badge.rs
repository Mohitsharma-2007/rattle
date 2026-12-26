//! A badge: a small count beside an icon or avatar, capped at a maximum
//! and hidden at zero.
//!
//! Owns: the count, its cap and what the badge reads.
//! Never absorbs: styling or where it is placed.

use crate::part::Part;
use ui::element::{BuildError, Element};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Badge {
    count: u64,
    max: u64,
}

impl Badge {
    /// A badge for `count`, capped at 99.
    pub fn new(count: u64) -> Badge {
        Badge { count, max: 99 }
    }

    /// The same badge, capped at `max` (at least 1).
    pub fn max(mut self, max: u64) -> Badge {
        self.max = max.max(1);
        self
    }

    pub fn count(&self) -> u64 {
        self.count
    }

    pub fn set(&mut self, count: u64) {
        self.count = count;
    }

    /// Whether it shows: a count above zero.
    pub fn is_shown(&self) -> bool {
        self.count > 0
    }

    /// What it reads: nothing at zero, the count up to the cap, and the cap
    /// with a plus above it (`99+`).
    pub fn text(&self) -> String {
        if !self.is_shown() {
            String::new()
        } else if self.count > self.max {
            format!("{}+", self.max)
        } else {
            self.count.to_string()
        }
    }

    /// The badge: a text span, hidden when there is nothing to show.
    pub fn view(&self) -> Result<Element, BuildError> {
        let badge = Part::new("span", "badge")
            .attr("data-state", if self.is_shown() { "shown" } else { "empty" })
            .attr_if(!self.is_shown(), "hidden", "");
        if self.is_shown() {
            badge.text(&self.text()).build()
        } else {
            badge.build()
        }
    }
}
