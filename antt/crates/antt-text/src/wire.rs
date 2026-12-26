// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0
// Modified by RattleX Contributors, 2026.

//! A value as bytes, for a later run of the same build. So this is no format: it
//! changes with the types, and whoever stores it does so under the build's id.
//!
//! [`wire!`](crate::wire!) writes the two directions for a type from one list of its fields or variants.

use crate::hashed::{Map, TextMap};
use antt_bytes::span::{Handle, Span};
use std::sync::Arc;

/// What can be written as bytes and read back.
pub trait Wire: Sized {
    /// `None`: it holds something that is not carried.
    fn put(&self, to: &mut Out) -> Option<()>;
    /// `None`: the bytes are not what [`Wire::put`] wrote, or name something that this end cannot make.
    fn take(from: &mut In<'_>) -> Option<Self>;
}

/// How deep boxes, lists and shared values may nest. What nests deeper is not carried.
const DEEPEST: u32 = 48;

/// What becomes of each place in a value, a pair of numbers, on its way out or in. `None`: the value is not carried.
pub type Moving = Box<dyn Fn([u32; 2]) -> Option<[u32; 2]>>;

#[derive(Default)]
pub struct Out {
    moving: Option<Moving>,
    bytes: Vec<u8>,
    /// the shared values written so far, each with its number: by address and type, since empty lists of several types may lie at one address
    shared: Map<(usize, std::any::TypeId), u64>,
    /// one holder of each shared value, kept until the writing is done: a value
    /// written from a temporary would otherwise be freed, and a different value
    /// of the same type could take its address and be read as the first
    kept: Vec<Box<dyn std::any::Any>>,
    /// shared texts go by what they say, so that the bytes do not show which holders happened to share one
    texts: TextMap<Arc<str>, usize>,
    depth: u32,
}

pub struct In<'b> {
    moving: Option<Moving>,
    bytes: &'b [u8],
    shared: Vec<Box<dyn std::any::Any>>,
    depth: u32,
}

pub fn bytes_of<T: Wire>(value: &T) -> Option<Vec<u8>> {
    bytes_moving(value, None)
}

/// [`bytes_of`], with each place put through `moving`.
pub fn bytes_moving<T: Wire>(value: &T, moving: Option<Moving>) -> Option<Vec<u8>> {
    let mut to = Out {
        moving,
        ..Out::default()
    };
    value.put(&mut to)?;
    Some(to.bytes)
}

/// [`bytes_of`] read back. `None` too if bytes are left over.
pub fn value_of<T: Wire>(bytes: &[u8]) -> Option<T> {
    value_moving(bytes, None)
}

/// [`value_of`], with each place put through `moving`.
pub fn value_moving<T: Wire>(bytes: &[u8], moving: Option<Moving>) -> Option<T> {
    let mut from = In {
        moving,
        bytes,
        shared: Vec::new(),
        depth: 0,
    };
    T::take(&mut from).filter(|_| from.bytes.is_empty())
}

impl Out {
    pub fn place(&mut self, at: [u32; 2]) -> Option<()> {
        let [start, end] = self.moving.as_ref().map_or(Some(at), |moving| moving(at))?;
        (start, end).put(self)
    }

    fn one_deeper(&mut self, put: impl FnOnce(&mut Out) -> Option<()>) -> Option<()> {
        self.depth = Some(self.depth + 1).filter(|depth| *depth <= DEEPEST)?;
        put(self)?;
        self.depth -= 1;
        Some(())
    }

    fn text(&mut self, text: &str) -> Option<()> {
        text.len().put(self)?;
        self.bytes.extend_from_slice(text.as_bytes());
        Some(())
    }

    fn list<T: Wire>(&mut self, list: &[T]) -> Option<()> {
        list.len().put(self)?;
        self.one_deeper(|to| list.iter().try_for_each(|item| item.put(to)))
    }

    /// A value that several holders share is written once, and is shared again where it is read.
    fn shared<T: ?Sized + 'static>(
        &mut self,
        address: usize,
        keep: Box<dyn std::any::Any>,
        put: impl FnOnce(&mut Out) -> Option<()>,
    ) -> Option<()> {
        let address = (address, std::any::TypeId::of::<T>());
        if let Some(&number) = self.shared.get(&address) {
            return number.put(self);
        }
        self.kept.push(keep);
        0u64.put(self)?;
        put(self)?;
        self.shared.insert(address, self.shared.len() as u64 + 1);
        Some(())
    }
}

impl<'b> In<'b> {
    pub fn place(&mut self) -> Option<[u32; 2]> {
        let (start, end) = Wire::take(self)?;
        let at = [start, end];
        self.moving.as_ref().map_or(Some(at), |moving| moving(at))
    }

    fn one_deeper<T>(&mut self, take: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        self.depth = Some(self.depth + 1).filter(|depth| *depth <= DEEPEST)?;
        let taken = take(self)?;
        self.depth -= 1;
        Some(taken)
    }

    fn text(&mut self) -> Option<&'b str> {
        let length = usize::take(self)?;
        let (text, rest) = self.bytes.split_at_checked(length)?;
        self.bytes = rest;
        std::str::from_utf8(text).ok()
    }

    fn list<T: Wire>(&mut self) -> Option<Vec<T>> {
        let length = usize::take(self)?;
        self.one_deeper(|from| {
            // (no more room than the bytes could fill)
            let mut list = Vec::with_capacity(length.min(from.bytes.len()));
            for _ in 0..length {
                list.push(T::take(from)?);
            }
            Some(list)
        })
    }

    fn shared<T: ?Sized + 'static>(
        &mut self,
        take: impl FnOnce(&mut Self) -> Option<Arc<T>>,
    ) -> Option<Arc<T>> {
        if let Some(at) = usize::take(self)?.checked_sub(1) {
            return self.shared.get(at)?.downcast_ref().cloned();
        }
        let value = take(self)?;
        self.shared.push(Box::new(Arc::clone(&value)));
        Some(value)
    }
}

/// Seven bits to a byte, the lowest first; the eighth says that more follow.
impl Wire for u64 {
    fn put(&self, to: &mut Out) -> Option<()> {
        let mut left = *self;
        while left >= 0x80 {
            to.bytes.push(left as u8 | 0x80);
            left >>= 7;
        }
        to.bytes.push(left as u8);
        Some(())
    }

    fn take(from: &mut In<'_>) -> Option<u64> {
        let last = from.bytes.iter().take(10).position(|byte| *byte < 0x80)?;
        if last == 9 && from.bytes[9] > 1 {
            return None;
        }
        let (its, rest) = from.bytes.split_at(last + 1);
        // (a tenth byte holds bit 63 alone: above 1 it is a number past `u64::MAX`, which the shifts below would cut short)
        if last == 9 && its[last] > 1 {
            return None;
        }
        from.bytes = rest;
        Some((its.iter().rev()).fold(0, |n, byte| n << 7 | u64::from(byte & 0x7f)))
    }
}

macro_rules! as_a_u64 {
    ($($number:ty),+) => {$(
        impl Wire for $number {
            fn put(&self, to: &mut Out) -> Option<()> {
                u64::try_from(*self).ok()?.put(to)
            }

            fn take(from: &mut In<'_>) -> Option<$number> {
                u64::take(from)?.try_into().ok()
            }
        }
    )+};
}
as_a_u64!(u8, u32, usize);

impl Wire for bool {
    fn put(&self, to: &mut Out) -> Option<()> {
        u8::from(*self).put(to)
    }

    fn take(from: &mut In<'_>) -> Option<bool> {
        u8::take(from).filter(|n| *n < 2).map(|n| n == 1)
    }
}

impl Wire for i128 {
    fn put(&self, to: &mut Out) -> Option<()> {
        [(*self >> 64) as u64, *self as u64].put(to)
    }

    fn take(from: &mut In<'_>) -> Option<i128> {
        let [high, low] = <[u64; 2]>::take(from)?;
        Some((u128::from(high) << 64 | u128::from(low)) as i128)
    }
}

macro_rules! as_a_text {
    ($($text:ty),+) => {$(
        impl Wire for $text {
            fn put(&self, to: &mut Out) -> Option<()> {
                to.text(self)
            }

            fn take(from: &mut In<'_>) -> Option<$text> {
                Some(from.text()?.to_string().into())
            }
        }
    )+};
}
as_a_text!(String, Box<str>, std::borrow::Cow<'static, str>);

impl Wire for Arc<str> {
    fn put(&self, to: &mut Out) -> Option<()> {
        let address = Arc::as_ptr(self).cast::<u8>().addr();
        let first = *to.texts.entry(Arc::clone(self)).or_insert(address);
        to.shared::<str>(first, Box::new(Arc::clone(self)), |to| to.text(self))
    }

    fn take(from: &mut In<'_>) -> Option<Arc<str>> {
        from.shared(|from| Some(from.text()?.into()))
    }
}

impl Wire for antt_bytes::reads::ReadKind {
    fn put(&self, to: &mut Out) -> Option<()> {
        self.tag().put(to)
    }

    fn take(from: &mut In<'_>) -> Option<Self> {
        Self::of_tag(u8::take(from)?)
    }
}

impl<T: Wire + 'static> Wire for Arc<[T]> {
    fn put(&self, to: &mut Out) -> Option<()> {
        to.shared::<[T]>(
            Arc::as_ptr(self).cast::<u8>().addr(),
            Box::new(Arc::clone(self)),
            |to| to.list(self),
        )
    }

    fn take(from: &mut In<'_>) -> Option<Arc<[T]>> {
        from.shared(|from| Some(from.list()?.into()))
    }
}

impl<T: Wire + 'static> Wire for Arc<T> {
    fn put(&self, to: &mut Out) -> Option<()> {
        to.shared::<T>(Arc::as_ptr(self).addr(), Box::new(Arc::clone(self)), |to| {
            to.one_deeper(|to| T::put(self, to))
        })
    }

    fn take(from: &mut In<'_>) -> Option<Arc<T>> {
        from.shared(|from| from.one_deeper(T::take).map(Arc::new))
    }
}

impl<T: Wire> Wire for Box<T> {
    fn put(&self, to: &mut Out) -> Option<()> {
        to.one_deeper(|to| T::put(self, to))
    }

    fn take(from: &mut In<'_>) -> Option<Box<T>> {
        from.one_deeper(T::take).map(Box::new)
    }
}

impl<T: Wire> Wire for Vec<T> {
    fn put(&self, to: &mut Out) -> Option<()> {
        to.list(self)
    }

    fn take(from: &mut In<'_>) -> Option<Vec<T>> {
        from.list()
    }
}

impl<T: Wire> Wire for Box<[T]> {
    fn put(&self, to: &mut Out) -> Option<()> {
        to.list(self)
    }

    fn take(from: &mut In<'_>) -> Option<Box<[T]>> {
        from.list().map(Vec::into_boxed_slice)
    }
}

impl<T: Wire, const N: usize> Wire for [T; N] {
    fn put(&self, to: &mut Out) -> Option<()> {
        to.list(self)
    }

    fn take(from: &mut In<'_>) -> Option<[T; N]> {
        from.list()?.try_into().ok()
    }
}

impl<T: Wire> Wire for Option<T> {
    fn put(&self, to: &mut Out) -> Option<()> {
        self.is_some().put(to)?;
        self.as_ref().map_or(Some(()), |it| it.put(to))
    }

    fn take(from: &mut In<'_>) -> Option<Option<T>> {
        match bool::take(from)? {
            true => T::take(from).map(Some),
            false => Some(None),
        }
    }
}

impl<A: Wire, B: Wire> Wire for (A, B) {
    fn put(&self, to: &mut Out) -> Option<()> {
        self.0.put(to)?;
        self.1.put(to)
    }

    fn take(from: &mut In<'_>) -> Option<(A, B)> {
        Some((A::take(from)?, B::take(from)?))
    }
}

impl<A: Wire, B: Wire, C: Wire> Wire for (A, B, C) {
    fn put(&self, to: &mut Out) -> Option<()> {
        self.0.put(to)?;
        self.1.put(to)?;
        self.2.put(to)
    }

    fn take(from: &mut In<'_>) -> Option<(A, B, C)> {
        Some((A::take(from)?, B::take(from)?, C::take(from)?))
    }
}

/// Writes [`Wire`] for a type. `struct T { a, b }` and `struct T(a, b)`: all its fields, which the compiler holds the list to (a tuple's fields get any names).
/// `struct T as f, { a, b }`: what `f` makes of a value is written in its place.
/// `enum T { A, B(x, y), C { f } }`: its variants; a value of a variant that the list lacks is not carried. `never T`: no value of it is carried.
#[macro_export]
macro_rules! wire {
    (struct $name:ty { $($field:ident),+ $(,)? }) => {
        $crate::wire!(struct $name as ::std::convert::identity, { $($field),+ });
    };
    (struct $name:ty as $carried:path, { $($field:ident),+ $(,)? }) => {
        impl $crate::wire::Wire for $name {
            fn put(&self, to: &mut $crate::wire::Out) -> ::std::option::Option<()> {
                let carried = $carried(self);
                let Self { $($field),+ } = ::std::borrow::Borrow::<Self>::borrow(&carried);
                $($crate::wire::Wire::put($field, to)?;)+
                ::std::option::Option::Some(())
            }

            fn take(from: &mut $crate::wire::In<'_>) -> ::std::option::Option<Self> {
                ::std::option::Option::Some(Self { $($field: $crate::wire::Wire::take(from)?),+ })
            }
        }
    };
    (struct $name:ident($($field:ident),+)) => {
        impl $crate::wire::Wire for $name {
            fn put(&self, to: &mut $crate::wire::Out) -> ::std::option::Option<()> {
                let Self($($field),+) = self;
                $($crate::wire::Wire::put($field, to)?;)+
                ::std::option::Option::Some(())
            }

            fn take(from: &mut $crate::wire::In<'_>) -> ::std::option::Option<Self> {
                $(let $field = $crate::wire::Wire::take(from)?;)+
                ::std::option::Option::Some(Self($($field),+))
            }
        }
    };
    (enum $name:ty { $($variant:ident $(($($part:ident),+))? $({ $($field:ident),+ })?),+ $(,)? }) => {
        const _: () = {
            enum Listed {
                $($variant),+
            }

            impl $crate::wire::Wire for $name {
                fn put(&self, to: &mut $crate::wire::Out) -> ::std::option::Option<()> {
                    match self {
                        $(Self::$variant $(($($part),+))? $({ $($field),+ })? => {
                            $crate::wire::Wire::put(&(Listed::$variant as u32), to)?;
                            $($($crate::wire::Wire::put($part, to)?;)+)?
                            $($($crate::wire::Wire::put($field, to)?;)+)?
                            ::std::option::Option::Some(())
                        })+
                        #[allow(unreachable_patterns)]
                        _ => ::std::option::Option::None,
                    }
                }

                fn take(from: &mut $crate::wire::In<'_>) -> ::std::option::Option<Self> {
                    let which: u32 = $crate::wire::Wire::take(from)?;
                    $(if which == Listed::$variant as u32 {
                        $($(let $part = $crate::wire::Wire::take(from)?;)+)?
                        $($(let $field = $crate::wire::Wire::take(from)?;)+)?
                        return ::std::option::Option::Some(Self::$variant $(($($part),+))? $({ $($field),+ })?);
                    })+
                    ::std::option::Option::None
                }
            }
        };
    };
    (never $name:ty) => {
        impl $crate::wire::Wire for $name {
            fn put(&self, _: &mut $crate::wire::Out) -> ::std::option::Option<()> {
                ::std::option::Option::None
            }

            fn take(_: &mut $crate::wire::In<'_>) -> ::std::option::Option<Self> {
                ::std::option::Option::None
            }
        }
    };
}

impl Wire for Span {
    fn put(&self, to: &mut Out) -> Option<()> {
        to.place([self.start, self.end])
    }

    fn take(from: &mut In<'_>) -> Option<Self> {
        (from.place()).map(|[start, end]| Span { start, end })
    }
}

wire!(struct Handle(number));
wire!(struct antt_bytes::reads::Walked { module, at, by });
wire!(
    enum antt_bytes::reads::Led {
        ByName,
        ByAnItem,
    }
);

wire!(enum antt_terms::ErrorKind {
    MetaInKernel, UnboundVariable, UnknownDefinition, LevelArity, LevelScope, LevelTooLarge, DuplicateDefinition, ExpectedType, ExpectedFunction, ExpectedRecord,
    InvalidRecordType, FieldMismatch, UnknownField, CannotInfer, TypeMismatch, NotYetSupported, InvalidSignature, UnknownData, ExpectedDataType, ConstructorArity,
    IndexMismatch, InvalidLiteral, Internal, ResourceLimit, ExpectedDimension, ExpectedCofibration, NotKan, BoundaryMismatch, ExpectedPath, ExtBoundaryScope,
    AnnotationMismatch, CofibrationNotEntailed, IllSorted, InvalidSeal, ExpectedVType, ExpectedComposite,
});
wire!(struct antt_terms::store::ResourceLimitExceeded { resource, bytes, limit, steps });
// (of the limits, those that a task meets at the same place in every run)
wire!(enum antt_terms::store::Resource { Steps, Toil });

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    enum Tree {
        Leaf(u64, i128),
        Fork { name: Arc<str>, below: Vec<Tree> },
        Unlisted,
    }
    wire!(enum Tree { Leaf(a, b), Fork { name, below } });

    #[test]
    fn a_value_comes_back_with_its_sharing() {
        let name: Arc<str> = "ω".into();
        let fork = |below| Tree::Fork {
            name: Arc::clone(&name),
            below,
        };
        let leaves = [(0, 0), (127, -1), (128, i128::MIN), (u64::MAX, i128::MAX)];
        let tree = fork(vec![fork(leaves.map(|(a, b)| Tree::Leaf(a, b)).into())]);
        let bytes = bytes_of(&tree).expect("carried");
        let back: Tree = value_of(&bytes).expect("read back");
        assert_eq!(back, tree);
        let Tree::Fork { name, below } = &back else {
            panic!("a fork")
        };
        assert!(matches!(&below[0], Tree::Fork { name: inner, .. } if Arc::ptr_eq(name, inner)));
        // (no beginning of the bytes is a value, nor are they with one more)
        assert!((0..bytes.len()).all(|n| value_of::<Tree>(&bytes[..n]).is_none()));
        assert!(value_of::<Tree>(&[&bytes[..], &[0]].concat()).is_none());
    }

    #[test]
    fn a_number_past_u64_max_is_not_read() {
        // (ten bytes whose last holds more than bit 63 are a number past `u64::MAX`: no value, and not what is left of it)
        let past = |last: u8| [&[0x80; 9][..], &[last]].concat();
        for last in 0..=u8::MAX {
            let fits = (last < 2).then(|| u64::from(last) << 63);
            assert_eq!(value_of::<u64>(&past(last)), fits, "{last:#04x}");
        }
        // (2^64 + 5 would read as 5: the bytes before the tenth do not matter)
        let five = [&[0x85][..], &[0x80; 8], &[0x02]].concat();
        assert_eq!(value_of::<u64>(&five), None);
        // (2^64 would read as 0, to a reader of fewer bits too, and 2^70 - 1 as `u64::MAX`)
        assert_eq!(value_of::<u32>(&past(0x02)), None);
        assert_eq!(value_of::<bool>(&past(0x02)), None);
        let most = |last: u8| [&[0xff; 9][..], &[last]].concat();
        assert_eq!(value_of::<u64>(&most(0x7f)), None);
        assert_eq!(value_of(&most(0x01)), Some(u64::MAX));
        // (the largest number of nine bytes ends in 7f: a tenth byte alone is held to 1)
        let nine = [&[0xff; 8][..], &[0x7f]].concat();
        assert_eq!(value_of(&nine), Some(u64::MAX >> 1));
    }

    #[test]
    fn what_is_not_listed_or_nests_too_deep_is_not_carried() {
        assert!(bytes_of(&vec![Tree::Unlisted]).is_none());
        let deep = |depth| {
            (0..depth).fold(Tree::Leaf(0, 0), |below, _| Tree::Fork {
                name: "x".into(),
                below: vec![below],
            })
        };
        assert!(bytes_of(&deep(DEEPEST - 1)).is_some() && bytes_of(&deep(DEEPEST)).is_none());
        // (a list that claims more than the bytes hold takes no more room than they could fill)
        assert!(value_of::<Vec<u64>>(&bytes_of(&(u64::MAX >> 1)).expect("a number")).is_none());
    }

    #[test]
    fn leb128_u64_rejects_overflow_past_64_bits() {
        let two_pow_64 = [0x80u8, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x02];
        assert!(value_of::<u64>(&two_pow_64).is_none());
        let u64_max = [0xffu8, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];
        assert_eq!(value_of::<u64>(&u64_max), Some(u64::MAX));
    }

    #[test]
    fn a_freed_temporary_does_not_alias_the_next_shared_value() {
        // Each temporary is dropped as soon as it is written. The second may
        // land at the first one's address; it must still be written in full.
        struct TwoTemporaries;
        impl Wire for TwoTemporaries {
            fn put(&self, to: &mut Out) -> Option<()> {
                Arc::<[u64]>::from([111; 4]).put(to)?;
                Arc::<[u64]>::from([222; 4]).put(to)
            }
            fn take(from: &mut In<'_>) -> Option<Self> {
                let _ = <(Arc<[u64]>, Arc<[u64]>)>::take(from)?;
                Some(TwoTemporaries)
            }
        }
        let bytes = bytes_of(&TwoTemporaries).expect("carried");
        let (first, second): (Arc<[u64]>, Arc<[u64]>) = value_of(&bytes).expect("read back");
        assert_eq!(&*first, [111; 4]);
        assert_eq!(&*second, [222; 4]);
    }
}
