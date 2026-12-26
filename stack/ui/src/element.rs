//! The element tree: what a component returns and what the renderers read.
//!
//! Owns: `Element`, `Node`, name validation and the constructors.
//! Never absorbs: rendering, diffing or any platform call.

use std::collections::BTreeSet;

/// One piece of a user interface: text, or a node with children.
#[derive(Clone, Debug, PartialEq)]
pub enum Element {
    Text(String),
    Node(Node),
}

/// A tag with attributes and children. A key, when present, names the
/// node among its siblings, so a diff moves it instead of rebuilding it.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    tag: String,
    key: Option<String>,
    attrs: Vec<(String, String)>,
    children: Vec<Element>,
}

/// Elements that HTML writes with no closing tag and no children.
pub const VOID_TAGS: [&str; 13] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

/// A tag or attribute name: an ASCII letter, then letters, digits or `-`.
/// Anything else could close a tag or open an attribute, so it is refused.
pub fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Why a tree can't be built.
#[derive(Clone, Debug, PartialEq)]
pub enum BuildError {
    BadTag(String),
    BadAttribute(String),
    DuplicateAttribute(String),
    DuplicateKey(String),
    ChildOfVoid(String),
    /// An island (`island.rs`) that cannot run, and what to do instead.
    Island(String),
}

impl Element {
    pub fn text(text: &str) -> Element {
        Element::Text(text.to_string())
    }

    pub fn node(node: Node) -> Element {
        Element::Node(node)
    }
}

impl Node {
    /// A node with no attributes or children; refuses a bad tag name.
    pub fn new(tag: &str) -> Result<Node, BuildError> {
        if !is_name(tag) {
            return Err(BuildError::BadTag(tag.to_string()));
        }
        Ok(Node {
            tag: crate::svg::tag_name(tag),
            key: None,
            attrs: Vec::new(),
            children: Vec::new(),
        })
    }

    pub fn key(mut self, key: &str) -> Node {
        self.key = Some(key.to_string());
        self
    }

    /// Adds an attribute; refuses a bad or repeated name. A name with a
    /// `:` must be one of SVG's prefixed names, such as `xlink:href`.
    pub fn attr(mut self, name: &str, value: &str) -> Result<Node, BuildError> {
        if !is_name(name) && !crate::svg::is_prefixed(name) {
            return Err(BuildError::BadAttribute(name.to_string()));
        }
        let name = crate::svg::attr_name(name);
        if self.attrs.iter().any(|(n, _)| *n == name) {
            return Err(BuildError::DuplicateAttribute(name));
        }
        self.attrs.push((name, value.to_string()));
        Ok(self)
    }

    /// Refuse children of void tags and duplicate keys among siblings.
    pub fn child(mut self, child: Element) -> Result<Node, BuildError> {
        if self.is_void() {
            return Err(BuildError::ChildOfVoid(self.tag.clone()));
        }
        if let Element::Node(node) = &child
            && let Some(key) = node.key_of()
            && self.children.iter().any(|child| {
                matches!(child, Element::Node(sibling) if sibling.key_of() == Some(key))
            })
        {
            return Err(BuildError::DuplicateKey(key.to_string()));
        }
        self.children.push(child);
        Ok(self)
    }

    /// Append a list in order. Check the whole sibling group once so each
    /// new keyed row costs a set insertion instead of a scan of older rows.
    pub fn with_children(mut self, children: impl IntoIterator<Item = Element>) -> Result<Node, BuildError> {
        if self.is_void() {
            return match children.into_iter().next() {
                None => Ok(self),
                Some(_) => Err(BuildError::ChildOfVoid(self.tag)),
            };
        }
        self.children.extend(children);
        let mut keys = BTreeSet::new();
        for child in &self.children {
            if let Element::Node(node) = child
                && let Some(key) = node.key_of()
                && !keys.insert(key)
            {
                return Err(BuildError::DuplicateKey(key.to_string()));
            }
        }
        Ok(self)
    }

    pub fn tag(&self) -> &str {
        &self.tag
    }

    pub fn key_of(&self) -> Option<&str> {
        self.key.as_deref()
    }

    pub fn attrs(&self) -> &[(String, String)] {
        &self.attrs
    }

    pub fn children(&self) -> &[Element] {
        &self.children
    }

    pub fn is_void(&self) -> bool {
        VOID_TAGS.contains(&self.tag.as_str())
    }

    pub(crate) fn children_mut(&mut self) -> &mut Vec<Element> {
        &mut self.children
    }

    pub(crate) fn set_attrs(&mut self, attrs: Vec<(String, String)>) {
        self.attrs = attrs;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_refuse_what_could_break_out_of_a_tag() {
        for bad in ["", "1a", "a b", "a>", "a\"", "a=b", "a/", "-a", "é"] {
            assert!(!is_name(bad), "{bad:?} was accepted");
        }
        for good in ["a", "div", "data-x", "h1"] {
            assert!(is_name(good), "{good:?} was refused");
        }
    }

    #[test]
    fn builder_refuses_bad_trees() {
        assert_eq!(Node::new("a b"), Err(BuildError::BadTag("a b".into())));
        let dup = Node::new("p").unwrap().attr("id", "1").unwrap().attr("ID", "2");
        assert_eq!(dup, Err(BuildError::DuplicateAttribute("id".into())));
        let void = Node::new("br").unwrap().child(Element::text("x"));
        assert_eq!(void, Err(BuildError::ChildOfVoid("br".into())));
    }
}
