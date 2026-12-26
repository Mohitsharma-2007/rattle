//! Each chart is read twice: its drawing by the parts and their places, and
//! its table through `ui::a11y`, the tree a screen reader gets.

mod bar;
mod histogram;
mod line;
mod pie;
mod scale;
mod table;

use crate::{Chart, Words};
use ui::element::{Element, Node};

static NUMBER: fn(f64) -> String = |number| format!("{number}");
static PERCENT: fn(f64) -> String = |share| format!("{}%", (share * 100.0).round());

fn words() -> Words<'static> {
    Words {
        number: &NUMBER,
        percent: &PERCENT,
        label: "Month",
        share: "Share",
        missing: "No data",
    }
}

/// Four months, with these numbers for each series.
fn months(series: &[[Option<f64>; 4]]) -> Chart {
    let chart = Chart::new("sales", "Sales", &["Jan", "Feb", "Mar", "Apr"]);
    ["Tea", "Milk", "Rice", "Salt", "Corn", "Eggs"]
        .into_iter()
        .zip(series)
        .fold(chart, |chart, (name, values)| chart.series(name, values))
}

/// The nodes with this `data-part`, in order.
fn parts<'a>(element: &'a Element, part: &str) -> Vec<&'a Node> {
    let Element::Node(node) = element else { return Vec::new() };
    let mine = (attr(node, "data-part") == Some(part)).then_some(node);
    mine.into_iter().chain(node.children().iter().flat_map(|child| parts(child, part))).collect()
}

fn attr<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
    node.attrs().iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
}

/// The value of attribute `name` on each node with this `data-part`.
fn attrs<'a>(element: &'a Element, part: &str, name: &str) -> Vec<&'a str> {
    parts(element, part).into_iter().map(|node| attr(node, name).unwrap()).collect()
}

/// The text in each node with this `data-part`.
fn texts(element: &Element, part: &str) -> Vec<String> {
    fn text(element: &Element) -> String {
        match element {
            Element::Text(text) => text.to_string(),
            Element::Node(node) => node.children().iter().map(text).collect(),
        }
    }
    parts(element, part).into_iter().map(|node| node.children().iter().map(text).collect()).collect()
}
