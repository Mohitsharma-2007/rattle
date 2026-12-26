use crate::i18n::Catalog;
use crate::i18n::plural::Plural;

/// The numbers, then a line for each group of languages with the same rules:
/// their names, and a letter for each number. Made with `Intl.PluralRules` of
/// Node 24 (ICU 78, CLDR 48).
const REFERENCE: &str = include_str!("fixtures/plurals.txt");

#[test]
fn every_language_agrees_with_the_reference_on_every_number() {
    let mut lines = REFERENCE.lines();
    let numbers: Vec<&str> = lines.next().unwrap().split(' ').collect();
    let mut languages = 0;
    for line in lines {
        let (names, letters) = line.split_once('|').unwrap();
        assert_eq!(numbers.len(), letters.len(), "{names}");
        for name in names.split(' ') {
            languages += 1;
            for (number, letter) in numbers.iter().zip(letters.chars()) {
                let expected = match letter {
                    'z' => Plural::Zero,
                    '1' => Plural::One,
                    '2' => Plural::Two,
                    'f' => Plural::Few,
                    'm' => Plural::Many,
                    'o' => Plural::Other,
                    _ => panic!("{letter:?} in the reference"),
                };
                assert_eq!(Plural::of(name, number), expected, "{number} in {name}");
            }
        }
    }
    assert!(languages > 180, "only {languages} languages");
}

#[test]
fn a_number_is_read_as_it_is_written() {
    assert_eq!(Plural::of("en", 1), Plural::One);
    assert_eq!(Plural::of("EN_us", -1), Plural::One);
    assert_eq!(Plural::of("en", 1.0), Plural::One, "Rust writes this float as 1");
    assert_eq!(Plural::of("en", "1.0"), Plural::Other);
    assert_eq!(Plural::of("ru", "0021"), Plural::One);
    // Longer than any integer type, and still by its last digits.
    assert_eq!(Plural::of("ru", format!("{}21", "9".repeat(60))), Plural::One);
    assert_eq!(Plural::of("fr", format!("1{}", "0".repeat(60))), Plural::Many);
    assert_eq!(Plural::of("en", format!("1{}1", "0".repeat(60))), Plural::Other);
    for text in ["", "-", ".", ".5", "one", "1e6", "NaN", "inf", "1.2.3", "1,5", "--1", "\u{661}"] {
        assert_eq!(Plural::of("ru", text), Plural::Other, "{text:?}");
    }
    assert_eq!(Plural::of("xx", 1), Plural::Other);
    assert_eq!(Plural::of("", 1), Plural::Other);
}

fn files() -> Catalog {
    Catalog::new("en")
        .with("en", "files.one", "one file")
        .with("en", "files.other", "files")
        .with("en", "only.one", "just one")
        .with("pl", "files.one", "plik")
        .with("pl", "files.few", "pliki")
        .with("pl", "files.many", "plików")
        .with("ja", "files.other", "ファイル")
        .with("ru", "files.other", "файла")
}

#[test]
fn a_catalog_finds_the_form_that_the_language_uses() {
    let files = files();
    for (number, message) in [(1, "plik"), (3, "pliki"), (5, "plików"), (12, "plików"), (22, "pliki")] {
        assert_eq!(files.plural("pl-PL", "files", number), Some(message), "{number}");
    }
    assert_eq!(files.plural("ja", "files", 1), Some("ファイル"));
    assert_eq!(files.plural("ru", "files", 1), Some("файла"), "a missing form is not a reason to change language");
    // Polish has no form for decimals here, so English answers, by its rules.
    assert_eq!(files.plural("pl", "files", "1.5"), Some("files"));
    assert_eq!(files.plural("de", "files", 1), Some("one file"));
    assert_eq!(files.plural("ja", "only", 1), Some("just one"), "the fallback locale has its own rules");
    assert_eq!(files.plural("en", "only", 2), None);
    assert_eq!(files.plural("en", "folders", 1), None);
}

#[test]
fn a_plural_form_has_its_placeholders_filled() {
    let catalog = Catalog::new("en")
        .with("en", "files.one", "{number} file of {name}")
        .with("en", "files.other", "{number} files of {name}, {{as is}}")
        .with("pl", "files.few", "{name}: {number} pliki")
        .with("pl", "files.other", "{name}: {number} pliku");
    let ada = [("name", "Ada {number}")];
    assert_eq!(catalog.format_plural("en", "files", 1, &ada), "1 file of Ada {number}");
    assert_eq!(catalog.format_plural("en", "files", 5, &ada), "5 files of Ada {number}, {as is}");
    assert_eq!(catalog.format_plural("pl-PL", "files", 3, &ada), "Ada {number}: 3 pliki");
    assert_eq!(catalog.format_plural("pl", "files", "1.50", &[]), "{name}: 1.50 pliku");
    // The form goes with the number, the text with what the page shows for it.
    let shown = [("number", "1,234"), ("name", "Ada")];
    assert_eq!(catalog.format_plural("en", "files", 1234, &shown), "1,234 files of Ada, {as is}");
    assert_eq!(catalog.format_plural("en", "{number} folders", 2, &[]), "2 folders", "the key stands in");
}

#[test]
fn a_user_gets_the_first_of_their_languages_that_the_catalog_has() {
    let catalog = Catalog::new("en")
        .with("en", "a", "")
        .with("fr", "a", "")
        .with("pt-BR", "a", "")
        .with("zh-Hant", "a", "")
        .with("zh", "a", "");
    for (wanted, chosen) in [
        (&["fr-CA", "en"][..], "fr"),
        (&["de", "fr_FR", "en"], "fr"),
        (&["en-GB", "fr"], "en"),
        (&["zh-Hant-TW"], "zh-hant"),
        (&["zh-Hans-CN"], "zh"),
        (&["pt", "en"], "pt-br"),
        (&["pt-PT", "fr"], "fr"),
        (&["p", "f", ""], "en"),
        (&["de", "*"], "en"),
        (&[], "en"),
    ] {
        assert_eq!(catalog.choose(wanted.iter().copied()), chosen, "{wanted:?}");
    }
}
