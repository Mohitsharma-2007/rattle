//! A context menu: the menu of an area of the page, opened by a right click
//! at the pointer, or by the keyboard's menu key or Shift+F10. Open, it is
//! a [`menu`](crate::menu): the same keys move, choose and close, and focus
//! goes back to the area. A click outside closes it, and a right click
//! somewhere else in the area moves it there.
//!
//! A finger opens it by a long press. It opens under the finger that is
//! still down, so the click that some platforms make of the lift would
//! choose an item or close the menu again. That one click does nothing.
//!
//! It stays inside the window. The view puts it where it was opened; once
//! the renderer has measured it, `fit` moves it to the other side of the
//! pointer where there is no room, and along the edge if neither side has any.

use crate::menu::Menu;
use crate::part::Part;
use crate::{Key, Reply};
use ui::element::{BuildError, Element};

/// A place in the window, in pixels from its left and top edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// The size of the menu or of the window, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextMenu {
    menu: Menu,
    /// Where it was asked for.
    asked: Point,
    /// Where its left top corner is.
    corner: Point,
    /// The finger that opened it may still be down.
    held: bool,
}

impl ContextMenu {
    /// A closed menu of `items`: each a label and whether it is disabled.
    pub fn new(id: &str, items: &[(&str, bool)]) -> ContextMenu {
        ContextMenu { menu: Menu::new(id, items), asked: Point::default(), corner: Point::default(), held: false }
    }

    pub fn is_open(&self) -> bool {
        self.menu.is_open()
    }

    /// The item that has focus while the menu is open.
    pub fn active(&self) -> Option<usize> {
        self.menu.active()
    }

    /// Where the left top corner of the menu is.
    pub fn corner(&self) -> Point {
        self.corner
    }

    /// The area was right clicked at `at`: opens there on the first enabled
    /// item, or moves there when it is open.
    pub fn open(&mut self, at: Point) -> Reply {
        self.asked = at;
        self.corner = at;
        self.menu.open_first()
    }

    /// A finger was held on the area at `at`: opens there, or moves there.
    pub fn hold(&mut self, at: Point) -> Reply {
        self.held = true;
        self.open(at)
    }

    /// A finger or the mouse went down, anywhere: the next click is its own.
    pub fn press(&mut self) {
        self.held = false;
    }

    /// The menu was measured: keeps all of it inside `window`. A menu that
    /// is larger than the window starts at its left or top edge.
    pub fn fit(&mut self, menu: Size, window: Size) {
        self.corner = Point {
            x: fit_line(self.asked.x, menu.width, window.width),
            y: fit_line(self.asked.y, menu.height, window.height),
        };
    }

    /// An item was clicked: chosen unless it is disabled, or the click is
    /// the end of the long press that opened the menu.
    pub fn click(&mut self, item: usize) -> Reply {
        if self.lifted() { Reply::default() } else { self.menu.click(item) }
    }

    /// A click landed outside the menu. Focus stays where the click put it.
    pub fn click_outside(&mut self) {
        if !self.lifted() {
            self.menu.close();
        }
    }

    /// Whether a click is the lift of the finger that opened the menu.
    fn lifted(&mut self) -> bool {
        std::mem::take(&mut self.held)
    }

    /// A key on the area or in the menu. The menu key opens it at `place`,
    /// a corner of what has focus, since the pointer may be anywhere.
    pub fn key(&mut self, key: Key, place: Point) -> Reply {
        self.held = false;
        match key {
            _ if self.is_open() => self.menu.key(key),
            Key::Menu => self.open(place),
            _ => Reply::default(),
        }
    }

    /// The area that has the menu, named `label`. Tab reaches it, and a
    /// screen reader says which keys open the menu.
    pub fn area(&self, label: &str, body: Vec<Element>) -> Result<Element, BuildError> {
        Part::new("div", "area")
            .attr("role", "group")
            .attr("aria-label", label)
            .attr("aria-keyshortcuts", "ContextMenu Shift+F10")
            .attr("tabindex", "0")
            .children(body.into_iter().map(Ok))
            .build()
    }

    /// The menu, named `label`. Closed, it is `hidden`. Its place is the
    /// one style it sets.
    pub fn view(&self, label: &str) -> Result<Element, BuildError> {
        let Point { x, y } = self.corner;
        self.menu
            .list("aria-label", label)
            .attr("style", format!("position:fixed;left:{x}px;top:{y}px"))
            .build()
    }
}

/// Where a menu `length` long starts on a line of `room` pixels when asked
/// for at `at`: there, else ending there, else as far along as it fits.
fn fit_line(at: i32, length: i32, room: i32) -> i32 {
    let last = room.saturating_sub(length).max(0);
    if at <= last {
        at.max(0)
    } else if at >= length && at <= room {
        at - length
    } else {
        last
    }
}
