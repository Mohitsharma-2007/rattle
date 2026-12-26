use super::with_role;
use crate::toggle_group::ToggleGroup;
use crate::toolbar::{Tool, Toolbar};
use crate::{Key, Reply, Target};
use ui::a11y::{focus_order, Role};

/// Undo (disabled), Copy, then Bold and Italic, then Print.
fn toolbar() -> Toolbar {
    Toolbar::new(vec![
        Tool::button("Undo", true),
        Tool::button("Copy", false),
        Tool::Group(ToggleGroup::many("Style", &[("Bold", false), ("Italic", false)])),
        Tool::button("Print", false),
    ])
}

fn style(toolbar: &Toolbar) -> [bool; 2] {
    let Tool::Group(group) = &toolbar.tools()[2] else { panic!("no group") };
    [group.is_on(0), group.is_on(1)]
}

#[test]
fn arrows_go_through_the_buttons_and_the_groups() {
    let mut toolbar = toolbar();
    let mut seen = Vec::new();
    for _ in 0..4 {
        seen.push(toolbar.key(Key::Right).focus.unwrap());
    }
    assert_eq!(seen, [2, 3, 4, 1].map(Target::Item), "from Copy into the group, out of it and round");
    assert_eq!(toolbar.key(Key::Left), Reply::focus(Target::Item(4)));
    assert_eq!(toolbar.key(Key::Home), Reply::focus(Target::Item(1)), "Undo is disabled");
    assert_eq!(toolbar.key(Key::Tab), Reply::default(), "Tab leaves");
    assert_eq!(style(&toolbar), [false, false], "moving presses nothing");
}

#[test]
fn pressing_changes_a_toggle_and_tells_the_app() {
    let mut toolbar = toolbar();
    assert_eq!(toolbar.key(Key::Enter), Reply { focus: Some(Target::Item(1)), chose: Some(1) }, "Copy");
    assert_eq!(style(&toolbar), [false, false]);
    assert_eq!(toolbar.press(3).chose, Some(3));
    assert_eq!(style(&toolbar), [false, true], "Italic");
    toolbar.key(Key::Left);
    toolbar.key(Key::Space);
    assert_eq!(style(&toolbar), [true, true]);
    assert_eq!(toolbar.press(0), Reply::default(), "disabled");
    assert_eq!(toolbar.press(5), Reply::default(), "no such button");
    let two = |label| Tool::Group(ToggleGroup::one(label, &[("First", false), ("Second", false)]));
    let mut groups = Toolbar::new(vec![two("A"), two("B")]);
    groups.press(3);
    let Tool::Group(second) = &groups.tools()[1] else { panic!("no group") };
    assert!(second.is_on(1) && !second.is_on(0), "counted past the first group");
}

#[test]
fn it_is_one_tab_stop_at_the_button_used_last() {
    let mut toolbar = toolbar();
    let stop = |toolbar: &Toolbar| {
        let shown = toolbar.view("Text").unwrap();
        let stops = focus_order(&shown);
        assert_eq!(stops.len(), 1);
        with_role(&shown, Role::Button).into_iter().find(|button| button.path == stops[0]).unwrap().name
    };
    assert_eq!(stop(&toolbar), "Copy");
    toolbar.key(Key::Right);
    assert_eq!(stop(&toolbar), "Bold");
    toolbar.press(4);
    assert_eq!(stop(&toolbar), "Print");
    let shown = toolbar.view("Text").unwrap();
    assert_eq!(with_role(&shown, Role::Other("toolbar".to_string()))[0].name, "Text");
    assert_eq!(with_role(&shown, Role::Group)[0].name, "Style");
    assert!(with_role(&shown, Role::Button)[0].states.disabled);
}
