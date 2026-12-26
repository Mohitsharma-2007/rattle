//! An alert dialog: a question that must be answered before anything else
//! goes on, such as "Delete this file?". It closes only by an answer.
//! A click outside leaves it open, and Escape is the cancel button, so an
//! alert dialog without one (a notice that only wants "OK") stays open on
//! Escape too.
//!
//! Focus starts on the answer that changes nothing, the cancel button when
//! there is one, and Tab and Shift+Tab stay on the buttons. The buttons are
//! real ones: a renderer reports Enter and Space on them as clicks, and a
//! click is an `answer`. For a question with fields to fill in, use
//! [`dialog`](crate::dialog).

use crate::part::{open_text, Part};
use crate::Key;
use ui::a11y::next_focus;
use ui::diff::Path;
use ui::element::{BuildError, Element};

/// Which button answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Cancel,
    Confirm,
}

/// What a key, a click or an answer did: where focus goes, and the answer,
/// if it was one. The dialog closed exactly when there is an answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answered {
    pub focus: Option<Path>,
    pub answer: Option<Answer>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertDialog {
    id: String,
    confirm: String,
    cancel: Option<String>,
    /// What had focus before, while the dialog is open.
    opener: Option<Path>,
}

/// Where the first button is among the children of the dialog, after the
/// title and the message.
const FIRST_BUTTON: usize = 2;

impl AlertDialog {
    /// A closed alert dialog with a `confirm` button and, unless it is a
    /// notice with nothing to cancel, a `cancel` button. `id` names its
    /// parts (`ID-title`, `ID-message`).
    pub fn new(id: &str, confirm: &str, cancel: Option<&str>) -> AlertDialog {
        AlertDialog {
            id: id.to_string(),
            confirm: confirm.to_string(),
            cancel: cancel.map(str::to_string),
            opener: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.opener.is_some()
    }

    /// Opens the dialog, which the page shows at `at`, remembering `opener`
    /// for when it is answered. Returns where focus goes: the cancel button,
    /// or the only one.
    pub fn open(&mut self, at: &Path, opener: Path) -> Path {
        self.opener = Some(opener);
        button(at, 0)
    }

    /// A button was clicked. Closes the dialog and gives focus back to the
    /// opener. Nothing happens when it is closed or has no such button.
    pub fn answer(&mut self, answer: Answer) -> Answered {
        if answer == Answer::Cancel && self.cancel.is_none() {
            return Answered::default();
        }
        match self.opener.take() {
            Some(opener) => Answered { focus: Some(opener), answer: Some(answer) },
            None => Answered::default(),
        }
    }

    /// A click landed outside the dialog at `at`: it stays open and is not
    /// answered. The click took focus away, so it goes back to the first button.
    pub fn click_outside(&self, at: &Path) -> Answered {
        Answered { focus: self.is_open().then(|| button(at, 0)), answer: None }
    }

    /// A key pressed while focus is at `focus` and the dialog at `at`: Tab
    /// and Shift+Tab go round the buttons, and Escape cancels if it can.
    pub fn key(&mut self, at: &Path, focus: Option<&Path>, key: Key) -> Answered {
        match key {
            Key::Tab | Key::BackTab if self.is_open() => {
                let count = if self.cancel.is_some() { 2 } else { 1 };
                let buttons: Vec<Path> = (0..count).map(|nth| button(at, nth)).collect();
                Answered { focus: next_focus(&buttons, focus, key == Key::BackTab), answer: None }
            }
            Key::Escape => self.answer(Answer::Cancel),
            _ => Answered::default(),
        }
    }

    /// The dialog, named by `title` and described by `message`, which a
    /// screen reader reads out as it opens. Closed, it is `hidden`.
    pub fn view(&self, title: &str, message: &str) -> Result<Element, BuildError> {
        let button = |part: &str, label: &str| Part::new("button", part).attr("type", "button").text(label).build();
        Part::new("div", "alert-dialog")
            .attr("role", "alertdialog")
            .attr("aria-modal", "true")
            .attr("aria-labelledby", format!("{}-title", self.id))
            .attr("aria-describedby", format!("{}-message", self.id))
            .attr("id", &self.id)
            .attr("data-state", open_text(self.is_open()))
            .attr_if(!self.is_open(), "hidden", "")
            .child(Part::new("h2", "title").attr("id", format!("{}-title", self.id)).text(title).build())
            .child(Part::new("p", "message").attr("id", format!("{}-message", self.id)).text(message).build())
            .children(self.cancel.iter().map(|label| button("cancel", label)))
            .child(button("confirm", &self.confirm))
            .build()
    }
}

/// The path of the `nth` button of the dialog at `at`.
fn button(at: &Path, nth: usize) -> Path {
    let mut path = at.clone();
    path.push(FIRST_BUTTON + nth);
    path
}
