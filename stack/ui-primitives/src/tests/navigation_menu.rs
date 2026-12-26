use super::{attr, with_role};
use crate::navigation_menu::{Entry, Link, NavigationMenu};
use crate::{Key, Reply, Target};
use ui::a11y::{focus_order, Role};

fn site() -> NavigationMenu {
    NavigationMenu::new(
        "site",
        vec![
            Entry::Link(Link::new("Home", "/")),
            Entry::Panel("Learn".to_string(), vec![Link::new("Guide", "/guide"), Link::new("Book", "/book")]),
            Entry::Panel("About".to_string(), vec![Link::new("Team", "/team")]),
        ],
    )
}

#[test]
fn one_panel_is_open_at_a_time() {
    let mut site = site();
    site.toggle(1);
    assert_eq!(site.open(), Some(1));
    site.toggle(2);
    assert_eq!(site.open(), Some(2), "in place of the other");
    site.toggle(2);
    assert_eq!(site.open(), None);
    site.toggle(0);
    assert_eq!(site.open(), None, "a link has no panel");
    site.toggle(1);
    site.leave();
    assert_eq!(site.open(), None);
}

#[test]
fn escape_closes_the_panel_and_goes_back_to_its_button() {
    let mut site = site();
    assert_eq!(site.key(Key::Escape), Reply::default(), "nothing is open");
    site.toggle(2);
    assert_eq!(site.key(Key::Tab), Reply::default(), "Tab goes through the links");
    assert_eq!(site.open(), Some(2));
    assert_eq!(site.key(Key::Escape), Reply::focus(Target::Item(2)));
    assert_eq!(site.open(), None);
}

#[test]
fn it_is_a_named_landmark_of_links_that_says_where_the_user_is() {
    let mut site = site();
    let closed = site.view("Site", "/book").unwrap();
    assert_eq!(with_role(&closed, Role::Navigation)[0].name, "Site");
    let names = |role: Role, shown: &_| with_role(shown, role).into_iter().map(|node| node.name).collect::<Vec<_>>();
    assert_eq!(names(Role::Link, &closed), ["Home"], "closed panels are hidden");
    assert_eq!(names(Role::Button, &closed), ["Learn", "About"]);
    assert_eq!(focus_order(&closed).len(), 3);
    let buttons = with_role(&closed, Role::Button);
    assert_eq!(attr(&closed, &buttons[0].path, "aria-current").as_deref(), Some("true"), "the page is behind Learn");
    assert_eq!(attr(&closed, &buttons[1].path, "aria-current"), None);
    site.toggle(1);
    let open = site.view("Site", "/book").unwrap();
    assert_eq!(names(Role::Link, &open), ["Home", "Guide", "Book"]);
    assert_eq!(with_role(&open, Role::Button)[0].states.expanded, Some(true));
    assert_eq!(with_role(&open, Role::Button)[1].states.expanded, Some(false));
    let current: Vec<_> =
        with_role(&open, Role::Link).iter().map(|link| attr(&open, &link.path, "aria-current")).collect();
    assert_eq!(current, [None, None, Some("page".to_string())]);
}
