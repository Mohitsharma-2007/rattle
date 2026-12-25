//! A read-only divider between groups of items, or a line for decoration.
//!
//! Owns: its orientation and whether assistive technology announces it.
//! Never absorbs: styling, focus or keyboard handling.

use crate::part::Part;
use ui::element::{BuildError, Element};

pub use crate::roving::Orientation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Separator {
    orientation: Orientation,
    decorative: bool,
}

impl Separator {
    /// A divider that announces its role and orientation.
    pub fn new(orientation: Orientation) -> Separator {
        Separator { orientation, decorative: false }
    }

    /// Keep the line but do not announce it.
    pub fn decorative(mut self) -> Separator {
        self.decorative = true;
        self
    }

    /// A line without focus. The orientation is available to styles even
    /// when it is not announced.
    pub fn view(&self) -> Result<Element, BuildError> {
        let orientation = match self.orientation {
            Orientation::Horizontal => "horizontal",
            Orientation::Vertical => "vertical",
        };
        Part::new("div", "separator")
            .attr("data-state", orientation)
            .attr("role", if self.decorative { "none" } else { "separator" })
            .attr_if(!self.decorative, "aria-orientation", orientation)
            .build()
    }
}
