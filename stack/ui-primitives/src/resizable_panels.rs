//! Panels side by side, or one above the other, with dividers the user can
//! move: by dragging, or with the arrow keys along the row, Page Up and Page
//! Down for a bigger step, and Home and End for as far as it goes. A divider
//! moves only the two panels beside it, and none gets smaller than its
//! smallest size.
//!
//! When the whole gets another size, the room beyond the smallest sizes is
//! shared as before. The shares are kept as the user left them, so a window
//! made narrow and wide again shows the panels as they were.

use crate::part::Part;
use crate::roving::Orientation;
use crate::Key;
use ui::element::{BuildError, Element};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Panel {
    name: String,
    smallest: u32,
    /// The room it had beyond its smallest size when a divider last moved.
    share: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResizablePanels {
    id: String,
    along: Orientation,
    panels: Vec<Panel>,
    total: u32,
}

impl ResizablePanels {
    /// Panels in a row (`Horizontal`) or a column, each with its name, its
    /// size and its smallest size in pixels. They fill the sum of the sizes
    /// until `resize` says otherwise.
    pub fn new(id: &str, along: Orientation, panels: &[(&str, u32, u32)]) -> ResizablePanels {
        let panels: Vec<Panel> = panels
            .iter()
            .map(|&(name, size, smallest)| Panel {
                name: name.to_string(),
                smallest,
                share: size.saturating_sub(smallest),
            })
            .collect();
        let size = |panel: &Panel| u64::from(panel.smallest) + u64::from(panel.share);
        let total = u32::try_from(panels.iter().map(size).sum::<u64>()).unwrap_or(u32::MAX);
        ResizablePanels { id: id.to_string(), along, panels, total }
    }

    /// The room for all panels together, without the dividers, is now
    /// `total` pixels. With less than the smallest sizes need, the panels
    /// keep those and reach over the edge.
    pub fn resize(&mut self, total: u32) {
        self.total = total;
    }

    /// The size of each panel in pixels.
    pub fn sizes(&self) -> Vec<u32> {
        let needed: u64 = self.panels.iter().map(|panel| u64::from(panel.smallest)).sum();
        let spare = u64::from(self.total).saturating_sub(needed);
        let shares: u64 = self.panels.iter().map(|panel| u64::from(panel.share)).sum();
        // With no room to go by, all get the same.
        let share = |panel: &Panel| if shares == 0 { 1 } else { u64::from(panel.share) };
        let all: u64 = self.panels.iter().map(share).sum();
        // Each edge is rounded, not each size, so the sizes add up.
        let edge = |before: u64| u128::from(spare) * u128::from(before) / u128::from(all);
        let mut before = 0;
        self.panels
            .iter()
            .map(|panel| {
                let from = edge(before);
                before += share(panel);
                panel.smallest + u32::try_from(edge(before) - from).unwrap_or(0)
            })
            .collect()
    }

    /// Divider `divider`, the one after the panel of that number, was
    /// dragged to `at` pixels from the start of the first panel, the
    /// dividers before it not counted. Returns whether it moved.
    pub fn drag(&mut self, divider: usize, at: i64) -> bool {
        let before: i64 = self.sizes().iter().take(divider).map(|&size| i64::from(size)).sum();
        self.set(divider, at.saturating_sub(before))
    }

    /// Makes the panel before `divider` `size` pixels, as far as it goes.
    fn set(&mut self, divider: usize, size: i64) -> bool {
        let mut sizes = self.sizes();
        if divider + 1 >= sizes.len() {
            return false;
        }
        let (low, high) = self.limits(&sizes, divider);
        let size = u32::try_from(size.clamp(i64::from(low), i64::from(high))).unwrap_or(low);
        if size == sizes[divider] {
            return false;
        }
        sizes[divider + 1] = sizes[divider + 1] + sizes[divider] - size;
        sizes[divider] = size;
        for (panel, size) in self.panels.iter_mut().zip(sizes) {
            panel.share = size - panel.smallest;
        }
        true
    }

    /// The smallest and largest size of the panel before `divider`.
    fn limits(&self, sizes: &[u32], divider: usize) -> (u32, u32) {
        let after = sizes[divider + 1] - self.panels[divider + 1].smallest;
        (self.panels[divider].smallest, sizes[divider].saturating_add(after))
    }

    /// A key on `divider`. Returns whether it moved.
    pub fn key(&mut self, divider: usize, key: Key) -> bool {
        let Some(&size) = self.sizes().get(divider) else { return false };
        let (back, on) = match self.along {
            Orientation::Horizontal => (Key::Left, Key::Right),
            Orientation::Vertical => (Key::Up, Key::Down),
        };
        // A fiftieth of the whole, or a tenth.
        let (small, big) = (i64::from((self.total / 50).max(1)), i64::from((self.total / 10).max(1)));
        let by = match key {
            Key::Home => -i64::from(u32::MAX),
            Key::End => i64::from(u32::MAX),
            Key::PageUp => -big,
            Key::PageDown => big,
            key if key == back => -small,
            key if key == on => small,
            _ => return false,
        };
        self.set(divider, i64::from(size) + by)
    }

    /// The panels with `bodies` in them, and between each two a divider that
    /// says how much of the whole the panel before it takes, in percent.
    pub fn view(&self, bodies: Vec<Element>) -> Result<Element, BuildError> {
        let sizes = self.sizes();
        let whole = sizes.iter().map(|&size| u64::from(size)).sum::<u64>().max(1);
        let percent = |size: u32| (u64::from(size) * 100 / whole).to_string();
        let panel_id = |at: usize| format!("{}-{at}", self.id);
        // A row of panels has upright dividers.
        let (row, divider_is) = match self.along {
            Orientation::Horizontal => ("horizontal", "vertical"),
            Orientation::Vertical => ("vertical", "horizontal"),
        };
        let mut root = Part::new("div", "root").attr("data-orientation", row);
        for (at, ((panel, body), &size)) in self.panels.iter().zip(bodies).zip(&sizes).enumerate() {
            root = root.child(
                Part::new("div", "panel")
                    .attr("id", panel_id(at))
                    .attr("style", format!("flex:0 0 {size}px"))
                    .child(Ok(body))
                    .build(),
            );
            if at + 1 < sizes.len() {
                let (low, high) = self.limits(&sizes, at);
                root = root.child(
                    Part::new("div", "divider")
                        .attr("role", "separator")
                        .attr("tabindex", "0")
                        .attr("aria-label", &panel.name)
                        .attr("aria-controls", panel_id(at))
                        .attr("aria-orientation", divider_is)
                        .attr("aria-valuemin", percent(low))
                        .attr("aria-valuemax", percent(high))
                        .attr("aria-valuenow", percent(size))
                        .build(),
                );
            }
        }
        root.build()
    }
}
