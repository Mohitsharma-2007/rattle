//! Line charts: a mark at each number and a line between neighbours. A
//! missing value leaves a gap; the line does not guess across it. The scale
//! goes from about the lowest number to the highest, not from zero.

use crate::draw::{line, mark, num, series, Plot, Swatch};
use crate::scale::Scale;
use crate::{Chart, Words};
use ui::element::{BuildError, Element};

impl Chart {
    /// The chart as lines, one for each series.
    pub fn line(&self, words: &Words) -> Result<Element, BuildError> {
        let plot = Plot::new(self, Scale::of(self.numbers(), false));
        let mut drawing = plot.axis(self, words)?;
        for (at, data) in self.series.iter().enumerate() {
            let mut path = String::new();
            let mut marks = Vec::new();
            let mut joined = false;
            for (place, value) in data.values.iter().enumerate() {
                if let Some(value) = value {
                    let (x, y) = (plot.x(place), plot.y(*value));
                    path += &format!("{}{} {}", if joined { "L" } else { "M" }, num(x), num(y));
                    marks.push(mark(at, x, y)?);
                }
                joined = value.is_some();
            }
            marks.insert(0, line(&path, at)?);
            drawing.push(series(at, marks)?);
        }
        self.figure("line", drawing, self.legend(Swatch::Line)?, self.table(words)?)
    }
}
