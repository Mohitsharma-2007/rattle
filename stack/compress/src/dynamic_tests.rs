//! Tests for the dynamic Huffman codes (RFC 1951 section 3.2.7): the
//! encoder must be able to build them, respect the length limits, emit
//! complete tables that a strict decoder accepts, and pick them when they
//! are the shortest of the three block types.

use crate::deflate::{fixed_size_bits, is_match, match_distance, match_len, tokenize, Frequencies};
use crate::dynamic::{build_tables, dynamic_block, encode_code_lengths, huffman_lengths};
use crate::{deflate, gunzip, gzip, inflate, DIST_BASE};

/// Bytes that look like nothing: a linear congruential generator.
fn noise(len: usize, seed: u32) -> Vec<u8> {
    let mut x = seed;
    (0..len)
        .map(|_| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (x >> 16) as u8
        })
        .collect()
}

/// The first three bits of a DEFLATE stream: BFINAL and BTYPE.
fn block_type(stream: &[u8]) -> u8 {
    (stream[0] >> 1) & 0b11
}

/// Whether the code with these lengths is complete: the Kraft sum is
/// exactly one. Every code written here is complete. RFC 1951 section 3.2.7
/// also allows a lone distance code of length 1, which zlib reads and stricter
/// readers refuse.
fn kraft_complete(lengths: &[u8], max_len: usize) -> bool {
    assert!(lengths.iter().all(|&l| l as usize <= max_len), "a length exceeds {max_len}");
    let mut count = vec![0i64; max_len + 1];
    for &l in lengths {
        if l > 0 {
            count[l as usize] += 1;
        }
    }
    let mut left: i64 = 1;
    for len in 1..=max_len {
        left = (left << 1) - count[len];
        if left < 0 {
            return false; // over-subscribed
        }
    }
    left == 0
}

/// A bit reader over a DEFLATE stream, least significant bit first.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    acc: u64,
    n: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Bits<'a> {
        Bits { data, pos: 0, acc: 0, n: 0 }
    }

    fn read(&mut self, need: u32) -> u32 {
        while self.n < need {
            self.acc |= (self.data[self.pos] as u64) << self.n;
            self.pos += 1;
            self.n += 8;
        }
        let value = (self.acc & ((1u64 << need) - 1)) as u32;
        self.acc >>= need;
        self.n -= need;
        value
    }
}

/// Reads the header of a dynamic block straight from the bytes the encoder
/// wrote and checks it the way a strict decoder would: HLIT, HDIST and HCLEN
/// in their RFC 1951 section 3.2.7 ranges, no code longer than 15 bits (7
/// for the code length code), and each table complete — the Kraft sum is
/// exactly one. Returns the three tables' lengths.
fn check_dynamic_header(stream: &[u8]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    assert_eq!(block_type(stream), 2, "expected a dynamic block, got {:08b}", stream[0]);
    let mut bits = Bits::new(stream);
    bits.read(1); // BFINAL
    bits.read(2); // BTYPE
    let hlit = bits.read(5) as usize + 257;
    let hdist = bits.read(5) as usize + 1;
    let hclen = bits.read(4) as usize + 4;
    assert!((257..=286).contains(&hlit), "HLIT {hlit} out of range");
    assert!((1..=30).contains(&hdist), "HDIST {hdist} out of range");
    assert!((4..=19).contains(&hclen), "HCLEN {hclen} out of range");

    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let mut code_len_lengths = [0u8; 19];
    for &symbol in &ORDER[..hclen] {
        code_len_lengths[symbol] = bits.read(3) as u8;
    }
    assert!(code_len_lengths.iter().all(|&l| l <= 7), "a code length code length exceeds 7");
    assert!(kraft_complete(&code_len_lengths, 7), "the code length code is incomplete");

    // Read the code lengths themselves, using the code length code.
    let code_len_codes = canonical_codes(&code_len_lengths);
    let mut lengths = vec![0u8; hlit + hdist];
    let mut i = 0;
    while i < hlit + hdist {
        let symbol = decode(&mut bits, &code_len_lengths, &code_len_codes);
        let (value, times) = match symbol {
            0..=15 => (symbol as u8, 1),
            16 => {
                let prev = *lengths[..i].last().expect("symbol 16 needs a previous length");
                (prev, 3 + bits.read(2) as usize)
            }
            17 => (0, 3 + bits.read(3) as usize),
            18 => (0, 11 + bits.read(7) as usize),
            _ => panic!("reserved code length symbol {symbol}"),
        };
        assert!(i + times <= hlit + hdist, "a run overruns the code lengths");
        for j in 0..times {
            lengths[i + j] = value;
        }
        i += times;
    }

    let litlen = lengths[..hlit].to_vec();
    let dist = lengths[hlit..].to_vec();
    assert!(litlen.iter().all(|&l| l <= 15), "a literal/length length exceeds 15");
    assert!(dist.iter().all(|&l| l <= 15), "a distance length exceeds 15");
    assert!(litlen[256] > 0, "the end-of-block symbol must have a code");
    assert!(
        kraft_complete(&litlen, 15),
        "the literal/length code is incomplete"
    );
    assert!(kraft_complete(&dist, 15), "the distance code is incomplete");
    (litlen, dist, code_len_lengths.to_vec())
}

/// The canonical code for a set of lengths: symbol `s` gets the code
/// `codes[s]` of `lengths[s]` bits.
fn canonical_codes(lengths: &[u8]) -> Vec<u32> {
    let max_len = lengths.iter().copied().max().unwrap_or(0) as usize;
    let mut count = vec![0u32; max_len + 1];
    for &len in lengths {
        if len > 0 {
            count[len as usize] += 1;
        }
    }
    let mut next_code = vec![0u32; max_len + 1];
    let mut code = 0u32;
    for len in 1..=max_len {
        code = (code + count[len - 1]) << 1;
        next_code[len] = code;
    }
    let mut codes = vec![0u32; lengths.len()];
    for (s, &len) in lengths.iter().enumerate() {
        if len > 0 {
            codes[s] = next_code[len as usize];
            next_code[len as usize] += 1;
        }
    }
    codes
}

/// Decodes one symbol from the bit stream using a canonical code.
fn decode(bits: &mut Bits, lengths: &[u8], codes: &[u32]) -> u32 {
    let max_len = lengths.iter().copied().max().unwrap_or(0) as u32;
    let mut code = 0u32;
    for len in 1..=max_len {
        code = (code << 1) | bits.read(1);
        for (s, &l) in lengths.iter().enumerate() {
            if l as u32 == len && codes[s] == code {
                return s as u32;
            }
        }
    }
    panic!("no code matches");
}

/// The size the encoder wrote before the dynamic codes existed: the shorter
/// of the fixed-code block and the stored blocks.
fn old_deflate_len(data: &[u8]) -> usize {
    let tokens = tokenize(data);
    let mut freqs = Frequencies::new();
    for &token in &tokens {
        freqs.count(token);
    }
    let fixed_len = fixed_size_bits(&freqs).div_ceil(8) as usize;
    let stored_len = data.len() + 5 * data.len().div_ceil(65_535).max(1);
    fixed_len.min(stored_len)
}

#[test]
fn the_distance_code_is_complete_with_one_distance_and_with_none() {
    assert!(!kraft_complete(&[1, 1, 1], 15), "three 1-bit codes are over-subscribed");
    assert!(!kraft_complete(&[0, 0, 1], 15), "a lone code leaves a gap");
    for used in [None, Some(0), Some(1), Some(16)] {
        let mut freqs = crate::deflate::Frequencies::new();
        if let Some(symbol) = used {
            freqs.dist[symbol] = 5;
        }
        let dist = crate::dynamic::build_tables(&freqs).dist;
        assert_eq!(dist.iter().map(|&len| u32::from(len)).sum::<u32>(), 2, "{used:?}: {dist:?}");
        assert!(kraft_complete(&dist, 15), "{used:?}: {dist:?}");
        assert!(used.is_none_or(|symbol| dist[symbol] == 1), "{used:?}: {dist:?}");
    }
    // One distance, in a whole stream.
    let bytes: Vec<u8> = (0..=255).cycle().take(100_000).collect();
    let packed = deflate(&bytes);
    check_dynamic_header(&packed);
    assert_eq!(inflate(&packed, bytes.len()), Ok(bytes));
}

#[test]
fn dynamic_codes_round_trip_through_inflate() {
    let text = b"The quick brown fox jumps over the lazy dog. ".repeat(40);
    let inputs: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"a".to_vec(),
        b"ab".to_vec(),
        b"abc".to_vec(),
        vec![b'x'; 1000],
        text.clone(),
        text.iter().cycle().take(5000).copied().collect(),
        noise(10_000, 7),
        // Letters from a small alphabet: skewed frequencies, the case where
        // dynamic codes beat the fixed ones.
        noise(2000, 3).iter().map(|b| b"abcdefgh"[(b % 8) as usize]).collect(),
    ];
    for input in &inputs {
        let packed = deflate(input);
        assert_eq!(inflate(&packed, input.len()).as_deref(), Ok(&input[..]), "length {}", input.len());
        assert_eq!(gunzip(&gzip(input), input.len()).as_deref(), Ok(&input[..]));
    }
}

#[test]
fn every_dynamic_block_has_a_valid_header() {
    // Every shape the tests use, run through the strict header check when
    // the encoder picks the dynamic form: the tables it writes must be ones
    // a strict decoder (zlib) accepts. Shapes that come out as fixed or
    // stored blocks have no dynamic header to check; their round-trip is
    // still verified.
    let text = b"The quick brown fox jumps over the lazy dog. ".repeat(40);
    let mut shapes: Vec<(String, Vec<u8>)> = vec![
        ("empty".to_string(), Vec::new()),
        ("one byte".to_string(), b"a".to_vec()),
        ("one symbol repeated".to_string(), vec![b'x'; 1000]),
        ("all 256 bytes".to_string(), (0..=255u8).collect()),
        ("all 256 bytes cycled".to_string(), (0..=255u8).cycle().take(5000).collect()),
        ("text".to_string(), text.clone()),
        ("random bytes".to_string(), noise(10_000, 7)),
        ("small alphabet".to_string(), noise(2000, 3).iter().map(|b| b"abcdefgh"[(b % 8) as usize]).collect()),
        ("e x 100000".to_string(), vec![b'e'; 100_000]),
    ];
    // Fibonacci-like counts: byte i appears fib(i) times. Tokenized, the runs
    // collapse into a few matches and the symbol counts stay flat, so this
    // shape does not force the length limits; the forced case is in the two
    // tests below.
    let mut fib_input = Vec::new();
    let mut fib = vec![1u64, 1];
    while fib.len() < 20 {
        let n = fib.len();
        fib.push(fib[n - 1] + fib[n - 2]);
    }
    for (i, &count) in fib.iter().enumerate() {
        fib_input.extend(std::iter::repeat_n(i as u8, count as usize));
    }
    shapes.push(("fibonacci counts".to_string(), fib_input));

    for (name, input) in &shapes {
        let packed = deflate(input);
        assert_eq!(inflate(&packed, input.len()).as_deref(), Ok(&input[..]), "{name} does not round-trip");
        if block_type(&packed) == 2 {
            check_dynamic_header(&packed);
        }
    }
}

/// A match token, packed the way `deflate`'s `pack_match` packs one: the flag
/// bit set, the length minus 3 in the low byte, the distance minus 1 above it.
fn match_token(len: usize, distance: usize) -> u32 {
    (1u32 << 31) | ((len - 3) as u32) | (((distance - 1) as u32) << 8)
}

#[test]
fn the_literal_length_limit_is_forced_through_the_written_block() {
    // The fibonacci shape of `every_dynamic_block_has_a_valid_header` collapses
    // under `tokenize` into a few matches, so no test drove the length-limited
    // path of `huffman_lengths` through `build_tables` and the written block.
    // This stream is built token by token instead: byte i appears fib(i+1)
    // times, so with the end-of-block symbol's count of one that `build_tables`
    // adds, the literal/length counts are exactly the seventeen Fibonacci
    // numbers and the raw tree is 16 levels deep, past the 15-bit limit of
    // RFC 1951 section 3.2.7.
    let mut fib = vec![1u64, 1];
    while fib.len() < 17 {
        let n = fib.len();
        fib.push(fib[n - 1] + fib[n - 2]);
    }
    let mut tokens: Vec<u32> = Vec::new();
    let mut want: Vec<u8> = Vec::new();
    for (i, &count) in fib[1..].iter().enumerate() {
        for _ in 0..count {
            tokens.push(i as u32); // a literal token is the byte itself
            want.push(i as u8);
        }
    }
    let mut freqs = Frequencies::new();
    for &token in &tokens {
        freqs.count(token);
    }
    let mut litlen_freq = freqs.litlen;
    litlen_freq[256] += 1; // the end-of-block symbol, as `build_tables` adds it
    let raw = huffman_lengths(&litlen_freq, 30); // a cap of 30 bits clips nothing
    assert!(raw.iter().max().copied().unwrap() > 15, "the raw tree must exceed the 15-bit limit");
    let tables = build_tables(&freqs);
    let block = dynamic_block(&tokens, &tables);
    let (litlen, _dist, _code_len) = check_dynamic_header(&block);
    assert_eq!(litlen.iter().max().copied().unwrap(), 15, "the written table must hit the 15-bit limit");
    assert_eq!(inflate(&block, want.len()).as_deref(), Ok(&want[..]), "the block does not round-trip");
    // Codes of 15 bits, cut at every byte (#1772).
    assert_eq!(crate::decoder_tests::judge(crate::Format::Deflate, &block, want.len(), false), Ok(want.clone()));
}

#[test]
fn the_distance_limit_is_forced_through_the_written_block() {
    // The same composition for the distance table: a literal prefix with room
    // for every distance, then matches of length 3 at distance DIST_BASE[j]
    // fib(j) times, so the distance counts are the seventeen Fibonacci numbers
    // and the raw tree is 16 levels deep as well.
    let probe = match_token(3, 1);
    assert!(
        is_match(probe) && match_len(probe) == 3 && match_distance(probe) == 1,
        "the test's match packing must agree with deflate's"
    );
    let mut fib = vec![1u64, 1];
    while fib.len() < 17 {
        let n = fib.len();
        fib.push(fib[n - 1] + fib[n - 2]);
    }
    let mut tokens: Vec<u32> = Vec::new();
    let mut want: Vec<u8> = Vec::new();
    for _ in 0..300 {
        tokens.push(200u32);
        want.push(200);
    }
    for (j, &count) in fib.iter().enumerate() {
        let distance = DIST_BASE[j] as usize;
        for _ in 0..count {
            tokens.push(match_token(3, distance));
            let from = want.len() - distance;
            for k in 0..3 {
                want.push(want[from + k]);
            }
        }
    }
    let mut freqs = Frequencies::new();
    for &token in &tokens {
        freqs.count(token);
    }
    let raw = huffman_lengths(&freqs.dist, 30); // a cap of 30 bits clips nothing
    assert!(raw.iter().max().copied().unwrap() > 15, "the raw tree must exceed the 15-bit limit");
    let tables = build_tables(&freqs);
    let block = dynamic_block(&tokens, &tables);
    let (_litlen, dist, _code_len) = check_dynamic_header(&block);
    assert_eq!(dist.iter().max().copied().unwrap(), 15, "the written table must hit the 15-bit limit");
    assert_eq!(inflate(&block, want.len()).as_deref(), Ok(&want[..]), "the block does not round-trip");
    // Codes of 15 bits, cut at every byte (#1772).
    assert_eq!(crate::decoder_tests::judge(crate::Format::Deflate, &block, want.len(), false), Ok(want.clone()));
}

#[test]
fn huffman_lengths_respect_the_limit_and_stay_complete() {
    // Fibonacci frequencies make the raw Huffman tree as deep as it goes.
    // Nine symbols reach 8 levels, past the 7-bit limit of the code length
    // code, so the length-limited path in huffman_lengths must run.
    let mut freq = vec![0u64; 19];
    freq[..9].copy_from_slice(&[1, 1, 2, 3, 5, 8, 13, 21, 34]);
    let raw = huffman_lengths(&freq, 15); // a 15-bit cap does not clip this tree
    assert_eq!(raw.iter().max().copied().unwrap(), 8, "raw tree should be 8 deep");
    let lengths = huffman_lengths(&freq, 7);
    let mut kraft = 0u32;
    for (s, &len) in lengths.iter().enumerate() {
        if freq[s] > 0 {
            assert!(len >= 1 && len <= 7, "symbol {s} length {len} over the 7-bit limit");
            kraft += 1u32 << (7 - len as u32);
        } else {
            assert_eq!(len, 0, "unused symbol {s} has a code");
        }
    }
    assert_eq!(kraft, 1u32 << 7, "the code is incomplete: kraft sum is not one");

    // Seventeen Fibonacci symbols reach 16 levels, past the 15-bit limit of
    // the literal/length and distance codes.
    let mut freq = vec![0u64; 286];
    let mut fib = vec![1u64, 1];
    while fib.len() < 17 {
        let n = fib.len();
        fib.push(fib[n - 1] + fib[n - 2]);
    }
    freq[..17].copy_from_slice(&fib[..]);
    let raw = huffman_lengths(&freq, 16); // a 16-bit cap does not clip this tree
    assert_eq!(raw.iter().max().copied().unwrap(), 16, "raw tree should be 16 deep");
    let lengths = huffman_lengths(&freq, 15);
    let mut kraft = 0u32;
    for (s, &len) in lengths.iter().enumerate() {
        if freq[s] > 0 {
            assert!(len >= 1 && len <= 15, "symbol {s} length {len} over the 15-bit limit");
            kraft += 1u32 << (15 - len as u32);
        } else {
            assert_eq!(len, 0, "unused symbol {s} has a code");
        }
    }
    assert_eq!(kraft, 1u32 << 15, "the code is incomplete: kraft sum is not one");
}

#[test]
fn huffman_lengths_keep_frequent_symbols_short() {
    // Counts whose best lengths are known: a skewed distribution where the
    // raw tree is deeper than the limit. The most frequent symbol must get
    // a shorter code than the least frequent one.
    let mut freq = vec![0u64; 8];
    freq[..8].copy_from_slice(&[1000, 500, 250, 125, 62, 31, 16, 8]);
    let lengths = huffman_lengths(&freq, 4);
    // The most frequent symbol gets the shortest code.
    assert!(lengths[0] < lengths[7], "the most frequent symbol should get a shorter code than the least frequent");
    // All lengths are within the limit and the code is complete.
    assert!(lengths.iter().all(|&l| l <= 4));
    let mut kraft = 0u32;
    for &len in &lengths {
        if len > 0 {
            kraft += 1u32 << (4 - len as u32);
        }
    }
    assert_eq!(kraft, 1u32 << 4, "the code must be complete");

    // The total cost in bits is never above the equal-length code.
    // With 8 symbols the equal-length code gives all of them length 3.
    let total: u64 = freq.iter().zip(&lengths).map(|(&f, &l)| f * l as u64).sum();
    let equal_total: u64 = freq.iter().sum::<u64>() * 3;
    assert!(total <= equal_total, "cost {total} exceeds the equal-length code {equal_total}");

    // The optimum under the 4-bit limit is [1,3,4,4,4,4,4,4], costing
    // 4,468 bits. A complete but suboptimal code such as
    // [2,2,3,3,4,4,4,4] costs 4,593 and must not pass.
    assert_eq!(total, 4468, "the length-limited code is not optimal");
}

#[test]
fn the_code_length_code_uses_repeat_symbols() {
    // A run of many identical code lengths is encoded with the repeat
    // symbol 16, and a run of zeros with 17 or 18 (RFC 1951 section 3.2.7).

    // Eight equally frequent literals get the same code length, so their
    // run is written with symbol 16, and the zeros around the used symbols
    // with 18.
    let mut freqs = Frequencies::new();
    for s in 0..8usize {
        freqs.litlen[s] = 100;
    }
    let tables = build_tables(&freqs);
    assert!(tables.steps.iter().any(|s| s.symbol == 16), "the run of equal lengths must use symbol 16");
    assert!(tables.steps.iter().any(|s| s.symbol == 18), "the run of zeros must use symbol 18");

    // One byte repeated: the code lengths have zero runs of 3 to 154
    // symbols, written with 17 and 18.
    let tokens = tokenize(&vec![b'e'; 100_000]);
    let mut freqs = Frequencies::new();
    for &token in &tokens {
        freqs.count(token);
    }
    let tables = build_tables(&freqs);
    assert!(tables.steps.iter().any(|s| s.symbol == 17), "a zero run of 3 must use symbol 17");
    assert!(tables.steps.iter().any(|s| s.symbol == 18), "a zero run of 11 or more must use symbol 18");
}

#[test]
fn repeat_symbols_encode_long_runs() {
    // A run of equal nonzero lengths repeats with symbol 16, a run of zeros
    // with 17 or 18, each carrying its count in extra bits.
    let steps = encode_code_lengths(&[5, 5, 5, 5, 5, 5, 5, 5]);
    assert_eq!(steps.len(), 3, "one literal, one repeat, one literal");
    assert_eq!(steps[0].symbol, 5);
    assert_eq!(steps[1].symbol, 16, "the run must use repeat symbol 16");
    assert_eq!(steps[1].extra, 3, "six repeats: 6 - 3");
    assert_eq!(steps[1].extra_bits, 2);
    assert_eq!(steps[2].symbol, 5);

    let steps = encode_code_lengths(&[0; 20]);
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].symbol, 18, "twenty zeros must use symbol 18");
    assert_eq!(steps[0].extra, 9, "twenty zeros: 20 - 11");
    assert_eq!(steps[0].extra_bits, 7);

    let steps = encode_code_lengths(&[0; 5]);
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].symbol, 17, "five zeros must use symbol 17");
    assert_eq!(steps[0].extra, 2, "five zeros: 5 - 3");
    assert_eq!(steps[0].extra_bits, 3);
}

#[test]
fn the_smallest_of_the_three_block_types_is_picked() {
    // Noise: stored blocks win.
    let random = noise(10_000, 5);
    let packed = deflate(&random);
    assert_eq!(block_type(&packed), 0, "expected stored blocks for noise");
    assert_eq!(packed.len(), random.len() + 5);

    // Empty input: a single fixed block is shortest.
    let empty = deflate(b"");
    assert_eq!(empty, vec![0x03, 0x00]);

    // One byte repeated: a dynamic block wins.
    let input = vec![b'x'; 100_000];
    let packed = deflate(&input);
    assert_eq!(block_type(&packed), 2, "expected a dynamic block for repeated data");
    assert!(packed.len() * 10 < input.len(), "{} of {}", packed.len(), input.len());
}

#[test]
fn edge_cases_round_trip() {
    let cases: Vec<Vec<u8>> = vec![
        Vec::new(),
        vec![0],
        vec![255],
        vec![0, 0, 0, 0],
        vec![b'a'; 258],
        vec![b'a'; 259],
        (0..=255u8).collect(),
        (0..=255u8).cycle().take(1000).collect(),
    ];
    for input in &cases {
        let packed = deflate(input);
        assert_eq!(inflate(&packed, input.len()).as_deref(), Ok(&input[..]), "length {}", input.len());
    }
}

#[test]
fn dynamic_codes_never_make_the_output_larger() {
    // Before the dynamic codes, `deflate` wrote the shorter of one
    // fixed-code block and stored blocks. The dynamic codes can only make
    // the output smaller, so on every shape of the tests the new size must
    // not exceed the old one, and every shape must still round-trip.
    let text = b"The quick brown fox jumps over the lazy dog. ".repeat(40);
    let mut shapes: Vec<(String, Vec<u8>)> = vec![
        ("empty".to_string(), Vec::new()),
        ("a".to_string(), b"a".to_vec()),
        ("ab".to_string(), b"ab".to_vec()),
        ("abc".to_string(), b"abc".to_vec()),
    ];
    for len in [3usize, 4, 5, 257, 258, 259, 1000, 70_000, 140_000] {
        shapes.push((format!("noise {len}"), noise(len, len as u32)));
        shapes.push((format!("run {len}"), vec![b'x'; len]));
        shapes.push((format!("text {len}"), text.iter().cycle().take(len).copied().collect()));
    }
    // Repeats exactly as far back as the window, and one byte more.
    for back in [32_768usize, 32_769] {
        let mut far = vec![0u8; 40_000];
        far[1_000..1_300].copy_from_slice(&noise(300, back as u32));
        far.copy_within(1_000..1_300, 1_000 + back);
        shapes.push((format!("window edge {back}"), far));
    }
    for len in 0..300usize {
        shapes.push((format!("nibble {len}"), noise(len, 99).iter().map(|b| b % 4).collect()));
    }
    shapes.push(("cycle 5000".to_string(), (0..256).map(|i| i as u8).cycle().take(5000).collect()));
    shapes.push((
        "small alphabet".to_string(),
        noise(2000, 3).iter().map(|b| b"abcdefgh"[(b % 8) as usize]).collect(),
    ));
    shapes.push(("e x 100000".to_string(), vec![b'e'; 100_000]));
    shapes.push(("noise 1 MiB".to_string(), noise(1_048_576, 11)));

    for (name, input) in &shapes {
        let before = old_deflate_len(input);
        let packed = deflate(input);
        let after = packed.len();
        assert!(after <= before, "{name}: {after} bytes now, {before} before the dynamic codes");
        assert_eq!(inflate(&packed, input.len()).as_deref(), Ok(&input[..]), "{name} does not round-trip");
    }
    // The skewed shape must get strictly smaller: the dynamic codes win there.
    let input = vec![b'e'; 100_000];
    assert!(deflate(&input).len() < old_deflate_len(&input), "the dynamic codes must beat the fixed code here");
}

#[test]
fn readme_sizes_are_upper_bounds() {
    // The before/after sizes quoted in the README are asserted here as
    // upper bounds, so the documentation cannot drift from the code.
    let text = b"<li class=\"item\">hello, world</li>\n".repeat(100);
    assert!(old_deflate_len(&text) <= 70, "repetitive text before: {} bytes", old_deflate_len(&text));
    assert!(deflate(&text).len() <= 70, "repetitive text after: {} bytes", deflate(&text).len());

    let run = vec![b'e'; 100_000];
    assert!(old_deflate_len(&run) <= 650, "one byte repeated before: {} bytes", old_deflate_len(&run));
    assert!(deflate(&run).len() <= 120, "one byte repeated after: {} bytes", deflate(&run).len());

    let random = noise(10_000, 5);
    assert_eq!(old_deflate_len(&random), random.len() + 5, "noise before: stored blocks");
    assert_eq!(deflate(&random).len(), random.len() + 5, "noise stays as stored blocks");
}
