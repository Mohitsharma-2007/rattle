//! `deflate`, `gzip` and `zlib` write what they wrote before `Encoder` came
//! (#1772): the length and the CRC-32 of each output were recorded from the
//! code of main as it was then (a244fea41), with this same file.

use crate::{adler32, crc32, deflate, gzip, zlib};

fn noise(len: usize, seed: u32) -> Vec<u8> {
    let mut seed = seed;
    (0..len)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as u8
        })
        .collect()
}

fn lines(len: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0u32;
    while out.len() < len {
        out.extend_from_slice(format!("{i} GET /items/{} 200 {}ms\n", i * i % 977, i % 13).as_bytes());
        i += 1;
    }
    out.truncate(len);
    out
}

fn inputs() -> Vec<(&'static str, Vec<u8>)> {
    let mixed = [lines(60_000), noise(50_000, 5), vec![7u8; 40_000], lines(50_000)].concat();
    vec![
        ("nothing", Vec::new()),
        ("one byte", b"a".to_vec()),
        ("hello", b"hello hello hello".to_vec()),
        ("lines, 3 500", lines(3_500)),
        ("noise, 300", noise(300, 1)),
        ("noise, 10 000", noise(10_000, 2)),
        ("letters, 70 000", noise(70_000, 3).iter().map(|b| b'a' + (b & 15)).collect()),
        ("zeros, 100 000", vec![0u8; 100_000]),
        ("lines, 65 535", lines(65_535)),
        ("mixed, 200 000", mixed),
    ]
}

/// The length and the CRC-32 of `deflate` of each input, on main.
const PINNED: [(&str, usize, u32); 10] = [
    ("nothing", 2, 0x6AF4413C),
    ("one byte", 3, 0xE7E27E37),
    ("hello", 9, 0xAF3EA793),
    ("lines, 3 500", 908, 0x7300E30C),
    ("noise, 300", 305, 0x2A5DA266),
    ("noise, 10 000", 10_005, 0x412001A6),
    ("letters, 70 000", 41_267, 0xD5BD8520),
    ("zeros, 100 000", 114, 0xF678C9F3),
    ("lines, 65 535", 14_385, 0xC8FCD58C),
    ("mixed, 200 000", 80_061, 0xDE66A9DB),
];

#[test]
fn the_whole_buffer_functions_write_what_they_wrote_on_main() {
    let mut got = Vec::new();
    for (name, input) in inputs() {
        let raw = deflate(&input);
        got.push((name, raw.len(), crc32(&raw)));
        // The wrappers are the same stream between their own few bytes.
        let around = zlib(&input);
        assert_eq!(around[..2], [0x78, 0x9C], "{name}");
        assert_eq!(around[2..around.len() - 4], raw, "{name}");
        assert_eq!(around[around.len() - 4..], adler32(&input).to_be_bytes(), "{name}");
        let around = gzip(&input);
        assert_eq!(around[..10], [0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 255], "{name}");
        assert_eq!(around[10..around.len() - 8], raw, "{name}");
        assert_eq!(around[around.len() - 8..around.len() - 4], crc32(&input).to_le_bytes(), "{name}");
        assert_eq!(around[around.len() - 4..], (input.len() as u32).to_le_bytes(), "{name}");
    }
    assert_eq!(got, PINNED);
    assert_eq!(deflate(b""), [0x03, 0x00]);
}
