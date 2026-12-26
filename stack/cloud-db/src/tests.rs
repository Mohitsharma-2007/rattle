// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The properties the module docs claim, over a socket on this machine. The answers have the form of the service's own
//! reference.

use crate::dynamodb::{Page, Query, Range, Table};
use crate::{Attribute, Error, If, Item};
use aws::Keys;
use client::Roots;
use object_store::Header;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

/// What arrived at the service.
struct Got {
    first: String,
    fields: Vec<Header>,
    body: String,
}

impl Got {
    fn field(&self, name: &str) -> Option<&str> {
        self.fields.iter().find(|h| h.name == name).map(|h| h.value.as_str())
    }
}

/// Answers one request on `listener` and gives it back.
fn serve(listener: TcpListener, status: u16, answer: &str) -> Got {
    let (mut stream, _) = listener.accept().unwrap();
    let (mut head, mut byte) = (Vec::new(), [0]);
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap();
    let mut lines = head.trim_end().split("\r\n");
    let first = lines.next().unwrap().to_string();
    let fields = lines.map(|line| line.split_once(':').unwrap()).map(|(n, v)| Header::new(n, v)).collect();
    let mut got = Got { first, fields, body: String::new() };
    let mut body = vec![0; got.field("content-length").unwrap().parse().unwrap()];
    stream.read_exact(&mut body).unwrap();
    got.body = String::from_utf8(body).unwrap();
    // The client may have closed already, when the answer is over its limit.
    let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n{answer}", answer.len());
    got
}

/// What `request` sends to a table called `Thread` that gives this answer, and what comes of it.
fn ask<T>(status: u16, answer: &str, request: impl FnOnce(&Table) -> Result<T, Error>) -> (Got, Result<T, Error>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let table = table(&address, "Thread").unwrap();
    std::thread::scope(|scope| {
        let served = scope.spawn(move || serve(listener, status, answer));
        let result = request(&table);
        (served.join().unwrap(), result)
    })
}

fn table(address: &str, name: &str) -> Result<Table, Error> {
    // The example key of the AWS documentation.
    let keys = Keys::new("AKIDEXAMPLE", "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", None).unwrap();
    Table::at(address, "eu-central-1", name, keys, Arc::new(Roots::new()))
}

fn item(attributes: &[(&str, Attribute)]) -> Item {
    attributes.iter().map(|(name, value)| (name.to_string(), value.clone())).collect()
}

fn key() -> Item {
    item(&[("ForumName", "Amazon DynamoDB".into()), ("Subject", "How?".into())])
}

const KEY: &str = r#"{"ForumName":{"S":"Amazon DynamoDB"},"Subject":{"S":"How?"}}"#;

/// Every type, and as the service writes it.
fn every_type() -> (Item, String) {
    let inner = item(&[("Name", "Joe".into()), ("Age", 35.into())]);
    let all = item(&[
        ("b", Attribute::Bytes(vec![0, 255, 254, 1])),
        ("bool", Attribute::Bool(false)),
        ("bs", Attribute::BytesSet(vec![b"Sunny".to_vec(), b"Rainy".to_vec()])),
        ("l", Attribute::List(vec!["Cookies".into(), Attribute::Map(inner)])),
        // More digits than a binary number of 64 bits holds.
        ("n", Attribute::Number("12345678901234567890123456789012345678".to_string())),
        ("ns", Attribute::NumberSet(vec!["42.2".to_string(), "-19".to_string()])),
        ("null", Attribute::Null),
        ("s", "a \"b\" é".into()),
        ("ss", Attribute::TextSet(vec!["Giraffe".to_string(), "Hippo".to_string()])),
    ]);
    let text = [
        r#"{"b":{"B":"AP/+AQ=="},"bool":{"BOOL":false},"bs":{"BS":["U3Vubnk=","UmFpbnk="]},"#,
        r#""l":{"L":[{"S":"Cookies"},{"M":{"Age":{"N":"35"},"Name":{"S":"Joe"}}}]},"#,
        r#""n":{"N":"12345678901234567890123456789012345678"},"ns":{"NS":["42.2","-19"]},"null":{"NULL":true},"#,
        r#""s":{"S":"a \"b\" é"},"ss":{"SS":["Giraffe","Hippo"]}}"#,
    ];
    (all, text.concat())
}

#[test]
fn an_item_is_read_by_its_key() {
    let (all, text) = every_type();
    let (got, read) = ask(200, &format!(r#"{{"Item":{text}}}"#), |table| table.get(&key()));
    assert_eq!(read, Ok(Some(all)));
    assert_eq!((got.first.as_str(), got.field("x-amz-target")), ("POST / HTTP/1.1", Some("DynamoDB_20120810.GetItem")));
    assert_eq!(got.field("content-type"), Some("application/x-amz-json-1.0"));
    assert!(got.field("authorization").unwrap().contains("/eu-central-1/dynamodb/aws4_request"));
    assert_eq!(got.body, format!(r#"{{"Key":{KEY},"ConsistentRead":true,"TableName":"Thread"}}"#));
    assert_eq!(ask(200, "{}", |table| table.get(&key())).1, Ok(None));
}

#[test]
fn an_item_is_written_whole() {
    let (all, text) = every_type();
    let (got, done) = ask(200, "{}", |table| table.put(&all, If::Always));
    assert_eq!((done, got.field("x-amz-target")), (Ok(()), Some("DynamoDB_20120810.PutItem")));
    assert_eq!(got.body, format!(r#"{{"Item":{text},"TableName":"Thread"}}"#));
}

#[test]
fn an_item_is_deleted_by_its_key() {
    let (got, done) = ask(200, "{}", |table| table.delete(&key(), If::Always));
    assert_eq!((done, got.field("x-amz-target")), (Ok(()), Some("DynamoDB_20120810.DeleteItem")));
    assert_eq!(got.body, format!(r#"{{"Key":{KEY},"TableName":"Thread"}}"#));
}

#[test]
fn a_write_fails_when_the_item_changed_meanwhile() {
    let refused = r#"{"__type":"com.amazonaws.dynamodb.v20120810#ConditionalCheckFailedException","message":"The conditional request failed"}"#;
    let absent = r##""ConditionExpression":"attribute_not_exists(#0)","ExpressionAttributeNames":{"#0":"Subject"},"TableName":"Thread"}"##;
    let equals = concat!(
        r##""ConditionExpression":"#0 = :0","ExpressionAttributeNames":{"#0":"Version"},"##,
        r#""ExpressionAttributeValues":{":0":{"N":"7"}},"TableName":"Thread"}"#
    );
    let seven = 7.into();
    for (condition, sent) in [(If::Absent("Subject"), absent), (If::Equals("Version", &seven), equals)] {
        let (got, done) = ask(400, refused, |table| table.put(&key(), condition));
        assert_eq!((done, got.body), (Err(Error::Changed), format!(r#"{{"Item":{KEY},{sent}"#)));
        let (got, done) = ask(400, refused, |table| table.delete(&key(), condition));
        assert_eq!((done, got.body), (Err(Error::Changed), format!(r#"{{"Key":{KEY},{sent}"#)));
        assert_eq!(ask(200, "{}", |table| table.put(&key(), condition)).1, Ok(()));
    }
}

#[test]
fn a_query_reads_page_after_page() {
    let forum = "Amazon DynamoDB".into();
    let first = format!(r#"{{"Count":1,"Items":[{KEY}],"LastEvaluatedKey":{KEY},"ScannedCount":1}}"#);
    let (got, page) = ask(200, &first, |table| table.query(&Query::all("ForumName", &forum)));
    assert_eq!(page, Ok(Page { items: vec![key()], next: Some(key()) }));
    assert_eq!(got.field("x-amz-target"), Some("DynamoDB_20120810.Query"));
    let rest = concat!(
        r##""KeyConditionExpression":"#0 = :0","ExpressionAttributeNames":{"#0":"ForumName"},"##,
        r#""ExpressionAttributeValues":{":0":{"S":"Amazon DynamoDB"}},"TableName":"Thread"}"#
    );
    assert_eq!(got.body, format!(r#"{{"ConsistentRead":true,"ScanIndexForward":true,{rest}"#));

    let after = key();
    let query = Query { descending: true, limit: Some(3), after: Some(&after), ..Query::all("ForumName", &forum) };
    let (got, page) = ask(200, r#"{"Count":0,"Items":[],"ScannedCount":0}"#, |table| table.query(&query));
    assert_eq!(page, Ok(Page { items: vec![], next: None }));
    assert_eq!(got.body, format!(r#"{{"ConsistentRead":true,"ScanIndexForward":false,"Limit":3,"ExclusiveStartKey":{KEY},{rest}"#));
}

#[test]
fn a_query_reads_a_part_of_the_sort_keys() {
    let (forum, a, b) = ("f".into(), "a".into(), "b".into());
    for (range, text) in [
        (Range::Equals(&a), "#1 = :1"),
        (Range::Below(&a), "#1 < :1"),
        (Range::AtMost(&a), "#1 <= :1"),
        (Range::Above(&a), "#1 > :1"),
        (Range::AtLeast(&a), "#1 >= :1"),
        (Range::Between(&a, &b), "#1 BETWEEN :1 AND :2"),
        (Range::StartsWith(&a), "begins_with(#1, :1)"),
    ] {
        let query = Query { sort: Some(("Subject", range)), ..Query::all("ForumName", &forum) };
        let (got, _) = ask(200, r#"{"Items":[]}"#, |table| table.query(&query));
        let last = if matches!(range, Range::Between(..)) { r#",":2":{"S":"b"}"# } else { "" };
        let sent = format!(
            r##""KeyConditionExpression":"#0 = :0 AND {text}","ExpressionAttributeNames":{{"#0":"ForumName","#1":"Subject"}},"ExpressionAttributeValues":{{":0":{{"S":"f"}},":1":{{"S":"a"}}{last}}}"##
        );
        assert!(got.body.contains(&sent), "{}", got.body);
    }
}

#[test]
fn no_name_or_value_is_a_part_of_an_expression() {
    let evil = r#"x = :0 OR attribute_exists(y)"#;
    let value = evil.into();
    let requests: [&dyn Fn(&Table) -> Result<(), Error>; 4] = [
        &|table| table.put(&Item::new(), If::Absent(evil)),
        &|table| table.put(&Item::new(), If::Equals(evil, &value)),
        &|table| table.delete(&Item::new(), If::Equals(evil, &value)),
        &|table| table.query(&Query { sort: Some((evil, Range::Equals(&value))), ..Query::all(evil, &value) }).map(|_| ()),
    ];
    for request in requests {
        let body = json::decode(&ask(200, r#"{"Items":[]}"#, request).0.body).unwrap();
        let text = body.get("ConditionExpression").or(body.get("KeyConditionExpression")).and_then(|t| t.as_str()).unwrap();
        assert!(!text.contains('x') || text == "attribute_not_exists(#0)", "{text}");
    }
}

#[test]
fn what_cannot_be_read_whole_is_an_error() {
    for bad in [
        r#"{"new":{"T":"1"}}"#, r#"{"a":{}}"#, r#"{"a":{"S":"1","N":"1"}}"#, r#"{"a":"1"}"#, r#"{"a":{"N":1}}"#,
        r#"{"a":{"B":"Zg="}}"#, r#"{"a":{"NULL":false}}"#, r#"{"a":{"BOOL":"true"}}"#, r#"{"a":{"L":[{"T":"1"}]}}"#,
        r#"{"a":{"M":{"b":{"T":"1"}}}}"#, r#"{"a":{"SS":["1",2]}}"#, r#"{"a":{"NS":["1",2]}}"#, r#"{"a":{"BS":["Zg"]}}"#, "[]",
    ] {
        let one = ask(200, &format!(r#"{{"Item":{bad}}}"#), |table| table.get(&key())).1;
        assert_eq!(one, Err(Error::Unreadable), "{bad}");
        let value = "f".into();
        for page in [format!(r#"{{"Items":[{KEY},{bad}]}}"#), format!(r#"{{"Items":[],"LastEvaluatedKey":{bad}}}"#)] {
            let page = ask(200, &page, |table| table.query(&Query::all("ForumName", &value))).1;
            assert_eq!(page, Err(Error::Unreadable), "{bad}");
        }
    }
    let value = "f".into();
    assert_eq!(ask(200, "{}", |table| table.query(&Query::all("ForumName", &value))).1, Err(Error::Unreadable));
    // Not an answer of this service: "no such item" would be a guess.
    assert_eq!(ask(200, "[]", |table| table.get(&key())).1, Err(Error::Unreadable));
}

#[test]
fn refusals_are_told_apart() {
    let refused = |status, word: &str| {
        let answer = format!(r#"{{"__type":"com.amazonaws.dynamodb.v20120810#{word}","message":"no"}}"#);
        ask(status, &answer, |table| table.get(&key())).1.unwrap_err()
    };
    for word in ["ThrottlingException", "ProvisionedThroughputExceededException", "RequestLimitExceeded"] {
        assert_eq!(refused(400, word), Error::Busy);
    }
    assert_eq!(refused(400, "ResourceNotFoundException"), Error::NoTable);
    assert_eq!(refused(400, "AccessDeniedException"), Error::Forbidden);
    assert_eq!(refused(500, "InternalServerError"), Error::Service(500, "InternalServerError".to_string()));
}

#[test]
fn a_page_of_the_longest_items_is_read() {
    // 1 MB of data, each byte as six in the answer.
    let long = "\\u0001".repeat(1_000_000);
    let value = "f".into();
    let page = ask(200, &format!(r#"{{"Items":[{{"a":{{"S":"{long}"}}}}]}}"#), |table| table.query(&Query::all("f", &value))).1.unwrap();
    assert_eq!(page.items[0]["a"], "\u{1}".repeat(1_000_000).as_str().into());
    let over = " ".repeat(16 * 1024 * 1024 + 1);
    let error = ask(200, &over, |table| table.get(&key())).1;
    assert!(matches!(error, Err(Error::Connection(client::Error::TooLarge(_)))), "{error:?}");
}

#[test]
fn a_table_has_a_name() {
    let at = |name: &str| table("http://127.0.0.1:1", name).map(|_| ());
    assert_eq!((at("t"), at(&"t".repeat(1024))), (Ok(()), Ok(())));
    assert!(matches!((at(""), at(&"t".repeat(1025))), (Err(Error::BadName(_)), Err(Error::BadName(_)))));
    assert_eq!(table("http://10.0.0.1", "t").map(|_| ()), Err(Error::BadName("another machine is reached over https only")));
    let new = Table::new("eu-central-1", "t", Keys::new("A", "b", None).unwrap(), Arc::new(Roots::new())).unwrap();
    assert!(format!("{new:?}").contains(r#""https://dynamodb.eu-central-1.amazonaws.com""#), "{new:?}");
}
