//! Line, bar, pie and histogram charts, drawn as SVG from plain data. A chart is an
//! element tree, so a page made on a server has it without any script, and
//! every renderer shows it.
//!
//! Owns: the data of a chart, its scale, its drawing, its legend and its
//! table. Never absorbs: colours, fonts or any platform call. Each series
//! carries `data-series` with its number, and is drawn in `currentColor`, so
//! a stylesheet gives it a colour by setting `color`.
//!
//! No chart needs its colours to be read: lines differ by their marks and
//! dashes, bars and slices by their hatching. A screen reader gets a table
//! with the numbers instead of the drawing.

mod bar;
mod draw;
mod histogram;
mod line;
mod pie;
pub mod scale;

use draw::{el, swatch, Swatch};
use ui::element::{BuildError, Element};

/// The largest number a chart shows: beyond it, sums could overflow.
const LARGEST: f64 = 1e300;

/// Hidden from the eye but not from a screen reader.
const UNSEEN: &str =
    "position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(50%);white-space:nowrap";

#[derive(Clone, Debug, PartialEq)]
struct Series {
    name: String,
    values: Vec<Option<f64>>,
}

/// The words and numbers of a chart, in the user's language.
pub struct Words<'a> {
    /// A number: 1,234.5 or 1.234,5.
    pub number: &'a dyn Fn(f64) -> String,
    /// A share between 0 and 1 as a percentage: "40%".
    pub percent: &'a dyn Fn(f64) -> String,
    /// What the labels are: "Month".
    pub label: &'a str,
    /// The heading over the percentages of a pie: "Share".
    pub share: &'a str,
    /// Said where there is no number: "No data".
    pub missing: &'a str,
}

/// The data of a chart: a label for each place, and one or more series with
/// a number, or none, for each label.
#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    id: String,
    title: String,
    labels: Vec<String>,
    series: Vec<Series>,
    width: u32,
    height: u32,
}

impl Chart {
    /// An empty chart. `id` must be the only one of its name on the page.
    pub fn new(id: &str, title: &str, labels: &[&str]) -> Chart {
        Chart {
            id: id.to_string(),
            title: title.to_string(),
            labels: labels.iter().map(|label| label.to_string()).collect(),
            series: Vec::new(),
            width: 640,
            height: 360,
        }
    }

    /// The chart with another series. A series too short is filled up with
    /// missing values, one too long is cut, and a number that is not finite
    /// is missing.
    pub fn series(mut self, name: &str, values: &[Option<f64>]) -> Chart {
        let known = |value: &Option<f64>| value.filter(|value| value.abs() <= LARGEST);
        let mut values: Vec<Option<f64>> = values.iter().map(known).collect();
        values.resize(self.labels.len(), None);
        self.series.push(Series { name: name.to_string(), values });
        self
    }

    /// The chart with these proportions, 640 by 360 if not said. It scales
    /// to the room it gets.
    pub fn size(mut self, width: u32, height: u32) -> Chart {
        (self.width, self.height) = (width.max(160), height.max(120));
        self
    }

    /// All numbers there are.
    fn numbers(&self) -> impl Iterator<Item = f64> {
        self.series.iter().flat_map(|series| series.values.iter().flatten().copied())
    }

    /// The title, the drawing, a legend and the table.
    fn figure(
        &self,
        kind: &str,
        drawing: Vec<Element>,
        legend: Vec<Element>,
        table: Element,
    ) -> Result<Element, BuildError> {
        let view_box = format!("0 0 {} {}", self.width, self.height);
        let svg = el("svg", &[("data-part", "drawing"), ("viewBox", &view_box), ("aria-hidden", "true")], drawing)?;
        let title = el("figcaption", &[("data-part", "title")], vec![Element::text(&self.title)])?;
        let mut parts = vec![title, svg];
        if !legend.is_empty() {
            parts.push(el("ul", &[("data-part", "legend"), ("aria-hidden", "true")], legend)?);
        }
        parts.push(el("div", &[("data-part", "numbers"), ("style", UNSEEN)], vec![table])?);
        el("figure", &[("data-part", "root"), ("data-chart", kind)], parts)
    }

    /// The name of each series beside what it is drawn with; with one series
    /// the title says it all.
    fn legend(&self, kind: Swatch) -> Result<Vec<Element>, BuildError> {
        if self.series.len() < 2 {
            return Ok(Vec::new());
        }
        self.series.iter().enumerate().map(|(at, series)| self.legend_row(kind, at, &series.name)).collect()
    }

    fn legend_row(&self, kind: Swatch, at: usize, name: &str) -> Result<Element, BuildError> {
        let row = vec![swatch(kind, &self.id, at)?, Element::text(name)];
        el("li", &[("data-part", "legend-item"), ("data-series", &at.to_string())], row)
    }

    /// The table of a line or bar chart: a row for each label, a column for
    /// each series.
    fn table(&self, words: &Words) -> Result<Element, BuildError> {
        let mut names = vec![words.label];
        names.extend(self.series.iter().map(|series| series.name.as_str()));
        let row = |(at, label): (usize, &String)| {
            let cells = self.series.iter().map(|series| number(series.values[at], words)).collect();
            (label.clone(), cells)
        };
        self.table_of(&names, self.labels.iter().enumerate().map(row).collect())
    }

    fn table_of(&self, names: &[&str], rows: Vec<(String, Vec<String>)>) -> Result<Element, BuildError> {
        let names: Result<Vec<Element>, BuildError> =
            names.iter().map(|name| el("th", &[("scope", "col")], vec![Element::text(name)])).collect();
        let head = el("thead", &[], vec![el("tr", &[], names?)?])?;
        let mut body = Vec::new();
        for (label, cells) in rows {
            let mut row = vec![el("th", &[("scope", "row")], vec![Element::text(&label)])?];
            for cell in cells {
                row.push(el("td", &[], vec![Element::text(&cell)])?);
            }
            body.push(el("tr", &[], row)?);
        }
        let caption = el("caption", &[], vec![Element::text(&self.title)])?;
        el("table", &[], vec![caption, head, el("tbody", &[], body)?])
    }
}

fn number(value: Option<f64>, words: &Words) -> String {
    value.map_or_else(|| words.missing.to_string(), |value| (words.number)(value))
}

#[cfg(test)]
mod tests;
