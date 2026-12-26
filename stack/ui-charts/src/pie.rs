//! Pie charts: the shares of a whole, clockwise from the top, in the order
//! given. A pie shows the first series only. What is missing, zero or below
//! zero is no part of a whole: it gets no slice and no share, but it is in
//! the table with its number.

use crate::draw::{el, fill, hatches, num, series, words_at, Swatch};
use crate::{number, Chart, Words};
use std::f64::consts::TAU;
use ui::element::{BuildError, Element};

impl Chart {
    /// The first series as a pie, a slice for each label.
    pub fn pie(&self, words: &Words) -> Result<Element, BuildError> {
        let none = vec![None; self.labels.len()];
        let values = self.series.first().map_or(&none, |series| &series.values);
        let part = |value: &Option<f64>| value.filter(|value| *value > 0.0);
        let whole: f64 = values.iter().filter_map(part).sum();
        let share = |value: &Option<f64>| part(value).map(|value| value / whole);

        let (middle_x, middle_y) = (f64::from(self.width) / 2.0, f64::from(self.height) / 2.0);
        let radius = middle_x.min(middle_y) - 8.0;
        let edge = |turn: f64| {
            let (sin, cos) = (turn * TAU).sin_cos();
            format!("{} {}", num(middle_x + radius * sin), num(middle_y - radius * cos))
        };
        let mut drawing = vec![hatches(&self.id, self.labels.len())?];
        let mut legend = Vec::new();
        let mut rows = Vec::new();
        let mut from = 0.0;
        for (at, (label, value)) in self.labels.iter().zip(values).enumerate() {
            let said = share(value).map_or_else(|| words.missing.to_string(), words.percent);
            rows.push((label.clone(), vec![number(*value, words), said.clone()]));
            let Some(share) = share(value) else { continue };
            legend.push(self.legend_row(Swatch::Fill, at, &format!("{label} {said}"))?);
            let to = from + share;
            let filled = fill(&self.id, at);
            let (r, x, y) = (num(radius), num(middle_x), num(middle_y));
            let drawn = [("data-part", "slice"), ("fill", filled.as_str()), ("stroke", "currentColor")];
            let slice = if share > 0.9999 {
                // An arc that ends where it starts draws nothing.
                el("circle", &[&drawn[..], &[("cx", &x), ("cy", &y), ("r", &r)]].concat(), Vec::new())?
            } else {
                let large = u8::from(share > 0.5);
                let path = format!("M{x} {y}L{}A{r} {r} 0 {large} 1 {}z", edge(from), edge(to));
                el("path", &[&drawn[..], &[("d", &path)]].concat(), Vec::new())?
            };
            drawing.push(series(at, vec![slice])?);
            from = to;
        }
        if legend.is_empty() {
            drawing.push(words_at("missing", middle_x, middle_y, "middle", words.missing)?);
        }
        let name = self.series.first().map_or(self.title.as_str(), |series| &series.name);
        self.figure("pie", drawing, legend, self.table_of(&[words.label, name, words.share], rows)?)
    }
}
