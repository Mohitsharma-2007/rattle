//! `windows`, `menu` and `shortcuts` in the words of `foreign::webview`. Nothing is decided here.

use crate::menu::{Entry, Item, Menu, System};
use crate::shortcuts::Refusal;
use crate::windows::{Act, Happened, Windows};
use foreign::webview;
use ui_state::events::data::Modifiers;

/// `windows` in the words of `foreign::webview`.
pub struct Program(pub Windows);

impl webview::Program for Program {
    fn serve(&mut self, window: u64, request: &webview::Request<'_>) -> webview::Response {
        let answer = self.0.answer(window, request.method, request.url, request.body);
        webview::Response { status: answer.status, content_type: answer.content_type, body: answer.body }
    }

    fn happened(&mut self, window: u64, what: webview::Happened) {
        use Happened as To;
        use webview::Happened as From;
        self.0.happened(window, match what {
            From::Resized(width, height) => To::Resized(width, height),
            From::Moved(x, y) => To::Moved(x, y),
            From::Focused => To::Focused,
            From::Blurred => To::Blurred,
            From::CloseAsked => To::CloseAsked,
            From::Closed => To::Closed,
        });
    }

    fn chosen(&mut self, item: u64) {
        self.0.chosen(item);
    }

    fn pressed(&mut self, hotkey: u64) {
        self.0.pressed(hotkey);
    }

    fn refused(&mut self, hotkey: u64, why: webview::hotkey::Refusal) {
        use Refusal as To;
        use webview::hotkey::Refusal as From;
        self.0.refused(hotkey, match why {
            From::Taken => To::Taken,
            From::NoKey => To::NoKey,
            From::Failed => To::Failed,
        });
    }

    fn next(&mut self) -> Option<(u64, webview::Act)> {
        use Act as From;
        use webview::Act as To;
        let (window, act) = self.0.next()?;
        Some((window, match act {
            From::Open { config, above } => To::Open(webview::Window {
                title: config.title,
                size: config.size,
                min_size: config.min_size,
                resizable: config.resizable,
                title_bar: config.title_bar,
                visible: config.visible,
                parent: above,
            }),
            From::Title(title) => To::Title(title),
            From::Size(width, height) => To::Size(width, height),
            From::Position(x, y) => To::Position(x, y),
            From::Zoom(zoom) => To::Zoom(zoom),
            From::Dark(dark) => To::Dark(dark),
            From::OnTop(on) => To::OnTop(on),
            From::FullScreen(on) => To::FullScreen(on),
            From::Minimized(on) => To::Minimized(on),
            From::Focus => To::Focus,
            From::Script(code) => To::Script(code),
            From::AskToClose => To::AskToClose,
            From::Close => To::Close,
            From::Popup(shown) => To::Popup(menu(shown)),
            From::Bar(menus) => To::Bar(menus.into_iter().map(menu).collect()),
            From::Tray(tray) => To::Icon(tray.map(|tray| webview::menu::Icon {
                title: tray.title,
                image: tray.image,
                menu: menu(tray.menu),
            })),
            From::Choose(item) => To::Choose(item),
            From::Hold(number, keys) => {
                To::Hold(webview::hotkey::Hotkey { number, key: keys.key, held: held(keys.held) })
            }
            From::LetGo(number) => To::LetGo(number),
            From::Press(number) => To::Press(number),
        }))
    }
}

fn menu(menu: Menu) -> webview::menu::Menu {
    webview::menu::Menu { title: menu.title, entries: menu.entries.into_iter().map(entry).collect() }
}

fn entry(entry: Entry) -> webview::menu::Entry {
    use webview::menu::Entry as To;
    match entry {
        Entry::Item(item) => To::Item(self::item(item)),
        Entry::System(system) => {
            let (label, action, key) = match system {
                System::Undo => ("Undo", c"undo:", "z"),
                System::Redo => ("Redo", c"redo:", "Z"),
                System::Cut => ("Cut", c"cut:", "x"),
                System::Copy => ("Copy", c"copy:", "c"),
                System::Paste => ("Paste", c"paste:", "v"),
                System::SelectAll => ("Select All", c"selectAll:", "a"),
                System::Minimize => ("Minimize", c"performMiniaturize:", "m"),
                System::Close => ("Close", c"performClose:", "w"),
            };
            To::System { label: label.to_owned(), action, key }
        }
        Entry::Separator => To::Separator,
        Entry::Menu(inner) => To::Menu(menu(inner)),
    }
}

fn held(held: Modifiers) -> webview::menu::Held {
    webview::menu::Held { shift: held.shift, control: held.ctrl, option: held.alt, command: held.meta }
}

fn item(item: Item) -> webview::menu::Item {
    webview::menu::Item {
        number: item.number,
        label: item.label,
        key: item.key,
        held: held(item.held),
        enabled: item.enabled,
        checked: item.checked,
    }
}
