//! A hover card: a link with a panel that shows more about where it leads,
//! such as a person's name and picture. It opens when the pointer rests on
//! the link and, for the keyboard, as soon as the link gets focus. It stays
//! open while the pointer or focus is on the link or on the card, so what
//! is in the card can be read, clicked and reached with Tab. Escape closes
//! it until the link is left and entered again.
//!
//! It waits before it opens, so a pointer on its way across the page opens
//! nothing, and before it closes, so the pointer can cross the gap to the
//! card. The app says how much time passed (`tick`), and `wait` says when
//! that matters next. Put the card right after the link in the page, where
//! Tab goes next. A tip that is only text is a [`tooltip`](crate::tooltip).

use crate::part::{open_text, Part};
use crate::{Key, Reply, Target};
use ui::element::{BuildError, Element};

/// Milliseconds the pointer rests on the link before the card opens.
const OPEN_AFTER: u64 = 500;
/// Milliseconds the card stays after the pointer and focus left.
const CLOSE_AFTER: u64 = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Closed,
    /// The pointer is on the link; opens in this many milliseconds.
    Opening(u64),
    Open,
    /// Still shown, but left; closes in this many milliseconds.
    Closing(u64),
    /// Closed by Escape, with the pointer or focus still on the link.
    Dismissed,
}

/// Whether the pointer and focus are on one of the two parts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct On {
    pointer: bool,
    focus: bool,
}

impl On {
    fn any(self) -> bool {
        self.pointer || self.focus
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoverCard {
    id: String,
    open_after: u64,
    close_after: u64,
    state: State,
    trigger: On,
    card: On,
}

impl HoverCard {
    pub fn new(id: &str) -> HoverCard {
        HoverCard::with_delays(id, OPEN_AFTER, CLOSE_AFTER)
    }

    /// A card that opens after the pointer rested on the link for
    /// `open_after` milliseconds and closes `close_after` after it left.
    pub fn with_delays(id: &str, open_after: u64, close_after: u64) -> HoverCard {
        HoverCard {
            id: id.to_string(),
            open_after,
            close_after,
            state: State::Closed,
            trigger: On::default(),
            card: On::default(),
        }
    }

    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Open | State::Closing(_))
    }

    /// The pointer entered (`true`) or left the link.
    pub fn hover_trigger(&mut self, on: bool) {
        self.trigger.pointer = on;
        if on && self.state == State::Closed {
            self.state = State::Opening(self.open_after);
        }
        self.settle();
    }

    /// The link got (`true`) or lost focus.
    pub fn focus_trigger(&mut self, on: bool) {
        self.trigger.focus = on;
        if on && matches!(self.state, State::Closed | State::Opening(_)) {
            self.state = State::Open;
        }
        self.settle();
    }

    /// The pointer entered (`true`) or left the card.
    pub fn hover_card(&mut self, on: bool) {
        self.card.pointer = on && self.is_open();
        self.settle();
    }

    /// Something in the card got focus (`true`), or focus left the card.
    pub fn focus_card(&mut self, on: bool) {
        self.card.focus = on && self.is_open();
        self.settle();
    }

    /// Follows what the pointer and focus are on now.
    fn settle(&mut self) {
        let held = self.trigger.any() || self.card.any();
        self.state = match self.state {
            State::Closing(_) if held => State::Open,
            State::Open if !held => State::Closing(self.close_after),
            State::Opening(_) | State::Dismissed if !held => State::Closed,
            state => state,
        };
    }

    /// Milliseconds until `tick` opens or closes the card, if nothing else
    /// happens; `None` when it waits for nothing.
    pub fn wait(&self) -> Option<u64> {
        match self.state {
            State::Opening(left) | State::Closing(left) => Some(left),
            _ => None,
        }
    }

    /// `ms` milliseconds passed. Returns whether the card opened or closed.
    pub fn tick(&mut self, ms: u64) -> bool {
        let before = self.is_open();
        self.state = match self.state {
            State::Opening(left) if left <= ms => State::Open,
            State::Opening(left) => State::Opening(left - ms),
            State::Closing(left) if left <= ms => State::Closed,
            State::Closing(left) => State::Closing(left - ms),
            state => state,
        };
        self.is_open() != before
    }

    /// A key on the link or in the card. Escape closes the card, and focus
    /// that was in it goes back to the link.
    pub fn key(&mut self, key: Key) -> Reply {
        if key != Key::Escape || !self.is_open() {
            return Reply::default();
        }
        // A hidden card has neither the pointer nor focus. Focus is counted
        // on the link at once, so its arrival there does not open the card.
        let inside = self.card.focus;
        self.card = On::default();
        self.trigger.focus |= inside;
        self.state = State::Dismissed;
        self.settle();
        if inside { Reply::focus(Target::Trigger) } else { Reply::default() }
    }

    /// The link, which points a screen reader to the card while it shows.
    pub fn trigger(&self, text: &str, href: &str) -> Result<Element, BuildError> {
        Part::new("a", "trigger")
            .attr("href", href)
            .attr("id", format!("{}-trigger", self.id))
            .attr_if(self.is_open(), "aria-details", &self.id)
            .attr("data-state", open_text(self.is_open()))
            .text(text)
            .build()
    }

    /// The card, a group named by the link. Closed, it is `hidden`.
    pub fn card(&self, body: Vec<Element>) -> Result<Element, BuildError> {
        Part::new("div", "card")
            .attr("role", "group")
            .attr("id", &self.id)
            .attr("aria-labelledby", format!("{}-trigger", self.id))
            .attr("data-state", open_text(self.is_open()))
            .attr_if(!self.is_open(), "hidden", "")
            .children(body.into_iter().map(Ok))
            .build()
    }
}
