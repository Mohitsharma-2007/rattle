use super::{attr, text, with_role};
use crate::resizable_panels::ResizablePanels;
use crate::roving::Orientation;
use crate::Key;
use ui::a11y::{focus_order, Role};

/// Files, text and preview: 1,000 pixels, of which 100, 300 and 100 stay.
fn editor() -> ResizablePanels {
    let panels = [("Files", 200, 100), ("Text", 500, 300), ("Preview", 300, 100)];
    ResizablePanels::new("editor", Orientation::Horizontal, &panels)
}

#[test]
fn a_divider_is_dragged_as_far_as_the_smallest_sizes() {
    let mut panels = editor();
    assert!(panels.drag(0, 250));
    assert_eq!(panels.sizes(), [250, 450, 300]);
    assert!(panels.drag(0, -40), "out of the window");
    assert_eq!(panels.sizes(), [100, 600, 300]);
    assert!(panels.drag(0, 5_000));
    assert_eq!(panels.sizes(), [400, 300, 300], "the third panel is not pushed");
    assert!(!panels.drag(0, 401), "no further");
    assert!(panels.drag(1, 850), "measured from the start of the first panel");
    assert_eq!(panels.sizes(), [400, 450, 150]);
    assert!(!panels.drag(2, 10), "nothing after the last panel");
}

#[test]
fn arrows_page_keys_and_the_ends_move_a_divider() {
    let mut panels = editor();
    assert!(panels.key(0, Key::Right));
    assert_eq!(panels.sizes(), [220, 480, 300]);
    panels.key(0, Key::Left);
    panels.key(0, Key::PageDown);
    assert_eq!(panels.sizes(), [300, 400, 300]);
    panels.key(0, Key::PageUp);
    assert_eq!(panels.sizes(), [200, 500, 300]);
    assert!(!panels.key(0, Key::Down), "across the row");
    assert!(panels.key(1, Key::End));
    assert_eq!(panels.sizes(), [200, 700, 100]);
    assert!(!panels.key(1, Key::Right));
    assert!(panels.key(1, Key::Home));
    assert_eq!(panels.sizes(), [200, 300, 500]);
    assert!(!panels.key(2, Key::Home) && !panels.key(9, Key::Home));
    let mut column = ResizablePanels::new("column", Orientation::Vertical, &[("Top", 5, 0), ("Bottom", 5, 0)]);
    assert!(column.key(0, Key::Down) && !column.key(0, Key::Right));
    assert_eq!(column.sizes(), [6, 4], "at least a pixel");
}

#[test]
fn another_window_size_shares_the_room_and_forgets_nothing() {
    let mut panels = editor();
    panels.resize(1_500);
    assert_eq!(panels.sizes(), [300, 700, 500]);
    panels.resize(501);
    assert_eq!(panels.sizes().iter().sum::<u32>(), 501, "no pixel is lost to rounding");
    panels.resize(200);
    assert_eq!(panels.sizes(), [100, 300, 100], "never smaller");
    assert!(!panels.key(0, Key::Right), "no room to move in");
    panels.resize(1_000);
    assert_eq!(panels.sizes(), [200, 500, 300], "as it was");
    let mut tight = ResizablePanels::new("tight", Orientation::Horizontal, &[("A", 0, 10), ("B", 10, 10)]);
    tight.resize(40);
    assert_eq!(tight.sizes(), [20, 20], "shared alike when there was none to share");
    assert!(ResizablePanels::new("none", Orientation::Horizontal, &[]).sizes().is_empty());
}

#[test]
fn a_divider_says_what_it_moves_and_how_far() {
    let shown = editor().view(vec![text("a"), text("b"), text("c")]).unwrap();
    let dividers = with_role(&shown, Role::Other("separator".to_string()));
    let names: Vec<_> = dividers.iter().map(|divider| divider.name.as_str()).collect();
    assert_eq!(names, ["Files", "Text"]);
    let said = |at: usize| {
        ["aria-valuemin", "aria-valuenow", "aria-valuemax", "aria-orientation", "aria-controls"]
            .map(|name| attr(&shown, &dividers[at].path, name).unwrap())
    };
    assert_eq!(said(0), ["10", "20", "40", "vertical", "editor-0"]);
    assert_eq!(said(1), ["30", "50", "70", "vertical", "editor-1"]);
    assert_eq!(focus_order(&shown), [dividers[0].path.clone(), dividers[1].path.clone()]);
    assert_eq!(attr(&shown, &vec![2], "style").as_deref(), Some("flex:0 0 500px"));
}
