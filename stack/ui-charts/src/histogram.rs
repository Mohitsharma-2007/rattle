//! Histograms: count each series' measurements in the same round ranges.
//! Missing measurements do not count as zero.

use crate::scale::Scale;
use crate::{Chart, Series, Words};
use ui::element::{BuildError, Element};

impl Chart {
    /// A histogram with round range edges chosen from all of the series.
    /// Ranges include the lower edge but not the upper edge, except that
    /// the last range includes both. Use `Words::label` to name the ranges.
    pub fn histogram(&self, words: &Words) -> Result<Element, BuildError> {
        let mut edges = Scale::of(self.numbers(), false).ticks();
        let last = edges.len() - 1;
        // Converting an endpoint from step units can round it inward.
        for value in self.numbers() {
            edges[0] = edges[0].min(value);
            edges[last] = edges[last].max(value);
        }
        let labels = edges.windows(2).enumerate().map(|(at, pair)| {
            let end = if at + 1 == last { ']' } else { ')' };
            format!("[{}, {}{end}", (words.number)(pair[0]), (words.number)(pair[1]))
        }).collect();
        let series = self.series.iter().map(|data| {
            let mut counts = vec![0.0; last];
            for value in data.values.iter().flatten() {
                // An interior edge puts a measurement in the next range.
                // The outside two edges do not split ranges.
                let at = edges[1..last].partition_point(|edge| edge <= value);
                counts[at] += 1.0;
            }
            let has_data = counts.iter().any(|count| *count > 0.0);
            let values = counts.into_iter().map(|count| has_data.then_some(count)).collect();
            Series { name: data.name.clone(), values }
        }).collect();
        let counts = Chart {
            id: self.id.clone(),
            title: self.title.clone(),
            labels,
            series,
            width: self.width,
            height: self.height,
        };
        // Adjacent ranges touch; different series still use their hatches.
        counts.bars(words, "histogram", 1.0)
    }
}
