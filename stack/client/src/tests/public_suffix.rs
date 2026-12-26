//! The properties the `public_suffix` module doc claims: the published test
//! cases of the list, how a list is read, and what is not a list.
//!
//! The list is under the MPL 2.0 and no part of it is here. `RULES` was
//! written by hand: the rules that the published cases need.

use crate::cookie::{Jar, Limits};
use crate::public_suffix::{ListError, PublicSuffixList, MAX_SIZE};
use crate::punycode;
use std::sync::Arc;

const RULES: &str = "\
// ===BEGIN ICANN DOMAINS===

com
ac
biz

// Only names below these are suffixes, except www.ck.
*.mm
*.ck
!www.ck

jp
ac.jp
kyoto.jp
ide.kyoto.jp
*.kobe.jp
!city.kobe.jp

us
ak.us
k12.ak.us

cn
com.cn
公司.cn
中国
// ===END ICANN DOMAINS===
// ===BEGIN PRIVATE DOMAINS===
uk.com
// ===END PRIVATE DOMAINS===
";

/// The cases of `tests/test_psl.txt` of github.com/publicsuffix/list at
/// fb7b2f6c14cf (23 December 2026), whose first lines say: "Any copyright is
/// dedicated to the Public Domain.
/// https://creativecommons.org/publicdomain/zero/1.0/". A name and its
/// registrable domain, which is the public suffix and one label more; `None`
/// where there is none. Its `null` input is the empty name here.
const PUBLISHED: [(&str, Option<&str>); 78] = [
    // null input.
    ("", None),
    // Mixed case.
    ("COM", None),
    ("example.COM", Some("example.com")),
    ("WwW.example.COM", Some("example.com")),
    // Leading dot.
    (".com", None),
    (".example", None),
    (".example.com", None),
    (".example.example", None),
    // Unlisted TLD.
    ("example", None),
    ("example.example", Some("example.example")),
    ("b.example.example", Some("example.example")),
    ("a.b.example.example", Some("example.example")),
    // Listed, but non-Internet, TLD.
    // (commented out there) checkPublicSuffix('local', null);
    // (commented out there) checkPublicSuffix('example.local', null);
    // (commented out there) checkPublicSuffix('b.example.local', null);
    // (commented out there) checkPublicSuffix('a.b.example.local', null);
    // TLD with only 1 rule.
    ("biz", None),
    ("domain.biz", Some("domain.biz")),
    ("b.domain.biz", Some("domain.biz")),
    ("a.b.domain.biz", Some("domain.biz")),
    // TLD with some 2-level rules.
    ("com", None),
    ("example.com", Some("example.com")),
    ("b.example.com", Some("example.com")),
    ("a.b.example.com", Some("example.com")),
    ("uk.com", None),
    ("example.uk.com", Some("example.uk.com")),
    ("b.example.uk.com", Some("example.uk.com")),
    ("a.b.example.uk.com", Some("example.uk.com")),
    ("test.ac", Some("test.ac")),
    // TLD with only 1 (wildcard) rule.
    ("mm", None),
    ("c.mm", None),
    ("b.c.mm", Some("b.c.mm")),
    ("a.b.c.mm", Some("b.c.mm")),
    // More complex TLD.
    ("jp", None),
    ("test.jp", Some("test.jp")),
    ("www.test.jp", Some("test.jp")),
    ("ac.jp", None),
    ("test.ac.jp", Some("test.ac.jp")),
    ("www.test.ac.jp", Some("test.ac.jp")),
    ("kyoto.jp", None),
    ("test.kyoto.jp", Some("test.kyoto.jp")),
    ("ide.kyoto.jp", None),
    ("b.ide.kyoto.jp", Some("b.ide.kyoto.jp")),
    ("a.b.ide.kyoto.jp", Some("b.ide.kyoto.jp")),
    ("c.kobe.jp", None),
    ("b.c.kobe.jp", Some("b.c.kobe.jp")),
    ("a.b.c.kobe.jp", Some("b.c.kobe.jp")),
    ("city.kobe.jp", Some("city.kobe.jp")),
    ("www.city.kobe.jp", Some("city.kobe.jp")),
    // TLD with a wildcard rule and exceptions.
    ("ck", None),
    ("test.ck", None),
    ("b.test.ck", Some("b.test.ck")),
    ("a.b.test.ck", Some("b.test.ck")),
    ("www.ck", Some("www.ck")),
    ("www.www.ck", Some("www.ck")),
    // US K12.
    ("us", None),
    ("test.us", Some("test.us")),
    ("www.test.us", Some("test.us")),
    ("ak.us", None),
    ("test.ak.us", Some("test.ak.us")),
    ("www.test.ak.us", Some("test.ak.us")),
    ("k12.ak.us", None),
    ("test.k12.ak.us", Some("test.k12.ak.us")),
    ("www.test.k12.ak.us", Some("test.k12.ak.us")),
    // IDN labels.
    ("食狮.com.cn", Some("食狮.com.cn")),
    ("食狮.公司.cn", Some("食狮.公司.cn")),
    ("www.食狮.公司.cn", Some("食狮.公司.cn")),
    ("shishi.公司.cn", Some("shishi.公司.cn")),
    ("公司.cn", None),
    ("食狮.中国", Some("食狮.中国")),
    ("www.食狮.中国", Some("食狮.中国")),
    ("shishi.中国", Some("shishi.中国")),
    ("中国", None),
    // Same as above, but punycoded.
    ("xn--85x722f.com.cn", Some("xn--85x722f.com.cn")),
    ("xn--85x722f.xn--55qx5d.cn", Some("xn--85x722f.xn--55qx5d.cn")),
    ("www.xn--85x722f.xn--55qx5d.cn", Some("xn--85x722f.xn--55qx5d.cn")),
    ("shishi.xn--55qx5d.cn", Some("shishi.xn--55qx5d.cn")),
    ("xn--55qx5d.cn", None),
    ("xn--85x722f.xn--fiqs8s", Some("xn--85x722f.xn--fiqs8s")),
    ("www.xn--85x722f.xn--fiqs8s", Some("xn--85x722f.xn--fiqs8s")),
    ("shishi.xn--fiqs8s", Some("shishi.xn--fiqs8s")),
    ("xn--fiqs8s", None),
];

/// `rules` as a whole list: they start on line 2.
pub(super) fn whole(rules: impl AsRef<[u8]>) -> Vec<u8> {
    let begin = "// ===BEGIN ICANN DOMAINS===\n";
    let end = "\n// ===END ICANN DOMAINS===\n// ===BEGIN PRIVATE DOMAINS===\n// ===END PRIVATE DOMAINS===\n";
    [begin.as_bytes(), rules.as_ref(), end.as_bytes()].concat()
}

fn list(rules: &str) -> PublicSuffixList {
    PublicSuffixList::parse(&whole(rules)).unwrap_or_else(|e| panic!("{e}: {rules:?}"))
}

fn refused(text: &[u8]) -> ListError {
    match PublicSuffixList::parse(text) {
        Ok(_) => panic!("read as a list: {:?}", String::from_utf8_lossy(text)),
        Err(e) => e,
    }
}

/// `checkPublicSuffix` of the published tests: the public suffix and the
/// label in front of it, in lower case.
fn registrable(list: &PublicSuffixList, host: &str) -> Option<String> {
    let suffix = list.public_suffix(host)?;
    let front = host.strip_suffix(suffix)?.strip_suffix('.')?;
    let label = front.rsplit('.').next()?;
    Some(format!("{label}.{suffix}").to_lowercase())
}

// The published cases.

#[test]
fn the_published_cases_hold() {
    let list = PublicSuffixList::parse(RULES.as_bytes()).unwrap();
    for (host, want) in PUBLISHED {
        assert_eq!(registrable(&list, host).as_deref(), want, "{host:?}");
    }
}

#[test]
fn the_jar_shares_a_cookie_as_the_published_cases_say() {
    // From each host, a `Domain` for each of its ends: accepted down to the
    // registrable domain, refused from the public suffix on.
    let list = Arc::new(PublicSuffixList::parse(RULES.as_bytes()).unwrap());
    let mut shared = 0;
    // A URL holds no other names (`url.rs`).
    for (host, registrable) in PUBLISHED.into_iter().filter(|(host, _)| host.is_ascii()) {
        let ends = host.match_indices('.').map(|(dot, _)| &host[dot + 1..]);
        for domain in [host].into_iter().chain(ends).filter(|d| !d.is_empty()) {
            let mut jar = Jar::new(Limits::default());
            jar.set_public_suffixes(list.clone());
            jar.store(host, "/", true, 0, &[&format!("sid=abc; Domain={domain}")]);
            let got = jar.cookies().first().map(|c| c.host_only);
            // Whole labels of one name, so the longer one has more of them.
            let want = match registrable {
                Some(registrable) if domain.len() >= registrable.len() => Some(false),
                // A host that is a public suffix of two labels or more.
                None if domain == host && domain.contains('.') && !host.starts_with('.') => Some(true),
                _ => None,
            };
            assert_eq!(got, want, "Domain={domain} from {host}");
            shared += usize::from(want == Some(false));
        }
    }
    assert!(shared > 40, "{shared}");
}

#[test]
#[ignore = "needs a copy of the published list: PUBLIC_SUFFIX_LIST=its path; run with --ignored"]
fn the_published_cases_hold_with_the_published_list() {
    let path = std::env::var("PUBLIC_SUFFIX_LIST").expect("PUBLIC_SUFFIX_LIST is not set");
    let bytes = std::fs::read(path).expect("the list cannot be read");
    let list = PublicSuffixList::parse(&bytes).unwrap_or_else(|e| panic!("{e}"));
    for (host, want) in PUBLISHED {
        assert_eq!(registrable(&list, host).as_deref(), want, "{host:?}");
    }
    // Each rule of the file answers for itself.
    let text = String::from_utf8(bytes).unwrap();
    let mut rules = 0;
    for rule in text.lines().filter(|l| !l.is_empty() && !l.starts_with("//")) {
        if let Some(name) = rule.strip_prefix('!') {
            assert_eq!(registrable(&list, name).as_deref(), Some(name), "{rule}");
        } else {
            let name = rule.replace('*', "any");
            assert_eq!(list.public_suffix(&format!("one.two.{name}")), Some(name.as_str()), "{rule}");
        }
        rules += 1;
    }
    assert!(rules > 9_000, "{rules}");
}

// The rules.

#[test]
fn a_rule_is_a_line_up_to_the_first_white_space() {
    let list = list("// co.aa\n\n   \t\r\nco.bb\r\nco.cc and more\nco.dd\tco.ee\n  co.ff\n\u{a0}co.gg\u{3000}x\n\t// co.hh\nco.jj // co.kk");
    for suffix in ["co.bb", "co.cc", "co.dd", "co.ff", "co.gg", "co.jj"] {
        assert_eq!(list.public_suffix(&format!("a.b.{suffix}")), Some(suffix));
    }
    for (host, suffix) in [("co.aa", "aa"), ("co.ee", "ee"), ("co.hh", "hh"), ("co.kk", "kk")] {
        assert_eq!(list.public_suffix(host), Some(suffix));
    }
}

#[test]
fn the_rule_with_the_most_labels_wins_and_an_exception_wins_over_all() {
    // The order of the lines does not matter.
    for text in [
        "aa\n*.aa\nx.y.aa\n*.x.y.aa\n!z.x.y.aa\nq.z.x.y.aa\n",
        "q.z.x.y.aa\n!z.x.y.aa\n*.x.y.aa\nx.y.aa\n*.aa\naa\n",
    ] {
        let list = list(text);
        for (host, suffix) in [
            ("aa", "aa"),
            ("y.aa", "y.aa"),
            ("w.y.aa", "y.aa"),
            ("x.y.aa", "x.y.aa"),
            ("w.x.y.aa", "w.x.y.aa"),
            ("v.w.x.y.aa", "w.x.y.aa"),
            ("z.x.y.aa", "x.y.aa"),
            ("q.z.x.y.aa", "x.y.aa"),
            ("p.q.z.x.y.aa", "x.y.aa"),
        ] {
            assert_eq!(list.public_suffix(host), Some(suffix), "{host}");
        }
    }
}

#[test]
fn a_wildcard_says_nothing_of_the_name_it_stands_on() {
    let list = list("bb\n*.aa.bb\n");
    assert_eq!(list.public_suffix("aa.bb"), Some("bb"));
    assert_eq!(list.public_suffix("x.aa.bb"), Some("x.aa.bb"));
    assert_eq!(list.public_suffix("y.x.aa.bb"), Some("x.aa.bb"));
}

#[test]
fn names_are_compared_in_lower_case_and_in_ascii() {
    // The Kelvin sign is not ASCII, and its lower case is `k`. The third
    // character of `सत्` is a mark, neither a letter nor a number.
    let list = list("CO.UK\nBücher.example\nxn--55qx5d.cn\nd\u{212a}.example\nसत्.example\n");
    assert_eq!(list.public_suffix("www.Shop.co.uK"), Some("co.uK"));
    for (host, suffix) in [
        ("a.xn--bcher-kva.example", "xn--bcher-kva.example"),
        ("a.XN--BCHER-KVA.example", "XN--BCHER-KVA.example"),
        ("a.BÜCHER.example", "BÜCHER.example"),
        ("a.公司.cn", "公司.cn"),
        ("a.dk.example", "dk.example"),
        ("a.सत्.example", "सत्.example"),
    ] {
        assert_eq!(list.public_suffix(host), Some(suffix), "{host}");
    }
}

#[test]
fn a_host_that_is_no_name_has_no_public_suffix() {
    let list = list("com\n");
    let (long_label, long_name) = ("a".repeat(64), "a.".repeat(126) + "com");
    for host in ["", ".", "com.", ".com", "a..com", "a b.com", "a*.com", "a/b.com", "a\0.com", "a\u{ad}.com", "a。com", &long_label, &long_name] {
        assert_eq!(list.public_suffix(host), None, "{host:?}");
    }
    let (label, name) = ("a".repeat(63), "a.".repeat(125) + "com");
    assert_eq!(list.public_suffix(&label), Some(label.as_str()));
    assert_eq!((name.len(), list.public_suffix(&name)), (253, Some("com")));
}

// What is not a list.

#[test]
fn a_line_that_is_no_rule_is_the_error() {
    let empty = "an empty label";
    let character = "a character that no name has, or a * that is not the whole first label";
    let (label, name) = ("a label longer than 63 bytes", "a name longer than 253 bytes");
    let (long_label, long_name) = ("a".repeat(64), "a.".repeat(126) + "aa");
    // 60 characters that fit in a label, and do not once they are ASCII.
    let long_in_ascii = "ü".repeat(60);
    let lines: [(&[&str], &str); 5] = [
        (&[".aa", "aa.", "a..b", "*.", "!"], empty),
        (&["*", "*aa", "*.*.aa", "a.*.aa", "a.*", "*.!aa", "!*.aa", "**.aa", "a,b", "<html>", "a:80", "aa//b", "a\0.b"], character),
        // Look-alikes of the format's own characters, characters that cannot
        // be seen, and what is left of a letter that a program could not read.
        (
            &[
                "ǃa.aa", "！a.aa", "＊.aa", "∗.aa", "a．aa", "a。aa", "a｡aa", "a․aa", "a／aa", "\u{feff}aa", "a\u{200b}.aa", "a\u{ad}.aa",
                "\u{fffd}\u{fffd}.aa",
            ],
            character,
        ),
        (&[&long_label, &long_in_ascii], label),
        (&[&long_name], name),
    ];
    for (rules, why) in lines {
        for rule in rules {
            // The first one that is no rule, not the one after it.
            let text = whole(format!("aa\n*.aa\n{rule}\n.\n"));
            assert_eq!(refused(&text), ListError::Line(4, why), "{rule:?}");
        }
    }
    assert_eq!(refused(&whole(b"aa\nbb\n\xff\xfe.cc\n")), ListError::Line(4, "not UTF-8"));
}

#[test]
fn an_exception_needs_its_wildcard_rule() {
    for (text, line) in [("aa\n!b.aa\n", 3), ("aa\n*.aa\n!aa\n", 4), ("*.aa\n!c.b.aa\n", 3), ("!c.b.aa\nb.aa\n*.aa\n", 2), ("*.c.b.aa\n!c.b.aa", 3)] {
        assert_eq!(refused(&whole(text)), ListError::Line(line, "an exception (!) without its wildcard rule (*.)"), "{text:?}");
    }
    // Before its wildcard rule or after it.
    for text in ["!b.aa\n*.aa\n", "*.aa\n!b.aa\n"] {
        assert_eq!(list(text).public_suffix("b.aa"), Some("aa"));
    }
}

#[test]
fn a_list_that_is_not_whole_or_too_large_is_refused() {
    // Nothing, and what a server may send in place of the list.
    for text in ["", "\n\n", "co.uk\n", "error code: 522", "Not Found", "// ===BEGIN ICANN DOMAINS===\nuk\n// ===END PRIVATE DOMAINS===\n"] {
        assert_eq!(refused(text.as_bytes()), ListError::NotWhole, "{text:?}");
    }
    assert!(matches!(refused(b"<html>"), ListError::Line(1, _)));
    // Cut after any line, or with one of the marks missing.
    let lines: Vec<&str> = RULES.lines().collect();
    for end in 0..lines.len() {
        assert_eq!(refused(lines[..end].join("\n").as_bytes()), ListError::NotWhole, "cut after line {end}");
        if lines[end].contains("===") {
            let rest = [&lines[..end], &lines[end + 1..]].concat().join("\n");
            assert_eq!(refused(rest.as_bytes()), ListError::NotWhole, "without line {}", end + 1);
        }
    }
    let mut large = whole("aa");
    large.extend_from_slice(b"//");
    large.resize(MAX_SIZE, b'x');
    assert!(PublicSuffixList::parse(&large).is_ok());
    large.push(b'x');
    assert_eq!(refused(&large), ListError::TooLarge);
}

#[test]
fn an_error_says_which_line_and_why() {
    let error = refused(&whole("aa\n\nb b\n.cc\n"));
    assert_eq!(error, ListError::Line(5, "an empty label"));
    assert_eq!(error.to_string(), "line 5 of the public suffix list: an empty label");
    let (large, other) = (ListError::TooLarge.to_string(), ListError::NotWhole.to_string());
    assert_eq!(large, "a public suffix list of more than 2097152 bytes");
    assert_eq!(other, "not a whole public suffix list: a mark around one of its two sections is missing");
}

#[test]
fn a_list_is_not_printed_rule_by_rule() {
    let mut jar = Jar::new(Limits::default());
    jar.set_public_suffixes(Arc::new(list("com\nuk\nco.uk\n*.uk\n")));
    let text = format!("{jar:?}");
    assert!(text.contains("PublicSuffixList(3 names)") && !text.contains("co.uk"), "{text}");
}

#[test]
fn no_bytes_make_it_panic() {
    // Pieces that mean something to the reader, and bytes that mean nothing.
    let pieces: [&[u8]; 20] = [
        b"\n", b"\n", b".", b".", b"!", b"*", b"*.", b"//", b" ", b"\r", b"aa", b"b", b"xn--", b"-", b"\xff", b"\xe5\x85", b"\0", "公司".as_bytes(), "\u{10ffff}".as_bytes(), "İ".as_bytes(),
    ];
    let mut state = 1_791u64;
    let mut next = |below: usize| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize % below
    };
    let (mut lists, mut errors) = (0, 0);
    for _ in 0..20_000 {
        let mut text = Vec::new();
        for _ in 0..next(12) {
            text.extend_from_slice(pieces[next(pieces.len())]);
        }
        match PublicSuffixList::parse(&whole(&text)) {
            Ok(list) => {
                lists += 1;
                let host = String::from_utf8_lossy(&text);
                for host in host.split('\n').chain(["aa", "b.aa", "x.b.aa"]) {
                    let suffix = list.public_suffix(host);
                    assert!(suffix.is_none_or(|s| host.ends_with(s) && !s.is_empty()), "{host:?} gave {suffix:?}");
                }
            }
            Err(_) => errors += 1,
        }
    }
    assert!(lists > 1_000 && errors > 1_000, "{lists} lists, {errors} errors");
    // A long label is refused before it is encoded: that would take the
    // square of its length, and the number of the last letter overflows.
    let long = "一".repeat(30_000) + "\u{2a6d6}";
    assert_eq!(refused(long.as_bytes()), ListError::Line(1, "a label longer than 63 bytes"));
    assert_eq!(list("aa").public_suffix(&long), None);
}

// Punycode.

#[test]
fn punycode_writes_the_samples_of_rfc_3492() {
    // Section 7.1, (A) to (S). The capital D in (I) is a note on letter case
    // that an encoder may add, and this one does not.
    let samples = [
        ("ليهمابتكلموشعربي؟", "egbpdaj6bu4bxfgehfvwxn"),
        ("他们为什么不说中文", "ihqwcrb4cv8a8dqg056pqjye"),
        ("他們爲什麽不說中文", "ihqwctvzc91f659drss3x8bo0yb"),
        ("Pročprostěnemluvíčesky", "Proprostnemluvesky-uyb24dma41a"),
        ("למההםפשוטלאמדבריםעברית", "4dbcagdahymbxekheh6e0a7fei0b"),
        ("यहलोगहिन्दीक्योंनहींबोलसकतेहैं", "i1baa7eci9glrd9b2ae1bj0hfcgg6iyaf8o0a1dig0cd"),
        ("なぜみんな日本語を話してくれないのか", "n8jok5ay5dzabd5bym9f0cm5685rrjetr6pdxa"),
        ("세계의모든사람들이한국어를이해한다면얼마나좋을까", "989aomsvi5e83db1d2a355cv1e0vak1dwrv93d5xbh15a0dt30a5jpsd879ccm6fea98c"),
        ("почемужеонинеговорятпорусски", "b1abfaaepdrnnbgefbadotcwatmq2g4l"),
        ("PorquénopuedensimplementehablarenEspañol", "PorqunopuedensimplementehablarenEspaol-fmd56a"),
        ("TạisaohọkhôngthểchỉnóitiếngViệt", "TisaohkhngthchnitingVit-kjcr8268qyxafd2f1b9g"),
        ("3年B組金八先生", "3B-ww4c5e180e575a65lsy2b"),
        ("安室奈美恵-with-SUPER-MONKEYS", "-with-SUPER-MONKEYS-pc58ag80a8qai00g7n9n"),
        ("Hello-Another-Way-それぞれの場所", "Hello-Another-Way--fc4qua05auwb3674vfr0b"),
        ("ひとつ屋根の下2", "2-u9tlzr9756bt3uc0v"),
        ("MajiでKoiする5秒前", "MajiKoi5-783gue6qz075azm5e"),
        ("パフィーdeルンバ", "de-jg4avhby1noc0d"),
        ("そのスピードで", "d9juau41awczczp"),
        ("-> $1.00 <-", "-> $1.00 <--"),
    ];
    for (text, encoded) in samples {
        assert_eq!(punycode::encode(text), encoded, "{text}");
    }
}
