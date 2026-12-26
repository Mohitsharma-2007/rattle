use super::{at, attr, with_role};
use crate::breadcrumb::Breadcrumb;
use ui::a11y::Role;
use ui::element::Element;

fn view(items: &[(&str, Option<&str>)]) -> Element {
    Breadcrumb::new(items).view("Breadcrumb").unwrap()
}

#[test]
fn the_tree_is_a_named_navigation_with_the_current_page_last() {
    let breadcrumb =
        Breadcrumb::new(&[("Home", Some("/")), ("Library", Some("/library")), ("Book", Some("/book"))]);
    let view = breadcrumb.view("Breadcrumb").unwrap();
    let nav = with_role(&view, Role::Navigation);
    assert_eq!(nav.len(), 1);
    assert_eq!(nav[0].name, "Breadcrumb");
    assert_eq!(attr(&view, &nav[0].path, "data-part").as_deref(), Some("root"));
    let links = with_role(&view, Role::Link);
    let names: Vec<&str> = links.iter().map(|link| link.name.as_str()).collect();
    assert_eq!(names, ["Home", "Library"], "the last crumb is the current page, even when it has an href");
    let items = with_role(&view, Role::ListItem);
    assert_eq!(items.len(), 3);
    assert_eq!(attr(&view, &items[0].path, "data-state").as_deref(), Some("trail"));
    assert_eq!(attr(&view, &items[2].path, "data-state").as_deref(), Some("current"));
    let mut page = items[2].path.clone();
    page.push(0);
    assert_eq!(attr(&view, &page, "aria-current").as_deref(), Some("page"));
    for step in 0..2 {
        assert_eq!(attr(&view, &vec![0, step, 1], "data-part").as_deref(), Some("separator"));
    }
    assert_eq!(at(&view, &vec![0, 2]).children().len(), 1, "no separator after the current page");
    assert_eq!(ui::a11y::focus_order(&view), vec![links[0].path.clone(), links[1].path.clone()], "Tab: the links");
    assert_eq!(breadcrumb.items().len(), 3);
}

#[test]
fn links_and_separators_follow_each_crumb() {
    let breadcrumb = Breadcrumb::new(&[("Home", Some("/")), ("Library", None), ("Book", None)]);
    assert_eq!(breadcrumb.items()[1].href, None);
    let view = breadcrumb.view("Breadcrumb").unwrap();
    assert_eq!(
        attr(&view, &vec![0, 1, 0], "data-part").as_deref(),
        Some("text"),
        "a crumb without href is text, not a link"
    );
    assert_eq!(at(&view, &vec![0, 1, 0]).tag(), "span");
    assert_eq!(attr(&view, &vec![0, 1, 1], "data-part").as_deref(), Some("separator"));
    assert_eq!(attr(&view, &vec![0, 1, 1], "aria-hidden").as_deref(), Some("true"));
    let names: Vec<String> = with_role(&view, Role::ListItem).into_iter().map(|item| item.name).collect();
    assert_eq!(names, ["Home", "Library", "Book"], "separators are never part of a name");
}

#[test]
fn an_empty_trail_is_still_a_named_navigation() {
    let empty = view(&[]);
    let nav = with_role(&empty, Role::Navigation);
    assert_eq!(nav.len(), 1);
    assert_eq!(nav[0].name, "Breadcrumb");
    assert_eq!(with_role(&empty, Role::List).len(), 1);
    assert!(with_role(&empty, Role::ListItem).is_empty());
    assert!(ui::a11y::focus_order(&empty).is_empty());

    let single = view(&[("Home", Some("/"))]);
    assert!(with_role(&single, Role::Link).is_empty(), "the only crumb is the current page");
    let items = with_role(&single, Role::ListItem);
    assert_eq!(items.len(), 1);
    assert_eq!(attr(&single, &items[0].path, "data-state").as_deref(), Some("current"));
    assert_eq!(at(&single, &vec![0, 0]).children().len(), 1, "no separator after the only crumb");
    assert!(ui::a11y::focus_order(&single).is_empty());
}
