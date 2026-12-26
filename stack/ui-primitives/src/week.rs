//! The day a week starts on, which a calendar puts first: Monday in most
//! of the world, Sunday, Saturday or Friday in the places listed here.
//!
//! The lists are those of CLDR 48: Unicode License v3, Copyright © 1991-2025
//! Unicode, Inc. The license is in
//! `rattle/library/core/src/third_party/unicode`.

use datetime::calendar::Weekday;

const SUNDAY: &str = "AG AS BD BR BS BT BW BZ CA CO DM DO ET GT GU HK HN ID IL IN IS JM JP KE KH KR LA MH \
MM MO MT MX MZ NI NP PA PE PH PK PR PT PY SA SG SV TH TT TW UM US VE VI WS YE ZA ZW";
const SATURDAY: &str = "AF BH DJ DZ EG IQ IR JO KW LY OM QA SD SY";
const FRIDAY: &str = "MV";

/// Languages mostly read in one of the places above, for a locale that
/// names no place.
const SUNDAY_LANGUAGES: &str = "aa af am as bn ch cr dz en fil gn gu he hi id ik in is iu iw ja jv ki km kn ko \
ks lo mh ml mr mt my nd ne nr nv oj om or pa pt qu sa sd sm sn ss st su ta te th ti tl tn ts ur ve xh yue zu";
const SATURDAY_LANGUAGES: &str = "ae ar ckb fa ps";
const FRIDAY_LANGUAGES: &str = "dv";

fn lists(list: &str, name: &str) -> bool {
    list.split(' ').any(|entry| entry == name)
}

/// The first day of the week for a locale such as `pt-BR`, `ar` or
/// `zh-Hant-TW`, with `-` or `_` between its parts, in any case.
pub fn first_day(locale: &str) -> Weekday {
    let mut parts = locale.split(['-', '_']);
    let language = parts.next().unwrap_or("").to_ascii_lowercase();
    let mut parts = parts.peekable();
    let traditional = parts.next_if(|part| part.len() == 4).is_some_and(|part| part.eq_ignore_ascii_case("Hant"));
    // The place comes next: two letters, or three digits for a larger area.
    let place = parts.next().filter(|part| matches!(part.len(), 2 | 3)).map(str::to_ascii_uppercase);
    let of = |sunday: &str, saturday: &str, friday: &str, name: &str| {
        if lists(sunday, name) {
            Weekday::Sunday
        } else if lists(saturday, name) {
            Weekday::Saturday
        } else if lists(friday, name) {
            Weekday::Friday
        } else {
            Weekday::Monday
        }
    };
    match place {
        Some(place) => of(SUNDAY, SATURDAY, FRIDAY, &place),
        // Traditional Chinese alone is read as Taiwan's.
        None if traditional && language == "zh" => Weekday::Sunday,
        None => of(SUNDAY_LANGUAGES, SATURDAY_LANGUAGES, FRIDAY_LANGUAGES, &language),
    }
}
