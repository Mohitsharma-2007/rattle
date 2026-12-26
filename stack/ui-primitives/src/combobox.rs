//! A drop-down with search: a text box that filters a list of options as
//! the user types, any part of a label, case ignored. Typing opens the list
//! with the first match active; Down and Up open it too, and go round the
//! matches. Enter or a click chooses, and Escape closes and puts the chosen
//! label back. Leaving the box does the same, so it never shows a text that
//! is no option; emptied and left, nothing is chosen. Focus stays on the
//! box; the active option is announced through `aria-activedescendant`.

use crate::part::{bool_text, open_text, Part};
use crate::roving::{first, last, step, Orientation};
use crate::{Key, Reply, Target};
use ui::element::{BuildError, Element};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Combobox {
    id: String,
    labels: Vec<String>,
    disabled: Vec<bool>,
    chosen: Option<usize>,
    text: String,
    /// The text was typed since the last choice, so it filters.
    typed: bool,
    open: bool,
    active: Option<usize>,
}

impl Combobox {
    /// A closed, empty box over `options` (label, disabled).
    pub fn new(id: &str, options: &[(&str, bool)]) -> Combobox {
        Combobox {
            id: id.to_string(),
            labels: options.iter().map(|(label, _)| label.to_string()).collect(),
            disabled: options.iter().map(|(_, disabled)| *disabled).collect(),
            chosen: None,
            text: String::new(),
            typed: false,
            open: false,
            active: None,
        }
    }

    pub fn chosen(&self) -> Option<usize> {
        self.chosen
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The list is shown: opened, and with something in it.
    pub fn is_open(&self) -> bool {
        self.open && !self.matches().is_empty()
    }

    /// The options shown: those containing the typed text, else all.
    pub fn matches(&self) -> Vec<usize> {
        let wanted = if self.typed { self.text.trim().to_lowercase() } else { String::new() };
        (0..self.labels.len()).filter(|&at| self.labels[at].to_lowercase().contains(&wanted)).collect()
    }

    /// The match that `pick` finds among whether each match is disabled.
    fn find(&self, pick: impl FnOnce(&[usize], &[bool]) -> Option<usize>) -> Option<usize> {
        let matches = self.matches();
        let disabled: Vec<bool> = matches.iter().map(|&at| self.disabled[at]).collect();
        pick(&matches, &disabled).map(|at| matches[at])
    }

    /// The text box now holds `text`.
    pub fn type_text(&mut self, text: &str) {
        self.text = text.to_string();
        self.typed = true;
        self.open = true;
        // With nothing typed no option is meant, so Enter must choose none.
        self.active = if text.trim().is_empty() { None } else { self.find(|_, disabled| first(disabled)) };
    }

    /// The button beside the box was clicked: opens or closes the list.
    pub fn click_button(&mut self) -> Reply {
        if self.is_open() {
            self.open = false;
        } else {
            self.show(first);
        }
        Reply::focus(Target::Trigger)
    }

    /// Opens on the chosen option if it is shown, else on `end`'s.
    fn show(&mut self, end: fn(&[bool]) -> Option<usize>) {
        self.open = true;
        let chosen = self.chosen;
        self.active = self.find(|matches, disabled| {
            matches.iter().position(|&at| chosen == Some(at)).or_else(|| end(disabled))
        });
    }

    /// An option was clicked: chosen unless disabled.
    pub fn click(&mut self, option: usize) -> Reply {
        if self.disabled.get(option) != Some(&false) {
            return Reply::default();
        }
        self.chosen = Some(option);
        self.put_back();
        Reply { focus: Some(Target::Trigger), chose: Some(option) }
    }

    /// Focus left the box, or a click landed outside.
    pub fn leave(&mut self) {
        if self.text.trim().is_empty() {
            self.chosen = None;
        }
        self.put_back();
    }

    /// Closes, showing the chosen label.
    fn put_back(&mut self) {
        self.open = false;
        self.typed = false;
        self.active = None;
        self.text = self.chosen.map(|at| self.labels[at].clone()).unwrap_or_default();
    }

    /// A key on the box. An empty reply means the key was not for the list:
    /// it edits the text, submits the form or moves focus as in any text box.
    pub fn key(&mut self, key: Key) -> Reply {
        match key {
            Key::Down | Key::Up if !self.is_open() => self.show(if key == Key::Down { first } else { last }),
            Key::Down | Key::Up => {
                let active = self.active;
                self.active = self.find(|matches, disabled| {
                    match active.and_then(|active| matches.iter().position(|&at| at == active)) {
                        Some(at) => step(disabled, at, key, Orientation::Vertical, true),
                        None if key == Key::Down => first(disabled),
                        None => last(disabled),
                    }
                });
            }
            Key::Enter if self.is_open() => {
                return self.active.map_or(Reply::default(), |active| self.click(active));
            }
            Key::Escape if self.open || self.typed => self.put_back(),
            Key::Tab | Key::BackTab => {
                self.leave();
                return Reply::default();
            }
            _ => return Reply::default(),
        }
        Reply::focus(Target::Trigger)
    }

    /// The box named `label`, its button and the list, `hidden` while
    /// closed. `nothing_found` is said, and shown, when no option matches.
    pub fn view(&self, label: &str, placeholder: &str, nothing_found: &str) -> Result<Element, BuildError> {
        let list_id = format!("{}-list", self.id);
        let option_id = |at: usize| format!("{}-option-{at}", self.id);
        let matches = self.matches();
        let open = self.is_open();
        let active = self.active.filter(|_| open);
        let options = matches.iter().map(|&at| {
            Part::new("li", "option")
                .attr("role", "option")
                .attr("id", option_id(at))
                .attr("aria-selected", bool_text(self.chosen == Some(at)))
                .attr_if(self.disabled[at], "aria-disabled", "true")
                .attr_if(active == Some(at), "data-state", "active")
                .text(&self.labels[at])
                .build()
        });
        Part::new("div", "root")
            .child(Part::new("label", "label").attr("for", &self.id).text(label).build())
            .child(
                Part::new("input", "trigger")
                    .attr("type", "text")
                    .attr("role", "combobox")
                    .attr("id", &self.id)
                    .attr("value", &self.text)
                    .attr("placeholder", placeholder)
                    .attr("autocomplete", "off")
                    .attr("aria-autocomplete", "list")
                    .attr("aria-expanded", bool_text(open))
                    .attr("aria-controls", &list_id)
                    .attr_if(active.is_some(), "aria-activedescendant", active.map(option_id).unwrap_or_default())
                    .attr("data-state", open_text(open))
                    .build(),
            )
            .child(
                // Not a Tab stop: Down does the same from the box.
                Part::new("button", "button")
                    .attr("type", "button")
                    .attr("tabindex", "-1")
                    .attr("aria-label", label)
                    .attr("aria-expanded", bool_text(open))
                    .attr("aria-controls", &list_id)
                    .build(),
            )
            .child(
                Part::new("ul", "list")
                    .attr("role", "listbox")
                    .attr("id", &list_id)
                    .attr("aria-label", label)
                    .attr_if(!open, "hidden", "")
                    .children(options)
                    .build(),
            )
            .child(
                Part::new("div", "status")
                    .attr("role", "status")
                    .text(if self.open && matches.is_empty() { nothing_found } else { "" })
                    .build(),
            )
            .build()
    }
}
