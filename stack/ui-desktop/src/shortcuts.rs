//! Shortcuts that work while another program is in front.
//!
//! Owns `register`, `unregister`, `press` and `Refusal`. Pure: `windows` knows whose each shortcut is, and `system`
//! hands them to the system. Never absorbs a shortcut of a menu item, which is `menu`, or of one page, which is
//! `ui_state::shortcuts`.

use crate::Error;
use crate::menu::character;
use crate::windows::{Want, Window, this, want};
use ui_state::events::data::Modifiers;
use ui_state::shortcuts::Shortcut;

/// Why a shortcut that was asked for does not work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The system uses it, or a program holds it for itself, this one too.
    Taken,
    /// The user's keyboard layout has no such key.
    NoKey,
    /// The system said no for another reason.
    Failed,
}

/// The keys of a shortcut in the system's words.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Keys {
    pub(crate) key: char,
    pub(crate) held: Modifiers,
}

/// Has the keys of `shortcut` reach this app as `WindowEvent::Shortcut` with this `name`, on `data-on-shortcut`,
/// whatever program is in front. `meta` is Command; the key is named as in a `keydown` event. A name of this app that
/// is there already gets the new keys.
///
/// The keys are asked for once the event being handled is answered. If they cannot be had, the app hears
/// `WindowEvent::ShortcutRefused` on `data-on-shortcut-refused`. They are given back when the window closes. Does
/// nothing outside of an app.
pub fn register(name: &str, shortcut: &Shortcut) -> Result<(), Error> {
    let keys = Keys { key: character(&shortcut.key).ok_or(Error::NoSuchKey)?, held: shortcut.modifiers };
    if let Some(Window(window)) = this() {
        want(Want::Hold { window, name: name.to_owned(), keys });
    }
    Ok(())
}

/// Gives back the keys this app registered under this name.
pub fn unregister(name: &str) {
    if let Some(Window(window)) = this() {
        want(Want::LetGo { window, name: name.to_owned() });
    }
}

/// Does what a press of the keys this app registered under this name does. For a test: it goes through the system's
/// queue of events, and does nothing for keys that were refused or given back.
pub fn press(name: &str) {
    if let Some(Window(window)) = this() {
        want(Want::Press { window, name: name.to_owned() });
    }
}
