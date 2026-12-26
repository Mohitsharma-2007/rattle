use super::{attr, with_role};
use crate::tree_view::{Branch, TreeView};
use crate::{Key, Reply, Target};
use ui::a11y::{focus_order, Role};

/// 0 src (1 bin (2 main), 3 lib), 4 README, 5 tests (6 login).
fn files() -> TreeView {
    let leaf = |name: &str| Branch::new(name, Vec::new());
    TreeView::new(&[
        Branch::new("src", vec![Branch::new("bin", vec![leaf("main")]), leaf("lib")]),
        leaf("README"),
        Branch::new("tests", vec![leaf("login")]),
    ])
}

fn go(item: usize) -> Reply {
    Reply { focus: Some(Target::Item(item)), chose: None }
}

#[test]
fn right_opens_or_goes_in_and_left_closes_or_goes_out() {
    let mut files = files();
    assert_eq!(files.key(Key::Right), Reply::default(), "opens, focus stays");
    assert_eq!(files.visible(), [0, 1, 3, 4, 5]);
    assert_eq!(files.key(Key::Right), go(1));
    files.key(Key::Right);
    assert_eq!(files.key(Key::Right), go(2));
    assert_eq!(files.key(Key::Right), Reply::default(), "nothing inside");
    assert_eq!(files.key(Key::Left), go(1), "out");
    assert_eq!(files.key(Key::Left), Reply::default(), "closes, focus stays");
    assert!(!files.is_open(1));
    assert_eq!(files.key(Key::Left), go(0));
    files.key(Key::Left);
    assert_eq!(files.visible(), [0, 4, 5]);
    assert_eq!(files.key(Key::Left), Reply::default(), "at the top");
}

#[test]
fn up_and_down_move_through_what_is_visible() {
    let mut files = files();
    assert_eq!(files.key(Key::Up), go(0), "no way round");
    assert_eq!(files.key(Key::Down), go(4), "over what is closed");
    assert_eq!(files.key(Key::End), go(5));
    assert_eq!(files.key(Key::Down), go(5));
    files.key(Key::Right);
    assert_eq!(files.key(Key::End), go(6));
    assert_eq!(files.key(Key::Home), go(0));
    assert_eq!(files.key(Key::Tab), Reply::default(), "Tab leaves");
    let mut empty = TreeView::new(&[]);
    assert_eq!(empty.key(Key::Down), Reply::default());
    assert_eq!(empty.click(0), Reply::default());
}

#[test]
fn a_letter_finds_a_visible_name() {
    let mut files = files();
    assert_eq!(files.key(Key::Char('r')), go(4));
    assert_eq!(files.key(Key::Char('l')), Reply::default(), "login and lib are not visible");
    files.toggle(0);
    files.toggle(5);
    assert_eq!(files.key(Key::Char('L')), go(6), "the next one from README");
    assert_eq!(files.key(Key::Char('l')), go(3), "and round");
}

#[test]
fn choosing_and_closing_keep_focus_where_it_can_be_seen() {
    let mut files = files();
    files.toggle(0);
    files.toggle(1);
    assert_eq!(files.click(2), Reply { focus: Some(Target::Item(2)), chose: Some(2) });
    assert_eq!(files.toggle(0), go(0), "focus was two levels inside");
    assert_eq!(files.chosen(), Some(2), "still chosen");
    assert_eq!(files.toggle(0), Reply::default());
    assert_eq!(files.visible(), [0, 1, 2, 3, 4, 5], "what was open inside is again");
    assert_eq!(files.toggle(5), Reply::default());
    files.key(Key::End);
    assert_eq!(files.toggle(0), Reply::default(), "focus was elsewhere");
    assert_eq!(files.key(Key::Enter).chose, Some(6));
    assert_eq!(files.toggle(4), Reply::default(), "a leaf");
}

#[test]
fn the_tree_says_level_place_and_what_is_open() {
    let mut files = files();
    files.toggle(0);
    files.click(3);
    let shown = files.view("Files").unwrap();
    let role = |name: &str| with_role(&shown, Role::Other(name.to_string()));
    assert_eq!(role("tree")[0].name, "Files");
    let items = role("treeitem");
    let names: Vec<_> = items.iter().map(|item| (item.name.as_str(), item.states.expanded)).collect();
    assert_eq!(
        names,
        [("src", Some(true)), ("bin", Some(false)), ("lib", None), ("README", None), ("tests", Some(false))]
    );
    let place = |at: usize| {
        ["aria-level", "aria-posinset", "aria-setsize"].map(|name| attr(&shown, &items[at].path, name).unwrap())
    };
    assert_eq!(place(2), ["2", "2", "2"]);
    assert_eq!(place(3), ["1", "2", "3"]);
    let chosen: Vec<_> = items.iter().map(|item| item.states.selected == Some(true)).collect();
    assert_eq!(chosen, [false, false, true, false, false]);
    assert_eq!(focus_order(&shown), [items[2].path.clone()], "one Tab stop");
}
