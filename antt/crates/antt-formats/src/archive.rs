// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! An interface: the parts of all that a module and those below it show, in one file.

use crate::bytes::{Reader, put_bytes, put_str, put_uint};
use std::collections::BTreeMap;
use std::io::Read as _;

const MAGIC: &[u8] = b"antt-interface 2\n";

pub fn sum(bytes: &[u8]) -> [u8; 32] {
    let mut h = crate::hash::Sha256::new();
    h.bytes(bytes);
    h.finish().0
}

/// The file for `parts`, each under its module's name, as the build `kernel` writes it.
pub fn written(kernel: &str, root: &str, parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    put_str(&mut out, kernel);
    put_str(&mut out, root);
    put_uint(&mut out, parts.len() as u64);
    for (module, bytes) in parts {
        put_str(&mut out, module);
        put_bytes(&mut out, bytes);
    }
    out.extend(sum(&out));
    out
}

/// Of the interface `all`, whichever build of antt wrote it: the module that it stands for, and its parts by module. It is held to its sum.
pub fn listed(all: &[u8]) -> Result<(String, BTreeMap<String, Vec<u8>>), String> {
    let (_, root, parts, _) = places(std::io::Cursor::new(all), all.len(), false)?;
    summed(all)?;
    let parts = parts.into_iter().map(|(name, at)| (name, all[at].to_vec()));
    Ok((root, parts.collect()))
}

pub const AGAIN: &str = "write it again with `antt interface`";

fn damaged<T>(_: T) -> String {
    format!("the interface is damaged: {AGAIN}")
}

pub fn summed(all: &[u8]) -> Result<(), String> {
    let holds = |(bytes, last): &(&[u8], &[u8; 32])| sum(bytes) == **last;
    (all.split_last_chunk().filter(holds).map(|_| ())).ok_or_else(|| damaged(()))
}

pub type Places = BTreeMap<String, std::ops::Range<usize>>;

/// Of a file of `length` bytes: the build that wrote it, its root, where its parts lie, and its sum. Of each part only the first lines are read.
/// `named`: each is to say there that it is of the module under which it is listed.
pub fn places(
    file: impl std::io::Read + std::io::Seek,
    length: usize,
    named: bool,
) -> Result<(String, String, Places, [u8; 32]), String> {
    let (mut file, mut at) = (std::io::BufReader::with_capacity(512, file), MAGIC.len());
    let mut magic = [0; MAGIC.len()];
    if length < at + 32 || file.read_exact(&mut magic).is_err() || magic != MAGIC {
        return Err(format!(
            "it is no interface that this antt can read: {AGAIN}"
        ));
    }
    // (A number. With `most` it counts the bytes that follow, of which at most so many are read.)
    let mut next = |most: Option<usize>| {
        let mut number = Vec::new();
        while number.last().is_none_or(|byte| *byte >= 0x80) && number.len() < 10 {
            let mut byte = [0];
            file.read_exact(&mut byte).map_err(damaged)?;
            number.extend(byte);
        }
        let (bytes, pos) = (&number[..], 0);
        let n = Reader { bytes, pos }.uint().map_err(damaged)? as usize;
        let from = at + number.len();
        at = from.saturating_add(most.map_or(0, |_| n));
        if at > length - 32 {
            return Err(damaged(()));
        }
        let mut read = vec![0; n.min(most.unwrap_or(0))];
        file.read_exact(&mut read).map_err(damaged)?;
        (file.seek_relative((at - from - read.len()) as i64)).map_err(damaged)?;
        Ok((n, read, from..at))
    };
    let (text, all) = (|it| String::from_utf8(it).map_err(damaged), Some(length));
    let (by, root) = (text(next(all)?.1)?, text(next(all)?.1)?);
    let mut parts = Places::new();
    for _ in 0..next(None)?.0 {
        let name = text(next(all)?.1)?;
        // (the part says whose it is, below the lines of the format, the seal and the build)
        let says = format!("\n--@ module {name}\n");
        let (_, begins, place) = next(Some(160 + by.len() + says.len()))?;
        if named && !begins.windows(says.len()).any(|it| it == says.as_bytes()) {
            return Err(damaged(()));
        }
        // Two parts under one module: one would be silently dropped, so the file is damaged.
        if parts.insert(name, place).is_some() {
            return Err(damaged(()));
        }
    }
    let mut sum = [0; 32];
    file.read_exact(&mut sum).map_err(damaged)?;
    match at + 32 == length {
        true => Ok((by, root, parts, sum)),
        false => Err(damaged(())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_duplicate_part_is_damaged() {
        let part = |bytes: &[u8]| ("M".to_string(), bytes.to_vec());
        assert!(listed(&written("kernel", "M", &[part(&[1]), part(&[2])])).is_err());
        let (_, parts) = listed(&written("kernel", "M", &[part(&[1])])).unwrap();
        assert_eq!(parts["M"], [1]);
    }
}
