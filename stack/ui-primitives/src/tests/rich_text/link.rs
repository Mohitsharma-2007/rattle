//! Which links there can be.

use super::*;
use crate::rich_text::MAX_ADDRESS;

/// Addresses that lead nowhere, or not where they seem to.
fn hostile() -> Vec<String> {
    let mut hostile: Vec<String> = [
        "", " ", ":", "//", "https", "https:", "https:/", "https://", "https:///a", "https:a.example",
        // Schemes that run or hold something, however they are written.
        "javascript:alert(1)", "JaVaScRiPt:alert(1)", " javascript:alert(1)", "\u{1}javascript:alert(1)",
        "java\nscript:alert(1)", "java\tscript:alert(1)", "java\0script:alert(1)", "javascript\n:alert(1)",
        "javascript://a.example/%0aalert(1)", "javascript&colon;alert(1)", "data:text/html,<script>alert(1)</script>",
        "data:text/html;base64,PHNjcmlwdD4=", "vbscript:x", "file:///etc/passwd", "blob:https://a.example/1",
        "about:blank", "tel:1", "ftp://a.example/", "view-source:https://a.example/", "xhttps://a.example/",
        // Relative: another page's paths, and other hosts.
        "/logout", "a.example", "#top", "?q", "//a.example/", "\\\\a.example\\b",
        // A host that is none, or a user that looks like one.
        "https://:443/", "https://?a.example", "https://#a.example", "https://bank.example@a.example/",
        "https://bank.example:x@a.example", "HTTP://a@b/c", "https://a.example\\@b.example", "https:\\\\a.example",
        "https://a.example\\.b.example/", "https://a.example\u{2800}\u{2800}.b.example/",
        "mailto:", "mailto: ", "MAILTO:",
        // A space or a line break inside.
        "https://a.example/a b", "https://a.exa\nmple/", "https://a.example/\u{a0}x", "https://a.example/\u{85}",
        "https://a.example/\u{1}x", "https://a.example/\u{7f}x", "https://a.example/\u{9b}x",
        "mailto:a@b\r\nBcc: c@d",
    ]
    .map(String::from)
    .into();
    // What doesn't show, or turns the direction of what follows.
    let ranges = [0x180b..=0x180f, 0x200b..=0x200f, 0x202a..=0x202e, 0x2060..=0x206f, 0xfff9..=0xfffb, 0xe0000..=0xe007f];
    let single = [0xad, 0x34f, 0x61c, 0x115f, 0x1160, 0x17b4, 0x17b5, 0x2800, 0x3164, 0xfeff, 0xffa0];
    for code in ranges.into_iter().flatten().chain(single) {
        hostile.push(format!("https://a.example/{}x", char::from_u32(code).unwrap()));
    }
    hostile.push(format!("https://a.example/{}", "x".repeat(MAX_ADDRESS)));
    hostile
}

#[test]
fn a_link_is_https_http_or_mailto_and_names_a_host() {
    for good in [
        "https://a.example", "HTTPS://A.example/", "http://a.example:8080/b?c=d&e=https://f@g#h",
        // The host ends before the `@`, which is a part of the path.
        "https://a.example?@b.example", "https://a.example#@b.example", "https://a.example/@b.example",
        "https://[::1]:8080/", "https://é.example/é", "mailto:a@b.example", "mailto:a@b.example?subject=x%20y",
    ] {
        assert_eq!(Link::new(good).as_ref().map(Link::address), Some(good));
    }
    assert_eq!(Link::new("\n https://a.example/ \t").unwrap().address(), "https://a.example/");
    let longest = format!("https://a.example/{}", "x".repeat(MAX_ADDRESS - 18));
    assert_eq!(longest.len(), MAX_ADDRESS);
    assert!(Link::new(&longest).is_some());
    for bad in hostile() {
        assert_eq!(Link::new(&bad), None, "{bad:?}");
    }
}

#[test]
fn no_way_in_leads_a_hostile_link_to_the_page() {
    let escape = |text: &str| text.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
    let numbered = |text: &str| text.chars().map(|c| format!("&#{};", c as u32)).collect::<String>();
    for bad in hostile() {
        let mut ways = vec![
            // Pasted, and with a good link around it, which ends where the
            // bad one starts.
            format!("<a href=\"{}\">x</a>", escape(&bad)),
            format!("<a href=https://a.example/><a href=\"{}\">x</a></a>", escape(&bad)),
        ];
        // With each character as its number. HTML reads the numbers of some
        // control characters as other characters, which are harmless.
        if !bad.contains(|c| c == '\0' || ('\u{80}'..='\u{9f}').contains(&c)) {
            ways.push(format!("<A HREF='{}'>x</A>", numbered(&bad)));
        }
        // Without quotes the address ends at the first space or `>`.
        if !bad.contains(|c: char| c.is_ascii_whitespace() || c == '>') {
            ways.push(format!("<a href={bad}>x</a>"));
        }
        let mut pages: Vec<RichText> = ways.iter().map(|html| {
            let mut editor = paragraph("");
            editor.paste_html(html).unwrap();
            editor
        }).collect();
        // Typed: the app has only what `Link::new` gives it.
        let mut typed = paragraph("x");
        select(&mut typed, (0, 0), (0, 1));
        typed.set_link(Link::new(&bad)).unwrap();
        pages.push(typed);
        for page in pages {
            let view = page.view("x").unwrap();
            assert_eq!(with_role(&view, Role::Link), [], "{bad:?}");
            assert!(!render_to_string(&view).contains("href"), "{bad:?}");
        }
    }
}

#[test]
fn the_address_of_a_link_is_escaped_in_the_page() {
    let mut editor = paragraph("x");
    select(&mut editor, (0, 0), (0, 1));
    editor.set_link(Link::new("https://a.example/\"onclick=\"alert(1)\"<b>&amp;")).unwrap();
    let page = render_to_string(&editor.view("x").unwrap());
    let href = "href=\"https://a.example/&quot;onclick=&quot;alert(1)&quot;&lt;b&gt;&amp;amp;\"";
    assert!(page.contains(href), "{page}");
}

#[test]
fn text_typed_beside_a_link_is_outside_it() {
    let mut editor = editor(Vec::new());
    editor.paste_html("<a href=https://a.example>ab</a>").unwrap();
    editor.insert_text("c").unwrap();
    caret(&mut editor, 0, 0);
    editor.insert_text("d").unwrap();
    caret(&mut editor, 0, 2);
    editor.insert_text("e").unwrap();
    assert_eq!(shown(&editor), "d[aeb](https://a.example)c");
}

#[test]
fn a_link_is_set_on_the_selection_or_changed_where_the_caret_is() {
    let (one, two) = (Link::new("https://one.example"), Link::new("https://two.example"));
    let mut editor = paragraph("abcdef");
    editor.set_link(one.clone()).unwrap();
    assert_eq!((shown(&editor), editor.can_undo()), ("abcdef".to_string(), false), "nothing is selected");
    select(&mut editor, (0, 1), (0, 5));
    editor.set_link(one.clone()).unwrap();
    select(&mut editor, (0, 2), (0, 3));
    editor.toggle(Mark::Bold).unwrap();
    caret(&mut editor, 0, 5);
    assert_eq!(editor.link(), one);
    editor.set_link(two.clone()).unwrap();
    let all = "a[b](https://two.example)[*c*](https://two.example)[de](https://two.example)f";
    assert_eq!((shown(&editor), at(&editor)), (all.to_string(), (0, 5)));
    // Where it starts too, however many runs it has.
    caret(&mut editor, 0, 1);
    editor.set_link(one.clone()).unwrap();
    assert_eq!(shown(&editor), all.replace("two", "one"));
    editor.set_link(two).unwrap();
    // Off a part of it, then off the rest.
    select(&mut editor, (0, 1), (0, 3));
    editor.set_link(None).unwrap();
    assert_eq!(shown(&editor), "ab*c*[de](https://two.example)f");
    caret(&mut editor, 0, 0);
    assert_eq!(editor.link(), None);
    editor.set_link(None).unwrap();
    caret(&mut editor, 0, 4);
    editor.set_link(None).unwrap();
    assert_eq!(shown(&editor), "ab*c*def");
}
