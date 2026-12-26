use super::windows_kit::*;

#[test]
fn a_size_changes_only_the_page_of_one_window() {
    run_windows(false, vec![
        act(1, Act::Size(500.0, 400.0)),
        look(1, |s| {
            assert!(near(s.page, (500.0, 400.0)), "found {s:?}");
            assert!((s.corner.0 - 300.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 200.0).abs() < 1.0, "found {s:?}");
        }),
        look(2, |s| {
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
            assert!((s.corner.0 - 800.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 200.0).abs() < 1.0, "found {s:?}");
        }),
    ]);
}

#[test]
fn a_size_for_the_second_window_leaves_the_first_alone() {
    run_windows(false, vec![
        act(2, Act::Size(260.0, 190.0)),
        look(2, |s| {
            assert!(near(s.page, (260.0, 190.0)), "found {s:?}");
            assert!((s.corner.0 - 800.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 200.0).abs() < 1.0, "found {s:?}");
        }),
        look(1, |s| {
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
            assert!((s.corner.0 - 300.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 200.0).abs() < 1.0, "found {s:?}");
        }),
    ]);
}

#[test]
fn a_position_moves_only_the_corner_of_one_window() {
    run_windows(false, vec![
        act(1, Act::Position(110.0, 90.0)),
        look(1, |s| {
            assert!((s.corner.0 - 110.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 90.0).abs() < 1.0, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
        }),
        look(2, |s| {
            assert!((s.corner.0 - 800.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 200.0).abs() < 1.0, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
        }),
    ]);
}

#[test]
fn a_position_for_the_second_window_leaves_the_first_alone() {
    run_windows(false, vec![
        act(2, Act::Position(1000.0, 420.0)),
        look(2, |s| {
            assert!((s.corner.0 - 1000.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 420.0).abs() < 1.0, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
        }),
        look(1, |s| {
            assert!((s.corner.0 - 300.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 200.0).abs() < 1.0, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
        }),
    ]);
}

#[test]
fn a_position_can_go_negative() {
    run_windows(false, vec![
        act(1, Act::Position(-120.0, -60.0)),
        look(1, |s| {
            assert!((s.corner.0 - -120.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - -60.0).abs() < 1.0, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
        }),
        look(2, |s| {
            assert!((s.corner.0 - 800.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 200.0).abs() < 1.0, "found {s:?}");
        }),
    ]);
}

#[test]
fn a_position_farther_than_16384_comes_back_to_16384() {
    run_windows(false, vec![
        act(1, Act::Position(20000.0, 20000.0)),
        look(1, |s| {
            assert!((s.corner.0 - 16384.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 16384.0).abs() < 1.0, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
        }),
        look(2, |s| {
            assert!((s.corner.0 - 800.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 200.0).abs() < 1.0, "found {s:?}");
        }),
    ]);
}

#[test]
fn a_moved_happened_says_the_corner_that_position_set() {
    run_windows(false, vec![
        act(1, Act::Position(120.0, 340.0)),
        heard(1, |list| assert!(list.iter().any(|h| match h {
            Happened::Moved(x, y) => (*x - 120.0).abs() < 1.0 && (*y - 340.0).abs() < 1.0,
            _ => false,
        }), "found {list:?}")),
        look(1, |s| {
            assert!((s.corner.0 - 120.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 340.0).abs() < 1.0, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
        }),
    ]);
}

#[test]
fn a_position_with_the_moved_numbers_changes_nothing() {
    run_windows(false, vec![
        act(1, Act::Position(120.0, 340.0)),
        heard(1, |list| assert!(list.iter().any(|h| match h {
            Happened::Moved(x, y) => (*x - 120.0).abs() < 1.0 && (*y - 340.0).abs() < 1.0,
            _ => false,
        }), "found {list:?}")),
        act(1, Act::Position(120.0, 340.0)),
        heard(1, |list| assert!(!list.iter().any(|h| matches!(h, Happened::Moved(_, _))),
            "found {list:?}")),
        look(1, |s| {
            assert!((s.corner.0 - 120.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 340.0).abs() < 1.0, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
        }),
    ]);
}

#[test]
fn a_moved_for_the_second_window_is_not_reported_for_the_first() {
    run_windows(false, vec![
        act(2, Act::Position(950.0, 130.0)),
        heard(2, |list| assert!(list.iter().any(|h| match h {
            Happened::Moved(x, y) => (*x - 950.0).abs() < 1.0 && (*y - 130.0).abs() < 1.0,
            _ => false,
        }), "found {list:?}")),
        heard(1, |list| assert!(!list.iter().any(|h| match h {
            Happened::Moved(x, y) => (*x - 950.0).abs() < 1.0 && (*y - 130.0).abs() < 1.0,
            _ => false,
        }), "found {list:?}")),
        look(2, |s| {
            assert!((s.corner.0 - 950.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 130.0).abs() < 1.0, "found {s:?}");
        }),
        look(1, |s| {
            assert!((s.corner.0 - 300.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 200.0).abs() < 1.0, "found {s:?}");
        }),
    ]);
}

#[test]
fn a_size_while_maximized_leaves_maximized_and_takes_the_size() {
    run_windows(true, vec![
        user(1, How::Maximize),
        look(1, |s| assert!(s.maximized, "found {s:?}")),
        act(1, Act::Size(520.0, 360.0)),
        look(1, |s| {
            assert!(!s.maximized, "found {s:?}");
            assert!(near(s.page, (520.0, 360.0)), "found {s:?}");
            assert!((s.corner.0 - 300.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 200.0).abs() < 1.0, "found {s:?}");
        }),
        look(2, |s| {
            assert!(!s.maximized, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
            assert!((s.corner.0 - 800.0).abs() < 1.0, "found {s:?}");
        }),
    ]);
}

#[test]
fn a_size_or_position_while_maximized_does_not_bring_the_window_to_the_front() {
    for change in [Act::Size(520.0, 360.0), Act::Position(320.0, 240.0)] {
        run_windows(true, vec![
            user(1, How::Maximize),
            look(1, |s| assert!(s.maximized, "found {s:?}")),
            act(2, Act::Focus),
            look(2, |s| assert!(s.in_front && s.uppermost, "found {s:?}")),
            act(1, change),
            look(1, |s| assert!(!s.maximized && !s.in_front, "found {s:?}")),
            look(2, |s| assert!(s.in_front && s.uppermost, "found {s:?}")),
            act(1, Act::Focus),
            look(1, |s| assert!(s.in_front && s.uppermost, "found {s:?}")),
        ]);
    }
}

#[test]
fn a_size_while_minimized_waits_until_it_comes_back() {
    run_windows(true, vec![
        user(1, How::Minimize),
        act(1, Act::Size(480.0, 380.0)),
        look(1, |s| assert!(s.minimized, "found {s:?}")),
        user(1, How::Restore),
        look(1, |s| {
            assert!(!s.minimized, "found {s:?}");
            assert!(near(s.page, (480.0, 380.0)), "found {s:?}");
            assert!((s.corner.0 - 300.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 200.0).abs() < 1.0, "found {s:?}");
        }),
        look(2, |s| {
            assert!(!s.minimized, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
        }),
    ]);
}

#[test]
fn a_position_while_minimized_waits_until_it_comes_back() {
    run_windows(true, vec![
        user(1, How::Minimize),
        act(1, Act::Position(640.0, 480.0)),
        look(1, |s| assert!(s.minimized, "found {s:?}")),
        user(1, How::Restore),
        look(1, |s| {
            assert!(!s.minimized, "found {s:?}");
            assert!((s.corner.0 - 640.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 480.0).abs() < 1.0, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
        }),
        look(2, |s| {
            assert!(!s.minimized, "found {s:?}");
            assert!((s.corner.0 - 800.0).abs() < 1.0, "found {s:?}");
        }),
    ]);
}

#[test]
fn the_last_size_while_minimized_counts() {
    run_windows(true, vec![
        user(1, How::Minimize),
        act(1, Act::Size(480.0, 380.0)),
        act(1, Act::Size(250.0, 190.0)),
        look(1, |s| assert!(s.minimized, "found {s:?}")),
        user(1, How::Restore),
        look(1, |s| {
            assert!(!s.minimized, "found {s:?}");
            assert!(near(s.page, (250.0, 190.0)), "found {s:?}");
            assert!((s.corner.0 - 300.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 200.0).abs() < 1.0, "found {s:?}");
        }),
    ]);
}

#[test]
fn the_last_position_while_minimized_counts() {
    run_windows(true, vec![
        user(1, How::Minimize),
        act(1, Act::Position(111.0, 222.0)),
        act(1, Act::Position(333.0, 444.0)),
        look(1, |s| assert!(s.minimized, "found {s:?}")),
        user(1, How::Restore),
        look(1, |s| {
            assert!(!s.minimized, "found {s:?}");
            assert!((s.corner.0 - 333.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 444.0).abs() < 1.0, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
        }),
    ]);
}

#[test]
fn a_hidden_window_takes_size_and_place_without_showing() {
    run_windows(false, vec![
        act(1, Act::Size(460.0, 340.0)),
        act(1, Act::Position(200.0, 120.0)),
        look(1, |s| {
            assert!(!s.shown, "found {s:?}");
            assert!(near(s.page, (460.0, 340.0)), "found {s:?}");
            assert!((s.corner.0 - 200.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 120.0).abs() < 1.0, "found {s:?}");
        }),
        look(2, |s| {
            assert!(!s.shown, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
            assert!((s.corner.0 - 800.0).abs() < 1.0, "found {s:?}");
        }),
    ]);
}

#[test]
fn a_position_while_maximized_leaves_maximized_and_takes_the_place() {
    run_windows(true, vec![
        user(1, How::Maximize),
        look(1, |s| assert!(s.maximized, "found {s:?}")),
        act(1, Act::Position(150.0, 80.0)),
        look(1, |s| {
            assert!(!s.maximized, "found {s:?}");
            assert!((s.corner.0 - 150.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 80.0).abs() < 1.0, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
        }),
        look(2, |s| {
            assert!(!s.maximized, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
            assert!((s.corner.0 - 800.0).abs() < 1.0, "found {s:?}");
        }),
    ]);
}

#[test]
fn a_size_and_a_position_while_minimized_both_wait_until_it_comes_back() {
    run_windows(true, vec![
        user(1, How::Minimize),
        act(1, Act::Size(480.0, 380.0)),
        act(1, Act::Position(640.0, 480.0)),
        look(1, |s| assert!(s.minimized, "found {s:?}")),
        user(1, How::Restore),
        look(1, |s| {
            assert!(!s.minimized, "found {s:?}");
            assert!(near(s.page, (480.0, 380.0)), "found {s:?}");
            assert!((s.corner.0 - 640.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 480.0).abs() < 1.0, "found {s:?}");
        }),
        look(2, |s| {
            assert!(!s.minimized, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
            assert!((s.corner.0 - 800.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 200.0).abs() < 1.0, "found {s:?}");
        }),
    ]);
}

#[test]
fn a_size_while_minimized_after_maximized_comes_back_not_maximized() {
    run_windows(true, vec![
        user(1, How::Maximize),
        look(1, |s| assert!(s.maximized, "found {s:?}")),
        user(1, How::Minimize),
        act(1, Act::Size(520.0, 360.0)),
        look(1, |s| assert!(s.minimized, "found {s:?}")),
        user(1, How::Restore),
        look(1, |s| {
            assert!(!s.minimized, "found {s:?}");
            assert!(!s.maximized, "found {s:?}");
            assert!(near(s.page, (520.0, 360.0)), "found {s:?}");
        }),
        look(2, |s| {
            assert!(!s.minimized, "found {s:?}");
            assert!(!s.maximized, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
            assert!((s.corner.0 - 800.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 200.0).abs() < 1.0, "found {s:?}");
        }),
    ]);
}

#[test]
fn a_position_while_minimized_after_maximized_comes_back_not_maximized() {
    run_windows(true, vec![
        user(1, How::Maximize),
        look(1, |s| assert!(s.maximized, "found {s:?}")),
        user(1, How::Minimize),
        act(1, Act::Position(150.0, 80.0)),
        look(1, |s| assert!(s.minimized, "found {s:?}")),
        user(1, How::Restore),
        look(1, |s| {
            assert!(!s.minimized, "found {s:?}");
            assert!(!s.maximized, "found {s:?}");
            assert!((s.corner.0 - 150.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 80.0).abs() < 1.0, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
        }),
        look(2, |s| {
            assert!(!s.minimized, "found {s:?}");
            assert!(!s.maximized, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
            assert!((s.corner.0 - 800.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 200.0).abs() < 1.0, "found {s:?}");
        }),
    ]);
}

#[test]
fn early_last_size_and_position_after_minimized_restore_count() {
    early(vec![
        (1, Act::Minimized(true)),
        (1, Act::Size(480.0, 380.0)),
        (1, Act::Position(640.0, 480.0)),
        (1, Act::Minimized(false)),
        (1, Act::Size(260.0, 190.0)),
        (1, Act::Position(111.0, 222.0)),
    ], vec![
        look(1, |s| {
            assert!(!s.minimized, "found {s:?}");
            assert!(near(s.page, (260.0, 190.0)), "found {s:?}");
            assert!((s.corner.0 - 111.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 222.0).abs() < 1.0, "found {s:?}");
        }),
        look(2, |s| {
            assert!(!s.minimized, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
            assert!((s.corner.0 - 800.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 200.0).abs() < 1.0, "found {s:?}");
        }),
    ]);
}

#[test]
fn early_size_and_position_while_minimized_then_minimized_again_waits() {
    early(vec![
        (1, Act::Minimized(true)),
        (1, Act::Size(470.0, 370.0)),
        (1, Act::Position(610.0, 450.0)),
        (1, Act::Minimized(false)),
        (1, Act::Minimized(true)),
    ], vec![
        look(1, |s| assert!(s.minimized, "found {s:?}")),
        act(1, Act::Minimized(false)),
        look(1, |s| {
            assert!(!s.minimized, "found {s:?}");
            assert!(near(s.page, (470.0, 370.0)), "found {s:?}");
            assert!((s.corner.0 - 610.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 450.0).abs() < 1.0, "found {s:?}");
        }),
        look(2, |s| {
            assert!(!s.minimized, "found {s:?}");
            assert!(near(s.page, (400.0, 300.0)), "found {s:?}");
            assert!((s.corner.0 - 800.0).abs() < 1.0, "found {s:?}");
            assert!((s.corner.1 - 200.0).abs() < 1.0, "found {s:?}");
        }),
    ]);
}
