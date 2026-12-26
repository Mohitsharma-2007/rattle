use super::calendar::{date, with_words};
use super::with_role;
use crate::calendar::Calendar;
use crate::date_picker::DatePicker;
use crate::{Key, Reply, Target};
use ui::a11y::{focus_order, Role};
use ui::element::Element;

fn arrival() -> DatePicker {
    DatePicker::new("arrival", Calendar::new("arrival-days", date(2028, 2, 28), "de").without(&[date(2028, 3, 1)]))
}

fn view(picker: &DatePicker) -> Element {
    with_words(|words| picker.view("Arrival", "Any day", date(2028, 2, 3), words)).unwrap()
}

const DAY: Option<Target> = Some(Target::Item(0));

#[test]
fn a_day_is_chosen_with_keys_alone() {
    let mut picker = arrival();
    assert_eq!(picker.key(Some(Target::Trigger), Key::Down), Reply::focus(Target::Item(27)), "focus on the start");
    assert_eq!(picker.key(DAY, Key::Right), Reply::focus(Target::Item(28)));
    assert_eq!(picker.key(DAY, Key::Right), Reply::focus(Target::Item(0)), "into March");
    assert_eq!(picker.key(DAY, Key::Enter), Reply::default(), "disabled");
    assert!(picker.is_open());
    picker.key(DAY, Key::Left);
    assert_eq!(picker.key(DAY, Key::Enter), Reply { focus: Some(Target::Trigger), chose: Some(28) });
    assert_eq!((picker.chosen(), picker.is_open()), (Some(date(2028, 2, 29)), false));
    assert_eq!(picker.key(DAY, Key::Left), Reply::default(), "closed");
}

#[test]
fn escape_closes_from_anywhere_and_keeps_the_choice() {
    let mut picker = arrival();
    picker.toggle();
    picker.click(9);
    assert_eq!(picker.key(Some(Target::Trigger), Key::Escape), Reply::default(), "closed, it is the dialog's around it");
    picker.toggle();
    picker.calendar().turn(5);
    assert_eq!(picker.key(None, Key::Enter), Reply::default(), "a button's own key chooses no day");
    assert_eq!(picker.key(None, Key::Escape), Reply::focus(Target::Trigger));
    assert_eq!((picker.chosen(), picker.is_open()), (Some(date(2028, 2, 10)), false));
    assert_eq!(picker.toggle(), Reply::focus(Target::Item(9)));
    assert_eq!(picker.calendar().focused(), date(2028, 2, 10), "it opens on the choice again");
    picker.click_outside();
    assert!(!picker.is_open());
}

#[test]
fn the_button_says_the_day_and_the_calendar_is_a_named_dialog() {
    let mut picker = arrival();
    let closed = view(&picker);
    let button = with_role(&closed, Role::Button);
    assert_eq!((button[0].name.as_str(), button[0].states.expanded), ("Arrival Any day", Some(false)));
    assert!(with_role(&closed, Role::Dialog).is_empty(), "closed, it is hidden");
    assert_eq!(focus_order(&closed).len(), 1);
    picker.toggle();
    picker.click(28);
    picker.toggle();
    let open = view(&picker);
    assert_eq!(with_role(&open, Role::Button)[0].name, "Arrival 29/2/2028");
    assert_eq!(with_role(&open, Role::Button)[0].states.expanded, Some(true));
    assert_eq!(with_role(&open, Role::Dialog)[0].name, "Arrival");
}
