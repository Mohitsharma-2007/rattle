use super::role_attr;
use crate::resizable_panels::ResizablePanels;
use crate::roving::Orientation;
use crate::scroll_area::ScrollArea;
use crate::slider::Slider;
use crate::tabs::Tabs;
use crate::tree_view::{Branch, TreeView};
use crate::Key;
use ui::a11y::Role;
use ui::element::Element;
use ui::i18n::TextDirection::{LeftToRight, RightToLeft};
use ui::render::render_to_string;

#[test]
fn only_the_side_arrows_change_places() {
    let keys = [Key::Left, Key::Right, Key::Up, Key::Down, Key::Home, Key::End, Key::PageUp, Key::Tab, Key::Char('a')];
    assert_eq!(keys.map(|key| key.in_direction(LeftToRight)), keys);
    let mut turned = keys;
    turned.swap(0, 1);
    assert_eq!(keys.map(|key| key.in_direction(RightToLeft)), turned);
}

#[test]
fn the_left_arrow_goes_on_in_every_component_of_a_page_from_right_to_left() {
    let on = Key::Left.in_direction(RightToLeft);

    let mut tabs = Tabs::new("t", &[("One", false), ("Two", false), ("Three", false)]);
    tabs.key(on);
    assert_eq!(tabs.selected(), 1, "the next tab is on the left");

    let mut slider = Slider::new(0, 10, 1, 5);
    slider.key(on);
    assert_eq!(slider.value(), 6, "the larger values are on the left");

    let mut panels = ResizablePanels::new("p", Orientation::Horizontal, &[("List", 100, 20), ("Text", 100, 20)]);
    let before = panels.sizes()[0];
    assert!(panels.key(0, on));
    assert!(panels.sizes()[0] > before, "the first panel is on the right and grows to the left");

    let mut tree = TreeView::new(&[Branch::new("src", vec![Branch::new("lib", vec![])])]);
    tree.key(on);
    assert!(tree.is_open(0), "what is inside is further to the left");

    let mut area = ScrollArea::new("a", Orientation::Horizontal);
    area.resize(1000, 100);
    assert!(area.key(on), "the rest of the content is on the left");
}

#[test]
fn a_horizontal_thumb_starts_where_lines_start() {
    let mut area = ScrollArea::new("a", Orientation::Horizontal);
    area.resize(1000, 100);
    area.scroll(500);
    let view = area.view("Wide", vec![Element::text("wide")]).unwrap();
    assert_eq!(role_attr(&view, Role::Region, "aria-label").as_deref(), Some("Wide"));
    let html = render_to_string(&view);
    assert!(html.contains(&format!("position:absolute;inset-inline-start:{}px", area.thumb().0)), "{html}");
}
