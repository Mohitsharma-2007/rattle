//! A navigation menu: the links of a site, some of them behind buttons that
//! each open a panel of links, one panel at a time. The links are links, not
//! the items of a menu, so Tab goes through them as through any others and a
//! screen reader counts them. Escape closes the open panel and gives focus
//! back to its button; focus or a click going elsewhere closes it too. The
//! link to the page the user is on says so, and so does the button it is
//! behind.

use crate::part::{bool_text, open_text, Part};
use crate::{Key, Reply, Target};
use ui::element::{BuildError, Element};

/// A link: its text and where it leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub text: String,
    pub href: String,
}

impl Link {
    pub fn new(text: &str, href: &str) -> Link {
        Link { text: text.to_string(), href: href.to_string() }
    }

    fn view(&self, current: &str) -> Result<Element, BuildError> {
        Part::new("a", "link")
            .attr("href", &self.href)
            .attr_if(self.href == current, "aria-current", "page")
            .text(&self.text)
            .build()
    }
}

/// One entry of the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Link(Link),
    /// A button named by the text, and the links behind it.
    Panel(String, Vec<Link>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavigationMenu {
    id: String,
    entries: Vec<Entry>,
    open: Option<usize>,
}

impl NavigationMenu {
    pub fn new(id: &str, entries: Vec<Entry>) -> NavigationMenu {
        NavigationMenu { id: id.to_string(), entries, open: None }
    }

    /// The entry whose panel is open.
    pub fn open(&self) -> Option<usize> {
        self.open
    }

    /// The button of `entry` was pressed: opens its panel in place of any
    /// other, or closes it.
    pub fn toggle(&mut self, entry: usize) {
        if let Some(Entry::Panel(..)) = self.entries.get(entry) {
            self.open = if self.open == Some(entry) { None } else { Some(entry) };
        }
    }

    /// Focus or a click went outside the menu, or a link was followed.
    pub fn leave(&mut self) {
        self.open = None;
    }

    /// A key anywhere in the menu. `Target::Item` is the entry whose button
    /// takes focus.
    pub fn key(&mut self, key: Key) -> Reply {
        match self.open {
            Some(entry) if key == Key::Escape => {
                self.open = None;
                Reply::focus(Target::Item(entry))
            }
            _ => Reply::default(),
        }
    }

    /// The menu, a navigation landmark named `label`. `current` is the
    /// address of the page the user is on, as its link writes it.
    pub fn view(&self, label: &str, current: &str) -> Result<Element, BuildError> {
        let entries = self.entries.iter().enumerate().map(|(at, entry)| {
            let item = Part::new("li", "entry");
            match entry {
                Entry::Link(link) => item.child(link.view(current)).build(),
                Entry::Panel(text, links) => {
                    let panel = format!("{}-panel-{at}", self.id);
                    let open = self.open == Some(at);
                    let here = links.iter().any(|link| link.href == current);
                    let links = links.iter().map(|link| Part::new("li", "item").child(link.view(current)).build());
                    item.child(
                        Part::new("button", "trigger")
                            .attr("type", "button")
                            .attr("aria-expanded", bool_text(open))
                            .attr("aria-controls", &panel)
                            .attr_if(here, "aria-current", "true")
                            .attr("data-state", open_text(open))
                            .text(text)
                            .build(),
                    )
                    .child(
                        Part::new("ul", "panel")
                            .attr("id", &panel)
                            .attr("aria-label", text)
                            .attr("data-state", open_text(open))
                            .attr_if(!open, "hidden", "")
                            .children(links)
                            .build(),
                    )
                    .build()
                }
            }
        });
        Part::new("nav", "navigation")
            .attr("aria-label", label)
            .child(Part::new("ul", "entries").children(entries).build())
            .build()
    }
}
