//! A toggle group: buttons that stay pressed, such as bold and italic (any
//! number at once) or left, centre and right (one at most). It is one Tab
//! stop: Left and Right go round the buttons, Home and End jump, and Space
//! or Enter presses the one with focus, or lets go of it.

use crate::part::{bool_text, Part};
use crate::roving::{first, step, Orientation};
use crate::{Key, Reply, Target};
use ui::element::{BuildError, Element};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToggleGroup {
    label: String,
    labels: Vec<String>,
    disabled: Vec<bool>,
    on: Vec<bool>,
    many: bool,
    /// The button that takes Tab: the last one used.
    focused: usize,
}

impl ToggleGroup {
    /// A group named `label` of which one button at most is on: pressing
    /// one lets go of the others. Each button is a name and whether it is
    /// disabled.
    pub fn one(label: &str, buttons: &[(&str, bool)]) -> ToggleGroup {
        ToggleGroup::new(label, buttons, false)
    }

    /// A group named `label` of which any number of buttons can be on.
    pub fn many(label: &str, buttons: &[(&str, bool)]) -> ToggleGroup {
        ToggleGroup::new(label, buttons, true)
    }

    fn new(label: &str, buttons: &[(&str, bool)], many: bool) -> ToggleGroup {
        let disabled: Vec<bool> = buttons.iter().map(|(_, disabled)| *disabled).collect();
        ToggleGroup {
            label: label.to_string(),
            labels: buttons.iter().map(|(label, _)| label.to_string()).collect(),
            on: vec![false; buttons.len()],
            many,
            focused: first(&disabled).unwrap_or(0),
            disabled,
        }
    }

    pub fn is_on(&self, button: usize) -> bool {
        self.on.get(button) == Some(&true)
    }

    pub(crate) fn disabled(&self) -> &[bool] {
        &self.disabled
    }

    /// A button was pressed: it changes, unless disabled.
    pub fn press(&mut self, button: usize) -> Reply {
        if self.disabled.get(button) != Some(&false) {
            return Reply::default();
        }
        let on = !self.on[button];
        if !self.many {
            self.on.fill(false);
        }
        self.on[button] = on;
        self.focused = button;
        Reply { focus: Some(Target::Item(button)), chose: Some(button) }
    }

    pub fn key(&mut self, key: Key) -> Reply {
        if matches!(key, Key::Enter | Key::Space) {
            return self.press(self.focused);
        }
        match step(&self.disabled, self.focused, key, Orientation::Horizontal, true) {
            Some(at) => {
                self.focused = at;
                Reply::focus(Target::Item(at))
            }
            None => Reply::default(),
        }
    }

    pub fn view(&self) -> Result<Element, BuildError> {
        self.view_with_stop(Some(self.focused))
    }

    /// The group, with the button at `stop` taking Tab.
    pub(crate) fn view_with_stop(&self, stop: Option<usize>) -> Result<Element, BuildError> {
        let buttons = self.labels.iter().enumerate().map(|(at, text)| {
            Part::new("button", "toggle")
                .attr("type", "button")
                .attr("aria-pressed", bool_text(self.on[at]))
                .attr("tabindex", if stop == Some(at) && !self.disabled[at] { "0" } else { "-1" })
                .attr_if(self.disabled[at], "aria-disabled", "true")
                .attr("data-state", if self.on[at] { "on" } else { "off" })
                .text(text)
                .build()
        });
        Part::new("div", "group").attr("role", "group").attr("aria-label", &self.label).children(buttons).build()
    }
}
