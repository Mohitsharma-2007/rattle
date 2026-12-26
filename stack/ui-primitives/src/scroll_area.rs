//! A part of the page that scrolls, with a scroll bar the app can style.
//! The thumb is as long as the share that shows, is dragged by the point
//! where it was taken, and a press beside it moves a page towards the
//! pointer. The area itself takes Tab and the keys, so whoever cannot use a
//! pointer scrolls it too: arrows, Page Up and Page Down, Space, Home, End.
//! When everything fits there is no bar and no Tab stop.
//!
//! A finger scrolls and flings it as the platform does anywhere else. At
//! its end the page around it stays still, for a finger and for a wheel,
//! and a finger that drags the thumb scrolls nothing else.
//!
//! The renderer scrolls: the app hides its own scroll bar by a stylesheet,
//! tells the area where it is (`scroll`), and after each change puts it at
//! `position`.

use crate::part::Part;
use crate::roving::Orientation;
use crate::Key;
use ui::element::{BuildError, Element};

/// The smallest thumb in pixels, still easy to take.
const THUMB: u32 = 24;
/// What an arrow key scrolls, in pixels.
const LINE: i64 = 40;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrollArea {
    id: String,
    along: Orientation,
    content: u64,
    view: u32,
    position: u64,
    /// Where on the thumb the pointer holds it.
    held: Option<i64>,
}

impl ScrollArea {
    pub fn new(id: &str, along: Orientation) -> ScrollArea {
        ScrollArea { id: id.to_string(), along, content: 0, view: 0, position: 0, held: None }
    }

    /// The content is `content` pixels long, of which `view` show. The bar
    /// is as long as the view.
    pub fn resize(&mut self, content: u64, view: u32) {
        (self.content, self.view) = (content, view);
        self.scroll(self.position);
    }

    /// How far it can scroll.
    fn farthest(&self) -> u64 {
        self.content.saturating_sub(u64::from(self.view))
    }

    /// It was scrolled to `position`. Returns whether it was elsewhere.
    pub fn scroll(&mut self, position: u64) -> bool {
        let before = self.position;
        self.position = position.min(self.farthest());
        self.position != before
    }

    fn scroll_by(&mut self, by: i64) -> bool {
        self.scroll(self.position.saturating_add_signed(by))
    }

    pub fn position(&self) -> u64 {
        self.position
    }

    /// Where the thumb starts on the bar and how long it is, in pixels.
    pub fn thumb(&self) -> (u32, u32) {
        let (view, farthest) = (u128::from(self.view), self.farthest());
        if farthest == 0 {
            return (0, self.view);
        }
        let size = pixels(view * view / u128::from(self.content)).max(THUMB).min(self.view);
        let start = u128::from(self.view - size) * u128::from(self.position) / u128::from(farthest);
        (pixels(start), size)
    }

    /// The pointer went down `at` pixels from the start of the bar: it takes
    /// the thumb, or moves a page towards the pointer. Returns whether it
    /// scrolled.
    pub fn press(&mut self, at: i64) -> bool {
        let (start, size) = self.thumb();
        let on_thumb = at - i64::from(start);
        if on_thumb < 0 {
            self.scroll_by(-self.page())
        } else if on_thumb >= i64::from(size) {
            self.scroll_by(self.page())
        } else {
            self.held = Some(on_thumb);
            false
        }
    }

    /// The pointer moved to `at` pixels from the start of the bar, also
    /// beyond its ends. Returns whether it scrolled.
    pub fn drag(&mut self, at: i64) -> bool {
        let Some(held) = self.held else { return false };
        let room = self.view - self.thumb().1;
        if room == 0 {
            return false;
        }
        let start = at.saturating_sub(held).clamp(0, i64::from(room)).unsigned_abs();
        let position = u128::from(start) * u128::from(self.farthest()) / u128::from(room);
        self.scroll(u64::try_from(position).unwrap_or(u64::MAX))
    }

    /// The pointer let go.
    pub fn release(&mut self) {
        self.held = None;
    }

    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// Nearly a whole view: a line of what was there still shows.
    fn page(&self) -> i64 {
        (i64::from(self.view) - LINE).max(LINE)
    }

    /// A key on the area. Returns whether it scrolled; if not, leave the key
    /// to the page.
    pub fn key(&mut self, key: Key) -> bool {
        let (back, on) = match self.along {
            Orientation::Vertical => (Key::Up, Key::Down),
            Orientation::Horizontal => (Key::Left, Key::Right),
        };
        match key {
            Key::Home => self.scroll(0),
            Key::End => self.scroll(self.farthest()),
            Key::PageUp => self.scroll_by(-self.page()),
            Key::PageDown | Key::Space => self.scroll_by(self.page()),
            key if key == back => self.scroll_by(-LINE),
            key if key == on => self.scroll_by(LINE),
            _ => false,
        }
    }

    /// The area, named `label`, with `body` in the part that scrolls.
    pub fn view(&self, label: &str, body: Vec<Element>) -> Result<Element, BuildError> {
        let scrolls = self.farthest() > 0;
        let (along, side, length) = match self.along {
            Orientation::Vertical => ("vertical", "top", "height"),
            Orientation::Horizontal => ("horizontal", "inset-inline-start", "width"),
        };
        let root = Part::new("div", "root").attr("data-orientation", along).child(
            Part::new("div", "viewport")
                .attr("id", &self.id)
                .attr("role", "region")
                .attr("aria-label", label)
                .attr_if(scrolls, "tabindex", "0")
                .attr_if(scrolls, "style", "overscroll-behavior:contain")
                .children(body.into_iter().map(Ok))
                .build(),
        );
        if !scrolls {
            return root.build();
        }
        let (start, size) = self.thumb();
        let percent = u128::from(self.position) * 100 / u128::from(self.farthest());
        let thumb = Part::new("div", "thumb").attr("style", format!("position:absolute;{side}:{start}px;{length}:{size}px"));
        let bar = Part::new("div", "bar")
            .attr("role", "scrollbar")
            .attr("aria-controls", &self.id)
            .attr("aria-orientation", along)
            .attr("aria-valuemin", "0")
            .attr("aria-valuemax", "100")
            .attr("aria-valuenow", percent.to_string())
            .attr("data-state", if self.is_held() { "held" } else { "free" })
            .attr("style", "position:relative;touch-action:none")
            .child(thumb.build());
        root.child(bar.build()).build()
    }
}

/// A length on the bar, which is never longer than the view.
fn pixels(length: u128) -> u32 {
    u32::try_from(length).unwrap_or(u32::MAX)
}
