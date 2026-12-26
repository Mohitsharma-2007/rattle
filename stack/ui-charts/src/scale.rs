//! The scale of an axis: round numbers around the data. Steps are 1, 2 or 5
//! times a power of ten, about five of them.

/// How many steps a scale aims for.
const STEPS: f64 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    /// A step is `times` times ten to the power `power`.
    times: f64,
    power: i32,
    /// The ends, counted in steps from zero.
    first: f64,
    last: f64,
}

impl Scale {
    /// A scale that holds all of `numbers`, and zero too if `with_zero`. No
    /// number at all gives 0 to 1, and one number gives it some room.
    pub fn of(numbers: impl Iterator<Item = f64>, with_zero: bool) -> Scale {
        let zero = with_zero.then_some(0.0);
        let ends = numbers.chain(zero).fold(None, |ends: Option<(f64, f64)>, number| {
            Some(ends.map_or((number, number), |(low, high)| (low.min(number), high.max(number))))
        });
        let (mut low, mut high) = ends.unwrap_or((0.0, 1.0));
        // Numbers that are all but the same would need steps finer than an
        // f64 can tell apart.
        let largest = low.abs().max(high.abs());
        let tiny = largest < 1e-290;
        if tiny || high - low <= largest * 1e-9 {
            let room = if tiny { 1.0 } else { largest / 10.0 };
            if !with_zero || low < 0.0 {
                low -= room;
            }
            if !with_zero || low >= 0.0 {
                high += room;
            }
        }
        let rough = (high - low) / STEPS;
        let power = rough.log10().floor();
        let size = rough / 10f64.powf(power);
        let times = [1.0, 2.0, 5.0].into_iter().find(|times| *times >= size).unwrap_or(10.0);
        let mut scale = Scale { times, power: power as i32, first: 0.0, last: 0.0 };
        let step = scale.at(1.0);
        scale.first = (low / step).floor();
        scale.last = (high / step).ceil();
        scale
    }

    /// The number `steps` steps from zero. Below 1 it divides by a whole
    /// power of ten, which is exact, so that 3 steps of 0.1 are 0.3.
    fn at(&self, steps: f64) -> f64 {
        let ten = 10f64.powi(self.power.abs());
        if self.power < 0 { steps * self.times / ten } else { steps * self.times * ten }
    }

    /// The numbers to write along the axis, from the lowest.
    pub fn ticks(&self) -> Vec<f64> {
        let count = (self.last - self.first) as u32;
        (0..=count).map(|step| self.at(self.first + f64::from(step))).collect()
    }

    /// Where `number` lies between the ends: 0 at the lowest, 1 at the
    /// highest.
    pub fn share(&self, number: f64) -> f64 {
        (number / self.at(1.0) - self.first) / (self.last - self.first)
    }
}
