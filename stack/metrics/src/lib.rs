//! `metrics`: counters, gauges, histograms, health checks and a way to count
//! requests, for the Rattle back end. See issues #288 (this) and #70.
//!
//! Owns: `Registry` and its metrics, the Prometheus text they are written
//! in (`registry`, `expose`); `Health`, the alive and ready answers
//! (`health`); `Instrument`, which counts and times a `server` handler
//! (`instrument`).
//! Never absorbs: who may read `/metrics` (the caller binds it to a private
//! address or checks a credential), logs and traces (#283), the checks
//! themselves (the caller's functions).
//!
//! The text is the Prometheus text format, version 0.0.4, not OpenMetrics:
//! every Prometheus reads it, and OpenMetrics adds what this stack has no use
//! for (`# EOF`, `_created`, units, exemplars).
//!
//! The properties it keeps, tested in `tests.rs`: a name or label name the
//! format does not allow, a label called `le` on a histogram, a name taken
//! (also as `_bucket`, `_sum` or `_count` of a histogram) or a help text that
//! is empty is refused when the metric is made, never when it is read;
//! labels are fixed when the metric is made, and a value must match their
//! count; a counter that would pass `u64::MAX` stays there and never wraps
//! to zero; a gauge takes any float, written as `NaN`, `+Inf` or `-Inf`
//! where the format says so; a histogram bucket holds the values up to and
//! including its bound, a NaN is not observed, and what is written adds up:
//! buckets are cumulative, `+Inf` is `_count`; the text is the same for the
//! same state, whatever order things were made in (families by name, series
//! by label values); help texts and label values are escaped as the format
//! says; a family holds at most `MAX_SERIES` series (a label value is at
//! most `MAX_LABEL_VALUE` bytes), the rest are refused and counted in
//! `metrics_refused_series_total`; many threads updating at once lose
//! nothing, and a scrape in the middle of it still adds up; the endpoint
//! answers with the format's `Content-Type`; alive and ready are separate
//! answers (200 and 503) with the failing check named; a check that
//! hangs, panics or fails fails only itself, within a time limit, and a
//! hanging one is not started again while it hangs; once shutdown begins,
//! ready is 503 and alive stays 200; a wrapped handler is counted and timed
//! by method, route pattern and status, never by path, and a panic counts as
//! 500.

pub mod expose;
pub mod health;
pub mod instrument;
pub mod registry;
pub mod snapshot;

pub use health::{Health, Report, Shutdown};
pub use instrument::Instrument;
pub use registry::{
    Counter, CounterVec, Error, Gauge, GaugeVec, Histogram, HistogramVec, Registry, MAX_LABEL_VALUE, MAX_SERIES,
};

#[cfg(test)]
mod tests;
