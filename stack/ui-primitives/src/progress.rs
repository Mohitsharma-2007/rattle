//! A progress bar: how far a task has got between a minimum and a
//! maximum, or indeterminate while there is no value yet. It is
//! announced as a progress bar with its range and value, and takes no
//! focus: it only shows.

use crate::part::Part;
use ui::element::{BuildError, Element};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    min: i64,
    max: i64,
    value: Option<i64>,
}

impl Progress {
    /// A determinate bar over `min..=max` at `value`, clamped into the
    /// range. A `max` below `min` is taken as `min`.
    pub fn new(min: i64, max: i64, value: i64) -> Progress {
        let mut progress = Progress::indeterminate(min, max);
        progress.set(value);
        progress
    }

    /// A bar over `min..=max` with no value yet.
    pub fn indeterminate(min: i64, max: i64) -> Progress {
        Progress { min, max: max.max(min), value: None }
    }

    pub fn min(&self) -> i64 {
        self.min
    }

    pub fn max(&self) -> i64 {
        self.max
    }

    pub fn value(&self) -> Option<i64> {
        self.value
    }

    /// Sets the value, clamped into the range, and makes the bar
    /// determinate. Returns the value kept.
    pub fn set(&mut self, value: i64) -> i64 {
        let kept = value.clamp(self.min, self.max);
        self.value = Some(kept);
        kept
    }

    /// Back to indeterminate: no value.
    pub fn clear(&mut self) {
        self.value = None;
    }

    /// The bar, named `label`. `value_text`, when given, is what a
    /// screen reader says for the value ("40%", "3 of 5").
    pub fn view(&self, label: &str, value_text: Option<&str>) -> Result<Element, BuildError> {
        Part::new("div", "progress")
            .attr("role", "progressbar")
            .attr("data-state", if self.value.is_some() { "determinate" } else { "indeterminate" })
            .attr("aria-label", label)
            .attr("aria-valuemin", self.min.to_string())
            .attr("aria-valuemax", self.max.to_string())
            .attr_if(self.value.is_some(), "aria-valuenow", self.value.unwrap_or(0).to_string())
            .attr_if(value_text.is_some(), "aria-valuetext", value_text.unwrap_or(""))
            .build()
    }
}
