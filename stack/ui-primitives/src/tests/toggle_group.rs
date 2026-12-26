use super::{attr, with_role};
use crate::toggle_group::ToggleGroup;
use crate::{Key, Reply, Target};
use ui::a11y::{focus_order, Role};

const ALIGN: [(&str, bool); 4] = [("Left", false), ("Centre", true), ("Right", false), ("Justify", false)];

fn on(group: &ToggleGroup) -> Vec<usize> {
    (0..ALIGN.len()).filter(|&at| group.is_on(at)).collect()
}

#[test]
fn one_lets_go_of_the_others_and_many_do_not() {
    let mut one = ToggleGroup::one("Align", &ALIGN);
    one.press(0);
    assert_eq!(one.press(2), Reply { focus: Some(Target::Item(2)), chose: Some(2) });
    assert_eq!(on(&one), [2]);
    one.press(2);
    assert!(on(&one).is_empty(), "pressed again, it lets go");
    let mut many = ToggleGroup::many("Style", &ALIGN);
    many.press(0);
    many.press(2);
    assert_eq!(on(&many), [0, 2]);
    assert_eq!(many.press(1), Reply::default(), "disabled");
    assert_eq!(many.press(9), Reply::default(), "no such button");
    assert!(!many.is_on(9));
}

#[test]
fn arrows_move_without_pressing() {
    let mut group = ToggleGroup::one("Align", &ALIGN);
    assert_eq!(group.key(Key::Right), Reply::focus(Target::Item(2)), "Centre is skipped");
    assert_eq!(group.key(Key::End), Reply::focus(Target::Item(3)));
    assert_eq!(group.key(Key::Right), Reply::focus(Target::Item(0)), "round");
    assert_eq!(group.key(Key::Down), Reply::default());
    assert!(on(&group).is_empty());
    group.key(Key::Left);
    assert_eq!(group.key(Key::Space).chose, Some(3));
    assert_eq!(on(&group), [3]);
}

#[test]
fn it_is_a_named_group_with_one_tab_stop() {
    let mut group = ToggleGroup::one("Align", &ALIGN);
    group.press(2);
    let shown = group.view().unwrap();
    assert_eq!(with_role(&shown, Role::Group)[0].name, "Align");
    let buttons = with_role(&shown, Role::Button);
    let pressed: Vec<_> =
        buttons.iter().map(|button| attr(&shown, &button.path, "aria-pressed").unwrap() == "true").collect();
    assert_eq!(pressed, [false, false, true, false]);
    assert!(buttons[1].states.disabled);
    assert_eq!(focus_order(&shown), [buttons[2].path.clone()]);
    let none = ToggleGroup::one("Align", &[("Left", true)]).view().unwrap();
    assert!(focus_order(&none).is_empty(), "all disabled");
}
