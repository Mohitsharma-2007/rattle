use super::{node, text, with_role};
use crate::sidebar::Sidebar;
use crate::{Key, Reply, Target};
use ui::a11y::{focus_order, Role};
use ui::element::Element;

const WIDE: u32 = 1200;
const NARROW: u32 = 400;

fn page(sidebar: &Sidebar) -> Element {
    let link = node("a", &[("href", "/")], vec![text("Home")]);
    node("div", &[], vec![sidebar.trigger("Show navigation").unwrap(), sidebar.panel("Main", vec![link]).unwrap()])
}

#[test]
fn it_folds_away_when_the_window_gets_narrow() {
    let mut sidebar = Sidebar::new("side", 800, WIDE);
    assert!(sidebar.is_open() && !sidebar.is_over());
    assert_eq!(sidebar.resize(800, true), Reply::default(), "just wide enough");
    assert_eq!(sidebar.resize(799, true), Reply::focus(Target::Trigger), "focus was inside");
    assert!(!sidebar.is_open());
    sidebar.toggle();
    assert_eq!(sidebar.resize(NARROW, true), Reply::default(), "narrow already, so it stays open");
    assert!(sidebar.is_over());
    sidebar.resize(WIDE, false);
    assert!(sidebar.is_open() && !sidebar.is_over());
    assert_eq!(sidebar.resize(NARROW, false), Reply::default(), "focus was elsewhere and stays there");
    assert!(!sidebar.is_open(), "folded again");
    assert!(!Sidebar::new("side", 800, NARROW).is_open());
}

#[test]
fn over_the_page_escape_and_leaving_close_it() {
    let mut sidebar = Sidebar::new("side", 800, NARROW);
    assert_eq!(sidebar.key(Key::Escape), Reply::default(), "folded away already");
    sidebar.toggle();
    assert_eq!(sidebar.key(Key::Tab), Reply::default());
    assert_eq!(sidebar.key(Key::Escape), Reply::focus(Target::Trigger));
    assert!(!sidebar.is_open());
    sidebar.toggle();
    sidebar.leave();
    assert!(!sidebar.is_open());
}

#[test]
fn beside_the_page_only_the_button_folds_it() {
    let mut sidebar = Sidebar::new("side", 800, WIDE);
    assert_eq!(sidebar.key(Key::Escape), Reply::default());
    sidebar.leave();
    assert!(sidebar.is_open());
    sidebar.toggle();
    assert!(!sidebar.is_open());
    sidebar.resize(NARROW, false);
    sidebar.resize(WIDE, false);
    assert!(!sidebar.is_open(), "as the user left it");
}

#[test]
fn the_button_leads_into_a_named_landmark() {
    let mut sidebar = Sidebar::new("side", 800, NARROW);
    let folded = page(&sidebar);
    assert!(with_role(&folded, Role::Navigation).is_empty(), "folded away, it is hidden");
    let button = &with_role(&folded, Role::Button)[0];
    assert_eq!((button.name.as_str(), button.states.expanded), ("Show navigation", Some(false)));
    assert_eq!(focus_order(&folded), [vec![0]]);
    sidebar.toggle();
    let open = page(&sidebar);
    assert_eq!(with_role(&open, Role::Navigation)[0].name, "Main");
    assert_eq!(with_role(&open, Role::Button)[0].states.expanded, Some(true));
    assert_eq!(focus_order(&open), [vec![0], vec![1, 0]], "Tab goes from the button into it");
}
