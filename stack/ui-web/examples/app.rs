// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0
//! The default routed UI app for the Android WebView host: a counter at / with
//! routes to /post/42 and /tags/rust so Android back walks the app's history.

use json::Value;
use ui::element::{Element, Node};
use ui_state::events::{Control, Event};
use ui_state::router::{href, Location, ParamError, Params, Route};
use ui_state::runtime::{App, Outbox};

#[derive(Debug, PartialEq, Eq)]
enum Page {
    Home,
    Post(u32),
    Tag(String),
}

impl Route for Page {
    fn from_segments(segments: &[&str]) -> Option<Self> {
        Some(match segments {
            [] => Self::Home,
            ["post", id] => Self::Post(id.parse().ok()?),
            ["tags", name] => Self::Tag((*name).into()),
            _ => return None,
        })
    }

    fn segments(&self) -> Vec<String> {
        match self {
            Self::Home => vec![],
            Self::Post(id) => vec!["post".into(), id.to_string()],
            Self::Tag(name) => vec!["tags".into(), name.clone()],
        }
    }

    fn view(&self) -> Element {
        Element::text(&format!("{self:?}"))
    }

    fn not_found(path: &str) -> Element {
        Element::text(&format!("Missing {path}"))
    }

    fn with_params(self, _: Params<'_>) -> Result<Self, ParamError> {
        Ok(self)
    }
}

struct State {
    count: u32,
    location: Location<Page>,
}

enum Msg {
    Add,
}

struct Routes;

fn link(path: &str, label: &str) -> Element {
    let anchor = Node::new("a")
        .unwrap()
        .attr("href", path)
        .unwrap()
        .child(Element::text(label))
        .unwrap();
    Element::node(anchor)
}

fn route_link(page: &Page, label: &str) -> Element {
    link(&href(page).unwrap(), label)
}

impl App for Routes {
    type State = State;
    type Msg = Msg;

    fn update(state: &mut State, msg: Msg, _: &mut Outbox<Msg>) {
        match msg {
            Msg::Add => state.count = state.count.saturating_add(1),
        }
    }

    fn view(state: &State) -> Element {
        let heading = Node::new("p")
            .unwrap()
            .attr("id", "route")
            .unwrap()
            .child(Element::text(&format!("Route {}", state.location.url())))
            .unwrap();
        let content = match &state.location {
            Location::Page(Page::Home) => {
                let count = Node::new("span")
                    .unwrap()
                    .child(Element::text(&state.count.to_string()))
                    .unwrap();
                let button = Node::new("button")
                    .unwrap()
                    .attr("data-on-click", "add")
                    .unwrap()
                    .child(Element::text("Count "))
                    .unwrap()
                    .child(Element::node(count))
                    .unwrap();
                Node::new("div")
                    .unwrap()
                    .child(Element::node(button))
                    .unwrap()
                    .child(route_link(&Page::Post(42), "Post 42"))
                    .unwrap()
                    .child(route_link(&Page::Tag("rust".into()), "Tag rust"))
                    .unwrap()
            }
            Location::Page(Page::Post(id)) => Node::new("div")
                .unwrap()
                .child(Element::text(&format!("Post {id}")))
                .unwrap()
                .child(route_link(&Page::Home, "Home"))
                .unwrap()
                .child(route_link(&Page::Tag("rust".into()), "Tag rust"))
                .unwrap(),
            Location::Page(Page::Tag(name)) => Node::new("div")
                .unwrap()
                .child(Element::text(&format!("Tag {name}")))
                .unwrap()
                .child(route_link(&Page::Home, "Home"))
                .unwrap()
                .child(route_link(&Page::Post(42), "Post 42"))
                .unwrap(),
            Location::NotFound(path) => Node::new("div")
                .unwrap()
                .child(Element::text(&format!("Missing {path}")))
                .unwrap()
                .child(route_link(&Page::Home, "Home"))
                .unwrap(),
        };
        let root = Node::new("div")
            .unwrap()
            .attr("data-on-route", "route")
            .unwrap()
            .child(Element::node(heading))
            .unwrap()
            .child(Element::node(content))
            .unwrap();
        Element::node(root)
    }

    fn message(name: &str) -> Option<Msg> {
        (name == "add").then_some(Msg::Add)
    }

    fn on_event(state: &mut State, name: &str, event: Event<'_>,
                _: &mut Control, send: &mut Outbox<Msg>) {
        if name == "route" {
            if let Event::Custom { detail, .. } = event {
                if let Ok(Value::String(path)) = json::decode(detail) {
                    state.location = Location::parse(&path);
                }
            }
        } else if let Some(msg) = Self::message(name) {
            Self::update(state, msg, send);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ui_start() -> usize {
    ui_web::start::<Routes>(State {
        count: 0,
        location: Location::parse("/"),
    })
}
