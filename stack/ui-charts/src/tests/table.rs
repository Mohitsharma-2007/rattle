use super::{months, words};
use ui::a11y::{tree, A11yNode, Role};
use ui::element::Element;

/// What a screen reader gets: the names of the figure's rows, and whether
/// there is anything else to read.
pub(super) fn rows(chart: &Element) -> Vec<Vec<String>> {
    fn all<'a>(node: &'a A11yNode, out: &mut Vec<&'a A11yNode>) {
        out.push(node);
        node.children.iter().for_each(|child| all(child, out));
    }
    fn text(node: &A11yNode) -> String {
        if node.name.is_empty() { node.children.iter().map(text).collect() } else { node.name.clone() }
    }
    let tree = tree(chart);
    let mut nodes = Vec::new();
    all(&tree, &mut nodes);
    let drawn = nodes.iter().filter(|node| node.role == Role::Image).count();
    assert_eq!(drawn, 0, "the drawing is not read");
    nodes.iter().filter(|node| node.role == Role::Row).map(|row| row.children.iter().map(text).collect()).collect()
}

#[test]
fn the_table_has_the_same_numbers_for_a_screen_reader() {
    let chart = months(&[[Some(1.5), None, Some(-3.0), Some(0.0)], [Some(7.0), Some(8.0), Some(f64::NAN), None]]);
    let expected = [
        ["Month", "Tea", "Milk"],
        ["Jan", "1.5", "7"],
        ["Feb", "No data", "8"],
        ["Mar", "-3", "No data"],
        ["Apr", "0", "No data"],
    ];
    assert_eq!(rows(&chart.line(&words()).unwrap()), expected);
    assert_eq!(rows(&chart.bar(&words()).unwrap()), expected);
}

#[test]
fn the_table_of_a_pie_has_the_shares_too() {
    let pie = months(&[[Some(1.0), Some(3.0), Some(-3.0), None]]).pie(&words()).unwrap();
    let expected = [
        ["Month", "Tea", "Share"],
        ["Jan", "1", "25%"],
        ["Feb", "3", "75%"],
        ["Mar", "-3", "No data"],
        ["Apr", "No data", "No data"],
    ];
    assert_eq!(rows(&pie), expected);
}

#[test]
fn a_series_too_short_or_too_long_fits_the_labels() {
    let chart = months(&[]).series("Tea", &[Some(1.0)]).series("Milk", &[Some(2.0); 9]);
    let rows = rows(&chart.line(&words()).unwrap());
    assert_eq!((rows.len(), rows[4].as_slice()), (5, &["Apr", "No data", "2"].map(String::from)[..]));
}
