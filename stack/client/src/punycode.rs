//! Punycode (RFC 3492): a label of a host name that is not ASCII, written in
//! ASCII. Only the way there: nothing here reads Punycode back.
//!
//! Owns: `encode`.
//! Never absorbs: the `xn--` in front, letter case and the limits of a name,
//! which are the caller's (`public_suffix`).
//!
//! The property it keeps, tested in `tests/public_suffix.rs`: the output is
//! the RFC's for each sample string of its section 7.1, but for the letter
//! case of one digit, which the RFC leaves open.

/// The parameters of RFC 3492 section 5.
const BASE: u32 = 36;
const TMIN: u32 = 1;
const TMAX: u32 = 26;
const SKEW: u32 = 38;
const DAMP: u32 = 700;
const INITIAL_BIAS: u32 = 72;
const INITIAL_N: u32 = 128;

/// RFC 3492 section 6.3. The caller bounds the label: up to 3,000
/// characters no number here can overflow (`delta` stays below the largest
/// character times one more than the length), and the time grows with the
/// square of the length.
pub(crate) fn encode(label: &str) -> String {
    let mut out: String = label.chars().filter(char::is_ascii).collect();
    let basic = out.len() as u32;
    if basic > 0 {
        out.push('-');
    }
    let (mut n, mut delta, mut bias, mut handled) = (INITIAL_N, 0u32, INITIAL_BIAS, basic);
    // Each turn writes the places of the smallest character not yet written.
    while let Some(next) = label.chars().map(u32::from).filter(|c| *c >= n).min() {
        delta += (next - n) * (handled + 1);
        n = next;
        for c in label.chars().map(u32::from) {
            if c < n {
                delta += 1;
            }
            if c == n {
                write_number(delta, bias, &mut out);
                bias = adapt(delta, handled + 1, handled == basic);
                delta = 0;
                handled += 1;
            }
        }
        delta += 1;
        n += 1;
    }
    out
}

/// A generalized variable-length integer (RFC 3492 section 3.3).
fn write_number(delta: u32, bias: u32, out: &mut String) {
    let mut q = delta;
    let mut k = BASE;
    loop {
        let t = k.saturating_sub(bias).clamp(TMIN, TMAX);
        if q < t {
            break;
        }
        out.push(digit(t + (q - t) % (BASE - t)));
        q = (q - t) / (BASE - t);
        k += BASE;
    }
    out.push(digit(q));
}

/// `a` to `z` are 0 to 25, `0` to `9` are 26 to 35.
fn digit(value: u32) -> char {
    let value = value as u8;
    char::from(if value < 26 { b'a' + value } else { b'0' + value - 26 })
}

/// RFC 3492 section 6.1.
fn adapt(delta: u32, characters: u32, first: bool) -> u32 {
    let mut delta = if first { delta / DAMP } else { delta / 2 };
    delta += delta / characters;
    let mut k = 0;
    while delta > ((BASE - TMIN) * TMAX) / 2 {
        delta /= BASE - TMIN;
        k += BASE;
    }
    k + (BASE - TMIN + 1) * delta / (delta + SKEW)
}
