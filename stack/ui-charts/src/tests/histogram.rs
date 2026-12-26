use super::{attrs, table::rows, texts, words};
use crate::{Chart, Words};

fn ranges() -> Words<'static> {
    Words { label: "Range", ..words() }
}

#[test]
fn measurements_on_an_edge_are_counted_once() {
    let chart = Chart::new("batches", "Measurements", &["A", "B", "C", "D", "E", "F"])
        .series("First", &[Some(-2.0), Some(-1.0), Some(0.0), Some(1.0), Some(2.0), None])
        .series("Second", &[Some(0.0), Some(2.0), None, None, None, None])
        .histogram(&ranges()).unwrap();
    assert_eq!(rows(&chart), [
        ["Range", "First", "Second"],
        ["[-2, -1)", "1", "0"],
        ["[-1, 0)", "1", "0"],
        ["[0, 1)", "1", "1"],
        ["[1, 2]", "2", "1"],
    ]);
    assert_eq!(texts(&chart, "legend-item"), ["First", "Second"]);
    assert_eq!(texts(&chart, "title"), ["Measurements"]);
    assert_eq!(attrs(&chart, "root", "data-chart"), ["histogram"]);
    let x = attrs(&chart, "bar", "x");
    assert_eq!(&x[..4], ["64", "204", "344", "484"]);
    assert_eq!(&x[4..], ["134", "274", "414", "554"]);
    assert!(attrs(&chart, "bar", "width").iter().all(|width| *width == "70"));
}

#[test]
fn a_single_measurement_does_not_count_missing_values() {
    let chart = Chart::new("batch", "Measurements", &["A", "B", "C"])
        .series("Batch", &[Some(0.0), None, Some(f64::NAN)])
        .histogram(&ranges()).unwrap();
    assert_eq!(rows(&chart), [
        ["Range", "Batch"],
        ["[-1, -0.5)", "0"],
        ["[-0.5, 0)", "0"],
        ["[0, 0.5)", "1"],
        ["[0.5, 1]", "0"],
    ]);
}

#[test]
fn empty_data_has_no_bars_and_says_it_is_missing() {
    let empty = Chart::new("empty", "Measurements", &[]);
    let charts = [empty.histogram(&ranges()).unwrap(), empty.series("Batch", &[]).histogram(&ranges()).unwrap()];
    for chart in &charts {
        assert_eq!(texts(chart, "missing"), ["No data"]);
        assert!(attrs(chart, "bar", "height").is_empty());
    }
    let rows = rows(&charts[1]);
    assert_eq!(rows[0], ["Range", "Batch"]);
    assert!(rows[1..].iter().all(|row| row[1] == "No data"));
}

#[test]
fn a_fractional_edge_starts_the_next_range() {
    let chart = Chart::new("batch", "Measurements", &["A", "B", "C"])
        .series("Batch", &[Some(0.12), Some(0.3), Some(0.31)])
        .histogram(&ranges()).unwrap();
    let rows = rows(&chart);
    assert_eq!(rows[4], ["[0.25, 0.3)", "0"]);
    assert_eq!(rows[5], ["[0.3, 0.35]", "2"]);
}
