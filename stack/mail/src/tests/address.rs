//! Addresses: what is taken and what it is taken apart into, the place and the reason of each mistake, lists, limits,
//! and that nothing but a checked address comes out in a header or in an SMTP command.

use super::{basic_message, fake_server, header_field};
use crate::address::{Error, ErrorKind, Mailbox, MAX_ADDRESS, MAX_LIST, MAX_LOCAL_PART, MAX_NAME};
use crate::message::Error as MessageError;
use crate::smtp::{Client, Error as SmtpError, Options};

/// What a mailbox is made of: its name, its local part and its domain.
fn parts(mailbox: &Mailbox) -> (Option<&str>, &str, &str) {
    (mailbox.name(), mailbox.local_part(), mailbox.domain())
}

fn error(at: usize, kind: ErrorKind) -> Error {
    Error { at, kind }
}

#[test]
fn an_address_is_taken_apart() {
    let cases = [
        ("user@example.com", None, "user", "example.com"),
        ("  user@example.com\t", None, "user", "example.com"),
        ("<user@example.com>", None, "user", "example.com"),
        ("root@localhost", None, "root", "localhost"),
        ("First.Last+tag@Sub-Domain.example", None, "First.Last+tag", "Sub-Domain.example"),
        ("!#$%&'*+-/?=^_`{|}~@3com.example", None, "!#$%&'*+-/?=^_`{|}~", "3com.example"),
        ("a?=b@xn--mller-kva.example", None, "a?=b", "xn--mller-kva.example"),
        // Digits: only a last label of nothing else is refused.
        ("user@163.com", None, "user", "163.com"),
        ("user@host1", None, "user", "host1"),
        ("user@3com", None, "user", "3com"),
        // A quoted local part.
        ("\"john smith\"@example.com", None, "john smith", "example.com"),
        ("\"a@b, <c> \\\"d\\\" \\\\ \\e\"@example.com", None, "a@b, <c> \"d\" \\ e", "example.com"),
        ("\"\"@example.com", None, "", "example.com"),
        // IP addresses.
        ("user@[192.0.2.1]", None, "user", "[192.0.2.1]"),
        ("user@[IPv6:2001:db8::1]", None, "user", "[IPv6:2001:db8::1]"),
        ("user@[ipv6:::ffff:192.0.2.1]", None, "user", "[IPv6:::ffff:192.0.2.1]"),
        ("user@[IPv6:2001:DB8:0:0:0:0:0:1]", None, "user", "[IPv6:2001:db8::1]"),
        // RFC 5321 has `::` for two groups or more.
        ("user@[IPv6:1:2:3:4:5:6:7::]", None, "user", "[IPv6:1:2:3:4:5:6:7:0]"),
        // Names, in quotes and without.
        ("Alice <alice@example.com>", Some("Alice"), "alice", "example.com"),
        ("Alice<alice@example.com>", Some("Alice"), "alice", "example.com"),
        ("Alice \t Smith  <alice@example.com> ", Some("Alice Smith"), "alice", "example.com"),
        ("\"Smith, Alice\" <alice@example.com>", Some("Smith, Alice"), "alice", "example.com"),
        ("\"bob@example.com\" <alice@example.com>", Some("bob@example.com"), "alice", "example.com"),
        ("\"a <b@example.org>\" <alice@example.com>", Some("a <b@example.org>"), "alice", "example.com"),
        ("\"Alice \\\"The Boss\\\" \\\\ Q. (x)\" <alice@example.com>", Some("Alice \"The Boss\" \\ Q. (x)"), "alice", "example.com"),
        ("\"Dr.\" Alice \"B. C.\" <alice@example.com>", Some("Dr. Alice B. C."), "alice", "example.com"),
        ("\"a\tb\" <alice@example.com>", Some("a\tb"), "alice", "example.com"),
        // Two words with a space between them, so there is no `=?`.
        ("\"=\" \"?x\" <a@b.example>", Some("= ?x"), "a", "b.example"),
        ("J\u{f6}rg \"M\u{fc}ller\" \u{674e} <j@example.com>", Some("J\u{f6}rg M\u{fc}ller \u{674e}"), "j", "example.com"),
        ("a=b <x@y>", Some("a=b"), "x", "y"),
        // Words are apart by one space, also an empty one.
        ("\"\" Bob <b@example.com>", Some(" Bob"), "b", "example.com"),
        // An empty name is none.
        ("\"\" <alice@example.com>", None, "alice", "example.com"),
    ];
    for (text, name, local, domain) in cases {
        let mailbox = Mailbox::parse(text).unwrap_or_else(|error| panic!("{text:?}: {error}"));
        assert_eq!(parts(&mailbox), (name, local, domain), "{text:?}");
    }
}

#[test]
fn an_address_is_written_with_as_few_quotes_as_it_can_have() {
    let cases = [
        ("Alice <alice@example.com>", "alice@example.com", "\"Alice\" <alice@example.com>"),
        ("\"\" <\"alice\"@example.com>", "alice@example.com", "alice@example.com"),
        ("\"a.b\"@example.com", "a.b@example.com", "a.b@example.com"),
        ("\"john smith\"@example.com", "\"john smith\"@example.com", "\"john smith\"@example.com"),
        ("\"a..b\"@example.com", "\"a..b\"@example.com", "\"a..b\"@example.com"),
        ("\".a\"@example.com", "\".a\"@example.com", "\".a\"@example.com"),
        ("\"\"@example.com", "\"\"@example.com", "\"\"@example.com"),
        ("\"a\\ \\b\\\"\\\\\"@example.com", "\"a b\\\"\\\\\"@example.com", "\"a b\\\"\\\\\"@example.com"),
        ("\"M\u{fc}ller, \\\"H\\\"\" <h@example.com>", "h@example.com", "\"M\u{fc}ller, \\\"H\\\"\" <h@example.com>"),
    ];
    for (text, address, whole) in cases {
        let mailbox = Mailbox::parse(text).unwrap();
        assert_eq!((mailbox.address().as_str(), mailbox.to_string().as_str()), (address, whole), "{text:?}");
    }
}

/// Texts that are not one address, with the place and the reason.
const MISTAKES: &[(&str, usize, ErrorKind)] = &[
    ("", 0, ErrorKind::Empty),
    (" \t", 2, ErrorKind::Empty),
    ("<>", 1, ErrorKind::Empty),
    ("Name <>", 6, ErrorKind::Empty),
    ("Name <", 6, ErrorKind::Empty),
    ("<, x@y>", 1, ErrorKind::Empty),
    ("user", 4, ErrorKind::NoAt),
    ("john.smith", 10, ErrorKind::NoAt),
    ("Alice Smith", 11, ErrorKind::NoAt),
    ("john.smith, x@y", 10, ErrorKind::NoAt),
    ("M\u{fc}ller, Hans <hans@example.com>", 7, ErrorKind::NoAt),
    ("<user>", 5, ErrorKind::NoAt),
    ("<user, x@y>", 5, ErrorKind::NoAt),
    ("Name <user", 10, ErrorKind::NoAt),
    ("@host", 0, ErrorKind::NoLocalPart),
    ("Name <@host>", 6, ErrorKind::NoLocalPart),
    ("<@host:25>", 1, ErrorKind::NoLocalPart),
    ("user@", 5, ErrorKind::NoDomain),
    ("user@ host", 5, ErrorKind::NoDomain),
    ("<user@>", 6, ErrorKind::NoDomain),
    ("user@@host", 5, ErrorKind::SecondAt),
    ("user@a@b", 6, ErrorKind::SecondAt),
    ("<user@a@b>", 7, ErrorKind::SecondAt),
    (".user@host", 0, ErrorKind::Dot),
    ("user.@host", 4, ErrorKind::Dot),
    ("user..name@host", 5, ErrorKind::Dot),
    ("user@.host", 5, ErrorKind::Dot),
    ("user@host.", 9, ErrorKind::Dot),
    ("Name <user@a..b>", 13, ErrorKind::Dot),
    ("user @host", 4, ErrorKind::Space),
    ("Name <user @host>", 10, ErrorKind::Space),
    ("Name <user name@host>", 10, ErrorKind::Space),
    ("< user@host>", 1, ErrorKind::Space),
    ("<user@host >", 10, ErrorKind::Space),
    ("<user@host\t>", 10, ErrorKind::Space),
    ("<user\t@host>", 5, ErrorKind::Space),
    ("<\tuser@host>", 1, ErrorKind::Space),
    ("<user@ho st>", 8, ErrorKind::Space),
    ("user@-host", 5, ErrorKind::Label),
    ("user@host-", 9, ErrorKind::Label),
    ("user@a.-b", 7, ErrorKind::Label),
    ("user@a-.b", 6, ErrorKind::Label),
    ("user@ho_st", 7, ErrorKind::Label),
    ("user@b.ex!mple", 9, ErrorKind::Label),
    ("user@192.0.2.1", 5, ErrorKind::Literal),
    ("user@example.123", 5, ErrorKind::Literal),
    ("user@[192.0.2.256]", 5, ErrorKind::Literal),
    ("user@[192.0.2.1", 5, ErrorKind::Literal),
    ("user@[ 192.0.2.1 ]", 5, ErrorKind::Literal),
    ("user@[]", 5, ErrorKind::Literal),
    ("user@[2001:db8::1]", 5, ErrorKind::Literal),
    ("user@[IPv6:2001:db8]", 5, ErrorKind::Literal),
    ("user@[IPv6:192.0.2.1]", 5, ErrorKind::Literal),
    ("user@[IPv6:fe80::1%1]", 5, ErrorKind::Literal),
    ("user@[tag:value]", 5, ErrorKind::Literal),
    ("j\u{fc}rgen@example.com", 1, ErrorKind::NotAscii),
    ("J\u{fc}rgen <j\u{fc}rgen@example.com>", 10, ErrorKind::NotAscii),
    ("\"j\u{fc}\"@example.com", 2, ErrorKind::NotAscii),
    ("user@ex\u{e4}mple.com", 7, ErrorKind::NotAscii),
    // A no-break space, as it comes with a copied text.
    ("user@example.com\u{a0}", 16, ErrorKind::NotAscii),
    ("Name user@host>", 5, ErrorKind::NoOpeningBracket),
    ("\"Name\" user@host", 7, ErrorKind::NoOpeningBracket),
    ("bob@example.com <bob@example.com>", 3, ErrorKind::AtInName),
    ("\"b\"@example.com<bob@example.com>", 3, ErrorKind::AtInName),
    ("Name <user@host", 15, ErrorKind::NoClosingBracket),
    ("<user@host, x@y>", 10, ErrorKind::NoClosingBracket),
    ("<user@host;", 10, ErrorKind::NoClosingBracket),
    ("\"Name <user@host>", 0, ErrorKind::UnclosedQuote),
    ("Name \"x <user@host>", 5, ErrorKind::UnclosedQuote),
    ("\"a\\\"@host", 0, ErrorKind::UnclosedQuote),
    ("\"John \"The Boss\" Smith\" <j@example.com>", 7, ErrorKind::QuoteInWord),
    ("John\"Q\" <j@example.com>", 4, ErrorKind::QuoteInWord),
    ("J.\"Q\" <j@example.com>", 1, ErrorKind::DotInName),
    ("Name <user@host> trailing", 17, ErrorKind::AfterAddress),
    ("Name <user@host>>", 16, ErrorKind::AfterAddress),
    ("user@ho st", 8, ErrorKind::AfterAddress),
    ("user@host>", 9, ErrorKind::AfterAddress),
    ("user@host; x@y", 9, ErrorKind::AfterAddress),
    ("user@host:25", 9, ErrorKind::AfterAddress),
    ("user@[192.0.2.1]x", 16, ErrorKind::AfterAddress),
    ("user@host,", 9, ErrorKind::SecondAddress),
    ("a@b, c@d", 3, ErrorKind::SecondAddress),
    ("user@host (Name)", 10, ErrorKind::Comment),
    ("(Name) user@host", 0, ErrorKind::Comment),
    ("Name (x) <user@host>", 5, ErrorKind::Comment),
    ("user(x)@host", 4, ErrorKind::Comment),
    ("user@(x)host", 5, ErrorKind::Comment),
    ("<(x)user@host>", 1, ErrorKind::Comment),
    ("<user(x)@host>", 5, ErrorKind::Comment),
    ("<user@host(x)>", 10, ErrorKind::Comment),
    ("friends: a@b, c@d;", 7, ErrorKind::Group),
    ("undisclosed-recipients:;", 22, ErrorKind::Group),
    ("mailto:user@host", 6, ErrorKind::Group),
    ("=?UTF-8?Q?J=C3=B6rg?= <j@example.com>", 0, ErrorKind::EncodedWord),
    ("Mr =?UTF-8?Q?J=2E?= <j@example.com>", 3, ErrorKind::EncodedWord),
    ("x=?UTF-8?Q?a?= <j@example.com>", 1, ErrorKind::EncodedWord),
    ("=?UTF-8?Q?J?= \"Q\" <j@example.com>", 0, ErrorKind::EncodedWord),
    // In quotes, the place is that of the quoted string.
    ("\"=?UTF-8?Q?a?=\" <alice@example.com>", 0, ErrorKind::EncodedWord),
    ("\"=\\?UTF-8?Q?a?=\" <a@b.example>", 0, ErrorKind::EncodedWord),
    ("\"J\u{f6}rg =?x\" <j@example.com>", 0, ErrorKind::EncodedWord),
    ("Mr \"a =?\" B <a@b.example>", 3, ErrorKind::EncodedWord),
    ("a=?b@host", 0, ErrorKind::EncodedWord),
    ("Name <\"=?UTF-8?Q?a?=\"@host>", 6, ErrorKind::EncodedWord),
    // Without the backslash that it doesn't need, it is one.
    ("\"=\\?UTF-8?Q?a?=\"@host", 0, ErrorKind::EncodedWord),
    ("user@host\r\nBcc: x@y", 9, ErrorKind::Control),
    ("user\n@host", 4, ErrorKind::Control),
    ("\"a\rb\" <user@host>", 2, ErrorKind::Control),
    ("\"\\\0\" <user@host>", 2, ErrorKind::Control),
    ("user@host\u{7f}", 9, ErrorKind::Control),
    // NEXT LINE, which some programs end a line at.
    ("a\u{85} <user@host>", 1, ErrorKind::Control),
    ("\"a\tb\"@host", 2, ErrorKind::Control),
    ("AC\\DC <user@host>", 2, ErrorKind::Character),
    ("Name) <user@host>", 4, ErrorKind::Character),
    ("a;b@host", 1, ErrorKind::Character),
    (": user@host", 0, ErrorKind::Character),
    ("<<user@host>>", 1, ErrorKind::Character),
    ("<user:x@host>", 5, ErrorKind::Character),
    ("John Q. Public <j@example.com>", 6, ErrorKind::DotInName),
    ("John Smith Jr. <j@example.com>", 13, ErrorKind::DotInName),
    ("Dr. \"Smith\" <s@example.com>", 2, ErrorKind::DotInName),
    ("John Q. \u{dc}ber <j@example.com>", 6, ErrorKind::DotInName),
    ("user . name@host", 5, ErrorKind::DotInName),
    ("user. name@host", 4, ErrorKind::DotInName),
    ("Name <@a.example,@b:user@host>", 6, ErrorKind::Route),
    ("first.\"last\"@host", 6, ErrorKind::PartlyQuoted),
    ("\"first\".last@host", 7, ErrorKind::PartlyQuoted),
    ("<a\"b\"@host>", 2, ErrorKind::PartlyQuoted),
];

#[test]
fn each_mistake_has_its_place_and_its_reason() {
    for &(text, at, kind) in MISTAKES {
        assert_eq!(Mailbox::parse(text), Err(error(at, kind)), "{text:?}");
    }
}

#[test]
fn a_comma_splits_a_list_only_outside_quotes() {
    let text = "bob@example.com, \"Smith, Alice\" <alice@example.com>,\t\"a,b\"@example.com ,M\u{fc}ller <m@example.com>";
    let list = Mailbox::parse_list(text).unwrap();
    let found: Vec<_> = list.iter().map(parts).collect();
    let expected = [
        (None, "bob", "example.com"),
        (Some("Smith, Alice"), "alice", "example.com"),
        (None, "a,b", "example.com"),
        (Some("M\u{fc}ller"), "m", "example.com"),
    ];
    assert_eq!(found, expected);
    let found: Vec<_> = Mailbox::parse_list("a@[192.0.2.1], b@[192.0.2.2]").unwrap().iter().map(Mailbox::address).collect();
    assert_eq!(found, ["a@[192.0.2.1]", "b@[192.0.2.2]"]);
    // A list of one is what `parse` reads.
    assert_eq!(Mailbox::parse_list(" Alice <a@b>"), Mailbox::parse("Alice <a@b>").map(|mailbox| vec![mailbox]));
}

#[test]
fn a_mistake_in_a_list_is_placed_in_the_whole_text() {
    let cases = [
        ("", 0, ErrorKind::Empty),
        (",a@b", 0, ErrorKind::Empty),
        ("a@b,,c@d", 4, ErrorKind::Empty),
        ("a@b, ,c@d", 5, ErrorKind::Empty),
        ("a@b,", 4, ErrorKind::Empty),
        ("a@b, ", 5, ErrorKind::Empty),
        ("a@b; c@d", 3, ErrorKind::AfterAddress),
        ("a@b c@d", 4, ErrorKind::AfterAddress),
        // A name with a comma and no quotes.
        ("a@b, Smith, Alice <alice@example.com>", 10, ErrorKind::NoAt),
        ("a@b, c.@d", 6, ErrorKind::Dot),
        ("a@b (x, y), c@d", 4, ErrorKind::Comment),
        ("Alice <a@b, c@d", 10, ErrorKind::NoClosingBracket),
        ("a@b, \"c <c@d>, e@f", 5, ErrorKind::UnclosedQuote),
        ("a@b,\r\n c@d", 4, ErrorKind::Control),
    ];
    for (text, at, kind) in cases {
        assert_eq!(Mailbox::parse_list(text), Err(error(at, kind)), "{text:?}");
    }
    // Alone in a list, and as its last entry after `a@b, `, each mistake is
    // the same one. Only a comma means something else there.
    for &(text, at, kind) in MISTAKES.iter().filter(|(text, ..)| !text.contains(',')) {
        assert_eq!(Mailbox::parse_list(text), Err(error(at, kind)), "{text:?}");
        assert_eq!(Mailbox::parse_list(&format!("a@b, {text}")), Err(error(at + 5, kind)), "{text:?}");
    }
}

#[test]
fn each_limit_holds_at_its_last_byte() {
    // A local part, with the quotes and the backslashes that it needs.
    let local = "a".repeat(MAX_LOCAL_PART);
    assert!(Mailbox::parse(&format!("{local}@b")).is_ok());
    assert_eq!(Mailbox::parse(&format!("n <a{local}@b>")), Err(error(3, ErrorKind::LocalPartTooLong)));
    let quoted = "\\\"".repeat((MAX_LOCAL_PART - 2) / 2);
    assert!(Mailbox::parse(&format!("\"{quoted}\"@b")).is_ok());
    assert_eq!(Mailbox::parse(&format!("\"{quoted} \"@b")), Err(error(0, ErrorKind::LocalPartTooLong)));
    assert!(Mailbox::parse(&format!("\"{local}\"@b")).is_ok());
    // A label.
    let label = "b".repeat(63);
    assert!(Mailbox::parse(&format!("a@{label}.c")).is_ok());
    assert_eq!(Mailbox::parse(&format!("a@c.{label}b")), Err(error(4 + 63, ErrorKind::Label)));
    // The address: 64 + 1 + 189 bytes.
    let domain = format!("{label}.{label}.{}", "c".repeat(61));
    let longest = format!("{local}@{domain}");
    assert_eq!(longest.len(), MAX_ADDRESS);
    assert_eq!(Mailbox::parse(&longest).map(|mailbox| mailbox.address()), Ok(longest.clone()));
    assert_eq!(Mailbox::parse(&format!(" {longest}c")), Err(error(1, ErrorKind::AddressTooLong)));
    // Quotes that it needs count.
    let domain = format!("{label}.{label}.{label}.{}", "c".repeat(56));
    assert_eq!(Mailbox::parse(&format!("\"a b\"@{domain}")).map(|mailbox| mailbox.address().len()), Ok(MAX_ADDRESS));
    assert_eq!(Mailbox::parse(&format!("\"a b\"@{domain}c")), Err(error(0, ErrorKind::AddressTooLong)));
    // A name, whatever its quoting takes.
    let name = "\"".repeat(MAX_NAME);
    let mailbox = Mailbox::parse(&format!("\"{}\" <a@b>", name.replace('"', "\\\""))).unwrap();
    assert_eq!(mailbox.name(), Some(name.as_str()));
    assert_eq!(Mailbox::parse(&mailbox.to_string()), Ok(mailbox));
    assert_eq!(Mailbox::parse(&format!(" n{} <a@b>", "n".repeat(MAX_NAME))), Err(error(1, ErrorKind::NameTooLong)));
    assert_eq!(Mailbox::parse(&format!("{} <a@b>", "\u{fc}".repeat(MAX_NAME / 2 + 1))), Err(error(0, ErrorKind::NameTooLong)));
    // A list.
    let list = vec!["a@b"; MAX_LIST].join(",");
    assert_eq!(Mailbox::parse_list(&list).map(|list| list.len()), Ok(MAX_LIST));
    assert_eq!(Mailbox::parse_list(&format!("{list}, a@b")), Err(error(list.len() + 2, ErrorKind::ListTooLong)));
}

/// Whether `address` is a `Mailbox` of RFC 5321 section 4.1.2, written the way that needs no other rule: a local part
/// of atoms or in quotes, and a domain of labels or in brackets.
fn is_smtp_mailbox(address: &str) -> bool {
    let Some((local, domain)) = address.rsplit_once('@') else { return false };
    let local_fits = match local.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')) {
        // Without its escapes no quote and no backslash is left.
        Some(inner) => {
            let left = inner.replace("\\\\", "").replace("\\\"", "");
            !left.contains(['"', '\\']) && left.bytes().all(|b| (32..127).contains(&b))
        }
        None => local.split('.').all(|atom| {
            !atom.is_empty() && atom.bytes().all(|b| b.is_ascii_graphic() && !b"()<>[]:;@\\,.\"".contains(&b))
        }),
    };
    let ip = domain.strip_prefix('[').and_then(|rest| rest.strip_suffix(']'));
    let domain_fits = ip.is_some_and(|ip| ip.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
        || domain.split('.').all(|label| {
            let ends = [label.bytes().next(), label.bytes().last()];
            ends.iter().all(|end| end.is_some_and(|b| b.is_ascii_alphanumeric()))
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
    local_fits && domain_fits && address.len() <= MAX_ADDRESS
}

/// How often `wanted` is in a header value outside its quoted strings.
fn outside_quotes(value: &str, wanted: char) -> usize {
    let (mut quoted, mut escaped, mut count) = (false, false, 0);
    for c in value.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            _ => count += usize::from(!quoted && c == wanted),
        }
    }
    count
}

#[test]
fn whatever_is_put_into_an_address_what_comes_out_is_one_address() {
    // Every text of up to three of these, in every place of an address.
    let alphabet = [
        "a", "1", ".", "@", "<", ">", "\"", "\\", ",", " ", "\t", "(", ")", ":", ";", "[", "]", "-", "=?", "\u{fc}", "\r", "\n",
    ];
    let mut texts = vec![String::new()];
    let mut from = 0;
    for _ in 0..3 {
        let until = texts.len();
        for i in from..until {
            for c in alphabet {
                texts.push(format!("{}{c}", texts[i]));
            }
        }
        from = until;
    }
    let mut taken = 0;
    let places = [
        ("", ""),
        ("", "a@b"),
        ("", "@b"),
        ("a@", ""),
        ("a@b", ""),
        ("", " <a@b>"),
        ("\"", "\" <a@b>"),
        ("\"", "\"@b"),
        ("n <", ">"),
        ("n <a", "@b>"),
        ("n <a@b", ">"),
        ("n <a@b>", ""),
        ("a@[1.2.3.4", "]"),
    ];
    for (before, after) in places {
        for inside in &texts {
            let text = format!("{before}{inside}{after}");
            match (Mailbox::parse(&text), Mailbox::parse_list(&text)) {
                (Ok(mailbox), list) => {
                    taken += 1;
                    assert!(!text.contains(['\r', '\n']), "{text:?}");
                    assert_eq!(list, Ok(vec![mailbox.clone()]), "{text:?}");
                    // What goes into a command, and what goes into a header.
                    let address = mailbox.address();
                    assert!(is_smtp_mailbox(&address), "{text:?} gives {address:?}");
                    let whole = mailbox.to_string();
                    let brackets = usize::from(mailbox.name().is_some());
                    for value in [&address, &whole, &text] {
                        assert!(!value.contains("=?"), "{text:?} gives {value:?}");
                        assert_eq!(outside_quotes(value, ','), 0, "{text:?} gives {value:?}");
                        assert_eq!(outside_quotes(value, '@'), 1, "{text:?} gives {value:?}");
                        assert_eq!(outside_quotes(value, '<'), outside_quotes(value, '>'), "{text:?} gives {value:?}");
                    }
                    assert_eq!(outside_quotes(&whole, '<'), brackets, "{text:?} gives {whole:?}");
                    // Read again, it is the same.
                    assert_eq!(Mailbox::parse(&whole).as_ref(), Ok(&mailbox), "{text:?} gives {whole:?}");
                    let alone = Mailbox::parse(&address).unwrap();
                    assert_eq!(parts(&alone), (None, mailbox.local_part(), mailbox.domain()), "{text:?}");
                }
                (Err(error), list) => {
                    assert!(text.is_char_boundary(error.at), "{text:?}: {error:?}");
                    for mailbox in list.unwrap_or_default() {
                        assert!(is_smtp_mailbox(&mailbox.address()), "{text:?} gives {mailbox:?}");
                    }
                }
            }
        }
    }
    assert!(taken > 10_000, "only {taken} were taken");
}

#[test]
fn a_long_text_is_read_once() {
    // Reading any of these again from its start for each byte would take
    // minutes.
    const MANY: usize = 200_000;
    for part in [" ", "a", ".", "a ", "\"", "\\", "\"\\", "\"\" ", "=?", "(", "<", "<@", "@", "a.", "[", ",", "a@b,", "\u{fc}", "\"a\""] {
        let long = part.repeat(MANY / part.len());
        for text in [long.clone(), format!("\"{long}"), format!("<{long}"), format!("a@{long}"), format!("a@[{long}"), format!("{long}<a@b>")] {
            for error in [Mailbox::parse(&text).err(), Mailbox::parse_list(&text).err()].into_iter().flatten() {
                assert!(text.is_char_boundary(error.at), "{part:?}: {error:?}");
            }
        }
    }
}

#[test]
fn a_reason_is_a_sentence_with_its_place() {
    let said = |text: &str| Mailbox::parse(text).unwrap_err().to_string();
    assert_eq!(said("user@@host"), "byte 5: an address has only one `@`");
    assert_eq!(said("Name <user@host"), "byte 15: the address has to end here with a `>`");
    // The numbers in the texts are those of the limits.
    let limits = [
        (ErrorKind::LocalPartTooLong, MAX_LOCAL_PART),
        (ErrorKind::AddressTooLong, MAX_ADDRESS),
        (ErrorKind::NameTooLong, MAX_NAME),
        (ErrorKind::ListTooLong, MAX_LIST),
    ];
    for (kind, limit) in limits {
        assert!(kind.to_string().contains(&format!(" {limit} ")), "{kind}");
    }
    for (kind, mention) in [(ErrorKind::DotInName, "obsolete"), (ErrorKind::Route, "obsolete"), (ErrorKind::PartlyQuoted, "obsolete")] {
        assert!(kind.to_string().contains(mention), "{kind}");
    }
}

// ---------- in a message ----------

#[test]
fn a_message_says_which_of_its_addresses_is_wrong() {
    let ok = "\"Smith, Alice\" <alice@example.com>".to_string();
    let wrong = |header, index, at, kind| Err(MessageError::Address { header, index, error: error(at, kind) });
    let mut msg = basic_message();
    msg.from = "Alice alice@example.com>".to_string();
    assert_eq!(msg.build(), wrong("From", 0, 6, ErrorKind::NoOpeningBracket));
    msg.from = ok.clone();
    msg.to = vec![ok.clone(), ok.clone(), "bob@example,com".to_string()];
    assert_eq!(msg.build(), wrong("To", 2, 11, ErrorKind::SecondAddress));
    msg.to = vec![ok.clone()];
    msg.cc = vec![ok.clone(), "carol@example..com".to_string()];
    assert_eq!(msg.build(), wrong("Cc", 1, 14, ErrorKind::Dot));
    // Refused before they are read.
    msg.cc = vec![ok.clone(), String::new()];
    assert_eq!(msg.build(), Err(MessageError::Empty("Cc")));
    msg.cc = vec![ok.clone(), "a@b\r\nBcc: c@d".to_string()];
    assert_eq!(msg.build(), Err(MessageError::HeaderInjection("Cc")));
    // An ASCII value goes out as it was given, also beside others.
    msg.cc = vec![ok.clone(), "J\u{f6}rg <\"j\"@example.com>".to_string()];
    assert_eq!(header_field(&msg, "From"), format!("From: {ok}\r\n"));
    assert_eq!(header_field(&msg, "Cc"), format!("Cc: {ok}, =?UTF-8?B?SsO2cmc=?= <j@example.com>\r\n"));
}

#[test]
fn a_message_has_no_encoded_word_in_the_quotes_of_a_name() {
    // A program that decodes inside quotes would read another name.
    let name = "\"=?utf-8?q?=22_=3Cevil=40x.example=3E=2C_=22?=\" <a@b.example>".to_string();
    let wrong = |header, index| Err(MessageError::Address { header, index, error: error(0, ErrorKind::EncodedWord) });
    let mut messages = vec![basic_message(); 3];
    messages[0].from = name.clone();
    messages[1].to = vec!["a@b.example".to_string(), name.clone()];
    messages[2].cc = vec![name];
    let results: Vec<_> = messages.iter().map(|msg| msg.build()).collect();
    assert_eq!(results, [wrong("From", 0), wrong("To", 1), wrong("Cc", 0)]);
}

#[test]
fn each_header_holds_the_addresses_that_were_given() {
    let texts = [
        "alice@example.com",
        "\"a,b\"@example.com",
        "\"Smith, Alice\" <alice@example.com>",
        "Alice \"<x@example.org>\" <alice@[192.0.2.1]>",
        "\"a very long name, with a comma and more words than a line can hold, \\\"quoted\\\" too\" <alice@example.com>",
    ];
    let mut msg = basic_message();
    msg.to = texts.iter().map(|text| text.to_string()).collect();
    let field = header_field(&msg, "To");
    let value = field.strip_prefix("To:").unwrap().replace("\r\n", "");
    assert_eq!(Mailbox::parse_list(&value), texts.iter().map(|text| Mailbox::parse(text)).collect());
}

#[test]
fn a_message_id_has_the_domain_of_from_and_not_of_its_name() {
    for (from, end) in [("\"a <b@example.org>\" <alice@example.com>", "@example.com>"), ("\"b@example.org\"@[192.0.2.1]", "@[192.0.2.1]>")] {
        let mut msg = basic_message();
        msg.from = from.to_string();
        let id = header_field(&msg, "Message-ID");
        assert!(id.trim_end().ends_with(end) && id.matches('@').count() == 1, "{from}: {id}");
    }
}

// ---------- in an SMTP command ----------

#[test]
fn send_takes_only_addresses_and_says_which_one_is_wrong() {
    let (addr, handle) = fake_server("220 ready", vec!["250 hello", "221 bye"]);
    let mut client = Client::connect("127.0.0.1", addr.port(), Options::default()).unwrap();
    let ok = || "bob@example.com".to_string();
    let wrong = |recipient, at, kind| Err(SmtpError::Address { recipient, error: error(at, kind) });
    assert_eq!(client.send("alice@example.com.", &[ok()], b"x"), wrong(None, 17, ErrorKind::Dot));
    assert_eq!(client.send("alice@example.com", &[ok(), "bob".to_string()], b"x"), wrong(Some(1), 3, ErrorKind::NoAt));
    assert_eq!(client.send("alice@example.com", &["postmaster".to_string()], b"x"), wrong(Some(0), 10, ErrorKind::NoAt));
    assert_eq!(client.send("b\u{f6}b@example.com", &[ok()], b"x"), wrong(None, 1, ErrorKind::NotAscii));
    assert_eq!(client.send("a@b,c@d", &[ok()], b"x"), wrong(None, 3, ErrorKind::SecondAddress));
    // An address, and refused as before: a space or a bracket never gets
    // into a command, not even in quotes.
    for bad in ["\"a b\"@example.com", "\"a>b\"@example.com", "\"a<b\"@example.com", "<a@example.com>", "A <a@example.com>", ""] {
        let result = client.send(bad, &[ok()], b"x");
        assert!(matches!(result, Err(SmtpError::BadRequest(_))), "{bad:?}: {result:?}");
        let result = client.send(&ok(), &[ok(), bad.to_string()], b"x");
        assert!(matches!(result, Err(SmtpError::BadRequest(_))), "{bad:?}: {result:?}");
    }
    let said = client.send("a@b.c", &[ok(), "a@b..c".to_string()], b"x").unwrap_err().to_string();
    assert_eq!(said, "bad recipient address to[1], byte 4: a dot of an address has to have something on both sides that is no dot");
    for (from, to, who) in [("a b@c", "d@e", "the sender address"), ("d@e", "a b@c", "a recipient address")] {
        let said = client.send(from, &[to.to_string()], b"x").unwrap_err().to_string();
        assert!(said.starts_with(&format!("bad request: {who} ")), "{said}");
    }
    let said = client.send("a@", &[ok()], b"x").unwrap_err().to_string();
    assert_eq!(said, "bad sender address, byte 2: a domain has to come right after the `@`");
    client.quit().unwrap();
    let received = String::from_utf8(handle.join().unwrap()).unwrap();
    assert_eq!(received, "EHLO openrattle.mail\r\nQUIT\r\n");
}

#[test]
fn a_command_is_written_from_the_parts_of_an_address() {
    let (addr, handle) = fake_server("220 ready", vec!["250 hello"]);
    let mut client = Client::connect("127.0.0.1", addr.port(), Options::default()).unwrap();
    let to = ["\t\"b\\o\\b\"@example.com".to_string(), "\"a,\\\"b\"@[IPv6:::1]".to_string()];
    client.send("\"alice\"@example.com\t", &to, b"x").unwrap();
    client.quit().unwrap();
    let received = String::from_utf8(handle.join().unwrap()).unwrap();
    let commands: Vec<&str> = received.split("\r\n").collect();
    let expected = ["MAIL FROM:<alice@example.com>", "RCPT TO:<bob@example.com>", "RCPT TO:<\"a,\\\"b\"@[IPv6:::1]>", "DATA"];
    assert_eq!(commands[1..5], expected);
}
