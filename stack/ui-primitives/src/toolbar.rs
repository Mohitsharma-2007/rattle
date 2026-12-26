//! A toolbar: a row of buttons and toggle groups that is one Tab stop, so
//! that a page with forty buttons does not take forty presses to pass. Left
//! and Right go round all of them, into and out of the groups, Home and End
//! jump, and Tab comes back to the one used last.
//!
//! `Target::Item` and `Reply::chose` count the buttons from the start of
//! the toolbar, those in the groups included.

use crate::part::Part;
use crate::roving::{first, step, Orientation};
use crate::toggle_group::ToggleGroup;
use crate::{Key, Reply, Target};
use ui::element::{BuildError, Element};

/// One thing on a toolbar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tool {
    Button { label: String, disabled: bool },
    Group(ToggleGroup),
}

impl Tool {
    pub fn button(label: &str, disabled: bool) -> Tool {
        Tool::Button { label: label.to_string(), disabled }
    }

    fn disabled(&self) -> &[bool] {
        match self {
            Tool::Button { disabled, .. } => std::slice::from_ref(disabled),
            Tool::Group(group) => group.disabled(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toolbar {
    tools: Vec<Tool>,
    focused: usize,
}

impl Toolbar {
    pub fn new(tools: Vec<Tool>) -> Toolbar {
        let mut toolbar = Toolbar { tools, focused: 0 };
        toolbar.focused = first(&toolbar.disabled()).unwrap_or(0);
        toolbar
    }

    pub fn tools(&self) -> &[Tool] {
        &self.tools
    }

    /// Whether each button is disabled, all groups in a row.
    fn disabled(&self) -> Vec<bool> {
        self.tools.iter().flat_map(|tool| tool.disabled().iter().copied()).collect()
    }

    /// The button at `item` was pressed. A toggle changes; what any other
    /// button does is the app's, told by `chose`.
    pub fn press(&mut self, item: usize) -> Reply {
        if self.disabled().get(item) != Some(&false) {
            return Reply::default();
        }
        let mut start = 0;
        for tool in &mut self.tools {
            let count = tool.disabled().len();
            if let Tool::Group(group) = tool {
                if (start..start + count).contains(&item) {
                    group.press(item - start);
                }
            }
            start += count;
        }
        self.focused = item;
        Reply { focus: Some(Target::Item(item)), chose: Some(item) }
    }

    pub fn key(&mut self, key: Key) -> Reply {
        if matches!(key, Key::Enter | Key::Space) {
            return self.press(self.focused);
        }
        match step(&self.disabled(), self.focused, key, Orientation::Horizontal, true) {
            Some(at) => {
                self.focused = at;
                Reply::focus(Target::Item(at))
            }
            None => Reply::default(),
        }
    }

    /// The toolbar, named `label`.
    pub fn view(&self, label: &str) -> Result<Element, BuildError> {
        let mut start = 0;
        let tools = self.tools.iter().map(|tool| {
            let stop = self.focused.checked_sub(start);
            start += tool.disabled().len();
            match tool {
                Tool::Button { label, disabled } => Part::new("button", "button")
                    .attr("type", "button")
                    .attr("tabindex", if stop == Some(0) && !disabled { "0" } else { "-1" })
                    .attr_if(*disabled, "aria-disabled", "true")
                    .text(label)
                    .build(),
                Tool::Group(group) => group.view_with_stop(stop),
            }
        });
        Part::new("div", "toolbar").attr("role", "toolbar").attr("aria-label", label).children(tools).build()
    }
}
