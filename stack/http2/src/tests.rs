//! RFC 7541 HPACK primitives test suite: integer coding, Huffman coding, and
//! static/dynamic tables.

use crate::hpack::huffman::{self, CODES};
use crate::hpack::integer;
use crate::hpack::table::{DynamicTable, Lookup, ENTRY_OVERHEAD, STATIC_LEN, STATIC_TABLE};
use crate::hpack::Error;

fn unhex(hex: &str) -> Vec<u8> {
    let clean: Vec<u8> = hex.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    assert_eq!(clean.len() % 2, 0);
    clean
        .chunks_exact(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

#[test]
fn integer_rfc7541_appendix_c1_examples_and_round_trips() {
    let mut buf = Vec::new();
    integer::encode(5, 0x00, 10, &mut buf).unwrap();
    assert_eq!(buf, [0x0a]);
    assert_eq!(integer::decode(5, &buf), Ok((10, 1)));

    buf.clear();
    integer::encode(5, 0xe0, 1337, &mut buf).unwrap();
    assert_eq!(buf, [0xff, 0x9a, 0x0a]);
    assert_eq!(integer::decode(5, &buf), Ok((1337, 3)));

    buf.clear();
    integer::encode(8, 0x00, 42, &mut buf).unwrap();
    assert_eq!(buf, [0x2a]);
    assert_eq!(integer::decode(8, &buf), Ok((42, 1)));

    // High prefix bits must be preserved by encode and ignored by decode.
    buf.clear();
    integer::encode(4, 0x10, 0, &mut buf).unwrap();
    assert_eq!(buf, [0x10]);
    assert_eq!(integer::decode(4, &buf), Ok((0, 1)));

    for prefix in 1u8..=8 {
        let max_inline = (1u64 << prefix) - 1;
        for &val in &[0, 1, max_inline.saturating_sub(1), max_inline, max_inline + 1, 127, 128, 16384, u64::MAX] {
            let mut enc = Vec::new();
            let high_mask = if prefix < 8 { 0xffu8 << prefix } else { 0 };
            integer::encode(prefix, high_mask, val, &mut enc).unwrap();
            assert_eq!(integer::decode(prefix, &enc), Ok((val, enc.len())), "prefix={prefix} val={val}");
        }
    }
}

#[test]
fn integer_invalid_prefix_truncated_and_overflow_are_refused() {
    let mut buf = Vec::new();
    assert_eq!(integer::encode(0, 0, 1, &mut buf), Err(Error::InvalidPrefix));
    assert_eq!(integer::encode(9, 0, 1, &mut buf), Err(Error::InvalidPrefix));
    assert_eq!(integer::decode(0, &[0]), Err(Error::InvalidPrefix));
    assert_eq!(integer::decode(9, &[0]), Err(Error::InvalidPrefix));

    assert_eq!(integer::decode(5, &[]), Err(Error::Truncated));
    assert_eq!(integer::decode(5, &[0x1f]), Err(Error::Truncated));
    assert_eq!(integer::decode(5, &[0x1f, 0x80]), Err(Error::Truncated));

    // Overlong / u64-overflowing continuation sequences must fail cleanly.
    let overflow = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x02];
    assert_eq!(integer::decode(8, &overflow), Err(Error::IntegerOverflow));
    let overlong_zeros = [0x1f, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x00];
    assert_eq!(integer::decode(5, &overlong_zeros), Err(Error::IntegerOverflow));
}

#[test]
fn huffman_kraft_sum_and_all_256_byte_values_round_trip() {
    let kraft: u64 = CODES.iter().map(|&(_, len)| 1u64 << (30 - len)).sum();
    assert_eq!(kraft, 1u64 << 30);

    // Every individual byte 0x00..=0xFF must round-trip cleanly.
    for b in 0u8..=255 {
        let mut enc = Vec::new();
        huffman::encode(&[b], &mut enc);
        assert_eq!(enc.len(), huffman::encoded_len(&[b]));
        assert_eq!(huffman::decode(&enc), Ok(vec![b]), "byte {b}");
    }

    let all_bytes: Vec<u8> = (0u8..=255).collect();
    let mut enc = Vec::new();
    huffman::encode(&all_bytes, &mut enc);
    assert_eq!(enc.len(), huffman::encoded_len(&all_bytes));
    assert_eq!(huffman::decode(&enc), Ok(all_bytes));

    assert_eq!(huffman::decode(&[]), Ok(Vec::new()));
    assert_eq!(huffman::encoded_len(&[]), 0);

    // RFC 7541 Appendix C.4.1 "www.example.com"
    let mut host = Vec::new();
    huffman::encode(b"www.example.com", &mut host);
    assert_eq!(host, unhex("f1e3 c2e5 f23a 6ba0 ab90 f4ff"));
    assert_eq!(huffman::decode(&host), Ok(b"www.example.com".to_vec()));
}

#[test]
fn huffman_invalid_padding_and_eos_symbol_are_refused() {
    // 'a' is 5 bits (00011); valid 3-bit padding is 111 -> 0x1f.
    assert_eq!(huffman::decode(&[0x1f]), Ok(b"a".to_vec()));
    // Any 0 bit inside the 3-bit padding must be refused.
    for bad_pad in 0u8..7 {
        let byte = (0x03 << 3) | bad_pad;
        assert_eq!(huffman::decode(&[byte]), Err(Error::InvalidHuffmanPadding), "byte={byte:#04x}");
    }

    // 8 bits of 1s is > 7 bits of padding without forming a symbol -> refused.
    assert_eq!(huffman::decode(&[0xff]), Err(Error::InvalidHuffmanPadding));
    // '0' (5 bits: 00000) + 11 bits of 1s (3 bits in byte 0, 8 bits in byte 1).
    assert_eq!(huffman::decode(&[0x07, 0xff]), Err(Error::InvalidHuffmanPadding));

    // Explicit 30-bit EOS symbol (0x3fffffff) followed by 2 padding 1s -> 0xff, 0xff, 0xff, 0xff.
    assert_eq!(huffman::decode(&[0xff, 0xff, 0xff, 0xff]), Err(Error::HuffmanEos));
    // 'a' (5 bits: 00011) + 30-bit EOS (111 | ffffffff | 111) + 5 pad 1s.
    assert_eq!(huffman::decode(&[0x1f, 0xff, 0xff, 0xff, 0xff]), Err(Error::HuffmanEos));
}

#[test]
fn static_and_dynamic_tables_index_lookup_and_evict_per_rfc7541() {
    assert_eq!(STATIC_LEN, 61);
    let mut table = DynamicTable::new(128);
    assert_eq!(table.get(0), None);
    assert_eq!(table.get(1), Some((&b":authority"[..], &b""[..])));
    assert_eq!(table.get(2), Some((&b":method"[..], &b"GET"[..])));
    assert_eq!(table.get(61), Some((&b"www-authenticate"[..], &b""[..])));
    assert_eq!(table.get(62), None);
    assert_eq!(STATIC_TABLE[60], (&b"www-authenticate"[..], &b""[..]));

    // Entry overhead is 32 octets: "a" (1) + "b" (1) + 32 = 34.
    table.insert(b"a".to_vec(), b"b".to_vec());
    assert_eq!(table.size(), 2 + ENTRY_OVERHEAD);
    assert_eq!(table.len(), 1);
    assert_eq!(table.get(62), Some((&b"a"[..], &b"b"[..])));

    // Newest inserted entry is always at index 62.
    table.insert(b"c".to_vec(), b"dd".to_vec());
    assert_eq!(table.get(62), Some((&b"c"[..], &b"dd"[..])));
    assert_eq!(table.get(63), Some((&b"a"[..], &b"b"[..])));
    assert_eq!(table.size(), 34 + 35);

    // Lookup prefers exact match across static and dynamic tables.
    assert_eq!(table.find(b":method", b"GET"), Lookup::Exact(2));
    assert_eq!(table.find(b":method", b"PUT"), Lookup::NameOnly(2));
    assert_eq!(table.find(b"c", b"dd"), Lookup::Exact(62));
    assert_eq!(table.find(b"c", b"other"), Lookup::NameOnly(62));
    assert_eq!(table.find(b"missing", b"x"), Lookup::None);

    // Reducing max_size evicts oldest entries first.
    table.set_max_size(40);
    assert_eq!(table.len(), 1);
    assert_eq!(table.get(62), Some((&b"c"[..], &b"dd"[..])));
    assert_eq!(table.get(63), None);

    // RFC 7541 §4.4: inserting an entry larger than max_size empties the table without error.
    table.insert(b"too-big".to_vec(), b"for-40-byte-table".to_vec());
    assert!(table.is_empty());
    assert_eq!(table.size(), 0);
}

// ---------------------------------------------------------------------------
// Header blocks (RFC 7541 Appendix C.3, C.4 and C.5).
// ---------------------------------------------------------------------------

use crate::hpack::{Decoder, Encoder, Header};

fn list(pairs: &[(&str, &str)]) -> Vec<Header> {
    pairs.iter().map(|(n, v)| Header::new(n.as_bytes(), v.as_bytes())).collect()
}

fn table_of(table: &DynamicTable) -> Vec<(String, String)> {
    table
        .iter()
        .map(|e| (String::from_utf8(e.name.clone()).unwrap(), String::from_utf8(e.value.clone()).unwrap()))
        .collect()
}

fn requests() -> [Vec<Header>; 3] {
    [
        list(&[(":method", "GET"), (":scheme", "http"), (":path", "/"), (":authority", "www.example.com")]),
        list(&[
            (":method", "GET"),
            (":scheme", "http"),
            (":path", "/"),
            (":authority", "www.example.com"),
            ("cache-control", "no-cache"),
        ]),
        list(&[
            (":method", "GET"),
            (":scheme", "https"),
            (":path", "/index.html"),
            (":authority", "www.example.com"),
            ("custom-key", "custom-value"),
        ]),
    ]
}

fn check_requests(huffman: bool, blocks: [&str; 3]) {
    let mut encoder = Encoder::new(huffman);
    let mut decoder = Decoder::new(4096, 16 * 1024);
    let sizes = [57, 110, 164];
    for ((headers, hex), size) in requests().iter().zip(blocks).zip(sizes) {
        let mut block = Vec::new();
        encoder.encode(headers, &mut block);
        assert_eq!(block, unhex(hex));
        assert_eq!(&decoder.decode(&block).unwrap(), headers);
        assert_eq!(decoder.table().size(), size);
        assert_eq!(encoder.table().size(), size);
    }
    assert_eq!(
        table_of(decoder.table()),
        [("custom-key", "custom-value"), ("cache-control", "no-cache"), (":authority", "www.example.com")]
            .map(|(n, v)| (n.to_string(), v.to_string()))
    );
}

#[test]
fn request_blocks_match_rfc7541_appendix_c3_without_huffman() {
    check_requests(
        false,
        [
            "8286 8441 0f77 7777 2e65 7861 6d70 6c65 2e63 6f6d",
            "8286 84be 5808 6e6f 2d63 6163 6865",
            "8287 85bf 400a 6375 7374 6f6d 2d6b 6579 0c63 7573 746f 6d2d 7661 6c75 65",
        ],
    );
}

#[test]
fn request_blocks_match_rfc7541_appendix_c4_with_huffman() {
    check_requests(
        true,
        [
            "8286 8441 8cf1 e3c2 e5f2 3a6b a0ab 90f4 ff",
            "8286 84be 5886 a8eb 1064 9cbf",
            "8287 85bf 4088 25a8 49e9 5ba9 7d7f 8925 a849 e95b b8e8 b4bf",
        ],
    );
}

#[test]
fn response_blocks_with_eviction_match_rfc7541_appendix_c5() {
    let mut decoder = Decoder::new(256, 16 * 1024);
    let first = "4803 3330 3258 0770 7269 7661 7465 611d 4d6f 6e2c 2032 3120 4f63 7420 3230 3133 2032 303a 3133 3a32 3120 474d 546e 1768 7474 7073 3a2f 2f77 7777 2e65 7861 6d70 6c65 2e63 6f6d";
    assert_eq!(
        decoder.decode(&unhex(first)).unwrap(),
        list(&[
            (":status", "302"),
            ("cache-control", "private"),
            ("date", "Mon, 21 Oct 2013 20:13:21 GMT"),
            ("location", "https://www.example.com"),
        ])
    );
    assert_eq!(decoder.table().size(), 222);

    // ":status: 307" evicts the oldest entry, ":status: 302".
    assert_eq!(
        decoder.decode(&unhex("4803 3330 37c1 c0bf")).unwrap(),
        list(&[
            (":status", "307"),
            ("cache-control", "private"),
            ("date", "Mon, 21 Oct 2013 20:13:21 GMT"),
            ("location", "https://www.example.com"),
        ])
    );
    assert_eq!(decoder.table().size(), 222);

    let third = "88c1 611d 4d6f 6e2c 2032 3120 4f63 7420 3230 3133 2032 303a 3133 3a32 3220 474d 54c0 5a04 677a 6970 7738 666f 6f3d 4153 444a 4b48 514b 425a 584f 5157 454f 5049 5541 5851 5745 4f49 553b 206d 6178 2d61 6765 3d33 3630 303b 2076 6572 7369 6f6e 3d31";
    let headers = list(&[
        (":status", "200"),
        ("cache-control", "private"),
        ("date", "Mon, 21 Oct 2013 20:13:22 GMT"),
        ("location", "https://www.example.com"),
        ("content-encoding", "gzip"),
        ("set-cookie", "foo=ASDJKHQKBZXOQWEOPIUAXQWEOIU; max-age=3600; version=1"),
    ]);
    assert_eq!(decoder.decode(&unhex(third)).unwrap(), headers);
    assert_eq!(decoder.table().size(), 215);
    assert_eq!(
        table_of(decoder.table()),
        [
            ("set-cookie", "foo=ASDJKHQKBZXOQWEOPIUAXQWEOIU; max-age=3600; version=1"),
            ("content-encoding", "gzip"),
            ("date", "Mon, 21 Oct 2013 20:13:22 GMT"),
        ]
        .map(|(n, v)| (n.to_string(), v.to_string()))
    );
}

#[test]
fn a_sensitive_field_is_never_indexed_on_either_side() {
    let mut encoder = Encoder::new(true);
    let mut decoder = Decoder::new(4096, 16 * 1024);
    let headers = vec![Header::sensitive(b"authorization", b"Bearer secret"), Header::sensitive(b"x-pin", b"1234")];
    for _ in 0..2 {
        let mut block = Vec::new();
        encoder.encode(&headers, &mut block);
        // Never indexed with the static name "authorization" (23), then a new name.
        assert_eq!(block[0], 0x1f);
        assert_eq!(block[1], 23 - 15);
        assert_eq!(decoder.decode(&block).unwrap(), headers);
        assert!(encoder.table().is_empty());
        assert!(decoder.table().is_empty());
    }
}

#[test]
fn a_table_size_update_leads_the_next_block_and_is_checked() {
    let mut encoder = Encoder::new(false);
    let mut decoder = Decoder::new(4096, 16 * 1024);
    let mut block = Vec::new();
    encoder.encode(&list(&[("x-a", "1")]), &mut block);
    decoder.decode(&block).unwrap();
    assert_eq!(decoder.table().len(), 1);

    // Shrunk to 0 then grown to 100 between blocks: both are sent, lowest first,
    // so the peer evicts everything before the next field.
    encoder.set_max_table_size(0);
    encoder.set_max_table_size(100);
    block.clear();
    encoder.encode(&list(&[("x-b", "2")]), &mut block);
    assert_eq!(&block[..3], [0x20, 0x3f, 100 - 31]);
    decoder.decode(&block).unwrap();
    assert_eq!(table_of(decoder.table()), [("x-b".to_string(), "2".to_string())]);
    assert_eq!(decoder.table().max_size(), 100);

    // Above what our settings allow.
    let mut small = Decoder::new(100, 16 * 1024);
    assert_eq!(small.decode(&[0x3f, 0x46]), Err(Error::TableSizeTooLarge));
    assert_eq!(small.decode(&[0x3f, 0x45]), Ok(vec![]));
    // After a field of the same block.
    assert_eq!(small.decode(&[0x82, 0x20]), Err(Error::MisplacedSizeUpdate));
}

#[test]
fn bad_indexes_short_strings_and_big_lists_are_refused() {
    let mut decoder = Decoder::new(4096, 16 * 1024);
    // Index 0, and one past the (empty) dynamic table.
    assert_eq!(decoder.decode(&[0x80]), Err(Error::InvalidIndex));
    assert_eq!(decoder.decode(&[0xbe]), Err(Error::InvalidIndex));
    assert_eq!(decoder.decode(&[0x7e, 0x01, b'x']), Err(Error::InvalidIndex));
    // A string longer than what is left of the block, a length cut short, a huge
    // length, and one past u64.
    assert_eq!(decoder.decode(&[0x40, 0x03, b'a', b'b']), Err(Error::Truncated));
    assert_eq!(decoder.decode(&[0x04, 0x01, b'a', 0x7f]), Err(Error::Truncated));
    assert_eq!(decoder.decode(&[0x00, 0x7f, 0xff, 0xff, 0xff, 0x0f, b'a']), Err(Error::Truncated));
    assert_eq!(decoder.decode(&[0x00, 0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f]), Err(Error::IntegerOverflow));
    // A Huffman string with bad padding.
    assert_eq!(decoder.decode(&[0x04, 0x81, 0x00]), Err(Error::InvalidHuffmanPadding));

    // Two fields of 32 + 2 = 34 octets fit in 68 and not in 67.
    let block = [0x00, 0x01, b'a', 0x01, b'b', 0x00, 0x01, b'c', 0x01, b'd'];
    assert_eq!(Decoder::new(4096, 68).decode(&block).map(|h| h.len()), Ok(2));
    assert_eq!(Decoder::new(4096, 67).decode(&block), Err(Error::HeaderListTooLarge));
}

#[test]
fn an_encoded_list_decodes_to_itself_across_many_blocks() {
    let mut encoder = Encoder::new(true);
    let mut decoder = Decoder::new(4096, 64 * 1024);
    encoder.set_max_table_size(256);
    for round in 0..50u32 {
        let headers = vec![
            Header::new(b":method", if round % 2 == 0 { b"GET" } else { b"POST" }),
            Header::new(b":path", format!("/item/{}", round % 7).as_bytes()),
            Header::new(b"x-round", round.to_string().as_bytes()),
            Header::new(b"user-agent", b"rattle"),
            Header::sensitive(b"cookie", format!("id={round}").as_bytes()),
            Header::new(&[0x00, 0xff, b'\n'], &(0..=255u8).collect::<Vec<u8>>()),
        ];
        let mut block = Vec::new();
        encoder.encode(&headers, &mut block);
        assert_eq!(decoder.decode(&block).unwrap(), headers, "round {round}");
        assert_eq!(table_of_raw(decoder.table()), table_of_raw(encoder.table()), "round {round}");
        assert!(decoder.table().size() <= 256);
    }
}

fn table_of_raw(table: &DynamicTable) -> Vec<(Vec<u8>, Vec<u8>)> {
    table.iter().map(|e| (e.name.clone(), e.value.clone())).collect()
}

// ---------------------------------------------------------------------------
// Frames (RFC 9113 sections 4 and 6).
// ---------------------------------------------------------------------------

use crate::frame::{self, setting, ErrorCode, Frame, FrameError, Priority, DEFAULT_MAX_FRAME_SIZE};

fn one(bytes: &[u8]) -> Result<Frame, FrameError> {
    match frame::decode(bytes, DEFAULT_MAX_FRAME_SIZE)? {
        Some((f, used)) => {
            assert_eq!(used, bytes.len());
            Ok(f)
        }
        None => panic!("frame incomplete"),
    }
}

fn raw(length: usize, kind: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
    let mut v = (length as u32).to_be_bytes()[1..].to_vec();
    v.push(kind);
    v.push(flags);
    v.extend_from_slice(&stream.to_be_bytes());
    v.extend_from_slice(payload);
    v
}

fn conn(code: ErrorCode) -> Result<Frame, FrameError> {
    Err(FrameError::Connection(code))
}

#[test]
fn every_frame_type_round_trips_byte_for_byte() {
    let p = Priority { exclusive: true, depends_on: 3, weight: 15 };
    let frames = vec![
        Frame::Data { stream: 1, end_stream: true, data: b"hello".to_vec() },
        Frame::Headers { stream: 3, end_stream: false, end_headers: true, priority: None, block: vec![0x82, 0x86] },
        Frame::Headers { stream: 5, end_stream: true, end_headers: false, priority: Some(p), block: vec![0x84] },
        Frame::Priority { stream: 7, priority: p },
        Frame::RstStream { stream: 9, code: ErrorCode::CANCEL },
        Frame::Settings { ack: false, params: vec![(setting::MAX_CONCURRENT_STREAMS, 100), (0x99, 7)] },
        Frame::Settings { ack: true, params: vec![] },
        Frame::PushPromise { stream: 1, end_headers: true, promised: 2, block: vec![0x82] },
        Frame::Ping { ack: true, data: *b"12345678" },
        Frame::GoAway { last_stream: 11, code: ErrorCode::ENHANCE_YOUR_CALM, debug: b"slow down".to_vec() },
        Frame::WindowUpdate { stream: 0, increment: 65_535 },
        Frame::Continuation { stream: 3, end_headers: true, block: vec![0xbe] },
        Frame::Unknown { kind: 0xfa, flags: 0xff, stream: 13, payload: vec![1, 2, 3] },
    ];
    let mut stream = Vec::new();
    for f in &frames {
        frame::encode(f, &mut stream);
    }
    let mut at = 0;
    for f in &frames {
        let (got, used) = frame::decode(&stream[at..], DEFAULT_MAX_FRAME_SIZE).unwrap().unwrap();
        assert_eq!(&got, f);
        at += used;
    }
    assert_eq!(at, stream.len());

    // The wire form, spelled out once: a SETTINGS frame with one parameter,
    // and DATA with END_STREAM.
    let mut out = Vec::new();
    frame::encode(&Frame::Settings { ack: false, params: vec![(setting::INITIAL_WINDOW_SIZE, 65_535)] }, &mut out);
    assert_eq!(out, unhex("000006 04 00 00000000 0004 0000ffff"));
    out.clear();
    frame::encode(&Frame::Data { stream: 1, end_stream: true, data: b"hi".to_vec() }, &mut out);
    assert_eq!(out, unhex("000002 00 01 00000001 6869"));
    assert_eq!(frame::PREFACE, b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
}

#[test]
fn a_partial_frame_waits_and_the_reserved_bit_is_ignored() {
    let full = raw(2, 0x0, 0, 1, b"hi");
    for cut in 0..full.len() {
        assert_eq!(frame::decode(&full[..cut], DEFAULT_MAX_FRAME_SIZE), Ok(None), "cut at {cut}");
    }
    // Two frames back to back: the first one takes only its own bytes.
    let mut two = full.clone();
    two.extend_from_slice(&raw(0, 0x0, 1, 3, b""));
    assert_eq!(frame::decode(&two, DEFAULT_MAX_FRAME_SIZE).unwrap().unwrap().1, full.len());
    // The reserved bit of the stream identifier is dropped on receipt and never sent.
    let reserved = raw(2, 0x0, 0, 0x8000_0001, b"hi");
    assert_eq!(one(&reserved), Ok(Frame::Data { stream: 1, end_stream: false, data: b"hi".to_vec() }));
    let mut out = Vec::new();
    frame::encode(&Frame::WindowUpdate { stream: 0x8000_0001, increment: 0x8000_0001 }, &mut out);
    assert_eq!(out, unhex("000004 08 00 00000001 00000001"));
}

#[test]
fn padding_is_stripped_and_padding_too_long_is_refused() {
    // DATA, PADDED: pad length 3, "ab", three zero octets.
    let padded = raw(6, 0x0, 0x8, 1, &[3, b'a', b'b', 0, 0, 0]);
    assert_eq!(one(&padded), Ok(Frame::Data { stream: 1, end_stream: false, data: b"ab".to_vec() }));
    // Padding as long as the rest is fine; one more is a PROTOCOL_ERROR.
    assert_eq!(one(&raw(3, 0x0, 0x8, 1, &[2, 0, 0])), Ok(Frame::Data { stream: 1, end_stream: false, data: vec![] }));
    assert_eq!(one(&raw(3, 0x0, 0x8, 1, &[3, 0, 0])), conn(ErrorCode::PROTOCOL_ERROR));
    // HEADERS, PADDED and PRIORITY: pad length, priority, block, padding.
    let headers = raw(9, 0x1, 0x8 | 0x20 | 0x4, 3, &[1, 0x80, 0, 0, 1, 255, 0x82, 0x86, 0]);
    assert_eq!(
        one(&headers),
        Ok(Frame::Headers {
            stream: 3,
            end_stream: false,
            end_headers: true,
            priority: Some(Priority { exclusive: true, depends_on: 1, weight: 255 }),
            block: vec![0x82, 0x86],
        })
    );
    // PUSH_PROMISE, PADDED.
    let push = raw(7, 0x5, 0x8, 1, &[1, 0, 0, 0, 2, 0x82, 0]);
    assert_eq!(one(&push), Ok(Frame::PushPromise { stream: 1, end_headers: false, promised: 2, block: vec![0x82] }));
    // PADDED with no pad length octet at all.
    assert_eq!(one(&raw(0, 0x0, 0x8, 1, &[])), conn(ErrorCode::FRAME_SIZE_ERROR));
}

#[test]
fn frames_on_the_wrong_stream_are_protocol_errors() {
    let p = ErrorCode::PROTOCOL_ERROR;
    // Stream frames on stream 0.
    assert_eq!(one(&raw(0, 0x0, 0, 0, &[])), conn(p));
    assert_eq!(one(&raw(0, 0x1, 0, 0, &[])), conn(p));
    assert_eq!(one(&raw(5, 0x2, 0, 0, &[0, 0, 0, 1, 0])), conn(p));
    assert_eq!(one(&raw(4, 0x3, 0, 0, &[0; 4])), conn(p));
    assert_eq!(one(&raw(4, 0x5, 0, 0, &[0, 0, 0, 2])), conn(p));
    assert_eq!(one(&raw(0, 0x9, 0, 0, &[])), conn(p));
    // Connection frames on a stream.
    assert_eq!(one(&raw(0, 0x4, 0, 1, &[])), conn(p));
    assert_eq!(one(&raw(8, 0x6, 0, 1, &[0; 8])), conn(p));
    assert_eq!(one(&raw(8, 0x7, 0, 1, &[0; 8])), conn(p));
    // A stream that depends on itself is a stream error.
    assert_eq!(one(&raw(5, 0x2, 0, 3, &[0, 0, 0, 3, 0])), Err(FrameError::Stream(3, p)));
    assert_eq!(one(&raw(5, 0x1, 0x20, 3, &[0, 0, 0, 3, 0])), Err(FrameError::Stream(3, p)));
    // A promise of stream 0.
    assert_eq!(one(&raw(4, 0x5, 0, 1, &[0, 0, 0, 0])), conn(p));
}

#[test]
fn wrong_sizes_are_frame_size_errors() {
    let f = ErrorCode::FRAME_SIZE_ERROR;
    // Longer than the SETTINGS_MAX_FRAME_SIZE we advertised, before the payload arrives.
    let big = raw(DEFAULT_MAX_FRAME_SIZE as usize + 1, 0x0, 0, 1, &[]);
    assert_eq!(frame::decode(&big, DEFAULT_MAX_FRAME_SIZE), conn(f).map(|_| None));
    let at_limit = raw(DEFAULT_MAX_FRAME_SIZE as usize, 0x0, 0, 1, &vec![0; DEFAULT_MAX_FRAME_SIZE as usize]);
    assert!(one(&at_limit).is_ok());
    assert_eq!(one(&raw(4, 0x2, 0, 1, &[0; 4])), Err(FrameError::Stream(1, f)));
    assert_eq!(one(&raw(5, 0x3, 0, 1, &[0; 5])), conn(f));
    assert_eq!(one(&raw(5, 0x4, 0, 0, &[0; 5])), conn(f));
    assert_eq!(one(&raw(4, 0x4, 0, 0, &[0; 4])), conn(f));
    assert_eq!(one(&raw(6, 0x4, 0x1, 0, &[0, 3, 0, 0, 0, 1])), conn(f));
    assert_eq!(one(&raw(7, 0x6, 0, 0, &[0; 7])), conn(f));
    assert_eq!(one(&raw(7, 0x7, 0, 0, &[0; 7])), conn(f));
    assert_eq!(one(&raw(3, 0x8, 0, 0, &[0; 3])), conn(f));
    assert_eq!(one(&raw(3, 0x5, 0, 1, &[0; 3])), conn(f));
    assert_eq!(one(&raw(4, 0x1, 0x20, 1, &[0; 4])), conn(f));
}

#[test]
fn settings_values_outside_their_limits_are_refused() {
    let s = |id: u16, value: u32| {
        let mut payload = id.to_be_bytes().to_vec();
        payload.extend_from_slice(&value.to_be_bytes());
        one(&raw(6, 0x4, 0, 0, &payload))
    };
    assert!(s(setting::ENABLE_PUSH, 1).is_ok());
    assert_eq!(s(setting::ENABLE_PUSH, 2), conn(ErrorCode::PROTOCOL_ERROR));
    assert!(s(setting::INITIAL_WINDOW_SIZE, 0x7fff_ffff).is_ok());
    assert_eq!(s(setting::INITIAL_WINDOW_SIZE, 0x8000_0000), conn(ErrorCode::FLOW_CONTROL_ERROR));
    assert!(s(setting::MAX_FRAME_SIZE, 16_384).is_ok());
    assert!(s(setting::MAX_FRAME_SIZE, 16_777_215).is_ok());
    assert_eq!(s(setting::MAX_FRAME_SIZE, 16_383), conn(ErrorCode::PROTOCOL_ERROR));
    assert_eq!(s(setting::MAX_FRAME_SIZE, 16_777_216), conn(ErrorCode::PROTOCOL_ERROR));
    // Unknown parameters are kept for the caller to ignore.
    assert_eq!(s(0xabcd, 9), Ok(Frame::Settings { ack: false, params: vec![(0xabcd, 9)] }));
}

#[test]
fn a_zero_window_update_is_an_error_on_its_stream_or_the_connection() {
    assert_eq!(one(&raw(4, 0x8, 0, 0, &[0; 4])), conn(ErrorCode::PROTOCOL_ERROR));
    assert_eq!(one(&raw(4, 0x8, 0, 5, &[0; 4])), Err(FrameError::Stream(5, ErrorCode::PROTOCOL_ERROR)));
    // The reserved bit of the increment is ignored: 0x80000000 is an increment of 0.
    assert_eq!(one(&raw(4, 0x8, 0, 0, &[0x80, 0, 0, 0])), conn(ErrorCode::PROTOCOL_ERROR));
    assert_eq!(one(&raw(4, 0x8, 0, 5, &[0x80, 0, 0, 1])), Ok(Frame::WindowUpdate { stream: 5, increment: 1 }));
}

// ---------------------------------------------------------------------------
// Streams and flow control (RFC 9113 sections 5.1, 5.2 and 6.9).
// ---------------------------------------------------------------------------

use crate::stream::{State, Streams, DEFAULT_WINDOW};

fn stream_err(id: u32, code: ErrorCode) -> Result<(), FrameError> {
    Err(FrameError::Stream(id, code))
}

fn conn_err(code: ErrorCode) -> Result<(), FrameError> {
    Err(FrameError::Connection(code))
}

#[test]
fn a_request_and_its_response_walk_the_stream_states() {
    let mut s = Streams::new(100, DEFAULT_WINDOW);
    assert_eq!(s.state(1), State::Idle);
    // GET: HEADERS with END_STREAM.
    s.recv_headers(1, true).unwrap();
    assert_eq!(s.state(1), State::HalfClosedRemote);
    assert_eq!(s.active(), 1);
    s.send_headers(1, false).unwrap();
    s.send_data(1, 10, true).unwrap();
    assert_eq!(s.state(1), State::Closed);
    assert_eq!(s.active(), 0);

    // POST: HEADERS, DATA, then trailers that end the stream.
    s.recv_headers(3, false).unwrap();
    assert_eq!(s.state(3), State::Open);
    s.recv_data(3, 5, false).unwrap();
    s.recv_headers(3, true).unwrap();
    assert_eq!(s.state(3), State::HalfClosedRemote);

    // The server answers first; the client finishes after.
    s.recv_headers(5, false).unwrap();
    s.send_headers(5, true).unwrap();
    assert_eq!(s.state(5), State::HalfClosedLocal);
    assert_eq!(s.send_capacity(5), 0);
    s.recv_data(5, 1, true).unwrap();
    assert_eq!(s.state(5), State::Closed);
    assert_eq!(s.last_peer(), 5);
}

#[test]
fn stream_identifiers_rise_are_odd_and_are_never_reused() {
    let mut s = Streams::new(100, DEFAULT_WINDOW);
    assert_eq!(s.recv_headers(2, true), conn_err(ErrorCode::PROTOCOL_ERROR));
    s.recv_headers(5, true).unwrap();
    // Opening 5 closed 1 and 3 without their being used.
    assert_eq!(s.state(1), State::Closed);
    assert_eq!(s.state(3), State::Closed);
    assert_eq!(s.recv_headers(3, true), conn_err(ErrorCode::PROTOCOL_ERROR));
    assert_eq!(s.recv_headers(5, true), stream_err(5, ErrorCode::STREAM_CLOSED));
    s.recv_headers(7, true).unwrap();
    s.send_headers(7, true).unwrap();
    assert_eq!(s.recv_headers(7, true), conn_err(ErrorCode::PROTOCOL_ERROR));
}

#[test]
fn frames_on_idle_and_closed_streams_get_the_right_error() {
    let mut s = Streams::new(100, DEFAULT_WINDOW);
    // Idle: DATA, RST_STREAM and WINDOW_UPDATE are connection errors.
    assert_eq!(s.recv_data(1, 1, false), conn_err(ErrorCode::PROTOCOL_ERROR));
    assert_eq!(s.recv_reset(1), conn_err(ErrorCode::PROTOCOL_ERROR));
    assert_eq!(s.recv_window_update(1, 1), conn_err(ErrorCode::PROTOCOL_ERROR));
    // Half-closed (remote): more DATA or HEADERS is STREAM_CLOSED, and closes it.
    s.recv_headers(1, true).unwrap();
    assert_eq!(s.recv_data(1, 1, false), stream_err(1, ErrorCode::STREAM_CLOSED));
    assert_eq!(s.state(1), State::Closed);
    s.recv_headers(3, true).unwrap();
    assert_eq!(s.recv_headers(3, true), stream_err(3, ErrorCode::STREAM_CLOSED));
    // Closed: DATA is STREAM_CLOSED; WINDOW_UPDATE and RST_STREAM are ignored.
    assert_eq!(s.recv_data(1, 1, false), stream_err(1, ErrorCode::STREAM_CLOSED));
    assert_eq!(s.recv_window_update(1, 10), Ok(()));
    assert_eq!(s.recv_reset(1), Ok(()));
    // Trailers must end the stream.
    s.recv_headers(5, false).unwrap();
    assert_eq!(s.recv_headers(5, false), stream_err(5, ErrorCode::PROTOCOL_ERROR));
    assert_eq!(s.state(5), State::Closed);
    // A reset closes an open stream.
    s.recv_headers(7, false).unwrap();
    s.recv_reset(7).unwrap();
    assert_eq!(s.state(7), State::Closed);
    assert_eq!(s.send_headers(7, true), conn_err(ErrorCode::INTERNAL_ERROR));
    assert_eq!(s.active(), 0);
}

#[test]
fn streams_past_the_concurrency_limit_are_refused() {
    let mut s = Streams::new(2, DEFAULT_WINDOW);
    s.recv_headers(1, false).unwrap();
    s.recv_headers(3, true).unwrap();
    assert_eq!(s.recv_headers(5, false), stream_err(5, ErrorCode::REFUSED_STREAM));
    assert_eq!(s.state(5), State::Closed);
    assert_eq!(s.active(), 2);
    s.send_headers(3, true).unwrap();
    s.recv_headers(7, false).unwrap();
    assert_eq!(s.active(), 2);
    let mut none = Streams::new(0, DEFAULT_WINDOW);
    assert_eq!(none.recv_headers(1, true), stream_err(1, ErrorCode::REFUSED_STREAM));
}

#[test]
fn the_client_may_not_send_past_either_receive_window() {
    // Per stream: our SETTINGS_INITIAL_WINDOW_SIZE of 100.
    let mut s = Streams::new(100, 100);
    s.recv_headers(1, false).unwrap();
    s.recv_data(1, 100, false).unwrap();
    assert_eq!(s.recv_data(1, 1, false), stream_err(1, ErrorCode::FLOW_CONTROL_ERROR));
    assert_eq!(s.state(1), State::Closed);

    // The connection: 65,535 across all streams, whatever the stream windows.
    let mut s = Streams::new(100, 1 << 20);
    s.recv_headers(1, false).unwrap();
    s.recv_headers(3, false).unwrap();
    s.recv_data(1, 60_000, false).unwrap();
    s.recv_data(3, 5_535, false).unwrap();
    assert_eq!(s.recv_data(3, 1, false), conn_err(ErrorCode::FLOW_CONTROL_ERROR));
}

#[test]
fn released_bytes_come_back_as_window_updates() {
    let mut s = Streams::new(100, 100);
    s.recv_headers(1, false).unwrap();
    s.recv_data(1, 100, false).unwrap();
    assert_eq!(s.release(1, 0), Ok(vec![]));
    assert_eq!(s.release(1, 101), Err(FrameError::Connection(ErrorCode::INTERNAL_ERROR)));
    assert_eq!(
        s.release(1, 60),
        Ok(vec![Frame::WindowUpdate { stream: 0, increment: 60 }, Frame::WindowUpdate { stream: 1, increment: 60 }])
    );
    s.recv_data(1, 60, false).unwrap();
    assert_eq!(s.recv_data(1, 1, false), stream_err(1, ErrorCode::FLOW_CONTROL_ERROR));
    // The connection still holds the stream's 100 unreleased bytes: give them
    // back with the stream gone, which updates only the connection.
    assert_eq!(s.release(1, 100), Ok(vec![Frame::WindowUpdate { stream: 0, increment: 100 }]));
    // The refused byte was charged to the connection too.
    assert_eq!(s.release(1, 1), Ok(vec![Frame::WindowUpdate { stream: 0, increment: 1 }]));
    assert_eq!(s.release(1, 1), Err(FrameError::Connection(ErrorCode::INTERNAL_ERROR)));

    // After END_STREAM the stream's window needs no update.
    let mut s = Streams::new(100, 100);
    s.recv_headers(1, false).unwrap();
    s.recv_data(1, 40, true).unwrap();
    assert_eq!(s.release(1, 40), Ok(vec![Frame::WindowUpdate { stream: 0, increment: 40 }]));
    // A stream cannot give back more than it took, even if the connection could.
    s.recv_headers(3, false).unwrap();
    s.recv_headers(5, false).unwrap();
    s.recv_data(5, 30, false).unwrap();
    assert_eq!(s.release(3, 10), Err(FrameError::Connection(ErrorCode::INTERNAL_ERROR)));
}

#[test]
fn the_server_sends_within_the_smaller_window_and_updates_grow_it() {
    let mut s = Streams::new(100, DEFAULT_WINDOW);
    s.recv_initial_window(1_000).unwrap();
    s.recv_headers(1, true).unwrap();
    s.recv_headers(3, true).unwrap();
    s.send_headers(1, false).unwrap();
    assert_eq!(s.send_capacity(1), 1_000);
    s.send_data(1, 1_000, false).unwrap();
    assert_eq!(s.send_capacity(1), 0);
    assert_eq!(s.send_data(1, 1, false), conn_err(ErrorCode::INTERNAL_ERROR));
    s.recv_window_update(1, 100_000).unwrap();
    // Now the connection window (65,535 - 1,000) is the smaller one.
    assert_eq!(s.send_capacity(1), 64_535);
    s.send_data(1, 64_535, false).unwrap();
    assert_eq!(s.send_capacity(3), 0);
    s.recv_window_update(0, 10).unwrap();
    assert_eq!(s.send_capacity(3), 10);
    assert_eq!(s.send_capacity(9), 0);
    // A window past 2^31-1 is a flow-control error on its stream or the connection.
    // Stream 3's window is 1,000 and the connection's 10: each may reach
    // exactly 2^31-1 and not one more.
    s.recv_window_update(3, 0x7fff_ffff - 1_000).unwrap();
    assert_eq!(s.recv_window_update(3, 1), stream_err(3, ErrorCode::FLOW_CONTROL_ERROR));
    assert_eq!(s.state(3), State::Closed);
    s.recv_window_update(0, 0x7fff_ffff - 10).unwrap();
    assert_eq!(s.recv_window_update(0, 1), conn_err(ErrorCode::FLOW_CONTROL_ERROR));
}

#[test]
fn a_new_initial_window_moves_every_stream_and_may_go_negative() {
    let mut s = Streams::new(100, DEFAULT_WINDOW);
    s.recv_headers(1, true).unwrap();
    s.send_data(1, 500, false).unwrap();
    // 65,535 - 500 left; shrinking the initial size by 65,435 leaves -400.
    s.recv_initial_window(100).unwrap();
    assert_eq!(s.send_capacity(1), 0);
    s.recv_window_update(1, 400).unwrap();
    assert_eq!(s.send_capacity(1), 0);
    s.recv_window_update(1, 1).unwrap();
    assert_eq!(s.send_capacity(1), 1);
    // A stream opened now starts at the new size.
    s.recv_headers(3, true).unwrap();
    assert_eq!(s.send_capacity(3), 100);
    // Growing one stream past 2^31-1 is a connection error.
    s.recv_window_update(3, 0x7fff_ffff - 100).unwrap();
    assert_eq!(s.recv_initial_window(101), conn_err(ErrorCode::FLOW_CONTROL_ERROR));
}

// ---------------------------------------------------------------------------
// One server connection (RFC 9113 sections 3.4, 5.4, 6 and 8).
// ---------------------------------------------------------------------------

use crate::conn::{Config, Connection, Event};

/// The client's side: its HPACK encoder and decoder.
struct Client {
    enc: Encoder,
    dec: Decoder,
}

impl Client {
    fn new() -> Client {
        Client { enc: Encoder::new(true), dec: Decoder::new(4096, 1 << 20) }
    }

    fn block(&mut self, headers: &[(&str, &str)]) -> Vec<u8> {
        let list: Vec<Header> = headers.iter().map(|(n, v)| Header::new(n.as_bytes(), v.as_bytes())).collect();
        let mut out = Vec::new();
        self.enc.encode(&list, &mut out);
        out
    }
}

fn start(params: Vec<(u16, u32)>) -> Vec<u8> {
    let mut v = frame::PREFACE.to_vec();
    frame::encode(&Frame::Settings { ack: false, params }, &mut v);
    v
}

fn enc(frames: &[Frame]) -> Vec<u8> {
    let mut v = Vec::new();
    for f in frames {
        frame::encode(f, &mut v);
    }
    v
}

fn frames_of(bytes: &[u8]) -> Vec<Frame> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let (f, used) = frame::decode(&bytes[at..], frame::LARGEST_MAX_FRAME_SIZE).unwrap().unwrap();
        out.push(f);
        at += used;
    }
    out
}

fn get(stream: u32) -> Frame {
    let mut c = Client::new();
    let block = c.block(&[(":method", "GET"), (":scheme", "https"), (":path", "/"), (":authority", "a")]);
    Frame::Headers { stream, end_stream: true, end_headers: true, priority: None, block }
}

fn ready(config: Config, params: Vec<(u16, u32)>) -> Connection {
    let mut c = Connection::new(config).unwrap();
    c.take_output();
    assert_eq!(c.recv(&start(params)), vec![]);
    assert_eq!(frames_of(&c.take_output()), vec![Frame::Settings { ack: true, params: vec![] }]);
    c
}

fn goaway(code: ErrorCode, last_stream: u32) -> Frame {
    Frame::GoAway { last_stream, code, debug: vec![] }
}

fn heads(headers: &[(&str, &str)]) -> Vec<Header> {
    headers.iter().map(|(n, v)| Header::new(n.as_bytes(), v.as_bytes())).collect()
}

#[test]
fn a_get_request_gets_its_response_over_one_connection() {
    let mut conn = Connection::new(Config::default()).unwrap();
    assert_eq!(
        frames_of(&conn.take_output()),
        vec![
            Frame::Settings {
                ack: false,
                params: vec![
                    (setting::ENABLE_PUSH, 0),
                    (setting::MAX_CONCURRENT_STREAMS, 100),
                    (setting::INITIAL_WINDOW_SIZE, 1 << 20),
                    (setting::MAX_FRAME_SIZE, 16_384),
                    (setting::MAX_HEADER_LIST_SIZE, 64 << 10),
                ],
            },
            Frame::WindowUpdate { stream: 0, increment: (1 << 20) - 65_535 },
        ]
    );
    // The preface may arrive a few bytes at a time.
    let mut bytes = start(vec![]);
    bytes.extend(enc(&[get(1)]));
    let mut events = Vec::new();
    for piece in bytes.chunks(7) {
        events.extend(conn.recv(piece));
    }
    let request = heads(&[(":method", "GET"), (":scheme", "https"), (":path", "/"), (":authority", "a")]);
    assert_eq!(events, vec![Event::Request { stream: 1, headers: request, end_stream: true }]);
    assert_eq!(frames_of(&conn.take_output()), vec![Frame::Settings { ack: true, params: vec![] }]);

    conn.send_headers(1, &heads(&[(":status", "200")]), false).unwrap();
    assert_eq!(conn.send_data(1, b"hello", true), Ok(5));
    assert_eq!(conn.state(1), State::Closed);
    let out = frames_of(&conn.take_output());
    let Frame::Headers { stream: 1, end_stream: false, end_headers: true, block, .. } = &out[0] else {
        panic!("{out:?}")
    };
    assert_eq!(Client::new().dec.decode(block).unwrap(), heads(&[(":status", "200")]));
    assert_eq!(out[1], Frame::Data { stream: 1, end_stream: true, data: b"hello".to_vec() });
    assert_eq!(out.len(), 2);
}

#[test]
fn a_bad_preface_or_a_first_frame_that_is_not_settings_ends_the_connection() {
    let mut conn = Connection::new(Config::default()).unwrap();
    conn.take_output();
    assert_eq!(conn.recv(b"GET / HTTP/1.1\r\n"), vec![]);
    assert!(conn.is_closed());
    assert_eq!(frames_of(&conn.take_output()), vec![goaway(ErrorCode::PROTOCOL_ERROR, 0)]);
    // Nothing more is read.
    assert_eq!(conn.recv(&start(vec![])), vec![]);
    assert_eq!(conn.take_output(), vec![]);

    let mut conn = Connection::new(Config::default()).unwrap();
    conn.take_output();
    let mut bytes = frame::PREFACE.to_vec();
    bytes.extend(enc(&[Frame::Ping { ack: false, data: [0; 8] }]));
    conn.recv(&bytes);
    assert_eq!(frames_of(&conn.take_output()), vec![goaway(ErrorCode::PROTOCOL_ERROR, 0)]);

    // A config the server could not honour is refused.
    let small = Config { initial_window_size: 65_534, ..Config::default() };
    assert!(Connection::new(small).is_none());
    let big = Config { max_frame_size: 1 << 24, ..Config::default() };
    assert!(Connection::new(big).is_none());
    let exact = Config { initial_window_size: 65_535, ..Config::default() };
    let mut conn = Connection::new(exact).unwrap();
    assert_eq!(frames_of(&conn.take_output()).len(), 1);
}

#[test]
fn a_header_block_spans_continuations_and_nothing_may_interleave() {
    let mut client = Client::new();
    let block = client.block(&[(":method", "POST"), (":path", "/upload"), ("x-long", "abcdefghijklmnop")]);
    let (a, rest) = block.split_at(3);
    let (b, c) = rest.split_at(4);
    let split = |middle: Frame| {
        vec![
            Frame::Headers { stream: 1, end_stream: false, end_headers: false, priority: None, block: a.to_vec() },
            middle,
            Frame::Continuation { stream: 1, end_headers: true, block: c.to_vec() },
        ]
    };
    let mut conn = ready(Config::default(), vec![]);
    let events = conn.recv(&enc(&split(Frame::Continuation { stream: 1, end_headers: false, block: b.to_vec() })));
    let want = heads(&[(":method", "POST"), (":path", "/upload"), ("x-long", "abcdefghijklmnop")]);
    assert_eq!(events, vec![Event::Request { stream: 1, headers: want, end_stream: false }]);

    for middle in [
        Frame::Ping { ack: false, data: [0; 8] },
        Frame::Continuation { stream: 3, end_headers: false, block: b.to_vec() },
    ] {
        let mut conn = ready(Config::default(), vec![]);
        assert_eq!(conn.recv(&enc(&split(middle))), vec![]);
        assert_eq!(frames_of(&conn.take_output()), vec![goaway(ErrorCode::PROTOCOL_ERROR, 0)]);
    }
    // A CONTINUATION with no block open.
    let mut conn = ready(Config::default(), vec![]);
    conn.recv(&enc(&[Frame::Continuation { stream: 1, end_headers: true, block: vec![] }]));
    assert!(conn.is_closed());
    // A block that never ends is cut off before it outgrows its limits.
    let mut conn = ready(Config { max_header_list_size: 100, ..Config::default() }, vec![]);
    let mut frames = vec![Frame::Headers { stream: 1, end_stream: true, end_headers: false, priority: None, block: vec![] }];
    for _ in 0..2 {
        frames.push(Frame::Continuation { stream: 1, end_headers: false, block: vec![0x40; 10_000] });
    }
    conn.recv(&enc(&frames));
    assert_eq!(frames_of(&conn.take_output()), vec![goaway(ErrorCode::ENHANCE_YOUR_CALM, 0)]);
}

#[test]
fn ping_settings_reset_and_goaway_from_the_client_are_answered() {
    let mut conn = ready(Config::default(), vec![]);
    let events = conn.recv(&enc(&[
        Frame::Ping { ack: false, data: *b"pingpong" },
        Frame::Ping { ack: true, data: [0; 8] },
        Frame::Settings { ack: true, params: vec![] },
        Frame::Settings { ack: false, params: vec![(setting::MAX_FRAME_SIZE, 20_000)] },
        get(1),
        Frame::RstStream { stream: 1, code: ErrorCode::CANCEL },
        Frame::Priority { stream: 9, priority: Priority { exclusive: false, depends_on: 0, weight: 1 } },
        Frame::Unknown { kind: 0xee, flags: 0, stream: 0, payload: vec![1] },
        Frame::GoAway { last_stream: 0, code: ErrorCode::NO_ERROR, debug: b"bye".to_vec() },
    ]));
    assert_eq!(events.len(), 3);
    assert_eq!(events[1], Event::Reset { stream: 1, code: ErrorCode::CANCEL });
    assert_eq!(events[2], Event::GoAway { last_stream: 0, code: ErrorCode::NO_ERROR });
    assert_eq!(
        frames_of(&conn.take_output()),
        vec![Frame::Ping { ack: true, data: *b"pingpong" }, Frame::Settings { ack: true, params: vec![] }]
    );
    assert!(!conn.is_closed());
    // A client may not push.
    conn.recv(&enc(&[Frame::PushPromise { stream: 3, end_headers: true, promised: 2, block: vec![] }]));
    assert_eq!(frames_of(&conn.take_output()), vec![goaway(ErrorCode::PROTOCOL_ERROR, 1)]);
}

#[test]
fn a_refused_stream_still_keeps_the_header_tables_in_step() {
    let mut client = Client::new();
    let mut conn = ready(Config { max_concurrent_streams: 1, ..Config::default() }, vec![]);
    let first = client.block(&[(":method", "GET"), (":path", "/1")]);
    let second = client.block(&[(":method", "GET"), (":path", "/2"), ("x-token", "kept-in-the-table")]);
    let third = client.block(&[(":method", "GET"), (":path", "/3"), ("x-token", "kept-in-the-table")]);
    let h = |stream, block: &Vec<u8>| Frame::Headers { stream, end_stream: true, end_headers: true, priority: None, block: block.clone() };
    let events = conn.recv(&enc(&[h(1, &first), h(3, &second)]));
    assert_eq!(events[1], Event::Reset { stream: 3, code: ErrorCode::REFUSED_STREAM });
    assert_eq!(frames_of(&conn.take_output()), vec![Frame::RstStream { stream: 3, code: ErrorCode::REFUSED_STREAM }]);
    conn.send_headers(1, &heads(&[(":status", "204")]), true).unwrap();
    // The third block refers to the field the refused one added to the table.
    let events = conn.recv(&enc(&[h(5, &third)]));
    let want = heads(&[(":method", "GET"), (":path", "/3"), ("x-token", "kept-in-the-table")]);
    assert_eq!(events, vec![Event::Request { stream: 5, headers: want, end_stream: true }]);
}

#[test]
fn a_broken_header_block_ends_the_connection_with_compression_error() {
    let mut conn = ready(Config::default(), vec![]);
    conn.recv(&enc(&[get(1)]));
    // Index 70 is past the static table and the empty dynamic one.
    let bad = Frame::Headers { stream: 3, end_stream: true, end_headers: true, priority: None, block: vec![0x80 | 70] };
    assert_eq!(conn.recv(&enc(&[bad, get(5)])), vec![]);
    assert!(conn.is_closed());
    assert_eq!(frames_of(&conn.take_output()), vec![goaway(ErrorCode::COMPRESSION_ERROR, 1)]);
    // A HEADERS frame that depends on itself is a stream error, but its block
    // is never read, so the whole connection ends.
    let mut conn = ready(Config::default(), vec![]);
    conn.recv(&raw(5, 0x1, 0x20 | 0x4 | 0x1, 3, &[0, 0, 0, 3, 0]));
    assert_eq!(frames_of(&conn.take_output()), vec![goaway(ErrorCode::PROTOCOL_ERROR, 0)]);
    // Other stream errors cost only their stream.
    let mut conn = ready(Config::default(), vec![]);
    let events = conn.recv(&[raw(4, 0x2, 0, 3, &[0; 4]), enc(&[get(5)])].concat());
    assert_eq!(events[0], Event::Reset { stream: 3, code: ErrorCode::FRAME_SIZE_ERROR });
    assert!(matches!(events[1], Event::Request { stream: 5, .. }));
    // A WINDOW_UPDATE of 0 resets its open stream, which stops counting.
    let mut conn = ready(Config { max_concurrent_streams: 1, ..Config::default() }, vec![]);
    let block = Client::new().block(&[(":method", "POST"), (":path", "/")]);
    conn.recv(&enc(&[Frame::Headers { stream: 1, end_stream: false, end_headers: true, priority: None, block }]));
    let events = conn.recv(&raw(4, 0x8, 0, 1, &[0; 4]));
    assert_eq!(events, vec![Event::Reset { stream: 1, code: ErrorCode::PROTOCOL_ERROR }]);
    assert_eq!(conn.state(1), State::Closed);
    assert!(matches!(conn.recv(&enc(&[get(3)]))[..], [Event::Request { stream: 3, .. }]));
}

#[test]
fn request_bodies_are_flow_controlled_and_padding_is_given_back() {
    let mut conn = ready(Config::default(), vec![]);
    let mut client = Client::new();
    let block = client.block(&[(":method", "POST"), (":path", "/")]);
    conn.recv(&enc(&[Frame::Headers { stream: 1, end_stream: false, end_headers: true, priority: None, block }]));
    // DATA, PADDED: pad length 5, "0123456789", five zeros: 16 flow-controlled octets.
    let mut payload = vec![5];
    payload.extend_from_slice(b"0123456789");
    payload.extend_from_slice(&[0; 5]);
    let events = conn.recv(&raw(16, 0x0, 0x8, 1, &payload));
    assert_eq!(events, vec![Event::Data { stream: 1, data: b"0123456789".to_vec(), end_stream: false }]);
    assert_eq!(
        frames_of(&conn.take_output()),
        vec![Frame::WindowUpdate { stream: 0, increment: 6 }, Frame::WindowUpdate { stream: 1, increment: 6 }]
    );
    conn.release(1, 10).unwrap();
    assert_eq!(
        frames_of(&conn.take_output()),
        vec![Frame::WindowUpdate { stream: 0, increment: 10 }, Frame::WindowUpdate { stream: 1, increment: 10 }]
    );
    assert_eq!(conn.release(1, 1), Err(FrameError::Connection(ErrorCode::INTERNAL_ERROR)));

    // DATA after END_STREAM: the stream is reset, the connection window handed back.
    let events = conn.recv(&enc(&[
        Frame::Data { stream: 1, end_stream: true, data: vec![] },
        Frame::Data { stream: 1, end_stream: false, data: b"late".to_vec() },
    ]));
    assert_eq!(events[0], Event::Data { stream: 1, data: vec![], end_stream: true });
    assert_eq!(events[1], Event::Reset { stream: 1, code: ErrorCode::STREAM_CLOSED });
    assert_eq!(
        frames_of(&conn.take_output()),
        vec![Frame::WindowUpdate { stream: 0, increment: 4 }, Frame::RstStream { stream: 1, code: ErrorCode::STREAM_CLOSED }]
    );
    // The server opened the connection window to match its 1 MiB stream window.
    let mut conn = ready(Config::default(), vec![]);
    let block = Client::new().block(&[(":method", "POST"), (":path", "/")]);
    conn.recv(&enc(&[Frame::Headers { stream: 1, end_stream: false, end_headers: true, priority: None, block }]));
    for _ in 0..5 {
        conn.recv(&enc(&[Frame::Data { stream: 1, end_stream: false, data: vec![0; 16_384] }]));
    }
    assert!(!conn.is_closed());
    assert_eq!(conn.take_output(), vec![]);
    // Past the windows (both 65,535 here, the connection checked first):
    // FLOW_CONTROL_ERROR ends the connection.
    let mut conn = ready(Config { initial_window_size: 65_535, ..Config::default() }, vec![]);
    let block = Client::new().block(&[(":method", "POST"), (":path", "/")]);
    conn.recv(&enc(&[Frame::Headers { stream: 1, end_stream: false, end_headers: true, priority: None, block }]));
    let full = vec![0; 16_384];
    for _ in 0..3 {
        conn.recv(&enc(&[Frame::Data { stream: 1, end_stream: false, data: full.clone() }]));
    }
    conn.recv(&enc(&[Frame::Data { stream: 1, end_stream: false, data: vec![0; 16_383] }]));
    assert_eq!(conn.take_output(), vec![]);
    assert_eq!(conn.recv(&enc(&[Frame::Data { stream: 1, end_stream: false, data: vec![0] }])), vec![]);
    assert_eq!(frames_of(&conn.take_output()), vec![goaway(ErrorCode::FLOW_CONTROL_ERROR, 1)]);
}

#[test]
fn responses_fit_the_clients_frame_size_and_windows() {
    let mut conn = ready(Config::default(), vec![(setting::INITIAL_WINDOW_SIZE, 10)]);
    conn.recv(&enc(&[get(1)]));
    conn.send_headers(1, &heads(&[(":status", "200")]), false).unwrap();
    conn.take_output();
    // Only 10 octets fit the stream window; END_STREAM waits for the rest.
    assert_eq!(conn.send_data(1, b"0123456789abcdef", true), Ok(10));
    assert_eq!(frames_of(&conn.take_output()), vec![Frame::Data { stream: 1, end_stream: false, data: b"0123456789".to_vec() }]);
    assert_eq!(conn.send_data(1, b"abcdef", true), Ok(0));
    assert_eq!(conn.take_output(), vec![]);
    conn.recv(&enc(&[Frame::WindowUpdate { stream: 1, increment: 100_000 }]));
    // Now the connection window (65,535 - 10) limits; frames stay within 16,384.
    let body = vec![7u8; 70_000];
    assert_eq!(conn.send_data(1, &body, true), Ok(65_525));
    let sizes: Vec<usize> = frames_of(&conn.take_output())
        .iter()
        .map(|f| match f {
            Frame::Data { data, end_stream: false, .. } => data.len(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(sizes, vec![16_384, 16_384, 16_384, 16_373]);
    assert_eq!(conn.send_data(9, b"x", false), Err(FrameError::Connection(ErrorCode::INTERNAL_ERROR)));

    // A client that takes bigger frames gets them.
    let mut conn = ready(Config::default(), vec![(setting::MAX_FRAME_SIZE, 20_000)]);
    conn.recv(&enc(&[get(1)]));
    assert_eq!(conn.send_data(1, &[1; 30_000], true), Ok(30_000));
    let sizes: Vec<usize> = frames_of(&conn.take_output())
        .iter()
        .map(|f| match f {
            Frame::Data { data, .. } => data.len(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(sizes, vec![20_000, 10_000]);

    // A head bigger than one frame continues in CONTINUATION frames.
    let mut conn = ready(Config::default(), vec![]);
    conn.recv(&enc(&[get(1)]));
    let long = "x".repeat(40_000);
    let head = heads(&[(":status", "200"), ("x-long", &long)]);
    conn.send_headers(1, &head, true).unwrap();
    let out = frames_of(&conn.take_output());
    let mut block = Vec::new();
    for (i, f) in out.iter().enumerate() {
        let last = i + 1 == out.len();
        match (i, f) {
            (0, Frame::Headers { stream: 1, end_stream: true, end_headers, block: b, .. }) => {
                assert_eq!(*end_headers, last);
                assert_eq!(b.len(), 16_384);
                block.extend_from_slice(b);
            }
            (_, Frame::Continuation { stream: 1, end_headers, block: b }) if i > 0 => {
                assert_eq!(*end_headers, last);
                assert!(b.len() <= 16_384);
                block.extend_from_slice(b);
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(out.len() >= 3);
    assert_eq!(Client::new().dec.decode(&block).unwrap(), head);
    assert_eq!(conn.state(1), State::Closed);
    conn.go_away();
    assert_eq!(frames_of(&conn.take_output()), vec![goaway(ErrorCode::NO_ERROR, 1)]);
}

/// A client may allow any table size. The server keeps to the default one, so that what it holds for a connection
/// does not grow with the client's setting; a decoder that allows no more than the default reads what it sends.
#[test]
fn a_large_table_setting_does_not_make_the_server_keep_a_large_table() {
    let mut conn = Connection::new(Config::default()).unwrap();
    let mut client = frame::PREFACE.to_vec();
    frame::encode(&Frame::Settings { ack: false, params: vec![(setting::HEADER_TABLE_SIZE, u32::MAX)] }, &mut client);
    let block = vec![0x82, 0x86, 0x84];
    frame::encode(&Frame::Headers { stream: 1, end_stream: true, end_headers: true, priority: None, block }, &mut client);
    conn.recv(&client);
    conn.take_output();
    let fields: Vec<Header> = (0..200).map(|i| Header::new(format!("x-{i}").as_bytes(), &[b'v'; 100])).collect();
    conn.send_headers(1, &fields, true).unwrap();
    let mut block = Vec::new();
    for f in frames_of(&conn.take_output()) {
        if let Frame::Headers { block: part, .. } | Frame::Continuation { block: part, .. } = f {
            block.extend(part);
        }
    }
    let mut decoder = Decoder::new(4096, 1 << 20);
    assert_eq!(decoder.decode(&block).as_deref(), Ok(&fields[..]));
}

// ---------------------------------------------------------------------------
// GOAWAY (RFC 9113 section 6.8).
// ---------------------------------------------------------------------------

fn data(stream: u32, len: usize) -> Frame {
    Frame::Data { stream, end_stream: false, data: vec![7; len] }
}

fn update(stream: u32, increment: u32) -> Frame {
    Frame::WindowUpdate { stream, increment }
}

fn head(stream: u32, end_stream: bool, block: Vec<u8>) -> Frame {
    Frame::Headers { stream, end_stream, end_headers: true, priority: None, block }
}

const POST: [(&str, &str); 4] = [(":method", "POST"), (":scheme", "https"), (":path", "/"), (":authority", "a")];

#[test]
fn after_go_away_frames_on_new_streams_are_dropped_and_open_streams_go_on() {
    let mut conn = ready(Config::default(), vec![]);
    let mut client = Client::new();
    conn.recv(&enc(&[head(1, false, client.block(&POST))]));
    conn.go_away();
    assert_eq!(frames_of(&conn.take_output()), vec![goaway(ErrorCode::NO_ERROR, 1)]);
    // What a client sent before it saw the GOAWAY: a request whose block is in two frames, its body, and frames
    // that would end the connection on a stream that was never opened.
    let late = [(":method", "GET"), (":scheme", "https"), (":path", "/late"), (":authority", "a"), ("x-late", "kept in the table")];
    let block = client.block(&late);
    let (first, rest) = block.split_at(3);
    let events = conn.recv(&enc(&[
        Frame::Headers { stream: 3, end_stream: false, end_headers: false, priority: None, block: first.to_vec() },
        Frame::Continuation { stream: 3, end_headers: true, block: rest.to_vec() },
        data(3, 5),
        update(3, 10),
        Frame::Priority { stream: 3, priority: Priority { exclusive: false, depends_on: 0, weight: 1 } },
        Frame::RstStream { stream: 3, code: ErrorCode::CANCEL },
        Frame::RstStream { stream: 5, code: ErrorCode::CANCEL },
        update(7, 1),
    ]));
    assert_eq!(events, vec![]);
    assert_eq!(frames_of(&conn.take_output()), vec![update(0, 5)]);
    assert!(!conn.is_closed());
    assert_eq!(conn.state(3), State::Idle);
    // Frames that cannot be parsed are dropped like the others: a WINDOW_UPDATE of nothing, a PRIORITY that is an
    // octet short, and one that depends on its own stream.
    let mut bad = raw(4, 0x8, 0, 7, &[0, 0, 0, 0]);
    bad.extend(raw(4, 0x2, 0, 3, &[0, 0, 0, 0]));
    bad.extend(raw(5, 0x2, 0, 3, &[0, 0, 0, 3, 1]));
    assert_eq!(conn.recv(&bad), vec![]);
    assert_eq!(conn.take_output(), vec![]);
    assert!(!conn.is_closed());
    // The stream that was open goes on. Its trailers are one octet, an index: the entry that the dropped block
    // put in the table.
    let trailers = client.block(&[("x-late", "kept in the table")]);
    assert_eq!(trailers.len(), 1);
    let events = conn.recv(&enc(&[Frame::Data { stream: 1, end_stream: false, data: b"body".to_vec() }, head(1, true, trailers)]));
    assert_eq!(
        events,
        vec![
            Event::Data { stream: 1, data: b"body".to_vec(), end_stream: false },
            Event::Trailers { stream: 1, headers: heads(&[("x-late", "kept in the table")]) },
        ]
    );
    conn.send_headers(1, &heads(&[(":status", "200")]), false).unwrap();
    assert_eq!(conn.send_data(1, b"done", true), Ok(4));
    assert_eq!(conn.state(1), State::Closed);
    assert_eq!(frames_of(&conn.take_output())[1], Frame::Data { stream: 1, end_stream: true, data: b"done".to_vec() });
    // A second GOAWAY names no higher stream, and neither does the one of an error: a stream with an even
    // number is still one.
    conn.go_away();
    assert_eq!(frames_of(&conn.take_output()), vec![goaway(ErrorCode::NO_ERROR, 1)]);
    conn.recv(&enc(&[head(4, true, client.block(&POST))]));
    assert_eq!(frames_of(&conn.take_output()), vec![goaway(ErrorCode::PROTOCOL_ERROR, 1)]);
    assert!(conn.is_closed());
}

#[test]
fn dropped_data_is_counted_against_the_connections_window_and_given_back() {
    let mut conn = ready(Config { initial_window_size: 65_535, ..Config::default() }, vec![]);
    let mut client = Client::new();
    conn.recv(&enc(&[head(1, false, client.block(&POST))]));
    conn.go_away();
    conn.take_output();
    assert_eq!(conn.recv(&enc(&[head(3, false, client.block(&POST))])), vec![]);
    // More than a window of it: each frame is given back, so none is too much. An empty one asks for nothing.
    for _ in 0..5 {
        assert_eq!(conn.recv(&enc(&[data(3, 16_384)])), vec![]);
        assert_eq!(frames_of(&conn.take_output()), vec![update(0, 16_384)]);
    }
    assert_eq!(conn.recv(&enc(&[data(3, 0)])), vec![]);
    assert_eq!(conn.take_output(), vec![]);
    // It is counted: the open stream holds all of the window but 100 octets, so 100 dropped ones fit and 101 do not.
    for len in [16_384, 16_384, 16_384, 16_283] {
        assert_eq!(conn.recv(&enc(&[data(1, len)])), vec![Event::Data { stream: 1, data: vec![7; len], end_stream: false }]);
    }
    assert_eq!(conn.take_output(), vec![]);
    conn.recv(&enc(&[data(3, 100)]));
    assert_eq!(frames_of(&conn.take_output()), vec![update(0, 100)]);
    conn.recv(&enc(&[data(3, 101)]));
    assert_eq!(frames_of(&conn.take_output()), vec![goaway(ErrorCode::FLOW_CONTROL_ERROR, 1)]);
    assert!(conn.is_closed());
}

// ---------------------------------------------------------------------------
// What a connection without a tunnel writes, the setting of RFC 8441 and
// tunnels (RFC 9113 section 8.5).
// ---------------------------------------------------------------------------

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// One conversation with a server of `config`, on which no stream is marked
/// as a tunnel: the events, and every byte that the server wrote. It has a
/// request with a body, padding and trailers, a reset, the releases, two
/// answers, a GOAWAY and a connection error.
fn conversation(config: Config) -> (Vec<Event>, Vec<u8>) {
    let mut conn = Connection::new(config).unwrap();
    let mut client = Client::new();
    let h = |stream, end_stream, block| Frame::Headers { stream, end_stream, end_headers: true, priority: None, block };
    let get = client.block(&[(":method", "GET"), (":scheme", "https"), (":path", "/"), (":authority", "a")]);
    let post = client.block(&[(":method", "POST"), (":scheme", "https"), (":path", "/up"), (":authority", "a"), ("x-kept", "in the table")]);
    let trailers = client.block(&[("x-kept", "in the table")]);
    let again = client.block(&[(":method", "GET"), (":scheme", "https"), (":path", "/"), (":authority", "a")]);
    // DATA, PADDED: pad length 5, ten octets, five zeros.
    let mut padded = vec![5];
    padded.extend_from_slice(b"0123456789");
    padded.extend_from_slice(&[0; 5]);
    let mut bytes = start(vec![(setting::INITIAL_WINDOW_SIZE, 70_000), (0x8, 1)]);
    bytes.extend(enc(&[h(1, true, get), h(3, false, post)]));
    bytes.extend(raw(16, 0x0, 0x8, 3, &padded));
    bytes.extend(enc(&[
        Frame::Ping { ack: false, data: *b"pingpong" },
        Frame::Data { stream: 3, end_stream: false, data: b"tail".to_vec() },
        h(3, true, trailers),
        h(5, true, again),
        Frame::RstStream { stream: 5, code: ErrorCode::CANCEL },
        Frame::WindowUpdate { stream: 0, increment: 1000 },
    ]));
    let mut out = conn.take_output();
    let mut events = conn.recv(&bytes);
    conn.release(3, 14).unwrap();
    conn.send_headers(1, &heads(&[(":status", "200"), ("content-type", "text/plain")]), false).unwrap();
    assert_eq!(conn.send_data(1, b"hello", true), Ok(5));
    conn.send_headers(3, &heads(&[(":status", "204")]), true).unwrap();
    conn.go_away();
    out.extend(conn.take_output());
    // A client may not push: the connection ends.
    events.extend(conn.recv(&enc(&[Frame::PushPromise { stream: 1, end_headers: true, promised: 2, block: vec![] }])));
    out.extend(conn.take_output());
    assert!(conn.is_closed());
    (events, out)
}

/// What `conversation` wrote before the setting, tunnels and the rule for
/// GOAWAY existed: taken from a run of the code as it was then.
const WRITTEN_BEFORE: &str = "00001e040000000000000200000000000300000064000400100000000500004000000600010000000004080000000000000f0001000000040100000000000004080000000000000000060000040800000000030000000600000806010000000070696e67706f6e670000040800000000000000000e00000a010400000001885f87497ca58ae819aa00000500010000000168656c6c6f0000010105000000038900000807000000000000000005000000000000080700000000000000000500000001";

fn conversation_events() -> Vec<Event> {
    let get = heads(&[(":method", "GET"), (":scheme", "https"), (":path", "/"), (":authority", "a")]);
    let post = heads(&[(":method", "POST"), (":scheme", "https"), (":path", "/up"), (":authority", "a"), ("x-kept", "in the table")]);
    vec![
        Event::Request { stream: 1, headers: get.clone(), end_stream: true },
        Event::Request { stream: 3, headers: post, end_stream: false },
        Event::Data { stream: 3, data: b"0123456789".to_vec(), end_stream: false },
        Event::Data { stream: 3, data: b"tail".to_vec(), end_stream: false },
        Event::Trailers { stream: 3, headers: heads(&[("x-kept", "in the table")]) },
        Event::Request { stream: 5, headers: get, end_stream: true },
        Event::Reset { stream: 5, code: ErrorCode::CANCEL },
    ]
}

#[test]
fn a_connection_that_marks_no_tunnel_writes_the_bytes_it_always_wrote() {
    let (events, out) = conversation(Config::default());
    assert_eq!(events, conversation_events());
    assert_eq!(hex(&out), WRITTEN_BEFORE);
    // The setting adds its six octets to the SETTINGS frame, and changes nothing else.
    let (events, out) = conversation(Config { enable_connect_protocol: true, ..Config::default() });
    assert_eq!(events, conversation_events());
    let before = unhex(WRITTEN_BEFORE);
    let mut with_setting = unhex("000024 04 00 00000000");
    with_setting.extend_from_slice(&before[frame::HEADER_LEN..frame::HEADER_LEN + 30]);
    with_setting.extend_from_slice(&unhex("0008 00000001"));
    with_setting.extend_from_slice(&before[frame::HEADER_LEN + 30..]);
    assert_eq!(hex(&out), hex(&with_setting));
}

/// The CONNECT of RFC 8441 section 5.1 on `stream`, which stays open.
fn connect(client: &mut Client, stream: u32) -> Frame {
    let block = client.block(&CONNECT);
    Frame::Headers { stream, end_stream: false, end_headers: true, priority: None, block }
}

const CONNECT: [(&str, &str); 5] =
    [(":method", "CONNECT"), (":protocol", "websocket"), (":scheme", "https"), (":path", "/chat"), (":authority", "server.example.com")];

/// Opens `stream` with a CONNECT, answers it 200 and marks it as a tunnel.
fn open_tunnel(conn: &mut Connection, client: &mut Client, stream: u32) {
    let events = conn.recv(&enc(&[connect(client, stream)]));
    assert_eq!(events, vec![Event::Request { stream, headers: heads(&CONNECT), end_stream: false }]);
    conn.send_headers(stream, &heads(&[(":status", "200")]), false).unwrap();
    assert!(conn.tunnel(stream));
    conn.take_output();
}

#[test]
fn the_connect_protocol_setting_is_sent_once_and_only_when_asked_for() {
    // Without it: the SETTINGS frame and the WINDOW_UPDATE, octet for octet as before the setting existed.
    let mut conn = Connection::new(Config::default()).unwrap();
    let opening = "00001e 04 00 00000000  0002 00000000  0003 00000064  0004 00100000  0005 00004000  0006 00010000
                   000004 08 00 00000000  000f0001";
    assert_eq!(hex(&conn.take_output()), hex(&unhex(opening)));
    // With it: one more parameter, 0x8 with the value 1.
    let mut conn = Connection::new(Config { enable_connect_protocol: true, ..Config::default() }).unwrap();
    assert_eq!(
        frames_of(&conn.take_output()),
        vec![
            Frame::Settings { ack: false, params: vec![(0x2, 0), (0x3, 100), (0x4, 1 << 20), (0x5, 16_384), (0x6, 64 << 10), (0x8, 1)] },
            update(0, (1 << 20) - 65_535),
        ]
    );
    // What the client says for it means nothing to a server, and no later SETTINGS frame takes the 1 back: only
    // acknowledgments follow. The request comes with its `:protocol`, unjudged.
    let mut client = Client::new();
    let mut bytes = start(vec![(0x8, 1)]);
    bytes.extend(enc(&[
        Frame::Settings { ack: false, params: vec![(0x8, 0)] },
        Frame::Settings { ack: false, params: vec![(0x8, 7), (0x8, 1)] },
        connect(&mut client, 1),
        Frame::Settings { ack: true, params: vec![] },
    ]));
    let events = conn.recv(&bytes);
    assert_eq!(events, vec![Event::Request { stream: 1, headers: heads(&CONNECT), end_stream: false }]);
    assert_eq!(frames_of(&conn.take_output()), vec![Frame::Settings { ack: true, params: vec![] }; 3]);
    assert!(!conn.is_closed());
}

#[test]
fn only_a_stream_that_is_open_in_both_directions_becomes_a_tunnel() {
    let mut conn = ready(Config::default(), vec![]);
    let mut client = Client::new();
    // Never opened, and the connection itself.
    assert!(!conn.tunnel(1));
    assert!(!conn.tunnel(0));
    // Ended by the client.
    conn.recv(&enc(&[head(1, true, client.block(&CONNECT))]));
    assert_eq!(conn.state(1), State::HalfClosedRemote);
    assert!(!conn.tunnel(1));
    // Ended by the server.
    conn.recv(&enc(&[connect(&mut client, 3)]));
    conn.send_headers(3, &heads(&[(":status", "403")]), true).unwrap();
    assert_eq!(conn.state(3), State::HalfClosedLocal);
    assert!(!conn.tunnel(3));
    // Closed.
    conn.recv(&enc(&[connect(&mut client, 5), Frame::RstStream { stream: 5, code: ErrorCode::CANCEL }]));
    assert_eq!(conn.state(5), State::Closed);
    assert!(!conn.tunnel(5));
    conn.take_output();
    // Nothing changed for them: the one the client may still send on gets both windows back for its bytes, and
    // its trailers are trailers.
    assert_eq!(conn.recv(&enc(&[data(3, 10)])).len(), 1);
    assert_eq!(conn.take_output(), vec![]);
    conn.release(3, 10).unwrap();
    assert_eq!(frames_of(&conn.take_output()), vec![update(0, 10), update(3, 10)]);
    let events = conn.recv(&enc(&[head(3, true, client.block(&[("x-end", "1")]))]));
    assert_eq!(events, vec![Event::Trailers { stream: 3, headers: heads(&[("x-end", "1")]) }]);
    // An open one becomes a tunnel, and a second call changes nothing.
    conn.recv(&enc(&[connect(&mut client, 7)]));
    assert!(conn.tunnel(7));
    assert!(conn.tunnel(7));
    assert_eq!(conn.take_output(), vec![]);
}

#[test]
fn headers_on_a_tunnel_are_a_stream_error() {
    let mut conn = ready(Config::default(), vec![]);
    let mut client = Client::new();
    open_tunnel(&mut conn, &mut client, 1);
    let trailers = client.block(&[("x-new", "in the table")]);
    let events = conn.recv(&enc(&[data(1, 3), head(1, true, trailers)]));
    assert_eq!(
        events,
        vec![
            Event::Data { stream: 1, data: vec![7; 3], end_stream: false },
            Event::Reset { stream: 1, code: ErrorCode::PROTOCOL_ERROR },
        ]
    );
    assert_eq!(
        frames_of(&conn.take_output()),
        vec![update(0, 3), Frame::RstStream { stream: 1, code: ErrorCode::PROTOCOL_ERROR }]
    );
    assert_eq!(conn.state(1), State::Closed);
    assert!(!conn.is_closed());
    // The block was decoded, as every block is: the next request uses its entry.
    let next = [(":method", "GET"), (":scheme", "https"), (":path", "/"), (":authority", "a"), ("x-new", "in the table")];
    let events = conn.recv(&enc(&[head(3, true, client.block(&next))]));
    assert_eq!(events, vec![Event::Request { stream: 3, headers: heads(&next), end_stream: true }]);
    // Also when the server has ended its side of the tunnel.
    open_tunnel(&mut conn, &mut client, 5);
    assert_eq!(conn.send_data(5, b"", true), Ok(0));
    assert_eq!(conn.state(5), State::HalfClosedLocal);
    let events = conn.recv(&enc(&[head(5, true, client.block(&[("x-new", "in the table")]))]));
    assert_eq!(events, vec![Event::Reset { stream: 5, code: ErrorCode::PROTOCOL_ERROR }]);
    // A stream that is not marked takes the same frame as its trailers.
    conn.recv(&enc(&[connect(&mut client, 7)]));
    conn.send_headers(7, &heads(&[(":status", "200")]), false).unwrap();
    let events = conn.recv(&enc(&[head(7, true, client.block(&[("x-new", "in the table")]))]));
    assert_eq!(events, vec![Event::Trailers { stream: 7, headers: heads(&[("x-new", "in the table")]) }]);
    assert!(!conn.is_closed());
}

#[test]
fn a_tunnels_bytes_are_in_its_own_window_and_the_connection_has_its_share_at_once() {
    let mut conn = ready(Config { initial_window_size: 65_535, ..Config::default() }, vec![]);
    let mut client = Client::new();
    open_tunnel(&mut conn, &mut client, 1);
    // As bytes arrive: the connection's share, and nothing for the stream.
    assert_eq!(conn.recv(&enc(&[data(1, 100)])), vec![Event::Data { stream: 1, data: vec![7; 100], end_stream: false }]);
    assert_eq!(frames_of(&conn.take_output()), vec![update(0, 100)]);
    // As they are used: the stream's share alone, and never more than the stream holds.
    conn.release(1, 60).unwrap();
    assert_eq!(frames_of(&conn.take_output()), vec![update(1, 60)]);
    assert_eq!(conn.release(1, 41), Err(FrameError::Connection(ErrorCode::INTERNAL_ERROR)));
    assert_eq!(conn.take_output(), vec![]);
    conn.release(1, 40).unwrap();
    assert_eq!(frames_of(&conn.take_output()), vec![update(1, 40)]);
    // Padding (pad length 5, ten octets, five zeros) is not handed on: the stream has its share of it at once.
    let mut padded = vec![5];
    padded.extend_from_slice(b"0123456789");
    padded.extend_from_slice(&[0; 5]);
    conn.recv(&raw(16, 0x0, 0x8, 1, &padded));
    assert_eq!(frames_of(&conn.take_output()), vec![update(0, 16), update(1, 6)]);
    conn.release(1, 10).unwrap();
    assert_eq!(frames_of(&conn.take_output()), vec![update(1, 10)]);
    // Bytes that came before the stream was marked: the connection gets them back when it is.
    assert_eq!(conn.recv(&enc(&[connect(&mut client, 3), data(3, 50)])).len(), 2);
    assert_eq!(conn.take_output(), vec![]);
    assert!(conn.tunnel(3));
    assert_eq!(frames_of(&conn.take_output()), vec![update(0, 50)]);
    conn.release(3, 50).unwrap();
    assert_eq!(frames_of(&conn.take_output()), vec![update(3, 50)]);
    // Once the client has ended the tunnel its window needs no update, as for any stream.
    conn.recv(&enc(&[Frame::Data { stream: 1, end_stream: true, data: b"last".to_vec() }]));
    assert_eq!(frames_of(&conn.take_output()), vec![update(0, 4)]);
    conn.release(1, 4).unwrap();
    assert_eq!(conn.take_output(), vec![]);
    // A padded frame that ends a tunnel which the server had ended: the stream is gone, and no frame is owed
    // but the connection's share. What the application holds of it, the ten octets, is still counted.
    open_tunnel(&mut conn, &mut client, 5);
    assert_eq!(conn.send_data(5, b"", true), Ok(0));
    conn.take_output();
    let events = conn.recv(&raw(16, 0x0, 0x8 | 0x1, 5, &padded));
    assert_eq!(events, vec![Event::Data { stream: 5, data: b"0123456789".to_vec(), end_stream: true }]);
    assert_eq!(frames_of(&conn.take_output()), vec![update(0, 16)]);
    assert_eq!(conn.state(5), State::Closed);
    assert_eq!(conn.release(5, 11), Err(FrameError::Connection(ErrorCode::INTERNAL_ERROR)));
    conn.release(5, 10).unwrap();
    assert_eq!(conn.take_output(), vec![]);
    assert!(!conn.is_closed());
}

#[test]
fn marking_a_tunnel_gives_the_connection_back_what_the_stream_held_once_and_no_more() {
    let mut conn = ready(Config::default(), vec![]);
    let mut client = Client::new();
    // A stream that will be a tunnel holds 50 octets, a request 20.
    conn.recv(&enc(&[connect(&mut client, 1), data(1, 50), head(3, false, client.block(&POST)), data(3, 20)]));
    assert_eq!(conn.take_output(), vec![]);
    assert!(conn.tunnel(1));
    assert_eq!(frames_of(&conn.take_output()), vec![update(0, 50)]);
    // A second call gives back nothing, neither of what the request holds nor of what a stream that is gone held.
    conn.recv(&enc(&[head(5, false, client.block(&POST)), data(5, 30), Frame::RstStream { stream: 5, code: ErrorCode::CANCEL }]));
    assert!(conn.tunnel(1));
    assert_eq!(conn.take_output(), vec![]);
    // The connection holds 100 octets: 20 of the request, 30 of the stream that is gone, 50 of the next tunnel. A
    // caller that has released 60 of them for the connection gets back only what is left beside the request's 20.
    conn.recv(&enc(&[connect(&mut client, 7), data(7, 50)]));
    conn.release(0, 60).unwrap();
    assert_eq!(frames_of(&conn.take_output()), vec![update(0, 60)]);
    assert!(conn.tunnel(7));
    assert_eq!(frames_of(&conn.take_output()), vec![update(0, 20)]);
    // So the request's bytes can still be released.
    conn.release(3, 20).unwrap();
    assert_eq!(frames_of(&conn.take_output()), vec![update(0, 20), update(3, 20)]);
    assert!(!conn.is_closed());
}

#[test]
fn a_tunnel_that_ended_keeps_its_place_until_its_bytes_are_released() {
    let mut conn = ready(Config { max_concurrent_streams: 2, initial_window_size: 65_535, ..Config::default() }, vec![]);
    let mut client = Client::new();
    // A request that holds 100 octets of the connection's window, and a tunnel.
    conn.recv(&enc(&[head(1, false, client.block(&POST)), data(1, 100)]));
    open_tunnel(&mut conn, &mut client, 3);
    // The client sends on the tunnel and resets it in one read: the caller sees the bytes when the stream is gone.
    let events = conn.recv(&enc(&[data(3, 40), Frame::RstStream { stream: 3, code: ErrorCode::CANCEL }]));
    assert_eq!(
        events,
        vec![Event::Data { stream: 3, data: vec![7; 40], end_stream: false }, Event::Reset { stream: 3, code: ErrorCode::CANCEL }]
    );
    assert_eq!(frames_of(&conn.take_output()), vec![update(0, 40)]);
    assert_eq!(conn.state(3), State::Closed);
    // Its place is still taken, so with the request both are, and a new stream is refused.
    let refused = |stream| vec![Event::Reset { stream, code: ErrorCode::REFUSED_STREAM }];
    assert_eq!(conn.recv(&enc(&[connect(&mut client, 5)])), refused(5));
    // Releasing its bytes sends no frame, takes nothing from what the request holds, and is refused past what
    // the tunnel held. The place stays taken until the last octet.
    conn.release(3, 30).unwrap();
    assert_eq!(conn.release(3, 11), Err(FrameError::Connection(ErrorCode::INTERNAL_ERROR)));
    assert_eq!(conn.recv(&enc(&[connect(&mut client, 7)])), refused(7));
    conn.take_output();
    conn.release(3, 10).unwrap();
    assert_eq!(conn.take_output(), vec![]);
    assert_eq!(conn.recv(&enc(&[connect(&mut client, 9)])).len(), 1);
    assert_eq!(conn.state(9), State::Open);
    conn.release(1, 100).unwrap();
    assert_eq!(frames_of(&conn.take_output()), vec![update(0, 100), update(1, 100)]);
    // A tunnel that the server resets is the same, and one that ends with nothing held leaves at once.
    assert!(conn.tunnel(9));
    conn.recv(&enc(&[data(9, 8)]));
    conn.reset(9, ErrorCode::CANCEL);
    conn.take_output();
    assert_eq!(conn.recv(&enc(&[connect(&mut client, 11)])), refused(11));
    conn.release(9, 8).unwrap();
    conn.take_output();
    open_tunnel(&mut conn, &mut client, 13);
    conn.reset(13, ErrorCode::CANCEL);
    conn.take_output();
    assert_eq!(conn.recv(&enc(&[connect(&mut client, 15)])).len(), 1);
    assert_eq!(conn.state(15), State::Open);
}

#[test]
fn a_connection_with_tunnels_holds_their_windows_and_its_own_and_no_more() {
    let window = 65_535;
    let mut conn = ready(Config { max_concurrent_streams: 2, initial_window_size: window, ..Config::default() }, vec![]);
    let mut client = Client::new();
    // A request whose body is never released, answered and gone: 49,151 octets that the connection's window
    // still counts, which leaves 16,384 of it.
    conn.recv(&enc(&[head(1, false, client.block(&POST)), data(1, 16_384), data(1, 16_384)]));
    conn.recv(&enc(&[Frame::Data { stream: 1, end_stream: true, data: vec![7; 16_383] }]));
    conn.send_headers(1, &heads(&[(":status", "200")]), true).unwrap();
    assert_eq!(conn.state(1), State::Closed);
    assert_eq!(frames_of(&conn.take_output()).len(), 1);
    // Every other stream is a tunnel that nobody reads. Each takes its whole window, 65,535 octets, and the
    // connection's window is not used up by them: 49,151 + 2 * 65,535 octets are held now.
    for stream in [3, 5] {
        open_tunnel(&mut conn, &mut client, stream);
        for len in [16_384, 16_384, 16_384, 16_383] {
            assert_eq!(conn.recv(&enc(&[data(stream, len)])), vec![Event::Data { stream, data: vec![7; len], end_stream: false }]);
            assert_eq!(frames_of(&conn.take_output()), vec![update(0, len as u32)]);
        }
    }
    // A third stream is refused, and one more octet is too much for a tunnel, not for the connection.
    let events = conn.recv(&enc(&[connect(&mut client, 7), data(3, 1)]));
    assert_eq!(
        events,
        vec![
            Event::Reset { stream: 7, code: ErrorCode::REFUSED_STREAM },
            Event::Reset { stream: 3, code: ErrorCode::FLOW_CONTROL_ERROR },
        ]
    );
    assert_eq!(
        frames_of(&conn.take_output()),
        vec![
            Frame::RstStream { stream: 7, code: ErrorCode::REFUSED_STREAM },
            update(0, 1),
            Frame::RstStream { stream: 3, code: ErrorCode::FLOW_CONTROL_ERROR },
        ]
    );
    assert!(!conn.is_closed());
    // The tunnel that was reset keeps its place while its bytes are held: 49,151 + 2 * 65,535 octets is still
    // all there can be. Letting go of them sends nothing.
    let events = conn.recv(&enc(&[connect(&mut client, 11)]));
    assert_eq!(events, vec![Event::Reset { stream: 11, code: ErrorCode::REFUSED_STREAM }]);
    conn.take_output();
    conn.release(3, window).unwrap();
    assert_eq!(conn.take_output(), vec![]);
    // The other tunnel opens again as its bytes are used.
    conn.release(5, window).unwrap();
    assert_eq!(frames_of(&conn.take_output()), vec![update(5, window)]);
    assert_eq!(conn.recv(&enc(&[data(5, 16_384)])).len(), 1);
    assert_eq!(frames_of(&conn.take_output()), vec![update(0, 16_384)]);
    // A stream that is no tunnel still has only what is left of the connection's window: 16,384 octets.
    conn.recv(&enc(&[head(13, false, client.block(&POST))]));
    assert_eq!(conn.recv(&enc(&[data(13, 16_384)])).len(), 1);
    assert_eq!(conn.take_output(), vec![]);
    conn.recv(&enc(&[data(13, 1)]));
    assert_eq!(frames_of(&conn.take_output()), vec![goaway(ErrorCode::FLOW_CONTROL_ERROR, 13)]);
}

#[test]
fn a_tunnels_send_window_follows_the_clients_settings_as_any_streams_does() {
    let mut conn = ready(Config::default(), vec![]);
    let mut client = Client::new();
    open_tunnel(&mut conn, &mut client, 1);
    assert_eq!(conn.send_data(1, &[1; 500], false), Ok(500));
    // 65,535 - 500 are left; a new initial size of 100 takes 65,435 of them, which leaves -400.
    conn.recv(&enc(&[Frame::Settings { ack: false, params: vec![(setting::INITIAL_WINDOW_SIZE, 100)] }]));
    assert_eq!(conn.send_data(1, b"x", false), Ok(0));
    conn.recv(&enc(&[update(1, 400)]));
    assert_eq!(conn.send_data(1, b"x", false), Ok(0));
    conn.recv(&enc(&[update(1, 1)]));
    assert_eq!(conn.send_data(1, b"x", false), Ok(1));
    // The window is empty again. An update to 2^31-1 fits; one octet more resets the tunnel, and the connection lives.
    let events = conn.recv(&enc(&[update(1, 0x7fff_ffff), update(1, 1)]));
    assert_eq!(events, vec![Event::Reset { stream: 1, code: ErrorCode::FLOW_CONTROL_ERROR }]);
    assert!(!conn.is_closed());
}
