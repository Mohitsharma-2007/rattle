//! Tests of `Decoder` (#1772): every stream is decoded whole, by the old
//! decoder (`reference`), and from pieces cut in many ways, and all of them
//! must give the same bytes and the same answer.

use crate::decoder::{Decoder, Format};
use crate::inflate::WINDOW;
use crate::{Error, deflate, gunzip, gzip, inflate, reference, unzlib, zlib};

pub(crate) fn hex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}

/// The next number of a fixed sequence: the same cuts on every run.
pub(crate) fn next(seed: &mut u32) -> usize {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 8) as usize
}

pub(crate) fn noise(len: usize, seed: u32) -> Vec<u8> {
    let mut seed = seed;
    (0..len).map(|_| next(&mut seed) as u8).collect()
}

pub(crate) const TEXT: &[u8] = b"The quick brown fox jumps over the lazy dog. The quick brown fox jumps over the lazy dog. The quick brown fox jumps over the lazy dog. ";

/// 400 letters a..p, which zlib writes with dynamic codes.
pub(crate) const LETTERS: &[u8] = b"gmgbmikfkckkkiiaeldopeclpjgajgffmnclpibcoecoekbikladkncpcceijnlefllopbdhefdimealeaelkbadnhekgnljbpcmnoffipooncepnjmbkcjgoiehhgcpekopkaimkgmedkjepmajpfgjibccmhaokgjhfgkfelcnlkheoehihleellgnkejjobigbigkahkjcmlfhjiimcggmfaooahhoinfhplikangcddfafghcfdmigfjgjdcomfcdnnjfdbgifapamadlkppieonbkblaodamiplhogakphbhongajnkifgaejpnjdhieefobbkfpofkjnamehehmnpeeciimnapoogghddmdfhmmphfkhoagljakhpdbfmghmgoieoiohjl";

/// From zlib 1.3: a stored block of 40 bytes, a dynamic block of `LETTERS`,
/// each ended by the empty stored block of a sync flush, then `TEXT` as a
/// last block with the fixed codes.
const MIXED: &str = "002800d7fff02880208b6716262677d176562540612e805a36622a7d9bf116f358b25fa176bd1bb9dc77eab587000000ffff1490371204410c02dfaa91f7fa7f747b55044440a3adaf3d253133dd818bf618eb422154a4e7f3fe70f9533ecf02cac143648f2996aabd47c642de0cc55f423ea0314e9d8a77d8b3227ebb837c13fd1243d7d94cf138f712bc539b2983af214e34be4a6c834d0d134de1c2a9345e36b762aed2498ed8e7fa29c132b04b2cdc1b555b6017ccd647ecca1346914840d450a85d253408b7056926849ebac0410355de39efbc7c054bd07e65ab9067cf76be63265d14383e1c3267967d2fe55632069a8dade798f1db32f091ab1a519358f799a42d6805a41d3d69b5fedfb1be16f5030000ffff0bc94855282ccd4cce56482aca2fcf5348cbaf50c82acd2d2856c82f4b2d5228014ae72456552aa4e4a7eb2984d04c3100";
const MIXED_STORED: &str = "f02880208b6716262677d176562540612e805a36622a7d9bf116f358b25fa176bd1bb9dc77eab587";

/// From zlib 1.3 with `Z_FIXED`: `TEXT` in one block with the fixed codes.
const FIXED: &str = "0bc94855282ccd4cce56482aca2fcf5348cbaf50c82acd2d2856c82f4b2d5228014ae72456552aa4e4a7eb2984d04c3100";

/// From zlib 1.3, level 9: 200 of `LETTERS`, then `TEXT`.
const ZLIB_9: &str = "78dab58dd94d05300c045b490554430389633bbecd83c7553d6902693e56dad12e07af102303331399e8bb1ac15b792a1345de2c0b0a2fb6c47c6e4b6800144d4772af5efb206d099c8e77c1d6dc79d0385d5743641149572560a7c632502ec173181aaddaa68471e036c58ea94dacf712e2cc32d6436c840ee976b0f0c87144774e43d55ac2177b3d38de9e0236d6a3be72507d0f7d46bf8ffac4c7f8b8b5cfdf9fb18b5fc6ffc97f2bab8234";

/// From Python's gzip: `TEXT` in a member with a file name.
const GZIP_NAME: &str = "1f8b08080100000002ff6e616d652e747874000bc94855282ccd4cce56482aca2fcf5348cbaf50c82acd2d2856c82f4b2d5228014ae72456552aa4e4a7eb2984d04c310058001e0087000000";

/// `TEXT` in a member with every header field: a time, an extra field, a
/// name, a comment and the header's CRC (zlib's `crc32` of the 36 bytes
/// before it). gzip itself reads it.
const GZIP_ALL: &str = "1f8b081e7856341202030500657874726166696c652e747874006120636f6d6d656e7400ad230bc94855282ccd4cce56482aca2fcf5348cbaf50c82acd2d2856c82f4b2d5228014ae72456552aa4e4a7eb2984d04c310058001e0087000000";

/// From zlib 1.3: "hello hello hello, " up to a sync flush, then the rest
/// of "hello hello hello, hello again, hello".
const SYNC_START: &str = "ca48cdc9c957c840903a0a00000000ffff";
const SYNC_REST: &str = "837012d31333f3a01c00";

/// 100 000 zero bytes in 114, from zlib.
fn zeros() -> Vec<u8> {
    hex(&format!("edc13101000000c2a0f54f6d0d0fa0{}805703", "00".repeat(96)))
}

fn mixed_output() -> Vec<u8> {
    [hex(MIXED_STORED).as_slice(), LETTERS, TEXT].concat()
}

/// What the whole-buffer function of main answered, before #1772.
fn before(format: Format, data: &[u8], max: usize) -> Result<Vec<u8>, Error> {
    match format {
        Format::Deflate => reference::inflate(data, max),
        Format::Zlib => reference::unzlib(data, max),
        Format::Gzip => reference::gunzip(data, max),
    }
}

fn whole(format: Format, data: &[u8], max: usize) -> Result<Vec<u8>, Error> {
    match format {
        Format::Deflate => inflate(data, max),
        Format::Zlib => unzlib(data, max),
        Format::Gzip => gunzip(data, max),
    }
}

/// Feeds `pieces` in turn, with an output buffer of `room` bytes, taking
/// all the output after each. Returns the bytes given and the answer of
/// `finish`, or the error of `feed`. It checks on the way what holds for
/// every call: something is taken or written, and an error repeats.
fn drive(format: Format, max: usize, pieces: &[&[u8]], room: usize) -> (Vec<u8>, Result<(), Error>) {
    let mut decoder = Decoder::new(format, max);
    let mut given = Vec::new();
    let mut buffer = vec![0u8; room];
    for piece in pieces {
        let mut rest = *piece;
        loop {
            match decoder.feed(rest, &mut buffer) {
                Ok((used, written)) => {
                    assert!(used <= rest.len() && written <= room);
                    assert!(used > 0 || written > 0 || rest.is_empty(), "a call that did nothing");
                    given.extend_from_slice(&buffer[..written]);
                    rest = &rest[used..];
                    if rest.is_empty() && written < room {
                        break;
                    }
                }
                Err(error) => {
                    assert_eq!(decoder.feed(rest, &mut buffer), Err(error), "an error repeats");
                    assert_eq!(decoder.feed(&[], &mut buffer), Err(error));
                    assert_eq!(decoder.finish(), Err(error));
                    assert!(!decoder.is_done());
                    return (given, Err(error));
                }
            }
        }
    }
    let done = decoder.is_done();
    let answer = decoder.finish();
    assert_eq!(done, answer.is_ok(), "is_done says what finish will");
    assert_eq!(decoder.finish(), answer, "finish repeats");
    if let Err(error) = answer {
        assert_eq!(decoder.feed(&[], &mut buffer), Err(error), "nothing is read after a refused end");
    }
    (given, answer)
}

/// `data` cut into pieces of the lengths that `lengths` gives in turn.
pub(crate) fn cut(data: &[u8], mut lengths: impl FnMut() -> usize) -> Vec<&[u8]> {
    let mut pieces = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        let (piece, after) = rest.split_at(lengths().min(rest.len()));
        pieces.push(piece);
        rest = after;
    }
    pieces
}

/// The ways one stream is cut: all at once, one byte at a time, pieces of
/// random lengths (some of them empty) from a fixed seed, and with
/// `every_split` each cut in two. Each with an output buffer.
fn cuts(data: &[u8], every_split: bool) -> Vec<(Vec<&[u8]>, usize)> {
    let mut seed = data.len() as u32 + 1772;
    let mut all = vec![
        (vec![data], 1 << 16),
        (vec![data], 1),
        (vec![data], 7),
        (cut(data, || 1), 1 << 16),
        (cut(data, || 1), 1),
        (cut(data, || next(&mut seed) % 4), 3),
        (cut(data, || next(&mut seed) % 40), 1 << 16),
        (cut(data, || next(&mut seed) % 300), 1 + next(&mut seed) % 50),
    ];
    if every_split {
        for at in 0..=data.len() {
            all.push((vec![&data[..at], &data[at..]], 1 << 16));
        }
    }
    all
}

/// Holds one stream to the contract: the whole-buffer function answers as
/// it did before #1772, and every cut gives the same bytes and the same
/// answer. On an error the bytes given before it are the same for every
/// cut too. Returns the answer.
pub(crate) fn judge(format: Format, data: &[u8], max: usize, every_split: bool) -> Result<Vec<u8>, Error> {
    let want = before(format, data, max);
    assert_eq!(whole(format, data, max), want, "{format:?}, {} bytes, limit {max}: the whole-buffer answer changed", data.len());
    let mut first: Option<Vec<u8>> = None;
    for (number, (pieces, room)) in cuts(data, every_split).iter().enumerate() {
        let (given, answer) = drive(format, max, pieces, *room);
        let what = format!("{format:?}, {} bytes, limit {max}, cut {number}", data.len());
        assert!(given.len() <= max, "{what}: more than the limit was given");
        match &want {
            Ok(bytes) => {
                assert_eq!(answer, Ok(()), "{what}");
                assert_eq!(&given, bytes, "{what}");
            }
            Err(error) => {
                assert_eq!(answer, Err(*error), "{what}");
                assert_eq!(&given, first.get_or_insert(given.clone()), "{what}: the bytes before the error");
            }
        }
    }
    want
}

/// Good streams of every kind, each with its output.
fn streams() -> Vec<(&'static str, Format, Vec<u8>, Vec<u8>)> {
    let random = noise(300, 9);
    let members = [gzip(TEXT), gzip(b""), gzip(&random), hex(GZIP_NAME), hex(GZIP_ALL)].concat();
    let members_output = [TEXT, &random, TEXT, TEXT].concat();
    let list = vec![
        ("empty", Format::Deflate, deflate(b""), Vec::new()),
        ("one byte", Format::Deflate, deflate(b"a"), b"a".to_vec()),
        ("fixed", Format::Deflate, hex(FIXED), TEXT.to_vec()),
        ("dynamic", Format::Deflate, deflate(LETTERS), LETTERS.to_vec()),
        ("stored", Format::Deflate, deflate(&random), random.clone()),
        ("a stored block from zlib", Format::Deflate, hex("010700f8ff73746f72656421"), b"stored!".to_vec()),
        ("three kinds of block", Format::Deflate, hex(MIXED), mixed_output()),
        ("a sync flush", Format::Deflate, hex(&format!("{SYNC_START}{SYNC_REST}")), b"hello hello hello, hello again, hello".to_vec()),
        ("zlib", Format::Zlib, zlib(LETTERS), LETTERS.to_vec()),
        ("zlib of nothing", Format::Zlib, zlib(b""), Vec::new()),
        ("zlib from zlib", Format::Zlib, hex(ZLIB_9), [&LETTERS[..200], TEXT].concat()),
        ("gzip", Format::Gzip, gzip(TEXT), TEXT.to_vec()),
        ("gzip of nothing", Format::Gzip, gzip(b""), Vec::new()),
        ("gzip with a name", Format::Gzip, hex(GZIP_NAME), TEXT.to_vec()),
        ("gzip with every field", Format::Gzip, hex(GZIP_ALL), TEXT.to_vec()),
        ("several members", Format::Gzip, members, members_output),
    ];
    // The corpus has what it says: each kind of block starts a stream.
    let kind = |name: &str| (list.iter().find(|s| s.0 == name).unwrap().2[0] >> 1) & 3;
    assert_eq!((kind("stored"), kind("fixed"), kind("dynamic")), (0, 1, 2));
    list
}

#[test]
fn every_split_of_a_good_stream_gives_the_bytes_of_the_whole() {
    for (name, format, data, output) in streams() {
        assert_eq!(judge(format, &data, output.len(), true), Ok(output), "{name}");
    }
}

#[test]
fn the_limit_is_kept_exactly_for_every_split() {
    for (name, format, data, output) in streams() {
        // One more than the output, exactly the output, then one less, half and nothing.
        assert_eq!(judge(format, &data, output.len() + 1, false).as_ref(), Ok(&output), "{name}");
        assert_eq!(judge(format, &data, usize::MAX, false).as_ref(), Ok(&output), "{name}");
        if !output.is_empty() {
            for max in [output.len() - 1, output.len() / 2, 0] {
                assert_eq!(judge(format, &data, max, true), Err(Error::TooLarge), "{name} with limit {max}");
            }
        }
    }
}

#[test]
fn the_limit_covers_all_gzip_members_together_for_every_split() {
    let members = [gzip(b"abcdef"), gzip(b"ghij")].concat();
    assert_eq!(judge(Format::Gzip, &members, 10, true), Ok(b"abcdefghij".to_vec()));
    assert_eq!(judge(Format::Gzip, &members, 9, true), Err(Error::TooLarge));
    // The bytes up to the limit were given before the next one passed it.
    let (given, answer) = drive(Format::Gzip, 9, &cut(&members, || 1), 1);
    assert_eq!((given.as_slice(), answer), (&b"abcdefghi"[..], Err(Error::TooLarge)));
}

#[test]
fn a_stream_cut_short_is_truncated_for_every_split() {
    for (name, format, data, output) in streams() {
        for end in 0..data.len() {
            let answer = judge(format, &data[..end], output.len(), data.len() <= 100);
            // A series of members cut between two of them is a shorter series.
            if format == Format::Gzip && answer.is_ok() {
                assert!(name == "several members" && end > 0, "{name} cut at {end}");
            } else if name == "several members" && answer == Err(Error::Trailing) {
                // One byte of the next member's magic number.
                assert_eq!(data[end - 1], 0x1F, "{name} cut at {end}");
            } else {
                assert_eq!(answer, Err(Error::Truncated), "{name} cut at {end}");
            }
        }
    }
}

#[test]
fn a_stream_cut_short_under_a_small_limit_answers_the_same_for_every_split() {
    // Whether the cut or the limit is met first depends on the stream, not
    // on the pieces: `judge` holds each to the old whole-buffer answer.
    for (_, format, data, output) in streams() {
        for end in 0..data.len() {
            for max in [output.len() / 2, 0] {
                let answer = judge(format, &data[..end], max, false);
                assert!(answer.is_err() || answer.is_ok_and(|bytes| bytes.len() < output.len()));
            }
        }
    }
}

#[test]
fn a_changed_byte_gives_the_same_answer_for_every_split() {
    let mut refused = [0usize; 7];
    for (_, format, data, output) in streams() {
        for at in 0..data.len() {
            for change in [0x01, 0x80, 0xFF] {
                let mut broken = data.clone();
                broken[at] ^= change;
                // Room for a stream that now says more than it did.
                if let Err(error) = judge(format, &broken, output.len() + 300, false) {
                    refused[error as usize] += 1;
                }
            }
        }
    }
    // Every kind of error was met on the way.
    assert!(refused.iter().all(|&n| n > 0), "{refused:?}");
}

#[test]
fn bytes_after_the_end_are_refused_for_every_split() {
    for (name, format, data, output) in streams() {
        for tail in [&[0u8][..], &[0x1F], &[0x1F, 0x8B], &[0x1F, 0x8C, 0, 0], &[0, 0, 0xFF, 0xFF], &hex(GZIP_NAME)[..10]] {
            let longer = [data.as_slice(), tail].concat();
            let answer = judge(format, &longer, output.len(), true);
            // Two bytes of magic number start a gzip member, which then stops
            // or has a broken header; anything else is trailing garbage.
            let want = match (format, tail.len()) {
                (Format::Gzip, 2 | 10) => Error::Truncated,
                _ => Error::Trailing,
            };
            assert_eq!(answer, Err(want), "{name} and {tail:02x?}");
        }
    }
}

#[test]
fn broken_streams_are_refused_the_same_for_every_split() {
    let cases: [(Format, &str, Error); 21] = [
        // Block type 11 is reserved.
        (Format::Deflate, "07", Error::Invalid),
        // A stored length whose complement is wrong.
        (Format::Deflate, "010700f9ff73746f72656421", Error::Invalid),
        // A fixed block whose first code is a distance back from nothing.
        (Format::Deflate, "030200", Error::Distance),
        // "a", then a repeat from two back, where there is one byte.
        (Format::Deflate, "4b044200", Error::Distance),
        // The fixed code 286 names no length, and distance code 30 no distance.
        (Format::Deflate, "1b030000", Error::Invalid),
        (Format::Deflate, "4b043e0000", Error::Invalid),
        // A dynamic block that says 288 literal/length codes and 32
        // distance codes, which is known when its three counts are read.
        (Format::Deflate, "fdff", Error::Truncated),
        (Format::Deflate, "fdffff", Error::Invalid),
        // A dynamic block whose code length code has four codes of one bit.
        (Format::Deflate, "05009204", Error::Invalid),
        // A dynamic block whose lengths are two runs of 138 zeros for 258
        // codes, and one whose 258 lengths are all zero: no end of block.
        (Format::Deflate, "050080e4ff1f", Error::Invalid),
        (Format::Deflate, "050080e47f1b", Error::Invalid),
        // Code 286 and distance code 30 again, with bytes after them, so
        // that the reader with eight bytes ahead of it meets them.
        (Format::Deflate, "1b03000000000000000000000000000000000000000000000000", Error::Invalid),
        (Format::Deflate, "4b043e000000000000000000000000000000000000000000000000", Error::Invalid),
        // A zlib header that is not a multiple of 31, another method, a
        // window over 32 KiB, a preset dictionary.
        (Format::Zlib, "789d030000000001", Error::Header),
        (Format::Zlib, "7709030000000001", Error::Header),
        (Format::Zlib, "881c030000000001", Error::Header),
        (Format::Zlib, "7820030000000001", Error::Header),
        // A wrong Adler-32, and one byte of a header.
        (Format::Zlib, "789c030000000002", Error::Check),
        (Format::Zlib, "78", Error::Truncated),
        // Not gzip, and a reserved flag.
        (Format::Gzip, "1f8c08000000000000ff03000000000000000000", Error::Header),
        (Format::Gzip, "1f8b08200000000000ff03000000000000000000", Error::Header),
    ];
    for (format, stream, want) in cases {
        assert_eq!(judge(format, &hex(stream), 100, true), Err(want), "{stream}");
    }
}

#[test]
fn the_codes_a_dynamic_block_may_not_have_are_refused_the_same_for_every_split() {
    // The first code length is symbol 16, a repeat of a length before it:
    // there is none, and that is said before its two extra bits are read,
    // so a stream that ends right after the symbol is `Invalid` already.
    // HLIT 0, HDIST 0, HCLEN 6: ten code length code lengths, of which
    // only those of 16 and 17 are not zero: one bit each. Symbol 16 is then
    // the last bit of the sixth byte, with nothing after it.
    let stream = hex("05c012000000");
    assert_eq!(judge(Format::Deflate, &stream, 100, true), Err(Error::Invalid));
    assert_eq!(judge(Format::Deflate, &stream[..5], 100, true), Err(Error::Truncated));
}

#[test]
fn a_code_that_is_not_in_its_table_is_refused_the_same_for_every_split() {
    // A dynamic block with three literal/length codes ("a" in one bit, the
    // end of the block and length 3 in two) and one distance code of one
    // bit, 0: the other half of the distance code's space names nothing.
    // "a", a repeat of three from one back, the end.
    assert_eq!(judge(Format::Deflate, &hex("0dc081000000008020d6fc253e0b"), 100, true), Ok(b"aaaa".to_vec()));
    // "a", length 3, then fifteen 1 bits where a distance code should be:
    // refused when the fifteenth has been read, and not before.
    let stream = hex("0dc081000000008020d6fc253effff01");
    assert_eq!(judge(Format::Deflate, &stream, 100, true), Err(Error::Invalid));
    for end in 0..stream.len() {
        assert_eq!(judge(Format::Deflate, &stream[..end], 100, false), Err(Error::Truncated), "cut at {end}");
    }
    // With bytes after it, for the reader that looks eight bytes ahead.
    let longer = [stream.as_slice(), &[0u8; 24]].concat();
    assert_eq!(judge(Format::Deflate, &longer, 100, true), Err(Error::Invalid));
}

#[test]
fn a_gzip_trailer_or_header_that_is_wrong_is_refused_the_same_for_every_split() {
    let member = gzip(TEXT);
    let n = member.len();
    for (at, want) in [(n - 8, Error::Check), (n - 5, Error::Check), (n - 4, Error::Check), (n - 1, Error::Check), (2, Error::Header)] {
        let mut broken = member.clone();
        broken[at] ^= 1;
        assert_eq!(judge(Format::Gzip, &broken, 1_000, true), Err(want), "byte {at}");
    }
    // The header's own CRC, and each field it covers. (The two bytes left
    // out are the length of the extra field, which moves everything after.)
    let all = hex(GZIP_ALL);
    for at in (4..10).chain(12..38) {
        let mut broken = all.clone();
        broken[at] ^= 1;
        assert_eq!(judge(Format::Gzip, &broken, 1_000, true), Err(Error::Check), "byte {at}");
    }
    // The second member's trailer.
    let mut two = [gzip(b"first"), gzip(b"second")].concat();
    let n = two.len();
    two[n - 8] ^= 1;
    assert_eq!(judge(Format::Gzip, &two, 1_000, true), Err(Error::Check));
}

#[test]
fn bytes_are_given_before_a_wrong_checksum_is_found() {
    // What the module doc warns of: the whole-buffer function gives nothing,
    // the decoder has given every byte by the time the trailer is wrong.
    let mut member = gzip(TEXT);
    let n = member.len();
    member[n - 8] ^= 1;
    assert_eq!(gunzip(&member, 1_000), Err(Error::Check));
    let mut decoder = Decoder::new(Format::Gzip, 1_000);
    let mut buffer = [0u8; 1_000];
    let (used, written) = decoder.feed(&member, &mut buffer).unwrap();
    assert_eq!((used, &buffer[..written]), (n, TEXT));
    assert!(!decoder.is_done());
    assert_eq!(decoder.feed(&[], &mut buffer), Err(Error::Check));
    assert_eq!(decoder.finish(), Err(Error::Check));
    // The same for zlib's Adler-32.
    let mut stream = zlib(TEXT);
    let n = stream.len();
    stream[n - 1] ^= 1;
    let (given, answer) = drive(Format::Zlib, 1_000, &[&stream], 1_000);
    assert_eq!((given.as_slice(), answer), (TEXT, Err(Error::Check)));
}

#[test]
fn an_error_comes_after_the_bytes_before_it_and_then_repeats() {
    // "ab" as literals, then a distance of three: one too far.
    let stream = hex("4b4c022200");
    assert_eq!(inflate(&stream, 100), Err(Error::Distance));
    let mut decoder = Decoder::new(Format::Deflate, 100);
    let mut buffer = [0u8; 10];
    // The call that wrote the two bytes does not fail. It read as far as
    // the distance, in the fourth byte.
    assert_eq!(decoder.feed(&stream, &mut buffer), Ok((4, 2)));
    assert_eq!(&buffer[..2], b"ab");
    for _ in 0..3 {
        assert_eq!(decoder.feed(b"more", &mut buffer), Err(Error::Distance));
        assert_eq!(decoder.feed(&[], &mut buffer), Err(Error::Distance));
        assert_eq!(decoder.finish(), Err(Error::Distance));
    }
    assert!(!decoder.is_done() && !decoder.between_blocks());
    // With no room, the error waits until the bytes have been taken.
    let mut decoder = Decoder::new(Format::Deflate, 100);
    assert_eq!(decoder.feed(&stream, &mut []), Ok((4, 0)));
    assert_eq!(decoder.feed(&[], &mut []), Ok((0, 0)));
    assert_eq!(decoder.feed(&[], &mut buffer[..1]), Ok((0, 1)));
    assert_eq!(decoder.feed(&[], &mut buffer[..1]), Ok((0, 1)));
    assert_eq!(decoder.feed(&[], &mut buffer[..1]), Err(Error::Distance));
}

#[test]
fn a_stream_that_stops_in_the_middle_is_not_a_finished_one() {
    let stream = hex(ZLIB_9);
    for end in 0..stream.len() {
        let mut decoder = Decoder::new(Format::Zlib, 1_000);
        let mut buffer = [0u8; 1_000];
        assert_eq!(decoder.feed(&stream[..end], &mut buffer).map(|(used, _)| used), Ok(end));
        assert!(!decoder.is_done(), "cut at {end}");
        assert_eq!(decoder.finish(), Err(Error::Truncated), "cut at {end}");
        // The rest does not mend it.
        assert_eq!(decoder.feed(&stream[end..], &mut buffer), Err(Error::Truncated));
    }
    // All of the stream read, and output not taken yet: not done either.
    let mut decoder = Decoder::new(Format::Deflate, 1_000);
    let fixed = deflate(&TEXT[..60]);
    assert_eq!(decoder.feed(&fixed, &mut [0u8; 10]), Ok((fixed.len(), 10)));
    assert!(!decoder.is_done());
    assert_eq!(decoder.finish(), Err(Error::Truncated));
    // One byte of a gzip magic number after a member is not a member.
    let mut decoder = Decoder::new(Format::Gzip, 1_000);
    let mut buffer = [0u8; 1_000];
    let member = gzip(b"x");
    assert_eq!(decoder.feed(&member, &mut buffer), Ok((member.len(), 1)));
    assert!(decoder.is_done());
    assert_eq!(decoder.feed(&[0x1F], &mut buffer), Ok((1, 0)));
    assert!(!decoder.is_done());
    assert_eq!(decoder.finish(), Err(Error::Trailing));
    // No member at all is not a gzip file.
    assert_eq!(Decoder::new(Format::Gzip, 10).finish(), Err(Error::Truncated));
    assert_eq!(Decoder::new(Format::Zlib, 10).finish(), Err(Error::Truncated));
    assert_eq!(Decoder::new(Format::Deflate, 10).finish(), Err(Error::Truncated));
}

#[test]
fn the_caller_learns_where_a_stream_ends() {
    for (format, stream) in [(Format::Deflate, deflate(TEXT)), (Format::Zlib, zlib(TEXT))] {
        let longer = [stream.as_slice(), b"what follows"].concat();
        let mut decoder = Decoder::new(format, 1_000);
        let mut buffer = [0u8; 1_000];
        // The call that reaches the end stops there.
        assert_eq!(decoder.feed(&longer, &mut buffer), Ok((stream.len(), TEXT.len())));
        assert!(decoder.is_done());
        // Nothing more to take, and no harm in asking.
        assert_eq!(decoder.feed(&[], &mut buffer), Ok((0, 0)));
        assert!(decoder.is_done());
        // A caller that goes on feeding is told that the bytes are not the stream's.
        assert_eq!(decoder.feed(&longer[stream.len()..], &mut buffer), Err(Error::Trailing));
        assert_eq!(decoder.finish(), Err(Error::Trailing));
        // With a small buffer the end is found by the call that takes the last output.
        let mut decoder = Decoder::new(format, 1_000);
        let (mut used, mut given) = (0, 0);
        while !decoder.is_done() {
            let (u, w) = decoder.feed(&longer[used..], &mut buffer[..50]).unwrap();
            assert!(u > 0 || w > 0, "a call that did nothing");
            used += u;
            given += w;
        }
        assert_eq!((used, given), (stream.len(), TEXT.len()));
    }
    // gzip goes on to the next member, so it takes all it is given.
    let two = [gzip(b"one"), gzip(b"two")].concat();
    let mut decoder = Decoder::new(Format::Gzip, 100);
    let mut buffer = [0u8; 100];
    assert_eq!(decoder.feed(&two, &mut buffer), Ok((two.len(), 6)));
    assert!(decoder.is_done());
}

#[test]
fn no_more_than_a_window_of_output_waits_inside() {
    // 114 bytes that are 100 000: fed at once, with nowhere to put output.
    let packed = zeros();
    let mut decoder = Decoder::new(Format::Deflate, usize::MAX);
    let (used, written) = decoder.feed(&packed, &mut []).unwrap();
    assert_eq!(written, 0);
    assert!(used < packed.len(), "the decoder stopped reading at {used}");
    // More calls with no room take nothing more.
    assert_eq!(decoder.feed(&packed[used..], &mut []), Ok((0, 0)));
    // What waits is one window, whatever the stream goes on to say.
    let mut buffer = vec![0u8; 3 * WINDOW];
    assert_eq!(decoder.feed(&[], &mut buffer[..WINDOW]), Ok((0, WINDOW)));
    // The same where the window fills in the middle of a repeat.
    let text = TEXT.repeat(600);
    let packed_text = deflate(&text);
    let mut decoder = Decoder::new(Format::Deflate, usize::MAX);
    let (used, _) = decoder.feed(&packed_text, &mut []).unwrap();
    assert!(used < packed_text.len());
    // (With more room than a window, the call would go on decoding from
    // the bits it has already taken.)
    assert_eq!(decoder.feed(&[], &mut buffer[..WINDOW]), Ok((0, WINDOW)));
    assert!(buffer[..WINDOW] == text[..WINDOW]);
    assert_eq!(decoder.feed(&packed_text[used..], &mut []), Ok((0, 0)));
    // A caller with a small buffer gets small pieces, and all of them.
    let mut decoder = Decoder::new(Format::Deflate, usize::MAX);
    let (mut rest, mut total) = (packed.as_slice(), 0);
    while !decoder.is_done() {
        let (used, written) = decoder.feed(rest, &mut buffer[..1_000]).unwrap();
        assert!(used > 0 || written > 0, "a call that did nothing");
        assert!(buffer[..written].iter().all(|&b| b == 0));
        rest = &rest[used..];
        total += written;
    }
    assert_eq!(total, 100_000);
    assert_eq!(decoder.finish(), Ok(()));
}

#[test]
fn a_long_stream_comes_back_through_small_pieces() {
    // Longer than the window, so the ring wraps: repeats that reach back
    // 32 KiB, text and stored blocks of noise.
    let far: Vec<u8> = [noise(WINDOW - 100, 1), noise(WINDOW - 100, 1), noise(500, 2)].concat();
    let text = TEXT.repeat(600);
    let random = noise(70_000, 4);
    for (number, data) in [far, text, random].iter().enumerate() {
        let mut seed = 5;
        for (format, packed) in [(Format::Deflate, deflate(data)), (Format::Zlib, zlib(data)), (Format::Gzip, gzip(data))] {
            assert_eq!(whole(format, &packed, data.len()).as_ref(), Ok(data), "stream {number}");
            assert_eq!(before(format, &packed, data.len()).as_ref(), Ok(data));
            for room in [1 << 16, 1_000, WINDOW + 1] {
                let (given, answer) = drive(format, data.len(), &cut(&packed, || next(&mut seed) % 5_000), room);
                assert_eq!(answer, Ok(()), "stream {number}");
                assert!(&given == data, "stream {number} with room {room}");
            }
            assert_eq!(whole(format, &packed, data.len() - 1), Err(Error::TooLarge));
            assert_eq!(drive(format, data.len() - 1, &cut(&packed, || 777), 4_096).1, Err(Error::TooLarge));
        }
    }
}

#[test]
fn a_stored_block_over_the_limit_is_read_to_its_end_before_it_is_refused() {
    // Seven stored bytes with a limit of six. The old reader found the
    // block cut short before it looked at the limit, so every cut is
    // `Truncated` and only the whole block is `TooLarge`: the decoder
    // must not say `TooLarge` when the length comes.
    let stream = hex("010700f8ff73746f72656421");
    for end in 0..stream.len() {
        assert_eq!(judge(Format::Deflate, &stream[..end], 6, true), Err(Error::Truncated), "cut at {end}");
    }
    assert_eq!(judge(Format::Deflate, &stream, 6, true), Err(Error::TooLarge));
    // No byte of the block is given, and bytes after it are not looked at.
    let longer = [stream.as_slice(), b"after"].concat();
    assert_eq!(drive(Format::Deflate, 6, &[&longer], 100), (Vec::new(), Err(Error::TooLarge)));
    // A block of the limit's size is taken.
    assert_eq!(judge(Format::Deflate, &stream, 7, true), Ok(b"stored!".to_vec()));
    // After a block that fits, the limit is what is left.
    let two = hex("000300fcff616263010300fcff646566");
    assert_eq!(judge(Format::Deflate, &two, 6, true), Ok(b"abcdef".to_vec()));
    assert_eq!(judge(Format::Deflate, &two, 5, true), Err(Error::TooLarge));
    assert_eq!(judge(Format::Deflate, &two[..two.len() - 1], 5, true), Err(Error::Truncated));
}

#[test]
fn a_distance_reaches_the_window_and_not_the_member_before() {
    // Two members with the same DEFLATE stream, which repeats its first
    // byte: in the second member the repeat reaches that member's own.
    let two = [gzip(b"aaaa"), gzip(b"aaaa")].concat();
    assert_eq!(judge(Format::Gzip, &two, 8, true), Ok(b"aaaaaaaa".to_vec()));
    // A second member that starts with a repeat reaches into nothing,
    // though the first member's bytes are still in the window.
    let mut reach = gzip(b"aaaa");
    reach.extend_from_slice(&hex("1f8b08000000000000ff"));
    reach.extend_from_slice(&[0x03, 0x02, 0x00]);
    assert_eq!(judge(Format::Gzip, &reach, 100, true), Err(Error::Distance));
    // A repeat from exactly as far back as there are bytes, and one more.
    assert_eq!(judge(Format::Deflate, &hex("4b4c024200"), 100, true), Ok(b"ababa".to_vec()));
    assert_eq!(judge(Format::Deflate, &hex("4b4c022200"), 100, true), Err(Error::Distance));
    // The same with bytes after them, so that the reader with eight bytes
    // ahead of it meets them too (see `Inflater::fast`).
    assert_eq!(judge(Format::Deflate, &hex("4b4c0242000000000000000000"), 100, true), Err(Error::Trailing));
    assert_eq!(judge(Format::Deflate, &hex("4b4c0222000000000000000000"), 100, true), Err(Error::Distance));
    // And a limit met by a repeat and by a literal there.
    assert_eq!(judge(Format::Deflate, &hex("4b4c0242000000000000000000"), 4, true), Err(Error::TooLarge));
    assert_eq!(judge(Format::Deflate, &hex("4b4c0242000000000000000000"), 1, true), Err(Error::TooLarge));
}

#[test]
fn between_blocks_tells_the_end_of_a_sync_flush() {
    let (start, rest) = (hex(SYNC_START), hex(SYNC_REST));
    let mut decoder = Decoder::new(Format::Deflate, 100);
    let mut buffer = [0u8; 100];
    assert!(decoder.between_blocks(), "before the first block");
    // Inside the flushed part, and inside its empty stored block: not yet.
    for end in 1..start.len() {
        let mut decoder = Decoder::new(Format::Deflate, 100);
        decoder.feed(&start[..end], &mut buffer).unwrap();
        assert!(!decoder.between_blocks(), "after {end} bytes");
    }
    assert_eq!(decoder.feed(&start, &mut buffer), Ok((start.len(), 19)));
    assert_eq!(&buffer[..19], b"hello hello hello, ");
    assert!(decoder.between_blocks());
    // The stream is open: this is not its end.
    assert!(!decoder.is_done());
    // It goes on, with the window kept: the rest repeats from the start.
    assert_eq!(decoder.feed(&rest, &mut buffer), Ok((rest.len(), 18)));
    assert_eq!(&buffer[..18], b"hello again, hello");
    assert!(decoder.is_done() && !decoder.between_blocks());
    // Output that waits is not between blocks yet.
    let mut decoder = Decoder::new(Format::Deflate, 100);
    assert_eq!(decoder.feed(&start, &mut buffer[..5]), Ok((start.len(), 5)));
    assert!(!decoder.between_blocks());
    assert_eq!(decoder.feed(&[], &mut buffer), Ok((0, 14)));
    assert!(decoder.between_blocks());
    // Not before a zlib or gzip header, and not after an error.
    assert!(!Decoder::new(Format::Zlib, 1).between_blocks() && !Decoder::new(Format::Gzip, 1).between_blocks());
    let mut decoder = Decoder::new(Format::Deflate, 100);
    assert_eq!(decoder.feed(&start, &mut buffer), Ok((start.len(), 19)));
    assert_eq!(decoder.finish(), Err(Error::Truncated));
    assert!(!decoder.between_blocks());
    // A block that ends two bits before the end of a byte: four literals
    // of nine bits, not the last block. The two bits belong to the next
    // block, so a message does not end here.
    let mut decoder = Decoder::new(Format::Deflate, 100);
    let open = hex("3a71e2c409c000");
    assert_eq!(decoder.feed(&open[..6], &mut buffer), Ok((6, 4)));
    assert!(!decoder.between_blocks() && !decoder.is_done());
    assert_eq!(decoder.feed(&open[6..], &mut buffer), Ok((1, 0)));
    assert!(decoder.is_done());
}

#[test]
fn a_short_answer_does_not_keep_the_room_of_a_long_one() {
    // ws gives the vector it gets to its caller as the message, so a
    // message of one byte must not hold a window's worth of memory.
    for (format, packed) in [(Format::Deflate, deflate(b"a")), (Format::Zlib, zlib(b"a")), (Format::Gzip, gzip(b"a"))] {
        let out = whole(format, &packed, 1 << 20).unwrap();
        assert!(out.capacity() <= 66, "{format:?}: {} bytes kept for one", out.capacity());
    }
    // Nor when the input is long and says little: 3 000 empty stored
    // blocks, then "a".
    let mut long = [0u8, 0, 0, 0xFF, 0xFF].repeat(3_000);
    long.extend_from_slice(&hex("4b0400"));
    assert_eq!(judge(Format::Deflate, &long, 1 << 20, false), Ok(b"a".to_vec()));
    assert!(inflate(&long, 1 << 20).unwrap().capacity() <= 66);
    // And the limit bounds the room from the start.
    assert!(inflate(&deflate(b"abc"), 3).unwrap().capacity() <= 66);
}
