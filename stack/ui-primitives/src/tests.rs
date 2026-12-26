//! Keyboard and accessibility-tree tests, one file per component. Each
//! view is read through `ui::a11y`, the tree a screen reader gets.

mod accordion;
mod alert_dialog;
mod avatar;
mod badge;
mod breadcrumb;
mod calendar;
mod carousel;
mod color_picker;
mod combobox;
mod context_menu;
mod data_table;
mod date_picker;
mod dialog;
mod hover_card;
mod loading;
mod menu;
mod navigation_menu;
mod number_field;
mod pagination;
mod popover;
mod progress;
mod pull_to_refresh;
mod resizable_panels;
mod rich_text;
mod right_to_left;
mod roving;
mod scroll_area;
mod select;
mod separator;
mod sidebar;
mod slider;
mod switch;
mod tabs;
mod toast;
mod toggle_group;
mod toolbar;
mod tooltip;
mod tree_view;
mod virtual_list;
mod week;

use ui::a11y::{tree, A11yNode, Role};
use ui::diff::Path;
use ui::element::{Element, Node};

/// Every node of the accessibility tree of `element`, depth first.
fn nodes(element: &Element) -> Vec<A11yNode> {
    fn walk(node: &A11yNode, out: &mut Vec<A11yNode>) {
        out.push(node.clone());
        node.children.iter().for_each(|child| walk(child, out));
    }
    let mut out = Vec::new();
    walk(&tree(element), &mut out);
    out
}

/// The nodes with `role`, depth first.
fn with_role(element: &Element, role: Role) -> Vec<A11yNode> {
    nodes(element).into_iter().filter(|node| node.role == role).collect()
}

/// The element node at `path`.
fn at<'a>(element: &'a Element, path: &Path) -> &'a Node {
    let mut here = element;
    for &step in path {
        let Element::Node(node) = here else { panic!("text on the way to {path:?}") };
        here = &node.children()[step];
    }
    match here {
        Element::Node(node) => node,
        Element::Text(text) => panic!("{path:?} is text {text:?}"),
    }
}

/// The value of attribute `name` on the node at `path`.
fn attr(element: &Element, path: &Path, name: &str) -> Option<String> {
    at(element, path).attrs().iter().find(|(key, _)| key == name).map(|(_, value)| value.clone())
}

/// The value of attribute `name` on the node with `role`, which must be unique.
fn role_attr(element: &Element, role: Role, name: &str) -> Option<String> {
    let found = with_role(element, role.clone());
    assert_eq!(found.len(), 1, "one {role:?} in {element:?}");
    attr(element, &found[0].path, name)
}

fn text(value: &str) -> Element {
    Element::text(value)
}

fn node(tag: &str, attrs: &[(&str, &str)], children: Vec<Element>) -> Element {
    let mut built = Node::new(tag).unwrap();
    for (name, value) in attrs {
        built = built.attr(name, value).unwrap();
    }
    for child in children {
        built = built.child(child).unwrap();
    }
    Element::node(built)
}
