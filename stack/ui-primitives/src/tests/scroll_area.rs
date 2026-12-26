use super::{attr, text, with_role};
use crate::roving::Orientation;
use crate::scroll_area::ScrollArea;
use crate::Key;
use ui::a11y::{focus_order, Role};

/// 1,000 pixels of text of which 200 show.
fn terms() -> ScrollArea {
    let mut area = ScrollArea::new("terms", Orientation::Vertical);
    area.resize(1_000, 200);
    area
}

#[test]
fn the_thumb_shows_where_and_how_much() {
    let mut area = terms();
    assert_eq!(area.thumb(), (0, 40));
    assert!(area.scroll(400));
    assert_eq!(area.thumb(), (80, 40), "halfway");
    assert!(area.scroll(5_000));
    assert_eq!((area.position(), area.thumb()), (800, (160, 40)));
    assert!(!area.scroll(800), "already there");
    area.resize(2_000_000, 200);
    area.scroll(u64::MAX);
    assert_eq!(area.thumb(), (176, 24), "never too small to take");
    area.resize(300, 200);
    assert_eq!(area.position(), 100, "the content got shorter");
    area.resize(300, 10);
    assert_eq!(area.thumb().1, 10, "never longer than the bar");
}

#[test]
fn the_thumb_is_dragged_by_where_it_was_taken() {
    let mut area = terms();
    assert!(!area.drag(90), "not held");
    assert!(!area.press(30));
    assert!(area.is_held());
    assert!(!area.drag(30), "taking it moves nothing");
    assert!(area.drag(110));
    assert_eq!(area.position(), 400);
    assert!(area.drag(900), "beyond the end of the bar");
    assert_eq!(area.position(), 800);
    assert!(area.drag(-50));
    assert_eq!(area.position(), 0);
    area.release();
    assert!(!area.drag(110));
    area.resize(300, 10);
    area.press(5);
    assert!(!area.drag(9), "a bar too short to move on");
}

#[test]
fn a_press_beside_the_thumb_moves_a_page_towards_it() {
    let mut area = terms();
    assert!(area.press(40), "just after the thumb");
    assert_eq!((area.position(), area.is_held()), (160, false));
    assert!(area.press(199));
    assert_eq!(area.position(), 320);
    assert!(area.press(0));
    assert_eq!(area.position(), 160);
}

#[test]
fn keys_scroll_it() {
    let mut area = terms();
    let mut after = |key| (area.key(key), area.position());
    assert_eq!(after(Key::Up), (false, 0), "left to the page");
    assert_eq!(after(Key::Down), (true, 40));
    assert_eq!(after(Key::Space), (true, 200));
    assert_eq!(after(Key::PageDown), (true, 360));
    assert_eq!(after(Key::PageUp), (true, 200));
    assert_eq!(after(Key::Up), (true, 160));
    assert_eq!(after(Key::End), (true, 800));
    assert_eq!(after(Key::Right), (false, 800), "across");
    assert_eq!(after(Key::Home), (true, 0));
    let mut row = ScrollArea::new("row", Orientation::Horizontal);
    row.resize(500, 50);
    assert!(row.key(Key::Right) && row.key(Key::Left) && !row.key(Key::Down));
    row.key(Key::PageDown);
    assert_eq!(row.position(), 40, "a page is at least a line");
}

#[test]
fn it_is_one_tab_stop_with_a_bar_or_none_without() {
    let mut area = terms();
    area.scroll(200);
    area.press(45);
    let shown = area.view("Terms", vec![text("...")]).unwrap();
    let region = with_role(&shown, Role::Region).remove(0);
    assert_eq!((region.name.as_str(), focus_order(&shown)), ("Terms", vec![region.path.clone()]));
    let bar = with_role(&shown, Role::Other("scrollbar".to_string())).remove(0).path;
    let said = |name: &str| attr(&shown, &bar, name).unwrap();
    assert_eq!([said("aria-valuenow"), said("aria-controls"), said("data-state")], ["25", "terms", "held"]);
    let thumb = [bar.clone(), vec![0]].concat();
    assert_eq!(attr(&shown, &thumb, "style").as_deref(), Some("position:absolute;top:40px;height:40px"));
    area.resize(200, 200);
    let shown = area.view("Terms", vec![text("...")]).unwrap();
    assert!(focus_order(&shown).is_empty() && with_role(&shown, Role::Other("scrollbar".to_string())).is_empty());
}

#[test]
fn a_finger_scrolls_it_and_not_the_page() {
    let mut area = ScrollArea::new("text", Orientation::Vertical);
    let styles = |area: &ScrollArea| {
        let view = area.view("Terms", vec![]).unwrap();
        let bar = with_role(&view, Role::Other("scrollbar".into())).first().map(|bar| attr(&view, &bar.path, "style").unwrap());
        (attr(&view, &vec![0], "style"), bar)
    };
    assert_eq!(styles(&area), (None, None), "it does not scroll");
    area.resize(1000, 200);
    let (viewport, bar) = styles(&area);
    assert_eq!(viewport.as_deref(), Some("overscroll-behavior:contain"));
    assert_eq!(bar.as_deref(), Some("position:relative;touch-action:none"), "a finger drags the thumb");
}
