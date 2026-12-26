use super::{attrs, months, parts, texts, words};
use crate::Chart;

#[test]
fn slices_go_round_from_the_top() {
    let chart = months(&[[Some(1.0), Some(2.0), Some(1.0), None]]).pie(&words()).unwrap();
    let quarter = "M320 180L320 8A172 172 0 0 1 492 180z";
    let half = "M320 180L492 180A172 172 0 0 1 148 180z";
    assert_eq!(attrs(&chart, "slice", "d"), [quarter, half, "M320 180L148 180A172 172 0 0 1 320 8z"]);
    assert_eq!(attrs(&chart, "slice", "fill")[1], "url(#sales-hatch-1)");
    assert_eq!(texts(&chart, "legend-item"), ["Jan 25%", "Feb 50%", "Mar 25%"]);
    let most = months(&[[Some(3.0), Some(1.0), None, None]]).pie(&words()).unwrap();
    assert!(attrs(&most, "slice", "d")[0].contains("A172 172 0 1 1 "), "the long way round");
}

#[test]
fn what_is_no_part_of_a_whole_gets_no_slice() {
    let one = months(&[[Some(-5.0), Some(7.0), Some(0.0), None]]).pie(&words()).unwrap();
    assert_eq!(attrs(&one, "slice", "r"), ["172"], "one slice is a whole circle");
    assert_eq!(texts(&one, "legend-item"), ["Feb 100%"]);
    for empty in [months(&[]), months(&[[Some(-5.0), None, None, None]]), Chart::new("none", "None", &[])] {
        let drawn = empty.pie(&words()).unwrap();
        assert!(parts(&drawn, "slice").is_empty());
        assert_eq!(texts(&drawn, "missing"), ["No data"]);
    }
    let large = months(&[[Some(1e300); 4]]).pie(&words()).unwrap();
    assert_eq!(texts(&large, "legend-item"), ["Jan 25%", "Feb 25%", "Mar 25%", "Apr 25%"]);
}
