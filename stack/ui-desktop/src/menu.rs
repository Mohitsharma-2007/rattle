//! Menus: what is in them, and what an app asks of them.
//!
//! Owns `Menu`, `Item`, `Tray` and the calls that show them. Pure: `windows` numbers the items and knows whose
//! they are, and `system` hands them to the system. Never absorbs a shortcut that works while another program is in
//! front, which is `shortcuts`.
//!
//! A menu is a value, made again whenever what it shows changes: from a handler, or from a `ui_state::reactive`
//! effect that reads the signals. Setting the menu that is there already does nothing.

use crate::Error;
use crate::windows::{Want, Window, this, want};
use ui_state::events::data::Modifiers;
use ui_state::shortcuts::Shortcut;

/// A menu, or a menu inside one.
#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    pub(crate) title: String,
    pub(crate) entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Entry {
    Item(Item),
    System(System),
    Separator,
    Menu(Menu),
}

/// What the system does itself, in the text field or window in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum System {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Minimize,
    Close,
}

impl Menu {
    pub fn new(title: &str) -> Self {
        Self { title: title.to_owned(), entries: Vec::new() }
    }

    fn with(mut self, entry: Entry) -> Self {
        self.entries.push(entry);
        self
    }

    pub fn item(self, item: Item) -> Self {
        self.with(Entry::Item(item))
    }

    /// A line between the items before it and those after it.
    pub fn separator(self) -> Self {
        self.with(Entry::Separator)
    }

    /// A menu that opens from this one.
    pub fn menu(self, menu: Menu) -> Self {
        self.with(Entry::Menu(menu))
    }

    /// The usual Edit menu. On macOS, Command-C and the like do nothing in a text field without it.
    pub fn edit() -> Self {
        let menu = Self::new("Edit").with(Entry::System(System::Undo)).with(Entry::System(System::Redo)).separator();
        [System::Cut, System::Copy, System::Paste, System::SelectAll].map(Entry::System).into_iter().fold(menu, Self::with)
    }

    /// The usual Window menu: Minimize and Close.
    pub fn window() -> Self {
        Self::new("Window").with(Entry::System(System::Minimize)).with(Entry::System(System::Close))
    }

    /// Every item in it and in the menus inside it.
    pub(crate) fn items(&mut self, each: &mut impl FnMut(&mut Item)) {
        for entry in &mut self.entries {
            match entry {
                Entry::Item(item) => each(item),
                Entry::Menu(menu) => menu.items(each),
                Entry::System(_) | Entry::Separator => {}
            }
        }
    }
}

/// An item of the program's own. Choosing it sends its name to the app that set the menu, as
/// `WindowEvent::Menu` on `data-on-menu`.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub(crate) label: String,
    pub(crate) name: String,
    pub(crate) key: String,
    pub(crate) held: Modifiers,
    pub(crate) enabled: bool,
    pub(crate) checked: bool,
    /// Set by `windows`.
    pub(crate) number: u64,
}

impl Item {
    pub fn new(label: &str, name: &str) -> Self {
        Self {
            label: label.to_owned(),
            name: name.to_owned(),
            key: String::new(),
            held: Modifiers::default(),
            enabled: true,
            checked: false,
            number: 0,
        }
    }

    /// The keys that choose it while the program is in front, named as in a `keydown` event: `"s"`, `"Enter"`,
    /// `"F5"`. `meta` is Command.
    pub fn shortcut(mut self, shortcut: &Shortcut) -> Result<Self, Error> {
        self.key = character(&shortcut.key).ok_or(Error::NoSuchKey)?.to_string();
        self.held = shortcut.modifiers;
        Ok(self)
    }

    /// `false` shows it in grey, and it cannot be chosen.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// `true` puts a check mark before it.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }
}

/// The character AppKit knows a key by.
pub(crate) fn character(key: &str) -> Option<char> {
    let mut chars = key.chars();
    if let (Some(only), None) = (chars.next(), chars.next()) {
        // A capital would mean Shift as well, which is in the modifiers.
        return (!only.is_control()).then(|| only.to_lowercase().next().unwrap_or(only));
    }
    Some(match key {
        "Backspace" => '\u{8}',
        "Tab" => '\t',
        "Enter" => '\r',
        "Escape" => '\u{1b}',
        "Delete" => '\u{7f}',
        "ArrowUp" => '\u{f700}',
        "ArrowDown" => '\u{f701}',
        "ArrowLeft" => '\u{f702}',
        "ArrowRight" => '\u{f703}',
        "Home" => '\u{f729}',
        "End" => '\u{f72b}',
        "PageUp" => '\u{f72c}',
        "PageDown" => '\u{f72d}',
        _ => {
            let number: u32 = key.strip_prefix('F')?.parse().ok().filter(|n| (1..=20).contains(n))?;
            char::from_u32(0xf703 + number)?
        }
    })
}

/// An icon in the system's menu bar, which opens a menu.
#[derive(Debug, Clone, PartialEq)]
pub struct Tray {
    pub(crate) title: String,
    pub(crate) image: Option<Vec<u8>>,
    pub(crate) menu: Menu,
}

impl Tray {
    /// `title` is shown until there is an image, and is what a screen reader says.
    pub fn new(title: &str, menu: Menu) -> Self {
        Self { title: title.to_owned(), image: None, menu }
    }

    /// The bytes of an image file, a PNG for one. macOS uses its shape only, in the colour of the menu bar. One it
    /// cannot read leaves the title.
    pub fn image(mut self, bytes: &[u8]) -> Self {
        self.image = Some(bytes.to_vec());
        self
    }
}

/// Puts `menus` in the menu bar, after the program's own menu, in the place of those that were there. The bar is the
/// program's: the app that set it last hears of every item, and when its window closes the first menus are back,
/// `Menu::edit` and `Menu::window`. Does nothing outside of an app.
pub fn set_menus(menus: Vec<Menu>) {
    if let Some(Window(window)) = this() {
        want(Want::Bar { window, menus });
    }
}

/// Shows the program's icon in the system's menu bar, or with `None` takes it away, as closing the window of the app
/// that set it does. Does nothing outside of an app.
pub fn set_tray(tray: Option<Tray>) {
    if let Some(Window(window)) = this() {
        want(Want::Tray { window, tray });
    }
}

/// Shows a menu at the pointer, for a handler of `contextmenu` that cancels the web view's own. Does nothing outside
/// of an app, or in a window that is not `visible`.
pub fn show_menu(menu: Menu) {
    if let Some(Window(window)) = this() {
        want(Want::Popup { window, menu });
    }
}

/// Chooses the item with this name in the menu bar, or else in the tray's menu, as the user would. For a test: it goes
/// through the system's own menu, so an item that is not enabled does nothing.
pub fn choose(name: &str) {
    want(Want::Choose(name.to_owned()));
}
