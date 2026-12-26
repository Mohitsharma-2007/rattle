use crate::a11y::{check, focus_order, next_focus, tree, A11yNode, Problem, Role, Warning};
use crate::element::{Element, Node};

/// A node from a tag, attributes and children.
fn el(tag: &str, attrs: &[(&str, &str)], children: Vec<Element>) -> Element {
    let mut node = Node::new(tag).unwrap();
    for (name, value) in attrs {
        node = node.attr(name, value).unwrap();
    }
    Element::node(node.with_children(children).unwrap())
}

fn text(text: &str) -> Element {
    Element::text(text)
}

/// Every node of the tree, depth first.
fn all(node: &A11yNode) -> Vec<&A11yNode> {
    let mut out = vec![node];
    for child in &node.children {
        out.extend(all(child));
    }
    out
}

fn signup() -> Element {
    el(
        "form",
        &[("aria-label", "Sign up")],
        vec![
            el("h2", &[], vec![text("Create an account")]),
            el("label", &[("for", "email")], vec![text("Email")]),
            el("input", &[("id", "email"), ("type", "email"), ("required", "")], vec![]),
            el("label", &[], vec![el("input", &[("type", "checkbox"), ("checked", "")], vec![]), text(" Send me news")]),
            el("span", &[("id", "plan-label")], vec![text("Plan")]),
            el(
                "select",
                &[("aria-labelledby", "plan-label")],
                vec![el("option", &[("selected", "")], vec![text("Free")]), el("option", &[], vec![text("Pro")])],
            ),
            el("input", &[("type", "search"), ("placeholder", "Find a team")], vec![]),
            el("button", &[("aria-expanded", "false")], vec![el("img", &[("src", "i.svg"), ("alt", "More options")], vec![])]),
            el("a", &[("href", "/terms")], vec![text("Terms")]),
            el("img", &[("src", "divider.svg"), ("alt", "")], vec![]),
            el("div", &[("aria-hidden", "true")], vec![el("button", &[], vec![])]),
            el("input", &[("type", "submit")], vec![]),
        ],
    )
}

#[test]
fn every_control_in_a_rendered_form_has_a_role_and_a_name() {
    let form = signup();
    let root = tree(&form);
    assert_eq!((&root.role, root.name.as_str(), root.path.as_slice()), (&Role::Form, "Sign up", &[][..]));
    let controls: Vec<(Role, &str, Vec<usize>)> = all(&root)
        .into_iter()
        .filter(|node| node.role.is_control())
        .map(|node| (node.role.clone(), node.name.as_str(), node.path.clone()))
        .collect();
    assert_eq!(
        controls,
        [
            (Role::TextBox, "Email", vec![2]),
            (Role::CheckBox, "Send me news", vec![3, 0]),
            (Role::ComboBox, "Plan", vec![5]),
            (Role::SearchBox, "Find a team", vec![6]),
            (Role::Button, "More options", vec![7]),
            (Role::Link, "Terms", vec![8]),
            (Role::Button, "Submit", vec![11]),
        ]
    );
    // States a screen reader announces.
    let find = |path: &[usize]| all(&root).into_iter().find(|node| node.path == path).unwrap().clone();
    assert!(find(&[2]).states.required);
    assert_eq!(find(&[3, 0]).states.checked, Some(true));
    assert_eq!(find(&[7]).states.expanded, Some(false));
    let options: Vec<_> = find(&[5]).children.iter().map(|option| (option.name.clone(), option.states.selected)).collect();
    assert_eq!(options, [("Free".to_string(), Some(true)), ("Pro".to_string(), Some(false))]);
    // The heading is there with its level and text; the decorative image
    // and the hidden button are not.
    assert_eq!((find(&[0]).role, find(&[0]).name), (Role::Heading(2), "Create an account".to_string()));
    assert!(all(&root).iter().all(|node| node.path != [9] && node.path != [10, 0]));
    assert_eq!(check(&form), []);
}

#[test]
fn the_check_flags_unnamed_controls_and_tab_follows_document_order() {
    let page = el(
        "main",
        &[],
        vec![
            el("img", &[("src", "chart.png")], vec![]),
            el("button", &[], vec![el("img", &[("src", "x.svg"), ("alt", "")], vec![])]),
            el("input", &[("type", "text"), ("id", "q")], vec![]),
            el("a", &[("href", "/")], vec![]),
            el("input", &[("type", "checkbox"), ("aria-label", "Agree")], vec![]),
            el("button", &[("disabled", "")], vec![text("Off")]),
            el("div", &[("tabindex", "0"), ("role", "button")], vec![text("Custom")]),
            el("button", &[("tabindex", "-1")], vec![text("Skip me")]),
            el("a", &[("name", "anchor")], vec![text("not a link")]),
            el("input", &[("type", "hidden")], vec![]),
            el("button", &[("tabindex", "2")], vec![text("Second")]),
            el("button", &[("tabindex", "1")], vec![text("First")]),
        ],
    );
    assert_eq!(
        check(&page),
        [
            Warning { path: vec![0], problem: Problem::ImageWithoutText },
            Warning { path: vec![1], problem: Problem::ControlWithoutName(Role::Button) },
            Warning { path: vec![2], problem: Problem::InputWithoutLabel },
            Warning { path: vec![3], problem: Problem::ControlWithoutName(Role::Link) },
        ]
    );

    // Positive tabindex first, lowest first; then document order. Disabled,
    // hidden, tabindex -1 and an anchor without href are skipped.
    let order = focus_order(&page);
    assert_eq!(order, [vec![11], vec![10], vec![1], vec![2], vec![3], vec![4], vec![6]]);
    assert_eq!(next_focus(&order, None, false), Some(vec![11]));
    assert_eq!(next_focus(&order, Some(&vec![2]), false), Some(vec![3]));
    assert_eq!(next_focus(&order, Some(&vec![6]), false), Some(vec![11]));
    assert_eq!(next_focus(&order, Some(&vec![11]), true), Some(vec![6]));
    assert_eq!(next_focus(&order, Some(&vec![7]), true), Some(vec![6]));
    assert_eq!(next_focus(&[], None, false), None);
}

#[test]
fn widget_roles_are_named_and_tabs_say_which_is_selected() {
    let page = el(
        "div",
        &[],
        vec![
            el("ul", &[("role", "menu"), ("aria-label", "File")], vec![el("li", &[("role", "menuitem")], vec![text("Open")])]),
            el(
                "div",
                &[("role", "tablist"), ("aria-label", "Settings")],
                vec![
                    el("button", &[("role", "tab"), ("aria-selected", "true")], vec![text("General")]),
                    el("button", &[("role", "tab"), ("aria-selected", "false")], vec![text("About")]),
                    el("button", &[("role", "tab")], vec![text("Help")]),
                ],
            ),
            el("div", &[("role", "tabpanel"), ("aria-label", "General")], vec![]),
            el("div", &[("role", "tooltip")], vec![text("Ctrl+S")]),
            el("div", &[("role", "status")], vec![]),
            el("div", &[("role", "alert")], vec![]),
            el("div", &[("role", "progressbar"), ("aria-label", "Upload")], vec![]),
        ],
    );
    let root = tree(&page);
    let found: Vec<(Role, &str, Option<bool>)> =
        all(&root).into_iter().skip(1).map(|node| (node.role.clone(), node.name.as_str(), node.states.selected)).collect();
    assert_eq!(
        found,
        vec![
            (Role::Menu, "File", None),
            (Role::MenuItem, "Open", None),
            (Role::TabList, "Settings", None),
            (Role::Tab, "General", Some(true)),
            (Role::Tab, "About", Some(false)),
            (Role::Tab, "Help", Some(false)),
            (Role::TabPanel, "General", None),
            (Role::Tooltip, "Ctrl+S", None),
            (Role::Status, "", None),
            (Role::Alert, "", None),
            (Role::ProgressBar, "Upload", None),
        ]
    );
    let unnamed = el("div", &[], vec![el("li", &[("role", "menuitem")], vec![]), el("b", &[("role", "tab")], vec![])]);
    assert_eq!(check(&unnamed).len(), 2, "menu items and tabs are controls that need a name");
}

#[test]
fn explicit_hidden_labels_name_controls_without_exposing_hidden_nodes() {
    let page = el("main", &[], vec![
        el("span", &[("id", "hidden-title"), ("hidden", "")],
           vec![el("span", &[("hidden", "")], vec![text("Delete file")])]),
        el("div", &[("hidden", "")],
           vec![el("span", &[("id", "nested-title")],
                   vec![el("span", &[("hidden", "")], vec![text("Save file")])])]),
        el("span", &[("id", "visible-title")],
           vec![text("Open file"), el("span", &[("hidden", "")], vec![text("not a label")])]),
        el("button", &[("aria-labelledby", "hidden-title")], vec![]),
        el("button", &[("aria-labelledby", "nested-title")], vec![]),
        el("button", &[("aria-labelledby", "visible-title")], vec![]),
    ]);
    let root = tree(&page);
    let nodes = all(&root);
    let buttons: Vec<_> = nodes.iter().filter(|node| node.role == Role::Button).map(|node| node.name.as_str()).collect();
    assert_eq!(buttons, ["Delete file", "Save file", "Open file"]);
    assert!(!nodes.iter().any(|node| matches!(node.path.first(), Some(0 | 1)) || node.path == [2, 1]));
    assert_eq!(check(&page), []);
}

#[test]
fn tabindex_does_not_make_hidden_inputs_tab_stops() {
    let page = el("main", &[], vec![
        el("input", &[("type", "hidden"), ("tabindex", "1")], vec![]),
        el("input", &[("type", "text"), ("tabindex", "0")], vec![]),
        el("input", &[("type", "HiDdEn"), ("tabindex", "0")], vec![]),
        el("button", &[], vec![text("Continue")]),
    ]);
    let order = focus_order(&page);
    assert_eq!(order, [vec![1], vec![3]]);
    assert_eq!(next_focus(&order, None, false), Some(vec![1]));
    assert_eq!(next_focus(&order, Some(&vec![1]), false), Some(vec![3]));
}

#[test]
fn an_unparseable_tabindex_keeps_default_focusability() {
    let root = el(
        "div",
        &[],
        vec![
            el("button", &[("tabindex", "")], vec![]),
            el("a", &[("href", "/help"), ("tabindex", "auto")], vec![]),
            el("div", &[("tabindex", "")], vec![]),
            el("button", &[("tabindex", "-1")], vec![]),
            el("button", &[("tabindex", "2")], vec![]),
            el("button", &[("tabindex", ""), ("disabled", "")], vec![]),
            el("input", &[], vec![]),
        ],
    );
    let order = focus_order(&root);
    assert_eq!(order, [vec![4], vec![0], vec![1], vec![6]]);
    assert_eq!(next_focus(&order, Some(&vec![4]), false), Some(vec![0]));
}

#[test]
fn any_role_with_aria_selected_says_so() {
    let cell = |attrs: &[(&str, &str)]| tree(&el("div", attrs, vec![text("29")])).states.selected;
    assert_eq!(cell(&[("role", "gridcell"), ("aria-selected", "true")]), Some(true));
    assert_eq!(cell(&[("role", "gridcell"), ("aria-selected", "false")]), Some(false));
    assert_eq!(cell(&[("role", "gridcell")]), None, "not one to select");
}
