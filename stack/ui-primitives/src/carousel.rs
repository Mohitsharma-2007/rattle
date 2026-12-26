//! A carousel: one slide shown at a time, moving on by itself or by the
//! user. It holds still while the pointer or focus is on it, and does not
//! start by itself for people who ask for less motion. Once the user picks a
//! slide it stays there. A button stops it and starts it again.
//!
//! The marks for the slides are tabs: one Tab stop, Left and Right go round
//! the slides, Home and End jump. A screen reader reads a slide the user
//! went to, and stays quiet about those that come by themselves.
//!
//! The app says how much time passed (`tick`), and `wait` says when that
//! matters next.

use crate::part::{bool_text, Part};
use crate::roving::{step, Orientation};
use crate::{Key, Reply, Target};
use ui::element::{BuildError, Element};

/// The words of a carousel, in the user's language.
#[derive(Clone, Copy, Debug)]
pub struct Words<'a> {
    /// What it is: "carousel".
    pub kind: &'a str,
    /// The button that starts it: "Play".
    pub play: &'a str,
    /// The same button while it plays: "Stop".
    pub stop: &'a str,
    /// "Previous slide".
    pub previous: &'a str,
    /// "Next slide".
    pub next: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Carousel {
    id: String,
    names: Vec<String>,
    /// Milliseconds each slide is shown.
    every: u64,
    passed: u64,
    shown: usize,
    playing: bool,
    hovered: bool,
    focused: bool,
}

impl Carousel {
    /// Slides with these names, each shown for `every` milliseconds.
    /// `less_motion` is what the user asked the system for
    /// (`prefers-reduced-motion`): it then waits for the play button.
    pub fn new(id: &str, names: &[&str], every: u64, less_motion: bool) -> Carousel {
        Carousel {
            id: id.to_string(),
            names: names.iter().map(|name| name.to_string()).collect(),
            every: every.max(1),
            passed: 0,
            shown: 0,
            playing: !less_motion,
            hovered: false,
            focused: false,
        }
    }

    pub fn shown(&self) -> usize {
        self.shown
    }

    /// Whether it plays, also while the pointer or focus holds it.
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    fn is_moving(&self) -> bool {
        self.playing && !self.hovered && !self.focused && self.names.len() > 1
    }

    /// The pointer entered (`true`) or left the carousel.
    pub fn hover(&mut self, on: bool) {
        self.hovered = on;
        self.passed = 0;
    }

    /// Something in the carousel got focus (`true`), or focus left it.
    pub fn focus(&mut self, on: bool) {
        self.focused = on;
        self.passed = 0;
    }

    /// The user now asks the system for less motion.
    pub fn less_motion(&mut self) {
        self.playing = false;
    }

    /// Milliseconds until `tick` shows the next slide, if nothing else
    /// happens; `None` while it holds still.
    pub fn wait(&self) -> Option<u64> {
        self.is_moving().then(|| self.every - self.passed)
    }

    /// `ms` milliseconds passed. Returns whether another slide shows. After
    /// a long time asleep it moves on by one, not by all it missed.
    pub fn tick(&mut self, ms: u64) -> bool {
        let Some(left) = self.wait() else { return false };
        if ms < left {
            self.passed += ms;
            return false;
        }
        self.passed = 0;
        self.shown = (self.shown + 1) % self.names.len();
        true
    }

    /// The play button was pressed. Pressing it puts the pointer or focus on
    /// the carousel, which does not hold it then: it was asked to play.
    pub fn press_play(&mut self) {
        self.playing = !self.playing;
        self.hovered = false;
        self.focused = false;
        self.passed = 0;
    }

    /// The user went to `slide`: shown, and it stays.
    pub fn show(&mut self, slide: usize) -> bool {
        if slide >= self.names.len() {
            return false;
        }
        self.playing = false;
        self.shown = slide;
        true
    }

    /// The button for the next slide was pressed; after the last, the first.
    pub fn next(&mut self) {
        self.show((self.shown + 1) % self.names.len().max(1));
    }

    /// The button for the previous slide was pressed.
    pub fn previous(&mut self) {
        self.show(self.shown.checked_sub(1).unwrap_or(self.names.len().saturating_sub(1)));
    }

    /// A key on the marks: goes to a slide, and focus to its mark.
    pub fn key(&mut self, key: Key) -> Reply {
        let disabled = vec![false; self.names.len()];
        match step(&disabled, self.shown, key, Orientation::Horizontal, true) {
            Some(slide) if self.show(slide) => Reply { focus: Some(Target::Item(slide)), chose: Some(slide) },
            _ => Reply::default(),
        }
    }

    /// The carousel, named `label`, with `slides` in it (one per name). The
    /// play button comes first, so the keyboard reaches it before what moves.
    pub fn view(&self, label: &str, words: Words, slides: Vec<Element>) -> Result<Element, BuildError> {
        let mark_id = |at: usize| format!("{}-mark-{at}", self.id);
        let slide_id = |at: usize| format!("{}-slide-{at}", self.id);
        let button = |part: &str, name: &str| {
            Part::new("button", part).attr("type", "button").attr("aria-label", name).build()
        };
        let marks = self.names.iter().enumerate().map(|(at, name)| {
            let shown = at == self.shown;
            Part::new("button", "mark")
                .attr("type", "button")
                .attr("role", "tab")
                .attr("id", mark_id(at))
                .attr("aria-label", name)
                .attr("aria-selected", bool_text(shown))
                .attr("aria-controls", slide_id(at))
                .attr("tabindex", if shown { "0" } else { "-1" })
                .build()
        });
        let slides = slides.into_iter().enumerate().map(|(at, body)| {
            Part::new("div", "slide")
                .attr("role", "tabpanel")
                .attr("id", slide_id(at))
                .attr("aria-labelledby", mark_id(at))
                .attr_if(at != self.shown, "hidden", "")
                .child(Ok(body))
                .build()
        });
        Part::new("section", "root")
            .attr("aria-label", label)
            .attr("aria-roledescription", words.kind)
            .attr("data-state", if self.playing { "playing" } else { "stopped" })
            .child(button("play", if self.playing { words.stop } else { words.play }))
            .child(button("previous", words.previous))
            .child(button("next", words.next))
            .child(Part::new("div", "marks").attr("role", "tablist").attr("aria-label", label).children(marks).build())
            .child(
                Part::new("div", "slides")
                    .attr("aria-live", if self.is_moving() { "off" } else { "polite" })
                    .children(slides)
                    .build(),
            )
            .build()
    }
}
