use crate::window::{environment, hand_over, report};
use ui_state::observe::Size;
use ui_state::window::{ColorScheme, Condition, Environment, Query, Window};

fn env(width: f64, height: f64, color_scheme: ColorScheme, reduced_motion: bool) -> Environment {
    Environment { size: Size { width, height }, color_scheme, reduced_motion }
}

#[test]
fn the_windows_environment_is_read_from_the_page_and_nothing_else() {
    assert_eq!(environment(), None);
    hand_over(b"800 600 light no-preference");
    assert_eq!(environment(), Some(env(800.0, 600.0, ColorScheme::Light, false)));
    hand_over(b"320.5 480.25 dark reduce");
    assert_eq!(environment(), Some(env(320.5, 480.25, ColorScheme::Dark, true)));
    hand_over(b"0 0 dark reduce");
    assert_eq!(environment(), Some(env(0.0, 0.0, ColorScheme::Dark, true)));
    // A later handover replaces the old value.
    hand_over(b"1024 768 light reduce");
    assert_eq!(environment(), Some(env(1024.0, 768.0, ColorScheme::Light, true)));
    // Each malformed report replaces the last good one with nothing.
    for bad in [
        &b""[..],
        b"800 600 light",
        b"800 600 light no-preference extra",
        b"800 600 light no-preference ",
        b"800  600 light no-preference",
        b"-1 600 light no-preference",
        b"800 -0.5 light no-preference",
        b"NaN 600 light no-preference",
        b"inf 600 light no-preference",
        b"800 Infinity light no-preference",
        b"800 600 blue no-preference",
        b"800 600 light maybe",
        &[0xff],
    ] {
        hand_over(bad);
        assert_eq!(environment(), None, "{bad:?}");
    }
}

#[test]
fn reporting_the_windows_environment_wakes_only_its_readers() {
    let mut window = Window::new(Size { width: 800.0, height: 600.0 });
    let dark = window.watch(Query::all([Condition::ColorScheme(ColorScheme::Dark)]));
    let narrow = window.watch(Query::all([Condition::MaxWidth(400.0)]));
    let calm = window.watch(Query::all([Condition::ReducedMotion(true)]));
    assert_eq!(window.read_query(dark, 1), Some(false));
    assert_eq!(window.read_query(narrow, 2), Some(false));
    assert_eq!(window.read_query(calm, 3), Some(false));
    assert_eq!(window.read_size(4), Size { width: 800.0, height: 600.0 });
    // Without an environment the window is left alone and no one wakes.
    report(&mut window);
    assert_eq!(window.environment(), env(800.0, 600.0, ColorScheme::Light, false));
    assert!(window.take_woken().is_empty());
    // Every watched query and the size changes, and each reader wakes once.
    hand_over(b"320 480 dark reduce");
    report(&mut window);
    assert_eq!(window.environment(), env(320.0, 480.0, ColorScheme::Dark, true));
    let mut woken = window.take_woken();
    woken.sort();
    assert_eq!(woken, [1, 2, 3, 4]);
    assert_eq!(window.read_size(4), Size { width: 320.0, height: 480.0 });
    assert_eq!(window.read_query(dark, 1), Some(true));
    assert_eq!(window.read_query(narrow, 2), Some(true));
    assert_eq!(window.read_query(calm, 3), Some(true));
    // Reporting the same values again wakes no one.
    report(&mut window);
    assert!(window.take_woken().is_empty());
    // Only the colour scheme changes: only its reader wakes.
    hand_over(b"320 480 light reduce");
    report(&mut window);
    assert_eq!(window.take_woken(), [1]);
    assert_eq!(window.read_query(dark, 1), Some(false));
    // Only the motion preference changes: only its reader wakes.
    hand_over(b"320 480 light no-preference");
    report(&mut window);
    assert_eq!(window.take_woken(), [3]);
    assert_eq!(window.read_query(calm, 3), Some(false));
    // Only the size changes, across the narrow threshold: its readers wake.
    hand_over(b"500 480 light no-preference");
    report(&mut window);
    assert_eq!(window.take_woken(), [4, 2]);
    assert_eq!(window.read_size(4), Size { width: 500.0, height: 480.0 });
    assert_eq!(window.read_query(narrow, 2), Some(false));
    // The colour scheme changes back while the size changes too.
    hand_over(b"700 600 dark no-preference");
    report(&mut window);
    assert_eq!(window.take_woken(), [4, 1]);
    // A page that sends nothing valid leaves the window as it is.
    hand_over(b"");
    assert_eq!(environment(), None);
    report(&mut window);
    assert_eq!(window.environment(), env(700.0, 600.0, ColorScheme::Dark, false));
    assert!(window.take_woken().is_empty());
}

#[test]
fn the_windows_environment_is_there_before_the_app_starts_and_goes_with_it() {
    assert_eq!(environment(), None);
    hand_over(b"320 480 dark reduce");
    assert_eq!(environment(), Some(env(320.0, 480.0, ColorScheme::Dark, true)));
    assert!(crate::start::<super::Counter>(0) > 0);
    assert_eq!(environment(), Some(env(320.0, 480.0, ColorScheme::Dark, true)));
    hand_over(b"800 600 light no-preference");
    assert_eq!(environment(), Some(env(800.0, 600.0, ColorScheme::Light, false)));
    crate::ui_stop();
    assert_eq!(environment(), None);
}
