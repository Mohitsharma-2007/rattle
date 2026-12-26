//! Pagination: a page of a known number of pages, moved by Previous and
//! Next or by choosing a number. The current page is marked, long ranges
//! keep the ends and a window around it, and every control is a native
//! button, so Tab then Enter or Space is the keyboard.

use crate::part::Part;
use ui::element::{BuildError, Element};

/// A page among `pages`, 1-based. With no pages there is no page, `0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pagination {
    page: usize,
    pages: usize,
}

impl Pagination {
    /// The pagination over `pages` pages, on `page` clamped into them.
    pub fn new(pages: usize, page: usize) -> Pagination {
        let mut pagination = Pagination { page: 0, pages };
        pagination.set(page);
        pagination
    }

    /// The current page, 1-based, or `0` when there are no pages.
    pub fn page(&self) -> usize {
        self.page
    }

    pub fn pages(&self) -> usize {
        self.pages
    }

    /// Goes to `page`, clamped into `1..=pages` (`0` with no pages).
    /// Returns the page kept.
    pub fn set(&mut self, page: usize) -> usize {
        let pages = self.pages;
        self.page = if pages == 0 { 0 } else { page.clamp(1, pages) };
        self.page
    }

    /// Goes one page back and returns it, or `None` at the first page.
    pub fn previous(&mut self) -> Option<usize> {
        if self.page <= 1 {
            return None;
        }
        self.page -= 1;
        Some(self.page)
    }

    /// Goes one page forward and returns it, or `None` at the last page.
    pub fn next(&mut self) -> Option<usize> {
        if self.page >= self.pages {
            return None;
        }
        self.page += 1;
        Some(self.page)
    }

    /// The page numbers to show, `None` for a gap: all of them for up to
    /// seven pages, otherwise a window of five around the current page
    /// with the first and last page kept.
    pub fn numbers(&self) -> Vec<Option<usize>> {
        if self.pages == 0 {
            return Vec::new();
        }
        if self.pages <= 7 {
            return (1..=self.pages).map(Some).collect();
        }
        let start = self.page.saturating_sub(2).clamp(1, self.pages - 4);
        let end = start + 4;
        let mut numbers = Vec::new();
        if start > 1 {
            numbers.push(Some(1));
            if start > 2 {
                numbers.push(None);
            }
        }
        numbers.extend((start..=end).map(Some));
        if end < self.pages {
            if end + 1 < self.pages {
                numbers.push(None);
            }
            numbers.push(Some(self.pages));
        }
        numbers
    }

    /// The pagination, named `label`.
    pub fn view(&self, label: &str) -> Result<Element, BuildError> {
        let item = |part: Result<Element, BuildError>| Part::new("li", "item").child(part).build();
        let previous = Part::new("button", "previous")
            .attr("type", "button")
            .attr("data-state", if self.page <= 1 { "disabled" } else { "enabled" })
            .attr_if(self.page <= 1, "disabled", "")
            .text("Previous")
            .build();
        let next = Part::new("button", "next")
            .attr("type", "button")
            .attr("data-state", if self.page >= self.pages { "disabled" } else { "enabled" })
            .attr_if(self.page >= self.pages, "disabled", "")
            .text("Next")
            .build();
        let numbers = self.numbers();
        let mut pages = Vec::new();
        for (at, number) in numbers.iter().enumerate() {
            let Some(number) = number else { continue };
            // A gap is a mark after the page before it, never a stop of its own.
            let gap = numbers.get(at + 1) == Some(&None);
            let text = number.to_string();
            let part = if *number == self.page {
                Part::new("span", "page")
                    .attr("data-state", "active")
                    .attr("aria-current", "page")
                    .text(&text)
            } else {
                Part::new("button", "page")
                    .attr("type", "button")
                    .attr("data-state", "inactive")
                    .attr("aria-label", format!("Page {number}"))
                    .text(&text)
            };
            let part = if gap {
                part.child(Part::new("span", "ellipsis").attr("aria-hidden", "true").text("…").build())
            } else {
                part
            };
            pages.push(item(part.build()));
        }
        Part::new("nav", "root")
            .attr("aria-label", label)
            .child(
                Part::new("ul", "list")
                    .child(item(previous))
                    .children(pages)
                    .child(item(next))
                    .build(),
            )
            .build()
    }
}
