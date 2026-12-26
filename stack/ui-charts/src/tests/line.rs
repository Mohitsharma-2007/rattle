use super::{attrs, months, texts, words};
use crate::Chart;

#[test]
fn a_line_joins_neighbours_and_leaves_a_gap_where_a_value_is_missing() {
    let chart = months(&[[Some(1.0), Some(3.0), None, Some(4.0)]]).line(&words()).unwrap();
    assert_eq!(attrs(&chart, "line", "d"), ["M134 332L274 121.33M554 16"]);
    let marks = ["translate(134 332)", "translate(274 121.33)", "translate(554 16)"];
    assert_eq!(attrs(&chart, "mark", "transform"), marks, "a value on its own still shows");
    assert_eq!(texts(&chart, "number"), ["1", "2", "3", "4"]);
    assert_eq!(texts(&chart, "label"), ["Jan", "Feb", "Mar", "Apr"]);
    assert!(texts(&chart, "missing").is_empty() && texts(&chart, "legend").is_empty());
}

#[test]
fn an_empty_chart_says_so_and_one_point_is_drawn() {
    let empty = Chart::new("none", "None", &[]).line(&words()).unwrap();
    assert_eq!(texts(&empty, "missing"), ["No data"]);
    assert_eq!(texts(&empty, "number").len(), 6);
    let unknown = months(&[[None, Some(f64::NAN), Some(f64::INFINITY), Some(1e301)]]).line(&words()).unwrap();
    assert_eq!(texts(&unknown, "missing"), ["No data"]);
    assert_eq!(attrs(&unknown, "line", "d"), [""]);
    let point = Chart::new("one", "One", &["Jan"]).series("Tea", &[Some(50.0)]).line(&words()).unwrap();
    assert_eq!(attrs(&point, "mark", "transform"), ["translate(344 174)"], "in the middle");
}

#[test]
fn lines_differ_without_their_colours() {
    let chart = months(&[[Some(1.0); 4]; 6]).line(&words()).unwrap();
    let dashes = attrs(&chart, "line", "stroke-dasharray");
    let marks = attrs(&chart, "mark", "d");
    // The six of the drawing, then the six of the legend.
    let looks = |line: usize, mark: usize| (dashes[line], marks[mark]);
    let drawn: Vec<_> = (0..6).map(|at| looks(at, at * 4)).collect();
    let legend: Vec<_> = (0..6).map(|at| looks(6 + at, 24 + at)).collect();
    assert_eq!(drawn, legend);
    for (at, look) in drawn.iter().enumerate() {
        assert!(!drawn[..at].contains(look), "series {at} looks like another");
    }
    assert_eq!(texts(&chart, "legend"), ["TeaMilkRiceSaltCornEggs"]);
    assert_eq!(attrs(&chart, "series", "data-series"), ["0", "1", "2", "3", "4", "5"]);
}

#[test]
fn labels_are_left_out_when_there_is_no_room() {
    let days: Vec<String> = (1..=31).map(|day| day.to_string()).collect();
    let days: Vec<&str> = days.iter().map(String::as_str).collect();
    let chart = Chart::new("days", "Days", &days).size(400, 10);
    let drawn = chart.line(&words()).unwrap();
    assert_eq!(texts(&drawn, "label"), ["1", "8", "15", "22", "29"]);
    assert_eq!(attrs(&drawn, "drawing", "viewBox"), ["0 0 400 120"], "at least so high that something shows");
}
