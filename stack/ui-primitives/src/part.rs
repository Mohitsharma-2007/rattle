//! Building the parts of a view, with the first build error kept.

use ui::element::{BuildError, Element, Node};

pub(crate) struct Part(Result<Node, BuildError>);

impl Part {
    /// A part with its `data-part` name, for styling.
    pub(crate) fn new(tag: &str, part: &str) -> Part {
        Part(Node::new(tag).and_then(|node| node.attr("data-part", part)))
    }

    pub(crate) fn attr(self, name: &str, value: impl AsRef<str>) -> Part {
        Part(self.0.and_then(|node| node.attr(name, value.as_ref())))
    }

    pub(crate) fn attr_if(self, keep: bool, name: &str, value: impl AsRef<str>) -> Part {
        if keep { self.attr(name, value) } else { self }
    }

    /// Names the part among its siblings, so that it stays the same element
    /// when others come and go before it.
    pub(crate) fn key(self, key: &str) -> Part {
        Part(self.0.map(|node| node.key(key)))
    }

    pub(crate) fn text(self, text: &str) -> Part {
        Part(self.0.and_then(|node| node.child(Element::text(text))))
    }

    pub(crate) fn child(self, child: Result<Element, BuildError>) -> Part {
        Part(self.0.and_then(|node| node.child(child?)))
    }

    pub(crate) fn children(self, children: impl IntoIterator<Item = Result<Element, BuildError>>) -> Part {
        children.into_iter().fold(self, Part::child)
    }

    pub(crate) fn build(self) -> Result<Element, BuildError> {
        self.0.map(Element::node)
    }
}

pub(crate) fn bool_text(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

pub(crate) fn open_text(open: bool) -> &'static str {
    if open { "open" } else { "closed" }
}
