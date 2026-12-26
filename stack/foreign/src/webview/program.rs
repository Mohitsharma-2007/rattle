//! What a program and its windows say to each other, the same on every system that has `webview`.
//!
//! Owns `App`, `Window`, `Act`, `Happened`, `Program` and the types they are made of, so that a caller is written once.
//! Never absorbs a call to a system.

/// The longest side of a picture or a window, in pixels.
pub const MAX_SIDE: usize = 16_384;

/// What all windows of the program share.
pub struct App<'a> {
    /// The program's name in its menu.
    pub title: &'a str,
    /// `false` keeps the program out of the Dock.
    pub visible: bool,
    /// The scheme `Program::serve` answers for, lowercase and not one that WebKit handles itself (`http`, `file`).
    pub scheme: &'a str,
    /// The first page of every window, a URL of `scheme`.
    pub url: &'a str,
    /// Asked before a view goes to a URL; `true` when the user clicked a link to it.
    pub follow: fn(&str, bool) -> Follow,
}

/// The window to open.
pub struct Window {
    pub title: String,
    /// Of the content, without the title bar, in points.
    pub size: (f64, f64),
    /// The smallest content size the user can drag the window to.
    pub min_size: (f64, f64),
    pub resizable: bool,
    /// `false` leaves out the title bar and its buttons; the page takes their place.
    pub title_bar: bool,
    /// `false` keeps the window off the screen; its page still runs.
    pub visible: bool,
    /// The window this one stays in front of and moves with.
    pub parent: Option<u64>,
}

/// What the program wants done to one of its windows.
pub enum Act {
    Open(Window),
    Title(String),
    /// Of the content, in points.
    Size(f64, f64),
    /// Of the top left corner of the window, in points from the top left of the main screen.
    Position(f64, f64),
    /// 1 is the page's own size. macOS 11 and later.
    Zoom(f64),
    /// Draw it and its page dark or light, or as the system is with `None`; the page is told of a change.
    Dark(Option<bool>),
    OnTop(bool),
    FullScreen(bool),
    Minimized(bool),
    /// Bring it to the front and give it the keyboard.
    Focus,
    /// Run this JavaScript in the page.
    Script(String),
    /// What a click on its close button does.
    AskToClose,
    Close,
    /// Show this menu at the pointer.
    Popup(menu::Menu),
    /// The menus of the menu bar, after the program's own. This and the two below are the program's, whatever the
    /// window. Only `run` does these and `Popup`; a picture and an off-screen program have no menus.
    Bar(Vec<menu::Menu>),
    Icon(Option<menu::Icon>),
    /// Choose the item with this number, as a click on it would.
    Choose(u64),
    /// Have a shortcut work while another program is in front. This and the two below are the program's too. Only
    /// `run` does it: an off-screen program hears that it was refused, and a picture leaves it out.
    Hold(hotkey::Hotkey),
    /// End the shortcut with this number.
    LetGo(u64),
    /// Do what a press of the shortcut with this number does.
    Press(u64),
}

/// What happened to a window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Happened {
    /// The new size of the content.
    Resized(f64, f64),
    /// The new place, as in `Act::Position`.
    Moved(f64, f64),
    Focused,
    Blurred,
    /// The user wants to close it. It stays open until `Act::Close`.
    CloseAsked,
    /// It is gone.
    Closed,
}

/// The program behind the windows. It names each window with a number of its own.
pub trait Program {
    /// Answers one request of the page in `window`.
    fn serve(&mut self, window: u64, request: &Request<'_>) -> Response;
    fn happened(&mut self, window: u64, what: Happened);
    /// The user chose the menu item with this number.
    fn chosen(&mut self, item: u64);
    /// The user pressed the shortcut with this number, in whatever program.
    fn pressed(&mut self, hotkey: u64);
    /// `Act::Hold` did nothing for the shortcut with this number.
    fn refused(&mut self, hotkey: u64, why: hotkey::Refusal);
    /// The next thing to do, until there is nothing left. Asked after every call above, once the window has
    /// its answer.
    fn next(&mut self) -> Option<(u64, Act)>;
}

/// What to do with a URL the page wants to go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follow {
    /// Open it in the view.
    Here,
    /// Leave the page as it is and give the URL to the system, which opens the program it belongs to.
    Outside,
    /// Do nothing.
    Refuse,
}

/// What the page asked for.
pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub body: &'a [u8],
}

pub struct Response {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// AppKit only works on the program's main thread. On Windows, the thread uses COM in another way.
    NotMainThread,
    /// `run` was called again while it runs.
    AlreadyRunning,
    /// AppKit or WebKit could not be opened. On Windows, WebView2 is not installed or did not start.
    NoFramework,
    /// The page stopped or `quit` was called before there was a picture, or a side of it is over `MAX_SIDE`.
    NoPicture,
}

/// What a menu holds.
pub mod menu {
    use std::ffi::CStr;

    pub struct Menu {
        pub title: String,
        pub entries: Vec<Entry>,
    }

    pub enum Entry {
        Item(Item),
        /// An item that macOS does itself, in the window or text field that is in use: `copy:` with its key. macOS
        /// turns it off when nothing there can do it.
        System { label: String, action: &'static CStr, key: &'static str },
        Separator,
        Menu(Menu),
    }

    pub struct Item {
        /// What `Program::chosen` gets. Not 0, which is every other item's.
        pub number: u64,
        pub label: String,
        /// The character of its key, empty for none.
        pub key: String,
        pub held: Held,
        pub enabled: bool,
        pub checked: bool,
    }

    /// The keys to hold with an item's own.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub struct Held {
        pub shift: bool,
        pub control: bool,
        pub option: bool,
        pub command: bool,
    }

    /// The program's icon in the system's menu bar.
    pub struct Icon {
        /// Shown when there is no image, and read out by VoiceOver.
        pub title: String,
        /// An image file, a PNG for one. macOS draws its shape in the colour of the bar.
        pub image: Option<Vec<u8>>,
        pub menu: Menu,
    }
}

/// A shortcut of the whole system.
pub mod hotkey {
    use super::menu::Held;

    pub struct Hotkey {
        /// What `Program::pressed` and `Program::refused` get.
        pub number: u64,
        /// The character on the key, or the one AppKit names a key without one by (`NSF1FunctionKey`).
        pub key: char,
        pub held: Held,
    }

    /// Why a shortcut does not work.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Refusal {
        /// macOS uses it, or a program holds it for itself, this one too.
        Taken,
        /// The keyboard layout in use has no such key.
        NoKey,
        /// macOS said no for another reason.
        Failed,
    }
}
