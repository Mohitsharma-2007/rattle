//! Plural forms: which of a language's forms goes with a number.
//!
//! English writes "1 file" and "2 files"; Polish has three forms, Arabic six,
//! Japanese one. `Plural::of` picks among the six categories that Unicode's
//! CLDR gives a language's whole and decimal numbers (its cardinal rules; not
//! "1st, 2nd"), and `Catalog::plural` finds the message for it.
//!
//! The number is read as it is written, since that is what counts: in English
//! it is "1 star" but "1.0 stars". Pass a string to keep a trailing zero.
//! Every digit is read, so no number is too long.
//!
//! `tests/plural.rs` compares every language named here with the answers of
//! another implementation of CLDR.
//!
//! The rules are those of CLDR 48: Unicode License v3, Copyright © 1991-2025
//! Unicode, Inc. The license is in
//! `rattle/library/core/src/third_party/unicode`.

use super::{Catalog, interpolate, language, lookup, normalize_locale};
use std::fmt::Display;

/// A plural category. The names are CLDR's, and are only names: Latvian uses
/// `Zero` for 10 and Russian uses `One` for 21.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plural {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

use Plural::{Few, Many, One, Other, Two, Zero};

impl Plural {
    /// The category of `number` in the language of `locale`. `Other` when the
    /// language is not known here, or `number` is not written in digits.
    pub fn of(locale: &str, number: impl Display) -> Plural {
        match Number::read(&number.to_string()) {
            Some(number) => category(&normalize_locale(locale), &number),
            None => Other,
        }
    }

    /// The last part of a message's key: `one` in `files.one`.
    pub fn name(self) -> &'static str {
        match self {
            Zero => "zero",
            One => "one",
            Two => "two",
            Few => "few",
            Many => "many",
            Other => "other",
        }
    }
}

impl Catalog {
    /// The message for `number` of something: of `files.one`, `files.few`,
    /// `files.other` and so on for the key `files`, the one that the language
    /// uses. When a translation lacks that form, its `other` is taken before
    /// the fallback locale is asked, and the fallback locale is asked by its
    /// own rules. `None` when none has either.
    pub fn plural(&self, locale: &str, key: &str, number: impl Display) -> Option<&str> {
        let number = number.to_string();
        let requested = normalize_locale(locale);
        for rules in [requested.as_str(), self.fallback.as_str()] {
            let form = format!("{key}.{}", Plural::of(rules, &number).name());
            let other = format!("{key}.{}", Other.name());
            for candidate in [Some(rules), language(rules)].into_iter().flatten() {
                for key in [&form, &other] {
                    if let Some(message) = lookup(&self.messages, candidate, key) {
                        return Some(message);
                    }
                }
            }
        }
        None
    }

    /// The message that [`Self::plural`] finds for `number`, with its
    /// placeholders filled as [`Self::format`] does. `{number}` is the
    /// number as given, unless `values` has a `number` of its own, such as
    /// one written with the language's separators. Without a message, `key`
    /// stands in for it.
    pub fn format_plural(&self, locale: &str, key: &str, number: impl Display, values: &[(&str, &str)]) -> String {
        let number = number.to_string();
        let message = self.plural(locale, key, &number).unwrap_or(key);
        interpolate(message, &[values, &[("number", number.as_str())]].concat())
    }
}

/// What the rules ask of a number, without its sign.
struct Number {
    /// The last six digits of the whole part.
    end: u32,
    /// Whether the whole part has more digits than those.
    long: bool,
    /// How many digits follow the point.
    places: usize,
    /// The last two of them, as a number.
    fraction: u32,
    /// The last two of them when trailing zeros are left out.
    trimmed: u32,
    /// Whether the number is whole, however it is written: 1.0 is.
    whole: bool,
    /// Whether the digits after the point are a 1 after any zeros: 0.01.
    unit: bool,
}

impl Number {
    fn read(text: &str) -> Option<Number> {
        let text = text.trim();
        let text = text.strip_prefix(['-', '+']).unwrap_or(text);
        let (before, after) = text.split_once('.').unwrap_or((text, ""));
        let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
        if before.is_empty() || !digits(before) || !digits(after) {
            return None;
        }
        let before = before.trim_start_matches('0');
        let trimmed = after.trim_end_matches('0');
        Some(Number {
            end: last(before, 6),
            long: before.len() > 6,
            places: after.len(),
            fraction: last(after, 2),
            trimmed: last(trimmed, 2),
            whole: trimmed.is_empty(),
            unit: after.trim_start_matches('0') == "1",
        })
    }

    /// The whole part is one of `from..=to`.
    fn part(&self, from: u32, to: u32) -> bool {
        !self.long && from <= self.end && self.end <= to
    }

    /// The number itself is one of the whole numbers `from..=to`.
    fn is(&self, from: u32, to: u32) -> bool {
        self.whole && self.part(from, to)
    }

    /// A million, or millions, with nothing after the point.
    fn millions(&self) -> bool {
        self.places == 0 && self.end == 0 && self.long
    }
}

/// The last `count` digits of `digits`, as a number.
fn last(digits: &str, count: usize) -> u32 {
    digits[digits.len().saturating_sub(count)..].bytes().fold(0, |sum, b| sum * 10 + u32::from(b - b'0'))
}

/// CLDR's rules, by language. `locale` is normalized.
fn category(locale: &str, x: &Number) -> Plural {
    let exact = x.places == 0;
    let ten = x.end % 10;
    let hundred = x.end % 100;
    let teen = (11..=14).contains(&hundred);
    // The form of the first condition that holds; `Other` when none does.
    let pick = |forms: &[(bool, Plural)]| forms.iter().find(|(holds, _)| *holds).map_or(Other, |(_, form)| *form);
    match if locale == "pt-pt" { locale } else { locale.split('-').next().unwrap_or("") } {
        "ast" | "de" | "en" | "et" | "fi" | "fy" | "gl" | "ia" | "ie" | "io" | "lij" | "nl" | "sc" | "sv" | "sw"
        | "ur" | "yi" => pick(&[(exact && x.part(1, 1), One)]),

        "af" | "an" | "asa" | "az" | "bal" | "bem" | "bez" | "bg" | "brx" | "ce" | "cgg" | "chr" | "ckb" | "dv"
        | "ee" | "el" | "eo" | "eu" | "fo" | "fur" | "gsw" | "ha" | "haw" | "hu" | "jgo" | "jmc" | "ka" | "kaj"
        | "kcg" | "kk" | "kkj" | "kl" | "ks" | "ksb" | "ku" | "ky" | "lb" | "lg" | "mas" | "mgo" | "ml" | "mn"
        | "mr" | "nah" | "nb" | "nd" | "ne" | "nn" | "nnh" | "no" | "nr" | "ny" | "nyn" | "om" | "or" | "os"
        | "pap" | "ps" | "rm" | "rof" | "rwk" | "saq" | "sd" | "sdh" | "seh" | "sn" | "so" | "sq" | "ss" | "ssy"
        | "st" | "syr" | "ta" | "te" | "teo" | "tig" | "tk" | "tn" | "tr" | "ts" | "ug" | "uz" | "ve" | "vo"
        | "vun" | "wae" | "xh" | "xog" => pick(&[(x.is(1, 1), One)]),

        "am" | "as" | "bn" | "doi" | "fa" | "gu" | "hi" | "kn" | "kok" | "pcm" | "zu" => {
            pick(&[(x.part(0, 0) || x.is(1, 1), One)])
        }
        "ak" | "bho" | "csw" | "guw" | "ln" | "mg" | "nso" | "pa" | "ti" | "wa" => pick(&[(x.is(0, 1), One)]),
        "ff" | "hy" | "kab" => pick(&[(x.part(0, 1), One)]),
        "si" => pick(&[(x.is(0, 1) || x.part(0, 0) && x.unit, One)]),
        "da" => pick(&[(x.is(1, 1) || !x.whole && x.part(0, 1), One)]),
        "tzm" => pick(&[(x.is(0, 1) || x.is(11, 99), One)]),

        "fr" | "pt" => pick(&[(x.part(0, 1), One), (x.millions(), Many)]),
        "ca" | "it" | "lld" | "scn" | "vec" | "pt-pt" => pick(&[(exact && x.part(1, 1), One), (x.millions(), Many)]),
        "es" => pick(&[(x.is(1, 1), One), (x.millions(), Many)]),

        "is" => pick(&[(
            if x.whole { ten == 1 && hundred != 11 } else { x.trimmed % 10 == 1 && x.trimmed != 11 },
            One,
        )]),
        "mk" => pick(&[(
            exact && ten == 1 && hundred != 11 || x.fraction % 10 == 1 && x.fraction != 11,
            One,
        )]),
        "ceb" | "fil" | "tl" => {
            let digit = if exact { ten } else { x.fraction % 10 };
            pick(&[(![4, 6, 9].contains(&digit), One)])
        }

        "iu" | "naq" | "sat" | "se" | "sma" | "smi" | "smj" | "smn" | "sms" => pick(&[(x.is(1, 1), One), (x.is(2, 2), Two)]),
        "he" | "iw" => pick(&[(if exact { x.part(1, 1) } else { x.part(0, 0) }, One), (exact && x.part(2, 2), Two)]),

        "blo" | "cv" | "ksh" => pick(&[(x.is(0, 0), Zero), (x.is(1, 1), One)]),
        "lag" => pick(&[(x.is(0, 0), Zero), (x.part(0, 1), One)]),
        "lv" | "prg" => {
            // The last digits decide: of the number, or of two decimals.
            let tens = (11..=19).contains(&x.fraction);
            pick(&[
                (x.whole && (ten == 0 || (11..=19).contains(&hundred)) || x.places == 2 && tens, Zero),
                (x.whole && ten == 1 || x.fraction % 10 == 1 && (x.places != 2 || !tens), One),
            ])
        }

        "bs" | "hr" | "sh" | "sr" => {
            let (ten, hundred) = if exact { (ten, hundred) } else { (x.fraction % 10, x.fraction) };
            let teen = (11..=14).contains(&hundred);
            pick(&[(ten == 1 && !teen, One), ((2..=4).contains(&ten) && !teen, Few)])
        }
        "cs" | "sk" => pick(&[(!exact, Many), (x.part(1, 1), One), (x.part(2, 4), Few)]),
        "mo" | "ro" => pick(&[
            (exact && x.part(1, 1), One),
            (!exact || x.is(0, 0) || (1..=19).contains(&hundred), Few),
        ]),
        "ru" | "uk" => pick(&[
            (!exact, Other),
            (ten == 1 && !teen, One),
            ((2..=4).contains(&ten) && !teen, Few),
            (true, Many),
        ]),
        "pl" => pick(&[
            (!exact, Other),
            (x.part(1, 1), One),
            ((2..=4).contains(&ten) && !teen, Few),
            (true, Many),
        ]),
        "be" => pick(&[
            (!x.whole, Other),
            (ten == 1 && !teen, One),
            ((2..=4).contains(&ten) && !teen, Few),
            (true, Many),
        ]),
        "lt" | "sgs" => {
            let teen = (11..=19).contains(&hundred);
            pick(&[
                (!x.whole, Many),
                (locale.starts_with("sgs") && x.is(2, 2), Two),
                (ten == 1 && !teen, One),
                (ten >= 2 && !teen, Few),
            ])
        }

        "dsb" | "hsb" | "sl" => {
            let slovenian = locale.starts_with("sl");
            let end = if exact { hundred } else { x.fraction };
            pick(&[
                (slovenian && !exact, Few),
                (end == 1, One),
                (end == 2, Two),
                ((3..=4).contains(&end), Few),
            ])
        }
        "ar" | "ars" => pick(&[
            (x.is(0, 0), Zero),
            (x.is(1, 1), One),
            (x.is(2, 2), Two),
            (x.whole && (3..=10).contains(&hundred), Few),
            (x.whole && hundred >= 11, Many),
        ]),
        "cy" => pick(&[
            (x.is(0, 0), Zero),
            (x.is(1, 1), One),
            (x.is(2, 2), Two),
            (x.is(3, 3), Few),
            (x.is(6, 6), Many),
        ]),
        "ga" => pick(&[(x.is(1, 1), One), (x.is(2, 2), Two), (x.is(3, 6), Few), (x.is(7, 10), Many)]),
        "gd" => pick(&[
            (x.is(1, 1) || x.is(11, 11), One),
            (x.is(2, 2) || x.is(12, 12), Two),
            (x.is(3, 19), Few),
        ]),
        "gv" => pick(&[
            (!exact, Many),
            (ten == 1, One),
            (ten == 2, Two),
            (hundred % 20 == 0, Few),
        ]),
        "mt" => pick(&[
            (x.is(1, 1), One),
            (x.is(2, 2), Two),
            (x.is(0, 0) || x.whole && (3..=10).contains(&hundred), Few),
            (x.whole && (11..=19).contains(&hundred), Many),
        ]),
        "shi" => pick(&[(x.part(0, 0) || x.is(1, 1), One), (x.is(2, 10), Few)]),
        "br" => {
            let odd = [1, 7, 9].contains(&(hundred / 10));
            pick(&[
                (!x.whole, Other),
                (ten == 1 && !odd, One),
                (ten == 2 && !odd, Two),
                ([3, 4, 9].contains(&ten) && !odd, Few),
                (x.end == 0 && x.long, Many),
            ])
        }
        "kw" => {
            let thousands = x.end % 100_000 / 1000;
            let round = x.end % 1000 == 0 && ((1..=20).contains(&thousands) || [40, 60, 80].contains(&thousands));
            pick(&[
                (!x.whole, Other),
                (x.is(0, 0), Zero),
                (x.is(1, 1), One),
                (hundred % 20 == 2 || round || x.end == 100_000, Two),
                (hundred % 20 == 3, Few),
                (hundred % 20 == 1, Many),
            ])
        }
        // One form for every number (Japanese, Chinese, Thai and others), or a
        // language that CLDR has no rules for.
        _ => Other,
    }
}
