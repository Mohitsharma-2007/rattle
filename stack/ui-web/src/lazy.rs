//! Code splitting: a part of an app built as its own Wasm app and loaded on
//! first use by `lazy.js`. The view renders the placeholder this makes
//! where the part goes; the main chunk holds none of the part's code.
//!
//! Owns the placeholder's shape and the rule for its source. Never absorbs
//! fetching or compiling, which `lazy.js` does in the browser.

use ui::element::{BuildError, Element, Node};

/// Why a placeholder was refused.
#[derive(Debug, PartialEq)]
pub enum LazyError {
    /// A source must be a relative path of letters, digits and `-._~/`
    /// ending in `.wasm`, so a chunk comes from the app's own site.
    BadSource(String),
    Build(BuildError),
}

/// `<ui-lazy src="…">`, keyed by its source so that moving between two
/// lazy parts replaces the element (and stops the old part) rather than
/// changing its source in place.
pub fn chunk(src: &str) -> Result<Element, LazyError> {
    if !is_source(src) {
        return Err(LazyError::BadSource(src.to_owned()));
    }
    let node = Node::new("ui-lazy").map_err(LazyError::Build)?.key(src);
    Ok(Element::node(node.attr("src", src).map_err(LazyError::Build)?))
}

pub(crate) fn is_source(src: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-._~/".contains(c);
    src.ends_with(".wasm")
        && src.chars().all(plain)
        // An empty part refuses a leading "/" (another site with "//") too.
        && src.split('/').all(|part| !part.is_empty() && part != "..")
}
