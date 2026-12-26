//! A menu button: a button that opens a list of actions. Down, Enter or
//! Space open it on the first item and Up on the last; the arrows go round
//! the items, Home and End jump, a letter moves to the next item starting
//! with it. Enter or Space choose the active item and close the menu,
//! Escape closes it, and both give focus back to the button. Tab closes it
//! and lets focus go on. Disabled items are announced but skipped. A menu
//! whose items are all disabled still opens, so they are announced, but
//! focus stays on the button; Escape and Tab close it as ever, and Enter
//! or Space press the button again, which closes it too.

use crate::part::{bool_text, open_text, Part};
use crate::roving::{first, last, step, typeahead, Orientation};
use crate::{Key, Reply, Target};
use ui::element::{BuildError, Element};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    id: String,
    labels: Vec<String>,
    disabled: Vec<bool>,
    open: bool,
    active: Option<usize>,
}

impl Menu {
    /// A closed menu of `items`: each a label and whether it is disabled.
    pub fn new(id: &str, items: &[(&str, bool)]) -> Menu {
        Menu {
            id: id.to_string(),
            labels: items.iter().map(|(label, _)| label.to_string()).collect(),
            disabled: items.iter().map(|(_, disabled)| *disabled).collect(),
            open: false,
            active: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The item that has focus while the menu is open.
    pub fn active(&self) -> Option<usize> {
        self.active
    }

    fn open_at(&mut self, at: Option<usize>) -> Reply {
        self.open = true;
        self.active = at;
        at.map_or_else(Reply::default, |at| Reply::focus(Target::Item(at)))
    }

    /// Opens on the first enabled item, or stays open and goes back to it.
    pub(crate) fn open_first(&mut self) -> Reply {
        self.open_at(first(&self.disabled))
    }

    pub(crate) fn close(&mut self) {
        self.open = false;
        self.active = None;
    }

    /// The button was clicked.
    pub fn toggle(&mut self) -> Reply {
        if self.open {
            self.close();
            Reply::focus(Target::Trigger)
        } else {
            self.open_first()
        }
    }

    /// An item was clicked: chosen unless it is disabled.
    pub fn click(&mut self, item: usize) -> Reply {
        if !self.open || self.disabled.get(item) != Some(&false) {
            return Reply::default();
        }
        self.close();
        Reply { focus: Some(Target::Trigger), chose: Some(item) }
    }

    pub fn key(&mut self, key: Key) -> Reply {
        if !self.open {
            return match key {
                Key::Down | Key::Enter | Key::Space => self.open_first(),
                Key::Up => self.open_at(last(&self.disabled)),
                _ => Reply::default(),
            };
        }
        match (key, self.active) {
            (Key::Escape, _) => {
                self.close();
                Reply::focus(Target::Trigger)
            }
            (Key::Tab | Key::BackTab, _) => {
                self.close();
                Reply::default()
            }
            (Key::Enter | Key::Space, Some(active)) => self.click(active),
            // No item is enabled, so focus stayed on the button: pressing
            // it again closes the menu, and the other keys have nowhere to go.
            (Key::Enter | Key::Space, None) => self.toggle(),
            (_, None) => Reply::default(),
            (Key::Char(c), Some(active)) => {
                let labels: Vec<&str> = self.labels.iter().map(String::as_str).collect();
                self.moved(typeahead(&labels, &self.disabled, active, c))
            }
            (other, Some(active)) => self.moved(step(&self.disabled, active, other, Orientation::Vertical, true)),
        }
    }

    fn moved(&mut self, to: Option<usize>) -> Reply {
        match to {
            Some(at) => {
                self.active = Some(at);
                Reply::focus(Target::Item(at))
            }
            None => Reply::default(),
        }
    }

    /// The button, labelled `label`, and the menu. Only the active item
    /// takes focus (`tabindex="0"`); closed, the menu is `hidden`.
    pub fn view(&self, label: &str) -> Result<Element, BuildError> {
        let button = format!("{}-button", self.id);
        Part::new("div", "root")
            .child(
                Part::new("button", "trigger")
                    .attr("type", "button")
                    .attr("id", &button)
                    .attr("aria-haspopup", "menu")
                    .attr("aria-expanded", bool_text(self.open))
                    .attr("aria-controls", &self.id)
                    .text(label)
                    .build(),
            )
            .child(self.list("aria-labelledby", &button).build())
            .build()
    }

    /// The menu itself, named by the attribute `naming`.
    pub(crate) fn list(&self, naming: &str, name: &str) -> Part {
        let items = self.labels.iter().enumerate().map(|(at, text)| {
            let active = self.active == Some(at);
            Part::new("li", "item")
                .attr("role", "menuitem")
                .attr("id", format!("{}-{at}", self.id))
                .attr("tabindex", if active { "0" } else { "-1" })
                .attr_if(self.disabled[at], "aria-disabled", "true")
                .attr_if(active, "data-state", "active")
                .text(text)
                .build()
        });
        Part::new("ul", "menu")
            .attr("role", "menu")
            .attr("id", &self.id)
            .attr(naming, name)
            .attr("data-state", open_text(self.open))
            .attr_if(!self.open, "hidden", "")
            .children(items)
    }
}
