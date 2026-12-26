//! Frames of the kinds from `TYPED` on: one of every standard event, and
//! bad ones.

use super::{dispatch, frame};
use crate::{CONTACT, DELIVERED, TYPED, event, read};
use ui_state::events::data::*;
use ui::element::{Element, Node};
use ui_state::events::{Control, Event, names};
use ui_state::gestures::{Contact, LONG_PRESS, Phase};
use ui_state::files::FileInfo;
use ui_state::runtime::{App, Outbox};
use ui_state::transfer::{Effect, Transfer};

fn fields(numbers: &[f64], texts: &[&str]) -> Vec<u8> {
    let mut bytes = frame(&[numbers.len() as u32, texts.len() as u32], &[]);
    bytes.extend(numbers.iter().flat_map(|number| number.to_le_bytes()));
    for text in texts {
        bytes.extend(frame(&[text.len() as u32], text.as_bytes()));
    }
    bytes
}

fn kind_of(name: &str) -> u32 {
    TYPED + names().iter().position(|known| *known == name).unwrap() as u32
}

fn typed(path: &[u32], name: &str, fields: &[u8]) -> Vec<u8> {
    frame(&[&[kind_of(name), path.len() as u32], path].concat(), fields)
}

/// The fields of the event `name` and the event they stand for, written
/// out field by field. Shift is held (1) with Alt (4).
fn sample(name: &str, check: impl FnOnce(&[u8], Event<'_>)) {
    macro_rules! named {
        ($kind:ident) => {
            $kind::ALL.iter().copied().find(|kind| kind.name() == name)
        };
    }
    let modifiers = Modifiers { shift: true, ctrl: false, alt: true, meta: false };
    let file = FileInfo { id: 2, name: "é.txt".into(), size: 7, mime: "text/plain".into(), modified_ms: Some(-5) };
    if let Some(kind) = named!(PointerKind) {
        let pointer = Pointer { id: -3, kind: PointerType::Pen, primary: true, x: 1.5, y: -2.5, buttons: 3, pressure: 0.25,
            width: 4.0, height: 6.0, modifiers };
        check(&fields(&[5.0, -3.0, 1.0, 1.5, -2.5, 3.0, 0.25, 4.0, 6.0], &["pen"]), Event::Pointer(kind, pointer));
    } else if let Some(kind) = named!(MouseKind) {
        let mouse = Mouse { x: 1.5, y: 2.0, button: -1, buttons: 4, modifiers };
        check(&fields(&[5.0, 1.5, 2.0, -1.0, 4.0], &[]), Event::Mouse(kind, mouse));
    } else if let Some(kind) = named!(TouchKind) {
        let point = |id: i32| TouchPoint { id, x: 1.0, y: 2.0, radius_x: 3.0, radius_y: 4.0, force: 0.5 };
        let row = |id: f64| [id, 1.0, 2.0, 3.0, 4.0, 0.5];
        let numbers = [&[5.0, 2.0], &row(8.0)[..], &row(9.0), &row(9.0)].concat();
        check(&fields(&numbers, &[]), Event::Touch(kind, Touch { touches: &[point(8), point(9)], changed: &[point(9)], modifiers }));
    } else if name == "wheel" {
        let wheel = Wheel { dx: 1.0, dy: -2.0, dz: 3.0, mode: WheelMode::Page, x: 4.0, y: 6.0, modifiers };
        check(&fields(&[5.0, 1.0, -2.0, 3.0, 2.0, 4.0, 6.0], &[]), Event::Wheel(wheel));
    } else if let Some(kind) = named!(KeyKind) {
        let key = Key { key: "É", code: "KeyE", repeat: true, composing: false, modifiers };
        check(&fields(&[5.0, 1.0, 0.0], &["É", "KeyE"]), Event::Key(kind, key));
    } else if let Some(kind) = named!(FocusKind) {
        check(&fields(&[], &[]), Event::Focus(kind));
    } else if let Some(kind) = named!(ClipboardKind) {
        check(&fields(&[], &["東京"]), Event::Clipboard(kind, Clipboard { text: Some("東京") }));
    } else if let Some(kind) = named!(DragKind) {
        let transfer = Transfer::new().with("text/plain", "hi").file(file).allow(&[Effect::Move, Effect::Link]);
        let sent = fields(&[5.0, 1.0, 2.0, 6.0, 2.0, 7.0, -5.0], &["é.txt", "text/plain", "text/plain", "hi"]);
        check(&sent, Event::Drag(kind, Drag { x: 1.0, y: 2.0, transfer: &transfer, modifiers }));
    } else if let Some(kind) = named!(MediaKind) {
        let media = Media { current_time: 1.5, duration: f64::INFINITY, volume: 0.5, rate: 2.0, muted: true, paused: false, ended: true };
        check(&fields(&[1.5, f64::INFINITY, 0.5, 2.0, 1.0, 0.0, 1.0], &[]), Event::Media(kind, media));
    } else if let Some(kind) = named!(AnimationKind) {
        let animation = Animation { name: "spin", elapsed: 0.5, pseudo: "::before" };
        check(&fields(&[0.5], &["spin", "::before"]), Event::Animation(kind, animation));
    } else if let Some(kind) = named!(TransitionKind) {
        let transition = Transition { property: "opacity", elapsed: 0.5, pseudo: "::after" };
        check(&fields(&[0.5], &["opacity", "::after"]), Event::Transition(kind, transition));
    } else if let Some(kind) = named!(ScrollKind) {
        check(&fields(&[30.0, 4.5], &[]), Event::Scroll(kind, ScrollPosition { top: 30.0, left: 4.5 }));
    } else if let Some(kind) = named!(SelectionKind) {
        check(&fields(&[1.0, 3.0], &["él"]), Event::Selection(kind, Selection { start: 1, end: 3, text: "él" }));
    } else {
        let kind = named!(FormKind).unwrap_or_else(|| panic!("no sample of {name}"));
        let sent = fields(&[2.0, 7.0, -5.0], &["v", "é.txt", "text/plain"]);
        check(&sent, Event::Form(kind, Form { value: "v", files: &[file] }));
    }
}

#[test]
fn every_standard_event_arrives_typed() {
    let made = |name: &str| GestureKind::ALL.iter().any(|kind| kind.name() == name);
    for name in names().into_iter().filter(|name| !DELIVERED.contains(name) && !made(name)) {
        sample(name, |fields, expected| {
            let bytes = typed(&[7, 1], name, fields);
            let seen = read(&bytes, |path, got| {
                assert_eq!(path, [7, 1]);
                assert_eq!(got, expected);
                assert_eq!(got.name(), name);
            });
            assert!(seen.is_some(), "{name}");
            // A frame cut anywhere, or with a byte too many, is no event.
            for end in 0..bytes.len() {
                assert!(read(&bytes[..end], |_, _| ()).is_none(), "{name} cut at {end}");
            }
            assert!(read(&[&bytes[..], &[0]].concat(), |_, _| ()).is_none(), "{name} and a byte");
            // Only `read` takes the kind.
            assert!(event(&bytes).is_none());
        });
    }
    assert!(crate::unsupported().is_empty());
}

#[test]
fn a_typed_frame_needs_a_standard_event_without_a_kind_of_its_own() {
    let none = fields(&[], &[]);
    // These four have their own kinds; `keydown` would otherwise be a `Key`.
    for name in DELIVERED {
        assert!(read(&typed(&[], name, &none), |_, _| ()).is_none(), "{name}");
    }
    // A gesture is made from contacts, never sent.
    for kind in [kind_of("tap"), kind_of("pinch"), TYPED + names().len() as u32, CONTACT, u32::MAX] {
        assert!(read(&frame(&[kind, 0], &none), |_, _| ()).is_none(), "{kind}");
    }
    // Counts and lengths past the end, and text that is not UTF-8.
    let focus = kind_of("focus");
    for bad in [&[u32::MAX, 0][..], &[0, u32::MAX], &[0, 1, u32::MAX]] {
        assert!(read(&frame(&[&[focus, 0], bad].concat(), &[]), |_, _| ()).is_none(), "{bad:?}");
    }
    assert!(read(&frame(&[focus, 0, 0, 1, 1], &[0xff]), |_, _| ()).is_none());
    // More touches than the frame has points.
    assert!(read(&typed(&[], "touchstart", &fields(&[0.0, 1.0], &[])), |_, _| ()).is_none());
}

/// One event of each shape that `typed.rs` has a reader for.
#[test]
fn a_frame_of_any_shape_that_holds_less_or_more_than_it_says_is_refused() {
    let shapes = ["pointerdown", "mousedown", "touchstart", "wheel", "keyup", "focus", "paste", "dragover", "play", "animationend",
        "transitionend", "scroll", "select", "change"];
    for name in shapes {
        sample(name, |mut fields, _| {
            let (numbers, texts) = (crate::word(&mut fields).unwrap(), crate::word(&mut fields).unwrap());
            let says = |numbers: u32, texts: u32| typed(&[], name, &frame(&[numbers, texts], fields));
            assert!(read(&says(numbers, texts), |_, _| ()).is_some(), "{name}");
            for (numbers, texts) in [(numbers + 1, texts), (numbers, texts + 1), (u32::MAX, texts), (numbers, u32::MAX)] {
                assert!(read(&says(numbers, texts), |_, _| ()).is_none(), "{name} with {numbers} numbers and {texts} texts");
            }
            if texts > 0 {
                assert!(read(&says(numbers, texts - 1), |_, _| ()).is_none(), "{name} with a text too many");
            }
            if numbers > 0 {
                assert!(read(&says(numbers - 1, texts), |_, _| ()).is_none(), "{name} with a number too many");
            }
        });
    }
}

#[test]
fn a_value_the_frame_leaves_out_is_empty() {
    let none = fields(&[], &[]);
    let paste = Event::Clipboard(ClipboardKind::Paste, Clipboard { text: None });
    assert_eq!(read(&typed(&[], "paste", &none), |_, got| got == paste), Some(true));
    let end = Event::Animation(AnimationKind::End, Animation { name: "", elapsed: 0.0, pseudo: "" });
    assert_eq!(read(&typed(&[], "animationend", &none), |_, got| got == end), Some(true));
}

#[test]
fn a_frame_of_another_kind_reads_as_before() {
    let click = frame(&[0, 1, 4, 1, 2], &[]);
    let seen = read(&click, |path, got| (path.to_vec(), got == Event::Click { x: 1, y: 2 }));
    assert_eq!(seen, Some((vec![4], true)));
}

#[test]
fn a_contact_frame_holds_exactly_one_contact() {
    let numbers = [2.0, -3.0, 9.0, 1.5, -2.5, 0.75];
    let bytes = frame(&[CONTACT, 2, 7, 1], &fields(&numbers, &[]));
    let contact = Contact { phase: Phase::Up, id: -3, target: 9, x: 1.5, y: -2.5, at: 0.75 };
    assert_eq!(crate::touch::read(&bytes), Some((vec![7, 1], contact)));
    for end in 0..bytes.len() {
        assert_eq!(crate::touch::read(&bytes[..end]), None, "cut at {end}");
    }
    assert_eq!(crate::touch::read(&[&bytes[..], &[0]].concat()), None);
    assert_eq!(crate::touch::read(&frame(&[CONTACT, 0], &fields(&numbers[..5], &[""]))), None);
    // Any other kind is `read`'s.
    assert_eq!(crate::touch::read(&frame(&[TYPED, 0], &fields(&numbers, &[]))), None);
}

#[test]
fn the_host_wakes_the_app_when_a_long_press_is_due() {
    let line = format!("const LONG_PRESS = {};", LONG_PRESS * 1000.0);
    assert!(crate::UI.contains(&line), "{line}");
}

struct Tapped;

impl App for Tapped {
    type State = usize;
    type Msg = ();

    fn view(taps: &usize) -> Element {
        let button = Node::new("button").unwrap().attr("data-on-tap", "tap").unwrap();
        Element::node(button.child(Element::text(&taps.to_string())).unwrap())
    }

    fn message(_: &str) -> Option<()> {
        None
    }

    fn update(_: &mut usize, _: (), _: &mut Outbox<()>) {}

    fn on_event(taps: &mut usize, _: &str, event: Event<'_>, _: &mut Control, _: &mut Outbox<()>) {
        *taps += usize::from(matches!(event, Event::Gesture(GestureKind::Tap, _)));
    }
}

#[test]
fn contacts_reach_the_app_as_the_gesture_they_make() {
    assert!(crate::start::<Tapped>(0) > 0);
    let contact = |phase, at| dispatch(&frame(&[CONTACT, 0], &fields(&[phase, 1.0, 1.0, 5.0, 5.0, at], &[])));
    let nothing = "[false,false,[]]".len();
    let patched = r#"[false,false,[["text",[0],"1"]]]"#.len();
    assert_eq!([contact(0.0, 1.0), contact(1.0, 1.05), contact(2.0, 1.1)], [nothing, nothing, patched]);
    // A new app knows nothing of a finger that was down in the one before.
    contact(0.0, 2.0);
    assert!(crate::start::<Tapped>(0) > 0);
    assert_eq!(contact(2.0, 2.1), nothing);
    crate::ui_stop();
}
