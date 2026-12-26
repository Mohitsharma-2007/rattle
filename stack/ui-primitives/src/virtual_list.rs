//! A list of any length of which only the rows near the visible part are
//! built. The list is as tall as all its rows, so the scroll bar shows the
//! whole length, and each row built lies at its place in it.
//!
//! Rows may have different heights. One that was never shown counts with the
//! guess the app gives; once it is built the app measures it, and what the
//! user looks at stays in place when a height before it turns out other. The
//! focused row is always built, also when it is scrolled away, so focus is
//! not lost and Tab finds the list again.
//!
//! Up and Down move by a row, Page Up and Page Down by what fits, Home and
//! End jump, Enter or Space chooses. The app keeps the list in a part that
//! scrolls, such as a [`scroll_area`](crate::scroll_area): it says where that
//! is (`scroll`, `set_view`) and after each change puts it at `top`.

use crate::part::{bool_text, Part};
use crate::{Key, Reply, Target};
use std::ops::Range;
use ui::element::{BuildError, Element};

/// Rows built before and after the visible ones.
const MARGIN: usize = 5;

/// The heights of all rows, with sums over them that take a few steps to
/// read or change however long the list is (a binary indexed tree).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Heights {
    each: Vec<u32>,
    /// Slot `n` holds the sum of the last `lowest_bit(n)` rows before row `n`.
    sums: Vec<u64>,
}

fn lowest_bit(slot: usize) -> usize {
    slot & slot.wrapping_neg()
}

impl Heights {
    fn new(each: Vec<u32>) -> Heights {
        let mut sums = vec![0; each.len() + 1];
        for slot in 1..sums.len() {
            sums[slot] += u64::from(each[slot - 1]);
            let sum = sums[slot];
            if let Some(next) = sums.get_mut(slot + lowest_bit(slot)) {
                *next += sum;
            }
        }
        Heights { each, sums }
    }

    /// The height of all rows before `row`.
    fn before(&self, row: usize) -> u64 {
        let mut slot = row.min(self.each.len());
        let mut sum = 0;
        while slot > 0 {
            sum += self.sums[slot];
            slot -= lowest_bit(slot);
        }
        sum
    }

    fn set(&mut self, row: usize, height: u32) {
        let old = std::mem::replace(&mut self.each[row], height);
        let mut slot = row + 1;
        while let Some(sum) = self.sums.get_mut(slot) {
            *sum = *sum - u64::from(old) + u64::from(height);
            slot += lowest_bit(slot);
        }
    }

    /// The row `y` pixels from the top, the last one below the end.
    fn at(&self, y: u64) -> usize {
        let (mut slot, mut left) = (0, y);
        let mut step = self.sums.len().next_power_of_two();
        while step > 0 {
            if let Some(&sum) = self.sums.get(slot + step)
                && sum <= left
            {
                slot += step;
                left -= sum;
            }
            step /= 2;
        }
        slot.min(self.each.len().saturating_sub(1))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualList {
    guess: u32,
    heights: Heights,
    top: u64,
    view: u32,
    focused: usize,
    chosen: Option<usize>,
}

impl VirtualList {
    /// A list of `count` rows, each `guess` pixels high until measured.
    pub fn new(count: usize, guess: u32) -> VirtualList {
        let guess = guess.max(1);
        let heights = Heights::new(vec![guess; count]);
        VirtualList { guess, heights, top: 0, view: 0, focused: 0, chosen: None }
    }

    pub fn len(&self) -> usize {
        self.heights.each.len()
    }

    pub fn is_empty(&self) -> bool {
        self.heights.each.is_empty()
    }

    /// The height of the whole list in pixels.
    pub fn height(&self) -> u64 {
        self.heights.before(self.len())
    }

    /// How far down the visible part starts, in pixels.
    pub fn top(&self) -> u64 {
        self.top
    }

    pub fn chosen(&self) -> Option<usize> {
        self.chosen
    }

    /// The list now has `count` rows: some came or went at its end.
    pub fn set_len(&mut self, count: usize) {
        let mut each = std::mem::take(&mut self.heights.each);
        each.resize(count, self.guess);
        self.heights = Heights::new(each);
        self.focused = self.focused.min(count.saturating_sub(1));
        self.chosen = self.chosen.filter(|&row| row < count);
        self.scroll(self.top);
    }

    /// The visible part is `view` pixels high.
    pub fn set_view(&mut self, view: u32) {
        self.view = view;
        self.scroll(self.top);
    }

    /// The user scrolled to `top` pixels.
    pub fn scroll(&mut self, top: u64) {
        self.top = top.min(self.height().saturating_sub(u64::from(self.view)));
    }

    /// Row `row` was measured, `height` pixels high, a part of a pixel
    /// counted as one. Returns whether that is news; `top` may then have
    /// moved along, to keep the focused row in place if it shows, or else
    /// the first row that does.
    pub fn measured(&mut self, row: usize, height: u32) -> bool {
        let height = height.max(1);
        if self.heights.each.get(row).is_none_or(|&old| old == height) {
            return false;
        }
        let visible = self.visible();
        let still = if visible.contains(&self.focused) { self.focused } else { visible.start };
        let before = self.heights.before(still);
        self.heights.set(row, height);
        self.scroll((self.top + self.heights.before(still)).saturating_sub(before));
        true
    }

    /// The rows of which some part shows.
    fn visible(&self) -> Range<usize> {
        if self.is_empty() {
            return 0..0;
        }
        let last = (self.top + u64::from(self.view)).saturating_sub(1).max(self.top);
        self.heights.at(self.top)..self.heights.at(last) + 1
    }

    /// The rows to build: those that show, a few on both sides, and the
    /// focused one.
    pub fn built(&self) -> Vec<usize> {
        let visible = self.visible();
        let near = visible.start.saturating_sub(MARGIN)..(visible.end + MARGIN).min(self.len());
        let focused = self.focused..(self.focused + 1).min(self.len());
        let early = focused.clone().filter(|row| *row < near.start);
        let late = focused.filter(|row| *row >= near.end);
        early.chain(near.clone()).chain(late).collect()
    }

    /// Row `row` was clicked: chosen.
    pub fn click(&mut self, row: usize) -> Reply {
        if row >= self.len() {
            return Reply::default();
        }
        self.chosen = Some(row);
        Reply { chose: Some(row), ..self.go(row) }
    }

    /// Focuses `row` and scrolls as little as needed to show all of it, or
    /// its start if it is higher than the visible part.
    fn go(&mut self, row: usize) -> Reply {
        self.focused = row;
        let (start, end) = (self.heights.before(row), self.heights.before(row + 1));
        self.scroll(self.top.max(end.saturating_sub(u64::from(self.view))).min(start));
        Reply::focus(Target::Item(row))
    }

    pub fn key(&mut self, key: Key) -> Reply {
        if self.is_empty() {
            return Reply::default();
        }
        let (row, last) = (self.focused, self.len() - 1);
        let (start, view) = (self.heights.before(row), u64::from(self.view));
        let to = match key {
            Key::Enter | Key::Space => return self.click(row),
            Key::Down => row + 1,
            Key::Up => row.saturating_sub(1),
            // At least one row, also when a row is higher than what shows.
            Key::PageDown => self.heights.at(start + view).max(row + 1),
            Key::PageUp => self.heights.at(start.saturating_sub(view)).min(row.saturating_sub(1)),
            Key::Home => 0,
            Key::End => last,
            _ => return Reply::default(),
        };
        self.go(to.min(last))
    }

    /// The list, named `label`, with what `content` gives for each row it
    /// builds. It takes the height and the places of the rows as styles.
    pub fn view(&self, label: &str, content: impl Fn(usize) -> Element) -> Result<Element, BuildError> {
        let rows = self.built().into_iter().map(|row| {
            let top = self.heights.before(row);
            Part::new("div", "row")
                .key(&row.to_string())
                .attr("role", "option")
                .attr("aria-posinset", (row + 1).to_string())
                .attr("aria-setsize", self.len().to_string())
                .attr("aria-selected", bool_text(self.chosen == Some(row)))
                .attr("tabindex", if row == self.focused { "0" } else { "-1" })
                .attr("style", format!("position:absolute;top:{top}px;left:0;right:0"))
                .child(Ok(content(row)))
                .build()
        });
        Part::new("div", "list")
            .attr("role", "listbox")
            .attr("aria-label", label)
            .attr("style", format!("position:relative;height:{}px", self.height()))
            .children(rows)
            .build()
    }
}
