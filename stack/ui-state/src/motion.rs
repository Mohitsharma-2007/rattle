//! Numbers that move: springs and keyframes, run from code. Issue #1467.
//!
//! Owns: `Motion`, one number on its way to another, and the two ways it
//! gets there, `Spring` and `Keyframes`. Never absorbs: the clock, which is
//! the platform's and arrives as a `Frame` (`ui_web::frames` on a page), or
//! what the number means, which the app's view decides.
//!
//! The properties it keeps, tested in `tests/motion.rs`: a motion is where
//! its time says, however many frames that time came in; a new motion starts
//! at the place and speed of the one it replaces; every motion ends, exactly
//! on its target; and one frame that asks for less motion ends it at once.

/// Time that passed on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// Milliseconds since the frame before; 0 for the first one.
    pub ms: f64,
    /// Whether the person has asked their system for less motion.
    pub reduced: bool,
}

/// A spring that pulls a weight of 1 to its target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    stiffness: f64,
    damping: f64,
}

impl Spring {
    /// `stiffness` is the pull and `damping` the brake. With damping under
    /// `2 * stiffness.sqrt()` it swings past the target and back. `None`
    /// unless both are finite and over 0: it would never come to rest.
    pub fn new(stiffness: f64, damping: f64) -> Option<Spring> {
        let works = |n: f64| n.is_finite() && n > 0.0;
        (works(stiffness) && works(damping)).then_some(Spring { stiffness, damping })
    }

    /// The distance to the target and the speed after `t` seconds. This is
    /// the exact solution, not a sum of small steps, so no frame rate and no
    /// pause of a hidden page can change or upset it.
    fn after(self, distance: f64, speed: f64, t: f64) -> (f64, f64) {
        let half = self.damping / 2.0;
        let turn = half * half - self.stiffness;
        let width = turn.abs().sqrt();
        let (even, odd) = if width < 1e-6 {
            let fade = (-half * t).exp();
            (fade, fade * t)
        } else if turn < 0.0 {
            let fade = (-half * t).exp();
            (fade * (width * t).cos(), fade * (width * t).sin() / width)
        } else {
            // Two plain decays; a growing part times a fading one would
            // overflow after a long pause.
            let slow = (-self.stiffness / (half + width) * t).exp();
            let fast = (-(half + width) * t).exp();
            ((slow + fast) / 2.0, (slow - fast) / (2.0 * width))
        };
        (
            distance * even + (speed + half * distance) * odd,
            speed * even - (self.stiffness * distance + half * speed) * odd,
        )
    }

    /// What the damping uses up: it only ever falls, so a spring under a
    /// small enough energy stays that close for good.
    fn energy(self, distance: f64, speed: f64) -> f64 {
        speed * speed + self.stiffness * distance * distance
    }
}

/// How one keyframe is reached from the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    /// At one speed.
    Linear,
    /// From rest, faster and faster.
    In,
    /// Fast at first, to rest.
    Out,
    /// From rest to rest.
    InOut,
}

impl Ease {
    /// The part of the way done at the part `t` of the time, and the slope
    /// there.
    fn at(self, t: f64) -> (f64, f64) {
        let left = 1.0 - t;
        match self {
            Ease::Linear => (t, 1.0),
            Ease::In => (t * t * t, 3.0 * t * t),
            Ease::Out => (1.0 - left * left * left, 3.0 * left * left),
            Ease::InOut if t < 0.5 => (4.0 * t * t * t, 12.0 * t * t),
            Ease::InOut => (1.0 - 4.0 * left * left * left, 12.0 * left * left),
        }
    }
}

/// Values to pass through, each some time after the one before. The first is
/// reached from wherever the motion is when it starts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keyframes(Vec<(f64, u32, Ease)>);

impl Keyframes {
    pub fn new() -> Keyframes {
        Keyframes::default()
    }

    /// Then to `value` in `ms` milliseconds. The value before again is a
    /// pause, and 0 ms is a jump.
    pub fn to(mut self, value: f64, ms: u32, ease: Ease) -> Keyframes {
        self.0.push((value, ms, ease));
        self
    }

    /// The value and speed after `t` milliseconds from `start`; `None` once
    /// the last keyframe is reached.
    fn after(&self, start: f64, mut t: f64) -> Option<(f64, f64)> {
        let mut from = start;
        for &(to, ms, ease) in &self.0 {
            let ms = f64::from(ms);
            if t < ms {
                let (part, slope) = ease.at(t / ms);
                return Some((from + (to - from) * part, (to - from) * slope * 1000.0 / ms));
            }
            t -= ms;
            from = to;
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Course {
    Still,
    Spring { spring: Spring, target: f64, distance: f64, speed: f64 },
    Keyframes { frames: Keyframes, start: f64 },
}

/// One number that a view shows and that code can set moving.
#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
    value: f64,
    speed: f64,
    course: Course,
    /// Milliseconds since the course was set.
    elapsed: f64,
}

/// A spring is at rest within this part of the way it had to go.
const REST: f64 = 0.001;

impl Motion {
    /// At rest at `value`.
    pub fn new(value: f64) -> Motion {
        Motion { value, speed: 0.0, course: Course::Still, elapsed: 0.0 }
    }

    pub fn value(&self) -> f64 {
        self.value
    }

    /// Per second.
    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// Whether it needs another frame.
    pub fn is_moving(&self) -> bool {
        self.course != Course::Still
    }

    /// Where it comes to rest.
    pub fn target(&self) -> f64 {
        match &self.course {
            Course::Still => self.value,
            Course::Spring { target, .. } => *target,
            Course::Keyframes { frames, start } => frames.0.last().map_or(*start, |last| last.0),
        }
    }

    /// Pulls it to `target` from where it is, at the speed it has.
    pub fn spring_to(&mut self, target: f64, spring: Spring) {
        let (distance, speed) = (self.value - target, self.speed);
        self.set(Course::Spring { spring, target, distance, speed });
    }

    /// Plays `frames` from where it is.
    pub fn play(&mut self, frames: Keyframes) {
        self.set(Course::Keyframes { frames, start: self.value });
    }

    /// Stops it where it is.
    pub fn stop(&mut self) {
        *self = Motion::new(self.value);
    }

    fn set(&mut self, course: Course) {
        self.course = course;
        self.elapsed = 0.0;
    }

    /// Moves it on by `frame`, and gives whether it needs another one. For
    /// a person who asks for less motion it is at its target at once.
    pub fn advance(&mut self, frame: Frame) -> bool {
        // `max` also turns a time that is no number into 0.
        self.elapsed += frame.ms.max(0.0);
        let next = match &self.course {
            _ if frame.reduced => None,
            Course::Still => None,
            Course::Spring { spring, target, distance, speed } => {
                let now = spring.after(*distance, *speed, self.elapsed / 1000.0);
                let rest = spring.energy(*distance, *speed) * REST * REST;
                (spring.energy(now.0, now.1) > rest).then_some((target + now.0, now.1))
            }
            Course::Keyframes { frames, start } => frames.after(*start, self.elapsed),
        };
        match next {
            Some((value, speed)) => (self.value, self.speed) = (value, speed),
            None => *self = Motion::new(self.target()),
        }
        self.is_moving()
    }
}
