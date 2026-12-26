//! A list that is loaded again when a finger pulls it down, with a button
//! that does the same for whoever cannot pull. A pull counts only from the
//! top: a finger that scrolls up to the top and goes on pulls nothing. The
//! content follows the finger at half its speed, so that a pull feels unlike
//! a scroll, and a pull that is let go too early only springs back.
//!
//! The renderer scrolls, and says where the list is (`scroll`). At the top
//! the view leaves the downward pull to the app by `touch-action`. Where a
//! platform keeps that pull to itself, it cancels the touch, and the button
//! is left.

use crate::part::{bool_text, Part};
use ui::element::{BuildError, Element};

/// How far the content has to come down to load again, in pixels. The
/// finger moves twice as far.
pub const ENOUGH: i32 = 64;
/// The farthest the content comes down.
pub const FARTHEST: i32 = 96;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Still,
    /// The finger went down at `from`; the content is `by` pixels down.
    Pulled { from: i32, by: i32 },
    Refreshing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullToRefresh {
    id: String,
    position: u64,
    state: State,
}

impl PullToRefresh {
    /// A list at its top.
    pub fn new(id: &str) -> PullToRefresh {
        PullToRefresh { id: id.to_string(), position: 0, state: State::Still }
    }

    /// The list was scrolled to `position` pixels from its top.
    pub fn scroll(&mut self, position: u64) {
        self.position = position;
    }

    /// The first finger went down at the height `y` of the window.
    pub fn press(&mut self, y: i32) {
        if self.state != State::Refreshing {
            self.state = if self.position == 0 { State::Pulled { from: y, by: 0 } } else { State::Still };
        }
    }

    /// That finger moved to `y`.
    pub fn drag(&mut self, y: i32) {
        if let State::Pulled { from, by } = &mut self.state {
            *by = (y.saturating_sub(*from) / 2).clamp(0, FARTHEST);
        }
    }

    /// The finger lifted. Returns whether to load again.
    pub fn release(&mut self) -> bool {
        let enough = self.is_ready();
        self.cancel();
        enough && self.refresh()
    }

    /// The platform took the touch over, to scroll for example.
    pub fn cancel(&mut self) {
        if self.state != State::Refreshing {
            self.state = State::Still;
        }
    }

    /// The button was pressed. Returns whether to load again: not while it
    /// is loading already.
    pub fn refresh(&mut self) -> bool {
        let start = self.state != State::Refreshing;
        self.state = State::Refreshing;
        start
    }

    /// The new content is there, or could not be loaded.
    pub fn done(&mut self) {
        self.state = State::Still;
    }

    pub fn is_refreshing(&self) -> bool {
        self.state == State::Refreshing
    }

    /// Whether letting go now loads again.
    pub fn is_ready(&self) -> bool {
        self.pulled() >= ENOUGH
    }

    /// How far down the finger has the content, in pixels.
    pub fn pulled(&self) -> i32 {
        if let State::Pulled { by, .. } = self.state { by } else { 0 }
    }

    /// The button `refresh`, a status that says `refreshing` meanwhile, and
    /// the list named `label` with `body` in it. The app's stylesheet gives
    /// the list its height and lets it scroll.
    pub fn view(&self, label: &str, refresh: &str, refreshing: &str, body: Vec<Element>) -> Result<Element, BuildError> {
        let loading = self.is_refreshing();
        let state = match self.state {
            State::Refreshing => "refreshing",
            State::Pulled { .. } if self.is_ready() => "ready",
            State::Pulled { by: 1.., .. } => "pulled",
            _ => "still",
        };
        // At the top, pans that begin upwards are not the browser's.
        let pan = if self.position == 0 { "pan-down" } else { "pan-y" };
        let content = Part::new("div", "content")
            .attr_if(self.pulled() > 0, "style", format!("transform:translateY({}px)", self.pulled()))
            .children(body.into_iter().map(Ok));
        let viewport = Part::new("div", "viewport")
            .attr("id", &self.id)
            .attr("role", "region")
            .attr("aria-label", label)
            .attr("aria-busy", bool_text(loading))
            .attr("tabindex", "0")
            .attr("style", format!("overscroll-behavior:contain;touch-action:pan-x {pan} pinch-zoom"))
            .child(content.build());
        Part::new("div", "root")
            .attr("data-state", state)
            .child(
                Part::new("button", "refresh")
                    .attr("type", "button")
                    .attr("aria-controls", &self.id)
                    // Not `disabled`, which would take focus away.
                    .attr_if(loading, "aria-disabled", "true")
                    .text(refresh)
                    .build(),
            )
            .child(Part::new("div", "status").attr("role", "status").text(if loading { refreshing } else { "" }).build())
            .child(viewport.build())
            .build()
    }
}
