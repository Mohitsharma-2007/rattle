use super::{attr, node, role_attr, text, with_role};
use crate::context_menu::{ContextMenu, Point, Size};
use crate::{Key, Reply, Target};
use ui::a11y::{focus_order, Role};

const HERE: Point = Point { x: 40, y: 60 };
const FOCUSED: Point = Point { x: 5, y: 7 };

fn menu() -> ContextMenu {
    ContextMenu::new("row", &[("Cut", true), ("Copy", false), ("Paste", false)])
}

#[test]
fn a_right_click_opens_it_at_the_pointer_and_a_click_outside_closes_it() {
    let mut menu = menu();
    assert_eq!(menu.open(HERE), Reply::focus(Target::Item(1)), "the first enabled item");
    assert!(menu.is_open());
    assert_eq!(menu.corner(), HERE);
    menu.key(Key::Down, FOCUSED);
    assert_eq!(menu.active(), Some(2));
    let there = Point { x: 300, y: 10 };
    assert_eq!(menu.open(there).focus, Some(Target::Item(1)), "a second right click starts again");
    assert_eq!(menu.corner(), there, "and moves it");
    menu.click_outside();
    assert!(!menu.is_open());
    assert_eq!(menu.click(1), Reply::default(), "closed: nothing to choose");
}

#[test]
fn the_menu_key_opens_it_and_the_keys_of_a_menu_work_in_it() {
    let read = |name, shift| Key::from_name(name, shift);
    assert_eq!(read("ContextMenu", false), Some(Key::Menu));
    assert_eq!(read("F10", true), Some(Key::Menu), "Shift+F10, for a keyboard without the key");
    assert_eq!(read("F10", false), None);
    let mut menu = menu();
    for key in [Key::Enter, Key::Space, Key::Down, Key::Up] {
        assert_eq!(menu.key(key, FOCUSED), Reply::default(), "{key:?} on the area is not for the menu");
    }
    assert!(!menu.is_open());
    assert_eq!(menu.key(Key::Menu, FOCUSED).focus, Some(Target::Item(1)));
    assert_eq!(menu.corner(), FOCUSED, "beside what has focus");
    assert_eq!(menu.key(Key::Up, HERE).focus, Some(Target::Item(2)), "round, over the disabled item");
    assert_eq!(menu.corner(), FOCUSED, "only the menu key places it");
    assert_eq!(menu.key(Key::Enter, FOCUSED), Reply { focus: Some(Target::Trigger), chose: Some(2) });
    assert!(!menu.is_open());
    menu.key(Key::Menu, FOCUSED);
    assert_eq!(menu.key(Key::Escape, FOCUSED), Reply::focus(Target::Trigger), "focus back to the area");
    assert!(!menu.is_open());
    menu.key(Key::Menu, FOCUSED);
    assert_eq!(menu.click(0), Reply::default(), "a disabled item is not chosen");
    assert_eq!(menu.click(1), Reply { focus: Some(Target::Trigger), chose: Some(1) });
}

#[test]
fn it_stays_inside_the_window() {
    let window = Size { width: 800, height: 600 };
    let size = Size { width: 200, height: 100 };
    let placed = |x, y, size| {
        let mut menu = menu();
        menu.open(Point { x, y });
        menu.fit(size, window);
        let first = menu.corner();
        menu.fit(size, window);
        assert_eq!(menu.corner(), first, "measured again, it does not move");
        (first.x, first.y)
    };
    assert_eq!(placed(40, 60, size), (40, 60), "there is room");
    assert_eq!(placed(600, 500, size), (600, 500), "just enough room");
    assert_eq!(placed(601, 501, size), (401, 401), "on the other side of the pointer");
    assert_eq!(placed(790, 60, size), (590, 60), "each direction on its own");
    assert_eq!(placed(450, 60, Size { width: 500, height: 100 }), (300, 60), "no room on either side: along the edge");
    assert_eq!(placed(450, 590, Size { width: 900, height: 700 }), (0, 0), "larger than the window");
    assert_eq!(placed(-3, -4, size), (0, 0), "asked for outside");
}

#[test]
fn the_area_says_its_keys_and_the_menu_has_a_name_and_a_place() {
    let mut menu = menu();
    let page = |menu: &ContextMenu| {
        node("div", &[], vec![menu.area("Row 1", vec![text("Ada")]).unwrap(), menu.view("Row actions").unwrap()])
    };
    let closed = page(&menu);
    assert!(with_role(&closed, Role::Menu).is_empty(), "closed, it is hidden");
    assert_eq!(focus_order(&closed), [vec![0]], "the keyboard reaches the area");
    let area = with_role(&closed, Role::Group).into_iter().find(|group| group.path == [0]).unwrap();
    assert_eq!(area.name, "Row 1");
    assert_eq!(attr(&closed, &vec![0], "aria-keyshortcuts").as_deref(), Some("ContextMenu Shift+F10"));
    menu.open(HERE);
    let open = page(&menu);
    assert_eq!(with_role(&open, Role::Menu)[0].name, "Row actions");
    assert_eq!(role_attr(&open, Role::Menu, "style").as_deref(), Some("position:fixed;left:40px;top:60px"));
    let items = with_role(&open, Role::MenuItem);
    let names: Vec<&str> = items.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(names, ["Cut", "Copy", "Paste"]);
    assert!(items[0].states.disabled);
    assert_eq!(attr(&open, &items[1].path, "tabindex").as_deref(), Some("0"), "the active item takes Tab");
}

#[test]
fn a_long_press_opens_it_and_its_lift_is_no_click() {
    let mut menu = menu();
    assert_eq!(menu.hold(HERE), Reply::focus(Target::Item(1)));
    assert_eq!(menu.corner(), HERE);
    // Some platforms report the same press as a right click as well.
    menu.open(HERE);
    assert_eq!(menu.click(1), Reply::default(), "the lift, over an item");
    assert!(menu.is_open());
    assert_eq!(menu.click(1).chose, Some(1), "only one click is the lift's");
    menu.hold(HERE);
    menu.click_outside();
    assert!(menu.is_open(), "the lift, beside the menu");
    menu.click_outside();
    assert!(!menu.is_open());
    // On other platforms the lift is no click at all.
    menu.hold(HERE);
    menu.press();
    assert_eq!(menu.click(1).chose, Some(1), "the click of the next press");
    menu.hold(HERE);
    menu.key(Key::Down, HERE);
    assert_eq!(menu.click(2).chose, Some(2), "a click after a key");
}
