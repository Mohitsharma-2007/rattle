use super::{attr, nodes, role_attr, with_role};
use crate::combobox::Combobox;
use crate::{Key, Reply, Target};
use ui::a11y::{focus_order, Role};
use ui::element::Element;

fn cities() -> Combobox {
    Combobox::new("city", &[("Bergen", false), ("Berlin", true), ("Lisbon", false), ("Aberdeen", false)])
}

fn view(cities: &Combobox) -> Element {
    cities.view("City", "Any city", "No city found").unwrap()
}

#[test]
fn typing_filters_by_any_part_and_enter_chooses_the_active_match() {
    let mut cities = cities();
    cities.type_text(" BER");
    assert_eq!(cities.matches(), [0, 1, 3], "case and outer spaces are ignored");
    assert_eq!(cities.key(Key::Down), Reply::focus(Target::Trigger));
    assert_eq!(cities.key(Key::Enter), Reply { focus: Some(Target::Trigger), chose: Some(3) }, "Berlin is skipped");
    assert_eq!((cities.text(), cities.is_open()), ("Aberdeen", false));
    assert_eq!(cities.key(Key::Enter), Reply::default(), "closed, Enter is the form's");
    cities.type_text("li");
    assert_eq!(cities.key(Key::Enter).chose, Some(2), "the first match that can be chosen is active");
    assert_eq!(cities.click(1), Reply::default(), "disabled");
    assert_eq!(cities.click(9), Reply::default(), "no such option");
    assert_eq!(cities.chosen(), Some(2));
}

#[test]
fn arrows_open_on_the_choice_and_go_round_the_matches() {
    let mut cities = cities();
    cities.key(Key::Up);
    assert!(cities.is_open());
    assert_eq!(cities.key(Key::Enter).chose, Some(3), "Up opens on the last");
    cities.key(Key::Down);
    assert_eq!(cities.matches().len(), 4, "the chosen label does not filter");
    cities.key(Key::Down);
    assert_eq!(cities.key(Key::Enter).chose, Some(0), "opened on Aberdeen, and round");
    cities.type_text("");
    assert_eq!(cities.key(Key::Enter), Reply::default(), "nothing typed, nothing meant");
    cities.key(Key::Up);
    assert_eq!(cities.key(Key::Enter).chose, Some(3), "from none, Up is the last");
    cities.click_button();
    assert!(cities.is_open());
    assert_eq!(cities.click_button(), Reply::focus(Target::Trigger));
    assert!(!cities.is_open());
}

#[test]
fn escape_and_leaving_put_the_choice_back() {
    let mut cities = cities();
    cities.click(0);
    cities.type_text("lis");
    assert_eq!(cities.key(Key::Escape), Reply::focus(Target::Trigger));
    assert_eq!((cities.text(), cities.chosen(), cities.is_open()), ("Bergen", Some(0), false));
    assert_eq!(cities.key(Key::Escape), Reply::default(), "closed, Escape is the dialog's around it");
    cities.type_text("lis");
    assert_eq!(cities.key(Key::Tab), Reply::default(), "Tab moves on without choosing");
    assert_eq!((cities.text(), cities.chosen(), cities.is_open()), ("Bergen", Some(0), false));
    cities.type_text("");
    cities.key(Key::Escape);
    assert_eq!(cities.chosen(), Some(0), "Escape cancels the emptying");
    cities.type_text(" ");
    cities.leave();
    assert_eq!((cities.text(), cities.chosen()), ("", None), "emptied and left");
}

#[test]
fn keys_of_the_text_stay_with_the_text() {
    let mut cities = cities();
    cities.type_text("b");
    let before = cities.clone();
    for key in [Key::Left, Key::Right, Key::Home, Key::End, Key::Space, Key::Char('e')] {
        assert_eq!(cities.key(key), Reply::default(), "{key:?}");
    }
    assert_eq!(cities, before);
}

#[test]
fn the_tree_has_a_named_box_the_matches_and_what_is_active() {
    let mut cities = cities();
    let closed = view(&cities);
    let combo = with_role(&closed, Role::ComboBox);
    assert_eq!((combo[0].name.as_str(), combo[0].states.expanded), ("City", Some(false)));
    assert!(with_role(&closed, Role::ListBox).is_empty(), "closed, the list is hidden");
    cities.click(3);
    cities.type_text("ber");
    let open = view(&cities);
    assert_eq!(with_role(&open, Role::ComboBox)[0].states.expanded, Some(true));
    assert_eq!(role_attr(&open, Role::ComboBox, "value").as_deref(), Some("ber"));
    assert_eq!(with_role(&open, Role::ListBox)[0].name, "City");
    let options = with_role(&open, Role::Option);
    let named: Vec<_> = options.iter().map(|option| (option.name.as_str(), option.states.selected)).collect();
    assert_eq!(named, [("Bergen", Some(false)), ("Berlin", Some(false)), ("Aberdeen", Some(true))]);
    assert!(options[1].states.disabled);
    assert_eq!(
        role_attr(&open, Role::ComboBox, "aria-activedescendant"),
        attr(&open, &options[0].path, "id"),
        "the active option is announced"
    );
    assert_eq!(focus_order(&open).len(), 1, "one Tab stop");
}

#[test]
fn no_match_is_said_and_closes_the_list() {
    let mut cities = cities();
    let said = |cities: &Combobox| {
        let shown = view(cities);
        let status = with_role(&shown, Role::Status).remove(0);
        nodes(&shown).iter().any(|node| node.name == "No city found" && node.path.starts_with(&status.path))
    };
    cities.type_text("ber");
    assert!(!said(&cities));
    cities.type_text("berx");
    assert!(said(&cities), "in the live region");
    assert_eq!(with_role(&view(&cities), Role::ComboBox)[0].states.expanded, Some(false));
    assert_eq!(role_attr(&view(&cities), Role::ComboBox, "aria-activedescendant"), None);
    assert_eq!(cities.key(Key::Down), Reply::focus(Target::Trigger));
    assert_eq!(cities.key(Key::Enter), Reply::default(), "nothing to choose");
    cities.leave();
    assert!(!said(&cities));
}
