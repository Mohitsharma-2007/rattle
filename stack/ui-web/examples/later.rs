// A handler that waits. "Load" shows "loading" at once, then a future asks the
// page's laterUrl() for a URL, fetches it, and shows the response. "Count"
// works during the wait. The browser test (stack/ui-web/tests.js) decides when
// laterUrl() answers.

use ui::element::{Element, Node};
use ui_state::runtime::{App, Outbox};
use ui_web::js::{self, CallError};

struct Later;

enum Msg {
    Load,
    Count,
    Loaded(Result<String, CallError>),
}

#[derive(Default)]
struct State {
    status: String,
    count: u32,
}

async fn load() -> Result<String, CallError> {
    let url = js::call_async("laterUrl", &[]).await?;
    let response = js::fetch_async(url.as_str().unwrap_or(""), "GET", None).await?;
    Ok(format!("{} {}", response.status, response.body))
}

impl App for Later {
    type State = State;
    type Msg = Msg;

    fn update(state: &mut State, msg: Msg, send: &mut Outbox<Msg>) {
        match msg {
            Msg::Load => {
                state.status = "loading".to_owned();
                send.spawn(async { Msg::Loaded(load().await) });
            }
            Msg::Count => state.count += 1,
            Msg::Loaded(Ok(text)) => state.status = text,
            Msg::Loaded(Err(error)) => state.status = format!("{error:?}"),
        }
    }

    fn view(state: &State) -> Element {
        let button = |label: &str, handler: &str| {
            let node = Node::new("button").unwrap().attr("data-on-click", handler).unwrap();
            Element::node(node.child(Element::text(label)).unwrap())
        };
        let status = Node::new("output").unwrap().child(Element::text(&state.status)).unwrap();
        let root = Node::new("div").unwrap().child(button("Load", "load")).unwrap();
        let root = root.child(button(&format!("Count {}", state.count), "count")).unwrap();
        Element::node(root.child(Element::node(status)).unwrap())
    }

    fn message(name: &str) -> Option<Msg> {
        match name {
            "load" => Some(Msg::Load),
            "count" => Some(Msg::Count),
            _ => None,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_start() -> usize {
    ui_web::start::<Later>(State::default())
}
