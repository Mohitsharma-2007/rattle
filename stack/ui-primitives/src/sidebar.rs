//! A sidebar: navigation beside the page that a button folds away. In a
//! narrow window it starts folded and lies over the page when open, so
//! there Escape, a click outside and focus going elsewhere close it. In a
//! wide window it stays as the user left it. Focus that was inside when it
//! folds away goes back to the button.

use crate::part::{bool_text, open_text, Part};
use crate::{Key, Reply, Target};
use ui::element::{BuildError, Element};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sidebar {
    id: String,
    /// The first width that is not narrow.
    wide_from: u32,
    narrow: bool,
    /// Open in a wide window, whatever the window is now.
    open_wide: bool,
    /// Open over the page of a narrow window.
    open_over: bool,
}

impl Sidebar {
    /// A sidebar for a window `width` wide, which lies over the page in a
    /// window narrower than `wide_from`.
    pub fn new(id: &str, wide_from: u32, width: u32) -> Sidebar {
        Sidebar { id: id.to_string(), wide_from, narrow: width < wide_from, open_wide: true, open_over: false }
    }

    pub fn is_open(&self) -> bool {
        if self.narrow { self.open_over } else { self.open_wide }
    }

    /// Whether it lies over the page: open in a narrow window.
    pub fn is_over(&self) -> bool {
        self.narrow && self.open_over
    }

    /// The window is now `width` wide. `focus_inside` says whether focus is
    /// in the sidebar, which may fold away under it.
    pub fn resize(&mut self, width: u32, focus_inside: bool) -> Reply {
        let narrow = width < self.wide_from;
        if narrow != self.narrow {
            self.narrow = narrow;
            self.open_over = false;
        }
        if focus_inside && !self.is_open() { Reply::focus(Target::Trigger) } else { Reply::default() }
    }

    /// The button was pressed: opens or folds away.
    pub fn toggle(&mut self) {
        let open = if self.narrow { &mut self.open_over } else { &mut self.open_wide };
        *open = !*open;
    }

    /// Focus or a click went outside the sidebar and its button, or a link
    /// in it was followed: it no longer lies over the page.
    pub fn leave(&mut self) {
        self.open_over = false;
    }

    /// A key on the button or in the sidebar.
    pub fn key(&mut self, key: Key) -> Reply {
        if key == Key::Escape && self.is_over() {
            self.open_over = false;
            return Reply::focus(Target::Trigger);
        }
        Reply::default()
    }

    /// The button, named `label`. It goes just before the panel, so that Tab
    /// leads from it into the sidebar.
    pub fn trigger(&self, label: &str) -> Result<Element, BuildError> {
        Part::new("button", "trigger")
            .attr("type", "button")
            .attr("aria-label", label)
            .attr("aria-expanded", bool_text(self.is_open()))
            .attr("aria-controls", &self.id)
            .attr("data-state", open_text(self.is_open()))
            .build()
    }

    /// The sidebar, a navigation landmark named `label`; folded away it is
    /// `hidden`. `data-mode` is `over` or `beside` the page.
    pub fn panel(&self, label: &str, body: Vec<Element>) -> Result<Element, BuildError> {
        Part::new("nav", "sidebar")
            .attr("id", &self.id)
            .attr("aria-label", label)
            .attr("data-state", open_text(self.is_open()))
            .attr("data-mode", if self.narrow { "over" } else { "beside" })
            .attr_if(!self.is_open(), "hidden", "")
            .children(body.into_iter().map(Ok))
            .build()
    }
}
