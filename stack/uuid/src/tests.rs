//! UUIDs against the RFC 9562 layout: the canonical text form and the
//! braced and URN forms, the nil and max UUIDs, version and variant,
//! version 4 and version 7 from known inputs, malformed text, byte-order
//! comparison, the monotonicity of `GeneratorV7`, and the random-source
//! error paths.

use crate::{Error, GeneratorV7, Uuid, Variant};

/// The nil UUID of RFC 9562: all zero bits.
#[test]
fn the_nil_uuid_parses_and_formats() {
    let nil = Uuid::parse("00000000-0000-0000-0000-000000000000").unwrap();
    assert_eq!(nil, Uuid::NIL);
    assert_eq!(nil.to_string(), "00000000-0000-0000-0000-000000000000");
    assert_eq!(nil.version(), 0);
    assert_eq!(nil.variant(), Variant::Ncs);
    assert_eq!(nil.as_bytes(), &[0u8; 16]);
}

/// The max UUID: all one bits. Its variant bits are `11`, so it is not
/// the RFC 9562 variant.
#[test]
fn the_max_uuid_parses_and_formats() {
    let max = Uuid::parse("ffffffff-ffff-ffff-ffff-ffffffffffff").unwrap();
    assert_eq!(max, Uuid::MAX);
    assert_eq!(max.to_string(), "ffffffff-ffff-ffff-ffff-ffffffffffff");
    assert_eq!(max.version(), 15);
    assert_eq!(max.variant(), Variant::Future);
    assert_eq!(max.as_bytes(), &[0xFFu8; 16]);
}

/// Both cases are read, and the output is always lower case.
#[test]
fn parsing_reads_both_cases_and_formatting_writes_lower_case() {
    let lower = "abcdef01-2345-6789-abcd-ef0123456789";
    let upper = "ABCDEF01-2345-6789-ABCD-EF0123456789";
    let mixed = "AbCdEf01-2345-6789-aBcD-eF0123456789";
    let a = Uuid::parse(lower).unwrap();
    let b = Uuid::parse(upper).unwrap();
    let c = Uuid::parse(mixed).unwrap();
    assert_eq!(a, b);
    assert_eq!(a, c);
    assert_eq!(a.to_string(), lower);
    // What is written is read back.
    assert_eq!(Uuid::parse(&a.to_string()), Some(a));
    assert_eq!(Uuid::parse(&a.to_string().to_uppercase()), Some(a));
}

/// Every byte value round-trips through the text form.
#[test]
fn every_byte_pattern_round_trips() {
    for &byte in &[0x00u8, 0x01, 0x0F, 0x10, 0x7F, 0x80, 0xAB, 0xFE, 0xFF] {
        let bytes = [byte; 16];
        let uuid = Uuid::from_bytes(bytes);
        assert_eq!(Uuid::parse(&uuid.to_string()), Some(uuid), "byte {byte:#04x}");
        assert_eq!(uuid.as_bytes(), &bytes);
        assert_eq!(uuid.into_bytes(), bytes);
    }
}

/// Malformed text is refused: wrong length, dashes in the wrong place,
/// a non-hexadecimal character, braces, a `urn:` prefix.
#[test]
fn malformed_text_is_refused() {
    for text in [
        "",
        "00000000-0000-0000-0000-00000000000",       // 35 characters
        "00000000-0000-0000-0000-0000000000000",     // 37 characters
        "000000000000-0000-0000-0000-000000000000",  // dash in the wrong place
        "00000000_0000-0000-0000-000000000000",      // underscore instead of a dash
        "00000000-0000_0000-0000-000000000000",      // the second dash
        "00000000-0000-0000_0000-000000000000",      // the third dash
        "00000000-0000-0000-0000_000000000000",      // the fourth dash
        "00000000-0000-0000-0000-00000000000g",      // not a hexadecimal digit
        "00000000-0000-0000-0000-00000000000 ",      // a trailing space
        " 00000000-0000-0000-0000-000000000000",     // a leading space
        "{00000000-0000-0000-0000-000000000000}",    // braces
        "urn:uuid:00000000-0000-0000-0000-000000000000", // a URN prefix
        "00000000-0000-0000-0000-000000000000\n",    // a trailing newline
    ] {
        assert_eq!(Uuid::parse(text), None, "{text:?}");
    }
}

/// `parse_any` reads the canonical form as `parse` does, and also reads the
/// braced and `urn:uuid:` forms into the same bytes. `parse` stays strict.
#[test]
fn parse_any_reads_canonical_braced_and_urn_forms() {
    let want = Uuid::from_bytes([
        0xab, 0xcd, 0xef, 0x01, 0x23, 0x45, 0x67, 0x89,
        0xab, 0xcd, 0xef, 0x01, 0x23, 0x45, 0x67, 0x89,
    ]);
    let canonical = "abcdef01-2345-6789-abcd-ef0123456789";
    let braced = "{abcdef01-2345-6789-abcd-ef0123456789}";
    let urn = "urn:uuid:abcdef01-2345-6789-abcd-ef0123456789";
    assert_eq!(Uuid::parse_any(canonical), Some(want));
    assert_eq!(Uuid::parse_any(braced), Some(want));
    assert_eq!(Uuid::parse_any(urn), Some(want));
    assert_eq!(Uuid::parse(braced), None);
    assert_eq!(Uuid::parse(urn), None);
}

/// Both wrapped forms read hexadecimal digits in either case, and the URN
/// scheme and namespace are matched without regard to case.
#[test]
fn parse_any_reads_wrapped_forms_in_mixed_case() {
    let want = Uuid::from_bytes([
        0xab, 0xcd, 0xef, 0x01, 0x23, 0x45, 0x67, 0x89,
        0xab, 0xcd, 0xef, 0x01, 0x23, 0x45, 0x67, 0x89,
    ]);
    for form in [
        "{ABCDEF01-2345-6789-ABCD-EF0123456789}",
        "{AbCdEf01-2345-6789-aBcD-eF0123456789}",
        "urn:uuid:ABCDEF01-2345-6789-ABCD-EF0123456789",
        "urn:uuid:AbCdEf01-2345-6789-aBcD-eF0123456789",
        "URN:UUID:abcdef01-2345-6789-abcd-ef0123456789",
        "UrN:uUiD:AbCdEf01-2345-6789-aBcD-eF0123456789",
    ] {
        assert_eq!(Uuid::parse_any(form), Some(want), "{form}");
        assert_eq!(Uuid::parse(form), None, "{form}");
    }
}

/// A braced form needs exactly one `{` and one `}` around the canonical
/// text. A missing or extra brace is refused rather than trimmed.
#[test]
fn parse_any_refuses_a_missing_or_extra_brace() {
    for form in [
        "{abcdef01-2345-6789-abcd-ef0123456789",
        "abcdef01-2345-6789-abcd-ef0123456789}",
        "{{abcdef01-2345-6789-abcd-ef0123456789}",
        "{abcdef01-2345-6789-abcd-ef0123456789}}",
        "{{abcdef01-2345-6789-abcd-ef0123456789}}",
        "urn:uuid:{abcdef01-2345-6789-abcd-ef0123456789}",
        "urn:uuid:{abcdef01-2345-6789-abcd-ef0123456789",
        "urn:uuid:abcdef01-2345-6789-abcd-ef0123456789}",
        "{urn:uuid:abcdef01-2345-6789-abcd-ef0123456789}",
    ] {
        assert_eq!(Uuid::parse_any(form), None, "{form}");
    }
}

/// Other malformed wrapped forms are refused: wrong lengths, missing or
/// wrong separators, non-hexadecimal digits, whitespace and absent UUIDs.
#[test]
fn parse_any_refuses_other_malformed_forms() {
    for form in [
        "",
        "{abcdef01-2345-6789-abcd-ef012345678}",
        "{abcdef01-2345-6789-abcd-ef0123456789 }",
        " {abcdef01-2345-6789-abcd-ef0123456789}",
        "{abcdef01-2345-6789-abcd-ef012345678g}",
        "{abcdef0102345-6789-abcd-ef0123456789}",
        "urn:uuid:",
        "urn:uuid",
        "urn:uuid:abcdef01-2345-6789-abcd-ef012345678g",
        "urn:uuid:abcdef01-2345-6789-abcd-ef0123456789\n",
        " urn:uuid:abcdef01-2345-6789-abcd-ef0123456789",
        "urn:uuid:abcdef0102345-6789-abcd-ef0123456789",
        "urn:uuid:abcdef01-2345-6789-abcd-ef01234567890",
        "urn:uuid:{abcdef01-2345-6789-abcd-ef0123456789}",
        "xxxxxxxxxabcdef01-2345-6789-abcd-ef0123456789", // wrong URN prefix, right length
        "Xabcdef01-2345-6789-abcd-ef0123456789}",       // missing opening brace, right length
        "{abcdef01-2345-6789-abcd-ef0123456789X",       // missing closing brace, right length
    ] {
        assert_eq!(Uuid::parse_any(form), None, "{form}");
    }
}

/// The braced and URN writers emit lower case around the canonical form,
/// and `parse_any` reads both back.
#[test]
fn braced_and_urn_writers_write_lower_case_and_round_trip() {
    let uuid = Uuid::from_bytes([
        0xAB, 0xCD, 0xEF, 0x01, 0x23, 0x45, 0x67, 0x89,
        0xAB, 0xCD, 0xEF, 0x01, 0x23, 0x45, 0x67, 0x89,
    ]);
    let braced = uuid.to_braced();
    let urn = uuid.to_urn();
    assert_eq!(braced, "{abcdef01-2345-6789-abcd-ef0123456789}");
    assert_eq!(urn, "urn:uuid:abcdef01-2345-6789-abcd-ef0123456789");
    assert_eq!(Uuid::parse_any(&braced), Some(uuid));
    assert_eq!(Uuid::parse_any(&urn), Some(uuid));
}

/// The version is the high 4 bits of octet 6, the variant the high
/// bits of octet 8 (RFC 9562).
#[test]
fn version_and_variant_read_the_fields() {
    // Version 4, RFC 9562 variant.
    let v4 = Uuid::parse("12121212-1212-4212-9212-121212121212").unwrap();
    assert_eq!(v4.version(), 4);
    assert_eq!(v4.variant(), Variant::Rfc9562);

    // Version 7, RFC 9562 variant: octet 8 is 0x8F, bits `10`.
    let v7 = Uuid::parse("12121212-1212-7212-8f12-121212121212").unwrap();
    assert_eq!(v7.version(), 7);
    assert_eq!(v7.variant(), Variant::Rfc9562);

    // Variant boundaries, from octet 8 alone.
    for (octet, want) in [
        (0x00u8, Variant::Ncs),       // 0xx
        (0x3F, Variant::Ncs),         // 0xx
        (0x40, Variant::Ncs),         // 01x: still 0xx
        (0x7F, Variant::Ncs),         // 01x: still 0xx
        (0x80, Variant::Rfc9562),     // 10x
        (0xBF, Variant::Rfc9562),     // 10x
        (0xC0, Variant::Microsoft),   // 110
        (0xDF, Variant::Microsoft),   // 110
        (0xE0, Variant::Future),      // 111
        (0xFF, Variant::Future),      // 111
    ] {
        let mut bytes = [0u8; 16];
        bytes[8] = octet;
        assert_eq!(Uuid::from_bytes(bytes).variant(), want, "octet 8 = {octet:#04x}");
    }
}

/// Version 4 from known random bytes: the version and variant bits are
/// set, the other 122 bits are the caller's.
#[test]
fn version4_from_known_random_bytes() {
    // All zero random bytes: only the version and variant bits are set.
    let u = Uuid::new_v4_from_random([0x00; 16]);
    assert_eq!(u.to_string(), "00000000-0000-4000-8000-000000000000");
    assert_eq!(u.version(), 4);
    assert_eq!(u.variant(), Variant::Rfc9562);

    // All one random bytes: the version nibble becomes 4, the variant
    // bits become `10`, the rest stay 1.
    let u = Uuid::new_v4_from_random([0xFF; 16]);
    assert_eq!(u.to_string(), "ffffffff-ffff-4fff-bfff-ffffffffffff");
    assert_eq!(u.version(), 4);
    assert_eq!(u.variant(), Variant::Rfc9562);

    // A mixed pattern: 0x12 stays everywhere except the two fields.
    let u = Uuid::new_v4_from_random([0x12; 16]);
    assert_eq!(u.to_string(), "12121212-1212-4212-9212-121212121212");
    assert_eq!(u.version(), 4);
    assert_eq!(u.variant(), Variant::Rfc9562);
}

/// Version 7 from a known Unix time and random bytes, in the layout of
/// RFC 9562: the 48-bit time in the first six octets, then
/// the version, `rand_a`, the variant and `rand_b`.
#[test]
fn version7_from_known_time_and_random_bytes() {
    // Time zero, random zero: only the version and variant bits are set.
    let u = Uuid::new_v7(0, [0x00; 10]);
    assert_eq!(u.to_string(), "00000000-0000-7000-8000-000000000000");
    assert_eq!(u.version(), 7);
    assert_eq!(u.variant(), Variant::Rfc9562);

    // The largest 48-bit time and all one random bytes.
    let u = Uuid::new_v7(0x0000_FFFF_FFFF_FFFF, [0xFF; 10]);
    assert_eq!(u.to_string(), "ffffffff-ffff-7fff-bfff-ffffffffffff");
    assert_eq!(u.version(), 7);
    assert_eq!(u.variant(), Variant::Rfc9562);

    // 1557228400000 ms is 0x016A920BAD80: the first six octets must be
    // 01 6A 92 0B AD 80, whatever the random bytes are.
    let u = Uuid::new_v7(1_557_228_400_000, [0x00; 10]);
    assert_eq!(u.to_string(), "016a920b-ad80-7000-8000-000000000000");
    assert_eq!(&u.as_bytes()[..6], &[0x01, 0x6A, 0x92, 0x0B, 0xAD, 0x80]);

    // The time is truncated to 48 bits: a value with high bits set keeps
    // only the low 48.
    let u = Uuid::new_v7(0xFFFF_0000_FFFF_FFFF, [0x00; 10]);
    assert_eq!(&u.as_bytes()[..6], &[0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF]);

    // rand_a takes the low 4 bits of random[0] and all of random[1];
    // rand_b takes the low 6 bits of random[2] and all of random[3..10].
    // The high 4 bits of random[0] and the high 2 bits of random[2] are
    // not used: setting them does not change the UUID.
    let plain = Uuid::new_v7(0, [0x00; 10]);
    let with_unused = Uuid::new_v7(0, [0xF0, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    assert_eq!(plain, with_unused, "the unused high bits must not change the UUID");
}

/// Ordering is byte order: comparing UUIDs is comparing their 16 bytes
/// as a big-endian integer.
#[test]
fn ordering_is_byte_order() {
    let nil = Uuid::NIL;
    let max = Uuid::MAX;
    let a = Uuid::parse("00000000-0000-0000-0000-000000000001").unwrap();
    let b = Uuid::parse("00000000-0000-0000-0000-000000000002").unwrap();
    let c = Uuid::parse("00000000-0000-0000-0000-000000000100").unwrap();
    let d = Uuid::parse("00000000-0000-0000-0001-000000000000").unwrap();

    assert!(nil < a);
    assert!(a < b);
    assert!(b < c);
    assert!(c < d);
    assert!(d < max);
    assert!(nil < max);

    // The derived Ord agrees with the byte slices, in both directions.
    for x in [nil, a, b, c, d, max] {
        for y in [nil, a, b, c, d, max] {
            assert_eq!(x < y, x.as_bytes() < y.as_bytes(), "{x:?} vs {y:?}");
            assert_eq!(x > y, x.as_bytes() > y.as_bytes(), "{x:?} vs {y:?}");
            assert_eq!(x == y, x.as_bytes() == y.as_bytes(), "{x:?} vs {y:?}");
        }
    }
}

/// A version 4 UUID from the operating system's random source: the
/// version and variant bits are set, and two calls differ (chance
/// 2^-122 of being equal).
#[cfg(any(unix, windows))]
#[test]
fn version4_from_the_os_random_source() {
    let a = Uuid::new_v4().unwrap();
    let b = Uuid::new_v4().unwrap();
    assert_eq!(a.version(), 4);
    assert_eq!(a.variant(), Variant::Rfc9562);
    assert_eq!(b.version(), 4);
    assert_eq!(b.variant(), Variant::Rfc9562);
    assert_ne!(a, b, "two version 4 UUIDs were equal (chance 2^-122)");
    assert_ne!(a, Uuid::NIL);
}

/// On a system with no random source, version 4 is an error, never a
/// predictable value.
#[cfg(not(any(unix, windows)))]
#[test]
fn version4_without_a_random_source_is_an_error() {
    assert!(Uuid::new_v4().is_err());
}

/// The generator stays strictly increasing within one millisecond: each
/// call at the same time returns a greater UUID than the last.
#[cfg(any(unix, windows))]
#[test]
fn the_generator_is_strictly_increasing_within_one_millisecond() {
    let mut generator = GeneratorV7::new();
    let mut previous = generator.next(1_700_000_000_000).unwrap();
    for _ in 0..100 {
        let next = generator.next(1_700_000_000_000).unwrap();
        assert!(previous < next, "{previous:?} !< {next:?}");
        // The time part does not change within one millisecond.
        assert_eq!(&previous.as_bytes()[..6], &next.as_bytes()[..6]);
        previous = next;
    }
}

/// The generator stays strictly increasing when the clock goes back:
/// a call with an earlier time keeps the last time and increments the
/// random part, so the UUID still grows.
#[cfg(any(unix, windows))]
#[test]
fn the_generator_is_strictly_increasing_when_the_clock_goes_back() {
    let mut generator = GeneratorV7::new();
    let first = generator.next(1_700_000_000_000).unwrap();
    let second = generator.next(1_700_000_000_000).unwrap();
    assert!(first < second);

    // The clock goes back before the first call: the last time is kept.
    let third = generator.next(1_699_999_999_999).unwrap();
    assert!(second < third, "{second:?} !< {third:?}");
    assert_eq!(&third.as_bytes()[..6], &second.as_bytes()[..6], "the time part must stay");

    // And it goes back further still.
    let fourth = generator.next(1_600_000_000_000).unwrap();
    assert!(third < fourth, "{third:?} !< {fourth:?}");
    assert_eq!(&fourth.as_bytes()[..6], &third.as_bytes()[..6], "the time part must stay");

    // A later time than the last one uses it with fresh random bytes.
    let fifth = generator.next(1_800_000_000_000).unwrap();
    assert!(fourth < fifth, "{fourth:?} !< {fifth:?}");
    assert_ne!(&fifth.as_bytes()[..6], &fourth.as_bytes()[..6], "a later time must be used");
}

/// The generator's first call uses the time it is given, and a later
/// call with a later time moves forward.
#[cfg(any(unix, windows))]
#[test]
fn the_generator_uses_the_time_it_is_given() {
    let mut generator = GeneratorV7::new();
    let first = generator.next(1_000).unwrap();
    assert_eq!(&first.as_bytes()[..6], &[0, 0, 0, 0, 0x03, 0xE8]); // 1000 = 0x3E8
    assert_eq!(first.version(), 7);
    assert_eq!(first.variant(), Variant::Rfc9562);

    let second = generator.next(2_000).unwrap();
    assert_eq!(&second.as_bytes()[..6], &[0, 0, 0, 0, 0x07, 0xD0]); // 2000 = 0x7D0
    assert!(first < second);
}

/// A random source that always fails: the error of a system with no
/// source (`crypto::random::Error::Unsupported`).
fn no_random<const N: usize>() -> Result<[u8; N], crypto::random::Error> {
    Err(crypto::random::Error::Unsupported)
}

/// A random source that always succeeds with zero bytes.
fn zeros() -> Result<[u8; 10], crypto::random::Error> {
    Ok([0x00; 10])
}

/// A random source that must never be called.
fn must_not_be_called() -> Result<[u8; 10], crypto::random::Error> {
    panic!("the random source must not be called")
}

/// A random source that fails makes version 4 an `Error::NoRandom` on
/// any platform; a working source gives the UUID of `new_v4_from_random`.
#[test]
fn a_failing_random_source_makes_version4_an_error() {
    assert_eq!(Uuid::new_v4_from_source(no_random::<16>()), Err(Error::NoRandom));
    assert_eq!(
        Uuid::new_v4_from_source(Ok([0x12; 16])),
        Ok(Uuid::new_v4_from_random([0x12; 16]))
    );
}

/// A random source that fails makes the generator return
/// `Error::NoRandom` and leave its state unchanged, on any platform:
/// the next call still uses the time it is given.
#[test]
fn a_failing_random_source_makes_the_generator_an_error_and_keeps_its_state() {
    let mut generator = GeneratorV7::new();
    assert_eq!(generator.next_with(1_000, no_random::<10>), Err(Error::NoRandom));
    // The state is untouched: the time is used as given, with fresh bytes.
    let first = generator.next_with(1_000, zeros).unwrap();
    assert_eq!(&first.as_bytes()[..6], &[0, 0, 0, 0, 0x03, 0xE8]); // 1000 = 0x3E8

    // The same after a successful call, with a later time: the state
    // still holds the earlier UUID, so the retry uses the later time.
    assert_eq!(generator.next_with(2_000, no_random::<10>), Err(Error::NoRandom));
    let second = generator.next_with(2_000, zeros).unwrap();
    assert!(first < second);
    assert_eq!(&second.as_bytes()[..6], &[0, 0, 0, 0, 0x07, 0xD0]); // 2000 = 0x7D0
}

/// Within one millisecond, and when the clock goes back, the generator
/// increments the random bits without calling the random source at
/// all, so this holds on every platform.
#[test]
fn the_generator_increments_without_calling_the_random_source() {
    let mut generator = GeneratorV7::new();
    let first = generator.next_with(1_000, zeros).unwrap();

    // The same millisecond: the random bits grow by one, no source call.
    let second = generator.next_with(1_000, must_not_be_called).unwrap();
    assert!(first < second);
    assert_eq!(&second.as_bytes()[..6], &first.as_bytes()[..6]);

    // The clock goes back: the last time is kept, the random bits grow.
    let third = generator.next_with(999, must_not_be_called).unwrap();
    assert!(second < third);
    assert_eq!(&third.as_bytes()[..6], &second.as_bytes()[..6]);
}

/// After 2^74 UUIDs in one millisecond the generator returns
/// `Error::Exhausted` and keeps its state: the same millisecond stays
/// exhausted, a later millisecond works again.
#[test]
fn the_generator_reports_exhaustion_and_keeps_its_state() {
    // The last random value of the millisecond: one more increment
    // would pass 2^74. The same millisecond, so no source is called.
    let mut generator = GeneratorV7 {
        last_ts_ms: 1_000,
        last_rand: (1u128 << 74) - 1,
        has_last: true,
    };
    assert_eq!(generator.next(1_000), Err(Error::Exhausted));
    // The state is unchanged: the same millisecond is exhausted still.
    assert_eq!(generator.next(1_000), Err(Error::Exhausted));
    // A later millisecond takes fresh random bytes and works.
    let next = generator.next_with(1_001, zeros).unwrap();
    assert_eq!(&next.as_bytes()[..6], &[0, 0, 0, 0, 0x03, 0xE9]); // 1001 = 0x3E9
}

/// The test vectors of RFC 9562 appendix A, one for each version there.
#[test]
fn the_vectors_of_appendix_a_have_their_version_and_variant() {
    for (version, text) in [
        (1, "C232AB00-9414-11EC-B3C8-9F6BDECED846"),
        (3, "5df41881-3aed-3515-88a7-2f4a814cf09e"),
        (4, "919108f7-52d1-4320-9bac-f847db4148a8"),
        (5, "2ed6657d-e927-568b-95e1-2665a8aea6a2"),
        (6, "1EC9414C-232A-6B00-B3C8-9F6BDECED846"),
        (7, "017F22E2-79B0-7CC3-98C4-DC0C0C07398F"),
    ] {
        let uuid = Uuid::parse(text).unwrap();
        assert_eq!(uuid.version(), version, "{text}");
        assert_eq!(uuid.variant(), Variant::Rfc9562, "{text}");
        assert_eq!(uuid.to_string(), text.to_ascii_lowercase());
    }
}

/// Appendix A.6: the version 7 vector is built from its time and its
/// random fields, `rand_a` 0xCC3 and `rand_b` 0x18C4DC0C0C07398F.
#[test]
fn the_version_7_vector_of_appendix_a_is_built_from_its_fields() {
    let random = [0x0C, 0xC3, 0x18, 0xC4, 0xDC, 0x0C, 0x0C, 0x07, 0x39, 0x8F];
    let uuid = Uuid::new_v7(0x017F_22E2_79B0, random);
    assert_eq!(uuid.to_string(), "017f22e2-79b0-7cc3-98c4-dc0c0c07398f");
}

/// The generator keeps the low 48 bits of a time, as `new_v7` does: one
/// past them does not count as later.
#[test]
fn the_generator_compares_times_on_48_bits() {
    let mut generator = GeneratorV7::new();
    let first = generator.next_with(1_000, zeros).unwrap();
    let second = generator.next_with((1 << 48) + 999, must_not_be_called).unwrap();
    assert_eq!(&second.as_bytes()[..6], &first.as_bytes()[..6]);
    assert!(second > first);
}
