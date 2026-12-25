//! Transfer the public part of server state with the server-rendered view.

use crate::lazy::is_source;
use crate::start;
use json::{Value, decode, encode};
use std::cell::RefCell;
use ui::element::{BuildError, Element, Node};
use ui::island::Island;
use ui::render::render_to_string;
use ui_state::runtime::App;

/// Only include data the browser may see. Validate the snapshot before use.
pub trait Hydrate: App {
    fn save(state: &Self::State) -> Value;
    fn restore(data: &Value) -> Option<Self::State>;
}

/// Render the app and its snapshot into a single host. The normal HTML
/// writer escapes the JSON as an attribute, including its quotation marks.
pub fn render<A: Hydrate>(state: &A::State) -> String {
    render_to_string(&host::<A>(state))
}

// The streaming renderer puts this same host inside an inert template.
pub(super) fn host<A: Hydrate>(state: &A::State) -> Element {
    let host = Node::new("div")
        .unwrap()
        .attr("data-ui-state", &encode(&A::save(state)))
        .unwrap()
        .child(A::view(state))
        .unwrap();
    Element::node(host)
}

/// `A` as an island of a static page, for `island:` in `markup!`. `source` is
/// the Wasm file with its code, named from where `islands.js` is, under the
/// rule of `lazy::chunk`. That file exports `island_NAME`, which calls
/// `resume::<A>()`.
pub fn island<A: Hydrate>(source: &str, name: &str, state: &A::State) -> Result<Island, BuildError> {
    if !is_source(source) {
        return Err(BuildError::Island(format!(
            "{source:?} is no file for an island: use a relative path that ends in `.wasm`, with no `..`"
        )));
    }
    Island::new(name, source, &encode(&A::save(state)), A::view(state))
}

thread_local! {
    pub(super) static SEED: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

// Like ui_bytes, but available before there is a running app.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn ui_seed(len: usize) -> *mut u8 {
    SEED.with_borrow_mut(|bytes| {
        bytes.resize(len, 0);
        bytes.as_mut_ptr()
    })
}

/// Call from the app's exported ui_hydrate. Consume the snapshot once.
/// A malformed or incompatible snapshot must not silently start a new app.
pub fn resume<A: Hydrate + 'static>() -> usize {
    let bytes = SEED.take();
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return 0;
    };
    let Ok(data) = decode(text) else { return 0 };
    let Some(state) = A::restore(&data) else {
        return 0;
    };
    start::<A>(state)
}
