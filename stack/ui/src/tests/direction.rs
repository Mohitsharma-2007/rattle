use crate::i18n::TextDirection::{self, LeftToRight, RightToLeft};

#[test]
fn a_locale_runs_by_its_script_and_else_by_its_language() {
    for locale in ["ar", "AR_eg", "he-IL", "iw", "fa", "ur-PK", "yi", "ckb", "az-Arab", "pa-arab-PK", "ff-Adlm", " he "] {
        assert_eq!(TextDirection::of(locale), RightToLeft, "{locale}");
    }
    for locale in ["en", "fr-CA", "zh-Hant-TW", "ur-Latn", "ks-Deva-IN", "arn", "", "-", "en-ar"] {
        assert_eq!(TextDirection::of(locale), LeftToRight, "{locale}");
    }
}

#[test]
fn settings_in_a_locale_are_no_script() {
    assert_eq!(TextDirection::of("en-u-nu-arab"), LeftToRight, "only the digits are Arabic");
    assert_eq!(TextDirection::of("ar-EG-u-nu-latn"), RightToLeft, "only the digits are Latin");
    assert_eq!(TextDirection::of("en-x-hebr"), LeftToRight, "a private name");
}

#[test]
fn a_direction_names_the_attribute_and_counts_from_where_lines_start() {
    assert_eq!((LeftToRight.as_str(), RightToLeft.as_str()), ("ltr", "rtl"));
    assert_eq!(LeftToRight.from_start(30.0, 400.0), 30.0);
    assert_eq!(RightToLeft.from_start(30.0, 400.0), 370.0);
}
