// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The cabinet that holds the files of a `.msi`: one folder, compressed in
//! blocks that each stand alone (MSZIP). Pure. Issue #355.

/// What one block holds before it is compressed.
const BLOCK: usize = 32 * 1024;

/// The most bytes a cabinet made here holds: its blocks are counted in 16 bits.
/// With the headers it still fits in a file of 2 GB, which is what `compound` can hold.
pub const MAX_BYTES: usize = 60_000 * BLOCK;

/// 1 January 2000 and midnight, as MS-DOS wrote them.
const DATE: u16 = 20 << 9 | 1 << 5 | 1;

/// The cabinet of `files`: a name in ASCII and the bytes of each. `None` if
/// they are more than it can hold.
pub fn write(files: &[(&str, &[u8])]) -> Option<Vec<u8>> {
    let count = u16::try_from(files.len()).ok()?;
    let mut entries = Vec::new();
    let mut whole = Vec::new();
    for (name, bytes) in files {
        if whole.len() + bytes.len() > MAX_BYTES {
            return None;
        }
        entries.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        entries.extend_from_slice(&(whole.len() as u32).to_le_bytes());
        // The folder, the date, the time, and "archive", which every new file has.
        for number in [0, DATE, 0, 0x20] {
            entries.extend_from_slice(&number.to_le_bytes());
        }
        entries.extend_from_slice(name.as_bytes());
        entries.push(0);
        whole.extend_from_slice(bytes);
    }
    let mut blocks = Vec::new();
    for block in whole.chunks(BLOCK) {
        let data = [b"CK".as_slice(), &compress::deflate::deflate(block)].concat();
        let sizes = [(data.len() as u16).to_le_bytes(), (block.len() as u16).to_le_bytes()].concat();
        blocks.extend_from_slice(&checksum(&sizes, checksum(&data, 0)).to_le_bytes());
        blocks.extend_from_slice(&sizes);
        blocks.extend_from_slice(&data);
    }

    const HEADER: usize = 36;
    const FOLDER: usize = 8;
    let mut out = b"MSCF\0\0\0\0".to_vec();
    let mut long = |number: usize| out.extend_from_slice(&(number as u32).to_le_bytes());
    long(HEADER + FOLDER + entries.len() + blocks.len());
    long(0);
    long(HEADER + FOLDER);
    long(0);
    out.extend_from_slice(&[3, 1]);
    // One folder, the files, no flags, no set of cabinets and the first of it.
    for number in [1, count, 0, 0, 0] {
        out.extend_from_slice(&number.to_le_bytes());
    }
    out.extend_from_slice(&((HEADER + FOLDER + entries.len()) as u32).to_le_bytes());
    out.extend_from_slice(&(whole.len().div_ceil(BLOCK) as u16).to_le_bytes());
    // Compressed as MSZIP.
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&entries);
    out.extend_from_slice(&blocks);
    Some(out)
}

/// The checksum of a block: its words combined, and the bytes left over as one
/// more word, the first of them highest.
pub fn checksum(bytes: &[u8], start: u32) -> u32 {
    let words = bytes.chunks_exact(4);
    let rest = words.remainder().iter().fold(0, |sum, &b| sum << 8 | u32::from(b));
    words.fold(start, |sum, w| sum ^ u32::from_le_bytes([w[0], w[1], w[2], w[3]])) ^ rest
}
