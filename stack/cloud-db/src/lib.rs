// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! `cloud_db`: reads and writes items in a document or key-value database of a cloud. See issue #1429. DynamoDB of
//! AWS (`dynamodb`) is the one database so far.
//!
//! Owns: `Attribute`, `Item`, `If`, `Error`, and one module for each database. Never absorbs: making or changing a
//! table, an object mapper, or a cache.
//!
//! The properties it keeps, tested in `tests.rs`: a write with a condition changes nothing when the condition does
//! not hold, and says so (`Error::Changed`); names and values of the caller are never a part of an expression, so
//! none can change what is asked; numbers keep every digit; an item that cannot be read whole is an error, never an
//! item with less in it; an error holds nothing of an item; no request is sent twice.

use std::collections::BTreeMap;
use std::fmt;

pub mod dynamodb;
#[cfg(test)]
mod tests;

/// An item: its attributes by name.
pub type Item = BTreeMap<String, Attribute>;

/// The value of an attribute.
#[derive(Clone, Debug, PartialEq)]
pub enum Attribute {
    Text(String),
    /// A number in decimal digits, as text, so that none is lost: the database keeps 38.
    Number(String),
    Bytes(Vec<u8>),
    Bool(bool),
    Null,
    List(Vec<Attribute>),
    Map(Item),
    /// The three sets. The database refuses an empty one and one with a value twice, and gives them back in any order.
    TextSet(Vec<String>),
    NumberSet(Vec<String>),
    BytesSet(Vec<Vec<u8>>),
}

impl From<&str> for Attribute {
    fn from(text: &str) -> Attribute {
        Attribute::Text(text.to_string())
    }
}

impl From<i64> for Attribute {
    fn from(number: i64) -> Attribute {
        Attribute::Number(number.to_string())
    }
}

/// What has to be true of the item that is there now, or the write is not done.
#[derive(Clone, Copy, Debug)]
pub enum If<'a> {
    /// Write in any case.
    Always,
    /// It has no attribute of this name. With the name of the key: there is no such item.
    Absent(&'a str),
    /// Its attribute of this name has this value: nobody changed it since it was read. This needs an attribute that
    /// every write changes, such as a counter.
    Equals(&'a str, &'a Attribute),
}

/// Why a request was not done. No text in it is or holds an item or a key of the account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The address, the region or the name of the table is not one that is used here. Says why.
    BadName(&'static str),
    /// The condition of the write did not hold. Nothing was written.
    Changed,
    /// Too many requests for now. Nothing was written: the same can be sent again after a while.
    Busy,
    /// There is no such table.
    NoTable,
    /// The account may not do this.
    Forbidden,
    /// Any other refusal: its status, and the service's word for it if there is one. After a status from 500 on, a
    /// write may have been done.
    Service(u16, String),
    /// No answer. A write may have been done.
    Connection(client::Error),
    /// The answer is not what the service sends. A write may have been done.
    Unreadable,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadName(why) => f.write_str(why),
            Error::Changed => f.write_str("the condition of the write did not hold"),
            Error::Busy => f.write_str("too many requests for now"),
            Error::NoTable => f.write_str("no such table"),
            Error::Forbidden => f.write_str("the account may not do this"),
            Error::Service(status, word) => write!(f, "the service answered {status} {word}"),
            Error::Connection(error) => write!(f, "no answer: {error:?}"),
            Error::Unreadable => f.write_str("the answer cannot be read"),
        }
    }
}

impl std::error::Error for Error {}
