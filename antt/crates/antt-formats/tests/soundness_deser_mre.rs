// Copyright 2026 RattleX Contributors
// SPDX-License-Identifier: Apache-2.0
//
// Channel A -> Channel B regression tests for confirmed upstream AnTT
// deserialization & header-parsing defects tracked under RattleX upstream (#11):
//   - anthropics/rattle#1446: LEB128 decoders silently wrap values past integer width (2^64 -> 0, 2^128 -> 0)
//   - anthropics/rattle#1451: Checked-file header parser accepts duplicate singleton lines (last wins)
//   - anthropics/rattle#1452: Interface JSON parser truncates u64 -> u32 with `as u32` (2^32 -> 0)

use antt_bytes::bytes::Reader;
use antt_bytes::wire::Bytes as WireBytes;
use antt_formats::envelope::FORMAT;
use antt_formats::head::Stated;
use antt_formats::parts::index::{LEVELS_AT, RECORD, marks_of};
use antt_formats::rows::{Declared, Derived, Fixity, Global, Interface, Object, Rows};
use serde_json::json;

/// Upstream #1446: 2^64 encoded as 10-byte LEB128 ([0x80; 9, 0x02]) must be rejected, not wrapped to 0.
#[test]
fn mre_1446_antt_bytes_reader_rejects_u64_wraparound() {
    let two_pow_64 = [0x80u8, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x02];
    let mut r = Reader {
        bytes: &two_pow_64,
        pos: 0,
    };
    assert!(
        r.uint().is_err(),
        "antt_bytes::bytes::Reader::uint must reject 2^64 instead of wrapping to 0"
    );

    // 2^64 - 1 (u64::MAX) MUST still decode accurately.
    let u64_max = [0xffu8, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];
    let mut r_max = Reader {
        bytes: &u64_max,
        pos: 0,
    };
    assert_eq!(r_max.uint().unwrap(), u64::MAX);
}

/// Upstream #1446: 2^128 encoded as 19-byte LEB128 ([0x80; 18, 0x04]) must be rejected, not wrapped to 0.
#[test]
fn mre_1446_antt_bytes_wire_rejects_u128_wraparound() {
    let mut two_pow_128 = [0x80u8; 19];
    two_pow_128[18] = 0x04;
    let mut b = WireBytes(&two_pow_128);
    assert_eq!(
        b.number::<u128>(),
        None,
        "antt_bytes::wire::Bytes::number::<u128> must reject 2^128 instead of wrapping to Some(0)"
    );
    let mut b32 = WireBytes(&two_pow_128);
    assert_eq!(
        b32.number::<u32>(),
        None,
        "antt_bytes::wire::Bytes::number::<u32> must reject 2^128 instead of wrapping to Some(0)"
    );

    // u128::MAX MUST still decode accurately.
    let mut u128_max = [0xffu8; 19];
    u128_max[18] = 0x03;
    let mut b_max = WireBytes(&u128_max);
    assert_eq!(b_max.number::<u128>(), Some(u128::MAX));
}

fn minimal_valid_header_with_extra(extra_line: &str) -> Vec<u8> {
    format!(
        "--@ antt-checked {FORMAT}\n\
         --@ kernel test-kernel\n\
         --@ module Test.Mod\n\
         --@ library testlib\n\
         --@ source sha256:0000\n\
         --@ content sha256:1111\n\
         --@ exports sha256:2222 sha256:3333\n\
         --@ shows 0\n\
         --@ imports-written \n\
         --@ declarations 0\n\
         --@ items 0\n\
         --@ directory 0\n\
         --@ limits steps 1000 bytes 1000 nodes 1000\n\
         --@ natives \n\
         --@ holes []\n\
         --@ axioms []\n\
         --@ rests-on []\n\
         --@ reads incomplete\n\
         {extra_line}\
         --@ head sha256:4444\n\
         --@ digest sha256:5555\n\
         --@ body 0\n"
    )
    .into_bytes()
}

/// Upstream #1451: Duplicate singleton header lines (e.g., two `--@ module` or `--@ content`) must be rejected.
#[test]
fn mre_1451_header_parser_rejects_duplicate_singleton_lines() {
    // Baseline sanity: valid single header parses cleanly.
    let base = minimal_valid_header_with_extra("");
    assert!(Stated::parse(&base).is_ok(), "baseline header must parse");

    let duplicates = [
        format!("--@ antt-checked {FORMAT}\n"),
        "--@ kernel evil-kernel\n".to_string(),
        "--@ module Evil.Mod\n".to_string(),
        "--@ library evillib\n".to_string(),
        "--@ source sha256:ffff\n".to_string(),
        "--@ content sha256:eeee\n".to_string(),
        "--@ exports sha256:aaaa sha256:bbbb\n".to_string(),
        "--@ shows 0\n".to_string(),
        "--@ imports-written Foo\n".to_string(),
        "--@ declarations 99\n".to_string(),
        "--@ items 99\n".to_string(),
        "--@ directory 0\n".to_string(),
    ];

    for dup in &duplicates {
        let bytes = minimal_valid_header_with_extra(dup);
        assert!(
            Stated::parse(&bytes).is_err(),
            "Stated::parse must reject duplicate singleton header line: {dup:?}"
        );
    }
}

/// Upstream #1452: Interface JSON u32 fields must reject values > u32::MAX (e.g. 2^32) instead of wrapping to 0.
#[test]
fn mre_1452_interface_json_rejects_u32_wraparound() {
    let wrap: u64 = (u32::MAX as u64) + 1; // 4_294_967_296 = 2^32

    // 1. Fixity level
    assert!(
        Fixity::of_json(&json!(["left", wrap])).is_err(),
        "Fixity::of_json must reject level = 2^32 instead of wrapping to 0"
    );

    // 2. Declared -> Kind::Field index
    assert!(
        Declared::of_json(&json!({
            "name": "f",
            "kind": {
                "field": 0,
                "index": wrap,
                "fixity": null,
                "pub": true
            }
        }))
        .is_err(),
        "Declared::of_json must reject field index = 2^32 instead of wrapping to 0"
    );

    // 3. Global -> StandsFor::Sort / StandsFor::Con & module block triple
    let global_sort = json!({
        "name": "S",
        "kernel": {"sort": wrap, "data": "D"},
        "set": [],
        "axiom": false,
        "levels": [],
        "telescope": [],
        "determined": [],
        "module": [],
        "unfoldable": false,
        "private": false,
        "pattern": false
    });
    assert!(
        Global::of_json(&global_sort).is_err(),
        "Global::of_json must reject StandsFor::Sort sort = 2^32 instead of wrapping to 0"
    );

    let global_block = json!({
        "name": "f",
        "kernel": {"def": "M.f"},
        "set": [],
        "axiom": false,
        "levels": [],
        "telescope": [],
        "determined": [],
        "module": [[wrap, 0, 0]],
        "unfoldable": false,
        "private": false,
        "pattern": false
    });
    assert!(
        Global::of_json(&global_block).is_err(),
        "Global::of_json must reject block entry = 2^32 instead of wrapping to 0"
    );

    // 4. Derived sort, ap constructor, tails constructor
    let derived_sort = json!({
        "data": "D",
        "sort": wrap,
        "ap": [],
        "tails": [],
        "levels": [],
        "kappa": "k"
    });
    assert!(
        Derived::of_json(&derived_sort).is_err(),
        "Derived::of_json must reject sort = 2^32 instead of wrapping to 0"
    );

    let derived_ap = json!({
        "data": "D",
        "sort": 0,
        "ap": [[wrap, "c"]],
        "tails": [],
        "levels": [],
        "kappa": "k"
    });
    assert!(
        Derived::of_json(&derived_ap).is_err(),
        "Derived::of_json must reject ap constructor = 2^32 instead of wrapping to 0"
    );

    let derived_tails = json!({
        "data": "D",
        "sort": 0,
        "ap": [],
        "tails": [[wrap, []]],
        "levels": [],
        "kappa": "k"
    });
    assert!(
        Derived::of_json(&derived_tails).is_err(),
        "Derived::of_json must reject tails constructor = 2^32 instead of wrapping to 0"
    );

    // 5. Interface takes + live Rows::from / Object::takes paths
    let iface_takes = json!({
        "globals": [],
        "exports": [],
        "uses": [],
        "modules": [],
        "derived": [],
        "takes": wrap
    });
    assert!(
        Interface::of_json(&iface_takes).is_err(),
        "Interface::of_json must reject takes = 2^32 instead of wrapping to 0"
    );
    assert!(
        Object(&iface_takes).takes().is_err(),
        "Object::takes must reject takes = 2^32 instead of wrapping to 0"
    );
    let rows_takes = Rows::from(&iface_takes);
    assert!(
        rows_takes.takes.is_err(),
        "Rows::from must reject takes = 2^32 on the live artifact-loading path"
    );

    let iface_takes_max = json!({
        "globals": [],
        "exports": [],
        "uses": [],
        "modules": [],
        "derived": [],
        "takes": u32::MAX
    });
    assert_eq!(Rows::from(&iface_takes_max).takes, Ok(u32::MAX));

    // 6. parts::index::marks_of must reject level counts overflowing 24 bits or u32
    let max_levels = u64::from(u32::MAX >> LEVELS_AT);
    let row_ok = json!({
        "kind": "record",
        "kernel": {},
        "module": [[u32::MAX, max_levels, 0]]
    });
    assert_eq!(
        marks_of(&row_ok),
        Ok(RECORD | ((max_levels as u32) << LEVELS_AT))
    );

    let row_over_24 = json!({
        "kind": "record",
        "kernel": {},
        "module": [[u32::MAX, max_levels + 1, 0]]
    });
    assert!(
        marks_of(&row_over_24).is_err(),
        "marks_of must reject module level count >= 2^24 instead of shifting out high bits"
    );

    let row_over_32 = json!({
        "kind": "record",
        "kernel": {},
        "module": [[u32::MAX, wrap, 0]]
    });
    assert!(
        marks_of(&row_over_32).is_err(),
        "marks_of must reject module level count = 2^32 instead of truncating to 0"
    );
}
