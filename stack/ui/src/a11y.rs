//! Accessible output: the accessibility tree a screen reader sees, the
//! keyboard focus order, and a development check for unnamed controls.
//!
//! Owns: `Role`, `States`, `A11yNode`, `tree`, `focus_order`, `next_focus`
//! and `check`, all computed from the element tree alone, so every
//! renderer reports the same roles, names and states: the web renderer's
//! DOM already carries them, and a native renderer hands this tree to its
//! platform's accessibility API. Never absorbs: moving focus, which is
//! the renderer's (`ui_state::mounted`), or any platform call.
//!
//! Roles come from an explicit `role` attribute or the tag. Names follow
//! the usual order: `aria-labelledby`, then `aria-label`, then the host
//! language (a `<label>`, `alt`, a button input's `value`), then the
//! content for roles named by it, then `title`, then `placeholder`.

use crate::diff::Path;
use crate::element::{Element, Node};
use std::collections::BTreeMap;

/// What an element is to assistive technology.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Role {
    Button,
    Link,
    TextBox,
    SearchBox,
    CheckBox,
    Radio,
    ComboBox,
    ListBox,
    Option,
    Slider,
    ProgressBar,
    SpinButton,
    Switch,
    Image,
    Heading(u8),
    List,
    ListItem,
    Form,
    Navigation,
    Main,
    Banner,
    ContentInfo,
    Region,
    Dialog,
    Menu,
    MenuItem,
    TabList,
    Tab,
    TabPanel,
    Tooltip,
    /// A polite live region: read out when the user is idle.
    Status,
    /// An assertive live region: read out at once.
    Alert,
    Table,
    Row,
    Cell,
    ColumnHeader,
    Group,
    Paragraph,
    /// Plain text.
    Text,
    /// An explicit role this module has no variant for, kept as written.
    Other(String),
}

impl Role {
    /// A control a user operates, which must have a name.
    pub fn is_control(&self) -> bool {
        matches!(
            self,
            Role::Button
                | Role::Link
                | Role::TextBox
                | Role::SearchBox
                | Role::CheckBox
                | Role::Radio
                | Role::ComboBox
                | Role::ListBox
                | Role::Slider
                | Role::SpinButton
                | Role::Switch
                | Role::MenuItem
                | Role::Tab
        )
    }

    /// Takes its name from its content when nothing else names it.
    fn named_by_content(&self) -> bool {
        matches!(
            self,
            Role::Button
                | Role::Link
                | Role::Heading(_)
                | Role::Option
                | Role::Cell
                | Role::ColumnHeader
                | Role::CheckBox
                | Role::Radio
                | Role::Switch
                | Role::ListItem
                | Role::MenuItem
                | Role::Tab
                | Role::Tooltip
        )
    }

    fn from_attribute(value: &str) -> Option<Role> {
        Some(match value {
            "button" => Role::Button,
            "link" => Role::Link,
            "textbox" => Role::TextBox,
            "searchbox" => Role::SearchBox,
            "checkbox" => Role::CheckBox,
            "radio" => Role::Radio,
            "combobox" => Role::ComboBox,
            "listbox" => Role::ListBox,
            "option" => Role::Option,
            "slider" => Role::Slider,
            "progressbar" => Role::ProgressBar,
            "spinbutton" => Role::SpinButton,
            "switch" => Role::Switch,
            "img" | "image" => Role::Image,
            "heading" => Role::Heading(2),
            "list" => Role::List,
            "listitem" => Role::ListItem,
            "form" => Role::Form,
            "navigation" => Role::Navigation,
            "main" => Role::Main,
            "banner" => Role::Banner,
            "contentinfo" => Role::ContentInfo,
            "region" => Role::Region,
            "dialog" => Role::Dialog,
            "menu" => Role::Menu,
            "menuitem" => Role::MenuItem,
            "tablist" => Role::TabList,
            "tab" => Role::Tab,
            "tabpanel" => Role::TabPanel,
            "tooltip" => Role::Tooltip,
            "status" => Role::Status,
            "alert" => Role::Alert,
            "table" => Role::Table,
            "row" => Role::Row,
            "cell" => Role::Cell,
            "columnheader" => Role::ColumnHeader,
            "group" => Role::Group,
            "paragraph" => Role::Paragraph,
            "none" | "presentation" | "generic" => return None,
            other => Role::Other(other.to_string()),
        })
    }
}

/// States a screen reader announces. `None` means the state does not
/// apply to the element.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct States {
    pub disabled: bool,
    pub required: bool,
    pub invalid: bool,
    pub checked: Option<bool>,
    pub expanded: Option<bool>,
    pub selected: Option<bool>,
}

/// One node of the accessibility tree. Elements with no role of their
/// own (a plain `div`) are left out and their children lifted.
#[derive(Clone, Debug, PartialEq)]
pub struct A11yNode {
    pub role: Role,
    pub name: String,
    pub states: States,
    /// Where the element is in the element tree.
    pub path: Path,
    pub children: Vec<A11yNode>,
}

fn attr<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
    node.attrs().iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
}

fn flag(node: &Node, name: &str) -> bool {
    attr(node, name).is_some()
}

fn aria_bool(node: &Node, name: &str) -> Option<bool> {
    match attr(node, name) {
        Some("true") => Some(true),
        Some("false") => Some(false),
        _ => None,
    }
}

fn input_type(node: &Node) -> String {
    attr(node, "type").unwrap_or("text").to_ascii_lowercase()
}

fn hidden(node: &Node) -> bool {
    attr(node, "aria-hidden") == Some("true") || flag(node, "hidden")
}

/// The role an element has, or `None` for one with no meaning of its own.
pub fn role(node: &Node) -> Option<Role> {
    if let Some(explicit) = attr(node, "role") {
        let first = explicit.split_whitespace().next().unwrap_or("");
        return Role::from_attribute(first);
    }
    Some(match node.tag() {
        "button" => Role::Button,
        "a" if flag(node, "href") => Role::Link,
        "input" => match input_type(node).as_str() {
            "button" | "submit" | "reset" | "image" => Role::Button,
            "checkbox" => Role::CheckBox,
            "radio" => Role::Radio,
            "range" => Role::Slider,
            "number" => Role::SpinButton,
            "search" => Role::SearchBox,
            "hidden" => return None,
            _ => Role::TextBox,
        },
        "textarea" => Role::TextBox,
        "select" if flag(node, "multiple") => Role::ListBox,
        "select" => Role::ComboBox,
        "option" => Role::Option,
        "img" if attr(node, "alt") == Some("") => return None,
        "img" => Role::Image,
        "h1" => Role::Heading(1),
        "h2" => Role::Heading(2),
        "h3" => Role::Heading(3),
        "h4" => Role::Heading(4),
        "h5" => Role::Heading(5),
        "h6" => Role::Heading(6),
        "ul" | "ol" => Role::List,
        "li" => Role::ListItem,
        "form" => Role::Form,
        "nav" => Role::Navigation,
        "main" => Role::Main,
        "header" => Role::Banner,
        "footer" => Role::ContentInfo,
        "section" if flag(node, "aria-label") || flag(node, "aria-labelledby") => Role::Region,
        "dialog" => Role::Dialog,
        "table" => Role::Table,
        "tr" => Role::Row,
        "td" => Role::Cell,
        "th" => Role::ColumnHeader,
        "fieldset" => Role::Group,
        "p" => Role::Paragraph,
        _ => return None,
    })
}

/// Facts about the whole tree that names need: elements by id, and the
/// text of each `<label for>`.
struct Index<'a> {
    by_id: BTreeMap<&'a str, (&'a Node, bool)>,
    labels: BTreeMap<&'a str, String>,
}

impl<'a> Index<'a> {
    fn new(root: &'a Element) -> Self {
        let mut index = Index { by_id: BTreeMap::new(), labels: BTreeMap::new() };
        index.visit(root, false);
        index
    }

    fn visit(&mut self, element: &'a Element, ancestor_hidden: bool) {
        let Element::Node(node) = element else {
            return;
        };
        let is_hidden = ancestor_hidden || hidden(node);
        if let Some(id) = attr(node, "id") {
            self.by_id.entry(id).or_insert((node, is_hidden));
        }
        if node.tag() == "label" {
            if let Some(target) = attr(node, "for") {
                let text = text_of(element);
                let entry = self.labels.entry(target).or_default();
                join(entry, &text);
            }
        }
        for child in node.children() {
            self.visit(child, is_hidden);
        }
    }
}

fn join(into: &mut String, more: &str) {
    let more = more.trim();
    if more.is_empty() {
        return;
    }
    if !into.is_empty() {
        into.push(' ');
    }
    into.push_str(more);
}

/// The text a subtree reads as: its text, an image's `alt`, a control's
/// label; hidden parts and form fields' values are skipped.
fn text_of(element: &Element) -> String {
    let mut out = String::new();
    collect_text(element, &mut out, false);
    out
}

fn collect_text(element: &Element, out: &mut String, include_hidden: bool) {
    match element {
        Element::Text(text) => join(out, text),
        Element::Node(node) if !include_hidden && hidden(node) => {}
        Element::Node(node) => {
            if let Some(label) = attr(node, "aria-label").filter(|label| !label.trim().is_empty()) {
                return join(out, label);
            }
            match node.tag() {
                "img" => join(out, attr(node, "alt").unwrap_or("")),
                "input" | "select" | "textarea" => {}
                _ => {
                    for child in node.children() {
                        collect_text(child, out, include_hidden);
                    }
                }
            }
        }
    }
}

fn name(node: &Node, role: &Role, index: &Index<'_>, label: Option<&str>) -> String {
    if let Some(ids) = attr(node, "aria-labelledby") {
        let mut name = String::new();
        for id in ids.split_whitespace() {
            if let Some(&(target, is_hidden)) = index.by_id.get(id) {
                // An explicitly referenced hidden label contributes its
                // subtree; hidden children of a visible label do not.
                collect_text(&Element::Node(target.clone()), &mut name, is_hidden);
            }
        }
        if !name.is_empty() {
            return name;
        }
    }
    if let Some(label) = attr(node, "aria-label").map(str::trim).filter(|label| !label.is_empty()) {
        return label.to_string();
    }
    let mut host = String::new();
    match node.tag() {
        "input" | "select" | "textarea" => {
            if let Some(text) = attr(node, "id").and_then(|id| index.labels.get(id)) {
                join(&mut host, text);
            }
            if host.is_empty() {
                join(&mut host, label.unwrap_or(""));
            }
            if host.is_empty() && node.tag() == "input" {
                match input_type(node).as_str() {
                    "submit" => join(&mut host, attr(node, "value").unwrap_or("Submit")),
                    "reset" => join(&mut host, attr(node, "value").unwrap_or("Reset")),
                    "button" => join(&mut host, attr(node, "value").unwrap_or("")),
                    "image" => join(&mut host, attr(node, "alt").unwrap_or("")),
                    _ => {}
                }
            }
        }
        "img" => join(&mut host, attr(node, "alt").unwrap_or("")),
        _ => {}
    }
    if host.is_empty() && role.named_by_content() {
        for child in node.children() {
            collect_text(child, &mut host, false);
        }
    }
    if host.is_empty() {
        join(&mut host, attr(node, "title").unwrap_or(""));
    }
    if host.is_empty() {
        join(&mut host, attr(node, "placeholder").unwrap_or(""));
    }
    host
}

fn states(node: &Node, role: &Role) -> States {
    let checked = match role {
        Role::CheckBox | Role::Radio | Role::Switch => {
            Some(aria_bool(node, "aria-checked").unwrap_or_else(|| flag(node, "checked")))
        }
        _ => None,
    };
    let selected = match role {
        Role::Option | Role::Tab => Some(aria_bool(node, "aria-selected").unwrap_or_else(|| flag(node, "selected"))),
        // The cells and rows of a grid, and the items of a tree.
        _ => aria_bool(node, "aria-selected"),
    };
    States {
        disabled: flag(node, "disabled") || aria_bool(node, "aria-disabled") == Some(true),
        required: flag(node, "required") || aria_bool(node, "aria-required") == Some(true),
        invalid: aria_bool(node, "aria-invalid") == Some(true),
        checked,
        expanded: aria_bool(node, "aria-expanded"),
        selected,
    }
}

/// The accessibility tree of `root`: the nodes that have a role, with
/// their names and states. A tree whose root has no role is wrapped in a
/// `Group` with an empty name at `[]`.
pub fn tree(root: &Element) -> A11yNode {
    let index = Index::new(root);
    let mut top = Vec::new();
    build(root, &index, &mut Vec::new(), None, &mut top);
    if top.len() == 1 && top[0].path.is_empty() {
        return top.remove(0);
    }
    A11yNode { role: Role::Group, name: String::new(), states: States::default(), path: Vec::new(), children: top }
}

fn build(element: &Element, index: &Index<'_>, path: &mut Path, label: Option<&str>, out: &mut Vec<A11yNode>) {
    let node = match element {
        Element::Text(text) if !text.trim().is_empty() => {
            out.push(A11yNode {
                role: Role::Text,
                name: text.trim().to_string(),
                states: States::default(),
                path: path.clone(),
                children: Vec::new(),
            });
            return;
        }
        Element::Text(_) => return,
        Element::Node(node) if hidden(node) => return,
        Element::Node(node) => node,
    };
    // A wrapping <label> names the controls inside it.
    let wrapping = (node.tag() == "label" && !flag(node, "for")).then(|| text_of(element));
    let label = wrapping.as_deref().or(label);
    let mut children = Vec::new();
    for (position, child) in node.children().iter().enumerate() {
        path.push(position);
        build(child, index, path, label, &mut children);
        path.pop();
    }
    match role(node) {
        Some(role) => {
            // Text inside a node named by it is already its name.
            if role.named_by_content() {
                children.retain(|child| child.role != Role::Text);
            }
            out.push(A11yNode {
                name: name(node, &role, index, label),
                states: states(node, &role),
                role,
                path: path.clone(),
                children,
            })
        }
        None => out.extend(children),
    }
}

/// Whether the keyboard reaches an element, and its `tabindex`.
fn tab_stop(node: &Node) -> Option<i32> {
    if flag(node, "disabled") {
        return None;
    }
    // A tabindex does not make an input in the Hidden state focusable.
    if node.tag() == "input" && input_type(node) == "hidden" {
        return None;
    }
    // If tabindex does not parse, use the element's default focusability.
    let index = attr(node, "tabindex").and_then(|value| value.trim().parse().ok());
    if index.is_some() {
        return index.filter(|index: &i32| *index >= 0);
    }
    let native = match node.tag() {
        "a" => flag(node, "href"),
        "input" | "button" | "select" | "textarea" => true,
        _ => flag(node, "contenteditable"),
    };
    native.then_some(0)
}

/// Where Tab goes, in order: positive `tabindex` values first, lowest
/// first, then everything else the keyboard reaches in document order.
/// Disabled and hidden elements are left out. A `tabindex="-1"` element
/// is also left out, even when it can be focused programmatically.
pub fn focus_order(root: &Element) -> Vec<Path> {
    let mut stops = Vec::new();
    collect_stops(root, &mut Vec::new(), &mut stops);
    // Stable: equal tabindex values keep document order.
    stops.sort_by_key(|(index, _)| if *index > 0 { *index } else { i32::MAX });
    stops.into_iter().map(|(_, path)| path).collect()
}

fn collect_stops(element: &Element, path: &mut Path, out: &mut Vec<(i32, Path)>) {
    let Element::Node(node) = element else {
        return;
    };
    if hidden(node) {
        return;
    }
    if let Some(index) = tab_stop(node) {
        out.push((index, path.clone()));
    }
    for (position, child) in node.children().iter().enumerate() {
        path.push(position);
        collect_stops(child, path, out);
        path.pop();
    }
}

/// Where Tab (or Shift+Tab, `backwards`) moves focus from `current`,
/// wrapping at the ends. From an element not in the order, Tab goes to
/// the first stop and Shift+Tab to the last.
pub fn next_focus(order: &[Path], current: Option<&Path>, backwards: bool) -> Option<Path> {
    if order.is_empty() {
        return None;
    }
    let at = current.and_then(|current| order.iter().position(|path| path == current));
    let next = match (at, backwards) {
        (Some(at), false) => (at + 1) % order.len(),
        (Some(at), true) => (at + order.len() - 1) % order.len(),
        (None, false) => 0,
        (None, true) => order.len() - 1,
    };
    Some(order[next].clone())
}

/// A problem the development check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// An `img` with no `alt` and no other name. `alt=""` marks a
    /// decorative image and is fine.
    ImageWithoutText,
    /// A button or link with no name.
    ControlWithoutName(Role),
    /// A field with no label.
    InputWithoutLabel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    pub path: Path,
    pub problem: Problem,
}

/// The development check: every image, button, link and field in the
/// accessibility tree must have a name.
pub fn check(root: &Element) -> Vec<Warning> {
    let mut warnings = Vec::new();
    visit_check(&tree(root), &mut warnings);
    warnings
}

fn visit_check(node: &A11yNode, out: &mut Vec<Warning>) {
    if node.name.is_empty() {
        let problem = match &node.role {
            Role::Image => Some(Problem::ImageWithoutText),
            Role::Button | Role::Link => Some(Problem::ControlWithoutName(node.role.clone())),
            role if role.is_control() => Some(Problem::InputWithoutLabel),
            _ => None,
        };
        if let Some(problem) = problem {
            out.push(Warning { path: node.path.clone(), problem });
        }
    }
    for child in &node.children {
        visit_check(child, out);
    }
}
