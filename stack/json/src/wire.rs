//! What a program's own types become as JSON values, and back.
//!
//! Owns: the `Wire` trait, its impls for the standard types, the
//! `wire_struct!` and `wire_enum!` macros for a type declared elsewhere,
//! and `record!`, which declares a type and its JSON form in one place.
//! Never absorbs: text, which is `decode.rs` and `encode.rs`.
//! A number is an `f64`, so an integer travels exactly only within
//! `EXACT`. `from_value` refuses one beyond it, outside its type or not
//! whole rather than rounding it. `to_value` has no way to refuse: a larger
//! integer is written rounded, so send one as a `String`. `Option` is `null` or the value, so
//! `Option<Option<T>>` and `Option<()>` cannot tell their two empties apart.

use crate::Value;

/// Why a value is not the type that was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mismatch(pub &'static str);

pub trait Wire: Sized {
    fn to_value(&self) -> Value;
    fn from_value(value: &Value) -> Result<Self, Mismatch>;

    /// Reads a field whose key is absent from an object.
    ///
    /// The default refuses the missing key. `Option<T>` overrides this to
    /// return `None`; an explicit `null` still goes through `from_value`.
    fn from_missing() -> Result<Self, Mismatch> {
        Err(Mismatch("missing field"))
    }
}

impl Wire for Value {
    fn to_value(&self) -> Value {
        self.clone()
    }
    fn from_value(value: &Value) -> Result<Self, Mismatch> {
        Ok(value.clone())
    }
}

impl Wire for () {
    fn to_value(&self) -> Value {
        Value::Null
    }
    fn from_value(value: &Value) -> Result<Self, Mismatch> {
        match value {
            Value::Null => Ok(()),
            _ => Err(Mismatch("expected null")),
        }
    }
}

impl Wire for bool {
    fn to_value(&self) -> Value {
        Value::Bool(*self)
    }
    fn from_value(value: &Value) -> Result<Self, Mismatch> {
        match value {
            Value::Bool(b) => Ok(*b),
            _ => Err(Mismatch("expected a boolean")),
        }
    }
}

impl Wire for f64 {
    fn to_value(&self) -> Value {
        Value::Number(*self)
    }
    fn from_value(value: &Value) -> Result<Self, Mismatch> {
        match value {
            Value::Number(n) => Ok(*n),
            _ => Err(Mismatch("expected a number")),
        }
    }
}

/// The largest whole number, 2^53 - 1, that an `f64` holds and that no other
/// whole number is rounded to: 2^53 + 1 is read as 2^53.
pub const EXACT: u64 = (1 << 53) - 1;

macro_rules! integer {
    ($($t:ty),*) => {$(
        impl Wire for $t {
            fn to_value(&self) -> Value {
                Value::Number(*self as f64)
            }
            fn from_value(value: &Value) -> Result<Self, Mismatch> {
                let Value::Number(n) = value else { return Err(Mismatch("expected a number")) };
                if n.fract() != 0.0 || *n < <$t>::MIN as f64 || *n > <$t>::MAX as f64 {
                    return Err(Mismatch(concat!("not a whole number that fits ", stringify!($t))));
                }
                if n.abs() > EXACT as f64 {
                    return Err(Mismatch("a whole number beyond 2^53 - 1, which a JSON number may round"));
                }
                Ok(*n as $t)
            }
        }
    )*};
}
integer!(u8, u16, u32, u64, usize, i8, i16, i32, i64);

impl Wire for String {
    fn to_value(&self) -> Value {
        Value::String(self.clone())
    }
    fn from_value(value: &Value) -> Result<Self, Mismatch> {
        match value {
            Value::String(s) => Ok(s.clone()),
            _ => Err(Mismatch("expected a string")),
        }
    }
}

impl<T: Wire> Wire for Option<T> {
    fn to_value(&self) -> Value {
        match self {
            Some(v) => v.to_value(),
            None => Value::Null,
        }
    }
    fn from_value(value: &Value) -> Result<Self, Mismatch> {
        match value {
            Value::Null => Ok(None),
            v => T::from_value(v).map(Some),
        }
    }
    fn from_missing() -> Result<Self, Mismatch> {
        Ok(None)
    }
}

impl<T: Wire> Wire for Vec<T> {
    fn to_value(&self) -> Value {
        Value::Array(self.iter().map(Wire::to_value).collect())
    }
    fn from_value(value: &Value) -> Result<Self, Mismatch> {
        match value {
            Value::Array(items) => items.iter().map(T::from_value).collect(),
            _ => Err(Mismatch("expected an array")),
        }
    }
}

macro_rules! tuple {
    ($n:literal; $($t:ident $i:tt),*) => {
        impl<$($t: Wire),*> Wire for ($($t,)*) {
            fn to_value(&self) -> Value {
                Value::Array(vec![$(self.$i.to_value()),*])
            }
            fn from_value(value: &Value) -> Result<Self, Mismatch> {
                match value {
                    Value::Array(items) if items.len() == $n => Ok(($($t::from_value(&items[$i])?,)*)),
                    _ => Err(Mismatch(concat!("expected an array of ", $n))),
                }
            }
        }
    };
}
tuple!(2; A 0, B 1);
tuple!(3; A 0, B 1, C 2);
tuple!(4; A 0, B 1, C 2, D 3);

/// The JSON name of an identifier as `stringify!` writes it: a raw
/// identifier such as `r#type` is named `type`.
#[doc(hidden)]
pub fn identifier_name(identifier: &str) -> &str {
    identifier.strip_prefix("r#").unwrap_or(identifier)
}

/// A struct's field names as `stringify!` writes them. `wire_struct!` puts
/// them in a `const` item, which hides a `FIELDS` of the caller's own; a
/// `let` would clash with it.
#[doc(hidden)]
pub struct Fields(pub &'static [&'static str]);

impl Fields {
    pub fn contains(&self, key: &str) -> bool {
        self.0.iter().any(|field| key == identifier_name(field))
    }
}

/// Implements [`Wire`] for a struct with named fields, as an object with
/// one key per field, without `r#` for a raw identifier. Reading refuses
/// a key the struct does not have; a missing key is refused unless the
/// field is an `Option`. An explicit `null` is still read by the field's
/// `from_value` implementation.
///
/// ```ignore
/// struct Point { x: f64, y: f64 }
/// json::wire_struct!(Point { x, y });
/// ```
#[macro_export]
macro_rules! wire_struct {
    ($ty:ident { $($field:ident),* $(,)? }) => {
        impl $crate::Wire for $ty {
            fn to_value(&self) -> $crate::Value {
                $crate::Value::Object(vec![$(($crate::wire::identifier_name(stringify!($field)).to_string(), $crate::Wire::to_value(&self.$field))),*].into())
            }
            fn from_value(value: &$crate::Value) -> Result<Self, $crate::Mismatch> {
                const FIELDS: $crate::wire::Fields = $crate::wire::Fields(&[$(stringify!($field)),*]);
                let $crate::Value::Object(entries) = value else {
                    return Err($crate::Mismatch(concat!("expected an object for ", stringify!($ty))));
                };
                if entries.iter().any(|(key, _)| !FIELDS.contains(&key.as_str())) {
                    return Err($crate::Mismatch(concat!("a key that ", stringify!($ty), " does not have")));
                }
                Ok($ty { $($field: match value.get($crate::wire::identifier_name(stringify!($field))) {
                    Some(present) => $crate::Wire::from_value(present)?,
                    None => $crate::Wire::from_missing()?,
                },)* })
            }
        }
    };
}

/// Implements [`Wire`] for an enum whose variants carry nothing, as the
/// variant's name, without `r#` for a raw identifier.
///
/// ```ignore
/// enum Overflow { TooLarge, NotANumber }
/// json::wire_enum!(Overflow { TooLarge, NotANumber });
/// ```
#[macro_export]
macro_rules! wire_enum {
    ($ty:ident { $($variant:ident),* $(,)? }) => {
        impl $crate::Wire for $ty {
            fn to_value(&self) -> $crate::Value {
                let name = match self { $($ty::$variant => $crate::wire::identifier_name(stringify!($variant))),* };
                $crate::Value::String(name.to_string())
            }
            fn from_value(value: &$crate::Value) -> Result<Self, $crate::Mismatch> {
                match value.as_str() {
                    $(Some(name) if name == $crate::wire::identifier_name(stringify!($variant)) => Ok($ty::$variant),)*
                    _ => Err($crate::Mismatch(concat!("not a variant of ", stringify!($ty)))),
                }
            }
        }
    };
}

/// Declares a struct with named fields, or an enum whose variants carry
/// nothing, and implements [`Wire`] for it, so the type and its JSON form
/// cannot drift apart. Attributes and visibility pass through unchanged.
///
/// ```ignore
/// json::record! {
///     #[derive(Debug, PartialEq)]
///     pub struct Point { pub x: f64, pub y: f64, label: Option<String> }
/// }
/// json::record! {
///     pub enum Shape { Dot, Line }
/// }
/// ```
#[macro_export]
macro_rules! record {
    ($(#[$meta:meta])* $vis:vis struct $ty:ident { $($(#[$fmeta:meta])* $fvis:vis $field:ident : $fty:ty),* $(,)? }) => {
        $(#[$meta])* $vis struct $ty { $($(#[$fmeta])* $fvis $field: $fty),* }
        $crate::wire_struct!($ty { $($field),* });
    };
    ($(#[$meta:meta])* $vis:vis enum $ty:ident { $($(#[$vmeta:meta])* $variant:ident),* $(,)? }) => {
        $(#[$meta])* $vis enum $ty { $($(#[$vmeta])* $variant),* }
        $crate::wire_enum!($ty { $($variant),* });
    };
}

/// Why text did not read as the type that was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// The text is not JSON.
    Text(crate::Refused),
    /// The text is JSON, but not of this type's shape.
    Shape(Mismatch),
}

/// `value` written as JSON text.
pub fn to_string<T: Wire>(value: &T) -> String {
    crate::encode(&value.to_value())
}

/// JSON text read as a `T`.
pub fn from_str<T: Wire>(text: &str) -> Result<T, Unreadable> {
    let value = crate::decode(text).map_err(Unreadable::Text)?;
    T::from_value(&value).map_err(Unreadable::Shape)
}

#[cfg(test)]
mod tests;
