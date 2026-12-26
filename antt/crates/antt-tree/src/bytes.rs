// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0
// Modified by RattleX Contributors, 2026.

//! Values as bytes and back. Numbers are written seven bits a byte, lowest first.

use crate::syntax::Item;
use std::collections::BTreeMap;

/// The bytes of a key: an item is its number among those cited, and a place is left out or counted from `from`.
#[derive(Default)]
pub struct Keyed {
    pub bytes: Vec<u8>,
    pub from: Option<u32>,
    pub cited: Vec<Item>,
    pub(crate) numbers: BTreeMap<Item, u32>,
}

pub trait Bytes: Sized {
    fn put(&self, w: &mut Vec<u8>);
    /// What holds an item or a place passes this on.
    fn key(&self, w: &mut Keyed) {
        self.put(&mut w.bytes)
    }
    /// `None`: the bytes end early, or are no such value.
    fn take(r: &mut &[u8]) -> Option<Self>;
}

impl Bytes for u8 {
    fn put(&self, w: &mut Vec<u8>) {
        w.push(*self)
    }
    fn take(r: &mut &[u8]) -> Option<u8> {
        let (first, rest) = r.split_first()?;
        *r = rest;
        Some(*first)
    }
}

impl Bytes for u64 {
    fn put(&self, w: &mut Vec<u8>) {
        let mut n = *self;
        while n >= 0x80 {
            w.push(n as u8 | 0x80);
            n >>= 7;
        }
        w.push(n as u8)
    }
    fn take(r: &mut &[u8]) -> Option<u64> {
        let (mut n, mut shift) = (0u64, 0u32);
        loop {
            let byte = u8::take(r)?;
            if shift >= 64 || (shift == 63 && byte > 1) {
                return None;
            }
            n |= u64::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return Some(n);
            }
            shift += 7;
        }
    }
}

impl Bytes for u32 {
    fn put(&self, w: &mut Vec<u8>) {
        u64::from(*self).put(w)
    }
    fn take(r: &mut &[u8]) -> Option<u32> {
        u64::take(r)?.try_into().ok()
    }
}

impl Bytes for usize {
    fn put(&self, w: &mut Vec<u8>) {
        (*self as u64).put(w)
    }
    fn take(r: &mut &[u8]) -> Option<usize> {
        u64::take(r)?.try_into().ok()
    }
}

impl Bytes for bool {
    fn put(&self, w: &mut Vec<u8>) {
        w.push(u8::from(*self))
    }
    fn take(r: &mut &[u8]) -> Option<bool> {
        u8::take(r).filter(|n| *n < 2).map(|n| n == 1)
    }
}

impl Bytes for String {
    fn put(&self, w: &mut Vec<u8>) {
        self.len().put(w);
        w.extend_from_slice(self.as_bytes())
    }
    fn take(r: &mut &[u8]) -> Option<String> {
        let len = usize::take(r)?;
        let (text, rest) = r.split_at_checked(len)?;
        *r = rest;
        String::from_utf8(text.to_vec()).ok()
    }
}

impl Bytes for std::sync::Arc<str> {
    fn put(&self, w: &mut Vec<u8>) {
        self.len().put(w);
        w.extend_from_slice(self.as_bytes())
    }
    fn take(r: &mut &[u8]) -> Option<std::sync::Arc<str>> {
        String::take(r).map(Into::into)
    }
}

impl<T: Bytes> Bytes for Vec<T> {
    fn put(&self, w: &mut Vec<u8>) {
        self.len().put(w);
        self.iter().for_each(|it| it.put(w))
    }
    fn key(&self, w: &mut Keyed) {
        self.len().key(w);
        self.iter().for_each(|it| it.key(w))
    }
    fn take(r: &mut &[u8]) -> Option<Vec<T>> {
        (0..usize::take(r)?).map(|_| T::take(r)).collect()
    }
}

impl<T: Bytes> Bytes for std::sync::Arc<[T]> {
    fn put(&self, w: &mut Vec<u8>) {
        self.len().put(w);
        self.iter().for_each(|it| it.put(w))
    }
    fn key(&self, w: &mut Keyed) {
        self.len().key(w);
        self.iter().for_each(|it| it.key(w))
    }
    fn take(r: &mut &[u8]) -> Option<std::sync::Arc<[T]>> {
        Vec::take(r).map(Into::into)
    }
}

impl<T: Bytes> Bytes for Box<T> {
    fn put(&self, w: &mut Vec<u8>) {
        (**self).put(w)
    }
    fn key(&self, w: &mut Keyed) {
        (**self).key(w)
    }
    fn take(r: &mut &[u8]) -> Option<Box<T>> {
        T::take(r).map(Box::new)
    }
}

impl<T: Bytes> Bytes for Option<T> {
    fn put(&self, w: &mut Vec<u8>) {
        self.is_some().put(w);
        self.iter().for_each(|it| it.put(w))
    }
    fn key(&self, w: &mut Keyed) {
        self.is_some().key(w);
        self.iter().for_each(|it| it.key(w))
    }
    fn take(r: &mut &[u8]) -> Option<Option<T>> {
        Some(if bool::take(r)? {
            Some(T::take(r)?)
        } else {
            None
        })
    }
}

impl<T: Bytes, const N: usize> Bytes for [T; N] {
    fn put(&self, w: &mut Vec<u8>) {
        self.iter().for_each(|it| it.put(w))
    }
    fn key(&self, w: &mut Keyed) {
        self.iter().for_each(|it| it.key(w))
    }
    fn take(r: &mut &[u8]) -> Option<[T; N]> {
        let all: Option<Vec<T>> = (0..N).map(|_| T::take(r)).collect();
        all?.try_into().ok()
    }
}

impl<A: Bytes, B: Bytes> Bytes for (A, B) {
    fn put(&self, w: &mut Vec<u8>) {
        self.0.put(w);
        self.1.put(w)
    }
    fn key(&self, w: &mut Keyed) {
        self.0.key(w);
        self.1.key(w)
    }
    fn take(r: &mut &[u8]) -> Option<(A, B)> {
        Some((A::take(r)?, B::take(r)?))
    }
}

impl<A: Bytes, B: Bytes, C: Bytes> Bytes for (A, B, C) {
    fn put(&self, w: &mut Vec<u8>) {
        self.0.put(w);
        self.1.put(w);
        self.2.put(w)
    }
    fn key(&self, w: &mut Keyed) {
        self.0.key(w);
        self.1.key(w);
        self.2.key(w)
    }
    fn take(r: &mut &[u8]) -> Option<(A, B, C)> {
        Some((A::take(r)?, B::take(r)?, C::take(r)?))
    }
}

/// `bytes_struct!(S { a, b })` or `bytes_struct!(S(a))`: the fields in this order.
#[macro_export]
macro_rules! bytes_struct {
    ($t:ident { $($f:ident),* $(,)? }) => {
        impl $crate::bytes::Bytes for $t {
            fn put(&self, w: &mut Vec<u8>) {
                let $t { $($f),* } = self;
                $($crate::bytes::Bytes::put($f, w);)*
            }
            fn key(&self, w: &mut $crate::bytes::Keyed) {
                let $t { $($f),* } = self;
                $($crate::bytes::Bytes::key($f, w);)*
            }
            fn take(r: &mut &[u8]) -> Option<$t> {
                Some($t { $($f: $crate::bytes::Bytes::take(r)?),* })
            }
        }
    };
    ($t:ident ($($f:ident),*)) => {
        impl $crate::bytes::Bytes for $t {
            fn put(&self, w: &mut Vec<u8>) {
                let $t($($f),*) = self;
                $($crate::bytes::Bytes::put($f, w);)*
            }
            fn key(&self, w: &mut $crate::bytes::Keyed) {
                let $t($($f),*) = self;
                $($crate::bytes::Bytes::key($f, w);)*
            }
            fn take(r: &mut &[u8]) -> Option<$t> {
                $(let $f = $crate::bytes::Bytes::take(r)?;)*
                Some($t($($f),*))
            }
        }
    };
}

/// `bytes_enum!(E { 0 A, 1 B(a, b), 2 C { x } })`: a byte for the variant, then its fields.
#[macro_export]
macro_rules! bytes_enum {
    ($t:ident { $($k:literal $v:ident $(($($a:ident),*))? $({ $($f:ident),* })?),* $(,)? }) => {
        impl $crate::bytes::Bytes for $t {
            fn put(&self, w: &mut Vec<u8>) {
                match self {
                    $($t::$v $(($($a),*))? $({ $($f),* })? => {
                        w.push($k);
                        $($($crate::bytes::Bytes::put($a, w);)*)?
                        $($($crate::bytes::Bytes::put($f, w);)*)?
                    })*
                }
            }
            fn key(&self, w: &mut $crate::bytes::Keyed) {
                match self {
                    $($t::$v $(($($a),*))? $({ $($f),* })? => {
                        w.bytes.push($k);
                        $($($crate::bytes::Bytes::key($a, w);)*)?
                        $($($crate::bytes::Bytes::key($f, w);)*)?
                    })*
                }
            }
            fn take(r: &mut &[u8]) -> Option<$t> {
                Some(match <u8 as $crate::bytes::Bytes>::take(r)? {
                    $($k => {
                        $($(let $a = $crate::bytes::Bytes::take(r)?;)*)?
                        $($(let $f = $crate::bytes::Bytes::take(r)?;)*)?
                        $t::$v $(($($a),*))? $({ $($f),* })?
                    })*
                    _ => return None,
                })
            }
        }
    };
}

pub use {bytes_enum, bytes_struct};

#[cfg(test)]
mod tests {
    use super::Bytes;

    #[test]
    fn leb128_u64_rejects_overflow_past_64_bits() {
        let two_pow_64 = [0x80u8, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x02];
        let mut s: &[u8] = &two_pow_64;
        assert_eq!(u64::take(&mut s), None);
        let u64_max = [0xffu8, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];
        let mut s_max: &[u8] = &u64_max;
        assert_eq!(u64::take(&mut s_max), Some(u64::MAX));
    }
}
