//! A translation catalog with a reactive locale.
//!
//! `Translations` keeps the current locale in `Signals<String>`, so callers
//! can subscribe with `read` or `read_text` and be woken by `set_locale`.
//! The `Scope::reader` → `take_woken` → `Tree::wake` component path is not
//! covered by the translation tests. `get` and `text` read without
//! subscribing, as appropriate for a pure app view; `App::view` receives
//! `&State`, while the subscribed reads need `&mut self`. The catalog itself
//! is pure and lives in `ui::i18n`.

use crate::signals::{Reader, Signal, Signals};
use std::fmt::Display;
use ui::i18n::{Catalog, TextDirection, normalize_locale};

/// The messages of an app and its current locale.
pub struct Translations {
    catalog: Catalog,
    values: Signals<String>,
    locale: Signal,
}

impl Translations {
    /// Start with `catalog` and the requested `locale`, normalized on entry.
    pub fn new(catalog: Catalog, locale: &str) -> Translations {
        let mut values = Signals::new();
        let current = values.create(normalize_locale(locale));
        Translations {
            catalog,
            values,
            locale: current,
        }
    }

    /// The normalized requested locale, without subscribing.
    pub fn locale(&self) -> &str {
        self.values
            .peek(self.locale)
            .expect("translations own their locale signal")
    }

    /// The way the current locale is written, for the page's `dir`, without
    /// subscribing.
    pub fn direction(&self) -> TextDirection {
        TextDirection::of(self.locale())
    }

    /// The message for `key`, without subscribing. `None` means that neither
    /// the current locale nor its fallback chain has the key.
    pub fn get(&self, key: &str) -> Option<&str> {
        let locale = self.values.peek(self.locale)?;
        self.catalog.translate(locale, key)
    }

    /// The message for `key`, and subscribe `reader` to locale changes.
    /// Read again after each wake to keep the subscription.
    pub fn read(&mut self, key: &str, reader: Reader) -> Option<&str> {
        let locale = self.values.read(self.locale, reader)?;
        self.catalog.translate(locale, key)
    }

    /// The message for `key`, or `key` itself when no translation exists.
    pub fn text<'a>(&'a self, key: &'a str) -> &'a str {
        self.get(key).unwrap_or(key)
    }

    /// The message for `key`, or `key` itself, and subscribe `reader` to
    /// locale changes. Read again after each wake to keep the subscription.
    pub fn read_text<'a>(&'a mut self, key: &'a str, reader: Reader) -> &'a str {
        self.read(key, reader).unwrap_or(key)
    }

    /// The message for `number` of `key`, in the form that the current
    /// locale uses (see `Catalog::plural`), without subscribing.
    pub fn plural(&self, key: &str, number: impl Display) -> Option<&str> {
        self.catalog.plural(self.locale(), key, number)
    }

    /// The message for `number` of `key`, and subscribe `reader` to locale
    /// changes. Read again after each wake to keep the subscription.
    pub fn read_plural(&mut self, key: &str, number: impl Display, reader: Reader) -> Option<&str> {
        let locale = self.values.read(self.locale, reader)?;
        self.catalog.plural(locale, key, number)
    }

    /// The message for `key`, or `key` itself, with its placeholders filled
    /// from `values` (see `Catalog::format`), without subscribing.
    pub fn format(&self, key: &str, values: &[(&str, &str)]) -> String {
        self.catalog.format(self.locale(), key, values)
    }

    /// [`Self::format`], and subscribe `reader` to locale changes. Read again
    /// after each wake to keep the subscription.
    pub fn read_format(&mut self, key: &str, values: &[(&str, &str)], reader: Reader) -> String {
        let _ = self.values.read(self.locale, reader);
        self.format(key, values)
    }

    /// The message for `number` of `key`, or `key` itself, with its
    /// placeholders filled (see `Catalog::format_plural`), without
    /// subscribing.
    pub fn format_plural(&self, key: &str, number: impl Display, values: &[(&str, &str)]) -> String {
        self.catalog.format_plural(self.locale(), key, number, values)
    }

    /// [`Self::format_plural`], and subscribe `reader` to locale changes. Read
    /// again after each wake to keep the subscription.
    pub fn read_format_plural(&mut self, key: &str, number: impl Display, values: &[(&str, &str)], reader: Reader) -> String {
        let _ = self.values.read(self.locale, reader);
        self.format_plural(key, number, values)
    }

    /// Change to the first of `wanted` that the catalog has (see
    /// `Catalog::choose`), such as the languages of the user's browser.
    pub fn choose_locale<'w>(&mut self, wanted: impl IntoIterator<Item = &'w str>) {
        let locale = self.catalog.choose(wanted).to_string();
        self.set_locale(&locale);
    }

    /// Change the locale, normalizing it before comparison and storage.
    /// Readers are woken only when the normalized locale changes; they must
    /// read again to remain subscribed.
    pub fn set_locale(&mut self, locale: &str) {
        let locale = normalize_locale(locale);
        if self.locale() == locale.as_str() {
            return;
        }
        self.values
            .set(self.locale, locale)
            .expect("translations own their locale signal");
    }

    /// The readers woken since the last call, each once.
    pub fn take_woken(&mut self) -> Vec<Reader> {
        self.values.take_woken()
    }

    /// Forget every locale subscription of `reader`.
    pub fn unsubscribe(&mut self, reader: Reader) {
        self.values.unsubscribe(reader);
    }
}
