use super::windows_kit::*;

#[test]
fn dark_opposite_of_system_goes_to_one_window_only() {
    run_windows(true, vec![
        act(1, Act::Dark(Some(!system_dark()))),
        look(1, |s| assert!(s.dark_page == !system_dark() &&
            s.dark_bar == !system_dark() && s.changes >= 1, "found {s:?}")),
        look(2, |s| assert!(s.dark_page == system_dark() &&
            s.dark_bar == system_dark() && s.changes == 0, "found {s:?}")),
    ]);
}

#[test]
fn dark_none_follows_system_after_an_opposite() {
    run_windows(true, vec![
        act(1, Act::Dark(Some(!system_dark()))),
        look(1, |s| assert!(s.dark_page == !system_dark() &&
            s.dark_bar == !system_dark() && s.changes >= 1, "found {s:?}")),
        act(1, Act::Dark(None)),
        look(1, |s| assert!(s.dark_page == system_dark() &&
            s.dark_bar == system_dark() && s.changes >= 2, "found {s:?}")),
        look(2, |s| assert!(s.dark_page == system_dark() &&
            s.dark_bar == system_dark() && s.changes == 0, "found {s:?}")),
    ]);
}

#[test]
fn dark_holds_after_reload_and_on_a_new_page() {
    run_windows(true, vec![
        act(1, Act::Dark(Some(!system_dark()))),
        look(1, |s| assert!(s.dark_page == !system_dark() && s.dark_bar == !system_dark(), "found {s:?}")),
        user(1, How::Reload),
        look(1, |s| assert!(s.dark_page == !system_dark() && s.dark_bar == !system_dark(), "found {s:?}")),
        user(1, How::NextPage),
        look(1, |s| assert!(s.dark_page == !system_dark() && s.dark_bar == !system_dark(), "found {s:?}")),
        look(2, |s| assert!(s.dark_page == system_dark() && s.dark_bar == system_dark(), "found {s:?}")),
    ]);
}

#[test]
fn early_dark_is_not_lost_before_the_page() {
    let want = !system_dark();
    early(vec![(1, Act::Dark(Some(want)))], vec![
        look(1, move |s| assert!(s.dark_page == want && s.dark_bar == want, "found {s:?}")),
        look(2, |s| assert!(s.dark_page == system_dark() && s.dark_bar == system_dark(), "found {s:?}")),
    ]);
}

#[test]
fn early_zoom_is_not_lost_before_the_page() {
    early(vec![(1, Act::Zoom(2.0))], vec![
        look(1, |s| assert!(near(s.inner, (200.0, 150.0)), "found {s:?}")),
        look(2, |s| assert!(near(s.inner, (400.0, 300.0)), "found {s:?}")),
    ]);
}

#[test]
fn early_full_screen_is_not_lost_and_comes_back_to_the_start() {
    early(vec![(1, Act::FullScreen(true))], vec![
        look(1, |s| assert!(s.fills_screen && !s.framed, "found {s:?}")),
        look(2, |s| assert!(!s.fills_screen && s.framed, "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)) &&
            near(s.corner, (300.0, 200.0)) && !s.fills_screen &&
            s.framed && !s.maximized, "found {s:?}")),
        look(2, |s| assert!(!s.fills_screen && s.framed && near(s.page, (400.0, 300.0)), "found {s:?}")),
    ]);
}

#[test]
fn full_screen_fills_and_comes_back_with_the_same_place_and_size() {
    run_windows(true, vec![
        act(1, Act::FullScreen(true)),
        look(1, |s| assert!(s.fills_screen && !s.framed && s.page.0 > 400.0 && s.page.1 > 300.0, "found {s:?}")),
        look(2, |s| assert!(!s.fills_screen && s.framed && near(s.page, (400.0, 300.0)), "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)) &&
            near(s.corner, (300.0, 200.0)) && !s.fills_screen &&
            s.framed && !s.maximized, "found {s:?}")),
        look(2, |s| assert!(!s.fills_screen && s.framed && near(s.corner, (800.0, 200.0)), "found {s:?}")),
    ]);
}

#[test]
fn full_screen_comes_back_maximized_when_it_was_maximized() {
    run_windows(true, vec![
        user(1, How::Maximize),
        look(1, |s| assert!(s.maximized, "found {s:?}")),
        act(1, Act::FullScreen(true)),
        look(1, |s| assert!(s.fills_screen && !s.framed, "found {s:?}")),
        look(2, |s| assert!(!s.fills_screen && !s.maximized, "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, |s| assert!(s.maximized && !s.fills_screen && s.framed, "found {s:?}")),
        look(2, |s| assert!(!s.fills_screen && !s.maximized, "found {s:?}")),
    ]);
}

#[test]
fn size_while_full_screen_waits_until_full_screen_ends() {
    run_windows(true, vec![
        act(1, Act::FullScreen(true)),
        act(1, Act::Size(500.0, 400.0)),
        look(1, |s| assert!(s.fills_screen && !s.framed, "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, |s| assert!(near(s.page, (500.0, 400.0)) &&
            near(s.corner, (300.0, 200.0)) && !s.fills_screen && s.framed, "found {s:?}")),
        look(2, |s| assert!(!s.fills_screen && near(s.page, (400.0, 300.0)), "found {s:?}")),
    ]);
}

#[test]
fn position_while_full_screen_waits_until_full_screen_ends() {
    run_windows(true, vec![
        act(1, Act::FullScreen(true)),
        act(1, Act::Position(100.0, 100.0)),
        look(1, |s| assert!(s.fills_screen && !s.framed, "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, |s| assert!(near(s.corner, (100.0, 100.0)) &&
            near(s.page, (400.0, 300.0)) && !s.fills_screen && s.framed, "found {s:?}")),
        look(2, |s| assert!(!s.fills_screen && near(s.corner, (800.0, 200.0)), "found {s:?}")),
    ]);
}

#[test]
fn full_screen_does_not_bring_the_window_to_the_front() {
    let before_front = std::sync::Arc::new(std::sync::Mutex::new(false));
    let before_front_first = before_front.clone();
    run_windows(true, vec![
        look(1, move |s| { *before_front_first.lock().unwrap() = s.in_front; }),
        act(1, Act::FullScreen(true)),
        look(1, move |s| assert!(s.fills_screen && !s.framed &&
            s.in_front == *before_front.lock().unwrap(), "found {s:?}")),
        look(2, |s| assert!(!s.fills_screen && s.framed, "found {s:?}")),
    ]);
}

#[test]
fn minimized_and_brought_back_keeps_full_screen() {
    run_windows(true, vec![
        act(1, Act::FullScreen(true)),
        look(1, |s| assert!(s.fills_screen && !s.framed && !s.minimized, "found {s:?}")),
        act(1, Act::Minimized(true)),
        look(1, |s| assert!(s.minimized, "found {s:?}")),
        act(1, Act::Minimized(false)),
        look(1, |s| assert!(s.fills_screen && !s.framed && !s.minimized, "found {s:?}")),
        look(2, |s| assert!(!s.fills_screen && !s.minimized, "found {s:?}")),
    ]);
}

#[test]
fn hidden_window_stays_hidden_but_dark_and_zoom_work() {
    let want = !system_dark();
    run_windows(false, vec![
        act(1, Act::FullScreen(true)),
        act(1, Act::Minimized(true)),
        act(1, Act::Dark(Some(want))),
        act(1, Act::Zoom(2.0)),
        look(1, move |s| assert!(!s.shown && !s.fills_screen &&
            !s.minimized && s.dark_page == want && near(s.inner, (200.0, 150.0)), "found {s:?}")),
        look(2, |s| assert!(!s.shown && !s.fills_screen &&
            !s.minimized && s.dark_page == system_dark() && near(s.inner, (400.0, 300.0)), "found {s:?}")),
    ]);
}

#[test]
fn full_screen_twice_then_off_once_restores_the_start() {
    run_windows(true, vec![
        act(1, Act::FullScreen(true)),
        act(1, Act::FullScreen(true)),
        look(1, |s| assert!(s.fills_screen && !s.framed, "found {s:?}")),
        look(2, |s| assert!(!s.fills_screen && s.framed, "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)) &&
            near(s.corner, (300.0, 200.0)) && !s.fills_screen &&
            s.framed && !s.maximized, "found {s:?}")),
        look(2, |s| assert!(!s.fills_screen && s.framed && near(s.page, (400.0, 300.0)), "found {s:?}")),
    ]);
}

#[test]
fn full_screen_off_on_a_maximized_window_changes_nothing() {
    run_windows(true, vec![
        act(1, Act::FullScreen(true)),
        look(1, |s| assert!(s.fills_screen && !s.framed, "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)) &&
            near(s.corner, (300.0, 200.0)) && !s.fills_screen &&
            s.framed && !s.maximized, "found {s:?}")),
        user(1, How::Maximize),
        look(1, |s| assert!(s.maximized, "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, |s| assert!(s.maximized && !s.fills_screen && s.framed, "found {s:?}")),
    ]);
}

#[test]
fn size_while_full_screen_after_maximize_ends_not_maximized() {
    run_windows(true, vec![
        user(1, How::Maximize),
        look(1, |s| assert!(s.maximized, "found {s:?}")),
        act(1, Act::FullScreen(true)),
        act(1, Act::Size(500.0, 400.0)),
        look(1, |s| assert!(s.fills_screen && !s.framed, "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, |s| assert!(!s.maximized &&
            near(s.page, (500.0, 400.0)) && near(s.corner, (300.0, 200.0)) &&
            !s.fills_screen && s.framed, "found {s:?}")),
    ]);
}

#[test]
fn position_while_full_screen_after_maximize_ends_not_maximized() {
    run_windows(true, vec![
        user(1, How::Maximize),
        look(1, |s| assert!(s.maximized, "found {s:?}")),
        act(1, Act::FullScreen(true)),
        act(1, Act::Position(100.0, 100.0)),
        look(1, |s| assert!(s.fills_screen && !s.framed, "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, |s| assert!(!s.maximized &&
            near(s.corner, (100.0, 100.0)) && near(s.page, (400.0, 300.0)) &&
            !s.fills_screen && s.framed, "found {s:?}")),
    ]);
}

#[test]
fn child_stays_hidden_while_its_parent_is_minimized() {
    run_child(vec![
        act(2, Act::FullScreen(true)),
        look(2, |s| assert!(s.fills_screen && !s.framed && s.shown, "found {s:?}")),
        act(1, Act::Minimized(true)),
        look(2, |s| assert!(!s.shown && !s.minimized, "found {s:?}")),
        act(2, Act::FullScreen(false)),
        look(2, |s| assert!(!s.shown, "found {s:?}")),
        act(1, Act::Minimized(false)),
        look(2, |s| assert!(s.shown && s.framed &&
            near(s.page, (400.0, 300.0)) && near(s.corner, (800.0, 200.0)) &&
            !s.fills_screen, "found {s:?}")),
    ]);
}

#[test]
fn full_screen_is_no_larger_than_the_screen_with_a_large_smallest_size() {
    run_large(vec![
        act(1, Act::FullScreen(true)),
        look(1, |s| assert!(s.fills_screen && !s.framed, "found {s:?}")),
    ]);
}

#[test]
fn full_screen_moved_by_another_program_fills_the_screen_again() {
    run_windows(true, vec![
        act(1, Act::FullScreen(true)),
        look(1, |s| assert!(s.fills_screen && !s.framed, "found {s:?}")),
        user(1, How::MoveTo(60.0, 40.0)),
        look(1, |s| assert!(s.fills_screen && !s.framed &&
            near(s.corner, (0.0, 0.0)), "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)) &&
            near(s.corner, (300.0, 200.0)) && !s.fills_screen &&
            s.framed, "found {s:?}")),
    ]);
}

#[test]
fn position_on_another_screen_while_full_screen_fills_that_one() {
    let Some(other) = other_screen() else { return };
    let place = (other.0 + 100.0, other.1 + 100.0);
    run_windows(true, vec![
        act(1, Act::FullScreen(true)),
        act(1, Act::Position(place.0, place.1)),
        look(1, move |s| assert!(s.fills_screen && !s.framed && near(s.corner, other), "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, move |s| assert!(!s.fills_screen && s.framed && near(s.corner, place) &&
            near(s.page, (400.0, 300.0)), "found {s:?}")),
    ]);
}

#[test]
fn position_on_another_screen_while_minimized_and_full_screen_fills_that_one_later() {
    let Some(other) = other_screen() else { return };
    let place = (other.0 + 100.0, other.1 + 100.0);
    run_windows(true, vec![
        act(1, Act::FullScreen(true)),
        act(1, Act::Minimized(true)),
        act(1, Act::Position(place.0, place.1)),
        look(1, |s| assert!(s.minimized, "found {s:?}")),
        act(1, Act::Minimized(false)),
        look(1, move |s| assert!(s.fills_screen && !s.framed && near(s.corner, other), "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, move |s| assert!(!s.fills_screen && s.framed && near(s.corner, place) &&
            near(s.page, (400.0, 300.0)), "found {s:?}")),
    ]);
}

#[test]
fn position_on_another_screen_while_full_screen_after_maximize_ends_not_maximized() {
    let Some(other) = other_screen() else { return };
    let place = (other.0 + 100.0, other.1 + 100.0);
    run_windows(true, vec![
        user(1, How::Maximize),
        look(1, |s| assert!(s.maximized, "found {s:?}")),
        act(1, Act::FullScreen(true)),
        act(1, Act::Position(place.0, place.1)),
        look(1, move |s| assert!(s.fills_screen && !s.framed && near(s.corner, other), "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, move |s| assert!(!s.maximized && !s.fills_screen && s.framed && near(s.corner, place) &&
            near(s.page, (400.0, 300.0)), "found {s:?}")),
    ]);
}

#[test]
fn position_near_another_screen_while_full_screen_after_maximize_stays_on_this_one() {
    let Some(other) = other_screen().filter(|other| other.0 > 700.0) else { return };
    run_windows(true, vec![
        user(1, How::Maximize),
        look(1, |s| assert!(s.maximized, "found {s:?}")),
        act(1, Act::FullScreen(true)),
        act(1, Act::Position(other.0 - 600.0, 100.0)),
        look(1, |s| assert!(s.fills_screen && near(s.corner, (0.0, 0.0)), "found {s:?}")),
    ]);
}

#[test]
fn full_screen_that_the_user_moves_back_after_a_position_stays_there() {
    let Some(other) = other_screen() else { return };
    let place = (other.0 + 100.0, other.1 + 100.0);
    run_windows(true, vec![
        act(1, Act::FullScreen(true)),
        act(1, Act::Position(place.0, place.1)),
        look(1, move |s| assert!(s.fills_screen && near(s.corner, other), "found {s:?}")),
        user(1, How::MoveTo(0.0, 0.0)),
        look(1, |s| assert!(s.fills_screen && near(s.corner, (0.0, 0.0)), "found {s:?}")),
        look(1, |s| assert!(s.fills_screen && near(s.corner, (0.0, 0.0)), "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, move |s| assert!(!s.fills_screen && s.framed && near(s.corner, place), "found {s:?}")),
    ]);
}

#[test]
fn full_screen_maximized_by_another_program_comes_back_not_maximized() {
    run_windows(true, vec![
        act(1, Act::FullScreen(true)),
        user(1, How::Maximize),
        look(1, |s| assert!(s.maximized && s.fills_screen && !s.framed, "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, |s| assert!(!s.maximized && !s.fills_screen && s.framed &&
            near(s.corner, (300.0, 200.0)) && near(s.page, (400.0, 300.0)), "found {s:?}")),
    ]);
}

#[test]
fn full_screen_moved_to_another_screen_fills_that_one() {
    let Some(other) = other_screen() else { return };
    run_windows(true, vec![
        act(1, Act::FullScreen(true)),
        look(1, |s| assert!(s.fills_screen && !s.framed, "found {s:?}")),
        user(1, How::MoveTo(other.0, other.1)),
        look(1, move |s| assert!(s.fills_screen && !s.framed &&
            near(s.corner, other), "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)) &&
            near(s.corner, (300.0, 200.0)) && !s.fills_screen &&
            s.framed, "found {s:?}")),
    ]);
}

#[test]
fn leaving_full_screen_after_maximize_does_not_bring_the_window_to_the_front() {
    run_windows(true, vec![
        user(1, How::Maximize),
        act(1, Act::FullScreen(true)),
        look(1, |s| assert!(s.fills_screen, "found {s:?}")),
        act(2, Act::Focus),
        look(2, |s| assert!(s.in_front && s.uppermost, "found {s:?}")),
        act(1, Act::FullScreen(false)),
        look(1, |s| assert!(s.maximized && !s.fills_screen && !s.in_front, "found {s:?}")),
        look(2, |s| assert!(s.in_front && s.uppermost, "found {s:?}")),
    ]);
}
