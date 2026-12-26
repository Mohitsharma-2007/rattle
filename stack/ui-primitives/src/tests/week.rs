use crate::week::first_day;
use datetime::calendar::Weekday::{Friday, Monday, Saturday, Sunday};

#[test]
fn the_place_decides_then_the_language() {
    for (locale, day) in [
        ("de-DE", Monday),
        ("en-GB", Monday),
        ("en-US", Sunday),
        ("en", Sunday),
        ("pt-BR", Sunday),
        ("ar", Saturday),
        ("ar-MA", Monday),
        ("fa_IR", Saturday),
        ("DV-mv", Friday),
        ("dv", Friday),
        ("fil", Sunday),
        ("zh", Monday),
        ("zh-Hant", Sunday),
        ("zh-Hans-SG", Sunday),
        ("zh-Hant-TW", Sunday),
        ("sr-Latn", Monday),
        ("en-001", Monday),
        ("ja-u-ca-japanese", Sunday),
        ("", Monday),
        ("xx", Monday),
    ] {
        assert_eq!(first_day(locale), day, "{locale:?}");
    }
}
