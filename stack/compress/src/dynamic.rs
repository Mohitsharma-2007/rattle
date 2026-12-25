//! The dynamic Huffman codes of RFC 1951 section 3.2.7: code lengths
//! limited to 15 bits for the literal/length and distance codes, and to 7
//! bits for the code length code. The encoder builds these codes from the
//! symbol frequencies of the tokens and writes one dynamic block.

use crate::deflate::{bucket, is_match, literal, match_distance, match_len, Bits, Frequencies, NUM_DIST, NUM_LITLEN};
use crate::{DIST_BASE, DIST_EXTRA, LENGTH_BASE, LENGTH_EXTRA};

/// The order code length codes are sent in (RFC 1951 section 3.2.7).
const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// The maximum code length for the literal/length and distance codes.
const MAX_CODE_LEN: usize = 15;
/// The maximum code length for the code length code.
const MAX_CODE_LEN_CODE_LEN: usize = 7;
/// The number of code length symbols (0..=18).
const NUM_CODE_LEN: usize = 19;

/// Builds Huffman code lengths for the given frequencies, each at most
/// `max_len` bits. Returns a length for every symbol (0 for unused ones).
/// When at least two symbols are used the lengths are complete: their Kraft
/// sum is exactly one, which RFC 1951 decoders require (a merely satisfied
/// Kraft inequality leaves code space unassigned and zlib refuses the table).
/// A single used symbol gets length 1, which leaves a gap: see `build_tables`
/// for the distances.
///
/// This is the package-merge algorithm (Larmore and Hirschberg, 1990): the
/// lengths cost the fewest bits that `max_len` allows, which is a plain
/// Huffman code's cost when that code already fits, and it takes time and
/// memory in proportion to `max_len` times the number of symbols.
pub(crate) fn huffman_lengths(freq: &[u64], max_len: usize) -> Vec<u8> {
    let mut lengths = vec![0u8; freq.len()];
    let mut leaves: Vec<usize> = (0..freq.len()).filter(|&i| freq[i] > 0).collect();
    let used = leaves.len();
    if used < 2 {
        for &symbol in &leaves {
            lengths[symbol] = 1;
        }
        return lengths;
    }
    assert!(used <= 1 << max_len, "more symbols than codes of {max_len} bits");
    leaves.sort_by_key(|&i| freq[i]);

    // One list per length, lightest first: the symbols, merged with packages
    // of two neighbours of the list before. `levels` keeps, for each item,
    // whether it is a symbol.
    let mut weights: Vec<u64> = leaves.iter().map(|&i| freq[i]).collect();
    let mut levels: Vec<Vec<bool>> = vec![vec![true; used]];
    for _ in 1..max_len {
        let mut packages = weights.chunks_exact(2).map(|pair| pair[0] + pair[1]).peekable();
        let mut symbols = leaves.iter().map(|&i| freq[i]).peekable();
        let mut merged = Vec::with_capacity(2 * used);
        let mut is_symbol = Vec::with_capacity(2 * used);
        loop {
            let take_symbol = match (symbols.peek(), packages.peek()) {
                (Some(symbol), Some(package)) => symbol <= package,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };
            let next = if take_symbol { symbols.next() } else { packages.next() };
            merged.extend(next);
            is_symbol.push(take_symbol);
        }
        weights = merged;
        levels.push(is_symbol);
    }

    // The first 2n-2 items of the last list are the code. Each time a symbol
    // is taken, as itself or inside a package, its code gets one bit longer.
    let mut take = 2 * used - 2;
    for is_symbol in levels.iter().rev() {
        let symbols = is_symbol[..take].iter().filter(|&&it| it).count();
        for &symbol in &leaves[..symbols] {
            lengths[symbol] += 1;
        }
        take = 2 * (take - symbols);
    }
    lengths
}

/// The canonical code for a set of lengths: symbol `s` gets the code
/// `codes[s]` of `lengths[s]` bits, sent most significant bit first.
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

/// One step in encoding a run of code lengths: a symbol, the value of its
/// extra bits, and how many extra bits.
pub(crate) struct CodeLenStep {
    pub(crate) symbol: u8,
    pub(crate) extra: u32,
    pub(crate) extra_bits: u8,
}

/// Encodes a list of code lengths with the code length code, using the
/// repeat symbols 16, 17 and 18 for runs (RFC 1951 section 3.2.7).
pub(crate) fn encode_code_lengths(lengths: &[u8]) -> Vec<CodeLenStep> {
    let mut steps = Vec::new();
    let mut i = 0;
    while i < lengths.len() {
        let value = lengths[i];
        let mut run = 1;
        while i + run < lengths.len() && lengths[i + run] == value {
            run += 1;
        }
        if value == 0 {
            let mut remaining = run;
            while remaining >= 11 {
                let times = remaining.min(138);
                steps.push(CodeLenStep { symbol: 18, extra: (times - 11) as u32, extra_bits: 7 });
                remaining -= times;
            }
            while remaining >= 3 {
                let times = remaining.min(10);
                steps.push(CodeLenStep { symbol: 17, extra: (times - 3) as u32, extra_bits: 3 });
                remaining -= times;
            }
            for _ in 0..remaining {
                steps.push(CodeLenStep { symbol: 0, extra: 0, extra_bits: 0 });
            }
        } else {
            steps.push(CodeLenStep { symbol: value, extra: 0, extra_bits: 0 });
            let mut remaining = run - 1;
            while remaining >= 3 {
                let times = remaining.min(6);
                steps.push(CodeLenStep { symbol: 16, extra: (times - 3) as u32, extra_bits: 2 });
                remaining -= times;
            }
            for _ in 0..remaining {
                steps.push(CodeLenStep { symbol: value, extra: 0, extra_bits: 0 });
            }
        }
        i += run;
    }
    steps
}

/// The dynamic code tables for the tokens: the code lengths within the
/// limits of RFC 1951 section 3.2.7, and the runs that encode them.
pub(crate) struct Tables {
    /// The code lengths of the literal/length symbols 0..hlit.
    pub(crate) litlen: Vec<u8>,
    /// The code lengths of the distance symbols 0..hdist.
    pub(crate) dist: Vec<u8>,
    /// The code lengths of the code length code, by symbol 0..=18.
    pub(crate) code_len: Vec<u8>,
    /// How many literal/length lengths are sent: 257..=286.
    pub(crate) hlit: usize,
    /// How many distance lengths are sent: 1..=30.
    pub(crate) hdist: usize,
    /// How many code length code lengths are sent: 4..=19.
    pub(crate) hclen: usize,
    /// The literal/length and distance lengths, run-length encoded with the
    /// repeat symbols 16, 17 and 18.
    pub(crate) steps: Vec<CodeLenStep>,
}

/// Builds the dynamic code tables from the symbol frequencies of the
/// tokens. The end-of-block symbol always has a code.
pub(crate) fn build_tables(freqs: &Frequencies) -> Tables {
    let mut litlen_freq = freqs.litlen;
    let dist_freq = freqs.dist;
    // The end-of-block symbol must always have a code.
    litlen_freq[256] += 1;

    let litlen_lengths = huffman_lengths(&litlen_freq, MAX_CODE_LEN);
    let mut dist_lengths = huffman_lengths(&dist_freq, MAX_CODE_LEN);
    // Always at least two distance codes, as zlib writes them: RFC 1951 allows a
    // lone one, but readers of cabinets such as libmspack refuse a code with a gap.
    for symbol in 0..2 {
        if dist_lengths.iter().filter(|&&len| len > 0).count() < 2 {
            dist_lengths[symbol] = 1;
        }
    }

    // Trim to the highest symbol that actually has a code.
    let mut hlit = NUM_LITLEN;
    while hlit > 257 && litlen_lengths[hlit - 1] == 0 {
        hlit -= 1;
    }
    let mut hdist = NUM_DIST;
    while hdist > 1 && dist_lengths[hdist - 1] == 0 {
        hdist -= 1;
    }

    // The code lengths to send: the literal/length ones, then the distance
    // ones, encoded with the code length code.
    let mut all_lengths: Vec<u8> = litlen_lengths[..hlit].to_vec();
    all_lengths.extend_from_slice(&dist_lengths[..hdist]);
    let steps = encode_code_lengths(&all_lengths);

    // Frequencies of the code length symbols, then their own Huffman code.
    let mut code_len_freq = [0u64; NUM_CODE_LEN];
    for step in &steps {
        code_len_freq[step.symbol as usize] += 1;
    }
    let code_len_lengths = huffman_lengths(&code_len_freq, MAX_CODE_LEN_CODE_LEN);

    // How many code length codes to send: up to the last one in ORDER
    // that has a non-zero length, at least four.
    let mut hclen = 4;
    for (pos, &symbol) in ORDER.iter().enumerate() {
        if code_len_lengths[symbol] > 0 {
            hclen = (pos + 1).max(4);
        }
    }

    Tables {
        litlen: litlen_lengths[..hlit].to_vec(),
        dist: dist_lengths[..hdist].to_vec(),
        code_len: code_len_lengths,
        hlit,
        hdist,
        hclen,
        steps,
    }
}

/// The exact number of bits the dynamic block for these tables and symbol
/// counts needs: the 17-bit header, the code length code lengths, the
/// run-length encoded code lengths, the tokens, and the end-of-block
/// symbol.
pub(crate) fn dynamic_size_bits(tables: &Tables, freqs: &Frequencies) -> u64 {
    let mut bits = 17u64; // BFINAL, BTYPE, HLIT, HDIST, HCLEN
    bits += (tables.hclen * 3) as u64;
    // The run-length encoded code lengths.
    for step in &tables.steps {
        bits += tables.code_len[step.symbol as usize] as u64 + step.extra_bits as u64;
    }
    // The tokens, from the symbol counts.
    for (s, &n) in freqs.litlen.iter().enumerate() {
        if n > 0 && s < tables.hlit {
            bits += n * tables.litlen[s] as u64;
        }
    }
    for (l, &extra) in LENGTH_EXTRA.iter().enumerate() {
        let s = 257 + l;
        if s < tables.hlit {
            bits += freqs.litlen[s] * extra as u64;
        }
    }
    for (d, &n) in freqs.dist.iter().enumerate() {
        if n > 0 && d < tables.hdist {
            bits += n * (tables.dist[d] as u64 + DIST_EXTRA[d] as u64);
        }
    }
    // The end-of-block symbol.
    bits += tables.litlen[256] as u64;
    bits
}

/// The tokens as one last block with dynamic Huffman codes (RFC 1951
/// section 3.2.7), built from these tables. The code lengths are at most
/// 15 bits for the literal/length and distance codes, and at most 7 bits
/// for the code length code.
pub(crate) fn dynamic_block(tokens: &[u32], tables: &Tables) -> Vec<u8> {
    let mut bits = Bits::new(tokens.len() / 2 + 64);
    dynamic_into(&mut bits, tokens, tables, true);
    bits.finish()
}

/// The same block, last or not, after what `bits` holds.
pub(crate) fn dynamic_into(bits: &mut Bits, tokens: &[u32], tables: &Tables, last: bool) {
    let litlen_codes = canonical_codes(&tables.litlen);
    let dist_codes = canonical_codes(&tables.dist);
    let code_len_codes = canonical_codes(&tables.code_len);

    // Write the block.
    bits.put(u32::from(last), 1);
    bits.put(2, 2); // dynamic codes
    bits.put((tables.hlit - 257) as u32, 5);
    bits.put((tables.hdist - 1) as u32, 5);
    bits.put((tables.hclen - 4) as u32, 4);
    for &symbol in &ORDER[..tables.hclen] {
        bits.put(tables.code_len[symbol] as u32, 3);
    }

    // The code lengths themselves, encoded with the code length code.
    for step in &tables.steps {
        let len = tables.code_len[step.symbol as usize] as u32;
        bits.code(code_len_codes[step.symbol as usize], len);
        if step.extra_bits > 0 {
            bits.put(step.extra, step.extra_bits as u32);
        }
    }

    // The tokens, encoded with the literal/length and distance codes.
    for &token in tokens {
        if is_match(token) {
            let len = match_len(token);
            let distance = match_distance(token);
            let l = bucket(&LENGTH_BASE, len);
            let lit_symbol = 257 + l;
            bits.code(litlen_codes[lit_symbol], tables.litlen[lit_symbol] as u32);
            bits.put((len - LENGTH_BASE[l] as usize) as u32, LENGTH_EXTRA[l] as u32);
            let d = bucket(&DIST_BASE, distance);
            bits.code(dist_codes[d], tables.dist[d] as u32);
            bits.put((distance - DIST_BASE[d] as usize) as u32, DIST_EXTRA[d] as u32);
        } else {
            let s = literal(token) as usize;
            bits.code(litlen_codes[s], tables.litlen[s] as u32);
        }
    }

    // The end-of-block symbol.
    bits.code(litlen_codes[256], tables.litlen[256] as u32);
}
