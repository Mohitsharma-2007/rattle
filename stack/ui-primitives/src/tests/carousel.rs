use super::{at, attr, text, with_role};
use crate::carousel::{Carousel, Words};
use crate::{Key, Reply, Target};
use ui::a11y::{focus_order, Role};
use ui::element::Element;

const NAMES: [&str; 3] = ["Lakes", "Hills", "Coast"];

fn trips() -> Carousel {
    Carousel::new("trips", &NAMES, 5_000, false)
}

fn view(carousel: &Carousel) -> Element {
    let words = Words {
        kind: "carousel",
        play: "Play",
        stop: "Stop",
        previous: "Previous slide",
        next: "Next slide",
    };
    carousel.view("Trips", words, NAMES.map(text).to_vec()).unwrap()
}

#[test]
fn it_moves_on_by_itself_and_goes_round() {
    let mut trips = trips();
    assert!(!trips.tick(4_000));
    assert_eq!(trips.wait(), Some(1_000));
    assert!(trips.tick(1_000));
    assert_eq!((trips.shown(), trips.wait()), (1, Some(5_000)));
    assert!(trips.tick(60_000));
    assert_eq!(trips.shown(), 2, "one slide after a long sleep");
    trips.tick(5_000);
    assert_eq!(trips.shown(), 0);
    let mut single = Carousel::new("one", &["Lakes"], 5_000, false);
    assert!(!single.tick(9_000), "nowhere to go");
}

#[test]
fn the_pointer_and_focus_hold_it() {
    let mut trips = trips();
    trips.tick(4_000);
    trips.hover(true);
    assert_eq!((trips.wait(), trips.tick(9_000)), (None, false));
    trips.focus(true);
    trips.hover(false);
    assert_eq!((trips.wait(), trips.tick(9_000)), (None, false), "focus still holds it");
    trips.focus(false);
    assert_eq!(trips.wait(), Some(5_000), "the slide gets its whole time again");
    trips.tick(1_000);
    trips.focus(true);
    trips.focus(false);
    assert_eq!(trips.wait(), Some(5_000));
    assert!(trips.is_playing());
}

#[test]
fn less_motion_waits_for_the_play_button() {
    let mut calm = Carousel::new("trips", &NAMES, 5_000, true);
    assert_eq!((calm.is_playing(), calm.wait()), (false, None));
    calm.hover(true);
    calm.focus(true);
    calm.press_play();
    assert_eq!(calm.wait(), Some(5_000), "asked to, with the pointer on the button");
    calm.less_motion();
    assert_eq!(calm.wait(), None, "asked for while it played");
    let mut trips = trips();
    trips.hover(true);
    trips.press_play();
    assert!(!trips.is_playing(), "held by the pointer, the button still stops it");
}

#[test]
fn a_slide_the_user_goes_to_stays() {
    let mut trips = trips();
    trips.next();
    assert_eq!((trips.shown(), trips.wait()), (1, None));
    trips.previous();
    trips.previous();
    assert_eq!(trips.shown(), 2, "round");
    trips.next();
    assert_eq!(trips.shown(), 0);
    let to = |slide| Reply { focus: Some(Target::Item(slide)), chose: Some(slide) };
    assert_eq!(trips.key(Key::Left), to(2));
    assert_eq!(trips.key(Key::Right), to(0));
    assert_eq!(trips.key(Key::End), to(2));
    assert_eq!(trips.key(Key::Home), to(0));
    assert_eq!(trips.key(Key::Down), Reply::default());
    assert!(!trips.show(3));
    let mut none = Carousel::new("none", &[], 5_000, false);
    none.next();
    none.previous();
    assert_eq!((none.shown(), none.key(Key::End)), (0, Reply::default()));
}

#[test]
fn it_says_what_it_is_and_reads_only_what_the_user_chose() {
    let mut trips = trips();
    trips.tick(5_000);
    let shown = view(&trips);
    let region = &with_role(&shown, Role::Region)[0];
    assert_eq!(region.name, "Trips");
    assert_eq!(attr(&shown, &region.path, "aria-roledescription").as_deref(), Some("carousel"));
    let buttons = |shown: &Element| -> Vec<String> {
        with_role(shown, Role::Button).into_iter().map(|button| button.name).collect()
    };
    assert_eq!(buttons(&shown), ["Stop", "Previous slide", "Next slide"]);
    let marks = with_role(&shown, Role::Tab);
    let selected: Vec<_> = marks.iter().map(|mark| (mark.name.as_str(), mark.states.selected)).collect();
    assert_eq!(selected, [("Lakes", Some(false)), ("Hills", Some(true)), ("Coast", Some(false))]);
    let slides = with_role(&shown, Role::TabPanel);
    assert_eq!(slides.iter().map(|slide| slide.name.as_str()).collect::<Vec<_>>(), ["Hills"], "the others are hidden");
    let order = focus_order(&shown);
    assert_eq!((order.len(), &order[3]), (4, &marks[1].path), "the play button first, the marks one stop");
    assert_eq!(at(&shown, &order[0]).attrs()[2].1, "Stop");
    let live = |shown: &Element| attr(shown, &vec![4], "aria-live").unwrap();
    assert_eq!(live(&shown), "off", "quiet while it moves by itself");
    trips.hover(true);
    assert_eq!(buttons(&view(&trips))[0], "Stop", "the pointer on its way to Stop does not turn it into Play");
    trips.next();
    let shown = view(&trips);
    assert_eq!((live(&shown).as_str(), buttons(&shown)[0].as_str()), ("polite", "Play"));
}
