//! What the metrics are at one moment, as values, for a sender that writes another format than `expose`.
//!
//! Owns: `Registry::snapshot` and its types.
//! Never absorbs: a format or a network (see the `telemetry` crate).

use crate::registry::{Cell, Kind, Registry};

/// One metric with its series, in the order of the text format.
#[derive(Clone, Debug, PartialEq)]
pub struct Family {
    pub name: String,
    pub help: String,
    pub series: Vec<Series>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    /// Names and values.
    pub labels: Vec<(String, String)>,
    pub reading: Reading,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reading {
    Counter(u64),
    Gauge(f64),
    /// `counts` has the values of each bucket alone, not of those below it, and one more than `bounds`: the values
    /// over the last bound.
    Histogram { bounds: Vec<f64>, counts: Vec<u64>, sum: f64 },
}

impl Registry {
    /// Every metric now. Like `render`: each series is read on its own.
    pub fn snapshot(&self) -> Vec<Family> {
        let read = |family: &crate::registry::Family| {
            let series = family.series.read().unwrap_or_else(|p| p.into_inner());
            let series = series.iter().map(|(values, cell)| {
                let labels = family.labels.iter().cloned().zip(values.iter().cloned()).collect();
                Series { labels, reading: reading(&family.kind, cell) }
            });
            Family { name: family.name.clone(), help: family.help.clone(), series: series.collect() }
        };
        self.families().iter().map(|family| read(family)).collect()
    }
}

fn reading(kind: &Kind, cell: &Cell) -> Reading {
    match cell {
        Cell::Counter(c) => Reading::Counter(c.get()),
        Cell::Gauge(g) => Reading::Gauge(g.get()),
        Cell::Histogram(h) => {
            let (cumulative, sum) = h.0.read();
            let mut below = 0;
            let counts = cumulative.iter().map(|total| total - std::mem::replace(&mut below, *total)).collect();
            let bounds = if let Kind::Histogram(bounds) = kind { bounds.to_vec() } else { Vec::new() };
            Reading::Histogram { bounds, counts, sum }
        }
    }
}
