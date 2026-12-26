use crate::scale::Scale;

fn ticks(numbers: &[f64], with_zero: bool) -> Vec<f64> {
    Scale::of(numbers.iter().copied(), with_zero).ticks()
}

#[test]
fn steps_are_round_numbers_around_the_data() {
    assert_eq!(ticks(&[3.0, 97.0], false), [0.0, 20.0, 40.0, 60.0, 80.0, 100.0]);
    assert_eq!(ticks(&[0.12, 0.31], false), [0.1, 0.15, 0.2, 0.25, 0.3, 0.35], "no 0.30000000000000004");
    assert_eq!(ticks(&[1_001.0, 1_009.0], false), [1_000.0, 1_002.0, 1_004.0, 1_006.0, 1_008.0, 1_010.0]);
    assert_eq!(ticks(&[1_001.0, 1_009.0], true), [0.0, 500.0, 1_000.0, 1_500.0]);
    assert_eq!(ticks(&[-7.0, 4.0], true), [-10.0, -5.0, 0.0, 5.0]);
}

#[test]
fn no_number_and_one_number_have_a_scale_too() {
    assert_eq!(ticks(&[], false), [0.0, 0.2, 0.4, 0.6, 0.8, 1.0]);
    assert_eq!(ticks(&[], true), ticks(&[], false));
    assert_eq!(ticks(&[0.0], true), ticks(&[], false));
    let around = Scale::of([50.0].into_iter(), false);
    assert_eq!(around.ticks(), [44.0, 46.0, 48.0, 50.0, 52.0, 54.0, 56.0]);
    assert_eq!((around.share(44.0), around.share(50.0), around.share(56.0)), (0.0, 0.5, 1.0));
    assert_eq!(ticks(&[-5.0], true), [-5.0, -4.0, -3.0, -2.0, -1.0, 0.0]);
}

#[test]
fn very_large_very_small_and_nearly_equal_numbers_stay_on_the_scale() {
    let sets = [[-1e300, 1e300], [0.0, 1e-280], [0.0, 5e-324], [1.0, 1.0 + f64::EPSILON], [1e300, 1e300], [-3e-7, 2e9]];
    for numbers in sets {
        for with_zero in [false, true] {
            let scale = Scale::of(numbers.into_iter(), with_zero);
            let ticks = scale.ticks();
            assert!((3..=8).contains(&ticks.len()), "{numbers:?} gives {ticks:?}");
            assert!(ticks.windows(2).all(|two| two[0] < two[1]), "{ticks:?}");
            assert!(numbers.iter().all(|number| (0.0..=1.0).contains(&scale.share(*number))), "{numbers:?}");
        }
    }
}
