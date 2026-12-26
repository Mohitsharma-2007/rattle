use super::{attr, role_attr, with_role};
use crate::loading::{Skeleton, Spinner};
use ui::a11y::Role;
use ui::element::Element;

#[test]
fn a_spinner_is_a_named_status_that_takes_no_focus() {
    let view = Spinner::new().view("Loading").unwrap();
    let found = with_role(&view, Role::Status);
    assert_eq!(found.len(), 1, "one status in {view:?}");
    assert_eq!(found[0].name, "Loading");
    let read = |name| role_attr(&view, Role::Status, name);
    assert_eq!(read("aria-live").as_deref(), Some("polite"));
    assert_eq!(read("data-part").as_deref(), Some("spinner"));
    assert_eq!(read("data-state").as_deref(), Some("loading"));
    assert!(ui::a11y::focus_order(&view).is_empty(), "a live region is never a tab stop");
    assert!(Spinner::default().view("").is_ok(), "an empty label still builds");
}

#[test]
fn a_skeleton_announces_loading_with_one_hidden_line_for_each() {
    let skeleton = Skeleton::new(3);
    assert_eq!(skeleton.lines(), 3);
    let view = skeleton.view("Saving").unwrap();
    let found = with_role(&view, Role::Status);
    assert_eq!(found.len(), 1, "one status in {view:?}");
    assert_eq!(found[0].name, "Saving");
    assert_eq!(role_attr(&view, Role::Status, "aria-busy").as_deref(), Some("true"));
    for line in 0..3 {
        let path = vec![line];
        assert_eq!(attr(&view, &path, "data-part").as_deref(), Some("line"));
        assert_eq!(attr(&view, &path, "aria-hidden").as_deref(), Some("true"));
    }
    assert!(ui::a11y::focus_order(&view).is_empty(), "a live region is never a tab stop");
    assert!(Skeleton::new(1000).view("Saving").is_ok(), "many lines are fine");
}

#[test]
fn a_skeleton_with_no_lines_is_the_region_alone() {
    let view = Skeleton::new(0).view("Saving").unwrap();
    let found = with_role(&view, Role::Status);
    assert_eq!(found.len(), 1, "the region is still announced");
    assert!(found[0].children.is_empty(), "no announced children");
    let Element::Node(root) = &view else { panic!("the skeleton is a node") };
    assert!(root.children().is_empty(), "no lines");
    assert!(ui::a11y::focus_order(&view).is_empty());
}
