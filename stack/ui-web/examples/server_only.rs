// One app, compiled twice. The server works a price out by a rule that no
// client may have, and the page carries only the price: the browser's Wasm
// holds neither the rule nor its strings (stack/ui-web/test.py looks).
use json::Value;
use ui::element::{Element, Node};
use ui_state::runtime::{App, Outbox};
use ui_web::hydration::{self, Hydrate};

ui::server_only! {
    /// What a pear costs, in cents.
    fn price() -> u32 {
        let rule = "server-only-rule-4c19e7: 140 and 3 for each letter of the day";
        140 + 3 * rule.len() as u32
    }

    fn main() {
        print!("{}", hydration::render::<Shop>(&first()));
    }
}

struct Shop;

struct State {
    /// `None` when the page did not come from the server.
    price: Option<u32>,
    count: u32,
}

fn first() -> State {
    State { price: ui::on_server!(price()), count: 0 }
}

impl App for Shop {
    type State = State;
    type Msg = ();

    fn update(state: &mut State, _: (), _: &mut Outbox<()>) {
        state.count = state.count.saturating_add(1);
    }

    fn view(state: &State) -> Element {
        let price = state.price.map_or("ask us".to_owned(), |cents| format!("{cents} cents"));
        let price = Node::new("output").unwrap().child(Element::text(&price)).unwrap();
        let button = Node::new("button").unwrap().attr("data-on-click", "add").unwrap();
        let button = button.child(Element::text(&state.count.to_string())).unwrap();
        let page = Node::new("section").unwrap().child(Element::node(price)).unwrap();
        Element::node(page.child(Element::node(button)).unwrap())
    }

    fn message(name: &str) -> Option<()> {
        (name == "add").then_some(())
    }
}

impl Hydrate for Shop {
    fn save(state: &State) -> Value {
        state.price.map_or(Value::Null, |cents| Value::Number(cents.into()))
    }

    fn restore(data: &Value) -> Option<State> {
        let price = match data {
            Value::Null => None,
            Value::Number(cents) => Some(*cents as u32),
            _ => return None,
        };
        Some(State { price, count: 0 })
    }
}

#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn ui_start() -> usize {
    ui_web::start::<Shop>(first())
}

#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn ui_hydrate() -> usize {
    hydration::resume::<Shop>()
}
