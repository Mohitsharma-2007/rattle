//! Islands: what the server writes for one, and what it refuses.

use crate::element::{BuildError, Element, Node};
use crate::head::{self, render_document};
use crate::island::Island;
use crate::markup;
use crate::render::render_to_string;

fn button(text: &str) -> Element {
    markup!(button { { text } }).unwrap()
}

fn counter(state: &str) -> Result<Island, BuildError> {
    Island::new("counter", "islands.wasm", state, button("3"))
}

/// The message of an island that was refused.
fn refused(result: Result<Element, BuildError>) -> String {
    match result {
        Err(BuildError::Island(why)) => why,
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn an_island_is_its_view_in_a_tag_that_names_its_code_and_state() {
    let html = render_to_string(&markup!(div { class: "likes", island: counter("[3]") }).unwrap());
    assert_eq!(
        html,
        "<div class=\"likes\" data-ui-island=\"counter\" data-ui-src=\"islands.wasm\" data-ui-state=\"[3]\"><button>3</button></div>"
    );
    // The page picks the tag, and what follows on the page is not the island's.
    let html = render_to_string(&markup!(p { "Liked " span { island: counter("3") } " times" }).unwrap());
    assert!(html.starts_with("<p>Liked <span data-ui-island=") && html.ends_with("</button></span> times</p>"), "{html}");
}

#[test]
fn a_state_cannot_leave_its_attribute() {
    let state = "\"><script>alert('1')</script>&quot;<!--";
    let html = render_to_string(&markup!(div { island: counter(state) }).unwrap());
    assert!(
        html.contains("data-ui-state=\"&quot;&gt;&lt;script&gt;alert(&#39;1&#39;)&lt;/script&gt;&amp;quot;&lt;!--\"><button>"),
        "{html}"
    );
}

#[test]
fn a_page_loads_the_script_once_and_only_with_an_island() {
    let likes = || vec![head::module("/page.js"), markup!(div { island: counter("3") }).unwrap()];
    let two = render_document("en", &markup!(main { { likes() } { likes() } }).unwrap());
    let script = "<script type=\"module\" src=\"/page.js\"></script>";
    assert!(two.contains(&format!("{script}</head>")) && two.matches("<script").count() == 1, "{two}");
    assert_eq!(two.matches("data-ui-island").count(), 2, "{two}");
    let none = render_document("en", &markup!(main { p { "Only text" } }).unwrap());
    assert_eq!(none, "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"></head><body><main><p>Only text</p></main></body></html>");
}

#[test]
fn an_island_inside_another_is_refused_with_what_to_do_instead() {
    // The inner one comes from a component that the outer one's view calls,
    // some levels down.
    fn search() -> Result<Element, BuildError> {
        markup!(div { island: Island::new("search", "islands.wasm", "null", button("Find")) })
    }
    let view = markup!(section { p { "Menu" } nav { { search() } } }).unwrap();
    let why = refused(markup!(div { island: Island::new("menu", "islands.wasm", "null", view) }));
    assert!(why.starts_with("island `search` is inside the view of island `menu`: put the two side by side"), "{why}");
    assert!(why.contains("draws it without `island:`"), "{why}");
    // The view can be the tag of the inner one itself.
    let why = refused(markup!(div { island: Island::new("menu", "islands.wasm", "null", search().unwrap()) }));
    assert!(why.starts_with("island `search`"), "{why}");
    // Side by side is what the message says, and it works.
    assert!(markup!(main { { search() } div { island: counter("3") } }).is_ok());
}

#[test]
fn an_islands_tag_holds_nothing_else() {
    for page in [
        markup!(div { island: counter("3"), "text" }),
        markup!(div { island: counter("3"), p { "after" } }),
        markup!(div { island: counter("3"), island: counter("4") }),
    ] {
        let why = refused(page);
        assert!(why.contains("holds other children") && why.contains("beside that tag"), "{why}");
    }
    let twice = markup!(div { "data-ui-state": "4", island: counter("3") });
    assert_eq!(twice, Err(BuildError::DuplicateAttribute("data-ui-state".into())));
}

#[test]
fn an_islands_name_is_the_end_of_a_functions_name() {
    for bad in ["", "Counter", "9a", "_a", "a-b", "a b", "a\"", "é", "__proto__", "a\n"] {
        let why = refused(markup!(div { island: Island::new(bad, "islands.wasm", "3", button("3")) }));
        assert!(why.contains("is no name for an island"), "{bad:?}: {why}");
    }
    for good in ["a", "counter", "search_2"] {
        assert_eq!(Island::new(good, "islands.wasm", "3", button("3")).unwrap().name(), good);
    }
    let plain = Element::node(Node::new("p").unwrap());
    assert!(Island::new("a", "islands.wasm", "3", plain).is_ok());
}
