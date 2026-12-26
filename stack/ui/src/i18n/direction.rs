//! Which way a locale's text runs, and what follows from it for a layout.

use super::normalize_locale;

/// The way a line of text runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextDirection {
    LeftToRight,
    RightToLeft,
}

/// The languages usually written from right to left.
const LANGUAGES: [&str; 17] = [
    "ar", "arc", "ckb", "dv", "fa", "he", "iw", "ji", "ks", "nqo", "ps", "sd", "syr", "ug", "ur", "ydd", "yi",
];

/// The scripts written from right to left, by the names a locale has for them.
const SCRIPTS: [&str; 11] =
    ["adlm", "arab", "aran", "hebr", "mand", "mend", "nkoo", "rohg", "samr", "syrc", "thaa"];

impl TextDirection {
    /// The way `locale` is written: by its script if it names one, as
    /// `az-Arab` and `ur-Latn` do, and otherwise by its language. A locale
    /// that is not known runs from left to right.
    pub fn of(locale: &str) -> TextDirection {
        let locale = normalize_locale(locale);
        let mut parts = locale.split('-');
        let language = parts.next().unwrap_or("");
        // After a part of one letter come settings, such as the digits to use.
        let script = parts
            .take_while(|part| part.len() > 1)
            .find(|part| part.len() == 4 && part.bytes().all(|byte| byte.is_ascii_alphabetic()));
        let right_to_left = match script {
            Some(script) => SCRIPTS.contains(&script),
            None => LANGUAGES.contains(&language),
        };
        if right_to_left { TextDirection::RightToLeft } else { TextDirection::LeftToRight }
    }

    /// The value for the `dir` attribute of the page or of a part in another
    /// language: `ltr` or `rtl`.
    pub fn as_str(self) -> &'static str {
        match self {
            TextDirection::LeftToRight => "ltr",
            TextDirection::RightToLeft => "rtl",
        }
    }

    /// How far `x`, counted from the left, is from the side where lines
    /// start, in something `width` wide.
    pub fn from_start(self, x: f64, width: f64) -> f64 {
        match self {
            TextDirection::LeftToRight => x,
            TextDirection::RightToLeft => width - x,
        }
    }
}
