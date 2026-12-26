//! Whole-crate properties over generated trees: the claims the module docs
//! make, checked here until they are contracts.

mod a11y;
mod css_module;
mod direction;
mod editor;
mod format;
mod html;
mod i18n;
mod island;
mod lint;
mod markup;
mod page_assets;
mod plural;
mod props;
mod registry;
mod server_only;
mod style;
mod utility;

use crate::diff::{apply, diff, Patch};
use crate::element::{BuildError, Element, Node};
use crate::render::{render_terminal, render_to_string};

/// A folder of its own for each use, deleted when the test ends, also when it fails. The process id alone is no
/// name of its own: every test of this binary runs in one process, side by side.
// A build with Rattle leaves it out with the tests that compile a page (see markup.rs).
#[cfg(panic = "unwind")]
struct Scratch(std::path::PathBuf);

#[cfg(panic = "unwind")]
impl Scratch {
    fn new(name: &str) -> Scratch {
        static USED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = USED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("ui-{name}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Scratch(path)
    }
}

#[cfg(panic = "unwind")]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
#[cfg(panic = "unwind")]
fn two_scratch_folders_of_one_name_are_two_and_go_when_dropped() {
    let (a, b) = (Scratch::new("twice"), Scratch::new("twice"));
    assert_ne!(a.0, b.0);
    std::fs::write(a.0.join("page.rs"), "a").unwrap();
    let gone = a.0.clone();
    drop(a);
    assert!(!gone.exists() && b.0.exists());
}

/// A small deterministic generator, so a failure reproduces from its seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const TEXTS: [&str; 11] = ["", "a", "<b>", "&amp;", "\"q\" 'a'", "</div>", "x > y", "é ✓", "\nline", "a\rb", "\r\n"];
const TAGS: [&str; 5] = ["div", "span", "li", "pre", "br"];

fn tree(rng: &mut Rng, depth: u32) -> Element {
    if depth == 0 || rng.below(4) == 0 {
        return Element::text(TEXTS[rng.below(TEXTS.len() as u64) as usize]);
    }
    let mut node = Node::new(TAGS[rng.below(TAGS.len() as u64) as usize]).unwrap();
    if rng.below(2) == 0 {
        node = node.attr("class", TEXTS[rng.below(TEXTS.len() as u64) as usize]).unwrap();
    }
    if node.is_void() {
        return Element::node(node);
    }
    let keyed = rng.below(2) == 0;
    let mut keys: Vec<u64> = (0..6).collect();
    for _ in 0..rng.below(5) {
        let child = if keyed {
            let key = keys.remove(rng.below(keys.len() as u64) as usize);
            let tag = TAGS[rng.below(TAGS.len() as u64 - 1) as usize];
            let inner = Node::new(tag).unwrap().key(&key.to_string());
            Element::node(inner.child(tree(rng, depth - 1)).unwrap())
        } else {
            tree(rng, depth - 1)
        };
        node = node.child(child).unwrap();
    }
    Element::node(node)
}

#[test]
fn applying_the_diff_gives_the_new_tree() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for case in 0..5000 {
        let a = tree(&mut rng, 4);
        let b = tree(&mut rng, 4);
        let mut live = a.clone();
        apply(&mut live, &diff(&a, &b)).unwrap_or_else(|e| panic!("case {case}: {e:?}"));
        assert_eq!(live, b, "case {case}");
    }
}

#[test]
fn equal_trees_give_no_patches() {
    let mut rng = Rng(7);
    for _ in 0..1000 {
        let a = tree(&mut rng, 4);
        assert_eq!(diff(&a, &a.clone()), Vec::new());
    }
}

fn list(keys: &[&str]) -> Element {
    let mut ul = Node::new("ul").unwrap();
    for key in keys {
        let li = Node::new("li").unwrap().key(key).child(Element::text(key)).unwrap();
        ul = ul.child(Element::node(li)).unwrap();
    }
    Element::node(ul)
}

#[test]
fn keyed_children_found_in_both_are_moved_not_rebuilt() {
    let a = list(&["a", "b", "c", "d"]);
    let b = list(&["d", "b", "e", "a"]);
    let patches = diff(&a, &b);
    for patch in &patches {
        match patch {
            Patch::Insert { child: Element::Node(n), .. } => assert_eq!(n.key_of(), Some("e")),
            Patch::Replace { .. } | Patch::SetText { .. } => panic!("rebuilt: {patch:?}"),
            _ => {}
        }
    }
    let mut live = a.clone();
    apply(&mut live, &patches).unwrap();
    assert_eq!(live, b);
}

#[test]
fn reorders_move_only_the_rows_they_need_to() {
    let a = list(&["a", "b", "c", "d", "e"]);
    for (keys, moves) in [
        (["b", "c", "d", "e", "a"], 1),
        (["e", "a", "b", "c", "d"], 1),
        (["e", "b", "c", "d", "a"], 2),
        (["a", "d", "b", "e", "c"], 2),
        (["e", "d", "c", "b", "a"], 4),
    ] {
        let b = list(&keys);
        let patches = diff(&a, &b);
        assert_eq!(patches.len(), moves);
        assert!(patches.iter().all(|p| matches!(p, Patch::Move { .. })));
        let mut live = a.clone();
        apply(&mut live, &patches).unwrap();
        assert_eq!(live, b);
    }
}

#[test]
fn a_conditional_child_leaves_its_neighbors_alone() {
    let node = Node::new("section").unwrap().child(Element::text("start")).unwrap();
    let note = Element::node(Node::new("aside").unwrap().key("note"));
    let with = node.clone().child(note.clone()).unwrap();
    let end = Element::node(Node::new("input").unwrap());
    let a = Element::node(node.child(end.clone()).unwrap());
    let b = Element::node(with.child(end).unwrap());
    assert_eq!(diff(&a, &b), [Patch::Insert { path: vec![], index: 1, child: note }]);
    assert_eq!(diff(&b, &a), [Patch::Remove { path: vec![], index: 1 }]);
}

#[test]
fn duplicate_sibling_keys_name_the_key() {
    let item = Element::node(Node::new("li").unwrap().key("same"));
    let parent = Node::new("ul").unwrap().child(item.clone()).unwrap();
    let result = parent.child(item);
    assert_eq!(result, Err(BuildError::DuplicateKey("same".into())));
}

#[test]
fn a_batch_checks_keys_against_existing_and_new_siblings() {
    let item = |key: &str| Element::node(Node::new("li").unwrap().key(key));
    let list = Node::new("ul").unwrap().child(item("first")).unwrap();
    for key in ["first", "next"] {
        let rows = [item("next"), Element::text("gap"), item(key)];
        assert_eq!(list.clone().with_children(rows), Err(BuildError::DuplicateKey(key.into())));
    }
}

#[test]
fn a_batch_preserves_unkeyed_siblings_and_their_order() {
    let label = Element::text("Tasks");
    let field = Element::node(Node::new("input").unwrap());
    let row = Element::node(Node::new("label").unwrap().key("draft"));
    let children = [field.clone(), row, Element::text("end"), field];
    let list = Node::new("section").unwrap().child(label).unwrap();
    let mut expected = list.clone();
    for child in children.clone() {
        expected = expected.child(child).unwrap();
    }
    assert_eq!(list.with_children(children), Ok(expected));
}

#[test]
fn a_void_node_accepts_only_an_empty_batch() {
    let br = Node::new("BR").unwrap();
    assert_eq!(br.clone().with_children([]), Ok(br.clone()));
    assert_eq!(br.with_children([Element::text("")]), Err(BuildError::ChildOfVoid("br".into())));
}

#[test]
fn html_void_elements_are_childless_and_render_only_start_tags() {
    for tag in [
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source",
        "track", "wbr",
    ] {
        let node = Node::new(tag).unwrap();
        assert_eq!(render_to_string(&Element::node(node.clone())), format!("<{tag}>"));
        // A batch is refused the same way: `a_void_node_accepts_only_an_empty_batch`.
        assert_eq!(node.child(Element::text("child")), Err(BuildError::ChildOfVoid(tag.into())));
    }

    let picture = Node::new("picture")
        .unwrap()
        .child(Element::node(Node::new("source").unwrap()))
        .unwrap();
    assert_eq!(render_to_string(&Element::node(picture)), "<picture><source></picture>");
}

#[test]
fn a_patch_on_a_missing_path_is_refused() {
    let mut live = list(&["a"]);
    let bad = [Patch::Remove { path: vec![5], index: 0 }];
    assert!(apply(&mut live, &bad).is_err());
    assert_eq!(live, list(&["a"]));
}

/// A strict parser for the HTML that `render_to_string` writes. It is the
/// test's oracle, written apart from the renderer.
fn parse(html: &str) -> Vec<Element> {
    // As in a browser, the input stream turns each CR and CR LF into one
    // LF before anything else reads it (HTML 13.2.3.5).
    let html = html.replace("\r\n", "\n").replace('\r', "\n");
    let chars: Vec<char> = html.chars().collect();
    let mut at = 0;
    let out = parse_children(&chars, &mut at, None);
    assert_eq!(at, chars.len(), "trailing input in {html:?}");
    out
}

fn parse_children(s: &[char], at: &mut usize, close: Option<&str>) -> Vec<Element> {
    let mut out = Vec::new();
    loop {
        if *at == s.len() {
            assert!(close.is_none(), "unclosed {close:?}");
            return out;
        }
        if s[*at] == '<' && s.get(*at + 1) == Some(&'/') {
            let end = s[*at..].iter().position(|&c| c == '>').unwrap() + *at;
            let name: String = s[*at + 2..end].iter().collect();
            assert_eq!(Some(name.as_str()), close, "wrong close tag");
            *at = end + 1;
            return out;
        }
        if s[*at] == '<' {
            out.push(Element::node(parse_node(s, at)));
        } else {
            let start = *at;
            while *at < s.len() && s[*at] != '<' {
                assert!(s[*at] != '>', "raw > in text");
                *at += 1;
            }
            out.push(Element::text(&unescape(&s[start..*at])));
        }
    }
}

fn parse_node(s: &[char], at: &mut usize) -> Node {
    *at += 1;
    let tag = take_name(s, at);
    let mut node = Node::new(&tag).unwrap();
    while s[*at] == ' ' {
        *at += 1;
        let name = take_name(s, at);
        assert_eq!(&s[*at..*at + 2], &['=', '"']);
        *at += 2;
        let start = *at;
        while s[*at] != '"' {
            assert!(!"<>'".contains(s[*at]), "raw quote or bracket in attribute");
            *at += 1;
        }
        node = node.attr(&name, &unescape(&s[start..*at])).unwrap();
        *at += 1;
    }
    assert_eq!(s[*at], '>');
    *at += 1;
    if node.is_void() {
        return node;
    }
    // As in a browser: one line feed right after these start tags is dropped.
    if matches!(tag.as_str(), "pre" | "textarea" | "listing") && s.get(*at) == Some(&'\n') {
        *at += 1;
    }
    for child in parse_children(s, at, Some(&tag)) {
        node = node.child(child).unwrap();
    }
    node
}

fn take_name(s: &[char], at: &mut usize) -> String {
    let start = *at;
    while s[*at].is_ascii_alphanumeric() || s[*at] == '-' {
        *at += 1;
    }
    s[start..*at].iter().collect()
}

fn unescape(s: &[char]) -> String {
    let text: String = s.iter().collect();
    text.replace("&#13;", "\r").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")
}

/// Adjacent text children merge when parsed, as in a browser, so compare
/// against the tree with them merged.
fn merge_text(e: &Element) -> Element {
    match e {
        Element::Text(_) => e.clone(),
        Element::Node(n) => {
            let mut out = Node::new(n.tag()).unwrap();
            for (k, v) in n.attrs() {
                out = out.attr(k, v).unwrap();
            }
            let mut pending: Option<String> = None;
            for child in n.children() {
                match child {
                    Element::Text(t) => pending.get_or_insert_with(String::new).push_str(t),
                    other => {
                        if let Some(t) = pending.take().filter(|t| !t.is_empty()) {
                            out = out.child(Element::text(&t)).unwrap();
                        }
                        out = out.child(merge_text(other)).unwrap();
                    }
                }
            }
            if let Some(t) = pending.filter(|t| !t.is_empty()) {
                out = out.child(Element::text(&t)).unwrap();
            }
            Element::node(out)
        }
    }
}

/// Keys aren't rendered, so drop them before comparing.
fn without_keys(e: &Element) -> Element {
    match e {
        Element::Text(_) => e.clone(),
        Element::Node(n) => {
            let mut out = Node::new(n.tag()).unwrap();
            for (k, v) in n.attrs() {
                out = out.attr(k, v).unwrap();
            }
            for child in n.children() {
                out = out.child(without_keys(child)).unwrap();
            }
            Element::node(out)
        }
    }
}

#[test]
fn a_leading_line_break_in_pre_textarea_and_listing_survives_parsing() {
    // An HTML parser drops one line feed right after `<pre>`, `<textarea>`
    // or `<listing>` (HTML 13.2.6.4.7), so the renderer writes one more
    // there; everywhere else it writes none. A CR is written as `&#13;`,
    // which the parser neither reads as a line feed nor drops.
    for tag in ["pre", "textarea", "listing"] {
        for (texts, html) in [
            (&["\nline two"][..], format!("<{tag}>\n\nline two</{tag}>")),
            (&["\rx"][..], format!("<{tag}>&#13;x</{tag}>")),
            (&["", "\n"][..], format!("<{tag}>\n\n</{tag}>")),
            (&["x\n"][..], format!("<{tag}>x\n</{tag}>")),
            (&[][..], format!("<{tag}></{tag}>")),
        ] {
            let mut node = Node::new(tag).unwrap();
            for text in texts {
                node = node.child(Element::text(text)).unwrap();
            }
            assert_eq!(render_to_string(&Element::node(node)), html, "{texts:?}");
        }
    }
    let div = Node::new("div").unwrap().child(Element::text("\nx")).unwrap();
    assert_eq!(render_to_string(&Element::node(div)), "<div>\nx</div>");
}

#[test]
fn rendered_html_parses_back_to_the_same_tree() {
    let mut rng = Rng(42);
    for case in 0..5000 {
        let Element::Node(root) = tree(&mut rng, 4) else { continue };
        let expected = merge_text(&without_keys(&Element::node(root.clone())));
        let html = render_to_string(&Element::node(root));
        assert_eq!(parse(&html), vec![expected], "case {case}: {html}");
    }
}

#[test]
fn nul_is_written_as_the_replacement_character() {
    // No HTML carries U+0000: a parser drops it from text and reads it, or
    // `&#0;`, as U+FFFD in an attribute. So it is written as U+FFFD in both.
    let p = Node::new("p").unwrap().attr("title", "a\0b").unwrap();
    let p = p.child(Element::text("a\0b")).unwrap();
    assert_eq!(render_to_string(&Element::node(p)), "<p title=\"a\u{FFFD}b\">a\u{FFFD}b</p>");
}

#[test]
fn text_cannot_open_a_tag() {
    let p = Node::new("p").unwrap().attr("title", "\"><script>").unwrap();
    let p = p.child(Element::text("<script>alert(1)</script>")).unwrap();
    let html = render_to_string(&Element::node(p));
    assert_eq!(html, "<p title=\"&quot;&gt;&lt;script&gt;\">&lt;script&gt;alert(1)&lt;/script&gt;</p>");
}

#[test]
fn terminal_rendering_concatenates_text_in_tree_order() {
    let span = Node::new("span").unwrap().child(Element::text("world")).unwrap();
    let input = Node::new("input").unwrap().attr("value", "not text").unwrap();
    let div = Node::new("div")
        .unwrap()
        .attr("class", "not text either")
        .unwrap()
        .child(Element::text("Hello, "))
        .unwrap()
        .child(Element::node(span))
        .unwrap()
        .child(Element::node(input))
        .unwrap()
        .child(Element::text("!"))
        .unwrap();
    assert_eq!(render_terminal(&Element::node(div)), "Hello, world!");
    assert_eq!(render_terminal(&Element::text("plain")), "plain");
}

#[test]
fn terminal_rendering_escapes_text_that_could_drive_a_terminal() {
    let text = "a\nb\r\u{1b}[2J\u{9b}31m\u{7f}\u{2028}\u{2029}\u{061c}\u{202e}\\u{a}";
    let p = Node::new("p").unwrap().child(Element::text(text)).unwrap();
    assert_eq!(
        render_terminal(&Element::node(p)),
        concat!(
            "a\\u{a}b\\u{d}",
            "\\u{1b}[2J\\u{9b}31m\\u{7f}",
            "\\u{2028}\\u{2029}\\u{61c}\\u{202e}",
            "\\\\u{a}"
        )
    );
}

fn assert_terminal_escape(value: u32) {
    let c = char::from_u32(value).unwrap();
    let text = c.to_string();
    assert_eq!(
        render_terminal(&Element::text(&text)),
        format!("\\u{{{:x}}}", value),
        "U+{value:04X}"
    );
}

#[test]
fn terminal_rendering_escapes_every_bidirectional_mark() {
    let ranges = [
        0x061c_u32..=0x061c,
        0x200e..=0x200f,
        0x202a..=0x202e,
        0x2066..=0x2069,
    ];
    for range in ranges {
        for value in range {
            assert_terminal_escape(value);
        }
    }
}

#[test]
fn terminal_rendering_escapes_line_and_paragraph_separators() {
    for value in 0x2028_u32..=0x2029 {
        assert_terminal_escape(value);
    }
}

#[test]
fn terminal_rendering_escapes_c0_del_and_c1_controls() {
    for value in (0x00_u32..=0x1f).chain(0x7f..=0x9f) {
        assert_terminal_escape(value);
    }
}

#[test]
fn terminal_rendering_doubles_backslashes() {
    assert_eq!(render_terminal(&Element::text("a\\b\\\\c")), "a\\\\b\\\\\\\\c");
    assert_eq!(render_terminal(&Element::text("\\u{a}")), "\\\\u{a}");
    assert_eq!(render_terminal(&Element::text("\n")), "\\u{a}");
}

fn page(parts: Vec<Element>) -> Element {
    Element::node(Node::new("div").unwrap().with_children(parts).unwrap())
}

#[test]
fn a_components_head_entries_go_and_come_with_it_and_the_last_title_wins() {
    use crate::head::{self, render_document};
    let widget = || page(vec![head::title("Widget"), head::script("/widget.js"), Element::text("w")]);
    let with = render_document("en", &page(vec![head::title("Layout"), widget(), head::script("/widget.js")]));
    assert_eq!(
        with,
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Widget</title>\
         <script src=\"/widget.js\" defer=\"\"></script></head><body><div><div>w</div></div></body></html>"
    );
    let without = render_document("en", &page(vec![head::title("Layout")]));
    assert_eq!(without, "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Layout</title></head><body><div></div></body></html>");
}

#[test]
fn head_values_cannot_leave_their_place() {
    use crate::head::{self, render_document};
    let document = render_document("en\"x", &page(vec![head::title("</title><script>"), head::meta("description", "\"><script>")]));
    assert!(!document.contains("<script>"), "{document}");
    assert!(document.starts_with("<!DOCTYPE html><html lang=\"en&quot;x\">"), "{document}");
}

/// A bar chart: a gradient, two bars, a linked label and an HTML caption.
fn chart(first: &str) -> Element {
    let n = |tag: &str, attrs: &[(&str, &str)], children: Vec<Element>| {
        let node = attrs.iter().fold(Node::new(tag).unwrap(), |node, (k, v)| node.attr(k, v).unwrap());
        Element::node(node.with_children(children).unwrap())
    };
    n("figure", &[], vec![n("svg", &[("xmlns", crate::svg::SVG_NS), ("viewbox", "0 0 100 50"), ("preserveaspectratio", "none")], vec![
        n("defs", &[], vec![n("lineargradient", &[("id", "fill"), ("gradientunits", "userSpaceOnUse")], vec![
            n("stop", &[("offset", "0"), ("stop-color", "#f74c00")], vec![]),
        ])]),
        n("rect", &[("x", "10"), ("y", "0"), ("width", "30"), ("height", first), ("fill", "url(#fill)")], vec![]),
        n("rect", &[("x", "60"), ("y", "0"), ("width", "30"), ("height", "20")], vec![]),
        n("a", &[("XLINK:HREF", "#total")], vec![n("text", &[("x", "50"), ("y", "48"), ("textLength", "40")], vec![Element::text("Sales")])]),
        n("foreignObject", &[("width", "100"), ("height", "10")], vec![n("p", &[], vec![Element::text("2026")])]),
    ])])
}

#[test]
fn an_svg_chart_renders_with_svg_names_and_namespaces() {
    use crate::svg::{HTML_NS, SVG_NS, XLINK_NS, attr_namespace, namespaces};
    assert_eq!(
        render_to_string(&chart("40")),
        concat!(
            r#"<figure><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50" preserveAspectRatio="none">"#,
            r##"<defs><linearGradient id="fill" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#f74c00"></stop></linearGradient></defs>"##,
            r##"<rect x="10" y="0" width="30" height="40" fill="url(#fill)"></rect><rect x="60" y="0" width="30" height="20"></rect>"##,
            r##"<a xlink:href="#total"><text x="50" y="48" textLength="40">Sales</text></a>"##,
            r#"<foreignObject width="100" height="10"><p>2026</p></foreignObject></svg></figure>"#,
        )
    );
    let spaces = namespaces(&chart("40"));
    let of = |tag: &str| spaces.iter().find(|(t, _)| t == tag).unwrap().1;
    assert_eq!(of("figure"), HTML_NS);
    for tag in ["svg", "defs", "linearGradient", "stop", "rect", "a", "text", "foreignObject"] {
        assert_eq!(of(tag), SVG_NS, "{tag}");
    }
    assert_eq!(of("p"), HTML_NS);
    assert_eq!(attr_namespace("xlink:href", SVG_NS), Some(XLINK_NS));
    assert_eq!(attr_namespace("viewBox", SVG_NS), None);
    // An animation is a new height: one patch, on that attribute's node.
    let patches = diff(&chart("40"), &chart("45"));
    assert!(matches!(patches.as_slice(), [Patch::SetAttrs { path, attrs }] if path == &[0, 1] && attrs.iter().any(|(k, v)| k == "height" && v == "45")), "{patches:?}");
    // Another prefix, or a second colon, is still not a name.
    for name in ["xlink:bad", "on:click", "xlink:href:x", ":href"] {
        assert_eq!(Node::new("a").unwrap().attr(name, "x").err(), Some(BuildError::BadAttribute(name.into())));
    }
}

/// SVG's `title` and `desc` hold HTML, as `foreignObject` does: the HTML
/// parser reads all three as HTML integration points. It puts a prefixed
/// name in its namespace only on an SVG node. The namespaces below are
/// those html5lib gives the same markup.
#[test]
fn svg_integration_points_and_prefixed_names_follow_the_parser() {
    use crate::svg::{HTML_NS, SVG_NS, XML_NS, XMLNS_NS, attr_namespace, namespaces};
    let n = |tag: &str, attrs: &[(&str, &str)], children: Vec<Element>| {
        let node = attrs.iter().fold(Node::new(tag).unwrap(), |node, (k, v)| node.attr(k, v).unwrap());
        Element::node(node.with_children(children).unwrap())
    };
    let tree = n("div", &[], vec![
        n("svg", &[], vec![
            n("title", &[], vec![n("b", &[], vec![Element::text("x")])]),
            n("desc", &[], vec![n("span", &[], vec![Element::text("y")]), n("svg", &[], vec![n("g", &[], vec![])])]),
            n("a", &[("xlink:href", "#a")], vec![n("text", &[], vec![n("tspan", &[], vec![Element::text("t")])])]),
        ]),
        n("p", &[("xml:lang", "fr")], vec![Element::text("z")]),
    ]);
    assert_eq!(
        render_to_string(&tree),
        concat!(
            r#"<div><svg><title><b>x</b></title><desc><span>y</span><svg><g></g></svg></desc>"#,
            r##"<a xlink:href="#a"><text><tspan>t</tspan></text></a></svg><p xml:lang="fr">z</p></div>"##,
        )
    );
    let expected = [
        ("div", HTML_NS), ("svg", SVG_NS), ("title", SVG_NS), ("b", HTML_NS), ("desc", SVG_NS), ("span", HTML_NS),
        ("svg", SVG_NS), ("g", SVG_NS), ("a", SVG_NS), ("text", SVG_NS), ("tspan", SVG_NS), ("p", HTML_NS),
    ];
    assert_eq!(namespaces(&tree), expected.map(|(tag, ns)| (tag.to_owned(), ns)));
    assert_eq!(attr_namespace("xml:space", SVG_NS), Some(XML_NS));
    assert_eq!(attr_namespace("xmlns", SVG_NS), Some(XMLNS_NS));
    for name in ["xml:lang", "xlink:href", "xmlns"] {
        assert_eq!(attr_namespace(name, HTML_NS), None, "{name}");
    }
}
