use super::{attr, nodes, with_role};
use crate::pagination::Pagination;
use ui::a11y::Role;

#[test]
fn pages_are_clamped_and_no_pages_has_no_page() {
    let mut pagination = Pagination::new(20, 0);
    assert_eq!(pagination.page(), 1, "below the first page is the first");
    assert_eq!(pagination.set(99), 20, "above the last page is the last");
    assert_eq!(pagination.set(0), 1);
    assert_eq!(pagination.previous(), None, "nothing before the first");
    assert_eq!(pagination.next(), Some(2));
    pagination.set(20);
    assert_eq!(pagination.next(), None, "nothing after the last");
    assert_eq!(pagination.previous(), Some(19));
    let empty = Pagination::new(0, 5);
    assert_eq!((empty.page(), empty.pages()), (0, 0), "no pages, no page");
    assert!(empty.numbers().is_empty());
    let buttons = with_role(&empty.view("Pages").unwrap(), Role::Button);
    assert_eq!(buttons.len(), 2, "only the Previous and Next buttons");
    assert!(buttons.iter().all(|button| button.states.disabled), "nothing to move to");
}

#[test]
fn the_numbers_show_the_ends_and_the_current_page_with_gaps() {
    let numbers = |pages, page| Pagination::new(pages, page).numbers();
    assert_eq!(numbers(5, 3), [Some(1), Some(2), Some(3), Some(4), Some(5)], "short: every page");
    assert_eq!(numbers(20, 1), [Some(1), Some(2), Some(3), Some(4), Some(5), None, Some(20)]);
    assert_eq!(numbers(20, 10), [Some(1), None, Some(8), Some(9), Some(10), Some(11), Some(12), None, Some(20)]);
    assert_eq!(numbers(20, 20), [Some(1), None, Some(16), Some(17), Some(18), Some(19), Some(20)], "tail");
    assert_eq!(numbers(8, 2), [Some(1), Some(2), Some(3), Some(4), Some(5), None, Some(8)]);
    let wide = numbers(usize::MAX, usize::MAX);
    assert_eq!(wide.last(), Some(&Some(usize::MAX)), "the window does not overflow");
    assert_eq!(wide.len(), 7);
}

#[test]
fn the_tree_is_a_named_navigation_with_the_current_page_marked() {
    let view = Pagination::new(20, 2).view("Pages").unwrap();
    let nav = with_role(&view, Role::Navigation);
    assert_eq!(nav.len(), 1);
    assert_eq!(nav[0].name, "Pages");
    let buttons = with_role(&view, Role::Button);
    let names: Vec<&str> = buttons.iter().map(|button| button.name.as_str()).collect();
    assert_eq!(names, ["Previous", "Page 1", "Page 3", "Page 4", "Page 5", "Page 20", "Next"]);
    assert_eq!(attr(&view, &vec![0, 2, 0], "aria-current").as_deref(), Some("page"));
    assert_eq!(attr(&view, &vec![0, 2, 0], "data-state").as_deref(), Some("active"));
    assert!(nodes(&view).iter().all(|node| node.name != "…"), "the gap is not announced");
    assert_eq!(
        ui::a11y::focus_order(&view),
        vec![vec![0, 0, 0], vec![0, 1, 0], vec![0, 3, 0], vec![0, 4, 0], vec![0, 5, 0], vec![0, 6, 0], vec![0, 7, 0]],
    );
}

#[test]
fn previous_and_next_stop_at_the_ends() {
    let first = Pagination::new(3, 1).view("Pages").unwrap();
    let buttons = with_role(&first, Role::Button);
    assert!(buttons[0].states.disabled, "Previous is disabled on the first page");
    assert!(!buttons[buttons.len() - 1].states.disabled);
    assert_eq!(attr(&first, &vec![0, 0, 0], "data-state").as_deref(), Some("disabled"));
    assert_eq!(attr(&first, &vec![0, 4, 0], "data-state").as_deref(), Some("enabled"));
    assert_eq!(ui::a11y::focus_order(&first).len(), 3, "Previous is skipped");
    let last = Pagination::new(3, 3).view("Pages").unwrap();
    let buttons = with_role(&last, Role::Button);
    assert!(!buttons[0].states.disabled);
    assert!(buttons[buttons.len() - 1].states.disabled, "Next is disabled on the last page");
    assert_eq!(attr(&last, &vec![0, 0, 0], "data-state").as_deref(), Some("enabled"));
    assert_eq!(attr(&last, &vec![0, 4, 0], "data-state").as_deref(), Some("disabled"));
    assert_eq!(ui::a11y::focus_order(&last).len(), 3, "Next is skipped");
    let only = Pagination::new(1, 1).view("Pages").unwrap();
    let buttons = with_role(&only, Role::Button);
    assert_eq!(buttons.len(), 2, "one page has no other number");
    assert!(buttons.iter().all(|button| button.states.disabled), "both ends at once");
}
