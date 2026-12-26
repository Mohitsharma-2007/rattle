use super::{attr, text, with_role};
use crate::virtual_list::VirtualList;
use crate::{Key, Reply, Target};
use ui::a11y::{focus_order, Role};
use ui::element::Element;

/// 100,000 rows guessed at 20 pixels, 200 pixels of them visible.
fn log_lines() -> VirtualList {
    let mut list = VirtualList::new(100_000, 20);
    list.set_view(200);
    list
}

fn view(list: &VirtualList) -> Element {
    list.view("Log", |row| text(&format!("Line {row}"))).unwrap()
}

fn elements(element: &Element) -> usize {
    match element {
        Element::Node(node) => 1 + node.children().iter().map(elements).sum::<usize>(),
        Element::Text(_) => 1,
    }
}

fn go(row: usize) -> Reply {
    Reply { focus: Some(Target::Item(row)), chose: None }
}

#[test]
fn a_hundred_thousand_rows_build_fewer_than_a_hundred_elements() {
    let mut list = log_lines();
    assert_eq!(list.built(), (0..15).collect::<Vec<_>>());
    for top in [0, 7, 1_000_000, 1_999_800, 9_000_000] {
        list.scroll(top);
        assert!(elements(&view(&list)) < 100, "at {top}");
    }
    assert_eq!(list.top(), 1_999_800, "not past the end");
    assert_eq!(list.built().last(), Some(&99_999));
    list.scroll(1_000_010);
    let expected: Vec<usize> = [0].into_iter().chain(49_995..50_016).collect();
    assert_eq!(list.built(), expected, "half of row 50,000 shows, and row 0 has the Tab stop");
}

#[test]
fn the_list_is_as_tall_as_all_rows_and_rows_lie_at_their_place() {
    let mut list = log_lines();
    list.measured(1, 50);
    let shown = view(&list);
    let list_at = with_role(&shown, Role::ListBox).remove(0);
    assert_eq!(list_at.name, "Log");
    assert_eq!(attr(&shown, &list_at.path, "style").as_deref(), Some("position:relative;height:2000030px"));
    let rows = with_role(&shown, Role::Option);
    let said = |name: &str| attr(&shown, &rows[2].path, name).unwrap();
    assert_eq!(rows[2].name, "Line 2");
    assert_eq!(said("style"), "position:absolute;top:70px;left:0;right:0");
    assert_eq!((said("aria-posinset").as_str(), said("aria-setsize").as_str()), ("3", "100000"));
}

#[test]
fn what_the_user_looks_at_stays_when_heights_change() {
    let mut list = log_lines();
    list.scroll(1_000_000);
    assert!(list.measured(3, 120), "far above");
    assert_eq!(list.top(), 1_000_100);
    assert!(!list.measured(3, 120), "no news");
    assert!(list.measured(50_001, 5), "below the first row that shows");
    assert_eq!(list.top(), 1_000_100);
    list.scroll(0);
    list.key(Key::Down);
    list.key(Key::Down);
    list.measured(0, 60);
    assert_eq!(list.top(), 40, "the focused row stays where it was, not the first one");
    list.measured(2, 70);
    assert_eq!(list.top(), 40, "itself it may grow downwards");
    assert!(!list.measured(100_000, 5), "no such row");
}

#[test]
fn the_focused_row_stays_built_when_scrolled_away() {
    let mut list = log_lines();
    list.key(Key::PageDown);
    list.scroll(1_000_000);
    assert_eq!(list.built()[..2], [10, 49_995]);
    let shown = view(&list);
    let first = with_role(&shown, Role::Option).remove(0);
    assert_eq!((first.name.as_str(), focus_order(&shown)), ("Line 10", vec![first.path.clone()]));
    let Element::Node(root) = &shown else { panic!("a list") };
    let Element::Node(row) = &root.children()[0] else { panic!("a row") };
    assert_eq!(row.key_of(), Some("10"), "it stays the same element");
    assert_eq!(list.key(Key::Down), go(11));
    assert_eq!(list.top(), 220, "and a key goes on from it");
    list.key(Key::End);
    list.scroll(0);
    assert_eq!(list.built()[14..], [14, 99_999]);
}

#[test]
fn keys_move_and_scroll_as_little_as_needed() {
    let mut list = log_lines();
    assert_eq!(list.key(Key::Up), go(0));
    for _ in 0..9 {
        list.key(Key::Down);
    }
    assert_eq!(list.top(), 0, "row 9 shows");
    assert_eq!(list.key(Key::Down), go(10));
    assert_eq!(list.top(), 20);
    assert_eq!(list.key(Key::PageDown), go(20));
    assert_eq!(list.key(Key::PageUp), go(10));
    assert_eq!(list.top(), 200);
    assert_eq!(list.key(Key::End), go(99_999));
    assert_eq!(list.key(Key::Down), go(99_999));
    assert_eq!(list.top(), 1_999_800);
    assert_eq!(list.key(Key::Home), go(0));
    list.measured(1, 900);
    list.key(Key::Down);
    assert_eq!(list.top(), 20, "the start of a row higher than what shows");
    assert_eq!(list.key(Key::PageDown), go(2), "never stuck on it");
    assert_eq!(list.key(Key::PageUp), go(1));
    assert_eq!(list.key(Key::Tab), Reply::default());
}

#[test]
fn a_row_is_chosen_and_the_list_may_grow_and_shrink() {
    let mut list = log_lines();
    list.key(Key::Down);
    assert_eq!(list.key(Key::Enter).chose, Some(1));
    assert_eq!(list.click(4), Reply { focus: Some(Target::Item(4)), chose: Some(4) });
    let selected: Vec<_> = with_role(&view(&list), Role::Option)
        .into_iter()
        .filter(|row| row.states.selected == Some(true))
        .map(|row| row.name)
        .collect();
    assert_eq!(selected, ["Line 4"]);
    list.measured(0, 30);
    list.set_len(100_001);
    assert_eq!((list.height(), list.chosen()), (2_000_030, Some(4)));
    list.scroll(1_000);
    list.set_len(3);
    assert_eq!((list.height(), list.top(), list.chosen()), (70, 0, None));
    assert_eq!(list.key(Key::Enter).chose, Some(2), "focus is on the last row left");
    list.set_len(0);
    assert_eq!((list.built(), list.key(Key::Down), list.click(0)), (vec![], Reply::default(), Reply::default()));
    assert!(list.is_empty());
}
