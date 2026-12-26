use super::{COUNT, D50, Encoder, MAX_TAGS, TABLE, TO_SRGB, be32, power, to_srgb};
use crate::{Error, Image};

/// A profile, and what LittleCMS turns COLOURS into with it.
struct Fixture {
    icc: &'static str,
    srgb: &'static str,
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

/// A picture of `rgb`, one row, with alphas of every kind.
fn row(rgb: &[u8], icc: &[u8]) -> Image {
    let pixels: Vec<u8> = rgb.chunks_exact(3).enumerate().flat_map(|(i, p)| [p[0], p[1], p[2], i as u8]).collect();
    Image::new(pixels.len() as u32 / 4, 1, pixels).unwrap().with_icc(Some(icc.to_vec()))
}

/// The one colour `rgb` turned into sRGB.
fn one(rgb: [u8; 3], icc: &[u8]) -> [u8; 3] {
    let out = to_srgb(&row(&rgb, icc)).unwrap();
    [out.pixels()[0], out.pixels()[1], out.pixels()[2]]
}

/// Every grey.
fn greys() -> Vec<u8> {
    (0..=255).flat_map(|v| [v; 3]).collect()
}

fn refusal(icc: &[u8]) -> Error {
    to_srgb(&row(&[1, 2, 3], icc)).unwrap_err()
}

/// A profile in the making: where a test wants one that differs in a tag.
#[derive(Clone)]
struct Made {
    tags: Vec<([u8; 4], Vec<u8>)>,
}

/// The colours of sRGB, as its profiles give them, in 65536ths.
const SRGB_XYZ: [[i32; 3]; 3] = [[0x6FA2, 0x38F5, 0x0390], [0x6299, 0xB785, 0x18DA], [0x24A0, 0x0F84, 0xB6CF]];

fn xyz(values: [i32; 3]) -> Vec<u8> {
    let mut tag = b"XYZ \0\0\0\0".to_vec();
    tag.extend(values.iter().flat_map(|v| v.to_be_bytes()));
    tag
}

fn curv(count: u32, values: &[u16]) -> Vec<u8> {
    let mut tag = b"curv\0\0\0\0".to_vec();
    tag.extend(count.to_be_bytes());
    tag.extend(values.iter().flat_map(|v| v.to_be_bytes()));
    tag
}

/// A gamma of 563 / 256, near 2.2.
fn gamma() -> Vec<u8> {
    curv(1, &[563])
}

fn para(kind: u16, values: &[f64]) -> Vec<u8> {
    let mut tag = b"para\0\0\0\0".to_vec();
    tag.extend(kind.to_be_bytes());
    tag.extend([0, 0]);
    tag.extend(values.iter().flat_map(|v| ((v * 65_536.0).round() as i32).to_be_bytes()));
    tag
}

fn srgb_curve() -> Vec<u8> {
    para(3, &[2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045])
}

impl Made {
    fn new(colours: [[i32; 3]; 3], curve: Vec<u8>) -> Made {
        let mut tags: Vec<_> = [*b"rTRC", *b"gTRC", *b"bTRC"].into_iter().map(|name| (name, curve.clone())).collect();
        tags.extend([*b"rXYZ", *b"gXYZ", *b"bXYZ"].into_iter().zip(colours.map(xyz)));
        Made { tags }
    }

    fn with(mut self, name: &[u8; 4], data: Vec<u8>) -> Made {
        self.tags.retain(|tag| &tag.0 != name);
        self.tags.push((*name, data));
        self
    }

    fn bytes(&self) -> Vec<u8> {
        let mut out = vec![0; COUNT];
        out[8] = 4;
        out[12..24].copy_from_slice(b"mntrRGB XYZ ");
        out[36..40].copy_from_slice(b"acsp");
        out.extend((self.tags.len() as u32).to_be_bytes());
        let mut at = TABLE + 12 * self.tags.len();
        for (name, data) in &self.tags {
            out.extend(name);
            out.extend((at as u32).to_be_bytes());
            out.extend((data.len() as u32).to_be_bytes());
            at += data.len();
        }
        for (_, data) in &self.tags {
            out.extend(data);
        }
        out[..4].copy_from_slice(&(at as u32).to_be_bytes());
        out
    }
}

/// `bytes` with `new` written over what is at `at`.
fn changed(mut bytes: Vec<u8>, at: usize, new: &[u8]) -> Vec<u8> {
    bytes[at..at + new.len()].copy_from_slice(new);
    bytes
}

#[test]
fn known_colours_come_out_within_one_step_of_littlecms() {
    let colours = hex(COLOURS);
    for (name, fixture) in ALL {
        let out = to_srgb(&row(&colours, &hex(fixture.icc))).unwrap();
        assert_eq!(out.icc(), None);
        for (i, (p, want)) in out.pixels().chunks_exact(4).zip(hex(fixture.srgb).chunks_exact(3)).enumerate() {
            let near = (0..3).all(|c| p[c].abs_diff(want[c]) <= 1);
            assert!(near, "{name}: {:?} is {p:?}, not {want:?}", &colours[i * 3..i * 3 + 3]);
            assert_eq!(p[3], i as u8, "alpha is kept");
        }
    }
}

#[test]
fn a_grid_of_colours_gives_exactly_these_bytes() {
    // 17 values of each channel, and one checksum for each profile.
    let steps = || (0..17u32).map(|i| (i * 255 / 16) as u8);
    let grid: Vec<u8> = steps().flat_map(|r| steps().flat_map(move |g| steps().flat_map(move |b| [r, g, b]))).collect();
    let sums = ALL.map(|(_, fixture)| compress::crc32(to_srgb(&row(&grid, &hex(fixture.icc))).unwrap().pixels()));
    assert_eq!(sums, [764_698_437, 3_224_011_448, 2_029_572_259, 3_828_403_976, 732_343_407]);
}

#[test]
fn a_picture_in_srgb_keeps_its_pixels_and_only_loses_the_profile() {
    // Colours at the edge of sRGB, where a small error of the matrix shows.
    let colours: Vec<u8> = (0..=255).flat_map(|v| [v, 0, 255, 255, v, 0, 0, 255, v, v, v, 3]).collect();
    let table: Vec<u16> = (0..1024)
        .map(|i| i as f64 / 1023.0)
        .map(|c| if c <= 0.04045 { c / 12.92 } else { power((c + 0.055) / 1.055, 2.4) })
        .map(|light| (light * 65_535.0).round() as u16)
        .collect();
    for icc in [
        hex(SRGB.icc),
        Made::new(SRGB_XYZ, srgb_curve()).bytes(),
        Made::new(SRGB_XYZ, curv(1024, &table)).bytes(),
    ] {
        let image = row(&colours, &icc);
        assert_eq!(to_srgb(&image).unwrap(), image.with_icc(None));
    }
    let plain = row(&colours, &[]).with_icc(None);
    assert_eq!(to_srgb(&plain).unwrap(), plain);
}

#[test]
fn a_profile_with_only_the_curve_or_only_the_primaries_of_srgb_is_converted() {
    assert_eq!(one([10, 20, 30], &Made::new(SRGB_XYZ, gamma()).bytes()), [3, 12, 24]);
    assert_eq!(one([200, 100, 50], &hex(DISPLAY_P3.icc)), [215, 93, 31]);
    // Only one curve is another.
    let blue = Made::new(SRGB_XYZ, srgb_curve()).with(b"bTRC", gamma());
    assert_eq!(one([10, 20, 30], &blue.bytes()), [10, 20, 24]);
    // The matrix may be 0.0003 off. With 6 / 65536 more X in green it is
    // off by 0.00029, and with 7 by 0.00033, which shows in red.
    let greener = |more| {
        let mut colours = SRGB_XYZ;
        colours[1][0] += more;
        one([0, 255, 0], &Made::new(colours, srgb_curve()).bytes())
    };
    assert_eq!(greener(6), [0, 255, 0]);
    assert_eq!(greener(7), [1, 255, 0]);
}

#[test]
fn a_grey_stays_grey_when_white_is_white() {
    let is_grey = |icc: &[u8]| {
        let out = to_srgb(&row(&greys(), icc)).unwrap();
        out.pixels().chunks_exact(4).all(|p| p[0] == p[1] && p[1] == p[2])
    };
    for fixture in [SRGB, DISPLAY_P3, ADOBE_RGB, REC_2020] {
        assert!(is_grey(&hex(fixture.icc)));
    }
    // White may be 0.002 off. Red gets 3.134 times the X that is added.
    let redder = |more| {
        let mut colours = SRGB_XYZ;
        colours[1][0] += more;
        is_grey(&Made::new(colours, gamma()).bytes())
    };
    assert!(redder(41));
    assert!(!redder(42));
}

#[test]
fn a_white_that_is_a_little_off_moves_no_strong_colour() {
    // As far off as is taken for white. All of the error in one channel
    // would be 6 steps in the dark ones of these.
    let mut colours = SRGB_XYZ;
    colours[2][2] -= 93;
    let icc = Made::new(colours, gamma()).bytes();
    assert_eq!(one([255, 0, 0], &icc), [255, 0, 0]);
    assert_eq!(one([250, 0, 15], &icc), [250, 0, 6]);
    let mut colours = SRGB_XYZ;
    colours[1][0] += 41;
    assert_eq!(one([190, 15, 0], &Made::new(colours, gamma()).bytes()), [191, 6, 0]);
}

#[test]
fn the_matrix_is_the_inverse_of_the_colours_of_srgb() {
    for (i, row) in TO_SRGB.iter().enumerate() {
        for (j, colour) in SRGB_XYZ.iter().enumerate() {
            let sum: f64 = row.iter().zip(colour).map(|(a, &b)| a * b as f64 / 65_536.0).sum();
            assert!((sum - (i == j) as u8 as f64).abs() < 1e-15, "{i} {j}: {sum}");
        }
    }
}

#[test]
fn power_is_near_the_library_s_and_never_a_nan() {
    for g in [0.01, 0.45, 1.0, 1.8, 2.4, 30.0] {
        for i in 1..=2000 {
            let x = i as f64 / 2000.0;
            assert!((power(x, g) / x.powf(g) - 1.0).abs() < 1e-12, "{x}^{g}");
        }
    }
    assert_eq!(power(0.0, 2.4), 0.0);
    assert_eq!(power(-1.0, 2.4), 0.0);
    assert_eq!(power(1e-300, 32_768.0), 0.0);
    let large = power(65_536.0, 32_768.0);
    assert!(large > 1e300 && large.is_finite());
}

#[test]
fn every_light_becomes_the_nearest_value() {
    let encoder = Encoder::new();
    for i in 0..=100_000 {
        let light = i as f64 / 100_000.0;
        let c = if light <= 0.003_130_8 { light * 12.92 } else { 1.055 * light.powf(1.0 / 2.4) - 0.055 };
        assert_eq!(encoder.encode(light) as f64, (c * 255.0).round(), "{light}");
    }
    assert_eq!((encoder.encode(-5.0), encoder.encode(1e300)), (0, 255));
}

#[test]
fn a_table_of_no_one_and_two_entries_and_every_parametric_kind_are_read_as_the_standard_says() {
    let grey = |curve: Vec<u8>, v: u8| one([v; 3], &Made::new(SRGB_XYZ, curve).bytes())[0];
    // Linear light of 128 / 255 is 188 in sRGB.
    assert_eq!(grey(curv(0, &[]), 128), 188);
    assert_eq!(grey(curv(1, &[256]), 128), 188);
    assert_eq!(grey(curv(2, &[0, 65_535]), 128), 188);
    // (128 / 255)² is 0.252, which is 137.
    assert_eq!(grey(curv(1, &[512]), 128), 137);
    assert_eq!(grey(para(0, &[2.0]), 128), 137);
    // (2 x - 0.5)², from x = 0.25 on: 0 at 63, 0.255 at 128.
    assert_eq!(grey(para(1, &[2.0, 2.0, -0.5]), 63), 0);
    assert_eq!(grey(para(1, &[2.0, 2.0, -0.5]), 128), 138);
    // The same and 0.1, which is 89.
    assert_eq!(grey(para(2, &[2.0, 2.0, -0.5, 0.1]), 63), 89);
    // x / 4 below 0.5, x² from there on.
    assert_eq!(grey(para(3, &[2.0, 1.0, 0.0, 0.25, 0.5]), 127), 99);
    assert_eq!(grey(para(3, &[2.0, 1.0, 0.0, 0.25, 0.5]), 128), 137);
    // The same, with 0.2 more above and 0.1 more below.
    assert_eq!(grey(para(4, &[2.0, 1.0, 0.0, 0.25, 0.5, 0.2, 0.1]), 127), 130);
    assert_eq!(grey(para(4, &[2.0, 1.0, 0.0, 0.25, 0.5, 0.2, 0.1]), 128), 179);
    // What leaves 0 to 1 is clipped before the matrix mixes it into the other channels.
    let p3 = [[0x83DF, 0x3DBF, -0x45], [0x4ABF, 0xB137, 0x0AB9], [0x2838, 0x110B, 0xC8B9]];
    let red = |curve: Vec<u8>| one([7, 128, 9], &Made::new(p3, srgb_curve()).with(b"rTRC", curve).bytes());
    assert_eq!(red(para(2, &[1.0, 1.0, 0.0, 30_000.0])), red(curv(2, &[65_535, 65_535])));
    assert_eq!(red(para(2, &[1.0, 1.0, 0.0, -30_000.0])), red(curv(2, &[0, 0])));
    // Colours as large as a profile can write them, that still add up to white.
    let mut large = SRGB_XYZ;
    for k in 0..3 {
        large[0][k] = i32::MAX - large[1][k];
        large[2][k] = (D50[k] * 65_536.0) as i32 - i32::MAX;
    }
    assert_eq!(one([255, 0, 0], &Made::new(large, gamma()).bytes()), [255; 3]);
    // A curve may be steep, fall, or be flat.
    assert_eq!(grey(para(0, &[32_767.0]), 254), 0);
    assert_eq!(grey(curv(2, &[65_535, 0]), 255), 0);
    assert_eq!(grey(curv(3, &[9, 9, 9]), 77), 0);
}

#[test]
fn every_kind_that_is_not_read_is_unsupported_and_says_so() {
    let good = Made::new(SRGB_XYZ, gamma());
    let bytes = good.bytes();
    let table = |name| good.clone().with(name, b"mft2".to_vec()).bytes();
    let off = |i: usize, by: i32| {
        // The sum of the colours is exactly D50 first, then off by `by`.
        let mut colours = SRGB_XYZ;
        for k in 0..3 {
            colours[2][k] = (D50[k] * 65_536.0) as i32 - colours[0][k] - colours[1][k];
        }
        colours[2][i] += by;
        Made::new(colours, gamma()).bytes()
    };
    let white = "an ICC profile whose colours do not add up to the white D50";
    let tables = "an ICC profile with tables";
    let version = "an ICC version other than 2 and 4";
    let class = "an ICC profile that is not for a device or a colour space";
    let rgb = "an ICC profile for colours other than RGB";
    for (icc, words) in [
        (table(b"A2B0"), tables),
        (table(b"A2B1"), tables),
        (table(b"A2B2"), tables),
        (table(b"D2B0"), tables),
        (changed(table(b"A2B0"), 20, b"Lab "), tables),
        (changed(bytes.clone(), 20, b"Lab "), "an ICC profile that does not lead to XYZ"),
        (changed(bytes.clone(), 16, b"CMYK"), rgb),
        (changed(bytes.clone(), 16, b"GRAY"), rgb),
        (changed(bytes.clone(), 12, b"link"), class),
        (changed(bytes.clone(), 12, b"abst"), class),
        (changed(bytes.clone(), 12, b"nmcl"), class),
        (changed(bytes.clone(), 8, &[3]), version),
        (changed(bytes.clone(), 8, &[5]), version),
        (good.clone().with(b"gTRC", b"mft2\0\0\0\0\0\0\0\0".to_vec()).bytes(), "an ICC curve of an unknown type"),
        (good.clone().with(b"gTRC", para(5, &[1.0; 9])).bytes(), "a parametric ICC curve of an unknown kind"),
        // 0.05 is 3276.8 / 65536.
        (off(0, 3277), white),
        (off(0, -3277), white),
        (off(1, 3277), white),
        (off(2, 3277), white),
    ] {
        assert_eq!(refusal(&icc), Error::Unsupported(words));
    }
    for (i, by) in [(0, 3276), (0, -3276), (1, 3276), (2, 3276), (2, -3276)] {
        assert!(to_srgb(&row(&[1, 2, 3], &off(i, by))).is_ok(), "{i} {by}");
    }
    // The way back from XYZ may be a table, and version 2 is read.
    assert!(to_srgb(&row(&[1, 2, 3], &changed(table(b"B2A0"), 8, &[2]))).is_ok());
}

#[test]
fn a_hundred_tags_are_read_and_one_more_is_not() {
    let mut many = Made::new(SRGB_XYZ, gamma());
    let want = one([10, 20, 30], &many.bytes());
    while many.tags.len() < MAX_TAGS {
        let number = many.tags.len() as u8;
        many.tags.insert(0, ([b'x', b'x', b'x', number], Vec::new()));
    }
    assert_eq!(one([10, 20, 30], &many.bytes()), want);
    many.tags.push((*b"more", Vec::new()));
    let words = Error::Unsupported("an ICC profile with more than 100 tags");
    assert_eq!(refusal(&many.bytes()), words);
    // A count that no profile could hold.
    assert_eq!(refusal(&changed(many.bytes(), COUNT, &[0xFF; 4])), words);
}

#[test]
fn a_damaged_profile_is_an_error_and_says_what_is_wrong() {
    let good = Made::new(SRGB_XYZ, gamma());
    let bytes = good.bytes();
    let len = bytes.len() as u32;
    let sized = |size: u32| changed(bytes.clone(), 0, &size.to_be_bytes());
    let past = "an ICC tag past the profile's end";
    let short = "an ICC curve that is cut short";
    let flat = "an ICC curve with a gamma or a slope that is not above 0";
    let colour = "an ICC colour that is not an XYZ value";
    // The first tag, rTRC: its offset and its length.
    let (offset, length) = (TABLE + 4, TABLE + 8);
    let curve = |tag: Vec<u8>| good.clone().with(b"rTRC", tag).bytes();
    let mut twice = good.clone();
    twice.tags.push((*b"cprt", Vec::new()));
    twice.tags.push((*b"cprt", Vec::new()));
    let mut without = good.clone();
    without.tags.remove(1);
    for (icc, words) in [
        // One byte less, and the last colour is cut.
        (sized(len - 1), past),
        (sized(131), "an ICC profile smaller than its header"),
        (sized(0), "an ICC profile smaller than its header"),
        (changed(bytes.clone(), 36, b"ACSP"), "an ICC profile without its signature"),
        (changed(bytes.clone(), COUNT, &[0, 0, 0, 99]), "an ICC tag table past the profile's end"),
        (twice.bytes(), "an ICC tag twice"),
        (without.bytes(), "an ICC profile without one of its colours or curves"),
        (changed(bytes.clone(), offset, &[0xFF; 4]), past),
        (changed(bytes.clone(), offset, &(u32::MAX - 13).to_be_bytes()), past),
        (changed(bytes.clone(), offset, &len.to_be_bytes()), past),
        (changed(bytes.clone(), length, &[0xFF; 4]), past),
        (changed(changed(bytes.clone(), offset, &[0xFF; 4]), length, &[0xFF; 4]), past),
        (good.clone().with(b"gXYZ", b"XYZ \0\0\0\0\0\0\0\0\0\0\0\0\0\0\0".to_vec()).bytes(), colour),
        (good.clone().with(b"gXYZ", gamma().repeat(2)).bytes(), colour),
        (curve(Vec::new()), short),
        (curve(curv(1, &[])), short),
        (curve(curv(3, &[0, 9])), short),
        (curve(curv(u32::MAX, &[0, 9])), short),
        (curve(curv(1 << 31, &[0, 9])), short),
        (curve(para(4, &[1.0; 6])), short),
        (curve(curv(1, &[0])), flat),
        (curve(para(0, &[0.0])), flat),
        (curve(para(0, &[-2.2])), flat),
        (curve(para(1, &[2.4, 0.0, 0.5])), flat),
        (curve(para(3, &[2.4, -1.0, 1.0, 1.0, 0.5])), flat),
    ] {
        assert_eq!(refusal(&icc), Error::Invalid(words));
    }
    // One byte more than there is; and with that byte there, it is a good one.
    assert_eq!(refusal(&sized(len + 1)), Error::Truncated);
    let mut longer = sized(len + 1);
    longer.push(0);
    assert!(to_srgb(&row(&[1, 2, 3], &longer)).is_ok());
    for cut in 0..bytes.len() {
        assert_eq!(refusal(&bytes[..cut]), Error::Truncated, "{cut}");
    }
}

#[test]
fn random_profiles_and_random_changes_never_panic() {
    let mut x = 1771u32;
    let mut random = || {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (x >> 16) as usize
    };
    let good: Vec<Vec<u8>> = ALL.iter().map(|(_, fixture)| hex(fixture.icc)).collect();
    let mut read = 0;
    for round in 0..3_000 {
        let mut icc = good[round % good.len()].clone();
        for _ in 0..random() % 4 + 1 {
            // Half of the changes are to the tag table and the header.
            let end = if random() % 2 == 0 { TABLE + 84 } else { icc.len() };
            let at = random() % end;
            icc[at] = [0, 1, 0x7F, 0x80, 0xFF, random() as u8][random() % 6];
        }
        read += to_srgb(&row(&[0, 128, 255], &icc)).is_ok() as u32;
        let noise: Vec<u8> = (0..random() % 400).map(|_| random() as u8).collect();
        assert!(to_srgb(&row(&[0, 128, 255], &noise)).is_err());
        // Noise behind a good header and tag count.
        let mut tail = good[round % good.len()].clone();
        tail[TABLE..].iter_mut().for_each(|b| *b = random() as u8);
        assert_eq!(be32(&tail[COUNT..]), 7);
        let _ = to_srgb(&row(&[0, 128, 255], &tail));
    }
    // Some changes do no harm, and some do.
    assert!(read > 300 && read < 2_700, "{read}");
}

const ALL: [(&str, Fixture); 5] = [
    ("sRGB", SRGB),
    ("Display P3", DISPLAY_P3),
    ("Adobe RGB", ADOBE_RGB),
    ("Rec. 2020", REC_2020),
    ("three curves", THREE_CURVES),
];

// BEGIN GENERATED FIXTURES
// Written by icc_fixtures.py with LittleCMS 2.19 (Pillow 13.0.0); run it again
// rather than editing these by hand.

/// RGB colours.
const COLOURS: &str =
    "00000000005a0000ff005a00005a5a005aff00ff0000ff5a00ffff5a00005a005a5a00ff5a5a005a5a5a5a5aff5aff005aff\
     5a5affffff0000ff005aff00ffff5a00ff5a5aff5affffff00ffff5affffff010101808080c864320a141eea332375fb4c28\
     3cc8";

/// sRGB's primaries, with its curve as parametric kind 3.
const SRGB: Fixture = Fixture {
    icc: "0000014800000000040000006d6e74725247422058595a200000000000000000000000006163737000000000000000000000\
     0000000000000000000000000000000000010000f6d6000100000000d32d0000000000000000000000000000000000000000\
     000000000000000000000000000000000000000000000000000000000000000777747074000000d8000000147258595a0000\
     00ec000000146758595a00000100000000146258595a00000114000000147254524300000128000000206754524300000128\
     0000002062545243000001280000002058595a20000000000000f6d6000100000000d32d58595a200000000000006fa00000\
     38f50000039058595a2000000000000062970000b787000018d958595a20000000000000249f00000f840000b6c370617261\
     0000000000030000000266660000f2a700000d59000013d000000a5b",
    srgb: "00000000005a0000ff005a00005a5a005aff00ff0000ff5a00ffff5a00005a005a5a00ff5a5a005a5a5a5a5aff5aff005aff\
     5a5affffff0000ff005aff00ffff5a00ff5a5aff5affffff00ffff5affffff010101808080c864320a141eea332375fb4c28\
     3cc8",
};

/// Display P3, with sRGB's curve.
const DISPLAY_P3: Fixture = Fixture {
    icc: "0000014800000000040000006d6e74725247422058595a200000000000000000000000006163737000000000000000000000\
     0000000000000000000000000000000000010000f6d6000100000000d32d0000000000000000000000000000000000000000\
     000000000000000000000000000000000000000000000000000000000000000777747074000000d8000000147258595a0000\
     00ec000000146758595a00000100000000146258595a00000114000000147254524300000128000000206754524300000128\
     0000002062545243000001280000002058595a20000000000000f6d6000100000000d32d58595a2000000000000083df0000\
     3dbfffffffbb58595a200000000000004abf0000b13700000ab958595a2000000000000028380000110b0000c8b970617261\
     0000000000030000000266660000f2a700000d59000013d000000a5b",
    srgb: "00000000005e0000ff005c00005c5b005cff00ff0000ff3300ffff63000063005d6300ff5a5a005a5a5a5a5aff00ff0000ff\
     3200ffffff0000ff0056ff00ffff4800ff4852ff48ffffff00ffff1fffffff010101808080d75d1f07141fff000003ff0022\
     3dd0",
};

/// Adobe RGB (1998), with its gamma of 563 / 256.
const ADOBE_RGB: Fixture = Fixture {
    icc: "0000013800000000020000006d6e74725247422058595a200000000000000000000000006163737000000000000000000000\
     0000000000000000000000000000000000010000f6d6000100000000d32d0000000000000000000000000000000000000000\
     000000000000000000000000000000000000000000000000000000000000000777747074000000d8000000147258595a0000\
     00ec000000146758595a00000100000000146258595a000001140000001472545243000001280000000e6754524300000128\
     0000000e62545243000001280000000e58595a20000000000000f6d6000100000000d32d58595a200000000000009c180000\
     4fa5000004fc58595a20000000000000348d0000a02c00000f9558595a2000000000000026310000102f0000be9b63757276\
     000000000000000102330000",
    srgb: "00000000005b0000ff005a00005a5a005aff00ff0000ff4700ffff69000069005b6900ff5a5a005a5a5a5a5aff00ff0000ff\
     4700ffffff0000ff005bff00ffff5a00ff5a5aff5affffff00ffff47ffffff000000818181e3642a000c18ff301d00fb3215\
     39cd",
};

/// Rec. 2020, with its curve as parametric kind 4.
const REC_2020: Fixture = Fixture {
    icc: "0000015000000000040000006d6e74725247422058595a200000000000000000000000006163737000000000000000000000\
     0000000000000000000000000000000000010000f6d6000100000000d32d0000000000000000000000000000000000000000\
     000000000000000000000000000000000000000000000000000000000000000777747074000000d8000000147258595a0000\
     00ec000000146758595a00000100000000146258595a00000114000000147254524300000128000000286754524300000128\
     0000002862545243000001280000002858595a20000000000000f6d6000100000000d32d58595a20000000000000ac690000\
     476fffffff8158595a200000000000002a690000ace3000007ad58595a20000000000000200300000bad0000cbfe70617261\
     0000000000040000000238e40000e8e000001720000038e4000014da0000000000000000",
    srgb: "00000000006e0000ff006e00006e69006cff00ff0000ff4200ffff84000081006d6f00ff6c69006868684e66ff00ff0000ff\
     4100ffffff0000ff0068ff00ffff3300ff3262ff2bffffff00ffff36ffffff0303038c8c8cf65e3207252fff002200ff2100\
     4bd7",
};

/// P3's primaries, with a table of 17 entries, a linear curve and a gamma of 1.8.
const THREE_CURVES: Fixture = Fixture {
    icc: "0000017400000000040000006d6e74725247422058595a200000000000000000000000006163737000000000000000000000\
     0000000000000000000000000000000000010000f6d6000100000000d32d0000000000000000000000000000000000000000\
     000000000000000000000000000000000000000000000000000000000000000777747074000000d8000000147258595a0000\
     00ec000000146758595a00000100000000146258595a000001140000001472545243000001280000002e6754524300000158\
     0000000c62545243000001640000001058595a20000000000000f6d6000100000000d32d58595a2000000000000083df0000\
     3dbfffffffbb58595a200000000000004abf0000b13700000ab958595a2000000000000028380000110b0000c8b963757276\
     00000000000000110000009302a406700c2013d01d96298837b748325b07704387f2a21fbed5de1cffff0000637572760000\
     0000000000007061726100000000000000000001cccd",
    srgb: "0000000000720000ff00a30000a36900a3ff00ff0000ff5500ffff6300006300716300ff3ca2003ca2683ca2ff00ff0000ff\
     5400ffffff0000ff006cff00ffff9b00ff9b62ff9bffffff00ffff4bffffff000d006ebe8fd0a722005123fc740002ff3b00\
     88d9",
};
// END GENERATED FIXTURES
