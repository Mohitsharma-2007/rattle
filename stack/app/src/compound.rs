// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The compound file that a `.msi` is: named streams in one file, laid out like
//! a small disk (MS-CFB, version 3). Pure. Issue #355.
//!
//! The file is a header and sectors of 512 bytes. A table (the FAT) gives for
//! each sector the next one of its stream. Streams under 4096 bytes share one
//! stream, in pieces of 64 bytes with a table of their own.

const SECTOR: usize = 512;
const PIECE: usize = 64;
/// A stream of this size or more has sectors of its own.
const LARGE: usize = 4096;
/// How many of the FAT's sectors the header names.
const NAMED: usize = 109;

const FREE: u32 = 0xffff_ffff;
const END: u32 = 0xffff_fffe;
const FAT: u32 = 0xffff_fffd;
const MORE: u32 = 0xffff_fffc;

/// Appends `bytes` to `out` in units of `unit` bytes, chained in `table`, and
/// gives the first unit.
fn chain(out: &mut Vec<u8>, table: &mut Vec<u32>, unit: usize, bytes: &[u8]) -> u32 {
    if bytes.is_empty() {
        return END;
    }
    let first = table.len() as u32;
    out.extend_from_slice(bytes);
    out.resize(out.len().next_multiple_of(unit), 0);
    let count = bytes.len().div_ceil(unit) as u32;
    table.extend((1..count).map(|n| first + n));
    table.push(END);
    first
}

fn bytes(numbers: &[u32]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
}

/// The file with `streams`, whose names have 1 to 31 UTF-16 units and differ in
/// more than the case of ASCII letters. `class` says what kind of file it is.
pub fn write(class: &[u8; 16], streams: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut streams: Vec<(Vec<u16>, &[u8])> = streams.iter().map(|(name, bytes)| (name.encode_utf16().collect(), &bytes[..])).collect();
    // The order of the format: a shorter name first, then by its units in capitals.
    streams.sort_by_key(|(name, _)| {
        let capital = |&unit: &u16| if (97..123).contains(&unit) { unit - 32 } else { unit };
        (name.len(), name.iter().map(capital).collect::<Vec<u16>>())
    });

    let (mut sectors, mut fat) = (Vec::new(), Vec::new());
    let (mut small, mut small_table) = (Vec::new(), Vec::new());
    let mut starts = Vec::new();
    for (_, stream) in &streams {
        starts.push(if stream.len() < LARGE {
            chain(&mut small, &mut small_table, PIECE, stream)
        } else {
            chain(&mut sectors, &mut fat, SECTOR, stream)
        });
    }
    let small_start = chain(&mut sectors, &mut fat, SECTOR, &small);
    small_table.resize(small_table.len().next_multiple_of(SECTOR / 4), FREE);
    let small_sectors = small_table.len() / (SECTOR / 4);
    let small_table_start = chain(&mut sectors, &mut fat, SECTOR, &bytes(&small_table));

    let mut folder = Vec::new();
    let mut links = vec![(FREE, FREE); streams.len()];
    let top = tree(0, streams.len(), &mut links);
    let root: Vec<u16> = "Root Entry".encode_utf16().collect();
    entry(&mut folder, &root, 5, [FREE, FREE, top], class, small_start, small.len());
    for (at, (name, stream)) in streams.iter().enumerate() {
        entry(&mut folder, name, 2, [links[at].0, links[at].1, FREE], &[0; 16], starts[at], stream.len());
    }
    while folder.len() % SECTOR != 0 {
        entry(&mut folder, &[], 0, [FREE; 3], &[0; 16], 0, 0);
    }
    let folder_start = chain(&mut sectors, &mut fat, SECTOR, &folder);

    // The FAT has a place for its own sectors, and for those that name more of
    // them than the header can: the last number of each names the next.
    let (mut own, mut more) = (0, 0);
    while (fat.len() + own + more).div_ceil(SECTOR / 4) > own {
        own = (fat.len() + own + more).div_ceil(SECTOR / 4);
        more = own.saturating_sub(NAMED).div_ceil(SECTOR / 4 - 1);
    }
    let first = fat.len();
    fat.resize(first + own, FAT);
    fat.resize(first + own + more, MORE);
    fat.resize(own * SECTOR / 4, FREE);
    sectors.extend(bytes(&fat));
    let mut named: Vec<u32> = (first..first + own).map(|n| n as u32).collect();
    let rest = named.split_off(named.len().min(NAMED));
    named.resize(NAMED, FREE);
    for (at, part) in rest.chunks(SECTOR / 4 - 1).enumerate() {
        let mut part = part.to_vec();
        part.resize(SECTOR / 4 - 1, FREE);
        part.push(if at + 1 < more { (first + own + at + 1) as u32 } else { END });
        sectors.extend(bytes(&part));
    }

    let mut out = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1".to_vec();
    out.resize(24, 0);
    // The versions, the byte order, and the sizes of a sector and a piece as powers of 2.
    for number in [0x3eu16, 3, 0xfffe, 9, 6, 0, 0, 0] {
        out.extend_from_slice(&number.to_le_bytes());
    }
    let more_start = if more == 0 { END } else { (first + own) as u32 };
    let small_table_start = [small_table_start, small_sectors as u32];
    out.extend(bytes(&[0, own as u32, folder_start, 0, LARGE as u32, small_table_start[0], small_table_start[1], more_start, more as u32]));
    out.extend(bytes(&named));
    out.extend(sectors);
    out
}

/// Links the entries `from..to` into a tree of even depth, and gives its top.
fn tree(from: usize, to: usize, links: &mut [(u32, u32)]) -> u32 {
    if from == to {
        return FREE;
    }
    let middle = (from + to) / 2;
    links[middle] = (tree(from, middle, links), tree(middle + 1, to, links));
    // The root of the file is entry 0.
    middle as u32 + 1
}

/// One entry of the file's folder. `links` are the entries left and right of
/// it, and the top of those in it.
fn entry(out: &mut Vec<u8>, name: &[u16], kind: u8, links: [u32; 3], class: &[u8; 16], start: u32, size: usize) {
    let from = out.len();
    out.extend(name.iter().flat_map(|unit| unit.to_le_bytes()));
    out.resize(from + 64, 0);
    let named = if name.is_empty() { 0 } else { name.len() * 2 + 2 };
    out.extend_from_slice(&(named as u16).to_le_bytes());
    // Every entry is black, which the format allows and which makes a plain tree of it.
    out.extend_from_slice(&[kind, 1]);
    out.extend(bytes(&links));
    out.extend_from_slice(class);
    // Flags and two times.
    out.resize(from + 116, 0);
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&(size as u64).to_le_bytes());
}
