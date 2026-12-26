//! Loading: a spinner and a skeleton, announced waits that take no focus.
//! Both are polite live regions (a status) named by their label, so a
//! screen reader reads what is loading when the user is idle. The
//! skeleton's placeholder lines are hidden decoration: the region alone
//! says what is loading, and it is marked busy until the content arrives.

use crate::part::Part;
use ui::element::{BuildError, Element};

/// A loading spinner: an announced wait with no value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spinner;

impl Spinner {
    pub fn new() -> Spinner {
        Spinner
    }

    /// The spinner, named `label`.
    pub fn view(&self, label: &str) -> Result<Element, BuildError> {
        Part::new("div", "spinner")
            .attr("role", "status")
            .attr("aria-live", "polite")
            .attr("aria-label", label)
            .attr("data-state", "loading")
            .build()
    }
}

/// A skeleton: placeholder lines shown while content loads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Skeleton {
    lines: usize,
}

impl Skeleton {
    /// A skeleton with exactly `lines` placeholder lines.
    pub fn new(lines: usize) -> Skeleton {
        Skeleton { lines }
    }

    pub fn lines(&self) -> usize {
        self.lines
    }

    /// The skeleton, named `label`: a busy status with one hidden line
    /// per placeholder.
    pub fn view(&self, label: &str) -> Result<Element, BuildError> {
        Part::new("div", "skeleton")
            .attr("role", "status")
            .attr("aria-live", "polite")
            .attr("aria-busy", "true")
            .attr("aria-label", label)
            .attr("data-state", "loading")
            .children((0..self.lines).map(|_| Part::new("div", "line").attr("aria-hidden", "true").build()))
            .build()
    }
}
