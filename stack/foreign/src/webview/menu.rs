//! The menu bar, the icon in the system's menu bar, and a menu at the pointer.
//!
//! Owns `Menu`, `Icon` and the objects made from them. A chosen item goes to `Program::chosen` by its number. Never
//! absorbs which menus there are and what their items mean, which belong to the caller.

pub use super::program::menu::*;
use super::*;

thread_local! {
    /// The icon, with a count of its own, or null.
    static ICON: Cell<Id> = const { Cell::new(null_mut()) };
}

/// `openRattleChosen:`, the action of every `Entry::Item`.
pub(super) unsafe extern "C" fn chosen(_: Id, _: Sel, item: Id) {
    // SAFETY: AppKit passes the live menu item that was chosen.
    let number = unsafe { send_for_int(item, sel(c"tag")) } as u64;
    program(|program| program.chosen(number));
    settle();
}

/// # Safety
/// Main thread, AppKit is open, inside a pool, which owns the answer. `target` has the method `chosen` and
/// outlives the menu.
unsafe fn make(menu: &Menu, target: Id) -> Id {
    const ON: isize = 1;
    // SAFETY: plain AppKit calls with the documented argument types; a menu keeps the items it is given.
    unsafe {
        let made = send_id(send(class(c"NSMenu"), sel(c"alloc")), sel(c"initWithTitle:"), string(&menu.title));
        send(made, sel(c"autorelease"));
        let add = sel(c"addItemWithTitle:action:keyEquivalent:");
        for entry in &menu.entries {
            match entry {
                Entry::Item(item) => {
                    // AppKit turns off an item that has no action.
                    let action = if item.enabled { sel(c"openRattleChosen:") } else { null() };
                    let new = send_id_sel_id(made, add, string(&item.label), action, string(&item.key));
                    send_id(new, sel(c"setTarget:"), target);
                    send_int(new, sel(c"setTag:"), item.number as isize);
                    send_int(new, sel(c"setKeyEquivalentModifierMask:"), mask(item.held));
                    send_int(new, sel(c"setState:"), if item.checked { ON } else { 0 });
                }
                Entry::System { label, action, key } => {
                    send_id_sel_id(made, add, string(label), sel(action), string(key));
                }
                Entry::Separator => {
                    send_id(made, sel(c"addItem:"), send(class(c"NSMenuItem"), sel(c"separatorItem")));
                }
                Entry::Menu(inner) => {
                    let holder = send_id_sel_id(made, add, string(&inner.title), null(), string(""));
                    send_id(holder, sel(c"setSubmenu:"), make(inner, target));
                }
            }
        }
        made
    }
}

fn mask(held: Held) -> isize {
    [held.shift, held.control, held.option, held.command]
        .into_iter()
        .zip(17..)
        .filter(|(held, _)| *held)
        .fold(0, |mask, (_, bit)| mask | 1 << bit)
}

/// Shows `menus` in the menu bar, after the program's own menu, which macOS wants first.
///
/// # Safety
/// As `make`.
pub(super) unsafe fn bar(title: &str, menus: Vec<Menu>, target: Id) {
    let system = |label: String, action, key| Entry::System { label, action, key };
    let own = Menu {
        title: title.to_owned(),
        entries: vec![
            system(format!("Hide {title}"), c"hide:", "h"),
            system("Show All".to_owned(), c"unhideAllApplications:", ""),
            system(format!("Quit {title}"), c"terminate:", "q"),
        ],
    };
    let entries = std::iter::once(own).chain(menus).map(Entry::Menu).collect();
    // SAFETY: by the contract; the application keeps its menu.
    unsafe {
        let made = make(&Menu { title: String::new(), entries }, target);
        send_id(send(class(c"NSApplication"), sel(c"sharedApplication")), sel(c"setMainMenu:"), made);
    }
}

/// Shows `new` in the place of the icon there was, or none.
///
/// # Safety
/// As `make`.
pub(super) unsafe fn icon(new: Option<&Icon>, visible: bool, target: Id) {
    const FIT: f64 = -1.0;
    const HEIGHT: f64 = 18.0;
    // SAFETY: plain AppKit calls with the documented argument types. The count taken on the item is given back
    // here once, when it is replaced. An image that cannot be read is null, and then nothing is set.
    unsafe {
        let bar = send(class(c"NSStatusBar"), sel(c"systemStatusBar"));
        let old = ICON.replace(null_mut());
        if !old.is_null() {
            send_id(bar, sel(c"removeStatusItem:"), old);
            send(old, sel(c"release"));
        }
        let Some(new) = new else { return };
        let item = send(send_f64(bar, sel(c"statusItemWithLength:"), FIT), sel(c"retain"));
        ICON.set(item);
        send_bool(item, sel(c"setVisible:"), visible);
        let button = send(item, sel(c"button"));
        let bytes = new.image.as_deref().unwrap_or_default();
        let data = send_bytes(class(c"NSData"), sel(c"dataWithBytes:length:"), bytes.as_ptr(), bytes.len());
        let image = send_id(send(class(c"NSImage"), sel(c"alloc")), sel(c"initWithData:"), data);
        if image.is_null() {
            send_id(button, sel(c"setTitle:"), string(&new.title));
        } else {
            send(image, sel(c"autorelease"));
            send_bool(image, sel(c"setTemplate:"), true);
            send_point(image, sel(c"setSize:"), Point { x: HEIGHT, y: HEIGHT });
            send_id(button, sel(c"setImage:"), image);
            send_id(button, sel(c"setAccessibilityLabel:"), string(&new.title));
        }
        send_id(item, sel(c"setMenu:"), make(&new.menu, target));
    }
}

/// Shows `menu` at the pointer, and returns when it is gone.
///
/// # Safety
/// As `make`.
pub(super) unsafe fn popup(menu: &Menu, target: Id) {
    // SAFETY: by the contract. With no view, the place is one on the screen, as the pointer's is.
    unsafe {
        let at = send_for_point(class(c"NSEvent"), sel(c"mouseLocation"));
        send_id_point_id(make(menu, target), sel(c"popUpMenuPositioningItem:atLocation:inView:"), null_mut(), at, null_mut());
    }
}

/// Chooses the item with this number in the bar or the icon's menu, as a click on it would.
///
/// # Safety
/// Main thread, and AppKit is open.
pub(super) unsafe fn choose(number: u64) {
    // SAFETY: by the contract; both menus are live or null while they are looked through.
    unsafe {
        let app = send(class(c"NSApplication"), sel(c"sharedApplication"));
        if !choose_in(send(app, sel(c"mainMenu")), number) {
            choose_in(send(ICON.get(), sel(c"menu")), number);
        }
    }
}

/// # Safety
/// `menu` is null or a live `NSMenu`.
unsafe fn choose_in(menu: Id, number: u64) -> bool {
    // SAFETY: by the contract. The indices are below the menu's own count, and an item's menu is null or live.
    unsafe {
        (0..send_for_int(menu, sel(c"numberOfItems"))).any(|at| {
            let item = send_int(menu, sel(c"itemAtIndex:"), at);
            if send_for_int(item, sel(c"tag")) as u64 == number {
                send_int(menu, sel(c"performActionForItemAtIndex:"), at);
                return true;
            }
            choose_in(send(item, sel(c"submenu")), number)
        })
    }
}
