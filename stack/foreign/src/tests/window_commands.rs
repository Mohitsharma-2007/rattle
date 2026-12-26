use super::windows_kit::*;

#[test]
fn a_new_title_goes_to_one_window_only() {
    run_windows(false, vec![
        act(1, Act::Title("new".to_owned())),
        look(1, |s| assert!(s.title == "new", "found {s:?}")),
        look(1, |s| assert!(!s.shown, "found {s:?}")),
        look(2, |s| assert!(s.title == "two", "found {s:?}")),
        look(2, |s| assert!(!s.shown, "found {s:?}")),
    ]);
}

#[test]
fn an_empty_title_replaces_the_old_one() {
    run_windows(false, vec![
        act(1, Act::Title("".to_owned())),
        look(1, |s| assert!(s.title == "", "found {s:?}")),
        look(1, |s| assert!(!s.shown, "found {s:?}")),
        look(2, |s| assert!(s.title == "two", "found {s:?}")),
    ]);
}

#[test]
fn a_title_with_letters_outside_ascii_goes_through() {
    run_windows(false, vec![
        act(2, Act::Title("Título ü ñ Café".to_owned())),
        look(2, |s| assert!(s.title == "Título ü ñ Café", "found {s:?}")),
        look(2, |s| assert!(!s.shown, "found {s:?}")),
        look(1, |s| assert!(s.title == "one", "found {s:?}")),
    ]);
}

#[test]
fn a_second_title_replaces_the_first_one() {
    run_windows(false, vec![
        act(1, Act::Title("first".to_owned())),
        look(1, |s| assert!(s.title == "first", "found {s:?}")),
        act(1, Act::Title("second".to_owned())),
        look(1, |s| assert!(s.title == "second", "found {s:?}")),
        look(2, |s| assert!(s.title == "two", "found {s:?}")),
    ]);
}

#[test]
fn zooming_in_makes_the_page_smaller_without_changing_the_window() {
    run_windows(false, vec![
        act(1, Act::Zoom(2.0)),
        look(1, |s| assert!(near(s.inner, (200.0, 150.0)), "found {s:?}")),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)), "found {s:?}")),
        look(1, |s| assert!(near(s.corner, (300.0, 200.0)), "found {s:?}")),
        look(1, |s| assert!(!s.shown, "found {s:?}")),
        look(2, |s| assert!(near(s.inner, (400.0, 300.0)), "found {s:?}")),
        look(2, |s| assert!(near(s.page, (400.0, 300.0)), "found {s:?}")),
    ]);
}

#[test]
fn zooming_out_makes_the_page_larger_without_changing_the_window() {
    run_windows(false, vec![
        act(2, Act::Zoom(0.5)),
        look(2, |s| assert!(near(s.inner, (800.0, 600.0)), "found {s:?}")),
        look(2, |s| assert!(near(s.page, (400.0, 300.0)), "found {s:?}")),
        look(2, |s| assert!(near(s.corner, (800.0, 200.0)), "found {s:?}")),
        look(1, |s| assert!(near(s.inner, (400.0, 300.0)), "found {s:?}")),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)), "found {s:?}")),
    ]);
}

#[test]
fn zooming_back_to_one_restores_the_page_size() {
    run_windows(false, vec![
        act(1, Act::Zoom(2.0)),
        look(1, |s| assert!(near(s.inner, (200.0, 150.0)), "found {s:?}")),
        act(1, Act::Zoom(1.0)),
        look(1, |s| assert!(near(s.inner, (400.0, 300.0)), "found {s:?}")),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)), "found {s:?}")),
        look(2, |s| assert!(near(s.inner, (400.0, 300.0)), "found {s:?}")),
    ]);
}

#[test]
fn zoom_stays_after_a_reload() {
    run_windows(false, vec![
        act(1, Act::Zoom(2.0)),
        user(1, How::Reload),
        look(1, |s| assert!(near(s.inner, (200.0, 150.0)), "found {s:?}")),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)), "found {s:?}")),
        look(2, |s| assert!(near(s.inner, (400.0, 300.0)), "found {s:?}")),
    ]);
}

#[test]
fn zoom_stays_on_a_new_page() {
    run_windows(false, vec![
        act(1, Act::Zoom(2.0)),
        user(1, How::NextPage),
        look(1, |s| assert!(near(s.inner, (200.0, 150.0)), "found {s:?}")),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)), "found {s:?}")),
        look(2, |s| assert!(near(s.inner, (400.0, 300.0)), "found {s:?}")),
    ]);
}

#[test]
fn minimizing_a_window_marks_only_it_minimized() {
    run_windows(true, vec![
        act(1, Act::Minimized(true)),
        look(1, |s| assert!(s.minimized, "found {s:?}")),
        look(2, |s| assert!(!s.minimized, "found {s:?}")),
        look(2, |s| assert!(!s.maximized, "found {s:?}")),
        look(2, |s| assert!(near(s.page, (400.0, 300.0)), "found {s:?}")),
        look(2, |s| assert!(near(s.corner, (800.0, 200.0)), "found {s:?}")),
    ]);
}

#[test]
fn restoring_a_minimized_window_brings_it_back_as_it_was() {
    run_windows(true, vec![
        act(1, Act::Minimized(true)),
        look(1, |s| assert!(s.minimized, "found {s:?}")),
        act(1, Act::Minimized(false)),
        look(1, |s| assert!(!s.minimized, "found {s:?}")),
        look(1, |s| assert!(!s.maximized, "found {s:?}")),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)), "found {s:?}")),
        look(1, |s| assert!(near(s.corner, (300.0, 200.0)), "found {s:?}")),
        look(1, |s| assert!(s.shown, "found {s:?}")),
        look(2, |s| assert!(!s.minimized, "found {s:?}")),
    ]);
}

#[test]
fn restoring_a_minimized_maximized_window_maximizes_it_again() {
    run_windows(true, vec![
        user(1, How::Maximize),
        look(1, |s| assert!(s.maximized, "found {s:?}")),
        act(1, Act::Minimized(true)),
        look(1, |s| assert!(s.minimized, "found {s:?}")),
        act(1, Act::Minimized(false)),
        look(1, |s| assert!(!s.minimized, "found {s:?}")),
        look(1, |s| assert!(s.maximized, "found {s:?}")),
        look(2, |s| assert!(!s.maximized, "found {s:?}")),
        look(2, |s| assert!(!s.minimized, "found {s:?}")),
    ]);
}

#[test]
fn minimizing_false_on_a_maximized_window_keeps_it_maximized() {
    run_windows(true, vec![
        user(1, How::Maximize),
        act(1, Act::Minimized(false)),
        look(1, |s| assert!(s.maximized, "found {s:?}")),
        look(1, |s| assert!(!s.minimized, "found {s:?}")),
        act(1, Act::Minimized(true)),
        look(1, |s| assert!(s.minimized, "found {s:?}")),
        act(1, Act::Minimized(false)),
        look(1, |s| assert!(!s.minimized, "found {s:?}")),
        look(1, |s| assert!(s.maximized, "found {s:?}")),
        look(2, |s| assert!(!s.maximized, "found {s:?}")),
        look(2, |s| assert!(!s.minimized, "found {s:?}")),
    ]);
}

#[test]
fn minimizing_false_on_a_normal_window_changes_nothing() {
    run_windows(true, vec![
        act(1, Act::Minimized(true)),
        look(1, |s| assert!(s.minimized, "found {s:?}")),
        act(1, Act::Minimized(false)),
        look(1, |s| assert!(!s.minimized, "found {s:?}")),
        look(1, |s| assert!(!s.maximized, "found {s:?}")),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)), "found {s:?}")),
        look(1, |s| assert!(near(s.corner, (300.0, 200.0)), "found {s:?}")),
        look(1, |s| assert!(s.shown, "found {s:?}")),
        act(1, Act::Minimized(false)),
        look(1, |s| assert!(!s.minimized, "found {s:?}")),
        look(1, |s| assert!(!s.maximized, "found {s:?}")),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)), "found {s:?}")),
        look(1, |s| assert!(near(s.corner, (300.0, 200.0)), "found {s:?}")),
        look(1, |s| assert!(s.shown, "found {s:?}")),
        look(2, |s| assert!(!s.minimized, "found {s:?}")),
    ]);
}

#[test]
fn on_top_puts_a_window_in_front_without_moving_it() {
    let before = std::rc::Rc::new(std::cell::Cell::new(false));
    let first = before.clone();
    run_windows(true, vec![
        look(1, move |s| first.set(s.in_front)),
        act(1, Act::OnTop(true)),
        look(1, move |s| assert!(s.on_top && s.in_front == before.get(), "found {s:?}")),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)), "found {s:?}")),
        look(1, |s| assert!(near(s.corner, (300.0, 200.0)), "found {s:?}")),
        look(1, |s| assert!(s.shown, "found {s:?}")),
        look(1, |s| assert!(!s.minimized, "found {s:?}")),
        look(1, |s| assert!(!s.maximized, "found {s:?}")),
        look(2, |s| assert!(!s.on_top, "found {s:?}")),
    ]);
}

#[test]
fn on_top_ends_when_turned_off_without_moving_the_window() {
    let before = std::rc::Rc::new(std::cell::Cell::new(false));
    let first = before.clone();
    let second = before.clone();
    run_windows(true, vec![
        look(1, move |s| first.set(s.in_front)),
        act(1, Act::OnTop(true)),
        look(1, move |s| assert!(s.on_top && s.in_front == second.get(), "found {s:?}")),
        act(1, Act::OnTop(false)),
        look(1, move |s| assert!(!s.on_top && s.in_front == before.get(), "found {s:?}")),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)), "found {s:?}")),
        look(1, |s| assert!(near(s.corner, (300.0, 200.0)), "found {s:?}")),
        look(1, |s| assert!(s.shown, "found {s:?}")),
        look(2, |s| assert!(!s.on_top, "found {s:?}")),
    ]);
}

#[test]
fn on_top_on_window_two_does_not_raise_window_one() {
    let before = std::rc::Rc::new(std::cell::Cell::new(false));
    let first = before.clone();
    run_windows(true, vec![
        look(2, move |s| first.set(s.in_front)),
        act(2, Act::OnTop(true)),
        look(2, move |s| assert!(s.on_top && s.in_front == before.get(), "found {s:?}")),
        look(2, |s| assert!(near(s.page, (400.0, 300.0)), "found {s:?}")),
        look(2, |s| assert!(near(s.corner, (800.0, 200.0)), "found {s:?}")),
        look(1, |s| assert!(!s.on_top, "found {s:?}")),
        look(1, |s| assert!(near(s.corner, (300.0, 200.0)), "found {s:?}")),
    ]);
}

#[test]
fn on_top_false_on_a_window_not_on_top_changes_nothing() {
    let before = std::rc::Rc::new(std::cell::Cell::new(false));
    let first = before.clone();
    let second = before.clone();
    let third = before.clone();
    run_windows(true, vec![
        look(1, move |s| first.set(s.in_front)),
        act(1, Act::OnTop(true)),
        look(1, move |s| assert!(s.on_top && s.in_front == second.get(), "found {s:?}")),
        act(1, Act::OnTop(false)),
        look(1, move |s| assert!(!s.on_top && s.in_front == third.get(), "found {s:?}")),
        act(1, Act::OnTop(false)),
        look(1, move |s| assert!(!s.on_top && s.in_front == before.get(), "found {s:?}")),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)), "found {s:?}")),
        look(1, |s| assert!(near(s.corner, (300.0, 200.0)), "found {s:?}")),
        look(1, |s| assert!(s.shown, "found {s:?}")),
        look(2, |s| assert!(!s.on_top, "found {s:?}")),
    ]);
}

#[test]
fn on_top_on_hidden_window_one_sets_on_top_without_showing_it() {
    let before = std::rc::Rc::new(std::cell::Cell::new(false));
    let first = before.clone();
    run_windows(false, vec![
        look(1, move |s| first.set(s.in_front)),
        act(1, Act::OnTop(true)),
        look(1, move |s| assert!(s.on_top && s.in_front == before.get(), "found {s:?}")),
        look(1, |s| assert!(!s.shown, "found {s:?}")),
        look(1, |s| assert!(near(s.page, (400.0, 300.0)), "found {s:?}")),
        look(1, |s| assert!(near(s.corner, (300.0, 200.0)), "found {s:?}")),
        look(2, |s| assert!(!s.on_top, "found {s:?}")),
        look(2, |s| assert!(!s.shown, "found {s:?}")),
    ]);
}

#[test]
fn on_top_off_on_hidden_window_two_ends_on_top_without_showing_it() {
    let before = std::rc::Rc::new(std::cell::Cell::new(false));
    let first = before.clone();
    let second = before.clone();
    run_windows(false, vec![
        look(2, move |s| first.set(s.in_front)),
        act(2, Act::OnTop(true)),
        look(2, move |s| assert!(s.on_top && s.in_front == second.get(), "found {s:?}")),
        look(2, |s| assert!(!s.shown, "found {s:?}")),
        act(2, Act::OnTop(false)),
        look(2, move |s| assert!(!s.on_top && s.in_front == before.get(), "found {s:?}")),
        look(2, |s| assert!(!s.shown, "found {s:?}")),
        look(2, |s| assert!(near(s.page, (400.0, 300.0)), "found {s:?}")),
        look(2, |s| assert!(near(s.corner, (800.0, 200.0)), "found {s:?}")),
        look(1, |s| assert!(!s.on_top, "found {s:?}")),
        look(1, |s| assert!(!s.shown, "found {s:?}")),
    ]);
}
