//! Touch gestures: tap, double tap, long press, swipe and pinch, told from
//! the contacts of fingers and pens.
//!
//! Owns: `Contact`, what a renderer reports, and `Gestures`, which turns a
//! run of them into gesture events. Never absorbs: reading native touches,
//! clocks and timers, or finding the element, which are the renderer's. A
//! renderer passes touches and pens, not the mouse: a mouse has `click`,
//! `dblclick` and the wheel.
//!
//! Positions are in the renderer's units (CSS pixels in a browser), times
//! in seconds on any clock that only goes forward.

use crate::events::Event;
use crate::events::data::{Gesture, GestureKind};

/// A finger held this long without moving is a long press.
pub const LONG_PRESS: f64 = 0.5;
/// A second tap starts within this long of the first one's end.
pub const DOUBLE_TAP: f64 = 0.3;
/// A swipe is over within this long of touching down.
pub const SWIPE: f64 = 0.5;
/// How far a finger may stray and still tap or press.
pub const SLOP: f64 = 10.0;
/// How far apart the two taps of a double tap may start.
pub const TAP_SPREAD: f64 = 40.0;
/// The shortest swipe.
pub const SWIPE_LENGTH: f64 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Down,
    Move,
    Up,
    /// The system took the touch over, to scroll the page for example.
    Cancel,
    /// No finger changed; only the time is news. The other fields but
    /// `target` are ignored.
    Wake,
}

/// One change of one finger.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub phase: Phase,
    /// Tells apart the fingers that are down together.
    pub id: i32,
    /// The element the first finger went down on, as any number the
    /// renderer picks. Every contact until the last finger lifts has the
    /// same one, and so has a next touch on the same element. Another
    /// number starts over.
    pub target: u32,
    pub x: f64,
    pub y: f64,
    pub at: f64,
}

#[derive(Clone, Copy, Debug)]
struct Finger {
    id: i32,
    from: (f64, f64),
    to: (f64, f64),
}

fn squared(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0) * (a.0 - b.0) + (a.1 - b.1) * (a.1 - b.1)
}

fn middle(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

/// Recognizes the gestures of one place on the screen at a time. Feed it
/// every contact; dispatch what it returns at the target. After a contact,
/// and again when `next_deadline` comes, feed it a `Phase::Wake`.
#[derive(Debug, Default)]
pub struct Gestures {
    target: u32,
    /// The two oldest fingers. A third plays no part.
    fingers: [Option<Finger>; 2],
    began: f64,
    /// The first finger strayed past `SLOP`.
    moved: bool,
    /// The fingers that are down have had their gesture.
    spent: bool,
    /// When and where the last tap was, until it is half of a double tap.
    tapped: Option<(f64, (f64, f64))>,
    /// The first half of a double tap was there when this finger came down.
    second: bool,
    /// A double tap to report after the tap that completed it.
    doubled: Option<(f64, f64)>,
}

fn gesture(kind: GestureKind, at: (f64, f64), from: (f64, f64), scale: f64, ended: bool) -> Option<Event<'static>> {
    Some(Event::Gesture(kind, Gesture { x: at.0, y: at.1, dx: at.0 - from.0, dy: at.1 - from.1, scale, ended }))
}

impl Gestures {
    /// When to feed a `Phase::Wake` if no other contact comes first: at
    /// once for a double tap, or when a held finger becomes a long press.
    pub fn next_deadline(&self) -> Option<f64> {
        if self.doubled.is_some() {
            return Some(self.began); // Already past.
        }
        (self.fingers[0].is_some() && !self.moved && !self.spent).then_some(self.began + LONG_PRESS)
    }

    /// The gesture this contact completes, or for a pinch, continues.
    pub fn contact(&mut self, contact: Contact) -> Option<Event<'static>> {
        if contact.target != self.target {
            *self = Self { target: contact.target, ..Self::default() };
        }
        let place = (contact.x, contact.y);
        let slot = self.fingers.iter().position(|finger| finger.is_some_and(|finger| finger.id == contact.id));
        match contact.phase {
            Phase::Wake => {
                if let Some(at) = self.doubled.take() {
                    return gesture(GestureKind::DoubleTap, at, at, 1.0, true);
                }
                self.long_press(contact.at)
            }
            Phase::Down => {
                self.doubled = None;
                if slot.is_some() {
                    // The renderer never heard this finger lift.
                    self.fingers = [None; 2];
                }
                let free = self.fingers.iter().position(Option::is_none)?;
                self.fingers[free] = Some(Finger { id: contact.id, from: place, to: place });
                if let [Some(one), Some(two)] = &mut self.fingers {
                    // A pinch is measured from where it began.
                    (one.from, two.from) = (one.to, two.to);
                    self.spent = true;
                } else {
                    (self.began, self.moved, self.spent) = (contact.at, false, false);
                    self.second = self.tapped.take().is_some_and(|(at, tap)| {
                        contact.at - at <= DOUBLE_TAP && squared(tap, place) <= TAP_SPREAD * TAP_SPREAD
                    });
                }
                None
            }
            Phase::Move => {
                let finger = self.fingers[slot?].as_mut()?;
                finger.to = place;
                self.moved |= squared(finger.from, place) > SLOP * SLOP;
                self.pinch(false)
            }
            Phase::Up | Phase::Cancel => {
                let slot = slot?;
                let up = contact.phase == Phase::Up;
                let finger = self.fingers[slot].as_mut()?;
                if up {
                    finger.to = place;
                }
                let from = finger.from;
                let pinched = self.pinch(true);
                self.moved |= squared(from, place) > SLOP * SLOP;
                let held = if up { self.long_press(contact.at) } else { None };
                self.fingers[slot] = None;
                if pinched.is_some() || held.is_some() || self.spent || !up {
                    return pinched.or(held);
                }
                if !self.moved {
                    if self.second {
                        self.doubled = Some(place);
                    } else {
                        self.tapped = Some((contact.at, place));
                    }
                    return gesture(GestureKind::Tap, place, place, 1.0, true);
                }
                let far = squared(from, place) >= SWIPE_LENGTH * SWIPE_LENGTH;
                if far && contact.at - self.began <= SWIPE {
                    return gesture(GestureKind::Swipe, place, from, 1.0, true);
                }
                None
            }
        }
    }

    fn long_press(&mut self, now: f64) -> Option<Event<'static>> {
        let finger = self.fingers[0]?;
        // A wake at exactly `next_deadline` can come out a rounding error short.
        if self.moved || self.spent || now - self.began < LONG_PRESS - 1e-6 {
            return None;
        }
        self.spent = true;
        gesture(GestureKind::LongPress, finger.to, finger.to, 1.0, true)
    }

    fn pinch(&self, ended: bool) -> Option<Event<'static>> {
        let [Some(one), Some(two)] = &self.fingers else { return None };
        // Fingers that began at one point have no ratio; one unit apart is
        // as close as they count.
        let apart = |a, b| squared(a, b).sqrt().max(1.0);
        let scale = apart(one.to, two.to) / apart(one.from, two.from);
        gesture(GestureKind::Pinch, middle(one.to, two.to), middle(one.from, two.from), scale, ended)
    }
}
