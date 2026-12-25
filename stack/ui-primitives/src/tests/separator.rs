use super::{attr, node, text, with_role};
use crate::separator::{Orientation, Separator};
use ui::a11y::{focus_order, next_focus, Role};
use ui::diff::Path;

#[test]
fn a_meaningful_separator_announces_either_orientation() {
    let path: Path = vec![];
    for (orientation, word) in [
        (Orientation::Horizontal, "horizontal"),
        (Orientation::Vertical, "vertical"),
    ] {
        let view = Separator::new(orientation).view().unwrap();
        let separators = with_role(&view, Role::Other("separator".into()));
        assert_eq!(separators.len(), 1);
        assert_eq!(separators[0].path, path);
        assert_eq!(attr(&view, &path, "aria-orientation").as_deref(), Some(word));
        assert_eq!(attr(&view, &path, "data-part").as_deref(), Some("separator"));
        assert_eq!(attr(&view, &path, "data-state").as_deref(), Some(word));
    }
}

#[test]
fn a_decorative_separator_disappears_from_the_accessibility_tree() {
    let view = Separator::new(Orientation::Vertical).decorative().view().unwrap();
    let path: Path = vec![];
    assert_eq!(attr(&view, &path, "role").as_deref(), Some("none"));
    assert_eq!(attr(&view, &path, "aria-orientation"), None);
    assert_eq!(attr(&view, &path, "data-state").as_deref(), Some("vertical"));

    let page = node("div", &[], vec![text("First group"), view, text("Second group")]);
    let tree = ui::a11y::tree(&page);
    assert_eq!(tree.children.len(), 2);
    assert_eq!(tree.children[0].name, "First group");
    assert_eq!(tree.children[1].name, "Second group");
}

#[test]
fn tab_and_shift_tab_skip_both_kinds_of_separator() {
    let meaningful = Separator::new(Orientation::Horizontal).view().unwrap();
    let decorative = Separator::new(Orientation::Horizontal).decorative().view().unwrap();
    let page = node(
        "div",
        &[],
        vec![
            node("button", &[], vec![text("Before")]),
            meaningful,
            decorative,
            node("button", &[], vec![text("After")]),
        ],
    );
    let before = vec![0];
    let after = vec![3];
    let order = focus_order(&page);
    assert_eq!(order, vec![before.clone(), after.clone()]);
    assert_eq!(next_focus(&order, Some(&before), false), Some(after.clone()));
    assert_eq!(next_focus(&order, Some(&after), true), Some(before));
}
