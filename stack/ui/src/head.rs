//! The document head, set from anywhere in the tree. See issue #320.
//!
//! Owns: the head markers (`title`, `meta`, `link`, `stylesheet`,
//! `style`, `script`, `module`) and `render_document`, which lifts them out of the page into
//! the document's `<head>`.
//! Never absorbs: rendering a node (`render.rs`) or any platform call.
//!
//! A marker is a `head` node with one child, placed where the component
//! draws, so it lives and goes with that component: a page without the
//! component has no trace of what it added. `render_document` keeps, in
//! tree order: the last title; for each meta `name` (or `property`) the
//! last content, where that name first came; every other entry once.
//! The properties it keeps, tested in `tests.rs`: two pages with different
//! titles and descriptions each get their own in the head, the inner
//! (later) one winning over a layout's; no marker is left in the body; a
//! value cannot leave its attribute or the title.

use crate::element::{Element, Node};
use crate::render::{escape_attr, render_to_string};

/// The tag of a marker. A `head` node cannot be inside a page's body, so a
/// component's own markup is never taken for one.
pub const MARKER: &str = "head";

fn marker(entry: Node) -> Element {
    Element::node(Node::new(MARKER).expect("a fixed tag").child(Element::node(entry)).expect("head is not void"))
}

fn tag(name: &str, attrs: &[(&str, &str)]) -> Node {
    attrs.iter().fold(Node::new(name).expect("a fixed tag"), |node, (n, v)| node.attr(n, v).expect("fixed names, once each"))
}

/// The page title. The last one in the tree wins.
pub fn title(text: &str) -> Element {
    marker(Node::new("title").expect("a fixed tag").child(Element::text(text)).expect("title is not void"))
}

/// `<meta name content>`: a description, robots, a Twitter card. The last
/// one of each name wins.
pub fn meta(name: &str, content: &str) -> Element {
    marker(tag("meta", &[("name", name), ("content", content)]))
}

/// `<meta property content>`, for Open Graph (`og:title`). The last one of
/// each property wins.
pub fn property(property: &str, content: &str) -> Element {
    marker(tag("meta", &[("property", property), ("content", content)]))
}

/// `<link rel href>`: a canonical URL, an icon, a preload.
pub fn link(rel: &str, href: &str) -> Element {
    marker(tag("link", &[("rel", rel), ("href", href)]))
}

/// A `<link>` entry with the given attributes, in order. For the typed
/// entries built elsewhere (`page_assets.rs`); names are fixed by callers.
pub(crate) fn link_with(attrs: &[(&str, &str)]) -> Element {
    marker(tag("link", attrs))
}

/// A style sheet.
pub fn stylesheet(href: &str) -> Element {
    link("stylesheet", href)
}

/// A `<style>` entry: a component's own CSS. Build it with
/// `style::Sheet`, which refuses text that could close the element.
pub fn style(css: &str) -> Element {
    marker(Node::new("style").expect("a fixed tag").child(Element::text(css)).expect("style is not void"))
}

/// A script, run after the page is read (`defer`).
pub fn script(src: &str) -> Element {
    marker(tag("script", &[("src", src), ("defer", "")]))
}

/// A JavaScript module, run after the page is read.
pub fn module(src: &str) -> Element {
    marker(tag("script", &[("type", "module"), ("src", src)]))
}

/// What a meta entry is keyed by: its name or property.
fn meta_key(node: &Node) -> Option<(String, String)> {
    if node.tag() != "meta" {
        return None;
    }
    node.attrs().iter().find(|(n, _)| n == "name" || n == "property").map(|(n, v)| (n.clone(), v.clone()))
}

/// Takes the markers out of `element`, in tree order, into `found`.
fn lift(element: &Element, found: &mut Vec<Node>) -> Option<Element> {
    let Element::Node(node) = element else { return Some(element.clone()) };
    if node.tag() == MARKER {
        for child in node.children() {
            if let Element::Node(entry) = child {
                found.push(entry.clone());
            }
        }
        return None;
    }
    let mut kept = node.clone();
    let children: Vec<Element> = node.children().iter().filter_map(|child| lift(child, found)).collect();
    *kept.children_mut() = children;
    Some(Element::Node(kept))
}

/// The whole document: the doctype, `<html lang>`, a head with the
/// character set and what the page's markers set, and the page as the
/// body, without its markers.
pub fn render_document(lang: &str, page: &Element) -> String {
    let mut found = Vec::new();
    let body = lift(page, &mut found);
    let mut entries: Vec<Node> = Vec::new();
    let mut title: Option<Node> = None;
    for entry in found {
        if entry.tag() == "title" {
            title = Some(entry);
        } else if let Some(key) = meta_key(&entry) {
            match entries.iter_mut().find(|e| meta_key(e).as_ref() == Some(&key)) {
                Some(earlier) => *earlier = entry,
                None => entries.push(entry),
            }
        } else if !entries.contains(&entry) {
            entries.push(entry);
        }
    }
    let mut out = String::from("<!DOCTYPE html><html lang=\"");
    escape_attr(lang, &mut out);
    out.push_str("\"><head><meta charset=\"utf-8\">");
    for entry in title.iter().chain(&entries) {
        out.push_str(&render_to_string(&Element::Node(entry.clone())));
    }
    out.push_str("</head><body>");
    if let Some(body) = body {
        out.push_str(&render_to_string(&body));
    }
    out.push_str("</body></html>");
    out
}
