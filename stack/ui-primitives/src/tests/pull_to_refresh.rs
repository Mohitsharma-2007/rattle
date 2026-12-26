use super::{attr, node, text, with_role};
use crate::pull_to_refresh::{PullToRefresh, ENOUGH, FARTHEST};
use ui::a11y::{focus_order, Role};
use ui::element::Element;

fn view(list: &PullToRefresh) -> Element {
    list.view("Mail", "Refresh", "Loading mail", vec![node("p", &[], vec![text("one")])]).unwrap()
}

#[test]
fn a_long_enough_pull_loads_again_and_a_short_one_springs_back() {
    let mut list = PullToRefresh::new("mail");
    list.press(100);
    list.drag(100 + 2 * ENOUGH - 2);
    assert_eq!(list.pulled(), ENOUGH - 1, "half as far as the finger");
    assert!(!list.is_ready());
    assert!(!list.release());
    assert_eq!((list.pulled(), list.is_refreshing()), (0, false), "it springs back");
    list.drag(400);
    assert_eq!(list.pulled(), 0, "no finger is down");

    list.press(100);
    list.drag(1000);
    assert_eq!(list.pulled(), FARTHEST);
    list.drag(100 + 2 * ENOUGH);
    assert!(list.is_ready() && !list.is_refreshing(), "only the lift loads");
    assert!(list.release());
    assert!(list.is_refreshing());
    list.done();
    assert!(!list.is_refreshing());

    list.press(100);
    list.drag(400);
    list.drag(90);
    assert_eq!(list.pulled(), 0, "up again, and not above its place");
    assert!(!list.release(), "a pull can be taken back");
}

#[test]
fn a_pull_starts_only_at_the_top() {
    let mut list = PullToRefresh::new("mail");
    list.scroll(1);
    list.press(100);
    list.scroll(0);
    list.drag(400);
    assert_eq!(list.pulled(), 0, "the finger scrolled to the top and went on");
    assert!(!list.release());
    list.press(100);
    list.drag(400);
    assert!(list.is_ready(), "the next touch starts at the top");
    list.cancel();
    assert!(!list.release(), "the platform took the touch over");
}

#[test]
fn the_button_loads_too_and_nothing_loads_twice() {
    let mut list = PullToRefresh::new("mail");
    assert!(list.refresh());
    assert!(!list.refresh(), "it is loading");
    list.press(100);
    list.drag(400);
    assert_eq!(list.pulled(), 0);
    assert!(!list.release());
    list.cancel();
    assert!(list.is_refreshing(), "a touch does not end the loading");
    list.done();
    assert!(list.refresh());
}

#[test]
fn a_screen_reader_hears_that_it_loads() {
    let mut list = PullToRefresh::new("mail");
    let still = view(&list);
    assert_eq!(attr(&still, &vec![], "data-state").as_deref(), Some("still"));
    assert_eq!(focus_order(&still), [vec![0], vec![2]], "the button, and the list for its keys");
    assert_eq!(with_role(&still, Role::Button)[0].name, "Refresh");
    assert_eq!(with_role(&still, Role::Status)[0].path, [1], "there before it has anything to say");
    assert_eq!(attr(&still, &vec![2], "aria-label").as_deref(), Some("Mail"));
    assert_eq!(attr(&still, &vec![2], "aria-busy").as_deref(), Some("false"));
    assert_eq!(super::at(&still, &vec![1]).children(), [text("")]);
    list.refresh();
    let loading = view(&list);
    assert_eq!(attr(&loading, &vec![], "data-state").as_deref(), Some("refreshing"));
    assert_eq!(super::at(&loading, &vec![1]).children(), [text("Loading mail")]);
    assert_eq!(attr(&loading, &vec![2], "aria-busy").as_deref(), Some("true"));
    assert!(with_role(&loading, Role::Button)[0].states.disabled);
    assert_eq!(focus_order(&loading), [vec![0], vec![2]], "focus can stay on the button");
}

#[test]
fn the_view_shows_the_pull_and_leaves_scrolling_to_the_browser() {
    let mut list = PullToRefresh::new("mail");
    let look = |list: &PullToRefresh| {
        let view = view(list);
        let read = |path: &[usize], name| attr(&view, &path.to_vec(), name);
        (read(&[], "data-state").unwrap(), read(&[2, 0], "style"), read(&[2], "style").unwrap())
    };
    let top = "overscroll-behavior:contain;touch-action:pan-x pan-down pinch-zoom";
    let below = "overscroll-behavior:contain;touch-action:pan-x pan-y pinch-zoom";
    assert_eq!(look(&list), ("still".into(), None, top.into()));
    list.press(0);
    assert_eq!(look(&list).0, "still", "a touch alone is no pull");
    list.drag(20);
    assert_eq!(look(&list), ("pulled".into(), Some("transform:translateY(10px)".into()), top.into()));
    list.drag(2 * ENOUGH);
    assert_eq!(look(&list).0, "ready");
    list.release();
    list.scroll(5);
    assert_eq!(look(&list), ("refreshing".into(), None, below.into()));
}
