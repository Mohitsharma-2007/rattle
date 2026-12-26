//! The pieces charts are drawn with: nodes, coordinates, marks, hatching,
//! and the plot with its axis that lines and bars share.

use crate::scale::Scale;
use crate::{Chart, Words};
use ui::element::{BuildError, Element, Node};

pub(crate) fn el(tag: &str, attrs: &[(&str, &str)], children: Vec<Element>) -> Result<Element, BuildError> {
    let node = attrs.iter().try_fold(Node::new(tag)?, |node, (name, value)| node.attr(name, value))?;
    Ok(Element::node(children.into_iter().try_fold(node, Node::child)?))
}

/// A coordinate, to a hundredth.
pub(crate) fn num(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    // Adding zero turns -0 into 0.
    format!("{}", rounded + 0.0)
}

/// What a legend shows beside a name.
#[derive(Clone, Copy)]
pub(crate) enum Swatch {
    Line,
    Fill,
}

pub(crate) fn swatch(kind: Swatch, id: &str, series: usize) -> Result<Element, BuildError> {
    let drawn = match kind {
        Swatch::Line => vec![line("M0 8H32", series)?, mark(series, 16.0, 8.0)?],
        Swatch::Fill => {
            vec![el("rect", &[("width", "32"), ("height", "16"), ("fill", &fill(id, series))], Vec::new())?]
        }
    };
    el("svg", &[("data-part", "swatch"), ("viewBox", "0 0 32 16"), ("width", "32"), ("height", "16")], drawn)
}

/// The line of a series. With the marks, 16 series all look different.
pub(crate) fn line(path: &str, series: usize) -> Result<Element, BuildError> {
    let dashes = ["none", "8 4", "2 3", "12 4 2 4"][(series + series / 4) % 4];
    let attrs = [
        ("data-part", "line"),
        ("d", path),
        ("fill", "none"),
        ("stroke", "currentColor"),
        ("stroke-width", "2"),
        ("stroke-dasharray", dashes),
    ];
    el("path", &attrs, Vec::new())
}

/// The mark of a series around a point: a disc, a square, a triangle or a
/// diamond.
pub(crate) fn mark(series: usize, x: f64, y: f64) -> Result<Element, BuildError> {
    let shape = ["M-4 0a4 4 0 1 0 8 0a4 4 0 1 0 -8 0z", "M-4 -4H4V4H-4z", "M0 -5L5 4H-5z", "M0 -6L6 0L0 6L-6 0z"];
    let place = format!("translate({} {})", num(x), num(y));
    let attrs = [("data-part", "mark"), ("d", shape[series % 4]), ("transform", &place), ("fill", "currentColor")];
    el("path", &attrs, Vec::new())
}

fn hatch_id(id: &str, series: usize) -> String {
    format!("{id}-hatch-{series}")
}

/// The first series is filled, the others are hatched.
pub(crate) fn fill(id: &str, series: usize) -> String {
    if series == 0 { "currentColor".to_string() } else { format!("url(#{})", hatch_id(id, series)) }
}

/// The hatching of `count` series: four directions, then the same with
/// wider gaps, and so on, so that no two are alike.
pub(crate) fn hatches(id: &str, count: usize) -> Result<Element, BuildError> {
    let hatch = |series: usize| {
        let turn = format!("rotate({})", [45, 135, 0, 90][(series - 1) % 4]);
        let gap = (6 + (series - 1) / 4 * 5).to_string();
        let stripe = [("width", gap.as_str()), ("height", "3"), ("fill", "currentColor")];
        let attrs = [
            ("id", hatch_id(id, series)),
            ("data-series", series.to_string()),
            ("width", gap.clone()),
            ("height", gap.clone()),
            ("patternUnits", "userSpaceOnUse".to_string()),
            ("patternTransform", turn),
        ];
        let attrs: Vec<(&str, &str)> = attrs.iter().map(|(name, value)| (*name, value.as_str())).collect();
        el("pattern", &attrs, vec![el("rect", &stripe, Vec::new())?])
    };
    el("defs", &[], (1..count).map(hatch).collect::<Result<_, _>>()?)
}

/// What belongs to one series, for its colour.
pub(crate) fn series(at: usize, children: Vec<Element>) -> Result<Element, BuildError> {
    el("g", &[("data-part", "series"), ("data-series", &at.to_string())], children)
}

pub(crate) fn words_at(part: &str, x: f64, y: f64, anchor: &str, text: &str) -> Result<Element, BuildError> {
    let (x, y) = (num(x), num(y));
    let attrs =
        [("data-part", part), ("x", x.as_str()), ("y", y.as_str()), ("text-anchor", anchor), ("fill", "currentColor")];
    el("text", &attrs, vec![Element::text(text)])
}

/// The room for the numbers left of the plot and the labels below it.
const LEFT: f64 = 64.0;
const BELOW: f64 = 28.0;
/// Room above and to the right, for half a number or label.
const EDGE: f64 = 16.0;
/// The least room for a label, so that they do not run into each other.
const LABEL: f64 = 72.0;

/// Where lines and bars are drawn.
pub(crate) struct Plot {
    pub(crate) scale: Scale,
    /// The room of one label.
    pub(crate) band: f64,
    width: f64,
    height: f64,
}

impl Plot {
    pub(crate) fn new(chart: &Chart, scale: Scale) -> Plot {
        let (width, height) = (f64::from(chart.width), f64::from(chart.height));
        let band = (width - LEFT - EDGE) / chart.labels.len().max(1) as f64;
        Plot { scale, band, width, height }
    }

    /// The middle of the room of label `at`.
    pub(crate) fn x(&self, at: usize) -> f64 {
        LEFT + (at as f64 + 0.5) * self.band
    }

    pub(crate) fn y(&self, number: f64) -> f64 {
        let bottom = self.height - BELOW;
        bottom - self.scale.share(number) * (bottom - EDGE)
    }

    /// The axis: a line across at each round number, and the labels, as many
    /// as there is room for. Without any number it says so.
    pub(crate) fn axis(&self, chart: &Chart, words: &Words) -> Result<Vec<Element>, BuildError> {
        let mut parts = Vec::new();
        for tick in self.scale.ticks() {
            let path = format!("M{} {}H{}", num(LEFT), num(self.y(tick)), num(self.width - EDGE));
            let part = if tick == 0.0 { "zero" } else { "grid" };
            let faint = if tick == 0.0 { "1" } else { "0.2" };
            let attrs = [("data-part", part), ("d", &path), ("stroke", "currentColor"), ("stroke-opacity", faint)];
            parts.push(el("path", &attrs, Vec::new())?);
            parts.push(words_at("number", LEFT - 8.0, self.y(tick) + 4.0, "end", &(words.number)(tick))?);
        }
        let every = (LABEL / self.band).ceil().max(1.0) as usize;
        for (at, label) in chart.labels.iter().enumerate().step_by(every) {
            parts.push(words_at("label", self.x(at), self.height - 8.0, "middle", label)?);
        }
        if chart.numbers().next().is_none() {
            parts.push(words_at("missing", self.width / 2.0, self.height / 2.0, "middle", words.missing)?);
        }
        Ok(parts)
    }
}
