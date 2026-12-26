// A static page with one island, built twice from this file. The server
// program draws all of it. The browser's Wasm exports only the island, so the
// linker leaves out the ten sections, which stack/ui-web/test_islands.py checks
// against a build with `--cfg whole_page`, where the whole page is one app.
#![recursion_limit = "256"]

use json::Value;
use ui::element::{BuildError, Element};
use ui::markup;
use ui_state::runtime::{App, Outbox};
use ui_web::hydration::{self, Hydrate};

/// The island: a button that counts.
pub struct Counter;

pub struct Likes {
    label: String,
    count: u32,
}

impl App for Counter {
    type State = Likes;
    type Msg = ();

    fn update(likes: &mut Likes, _: (), _: &mut Outbox<()>) {
        likes.count = likes.count.saturating_add(1);
        // For the rest of the page, which hears it as a DOM event.
        ui_web::emit::emit("liked", Value::Number(likes.count.into())).unwrap();
    }

    fn view(likes: &Likes) -> Element {
        markup!(button { "data-on-click": "like", { &likes.label } ": " span { { likes.count } } }).unwrap()
    }

    fn message(name: &str) -> Option<()> {
        (name == "like").then_some(())
    }
}

impl Hydrate for Counter {
    fn save(likes: &Likes) -> Value {
        Value::Array(vec![Value::String(likes.label.clone()), Value::Number(likes.count.into())])
    }

    fn restore(data: &Value) -> Option<Likes> {
        let Value::Array(fields) = data else { return None };
        let [Value::String(label), Value::Number(count)] = fields.as_slice() else { return None };
        let whole = *count as u32;
        (f64::from(whole) == *count).then(|| Likes { label: label.clone(), count: whole })
    }
}

/// The page, with the counter in its place. Only the server calls it.
pub fn page(counter: Vec<Element>) -> Result<Element, BuildError> {
    markup!(main {
        { static_intro()? }
        { static_prices()? }
        { static_team()? }
        { counter }
        { static_news()? }
        { static_questions()? }
        { static_quotes()? }
        { static_places()? }
        { static_press()? }
        { static_terms()? }
        { static_contact()? }
    })
}

// Not inlined, so that the test can look for each by its name.
#[inline(never)]
pub fn static_intro() -> Result<Element, BuildError> {
    markup!(section { id: "intro", h1 { "Pears, delivered" } p { "Static text 7f3a: picked in the morning, at your door by noon." } })
}

#[inline(never)]
pub fn static_prices() -> Result<Element, BuildError> {
    let rows = [("Small box", 9, 12), ("Large box", 16, 30), ("Crate", 41, 90)];
    markup!(section { id: "prices",
        h2 { "Prices" }
        table {
            caption { "Static text 7f3a: with delivery" }
            for (name, price, pears) in rows { tr { th { scope: "row", { name } } td { { price } " euros" } td { { pears } " pears" } } }
        }
    })
}

#[inline(never)]
pub fn static_team() -> Result<Element, BuildError> {
    markup!(section { id: "team",
        h2 { "Who we are" }
        ul { for (name, work) in [("Ada", "grows"), ("Ben", "packs"), ("Cleo", "drives")] { li { strong { { name } } " " { work } } } }
        p { "Static text 7f3a: three people and a van." }
    })
}

#[inline(never)]
pub fn static_news() -> Result<Element, BuildError> {
    markup!(section { id: "news",
        h2 { "News" }
        article { time { datetime: "2026-09-01", "1 September" } p { "Static text 7f3a: the harvest has begun." } }
        article { time { datetime: "2026-10-04", "4 October" } p { "A second van." } }
    })
}

#[inline(never)]
pub fn static_questions() -> Result<Element, BuildError> {
    markup!(section { id: "questions",
        h2 { "Questions" }
        details { summary { "When do you deliver?" } p { "Static text 7f3a: every day but Sunday." } }
        details { summary { "Can I pay later?" } p { "Within two weeks." } }
    })
}

#[inline(never)]
pub fn static_quotes() -> Result<Element, BuildError> {
    markup!(section { id: "quotes", h2 { "What people say" } blockquote { p { "Static text 7f3a: the best I have had." } footer { cite { "A neighbor" } } } })
}

#[inline(never)]
pub fn static_places() -> Result<Element, BuildError> {
    markup!(section { id: "places",
        h2 { "Where we deliver" }
        ol { for (n, place) in ["the old town", "the harbor", "the hills"].iter().enumerate() { li { value: n + 1, { *place } } } }
        p { "Static text 7f3a: more places next year." }
    })
}

#[inline(never)]
pub fn static_press() -> Result<Element, BuildError> {
    markup!(section { id: "press", h2 { "Press" } p { "Static text 7f3a: pictures are " a { href: "/press", "here" } "." } })
}

#[inline(never)]
pub fn static_terms() -> Result<Element, BuildError> {
    markup!(section { id: "terms", h2 { "Terms" } dl { dt { "Returns" } dd { "Static text 7f3a: we take back any pear." } dt { "Privacy" } dd { "We keep your address and nothing else." } } })
}

#[inline(never)]
pub fn static_contact() -> Result<Element, BuildError> {
    markup!(section { id: "contact", h2 { "Write to us" } address { "Static text 7f3a: " a { href: "mailto:pears@example.test", "pears@example.test" } } })
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let label = std::env::args().nth(1).unwrap_or("Likes".into());
    let first = Likes { label, count: 41 };
    // The script goes where the island goes: a page without one loads none.
    let island = markup!(div { class: "likes", island: hydration::island::<Counter>("islands.wasm", "counter", &first) });
    let page = page(vec![ui::head::module("/page.js"), island.unwrap()]).unwrap();
    print!("{}", ui::head::render_document("en", &page));
}

#[cfg(all(target_arch = "wasm32", not(whole_page)))]
#[unsafe(no_mangle)]
pub extern "C" fn island_counter() -> usize {
    hydration::resume::<Counter>()
}

/// The same page as one app, to compare with.
#[cfg(whole_page)]
mod whole {
    use super::*;

    struct Page;

    impl App for Page {
        type State = Likes;
        type Msg = ();

        fn update(likes: &mut Likes, message: (), send: &mut Outbox<()>) {
            Counter::update(likes, message, send);
        }

        fn view(likes: &Likes) -> Element {
            page(vec![markup!(div { class: "likes", { Counter::view(likes) } }).unwrap()]).unwrap()
        }

        fn message(name: &str) -> Option<()> {
            Counter::message(name)
        }
    }

    impl Hydrate for Page {
        fn save(likes: &Likes) -> Value {
            Counter::save(likes)
        }

        fn restore(data: &Value) -> Option<Likes> {
            Counter::restore(data)
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn ui_hydrate() -> usize {
        hydration::resume::<Page>()
    }
}
