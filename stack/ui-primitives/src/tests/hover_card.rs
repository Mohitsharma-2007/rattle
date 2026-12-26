use super::{attr, node, text, with_role};
use crate::hover_card::HoverCard;
use crate::{Key, Reply, Target};
use ui::a11y::{focus_order, Role};
use ui::element::Element;

/// Opens after 500 ms, closes after 300 ms.
fn card() -> HoverCard {
    HoverCard::with_delays("ada", 500, 300)
}

/// A page: the link at [0], then the card with a link in it at [1].
fn page(card: &HoverCard) -> Element {
    let body = vec![text("Wrote the first program."), node("a", &[("href", "/ada/notes")], vec![text("Notes")])];
    node("div", &[], vec![card.trigger("Ada", "/ada").unwrap(), card.card(body).unwrap()])
}

#[test]
fn the_pointer_opens_it_after_a_rest_and_focus_at_once() {
    let mut card = card();
    card.hover_trigger(true);
    assert_eq!(card.wait(), Some(500));
    assert!(!card.tick(499) && !card.is_open());
    card.hover_trigger(true);
    assert_eq!(card.wait(), Some(1), "a second report of the same pointer does not start again");
    card.hover_trigger(false);
    assert_eq!(card.wait(), None, "gone before it opened");
    assert!(!card.tick(1000) && !card.is_open(), "a pointer that passes opens nothing");
    card.hover_trigger(true);
    assert!(card.tick(500), "it says that it opened");
    assert!(card.is_open());
    let mut focused = self::card();
    focused.focus_trigger(true);
    assert!(focused.is_open(), "the keyboard does not wait");
    let mut both = self::card();
    both.hover_trigger(true);
    both.focus_trigger(true);
    assert!(both.is_open(), "focus opens it while the pointer still waits");
}

#[test]
fn it_stays_open_while_the_pointer_or_focus_is_on_it() {
    let mut card = card();
    card.hover_trigger(true);
    card.tick(500);
    card.hover_trigger(false);
    assert!(card.is_open(), "the pointer is on its way to the card");
    assert!(!card.tick(299));
    card.hover_card(true);
    assert_eq!(card.wait(), None);
    assert!(!card.tick(10_000) && card.is_open(), "the pointer is on the card");
    card.focus_card(true);
    card.hover_card(false);
    assert!(!card.tick(10_000) && card.is_open(), "focus is in the card");
    card.focus_card(false);
    card.focus_trigger(true);
    assert!(!card.tick(10_000) && card.is_open(), "Shift+Tab went back to the link");
    card.focus_trigger(false);
    assert_eq!(card.wait(), Some(300));
    assert!(card.tick(300), "it says that it closed");
    assert!(!card.is_open());
    card.hover_card(true);
    card.hover_trigger(true);
    card.hover_trigger(false);
    assert_eq!(card.wait(), None, "a late report about the hidden card holds nothing open");
}

#[test]
fn escape_closes_it_until_the_link_is_entered_again() {
    let mut card = card();
    assert_eq!(card.key(Key::Escape), Reply::default(), "closed: nothing to do");
    card.focus_trigger(true);
    assert_eq!(card.key(Key::Enter), Reply::default(), "Enter follows the link");
    assert!(card.is_open());
    assert_eq!(card.key(Key::Escape), Reply::default(), "focus is on the link already");
    assert!(!card.is_open());
    card.hover_trigger(true);
    assert!(!card.tick(10_000), "still closed while the link keeps focus");
    card.hover_trigger(false);
    card.focus_trigger(false);
    card.focus_trigger(true);
    assert!(card.is_open(), "entered again");
    card.focus_trigger(false);
    card.focus_card(true);
    assert_eq!(card.key(Key::Escape), Reply::focus(Target::Trigger), "focus was in the card, which is gone");
    card.focus_card(false);
    card.focus_trigger(true);
    assert!(!card.is_open(), "focus that Escape sent back does not open it");
    let mut pointed = self::card();
    pointed.hover_trigger(true);
    pointed.tick(500);
    pointed.hover_trigger(false);
    pointed.hover_card(true);
    assert_eq!(pointed.key(Key::Escape), Reply::default());
    pointed.hover_trigger(true);
    assert!(pointed.tick(500), "closed under the pointer: the link opens it again");
}

#[test]
fn the_link_leads_to_a_named_group_that_tab_reaches() {
    let mut card = card();
    let closed = page(&card);
    assert!(with_role(&closed, Role::Group).iter().all(|group| group.path.is_empty()), "closed, it is hidden");
    assert_eq!(attr(&closed, &vec![0], "aria-details"), None);
    assert_eq!(focus_order(&closed), [vec![0]]);
    card.focus_trigger(true);
    let open = page(&card);
    let group = with_role(&open, Role::Group).into_iter().find(|group| group.path == [1]).unwrap();
    assert_eq!(group.name, "Ada", "named by its link");
    assert_eq!(attr(&open, &vec![0], "aria-details").as_deref(), Some("ada"));
    assert_eq!(attr(&open, &vec![1], "id").as_deref(), Some("ada"));
    assert_eq!(focus_order(&open), [vec![0], vec![1, 1]], "Tab goes from the link into the card");
    assert_eq!(with_role(&open, Role::Link)[0].name, "Ada");
}
