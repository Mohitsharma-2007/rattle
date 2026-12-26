//! A breadcrumb: the trail from the root of a site to the current page.
//! The last crumb is the current page, announced as such, and each crumb
//! before it is a link when it has an href and plain text otherwise.
//! Separators are decorative, so Tab reaches only the links.

use crate::part::Part;
use ui::element::{BuildError, Element};

/// One step of the trail: what it says and, before the current page,
/// where it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crumb {
    pub label: String,
    pub href: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Breadcrumb {
    items: Vec<Crumb>,
}

impl Breadcrumb {
    /// A trail of (label, href), the root first and the current page last.
    pub fn new(items: &[(&str, Option<&str>)]) -> Breadcrumb {
        Breadcrumb {
            items: items
                .iter()
                .map(|(label, href)| Crumb { label: label.to_string(), href: href.map(str::to_string) })
                .collect(),
        }
    }

    pub fn items(&self) -> &[Crumb] {
        &self.items
    }

    /// The trail, named `label`.
    pub fn view(&self, label: &str) -> Result<Element, BuildError> {
        let items = self.items.iter().enumerate().map(|(at, crumb)| {
            let current = at + 1 == self.items.len();
            let content = if current {
                Part::new("span", "page").attr("aria-current", "page").text(&crumb.label).build()
            } else if let Some(href) = &crumb.href {
                Part::new("a", "link").attr("href", href).text(&crumb.label).build()
            } else {
                Part::new("span", "text").text(&crumb.label).build()
            };
            let separator = (!current).then(|| {
                Part::new("span", "separator").attr("aria-hidden", "true").text("/").build()
            });
            Part::new("li", "item")
                .attr("data-state", if current { "current" } else { "trail" })
                .child(content)
                .children(separator)
                .build()
        });
        Part::new("nav", "root")
            .attr("aria-label", label)
            .child(Part::new("ol", "list").children(items).build())
            .build()
    }
}
