use super::{nodes, role_attr, with_role};
use crate::number_field::NumberField;
use crate::Key;
use ui::a11y::{focus_order, Role};

/// 1, 6, 11, 16 and the upper limit, 18.
fn guests() -> NumberField {
    NumberField::new("guests", Some(1), Some(18), 5)
}

#[test]
fn arrows_and_buttons_step_within_the_limits() {
    let mut field = guests();
    field.set(1);
    assert!(field.key(Key::Up));
    assert_eq!(field.value(), Some(6));
    field.increase();
    field.increase();
    field.increase();
    assert_eq!(field.value(), Some(18), "past the last step, the limit");
    field.decrease();
    assert_eq!(field.value(), Some(16), "and back onto the steps");
    field.key(Key::PageDown);
    assert_eq!(field.value(), Some(1));
    field.key(Key::Down);
    assert_eq!(field.value(), Some(1));
    field.key(Key::PageUp);
    assert_eq!(field.value(), Some(18));
    field.type_text("8");
    field.key(Key::Up);
    assert_eq!(field.value(), Some(11), "a number between two steps goes to the next");
    field.set(99);
    assert_eq!(field.value(), Some(18), "set keeps to the limits too");
    let mut fixed = guests().disabled(true);
    fixed.set(6);
    assert!(!fixed.key(Key::Up));
    fixed.increase();
    assert_eq!(fixed.value(), Some(6), "disabled");
}

#[test]
fn an_empty_field_starts_at_the_number_nearest_zero() {
    let mut field = guests();
    assert_eq!(field.value(), None);
    field.key(Key::Up);
    assert_eq!(field.value(), Some(1));
    let mut open = NumberField::new("offset", None, None, 0);
    open.key(Key::Down);
    assert_eq!(open.value(), Some(0));
    open.key(Key::Down);
    assert_eq!(open.value(), Some(-1), "no lower limit, and a step of at least 1");
}

#[test]
fn half_typed_text_is_left_alone_until_the_box_is_left() {
    let mut field = NumberField::new("offset", Some(-20), Some(20), 1);
    field.type_text("-");
    assert!(field.key(Key::Up));
    assert_eq!((field.text(), field.value(), field.is_invalid()), ("-", None, false), "still being typed");
    field.leave();
    assert_eq!((field.text(), field.is_invalid()), ("-", true), "kept, for the user to repair");
    field.type_text("-3");
    assert_eq!((field.value(), field.is_invalid()), (Some(-3), false));
    field.type_text("300");
    assert_eq!((field.text(), field.value()), ("300", None), "outside the limits");
    assert!(!field.key(Key::Enter), "the form gets Enter too");
    assert_eq!((field.text(), field.value()), ("20", Some(20)));
    field.type_text("99999999999999999999");
    field.leave();
    assert_eq!(field.value(), Some(20), "however long");
    field.type_text(" ");
    field.leave();
    assert!(!field.is_invalid(), "empty is no mistake");
    assert!(!field.key(Key::Left) && !field.key(Key::Home) && !field.key(Key::Char('1')), "the text's own keys");
}

#[test]
fn the_largest_numbers_do_not_overflow() {
    let mut field = NumberField::new("n", None, None, i64::MAX);
    field.set(i64::MAX);
    field.key(Key::PageUp);
    assert_eq!(field.value(), Some(i64::MAX));
    field.type_text(&i128::MIN.to_string());
    field.key(Key::PageDown);
    assert_eq!(field.value(), Some(i64::MIN));
}

#[test]
fn the_tree_has_a_named_spin_button_and_two_buttons() {
    let mut field = guests();
    field.set(18);
    let shown = field.view("Guests", "Fewer guests", "More guests").unwrap();
    let spin = with_role(&shown, Role::SpinButton);
    assert_eq!((spin[0].name.as_str(), spin[0].states.invalid), ("Guests", false));
    let of = |name: &str| role_attr(&shown, Role::SpinButton, name);
    assert_eq!(of("aria-valuemin").as_deref(), Some("1"));
    assert_eq!(of("aria-valuemax").as_deref(), Some("18"));
    assert_eq!(of("aria-valuenow").as_deref(), Some("18"));
    assert_eq!(of("inputmode").as_deref(), Some("numeric"));
    let buttons: Vec<_> =
        with_role(&shown, Role::Button).into_iter().map(|button| (button.name, button.states.disabled)).collect();
    assert_eq!(buttons, [("Fewer guests".to_string(), false), ("More guests".to_string(), true)], "18 is the limit");
    assert_eq!(focus_order(&shown).len(), 1, "one Tab stop");
    let mut open = NumberField::new("offset", None, None, 1);
    open.type_text("x");
    open.leave();
    let shown = open.view("Offset", "Less", "More").unwrap();
    assert!(with_role(&shown, Role::SpinButton)[0].states.invalid);
    for name in ["aria-valuemin", "aria-valuemax", "aria-valuenow", "inputmode"] {
        assert_eq!(role_attr(&shown, Role::SpinButton, name), None, "{name}");
    }
    let fixed = open.disabled(true).view("Offset", "Less", "More").unwrap();
    assert!(nodes(&fixed).iter().filter(|node| node.role.is_control()).all(|node| node.states.disabled));
}
