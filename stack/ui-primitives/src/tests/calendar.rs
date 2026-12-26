use super::{attr, nodes, with_role};
use crate::calendar::{Calendar, Words};
use crate::{Key, Reply, Target};
use datetime::calendar::{Date, Weekday};
use ui::a11y::{focus_order, A11yNode, Role};
use ui::element::Element;

pub(super) fn date(year: i64, month: u32, day: u32) -> Date {
    Date::new(year, month, day).unwrap()
}

pub(super) fn with_words<T>(run: impl FnOnce(&Words) -> T) -> T {
    let weekdays = [
        ("Su", "Sunday"),
        ("Mo", "Monday"),
        ("Tu", "Tuesday"),
        ("We", "Wednesday"),
        ("Th", "Thursday"),
        ("Fr", "Friday"),
        ("Sa", "Saturday"),
    ];
    let month = |year: i64, month: u32| format!("month {month} of {year}");
    let day = |day: Date| format!("{}/{}/{}", day.day(), day.month(), day.year());
    run(&Words { weekdays, month: &month, day: &day, previous: "Previous month", next: "Next month" })
}

fn view(calendar: &Calendar) -> Element {
    with_words(|words| calendar.view(date(2028, 2, 3), words)).unwrap()
}

fn role(shown: &Element, name: &str) -> Vec<A11yNode> {
    with_role(shown, Role::Other(name.to_string()))
}

/// Where each key takes a calendar that starts at `start`.
fn walk(start: Date, keys: &[Key]) -> Date {
    let mut calendar = Calendar::new("c", start, "de");
    for &key in keys {
        let reply = calendar.key(key);
        assert_eq!(reply, Reply::focus(Target::Item(calendar.focused().day() as usize - 1)), "{key:?}");
    }
    calendar.focused()
}

#[test]
fn arrows_move_by_day_and_week_across_months_and_leap_days() {
    assert_eq!(walk(date(2028, 2, 28), &[Key::Right]), date(2028, 2, 29), "a leap year");
    assert_eq!(walk(date(2027, 2, 28), &[Key::Right]), date(2027, 3, 1));
    assert_eq!(walk(date(2100, 2, 28), &[Key::Right]), date(2100, 3, 1), "no leap year");
    assert_eq!(walk(date(2028, 3, 1), &[Key::Left]), date(2028, 2, 29));
    assert_eq!(walk(date(2028, 12, 30), &[Key::Down]), date(2029, 1, 6));
    assert_eq!(walk(date(2028, 3, 7), &[Key::Up]), date(2028, 2, 29));
}

#[test]
fn page_keys_move_by_month_to_the_last_day_of_a_short_one() {
    assert_eq!(walk(date(2028, 1, 31), &[Key::PageDown]), date(2028, 2, 29));
    assert_eq!(walk(date(2027, 1, 31), &[Key::PageDown]), date(2027, 2, 28));
    assert_eq!(walk(date(2027, 5, 31), &[Key::PageUp]), date(2027, 4, 30));
    assert_eq!(walk(date(2027, 12, 15), &[Key::PageDown]), date(2028, 1, 15));
    assert_eq!(walk(date(2028, 1, 15), &[Key::PageUp]), date(2027, 12, 15));
    let mut calendar = Calendar::new("c", date(2028, 2, 29), "de");
    calendar.turn(-12);
    assert_eq!(calendar.focused(), date(2027, 2, 28), "a year earlier");
}

#[test]
fn the_week_starts_where_the_language_says() {
    // 1 February 2028 is a Tuesday.
    for (locale, first, blanks, home, end) in [
        ("de", "Monday", 1, date(2028, 2, 14), date(2028, 2, 20)),
        ("en-US", "Sunday", 2, date(2028, 2, 13), date(2028, 2, 19)),
        ("ar-EG", "Saturday", 3, date(2028, 2, 12), date(2028, 2, 18)),
    ] {
        let mut calendar = Calendar::new("c", date(2028, 2, 16), locale);
        let shown = view(&calendar);
        assert_eq!(with_role(&shown, Role::ColumnHeader)[0].name, first);
        let one = role(&shown, "gridcell").into_iter().find(|cell| cell.name == "1/2/2028").unwrap();
        assert_eq!(one.path.last(), Some(&blanks), "{locale}: under Tuesday");
        calendar.key(Key::Home);
        assert_eq!(calendar.focused(), home, "{locale}");
        calendar.key(Key::End);
        assert_eq!(calendar.focused(), end, "{locale}");
    }
}

#[test]
fn a_disabled_day_is_reached_but_not_chosen() {
    let mut calendar = Calendar::new("c", date(2028, 2, 4), "de")
        .closed_on(&[Weekday::Sunday])
        .without(&[date(2028, 2, 5)]);
    calendar.key(Key::Right);
    assert_eq!(calendar.focused(), date(2028, 2, 5));
    assert_eq!(calendar.key(Key::Enter), Reply::default(), "taken");
    calendar.key(Key::Right);
    assert_eq!(calendar.key(Key::Space), Reply::default(), "a Sunday");
    assert_eq!(calendar.chosen(), None);
    calendar.key(Key::Right);
    assert_eq!(calendar.key(Key::Enter), Reply { focus: Some(Target::Item(6)), chose: Some(6) });
    assert_eq!(calendar.chosen(), Some(date(2028, 2, 7)));
    assert_eq!(calendar.click(29), Reply::default(), "there is no 30 February");
    assert_eq!(calendar.click(28).chose, Some(28));
    assert_eq!(calendar.key(Key::Tab), Reply::default(), "Tab moves on");
}

#[test]
fn nothing_leaves_the_limits() {
    let mut calendar = Calendar::new("c", date(2030, 1, 1), "de").between(date(2028, 2, 10), date(2028, 3, 20));
    assert_eq!(calendar.focused(), date(2028, 3, 20), "the start too");
    calendar.key(Key::PageDown);
    assert_eq!(calendar.focused(), date(2028, 3, 20));
    calendar.turn(-1);
    calendar.turn(-1);
    assert_eq!(calendar.focused(), date(2028, 2, 10));
    calendar.key(Key::Left);
    assert_eq!(calendar.focused(), date(2028, 2, 10));
    assert_eq!(calendar.click(0), Reply::default(), "1 February is before the first day");
    let buttons = |calendar: &Calendar| {
        with_role(&view(calendar), Role::Button).iter().map(|button| button.states.disabled).collect::<Vec<_>>()
    };
    assert_eq!(buttons(&calendar), [true, false], "nothing before February");
    calendar.turn(1);
    assert_eq!(buttons(&calendar), [false, true], "nothing after March");
    let mut early = Calendar::new("c", date(1, 1, 1), "de");
    early.key(Key::PageUp);
    assert_eq!(early.focused(), date(1, 1, 1), "the first year");
}

#[test]
fn the_tree_is_a_named_grid_with_one_tab_stop_among_the_days() {
    let mut calendar = Calendar::new("c", date(2028, 2, 1), "de").without(&[date(2028, 2, 5)]);
    calendar.click(28);
    calendar.key(Key::Left);
    let shown = view(&calendar);
    assert_eq!(role(&shown, "grid")[0].name, "month 2 of 2028");
    let days = role(&shown, "gridcell");
    assert_eq!(days.len(), 29);
    assert_eq!((days[0].name.as_str(), days[28].name.as_str()), ("1/2/2028", "29/2/2028"));
    let which = |keep: &dyn Fn(&A11yNode) -> bool| -> Vec<usize> {
        days.iter().enumerate().filter(|(_, day)| keep(day)).map(|(at, _)| at + 1).collect()
    };
    assert_eq!(which(&|day| day.states.selected == Some(true)), [29]);
    assert_eq!(which(&|day| day.states.disabled), [5]);
    assert_eq!(which(&|day| attr(&shown, &day.path, "aria-current").as_deref() == Some("date")), [3], "today");
    let stops = focus_order(&shown);
    assert_eq!(stops.len(), 3, "two buttons and a day");
    assert_eq!(stops[2], days[27].path, "the focused day");
    assert_eq!(nodes(&shown).iter().filter(|node| node.role == Role::Row).count(), 6, "the weekdays and five weeks");
}
