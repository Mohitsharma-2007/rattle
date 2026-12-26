//! What the window tells its app: its size in CSS pixels, dark or light, and
//! whether the user asked for less motion. Issue #1467.
//!
//! Owns: reading the report that `ui.js` hands over before the app starts and
//! again when one of them changes, and filling a `ui_state::window::Window`
//! from it. Never absorbs which part of an app a change wakes: that is
//! `ui_state::window::Window`, which `report` fills.
//!
//! The properties it keeps, tested in `tests/window.rs`: only the four words
//! that `ui.js` sends are an environment, and anything else is `None`; a
//! report leaves the window alone when there is no environment; and the report
//! is there before the app starts and leaves with it.

use std::cell::RefCell;
use ui_state::observe::Size;
use ui_state::window::{ColorScheme, Environment, Window};

thread_local! {
    static REPORT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// The size in CSS pixels, the color scheme and the motion preference of the
/// window, as they are now. It is known before `ui_start` runs, so the first
/// frame is already right. When it changes, the app's root element gets a
/// `window-change` event, and this gives the new value by then. `None`
/// outside a browser and on a page that sent nothing valid.
pub fn environment() -> Option<Environment> {
    REPORT.with_borrow(|bytes| read(bytes))
}

/// Reports what `environment` says to the app's own `ui_state::window::Window`,
/// which wakes the readers of what changed. Leaves `window` as it is outside a
/// browser.
pub fn report(window: &mut Window) {
    if let Some(now) = environment() {
        window.resize(now.size);
        window.color_scheme(now.color_scheme);
        window.reduced_motion(now.reduced_motion);
    }
}

/// What `ui.js` sends: width, height, `light` or `dark`, and `no-preference`
/// or `reduce`, one space apart.
fn read(body: &[u8]) -> Option<Environment> {
    let words: Vec<&str> = std::str::from_utf8(body).ok()?.split(' ').collect();
    let [width, height, scheme, motion] = words[..] else { return None };
    let length = |word: &str| word.parse().ok().filter(|length: &f64| length.is_finite() && *length >= 0.0);
    Some(Environment {
        size: Size { width: length(width)?, height: length(height)? },
        color_scheme: match scheme {
            "light" => ColorScheme::Light,
            "dark" => ColorScheme::Dark,
            _ => return None,
        },
        reduced_motion: match motion {
            "no-preference" => false,
            "reduce" => true,
            _ => return None,
        },
    })
}

// The host writes exactly len bytes, the four words one space apart, before
// its next call. Like ui_languages, this is available before there is a
// running app.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn ui_window(len: usize) -> *mut u8 {
    REPORT.with_borrow_mut(|bytes| {
        bytes.clear();
        bytes.resize(len, 0);
        bytes.as_mut_ptr()
    })
}

pub(crate) fn clear() {
    REPORT.take();
}

#[cfg(test)]
pub(crate) fn hand_over(text: &[u8]) {
    ui_window(text.len());
    REPORT.with_borrow_mut(|bytes| bytes.copy_from_slice(text));
}
