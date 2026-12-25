//! Islands: the parts of a static page that run in the browser (issue #1368).
//!
//! Owns: `Island`, a component drawn with what the browser needs to start it
//! (its name, the Wasm file that holds its code and its first state), and the
//! rules for the name and against an island inside another.
//! Never absorbs: writing the state or choosing the file (`ui_web::hydration::island`
//! makes the usual `Island`), or loading one (`islands.js` in `ui-web`).
//!
//! `markup!` puts one on a tag of the page's choice:
//!
//! ```ignore
//! markup!(div { class: "likes", island: island::<Counter>("islands.wasm", "counter", &first) })
//! ```
//!
//! The tag gets the three attributes below, which are escaped as any other,
//! and the component's view as its one child. The rest of the page stays
//! HTML with no code.

use crate::element::{BuildError, Element};

/// The attribute with the island's name. The browser calls the export
/// `island_NAME` of the island's Wasm file.
pub const NAME: &str = "data-ui-island";
/// The attribute with the Wasm file, a path from where `islands.js` is.
pub const SOURCE: &str = "data-ui-src";
/// The attribute with the first state as JSON, as in any page that hydrates.
pub const STATE: &str = "data-ui-state";

/// A component's first view and what starts it in the browser.
#[derive(Clone, Debug, PartialEq)]
pub struct Island {
    name: String,
    source: String,
    state: String,
    view: Element,
}

impl Island {
    /// Refuses a name that cannot end a function's name, and a view with an
    /// island in it, since both would be apps that own the same nodes. Whether
    /// the file has the island's export is seen only in the browser.
    pub fn new(name: &str, source: &str, state: &str, view: Element) -> Result<Island, BuildError> {
        if !is_name(name) {
            return Err(BuildError::Island(format!(
                "{name:?} is no name for an island: use a lowercase letter, then lowercase letters, digits or `_`"
            )));
        }
        if let Some(inner) = island_in(&view) {
            return Err(BuildError::Island(format!(
                "island `{inner}` is inside the view of island `{name}`: put the two side by side in the page, \
                 or make `{inner}` an ordinary part of `{name}`, whose view then draws it without `island:`"
            )));
        }
        Ok(Island { name: name.to_owned(), source: source.to_owned(), state: state.to_owned(), view })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The attributes for the tag around the view, and the view.
    pub(crate) fn into_parts(self) -> ([(String, String); 3], Element) {
        let attrs = [(NAME, self.name), (SOURCE, self.source), (STATE, self.state)];
        (attrs.map(|(name, value)| (name.to_owned(), value)), self.view)
    }
}

/// A lowercase letter, then lowercase letters, digits or `_`: the end of a
/// Rust function's name. `islands.js` has the same rule.
fn is_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// The name of the first island in `element`.
fn island_in(element: &Element) -> Option<&str> {
    let Element::Node(node) = element else { return None };
    match node.attrs().iter().find(|(name, _)| name == NAME) {
        Some((_, name)) => Some(name),
        None => node.children().iter().find_map(island_in),
    }
}
