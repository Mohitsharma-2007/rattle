//! A number field: a text box for a whole number, with a button on each
//! side to step it. Up and Down move to the next step, Page Up and Page
//! Down ten steps, all within the limits. What the user types is left as it
//! is until they leave the box or press Enter: then a number outside the
//! limits is moved to the nearest one, and a text that is no number stays,
//! marked invalid, for the user to repair.

use crate::part::Part;
use crate::Key;
use ui::element::{BuildError, Element};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumberField {
    id: String,
    min: i64,
    max: i64,
    /// Where the steps count from: the lower limit, or 0 without one.
    base: i64,
    step: i64,
    text: String,
    /// The user is done typing, so a bad text may be called invalid.
    left: bool,
    disabled: bool,
}

impl NumberField {
    /// An empty field that steps by `step` (at least 1) from `min`, or
    /// from 0 without one. A `max` below `min` is taken as `min`.
    pub fn new(id: &str, min: Option<i64>, max: Option<i64>, step: i64) -> NumberField {
        let low = min.unwrap_or(i64::MIN);
        NumberField {
            id: id.to_string(),
            min: low,
            max: max.unwrap_or(i64::MAX).max(low),
            base: min.unwrap_or(0),
            step: step.max(1),
            text: String::new(),
            left: false,
            disabled: false,
        }
    }

    /// The same field, disabled: keys and buttons do nothing.
    pub fn disabled(mut self, disabled: bool) -> NumberField {
        self.disabled = disabled;
        self
    }

    /// Shows `value`, moved into the limits.
    pub fn set(&mut self, value: i64) {
        self.text = value.clamp(self.min, self.max).to_string();
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The number in the box. `None` while it is empty, half typed or
    /// outside the limits.
    pub fn value(&self) -> Option<i64> {
        let value = i64::try_from(self.number()?).ok()?;
        (self.min..=self.max).contains(&value).then_some(value)
    }

    /// The number typed, whatever the limits.
    fn number(&self) -> Option<i128> {
        self.text.trim().parse().ok()
    }

    /// The box now holds `text`, kept as it is.
    pub fn type_text(&mut self, text: &str) {
        self.text = text.to_string();
        self.left = false;
    }

    /// Focus left the box: a number is moved into the limits.
    pub fn leave(&mut self) {
        self.left = true;
        if let Some(number) = self.number() {
            self.keep(number);
        }
    }

    /// Left holding a text that is no number.
    pub fn is_invalid(&self) -> bool {
        self.left && !self.text.trim().is_empty() && self.value().is_none()
    }

    fn keep(&mut self, number: i128) {
        let within = number.clamp(self.min.into(), self.max.into());
        self.text = within.to_string();
    }

    /// The button that adds was clicked.
    pub fn increase(&mut self) {
        self.move_by(1);
    }

    /// The button that takes away was clicked.
    pub fn decrease(&mut self) {
        self.move_by(-1);
    }

    /// Moves by `steps`. A number between two steps goes to the next one
    /// first, an empty box to 0 or the limit nearest to it, and a text that
    /// is no number is left alone.
    fn move_by(&mut self, steps: i128) {
        if self.disabled {
            return;
        }
        if self.text.trim().is_empty() {
            return self.keep(0);
        }
        let Some(number) = self.number() else { return };
        // Within the limits first, so that i128 cannot overflow.
        let offset = number.clamp(self.min.into(), self.max.into()) - i128::from(self.base);
        let step = i128::from(self.step);
        let below = offset.div_euclid(step);
        let partial = i128::from(steps < 0 && offset.rem_euclid(step) != 0);
        self.keep(i128::from(self.base) + (below + partial + steps) * step);
    }

    /// A key on the box. Returns whether the field took it; if not, the key
    /// edits the text, submits the form or moves focus as in any text box.
    pub fn key(&mut self, key: Key) -> bool {
        match key {
            Key::Up => self.move_by(1),
            Key::Down => self.move_by(-1),
            Key::PageUp => self.move_by(10),
            Key::PageDown => self.move_by(-10),
            Key::Enter => {
                self.leave();
                return false;
            }
            _ => return false,
        }
        !self.disabled
    }

    /// The box named `label` between its buttons, named `decrease` and
    /// `increase` ("Fewer guests", "More guests").
    pub fn view(&self, label: &str, decrease: &str, increase: &str) -> Result<Element, BuildError> {
        let value = self.value();
        // Not Tab stops: the arrow keys do the same from the box.
        let button = |part: &str, name: &str, limit: i64| {
            Part::new("button", part)
                .attr("type", "button")
                .attr("tabindex", "-1")
                .attr("aria-label", name)
                .attr("aria-controls", &self.id)
                .attr_if(self.disabled || value == Some(limit), "disabled", "")
                .build()
        };
        Part::new("div", "root")
            .child(Part::new("label", "label").attr("for", &self.id).text(label).build())
            .child(button("decrease", decrease, self.min))
            .child(
                Part::new("input", "input")
                    .attr("type", "text")
                    .attr("role", "spinbutton")
                    .attr("id", &self.id)
                    // A digits-only keyboard may have no minus sign.
                    .attr_if(self.min >= 0, "inputmode", "numeric")
                    .attr("autocomplete", "off")
                    .attr("value", &self.text)
                    .attr_if(self.min != i64::MIN, "aria-valuemin", self.min.to_string())
                    .attr_if(self.max != i64::MAX, "aria-valuemax", self.max.to_string())
                    .attr_if(value.is_some(), "aria-valuenow", value.unwrap_or(0).to_string())
                    .attr_if(self.is_invalid(), "aria-invalid", "true")
                    .attr_if(self.disabled, "disabled", "")
                    .build(),
            )
            .child(button("increase", increase, self.max))
            .build()
    }
}
