//! ICC profiles (ICC.1:2022): the colours of a picture turned into sRGB.
//!
//! Read are the profiles of RGB that are three curves and a matrix, as
//! Display P3 and Adobe RGB are: a curve for each channel gives its light,
//! and the matrix turns the three lights into XYZ (F.3). The rendering is
//! relative to white, and a profile's colours are for the white D50
//! whatever the screen's own white is, so nothing is adapted here. A colour
//! that sRGB cannot show is clipped in each channel.
//!
//! What a profile says is input from outside. Nothing is copied or counted
//! by its word: at most `MAX_TAGS` tags are looked at and 256 values of each
//! curve are worked out, whatever its size. Nothing is divided by a
//! number of the profile but the sums that are close to 1, and no curve or
//! matrix of it is turned round, so one that falls or is flat does no harm.
//!
//! The only operations on floats are those that IEEE 754 defines to the last
//! bit (`+ - * /`, comparisons, `floor`), so that the same picture gives the
//! same bytes whatever maths library a system has. `powf`, `ln` and `exp`
//! are not among them, so `power` is written out below.

use std::f64::consts::{LN_2, SQRT_2};

use crate::{Error, Image};

/// Where the tag count is, after the header; the tag table follows it.
const COUNT: usize = 128;
const TABLE: usize = COUNT + 4;

/// The most tags a profile may have: real ones have about twenty.
const MAX_TAGS: usize = 100;

/// The white of D50 in XYZ, as a profile writes it.
const D50: [f64; 3] = [63_190.0 / 65_536.0, 1.0, 54_061.0 / 65_536.0];

/// How far the sum of a profile's three colours may be from D50. Old
/// profiles that give them for the white of the screen are further off (Z is
/// 0.26 more for D65), and would show white as blue.
const WHITE_SLACK: f64 = 0.05;

/// How far white may come out from white and be taken as white: profiles
/// round their numbers. Each channel is then scaled to make it 1, which
/// moves no colour by more than a quarter of a step.
const GREY_SLACK: f64 = 0.002;

/// How far each number of the matrix to sRGB may be from the identity's for
/// the profile to be sRGB's own: the profiles in use differ by as much. One
/// number that is off by this moves no colour by a whole step.
const SRGB_SLACK: f64 = 0.0003;

/// XYZ for D50 to linear sRGB: the inverse of the colours that sRGB profiles
/// give (red 6FA2 38F5 0390, green 6299 B785 18DA, blue 24A0 0F84 B6CF, in
/// 65536ths).
const TO_SRGB: [[f64; 3]; 3] = [
    [3.134112153323845, -1.6173924595518705, -0.49063340456472027],
    [-0.9787872961391832, 1.9162795864266209, 0.03345471423138195],
    [0.07198304438569493, -0.22898585024754495, 1.4053851315844992],
];

/// `image` in sRGB, with no profile, which means sRGB here. Alpha is kept.
/// A picture with no profile, or with sRGB's, keeps its pixels.
///
/// `Unsupported` if the profile is of a kind that is not read here, such as
/// one with tables: a caller can leave the picture as it is. `Truncated` or
/// `Invalid` if it is damaged. Convert before `resize`, which takes the
/// numbers for sRGB's.
pub fn to_srgb(image: &Image) -> Result<Image, Error> {
    let profile = image.icc.as_deref().map(read).transpose()?;
    let mut pixels = image.pixels.clone();
    if let Some((curves, matrix)) = profile {
        let encoder = Encoder::new();
        if !is_srgb(&curves, &matrix, &encoder) {
            convert(&mut pixels, &curves, &matrix, &encoder);
        }
    }
    Ok(Image { width: image.width, height: image.height, pixels, icc: None })
}

/// The light, 0 to 1, of each 8-bit value of a channel.
type Curve = [f64; 256];
type Matrix = [[f64; 3]; 3];

fn is_srgb(curves: &[Curve; 3], matrix: &Matrix, encoder: &Encoder) -> bool {
    let near = |row: usize, column: usize| {
        let identity = if row == column { 1.0 } else { 0.0 };
        (matrix[row][column] - identity).abs() <= SRGB_SLACK
    };
    (0..3).all(|row| (0..3).all(|column| near(row, column)))
        && curves.iter().all(|curve| (0..256).all(|i| encoder.encode(curve[i]) as usize == i))
}

fn convert(pixels: &mut [u8], curves: &[Curve; 3], matrix: &Matrix, encoder: &Encoder) {
    // Each row is used as red × white + (green - red) × row[1] + (blue - red)
    // × row[2], where white, the row's sum, is what white comes out as. When
    // that is 1, equal lights stay equal to the last bit: a grey stays grey.
    let mut rows = matrix.map(|row| [row[0] + row[1] + row[2], row[1], row[2]]);
    if rows.iter().all(|row| (row[0] - 1.0).abs() <= GREY_SLACK) {
        rows = rows.map(|[white, green, blue]| [1.0, green / white, blue / white]);
    }
    for p in pixels.chunks_exact_mut(4) {
        let (r, g, b) = (curves[0][p[0] as usize], curves[1][p[1] as usize], curves[2][p[2] as usize]);
        for c in 0..3 {
            p[c] = encoder.encode(r * rows[c][0] + (g - r) * rows[c][1] + (b - r) * rows[c][2]);
        }
    }
}

/// The curves of a profile, and its matrix to linear sRGB.
fn read(bytes: &[u8]) -> Result<([Curve; 3], Matrix), Error> {
    if bytes.len() < TABLE {
        return Err(Error::Truncated);
    }
    // Bytes after the size that the profile gives itself are not part of it.
    let bytes = bytes.get(..be32(bytes) as usize).ok_or(Error::Truncated)?;
    if bytes.len() < TABLE {
        return Err(Error::Invalid("an ICC profile smaller than its header"));
    }
    if &bytes[36..40] != b"acsp" {
        return Err(Error::Invalid("an ICC profile without its signature"));
    }
    if !matches!(bytes[8], 2 | 4) {
        return Err(Error::Unsupported("an ICC version other than 2 and 4"));
    }
    if !matches!(&bytes[12..16], b"scnr" | b"mntr" | b"prtr" | b"spac") {
        return Err(Error::Unsupported("an ICC profile that is not for a device or a colour space"));
    }
    if &bytes[16..20] != b"RGB " {
        return Err(Error::Unsupported("an ICC profile for colours other than RGB"));
    }
    let count = be32(&bytes[COUNT..]) as usize;
    if count > MAX_TAGS {
        return Err(Error::Unsupported("an ICC profile with more than 100 tags"));
    }
    let table = bytes[TABLE..].get(..count * 12).ok_or(Error::Invalid("an ICC tag table past the profile's end"))?;
    let names = || table.chunks_exact(12).map(|tag| &tag[..4]);
    if names().enumerate().any(|(i, name)| names().take(i).any(|before| before == name)) {
        return Err(Error::Invalid("an ICC tag twice"));
    }
    // Tables go before the matrix where a profile has both (8.10.2).
    if names().any(|name| name.starts_with(b"A2B") || name.starts_with(b"D2B")) {
        return Err(Error::Unsupported("an ICC profile with tables"));
    }
    if &bytes[20..24] != b"XYZ " {
        return Err(Error::Unsupported("an ICC profile that does not lead to XYZ"));
    }
    let find = |name: &[u8]| -> Result<&[u8], Error> {
        let tag = table.chunks_exact(12).find(|tag| &tag[..4] == name);
        let tag = tag.ok_or(Error::Invalid("an ICC profile without one of its colours or curves"))?;
        let (offset, len) = (be32(&tag[4..]) as usize, be32(&tag[8..]) as usize);
        // Cut twice: an offset and a length added up could wrap.
        let data = bytes.get(offset..).and_then(|rest| rest.get(..len));
        data.ok_or(Error::Invalid("an ICC tag past the profile's end"))
    };
    let colours = [xyz(find(b"rXYZ")?)?, xyz(find(b"gXYZ")?)?, xyz(find(b"bXYZ")?)?];
    let sum = |i: usize| colours[0][i] + colours[1][i] + colours[2][i];
    if (0..3).any(|i| (sum(i) - D50[i]).abs() > WHITE_SLACK) {
        return Err(Error::Unsupported("an ICC profile whose colours do not add up to the white D50"));
    }
    let mut matrix = [[0.0; 3]; 3];
    for (row, to) in matrix.iter_mut().zip(&TO_SRGB) {
        for (slot, from) in row.iter_mut().zip(&colours) {
            *slot = to[0] * from[0] + to[1] * from[1] + to[2] * from[2];
        }
    }
    Ok(([curve(find(b"rTRC")?)?, curve(find(b"gTRC")?)?, curve(find(b"bTRC")?)?], matrix))
}

/// The big-endian number that `bytes` starts with.
fn be32(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn be16(bytes: &[u8]) -> u16 {
    u16::from_be_bytes([bytes[0], bytes[1]])
}

/// The s15Fixed16Number that `bytes` starts with.
fn fixed(bytes: &[u8]) -> f64 {
    be32(bytes) as i32 as f64 / 65_536.0
}

/// An XYZType with one value (10.31).
fn xyz(tag: &[u8]) -> Result<[f64; 3], Error> {
    if tag.len() < 20 || !tag.starts_with(b"XYZ ") {
        return Err(Error::Invalid("an ICC colour that is not an XYZ value"));
    }
    Ok([fixed(&tag[8..]), fixed(&tag[12..]), fixed(&tag[16..])])
}

/// The 256 values of a curveType (10.6) or a parametricCurveType (10.18).
fn curve(tag: &[u8]) -> Result<Curve, Error> {
    const SHORT: Error = Error::Invalid("an ICC curve that is cut short");
    const FLAT: Error = Error::Invalid("an ICC curve with a gamma or a slope that is not above 0");
    if tag.len() < 12 {
        return Err(SHORT);
    }
    let (head, rest) = tag.split_at(12);
    let mut out = [0.0; 256];
    // Every parametric kind is a case of the last one, kind 4: (a x + b)^g + e
    // from x = d on, and c x + f below. So is a gamma alone.
    let [g, a, b, c, d, e, f] = match &head[..4] {
        b"curv" => {
            let count = be32(&head[8..]) as usize;
            if count > rest.len() / 2 {
                return Err(SHORT);
            }
            if count > 1 {
                // Whole numbers up to the one division.
                for (i, slot) in out.iter_mut().enumerate() {
                    let at = i as u64 * (count as u64 - 1);
                    let (entry, part) = ((at / 255) as usize, at % 255);
                    let low = be16(&rest[entry * 2..]) as u64;
                    let high = if part == 0 { low } else { be16(&rest[entry * 2 + 2..]) as u64 };
                    *slot = (low * (255 - part) + high * part) as f64 / (255.0 * 65_535.0);
                }
                return Ok(out);
            }
            let gamma = if count == 1 { be16(rest) as f64 / 256.0 } else { 1.0 };
            [gamma, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]
        }
        b"para" => {
            let kind = be16(&head[8..]) as usize;
            let Some(&count) = [1, 3, 4, 5, 7].get(kind) else {
                return Err(Error::Unsupported("a parametric ICC curve of an unknown kind"));
            };
            if rest.len() < count * 4 {
                return Err(SHORT);
            }
            let mut p = [0.0; 7];
            for (slot, bytes) in p.iter_mut().take(count).zip(rest.chunks_exact(4)) {
                *slot = fixed(bytes);
            }
            match kind {
                0 => [p[0], 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                // These start where a x + b is 0; `power` of less is 0 too.
                1 => [p[0], p[1], p[2], 0.0, 0.0, 0.0, 0.0],
                2 => [p[0], p[1], p[2], 0.0, 0.0, p[3], 0.0],
                _ => p,
            }
        }
        _ => return Err(Error::Unsupported("an ICC curve of an unknown type")),
    };
    if g <= 0.0 || a <= 0.0 {
        return Err(FLAT);
    }
    for (i, slot) in out.iter_mut().enumerate() {
        let x = i as f64 / 255.0;
        let y = if x >= d { power(a * x + b, g) + e } else { c * x + f };
        *slot = y.clamp(0.0, 1.0);
    }
    Ok(out)
}

/// `x` to the power `g`, for `g` above 0, and 0 for `x` of 0 or less. The
/// error is below 1e-12 of the answer where that is 0 to 1; what would be
/// beyond 2^1000 is about that.
fn power(x: f64, g: f64) -> f64 {
    if x < f64::MIN_POSITIVE {
        return 0.0;
    }
    // x = m × 2^e with m within a factor √2 of 1.
    let bits = x.to_bits();
    let mut e = (bits >> 52) as f64 - 1023.0;
    let mut m = f64::from_bits(bits & ((1 << 52) - 1) | 1023 << 52);
    if m > SQRT_2 {
        m /= 2.0;
        e += 1.0;
    }
    // ln m = 2 (t + t³/3 + t⁵/5 + ...) with t = (m - 1) / (m + 1).
    let t = (m - 1.0) / (m + 1.0);
    let mut sum = 0.0;
    for k in (0..13).rev() {
        sum = sum * (t * t) + 1.0 / (2 * k + 1) as f64;
    }
    // The answer is 2^y = 2^whole × e^rest, with rest small.
    let y = (g * (e + 2.0 * t * sum / LN_2)).min(1000.0);
    if y < -1000.0 {
        return 0.0;
    }
    let whole = (y + 0.5).floor();
    let rest = (y - whole) * LN_2;
    let mut sum = 1.0;
    for k in (1..18).rev() {
        sum = sum * rest / k as f64 + 1.0;
    }
    sum * f64::from_bits(((whole + 1023.0) as u64) << 52)
}

/// Linear light as the nearest 8-bit sRGB value.
struct Encoder {
    /// Where each value ends: the light halfway, in sRGB, to the next.
    ends: [f64; 255],
    /// The value of the light `i / 4096`, from where `encode` looks on.
    first: [u8; 4097],
}

impl Encoder {
    fn new() -> Encoder {
        let mut ends = [0.0; 255];
        for (i, end) in ends.iter_mut().enumerate() {
            let c = (i as f64 + 0.5) / 255.0;
            *end = if c <= 0.04045 { c / 12.92 } else { power((c + 0.055) / 1.055, 2.4) };
        }
        let mut first = [0; 4097];
        for (i, slot) in first.iter_mut().enumerate() {
            *slot = ends.partition_point(|&end| end <= i as f64 / 4096.0) as u8;
        }
        Encoder { ends, first }
    }

    fn encode(&self, light: f64) -> u8 {
        let light = light.clamp(0.0, 1.0);
        let mut value = self.first[(light * 4096.0) as usize];
        while value < 255 && self.ends[value as usize] <= light {
            value += 1;
        }
        value
    }
}

#[cfg(test)]
mod tests;
