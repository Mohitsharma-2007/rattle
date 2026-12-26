use crate::components::{Scope, State, Tree};
use crate::devtools::{
    self, DeviceLog, Level, Memory, Problem, Record, Sink, TAG_LIMIT, Terminal, escape, inspector, log, overlay,
};
use crate::signals::Signals;
use std::cell::{Cell, RefCell};
use std::io::Write;
use std::rc::Rc;
use ui::element::{Element, Node};
use ui::render::render_to_string;

/// Bytes a sink writes, kept where the test can read them.
#[derive(Clone, Default)]
struct Bytes(Rc<RefCell<Vec<u8>>>);

impl Write for Bytes {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Bytes {
    fn text(&self) -> String {
        String::from_utf8(self.0.borrow().clone()).unwrap()
    }
}

fn fresh() {
    devtools::detach_all();
    devtools::set_minimum(Level::Debug);
}

fn tag(name: &str, children: Vec<Element>) -> Element {
    Element::node(Node::new(name).unwrap().with_children(children).unwrap())
}

fn cart(items: &u32, cx: &mut Scope) -> Element {
    let opened = cx.state(|| 1u32);
    log(Level::Info, "cart", || format!("{items} items, opened {} times", cx.get(opened)));
    if *items > 9 {
        log(Level::Warn, "cart", || "more than nine items".to_owned());
    }
    tag("p", vec![Element::text(&format!("{items} items"))])
}

fn page(items: &u32, cx: &mut Scope) -> Element {
    let body = cx.child(None, cart, *items);
    tag("main", vec![body])
}

#[test]
fn a_component_logs_once_to_every_sink_in_order() {
    fresh();
    let memory = Memory::new();
    let terminal = Bytes::default();
    let device = Bytes::default();
    devtools::attach(memory.clone());
    devtools::attach(Terminal(terminal.clone()));
    devtools::attach(DeviceLog(device.clone()));

    let mut tree = Tree::new();
    tree.render(page, 12);
    assert_eq!(
        memory.records(),
        [
            Record { level: Level::Info, source: "cart".into(), message: "12 items, opened 1 times".into() },
            Record { level: Level::Warn, source: "cart".into(), message: "more than nine items".into() },
        ]
    );
    assert_eq!(terminal.text(), "info  cart: 12 items, opened 1 times\nwarn  cart: more than nine items\n");
    assert_eq!(device.text(), "I/cart: 12 items, opened 1 times\nW/cart: more than nine items\n");

    // Equal props: the component does not rerun, so it says nothing.
    tree.render(page, 12);
    assert_eq!(memory.records().len(), 2);

    devtools::detach_all();
    tree.render(page, 3);
    assert_eq!(memory.records().len(), 2, "a detached sink hears nothing");
}

#[test]
fn below_the_minimum_nothing_is_written_or_built() {
    fresh();
    let memory = Memory::new();
    devtools::attach(memory.clone());
    devtools::set_minimum(Level::Warn);
    let built = Cell::new(0);
    for level in [Level::Trace, Level::Debug, Level::Info, Level::Warn, Level::Error] {
        log(level, "x", || {
            built.set(built.get() + 1);
            level.name().to_owned()
        });
    }
    assert_eq!(built.get(), 2, "only warn and error built their message");
    let levels: Vec<Level> = memory.records().iter().map(|r| r.level).collect();
    assert_eq!(levels, [Level::Warn, Level::Error]);

    devtools::detach_all();
    log(Level::Error, "x", || panic!("no sink, so no message"));
}

struct Echo(Memory);

impl Sink for Echo {
    fn write(&mut self, record: &Record) {
        // A sink that logs would loop forever; its log is dropped.
        log(Level::Error, "echo", || format!("saw {}", record.message));
        self.0.write(record);
    }
}

#[test]
fn a_log_from_inside_a_sink_is_dropped_not_recursed() {
    fresh();
    let memory = Memory::new();
    devtools::attach(Echo(memory.clone()));
    log(Level::Info, "app", || "hello".to_owned());
    log(Level::Info, "app", || "again".to_owned());
    let messages: Vec<String> = memory.records().into_iter().map(|r| r.message).collect();
    assert_eq!(messages, ["hello", "again"]);
}

#[test]
fn no_message_can_end_a_line_or_drive_a_terminal() {
    fresh();
    let terminal = Bytes::default();
    let device = Bytes::default();
    devtools::attach(Terminal(terminal.clone()));
    devtools::attach(DeviceLog(device.clone()));
    let hostile = "a\nerror fake: b\r\u{1b}[2J\u{9b}31m\u{7f}\u{2028}\u{202e}\\n";
    log(Level::Info, "src\nW/x", || hostile.to_owned());
    for text in [terminal.text(), device.text()] {
        assert_eq!(text.matches('\n').count(), 1, "one line: {text:?}");
        assert!(text.ends_with('\n'));
        assert!(!text.chars().any(|c| c != '\n' && (c.is_control() || c == '\u{2028}' || c == '\u{202e}')), "{text:?}");
    }
    assert_eq!(
        terminal.text(),
        "info  src\\u{a}W/x: a\\u{a}error fake: b\\u{d}\\u{1b}[2J\\u{9b}31m\\u{7f}\\u{2028}\\u{202e}\\\\n\n"
    );
    // A real backslash-u stays apart from an escape.
    assert_ne!(escape("\\u{a}"), escape("\n"));
}

#[test]
fn a_device_line_keeps_the_priority_and_a_short_tag() {
    fresh();
    let device = Bytes::default();
    devtools::attach(DeviceLog(device.clone()));
    devtools::set_minimum(Level::Trace);
    let long = "a-component-with-a-very-long-name";
    let wide = "ééééééééééééé"; // 26 bytes: the cut falls inside a character.
    log(Level::Trace, long, || "t".to_owned());
    log(Level::Debug, wide, || "d".to_owned());
    log(Level::Error, "e", || "x".to_owned());
    let lines: Vec<String> = device.text().lines().map(str::to_owned).collect();
    assert_eq!(lines[0], format!("V/{}: t", &long[..TAG_LIMIT]));
    assert_eq!(lines[1], format!("D/{}: d", "é".repeat(11)));
    assert_eq!(lines[2], "E/e: x");
    let priorities: Vec<u8> =
        [Level::Trace, Level::Debug, Level::Info, Level::Warn, Level::Error].map(Level::priority).to_vec();
    assert_eq!(priorities, [2, 3, 4, 5, 6]);
}

#[test]
fn the_overlay_names_each_problem_or_is_absent() {
    assert_eq!(overlay(&[]), None);
    let problems = [
        Problem { file: "src/app.rs".into(), line: 4, column: 9, message: "expected `;`".into() },
        Problem { file: "src/cart.rs".into(), line: 12, column: 1, message: "<b>unknown</b> name".into() },
    ];
    let html = render_to_string(&overlay(&problems).unwrap());
    assert_eq!(
        html,
        "<div role=\"alertdialog\" aria-label=\"Build failed\" data-rattle-overlay=\"\"><h2>Build failed: 2 problems</h2>\
         <ol><li><code>src/app.rs:4:9</code><pre>expected `;`</pre></li>\
         <li><code>src/cart.rs:12:1</code><pre>&lt;b&gt;unknown&lt;/b&gt; name</pre></li></ol></div>"
    );
    let one = render_to_string(&overlay(&problems[..1]).unwrap());
    assert!(one.contains("Build failed: 1 problem<"), "{one}");
}

fn leaf(_: &(), cx: &mut Scope) -> Element {
    cx.state(|| 0u8);
    cx.state(|| 0u8);
    tag("i", vec![])
}

fn middle(_: &(), cx: &mut Scope) -> Element {
    let a = cx.child(Some("x"), leaf, ());
    let b = cx.child(Some("y"), leaf, ());
    tag("span", vec![a, b])
}

thread_local! {
    static TOP: Cell<Option<State<u8>>> = const { Cell::new(None) };
}

fn top(_: &(), cx: &mut Scope) -> Element {
    TOP.set(Some(cx.state(|| 0u8)));
    let a = cx.child(None, middle, ());
    let b = cx.child(None, leaf, ());
    tag("div", vec![a, b])
}

#[test]
fn the_inspector_shows_the_live_tree_and_the_signals() {
    let mut tree = Tree::new();
    tree.render(top, ());
    let outline = tree.outline();
    let rows: Vec<(&str, usize, usize, bool)> =
        outline.iter().map(|o| (o.path.as_str(), o.depth, o.hooks, o.dirty)).collect();
    assert_eq!(
        rows,
        [
            ("/top", 0, 1, false),
            ("/top/middle[0]", 1, 0, false),
            ("/top/middle[0]/leaf:x", 2, 2, false),
            ("/top/middle[0]/leaf:y", 2, 2, false),
            ("/top/leaf[1]", 1, 2, false),
        ]
    );

    let mut signals = Signals::new();
    let a = signals.create(1);
    let gone = signals.create(2);
    let b = signals.create(3);
    signals.read(a, 7);
    signals.read(a, 8);
    signals.read(b, 7);
    signals.drop_signal(gone).unwrap();
    let census = signals.census();
    assert_eq!(census, [(a, 2), (b, 1)]);

    let html = render_to_string(&inspector(&outline, &census));
    assert_eq!(
        html,
        "<section aria-label=\"Inspector\" data-rattle-inspector=\"\"><h2>Components</h2>\
         <ul><li>/top (1 state)<ul><li>/top/middle[0] (0 states)<ul><li>/top/middle[0]/leaf:x (2 states)</li>\
         <li>/top/middle[0]/leaf:y (2 states)</li></ul></li><li>/top/leaf[1] (2 states)</li></ul></li></ul>\
         <h2>Signals</h2><ul><li>signal 0: 2 readers</li><li>signal 1: 1 reader</li></ul></section>"
    );

    // A write wakes the readers, so the census drops them; a changed
    // instance shows that it reruns.
    signals.set(a, 5).unwrap();
    assert_eq!(signals.census(), [(a, 0), (b, 1)]);
    assert!(tree.set(TOP.get().unwrap(), 1));
    let dirty: Vec<bool> = tree.outline().iter().map(|o| o.dirty).collect();
    assert_eq!(dirty, [true, false, false, false, false]);
    let html = render_to_string(&inspector(&tree.outline(), &[]));
    assert!(html.contains("<li>/top (1 state, reruns)<ul>"), "{html}");
    tree.render(top, ());
    assert!(tree.outline().iter().all(|o| !o.dirty));
}
