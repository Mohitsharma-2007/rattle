use super::{attr, text, with_role};
use crate::badge::Badge;
use ui::a11y::{focus_order, Role};
use ui::diff::Path;
use ui::element::Element;

#[test]
fn a_badge_shows_its_count_caps_it_and_hides_at_zero() {
    let mut badge = Badge::new(0);
    assert!(!badge.is_shown());
    assert_eq!(badge.text(), "");
    badge.set(5);
    assert!(badge.is_shown());
    assert_eq!(badge.text(), "5");
    assert_eq!(Badge::new(150).text(), "99+", "capped");
    assert_eq!(Badge::new(99).text(), "99", "the cap itself is not a plus");
    assert_eq!(Badge::new(2).max(0).text(), "1+", "a cap of zero is one");
    assert_eq!(Badge::new(2).max(1).text(), "1+");
    assert_eq!(Badge::new(u64::MAX).text(), "99+", "no overflow at the top");
    badge.set(0);
    assert!(!badge.is_shown());
    assert_eq!(badge.count(), 0);
}

#[test]
fn the_badge_view_is_a_text_span_with_no_focus() {
    let view = Badge::new(3).view().unwrap();
    let Element::Node(span) = &view else { panic!("a badge is a span") };
    assert_eq!(span.tag(), "span");
    assert_eq!(span.attrs().len(), 2);
    let root: Path = Vec::new();
    let read = |name| attr(&view, &root, name);
    assert_eq!(read("data-part").as_deref(), Some("badge"));
    assert_eq!(read("data-state").as_deref(), Some("shown"));
    assert_eq!(read("hidden"), None);
    assert_eq!(span.children(), &[text("3")]);
    assert_eq!(with_role(&view, Role::Text)[0].name, "3");
    assert!(focus_order(&view).is_empty(), "a badge is no tab stop");

    let empty = Badge::new(0).view().unwrap();
    let Element::Node(span) = &empty else { panic!("a badge is a span") };
    assert_eq!(span.attrs().len(), 3);
    let read = |name| attr(&empty, &root, name);
    assert_eq!(read("data-part").as_deref(), Some("badge"));
    assert_eq!(read("data-state").as_deref(), Some("empty"));
    assert_eq!(read("hidden").as_deref(), Some(""));
    assert!(span.children().is_empty(), "nothing to read");
    assert!(focus_order(&empty).is_empty());
}
