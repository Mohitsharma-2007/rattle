//! What is read from pasted HTML.

use super::*;
use crate::rich_text::MAX_HTML;

/// What an empty document is after `html` is pasted.
fn pasted(html: &str) -> String {
    let mut editor = editor(Vec::new());
    editor.paste_html(html).unwrap_or_else(|refused| panic!("{refused:?}: {}", &html[..html.len().min(80)]));
    shown(&editor)
}

fn assert_pasted(cases: &[(&str, &str)]) {
    for (html, expected) in cases {
        assert_eq!(pasted(html), *expected, "{html:?}");
    }
}

#[test]
fn the_elements_it_knows_become_blocks_marks_and_links() {
    assert_pasted(&[
        ("<h1>a</h1><h6>b</h6><p>c</p><ul><li>d<li>e</ul><ol><li>f</ol>", "# a\n###### b\nc\n- d\n- e\n1. f"),
        ("<b>a</b><strong>b</strong><i>c</i><em>d</em><b><i>e</i></b>", "*ab*_cd_*_e_*"),
        ("<P>a<BR>b<Br/>c</P>", "a/b/c"),
        ("<a href=\"https://a.example/?b&amp;c\">x</a>", "[x](https://a.example/?b&c)"),
        // Bold goes on over the end of a block, as in a browser.
        ("<p><b>a</p><p>b</b>c</p>", "*a*\n*b*c"),
        ("<b>a<i>b</b>c</i>d", "*a**_b_*_c_d"),
        ("<a href=https://a.example>a<p>b</a>c", "[a](https://a.example)\n[b](https://a.example)c"),
        // A list in a list is the same list, and what is in an item is one.
        ("<ul><li>a<ol><li>b</ol><li><p>c</p></ul>d", "- a\n1. b\n- c\nd"),
        ("<li>a</li>b", "- a\nb"),
        ("<div>a<div>b</div>c</div>", "a\nb\nc"),
        ("<table><tr><td>a</td><td>b</td></tr><tr><th>c</table>", "a b\nc"),
        ("a<hr>b", "a\nb"),
    ]);
}

#[test]
fn spaces_are_those_a_browser_shows() {
    assert_pasted(&[
        ("  a \n\t b  <b> c</b> <br>  d ", "a b *c*/d"),
        ("<p>\n  <b>a </b>\n b\n</p>\n<p>\n</p>", "*a *b"),
        ("a&nbsp;&nbsp;b", "a\u{a0}\u{a0}b"),
        ("<p>a</p><p><br></p><p>b<br></p>", "a\n\nb"),
        ("<pre>\n a\n  b\r\n</pre>c  d", " a/  b\nc d"),
        ("<pre>\n\na</pre>", "/a"),
    ]);
}

#[test]
fn a_style_says_only_bold_and_italic() {
    assert_pasted(&[
        // As it comes from Google Docs: all in a `b` that is not bold.
        ("<b style=\"font-weight:normal;\"><span style='font-weight:700'>a</span><span style='font-style: italic'>b</span>c</b>", "*a*_b_c"),
        ("<span style='FONT-WEIGHT: Bold !important; color: red'>a</span>", "*a*"),
        ("<i style='font-style:normal'>a</i><span style='font-weight:599'>b</span><span style='font-weight:600'>c</span>", "ab*c*"),
        ("<span style='font-weight:url(javascript:x);background:url(https://a.example/)'>a</span>", "a"),
        ("<b style='font-weight'>a</b><b style='font-weight:'>b</b><b style='&#102;ont-weight:400'>c</b>", "*ab*c"),
        ("<p style='font-weight:bold'>a</p>", "a"),
    ]);
}

#[test]
fn scripts_styles_and_what_holds_no_text_go_with_their_content() {
    for name in ["script", "style", "title", "textarea", "iframe", "noscript", "noembed", "noframes", "xmp"] {
        // An end tag of another name, or a longer one, ends nothing.
        let html = format!("a<{name} x='>'><b>no</b></{name}x></b><!-- </ {name}></{}  y>b", name.to_uppercase());
        assert_eq!(pasted(&html), "ab", "{html}");
        assert_eq!(pasted(&format!("a<{name}>no</{name}")), "a");
        assert_eq!(pasted(&format!("a<{name}/>no</p>no")), "a", "it doesn't close itself");
    }
    for name in ["svg", "math", "template", "object", "select", "canvas", "audio", "video"] {
        let html = format!("a<{name}><p>no<{name}>no</{name}>no<script></{name}></script>no</{name}>b");
        assert_eq!(pasted(&html), "ab", "{html}");
    }
    assert_pasted(&[
        ("a<svg/>b<svg><style/><title/><svg/></svg>c", "abc"),
        ("a<plaintext>b</plaintext>c", "a"),
        ("a<svg onload=alert(1)><p>b", "a"),
        ("<head><title>no</title><meta charset=x><base href=//b.example></head><body>a", "a"),
    ]);
}

#[test]
fn unknown_elements_and_every_other_attribute_leave_only_text() {
    assert_pasted(&[
        ("<img src=x onerror=alert(1)>a", "a"),
        ("<p onclick='alert(1)' id=x class=\"y\" contenteditable>a</p>", "a"),
        ("<a href=https://a.example onmouseover=alert(1) target=_blank>a</a>", "[a](https://a.example)"),
        ("<x-y><button onclick=x>a</button><marquee onstart=x>b</marquee></x-y>", "ab"),
        ("<form action=javascript:x><input value=no><label>a</label></form>", "a"),
        ("<a xlink:href=https://a.example data-href=https://b.example>a</a>", "a"),
        // Of an attribute written twice, the first counts.
        ("<a href=https://a.example href=javascript:x>a</a>", "[a](https://a.example)"),
        ("<a href=javascript:x href=https://a.example>a</a>", "a"),
        ("<a href>a</a><a href=>b</a><a>c</a>", "abc"),
        ("<a/href='https://a.example'/>a", "[a](https://a.example)"),
        ("<a title='>' href = \"https://a.example\"x>a</a>", "[a](https://a.example)"),
    ]);
}

#[test]
fn a_less_than_sign_that_begins_no_tag_is_text() {
    assert_pasted(&[
        ("a < b", "a < b"),
        ("<3 1<2 <", "<3 1<2 <"),
        ("</3 </> </", "</3 </> </"),
        ("<! <? <!- <é <<b>c", "<! <? <!- <é <*c*"),
        ("a <= b && c >> d", "a <= b && c >> d"),
    ]);
}

#[test]
fn comments_and_declarations_go_and_only_what_really_opens_takes_the_rest() {
    assert_pasted(&[
        ("<!DOCTYPE html><html><body><!--StartFragment-->a<!--EndFragment--></body></html>", "a"),
        ("a<!-- <b> -- > -->b<!-->c<!--->d<!-- --!>e<!------>f", "abcdef"),
        ("a<!--[if gte mso 9]><xml><o:p>no</o:p></xml><![endif]-->b<![if !vml]>c<![endif]><?xml version='1'?>d", "abcd"),
        ("a<!-- b", "a"),
        ("a<b href='x>b</b>c", "a"),
        ("a<p", "a"),
        ("a</p b", "a"),
        ("a<!doctype", "a"),
        ("a<b c", "a"),
    ]);
}

#[test]
fn references_are_read_once() {
    assert_pasted(&[
        ("&lt;b&gt;a&lt;/b&gt; &amp;lt;", "<b>a</b> &lt;"),
        ("&lt;script&gt;alert(1)&lt;/script&gt;", "<script>alert(1)</script>"),
        ("&#97;&#x62;&#X63;&#100x &#0000000000000000000000000000000000000000000000101;", "abcdx e"),
        ("&eacute;&yuml;&nbsp;&hellip;&euro;&#128;&#150;", "éÿ\u{a0}…€€–"),
        ("&#0;&#xd800;&#99999999999999999999;", "\u{fffd}\u{fffd}\u{fffd}"),
        ("&#1;&#27;a", "a"),
        ("&nosuch; &amp &; &#; &#x; &", "&nosuch; &amp &; &#; &#x; &"),
        ("a&#10;&#32;b", "a b"),
    ]);
}

#[test]
fn nesting_of_any_depth_keeps_the_text() {
    let deep = 20_000;
    for (open, close) in [("<b>", "</b>"), ("<span>", "</span>"), ("<ul>", "</ul>"), ("<x>", "</x>"), ("<pre>", "</pre>")] {
        assert_eq!(pasted(&format!("{}a{}b", open.repeat(deep), close.repeat(deep))).replace(['*', '\n', '-', ' '], ""), "ab");
    }
    // The first hundred are followed, and the end tags still match.
    let html = format!("{}<i>a{}b</b>c</b>d", "<b>".repeat(100), "</i>".to_string() + &"</b>".repeat(98));
    assert_eq!(pasted(&html), "*abc*d");
    let html = format!("{}<ol><li>a{}<li>b</ul>c", "<ul>".repeat(100), "</ol>".to_string() + &"</ul>".repeat(99));
    assert_eq!(pasted(&html), "- a\n- b\nc");
    assert_eq!(pasted(&format!("a{}no{}b", "<svg>".repeat(deep), "</svg>".repeat(deep))), "ab");
}

/// The reader only goes forward. One that went back at each of these would
/// need minutes for it, and whatever limits the time of the tests ends it.
#[test]
fn a_long_input_is_read_in_one_pass_and_one_that_is_too_long_not_at_all() {
    let fill = |piece: &str, length: usize| piece.repeat(length / piece.len()) + &" ".repeat(length % piece.len());
    for piece in [
        "<!--", "<!---->", "<!-- --", "<script></scrip", "</script", "<svg>", "<title></", "<b x='", "<b/", "<b></b>",
        "<i><b></i>", "<ul>", "<a href=javascript:x>", "<!", "&#", "& ", " ", "<span style='font-weight:1;;;;;'>",
    ] {
        let mut editor = editor(Vec::new());
        // Read to the end, or until the document is full of its text.
        let done = editor.paste_html(&fill(piece, MAX_HTML / 16));
        assert!(done.is_ok() || editor == RichText::default(), "{piece:?}");
    }
    let longest = fill("<b></b>", MAX_HTML);
    assert_eq!(editor(Vec::new()).paste_html(&longest), Ok(()));
    assert_eq!(editor(Vec::new()).paste_html(&(longest + " ")), Err(Refused::HtmlTooLong));
}

#[test]
fn html_with_more_than_a_document_holds_is_refused_whole() {
    let long_link = format!("<a href=https://a.example/{}>", "x".repeat(2_000));
    for html in [
        "x".repeat(MAX_CHARACTERS + 1),
        "<p>x".repeat(MAX_PIECES / 2 + 1),
        "<b>x</b>y".repeat(MAX_PIECES / 2),
        "<p><br>".repeat(MAX_PIECES + 1),
        long_link + &"<p>x".repeat(600),
        // Each line break is an element of the page.
        "<pre>".to_string() + &"\n".repeat(MAX_PIECES) + "x",
        "x<br>".repeat(MAX_PIECES),
    ] {
        let mut editor = paragraph("a");
        let before = editor.clone();
        assert_eq!(editor.paste_html(&html), Err(Refused::DocumentFull), "{}", &html[..20]);
        assert_eq!(editor, before);
    }
    assert_eq!(pasted(&"<p>x".repeat(MAX_PIECES / 2)).len(), MAX_PIECES - 1);
}

/// The space or break that ends a block goes, and counts for nothing: not
/// itself, nor the run it was, nor the address of its link.
#[test]
fn what_goes_from_the_end_of_a_block_leaves_no_count() {
    let link = format!("<a href=https://a.example/{}>", "x".repeat(2_000));
    for (html, characters, pieces) in [
        (format!("<p>x{link} </a></p>").repeat(1_000), 1_000, 2_000),
        (format!("<p>x{link}<br></a></p>").repeat(1_000), 1_000, 2_000),
        (format!("<p>{} </p>", "x".repeat(100)).repeat(10_000), MAX_CHARACTERS, MAX_PIECES),
        ("<p>x<br></p>".repeat(10_000), 10_000, MAX_PIECES),
        ("<p>x<b> </b><br></p>".repeat(10_000), 10_000, MAX_PIECES),
    ] {
        let mut editor = editor(Vec::new());
        assert_eq!(editor.paste_html(&html), Ok(()), "{}", &html[..20]);
        let blocks = editor.document().blocks();
        let runs = blocks.iter().map(|block| block.runs().len()).sum::<usize>();
        let length = blocks.iter().map(Block::len).sum::<usize>();
        assert_eq!((length, blocks.len() + runs), (characters, pieces), "{}", &html[..20]);
    }
}

#[test]
fn no_hostile_page_gets_an_element_or_an_attribute_in() {
    let known = ["div", "p", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "strong", "em", "a", "br"];
    let attributes = ["data-part", "role", "aria-multiline", "aria-label", "tabindex", "href"];
    for html in [
        "<svg><p><style><!--</style><img title='--><img src=x onerror=alert(1)>'>",
        "<math><mtext><table><mglyph><style><!--</style><img title='--&gt;&lt;img src=1 onerror=alert(1)&gt;'>",
        "<noscript><p title='</noscript><img src=x onerror=alert(1)>'>",
        "<a href='https://a.example/' onclick='alert(1)'\">\"><img src=x onerror=alert(1)>",
        "<scr<script>ipt>alert(1)</scr</script>ipt>",
        "<<script>alert(1)//<</script>",
        "<img src='x' onerror='alert(1)' <p>a",
        "<a href='https://a.example/&quot; onclick=&quot;alert(1)'>x</a>",
        "<a href=\"&#x6a;avascript&#58;alert(1)\">x</a>",
        "<iframe srcdoc='<script>alert(1)</script>'></iframe><p>\0<b\0>x",
        "&lt;img src=x onerror=alert(1)&gt;",
        "<template><script>alert(1)</script></template><textarea></textarea><script>alert(1)</script>",
    ] {
        let mut editor = editor(Vec::new());
        editor.paste_html(html).unwrap();
        let view = editor.view("x").unwrap();
        let mut left = vec![&view];
        while let Some(element) = left.pop() {
            let ui::element::Element::Node(node) = element else { continue };
            assert!(known.contains(&node.tag()), "{html}: {}", node.tag());
            for (name, value) in node.attrs() {
                assert!(attributes.contains(&name.as_str()), "{html}: {name}");
                assert!(name != "href" || value.starts_with("https://a.example"), "{html}: {value}");
            }
            left.extend(node.children());
        }
        // And in the page that a server sends, each `<` is one of ours.
        let page = render_to_string(&view);
        for after in page.split('<').skip(1) {
            let name = after.trim_start_matches('/').split([' ', '>']).next().unwrap();
            assert!(known.contains(&name), "{html}: {page}");
        }
    }
}
