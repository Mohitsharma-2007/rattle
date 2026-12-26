use super::{attr, role_attr, with_role};
use crate::progress::Progress;
use ui::a11y::Role;

#[test]
fn values_are_clamped_into_the_range_and_a_max_below_the_min_is_the_min() {
    assert_eq!(Progress::new(0, 100, -5).value(), Some(0), "below the range: the minimum");
    assert_eq!(Progress::new(0, 100, 150).value(), Some(100), "above the range: the maximum");
    let mut progress = Progress::new(10, 20, 12);
    assert_eq!(progress.set(9), 10);
    assert_eq!(progress.set(21), 20);
    assert_eq!(progress.set(15), 15);
    let reversed = Progress::new(100, 10, 50);
    assert_eq!((reversed.min(), reversed.max(), reversed.value()), (100, 100, Some(100)));
    let equal = Progress::new(5, 5, 9);
    assert_eq!((equal.min(), equal.max(), equal.value()), (5, 5, Some(5)));
    let mut after = Progress::new(0, 100, 5);
    after.clear();
    assert_eq!(after.value(), None);
    assert_eq!(after.set(42), 42, "set works after clear");
    let wide = Progress::new(i64::MIN, i64::MAX, 0);
    assert_eq!(wide.value(), Some(0), "the full range needs no arithmetic");
}

#[test]
fn an_indeterminate_bar_has_no_value_until_one_is_set() {
    let mut progress = Progress::indeterminate(0, 10);
    assert_eq!(progress.value(), None);
    let view = progress.view("Upload", None).unwrap();
    let found = with_role(&view, Role::ProgressBar);
    assert_eq!(found.len(), 1);
    let read = |name| role_attr(&view, Role::ProgressBar, name);
    assert_eq!(read("aria-valuenow"), None);
    assert_eq!((read("aria-valuemin"), read("aria-valuemax")), (Some("0".into()), Some("10".into())));
    assert_eq!(attr(&view, &found[0].path, "data-state").as_deref(), Some("indeterminate"));
    assert_eq!(progress.set(4), 4);
    assert_eq!(progress.value(), Some(4));
    let set = progress.view("Upload", None).unwrap();
    assert_eq!(role_attr(&set, Role::ProgressBar, "aria-valuenow").as_deref(), Some("4"));
    assert_eq!(attr(&set, &with_role(&set, Role::ProgressBar)[0].path, "data-state").as_deref(), Some("determinate"));
    progress.clear();
    assert_eq!(progress.value(), None, "clear goes back to indeterminate");
    let named = progress.view("Upload", Some("4 of 10")).unwrap();
    let read = |name| role_attr(&named, Role::ProgressBar, name);
    assert_eq!(read("aria-valuetext").as_deref(), Some("4 of 10"), "value text is independent of the value");
    assert_eq!(read("aria-valuenow"), None);
}

#[test]
fn the_tree_has_a_named_progressbar_with_its_range_and_value() {
    let view = Progress::new(0, 100, 40).view("Upload", Some("40%")).unwrap();
    let found = with_role(&view, Role::ProgressBar);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "Upload");
    let read = |name| role_attr(&view, Role::ProgressBar, name);
    assert_eq!((read("aria-valuemin"), read("aria-valuemax")), (Some("0".into()), Some("100".into())));
    assert_eq!(read("aria-valuenow").as_deref(), Some("40"));
    assert_eq!(read("aria-valuetext").as_deref(), Some("40%"));
    assert_eq!(attr(&view, &found[0].path, "data-part").as_deref(), Some("progress"));
    assert_eq!(attr(&view, &found[0].path, "data-state").as_deref(), Some("determinate"));
    assert!(ui::a11y::focus_order(&view).is_empty(), "read-only, never a tab stop");
    let equal = Progress::new(7, 7, 7).view("Done", None).unwrap();
    let read = |name| role_attr(&equal, Role::ProgressBar, name);
    assert_eq!(
        (read("aria-valuemin"), read("aria-valuemax"), read("aria-valuenow")),
        (Some("7".into()), Some("7".into()), Some("7".into()))
    );
    assert_eq!(read("aria-valuetext"), None);
    let unnamed = Progress::new(0, 1, 0).view("", None).unwrap();
    assert_eq!(role_attr(&unnamed, Role::ProgressBar, "aria-label").as_deref(), Some(""), "an empty label still builds");
}
