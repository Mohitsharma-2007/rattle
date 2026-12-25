// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! DynamoDB: `GetItem`, `PutItem`, `DeleteItem` and `Query` on one table.

use crate::{Attribute, Error, If, Item};
use aws::{base64, Api, Keys};
use client::Roots;
use json::Value;
use std::sync::Arc;
use std::time::Duration;

const TYPE: &str = "application/x-amz-json-1.0";

/// The longest answer. A page of a query has at most 1 MB of data; JSON makes that longer, up to six bytes for one.
const MAX_ANSWER: usize = 16 * 1024 * 1024;

/// The longest name or ARN of a table, by the service's reference.
const MAX_NAME: usize = 1024;

/// One table.
#[derive(Clone, Debug)]
pub struct Table {
    api: Api,
    name: String,
}

/// Which items of one partition, and in which order.
#[derive(Clone, Copy, Debug)]
pub struct Query<'a> {
    /// The name of the partition key, and its value.
    pub partition: (&'a str, &'a Attribute),
    /// The name of the sort key, and the part of its values to read. `None`: all.
    pub sort: Option<(&'a str, Range<'a>)>,
    /// From the last sort key to the first.
    pub descending: bool,
    /// The most items in a page.
    pub limit: Option<u32>,
    /// `Page::next` of the page before.
    pub after: Option<&'a Item>,
}

impl<'a> Query<'a> {
    /// All items of a partition, from the first sort key on.
    pub fn all(name: &'a str, value: &'a Attribute) -> Query<'a> {
        Query { partition: (name, value), sort: None, descending: false, limit: None, after: None }
    }
}

/// A part of the values of a sort key.
#[derive(Clone, Copy, Debug)]
pub enum Range<'a> {
    Equals(&'a Attribute),
    Below(&'a Attribute),
    AtMost(&'a Attribute),
    Above(&'a Attribute),
    AtLeast(&'a Attribute),
    /// Both ends are a part of it.
    Between(&'a Attribute, &'a Attribute),
    /// Not for numbers.
    StartsWith(&'a Attribute),
}

/// Some of the items that a query asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub items: Vec<Item>,
    /// If there may be more: what goes into `Query::after`. A page can have no items and still have this.
    pub next: Option<Item>,
}

impl Table {
    /// The table called `name` in `region`. The certificate of the service has to chain to one of `roots`.
    pub fn new(region: &str, name: &str, keys: Keys, roots: Arc<Roots>) -> Result<Table, Error> {
        Table::over(Api::new("dynamodb", TYPE, region, keys, roots)?, name)
    }

    /// The same at another address: a private endpoint, or an emulator on this machine. A plain `http` address of
    /// another machine is refused.
    pub fn at(address: &str, region: &str, name: &str, keys: Keys, roots: Arc<Roots>) -> Result<Table, Error> {
        Table::over(Api::at(address, "dynamodb", TYPE, region, keys, roots)?, name)
    }

    fn over(api: Api, name: &str) -> Result<Table, Error> {
        if name.is_empty() || name.len() > MAX_NAME {
            return Err(Error::BadName("the name of a table has 1 to 1024 bytes"));
        }
        Ok(Table { api: api.limits(Duration::from_secs(10), MAX_ANSWER), name: name.to_string() })
    }

    /// The item with this key, as the last write left it. `key` has the partition key and, if the table has one, the
    /// sort key.
    pub fn get(&self, key: &Item) -> Result<Option<Item>, Error> {
        let answer = self.call("GetItem", vec![field("Key", map(key)), field("ConsistentRead", Value::Bool(true))])?;
        answer.get("Item").map(|item| read_item(item).ok_or(Error::Unreadable)).transpose()
    }

    /// Writes the whole item. One with the same key that is there already is gone after this.
    pub fn put(&self, item: &Item, condition: If<'_>) -> Result<(), Error> {
        self.write("PutItem", field("Item", map(item)), condition)
    }

    /// Deletes the item with this key. With `If::Always` it is no error when there is none.
    pub fn delete(&self, key: &Item, condition: If<'_>) -> Result<(), Error> {
        self.write("DeleteItem", field("Key", map(key)), condition)
    }

    /// One page of the items that `query` asks for, as the last writes left them.
    pub fn query(&self, query: &Query<'_>) -> Result<Page, Error> {
        let mut expression = Expression::default();
        let mut text = format!("{} = {}", expression.name(query.partition.0), expression.value(query.partition.1));
        if let Some((name, range)) = query.sort {
            let name = expression.name(name);
            let mut value = |attribute| expression.value(attribute);
            text += " AND ";
            text += &match range {
                Range::Equals(a) => format!("{name} = {}", value(a)),
                Range::Below(a) => format!("{name} < {}", value(a)),
                Range::AtMost(a) => format!("{name} <= {}", value(a)),
                Range::Above(a) => format!("{name} > {}", value(a)),
                Range::AtLeast(a) => format!("{name} >= {}", value(a)),
                Range::Between(a, b) => format!("{name} BETWEEN {} AND {}", value(a), value(b)),
                Range::StartsWith(a) => format!("begins_with({name}, {})", value(a)),
            };
        }
        let mut asked = vec![field("ConsistentRead", Value::Bool(true)), field("ScanIndexForward", Value::Bool(!query.descending))];
        asked.extend(query.limit.map(|limit| field("Limit", Value::Number(f64::from(limit)))));
        asked.extend(query.after.map(|key| field("ExclusiveStartKey", map(key))));
        asked.extend(expression.fields("KeyConditionExpression", text));
        read_page(&self.call("Query", asked)?).ok_or(Error::Unreadable)
    }

    fn write(&self, action: &str, what: (String, Value), condition: If<'_>) -> Result<(), Error> {
        let mut expression = Expression::default();
        let text = match condition {
            If::Always => None,
            If::Absent(name) => Some(format!("attribute_not_exists({})", expression.name(name))),
            If::Equals(name, value) => Some(format!("{} = {}", expression.name(name), expression.value(value))),
        };
        let mut asked = vec![what];
        if let Some(text) = text {
            asked.extend(expression.fields("ConditionExpression", text));
        }
        self.call(action, asked).map(|_| ())
    }

    fn call(&self, action: &str, mut asked: Vec<(String, Value)>) -> Result<Value, Error> {
        asked.push(field("TableName", Value::String(self.name.clone())));
        match self.api.call(&format!("DynamoDB_20120810.{action}"), &Value::Object(asked.into()))? {
            answer @ Value::Object(_) => Ok(answer),
            _ => Err(Error::Unreadable),
        }
    }
}

/// The names and values that an expression speaks of. In the expression itself stand only `#0`, `#1`, `:0`, `:1`.
#[derive(Default)]
struct Expression {
    names: Vec<(String, Value)>,
    values: Vec<(String, Value)>,
}

impl Expression {
    fn name(&mut self, name: &str) -> String {
        let short = format!("#{}", self.names.len());
        self.names.push((short.clone(), Value::String(name.to_string())));
        short
    }

    fn value(&mut self, value: &Attribute) -> String {
        let short = format!(":{}", self.values.len());
        self.values.push((short.clone(), write(value)));
        short
    }

    /// The fields of the request, with `text` as the expression. The service refuses an empty list of values.
    fn fields(self, kind: &str, text: String) -> Vec<(String, Value)> {
        let mut fields = vec![field(kind, Value::String(text)), field("ExpressionAttributeNames", Value::Object(self.names.into()))];
        if !self.values.is_empty() {
            fields.push(field("ExpressionAttributeValues", Value::Object(self.values.into())));
        }
        fields
    }
}

fn field(name: &str, value: Value) -> (String, Value) {
    (name.to_string(), value)
}

fn map(item: &Item) -> Value {
    Value::Object(item.iter().map(|(name, value)| (name.clone(), write(value))).collect())
}

/// `{"S": "text"}` and so on: one field, named after the type.
fn write(value: &Attribute) -> Value {
    let texts = |all: &[String]| Value::Array(all.iter().map(|text| Value::String(text.clone())).collect());
    let (name, value) = match value {
        Attribute::Text(text) => ("S", Value::String(text.clone())),
        Attribute::Number(digits) => ("N", Value::String(digits.clone())),
        Attribute::Bytes(bytes) => ("B", Value::String(base64::encode(bytes))),
        Attribute::Bool(yes) => ("BOOL", Value::Bool(*yes)),
        Attribute::Null => ("NULL", Value::Bool(true)),
        Attribute::List(all) => ("L", Value::Array(all.iter().map(write).collect())),
        Attribute::Map(item) => ("M", map(item)),
        Attribute::TextSet(all) => ("SS", texts(all)),
        Attribute::NumberSet(all) => ("NS", texts(all)),
        Attribute::BytesSet(all) => ("BS", Value::Array(all.iter().map(|bytes| Value::String(base64::encode(bytes))).collect())),
    };
    Value::Object(vec![field(name, value)].into())
}

/// The other way. `None` for a type that is not known here.
fn read(value: &Value) -> Option<Attribute> {
    let Value::Object(fields) = value else { return None };
    let [(name, value)] = fields.as_slice() else { return None };
    let text = |value: &Value| value.as_str().map(str::to_string);
    let bytes = |value: &Value| base64::decode(value.as_str()?);
    Some(match (name.as_str(), value) {
        ("S", value) => Attribute::Text(text(value)?),
        ("N", value) => Attribute::Number(text(value)?),
        ("B", value) => Attribute::Bytes(bytes(value)?),
        ("BOOL", Value::Bool(yes)) => Attribute::Bool(*yes),
        ("NULL", Value::Bool(true)) => Attribute::Null,
        ("L", Value::Array(all)) => Attribute::List(all.iter().map(read).collect::<Option<_>>()?),
        ("M", value) => Attribute::Map(read_item(value)?),
        ("SS", Value::Array(all)) => Attribute::TextSet(all.iter().map(text).collect::<Option<_>>()?),
        ("NS", Value::Array(all)) => Attribute::NumberSet(all.iter().map(text).collect::<Option<_>>()?),
        ("BS", Value::Array(all)) => Attribute::BytesSet(all.iter().map(bytes).collect::<Option<_>>()?),
        _ => return None,
    })
}

fn read_item(value: &Value) -> Option<Item> {
    let Value::Object(fields) = value else { return None };
    fields.iter().map(|(name, value)| Some((name.clone(), read(value)?))).collect()
}

fn read_page(answer: &Value) -> Option<Page> {
    let Value::Array(items) = answer.get("Items")? else { return None };
    let next = match answer.get("LastEvaluatedKey") {
        Some(key) => Some(read_item(key)?),
        None => None,
    };
    Some(Page { items: items.iter().map(read_item).collect::<Option<_>>()?, next })
}

impl From<aws::Error> for Error {
    fn from(error: aws::Error) -> Error {
        match error {
            aws::Error::BadAddress(why) | aws::Error::BadKey(why) => Error::BadName(why),
            aws::Error::Refused(status, word) => match word.as_str() {
                "ConditionalCheckFailedException" => Error::Changed,
                "ThrottlingException" | "ProvisionedThroughputExceededException" | "RequestLimitExceeded" => Error::Busy,
                "ResourceNotFoundException" => Error::NoTable,
                "AccessDeniedException" => Error::Forbidden,
                _ => Error::Service(status, word),
            },
            aws::Error::Connection(error) => Error::Connection(error),
            aws::Error::Unreadable => Error::Unreadable,
        }
    }
}
