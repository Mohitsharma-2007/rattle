// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The room of an `OsString` and a `PathBuf`, and what they turn into.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

fn os_strings() {
    let mut name = OsString::from("name");
    name.reserve_exact(20);
    println!("{} {}", name.capacity() >= 24, name.try_reserve(100).is_ok());
    println!("{} {}", name.capacity() >= 104, name.try_reserve_exact(200).is_ok());
    println!("{} {}", name.capacity() >= 204, name.try_reserve(usize::MAX).is_err());
    println!("{}", name.try_reserve_exact(usize::MAX).is_err());
    name.shrink_to(10);
    println!("{} {}", name.capacity() >= 10, name.capacity() < 204);
    println!("{name:?}");

    let leaked: &'static OsStr = name.leak();
    println!("{leaked:?} {}", leaked.is_ascii());
    println!("{} {}", OsStr::new("na\u{ef}ve").is_ascii(), OsStr::new("").is_ascii());

    let bytes = OsStr::new("caf\u{e9}").as_encoded_bytes();
    let (borrowed, owned) = unsafe {
        (OsStr::from_encoded_bytes_unchecked(bytes), OsString::from_encoded_bytes_unchecked(bytes.to_vec()))
    };
    println!("{borrowed:?} {}", owned == borrowed);
}

fn paths() {
    let mut path = PathBuf::from("a/b");
    path.reserve_exact(20);
    println!("{} {}", path.capacity() >= 23, path.try_reserve(100).is_ok());
    println!("{} {}", path.capacity() >= 103, path.try_reserve_exact(200).is_ok());
    println!("{}", path.try_reserve(usize::MAX).is_err());
    println!("{}", path.try_reserve_exact(usize::MAX).is_err());
    path.shrink_to(0);
    println!("{} {}", path.capacity() < 203, path.display());

    println!("{:?}", path.clone().into_string());
    let leaked: &'static Path = path.leak();
    println!("{leaked:?} {}", leaked.is_empty());
    println!("{} {}", Path::new("").is_empty(), Path::new(".").is_empty());
}

fn main() {
    os_strings();
    paths();
}
