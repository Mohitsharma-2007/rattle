use crate::motion::{Ease, Frame, Keyframes, Motion, Spring};

fn frame(ms: f64) -> Frame {
    Frame { ms, reduced: false }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// Loose, as tight as can be without a swing, and tighter.
fn springs() -> [Spring; 3] {
    [(100.0, 6.0), (100.0, 20.0), (100.0, 50.0)].map(|(pull, brake)| Spring::new(pull, brake).unwrap())
}

#[test]
fn a_spring_follows_its_law() {
    // The force is -100 x - brake v. Small steps of that law, summed up,
    // must agree with the solution.
    for (spring, brake) in springs().into_iter().zip([6.0, 20.0, 50.0]) {
        let mut motion = Motion::new(0.0);
        motion.spring_to(10.0, spring);
        let (mut x, mut v, mut target, step) = (0.0, 0.0, 10.0, 1e-5);
        for i in 0..20 {
            if i == 5 {
                // The second pull starts with speed.
                target = -5.0;
                motion.spring_to(target, spring);
            }
            for _ in 0..1000 {
                v += (100.0 * (target - x) - brake * v) * step;
                x += v * step;
            }
            motion.advance(frame(10.0));
            assert!((motion.value() - x).abs() < 1e-2, "{spring:?}: {} and {x}", motion.value());
            assert!((motion.speed() - v).abs() < 1e-1, "{spring:?}: {} and {v}", motion.speed());
        }
    }
}

#[test]
fn only_a_loose_spring_swings_past_its_target() {
    let past = springs().map(|spring| {
        let mut motion = Motion::new(0.0);
        motion.spring_to(10.0, spring);
        let mut most = 0.0_f64;
        while motion.advance(frame(10.0)) {
            most = most.max(motion.value());
        }
        most > 10.0
    });
    assert_eq!(past, [true, false, false]);
}

#[test]
fn the_place_depends_on_the_time_and_not_on_the_frames() {
    let play = Keyframes::new().to(4.0, 100, Ease::In).to(-2.0, 300, Ease::InOut);
    let mut starts = springs().map(|spring| {
        let mut motion = Motion::new(1.0);
        motion.spring_to(10.0, spring);
        motion
    });
    let mut played = Motion::new(1.0);
    played.play(play);
    for start in starts.iter_mut().chain([&mut played]) {
        let mut once = start.clone();
        once.advance(frame(200.0));
        for _ in 0..100 {
            start.advance(frame(2.0));
        }
        assert!(close(once.value(), start.value()) && close(once.speed(), start.speed()), "{once:?} {start:?}");
    }
}

#[test]
fn a_motion_ends_exactly_on_its_target() {
    for spring in springs() {
        let mut motion = Motion::new(0.0);
        motion.spring_to(0.1, spring);
        let mut frames = 0;
        while motion.advance(frame(16.0)) {
            frames += 1;
            assert!(frames < 1000, "{spring:?} never rests");
        }
        assert!(frames > 10, "{spring:?} rests after {frames}");
        assert_eq!((motion.value(), motion.speed(), motion.is_moving()), (0.1, 0.0, false));
        // A page that was hidden for a year has one long frame.
        motion.spring_to(7.0, spring);
        assert!(!motion.advance(frame(3e10)));
        assert_eq!(motion.value(), 7.0);
        // There is no way to go.
        motion.spring_to(7.0, spring);
        assert!(!motion.advance(frame(0.0)));
    }
}

#[test]
fn a_swing_through_the_target_is_not_its_end() {
    let mut motion = Motion::new(0.0);
    motion.spring_to(10.0, springs()[0]);
    // It first passes 10 between these two, at speed.
    let mut last = 0.0;
    while last < 10.0 {
        assert!(motion.advance(frame(0.01)), "at {}", motion.value());
        last = motion.value();
    }
    assert!(motion.speed() > 10.0);
}

#[test]
fn keyframes_are_passed_in_turn() {
    let mut motion = Motion::new(0.0);
    motion.play(Keyframes::new().to(10.0, 100, Ease::Linear).to(10.0, 50, Ease::Linear).to(20.0, 0, Ease::Linear).to(
        0.0,
        100,
        Ease::Linear,
    ));
    assert_eq!(motion.target(), 0.0);
    let mut at = |ms| {
        motion.advance(frame(ms));
        (motion.value(), motion.speed(), motion.is_moving())
    };
    assert_eq!(at(50.0), (5.0, 100.0, true));
    assert_eq!(at(75.0), (10.0, 0.0, true));
    assert_eq!(at(50.0), (15.0, -200.0, true));
    assert_eq!(at(75.0), (0.0, 0.0, false));
}

#[test]
fn each_ease_starts_and_ends_as_it_says() {
    let quarter = |ease| {
        let mut motion = Motion::new(0.0);
        motion.play(Keyframes::new().to(64.0, 1000, ease));
        let mut seen = Vec::new();
        for _ in 0..3 {
            motion.advance(frame(250.0));
            seen.push((motion.value(), motion.speed()));
        }
        seen
    };
    assert_eq!(quarter(Ease::Linear), [(16.0, 64.0), (32.0, 64.0), (48.0, 64.0)]);
    assert_eq!(quarter(Ease::In), [(1.0, 12.0), (8.0, 48.0), (27.0, 108.0)]);
    assert_eq!(quarter(Ease::Out), [(37.0, 108.0), (56.0, 48.0), (63.0, 12.0)]);
    assert_eq!(quarter(Ease::InOut), [(4.0, 48.0), (32.0, 192.0), (60.0, 48.0)]);
}

#[test]
fn a_new_motion_goes_on_from_the_old_one() {
    let mut motion = Motion::new(0.0);
    motion.play(Keyframes::new().to(10.0, 100, Ease::Linear));
    motion.advance(frame(50.0));
    motion.spring_to(-10.0, springs()[1]);
    assert_eq!((motion.value(), motion.target()), (5.0, -10.0));
    motion.advance(frame(1.0));
    // Still on its way up, though the target is below.
    assert!(motion.value() > 5.0, "{motion:?}");
    motion.play(Keyframes::new().to(0.0, 100, Ease::Linear));
    let start = motion.value();
    motion.advance(frame(50.0));
    assert!(close(motion.value(), start / 2.0));
    motion.stop();
    assert!(!motion.is_moving() && !motion.advance(frame(50.0)));
    assert!(close(motion.value(), start / 2.0));
}

#[test]
fn less_motion_means_the_end_at_once() {
    let less = Frame { ms: 0.0, reduced: true };
    let mut motion = Motion::new(0.0);
    motion.spring_to(10.0, springs()[0]);
    motion.advance(frame(50.0));
    assert!(!motion.advance(less));
    assert_eq!((motion.value(), motion.speed()), (10.0, 0.0));
    motion.play(Keyframes::new().to(50.0, 100, Ease::In).to(20.0, 100, Ease::Out));
    assert!(!motion.advance(less));
    assert_eq!(motion.value(), 20.0);
    motion.play(Keyframes::new());
    assert!(!motion.advance(less));
    assert_eq!(motion.value(), 20.0);
}

#[test]
fn a_spring_that_cannot_rest_is_refused_and_time_never_runs_back() {
    for (pull, brake) in [(0.0, 1.0), (1.0, 0.0), (-1.0, 1.0), (1.0, -1.0), (f64::NAN, 1.0), (1.0, f64::INFINITY)] {
        assert_eq!(Spring::new(pull, brake), None);
    }
    let mut motion = Motion::new(0.0);
    motion.play(Keyframes::new().to(10.0, 100, Ease::Linear));
    motion.advance(frame(50.0));
    motion.advance(frame(-20.0));
    motion.advance(frame(f64::NAN));
    assert_eq!(motion.value(), 5.0);
}
