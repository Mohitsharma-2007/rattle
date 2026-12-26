use super::{attr, with_role};
use crate::color_picker::{Channel, Color, ColorPicker, Words};
use crate::Key;
use ui::a11y::{focus_order, Role};

fn color(text: &str) -> Color {
    Color::parse(text).unwrap()
}

#[test]
fn a_colour_can_be_typed() {
    let mut picker = ColorPicker::new("ink", color("#336699"));
    picker.type_text("#f8");
    assert_eq!((picker.text(), picker.color()), ("#f8", color("336699")), "half typed, the last one stays");
    picker.type_text("#f80");
    assert_eq!((picker.text(), picker.color()), ("#f80", Color { red: 255, green: 136, blue: 0 }));
    picker.leave();
    assert_eq!(picker.text(), "#ff8800", "written in full");
    picker.type_text("blue-ish");
    picker.leave();
    assert_eq!(picker.text(), "#ff8800", "no colour, so the last one again");
    assert_eq!(color(" 1A2b3C "), Color { red: 0x1a, green: 0x2b, blue: 0x3c });
    for bad in ["", "#", "#12345", "#1234567", "##123", "#12é", "+12345"] {
        assert_eq!(Color::parse(bad), None, "{bad:?}");
    }
}

#[test]
fn sliders_mix_the_colour_and_the_text() {
    let mut picker = ColorPicker::new("ink", color("#ff0000"));
    assert!(picker.key(Channel::Hue, Key::PageUp));
    assert_eq!((picker.color(), picker.text()), (Color::from_hsl(10, 100, 50), "#ff2b00"));
    picker.drag(Channel::Hue, 240);
    picker.drag(Channel::Lightness, 75);
    assert_eq!(picker.text(), "#8080ff");
    assert!(picker.key(Channel::Saturation, Key::Home));
    assert_eq!(picker.text(), "#bfbfbf");
    assert!(!picker.key(Channel::Saturation, Key::Left), "at the end already");
}

#[test]
fn a_typed_colour_is_kept_exactly_until_a_slider_moves() {
    let typed = color("#336698");
    let mut picker = ColorPicker::new("ink", typed);
    picker.key(Channel::Lightness, Key::Tab);
    picker.drag(Channel::Hue, 210);
    assert_eq!(picker.color(), typed, "210 degrees is what the slider shows already");
    assert_ne!(Color::from_hsl(210, 50, 40), typed, "the sliders alone could not say it");
}

#[test]
fn grey_black_and_white_keep_the_last_hue() {
    let mut picker = ColorPicker::new("ink", color("#8080ff"));
    picker.key(Channel::Lightness, Key::End);
    assert_eq!(picker.text(), "#ffffff");
    picker.type_text("#000000");
    picker.drag(Channel::Lightness, 75);
    assert_eq!(picker.text(), "#8080ff", "hue and saturation are back");
    picker.type_text("#808080");
    picker.drag(Channel::Saturation, 100);
    assert_eq!(picker.color(), Color::from_hsl(240, 100, 50), "a grey has no saturation, but the hue is kept");
}

#[test]
fn hue_saturation_and_lightness_go_both_ways() {
    for (hex, hsl) in [
        ("#ff0000", (Some(0), Some(100), 50)),
        ("#ffff00", (Some(60), Some(100), 50)),
        ("#00ff00", (Some(120), Some(100), 50)),
        ("#00ffff", (Some(180), Some(100), 50)),
        ("#0000ff", (Some(240), Some(100), 50)),
        ("#ff00ff", (Some(300), Some(100), 50)),
        ("#336699", (Some(210), Some(50), 40)),
        ("#ff0001", (Some(0), Some(100), 50)),
        ("#808080", (None, Some(0), 50)),
        ("#000000", (None, None, 0)),
        ("#ffffff", (None, None, 100)),
    ] {
        assert_eq!(color(hex).hsl(), hsl, "{hex}");
    }
    // Every colour the sliders can mix strongly enough to have a hue reads
    // back as the same three numbers, within the rounding of a byte.
    for hue in 0..360 {
        for (saturation, lightness) in [(100, 50), (100, 25), (60, 70)] {
            let (h, s, l) = Color::from_hsl(hue, saturation, lightness).hsl();
            let turned = (h.unwrap() - hue).rem_euclid(360);
            assert!(turned <= 1 || turned == 359, "{hue} {saturation} {lightness}: {h:?}");
            assert!((s.unwrap() - saturation).abs() <= 1 && (l - lightness).abs() <= 1, "{hue}: {s:?} {l}");
        }
    }
}

#[test]
fn the_tree_is_a_named_group_of_sliders_and_a_text_box() {
    let words = Words { hue: "Hue", saturation: "Saturation", lightness: "Lightness", code: "Colour code" };
    let shown = ColorPicker::new("ink", color("#336699")).view("Ink", &words).unwrap();
    assert_eq!(with_role(&shown, Role::Group)[0].name, "Ink");
    assert_eq!(with_role(&shown, Role::Image)[0].name, "#336699");
    let sliders: Vec<_> = with_role(&shown, Role::Slider)
        .into_iter()
        .map(|slider| (slider.name, attr(&shown, &slider.path, "aria-valuetext").unwrap()))
        .collect();
    let expected = [("Hue", "210°"), ("Saturation", "50%"), ("Lightness", "40%")];
    assert_eq!(sliders, expected.map(|(name, value)| (name.to_string(), value.to_string())));
    assert_eq!(with_role(&shown, Role::TextBox)[0].name, "Colour code");
    assert_eq!(focus_order(&shown).len(), 4);
}
