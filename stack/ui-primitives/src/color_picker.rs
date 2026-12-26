//! A colour picker: three sliders, for hue, saturation and lightness, and a
//! text box that takes the colour as `#rrggbb` or `#rgb`, so nothing needs
//! a pointer. A typed colour is kept exactly, though the sliders only show
//! the nearest whole degree and percent. Grey, black and white have no hue
//! of their own, so the sliders keep the last one instead of jumping to red.

use crate::part::Part;
use crate::slider::Slider;
use crate::Key;
use ui::element::{BuildError, Element};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl Color {
    /// Reads `#rrggbb` or `#rgb`, in any case, with or without the `#`.
    pub fn parse(text: &str) -> Option<Color> {
        let text = text.trim();
        let digits: Vec<u8> = text
            .strip_prefix('#')
            .unwrap_or(text)
            .chars()
            .map(|c| c.to_digit(16).and_then(|digit| u8::try_from(digit).ok()))
            .collect::<Option<_>>()?;
        match digits[..] {
            [r, g, b] => Some(Color { red: r * 17, green: g * 17, blue: b * 17 }),
            [r, s, g, h, b, c] => Some(Color { red: r * 16 + s, green: g * 16 + h, blue: b * 16 + c }),
            _ => None,
        }
    }

    /// The colour as `#rrggbb`.
    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.red, self.green, self.blue)
    }

    /// The colour of a hue in degrees (0 to 359) and a saturation and
    /// lightness in percent. Values outside are moved to the nearest limit.
    pub fn from_hsl(hue: i64, saturation: i64, lightness: i64) -> Color {
        let (hue, saturation, lightness) = (hue.clamp(0, 359), saturation.clamp(0, 100), lightness.clamp(0, 100));
        // Whole numbers throughout: 1 is 1_200_000 here, so nothing is lost
        // before the last rounding.
        let strongest = (100 - (2 * lightness - 100).abs()) * saturation * 120;
        let middle = strongest / 60 * (60 - (hue % 120 - 60).abs());
        let least = lightness * 12_000 - strongest / 2;
        let (red, green, blue) = match hue / 60 {
            0 => (strongest, middle, 0),
            1 => (middle, strongest, 0),
            2 => (0, strongest, middle),
            3 => (0, middle, strongest),
            4 => (middle, 0, strongest),
            _ => (strongest, 0, middle),
        };
        let byte = |part: i64| u8::try_from(rounded((part + least) * 255, 1_200_000)).unwrap_or(u8::MAX);
        Color { red: byte(red), green: byte(green), blue: byte(blue) }
    }

    /// The hue, saturation and lightness, to the nearest whole number.
    /// Greys have no hue, and black and white no saturation either.
    pub fn hsl(self) -> (Option<i64>, Option<i64>, i64) {
        let (red, green, blue) = (i64::from(self.red), i64::from(self.green), i64::from(self.blue));
        let (most, least) = (red.max(green).max(blue), red.min(green).min(blue));
        let (sum, spread) = (most + least, most - least);
        let lightness = rounded(sum * 100, 510);
        if sum == 0 || sum == 510 {
            return (None, None, lightness);
        }
        if spread == 0 {
            return (None, Some(0), lightness);
        }
        let (base, part) = if most == red {
            (0, green - blue)
        } else if most == green {
            (120, blue - red)
        } else {
            (240, red - green)
        };
        let hue = (base + rounded(part * 60, spread)).rem_euclid(360);
        (Some(hue), Some(rounded(spread * 100, 255 - (sum - 255).abs())), lightness)
    }
}

/// `a / b` to the nearest whole number, halves up, for a positive `b`.
fn rounded(a: i64, b: i64) -> i64 {
    (2 * a + b).div_euclid(2 * b)
}

/// One of the three sliders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Hue,
    Saturation,
    Lightness,
}

/// The names of the controls, in the user's language.
pub struct Words<'a> {
    pub hue: &'a str,
    pub saturation: &'a str,
    pub lightness: &'a str,
    /// The text box: "Colour code".
    pub code: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorPicker {
    id: String,
    color: Color,
    text: String,
    hue: Slider,
    saturation: Slider,
    lightness: Slider,
}

impl ColorPicker {
    pub fn new(id: &str, color: Color) -> ColorPicker {
        let mut picker = ColorPicker {
            id: id.to_string(),
            color,
            text: String::new(),
            hue: Slider::new(0, 359, 1, 0),
            saturation: Slider::new(0, 100, 1, 0),
            lightness: Slider::new(0, 100, 1, 0),
        };
        picker.set(color);
        picker
    }

    pub fn color(&self) -> Color {
        self.color
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Shows `color`.
    pub fn set(&mut self, color: Color) {
        self.take(color);
        self.text = color.hex();
    }

    fn take(&mut self, color: Color) {
        self.color = color;
        let (hue, saturation, lightness) = color.hsl();
        self.hue.set(hue.unwrap_or(self.hue.value()));
        self.saturation.set(saturation.unwrap_or(self.saturation.value()));
        self.lightness.set(lightness);
    }

    /// The text box now holds `text`. The colour follows once it reads as
    /// one; until then the last one stays.
    pub fn type_text(&mut self, text: &str) {
        self.text = text.to_string();
        if let Some(color) = Color::parse(text) {
            self.take(color);
        }
    }

    /// Focus left the text box: it shows the colour, written in full.
    pub fn leave(&mut self) {
        self.text = self.color.hex();
    }

    fn slider(&mut self, channel: Channel) -> &mut Slider {
        match channel {
            Channel::Hue => &mut self.hue,
            Channel::Saturation => &mut self.saturation,
            Channel::Lightness => &mut self.lightness,
        }
    }

    /// The slider of `channel` was dragged to `value`.
    pub fn drag(&mut self, channel: Channel, value: i64) {
        let slider = self.slider(channel);
        let before = slider.value();
        if slider.set(value) != before {
            self.mix();
        }
    }

    /// A key on the slider of `channel`. Returns whether the value changed.
    pub fn key(&mut self, channel: Channel, key: Key) -> bool {
        let changed = self.slider(channel).key(key);
        if changed {
            self.mix();
        }
        changed
    }

    /// The colour the sliders show.
    fn mix(&mut self) {
        self.color = Color::from_hsl(self.hue.value(), self.saturation.value(), self.lightness.value());
        self.text = self.color.hex();
    }

    /// A group named `label`: the colour itself, the sliders and the text box.
    pub fn view(&self, label: &str, words: &Words) -> Result<Element, BuildError> {
        let code = format!("{}-code", self.id);
        let hex = self.color.hex();
        let slider = |part: &str, slider: &Slider, name: &str, unit: &str| {
            Part::new("div", part).child(slider.view(name, Some(&format!("{}{unit}", slider.value())))).build()
        };
        Part::new("div", "root")
            .attr("role", "group")
            .attr("id", &self.id)
            .attr("aria-label", label)
            .child(
                Part::new("div", "swatch")
                    .attr("role", "img")
                    .attr("aria-label", &hex)
                    .attr("style", format!("background-color: {hex}"))
                    .build(),
            )
            .child(slider("hue", &self.hue, words.hue, "°"))
            .child(slider("saturation", &self.saturation, words.saturation, "%"))
            .child(slider("lightness", &self.lightness, words.lightness, "%"))
            .child(Part::new("label", "label").attr("for", &code).text(words.code).build())
            .child(
                Part::new("input", "code")
                    .attr("type", "text")
                    .attr("id", &code)
                    .attr("value", &self.text)
                    .attr("autocomplete", "off")
                    .attr("spellcheck", "false")
                    .build(),
            )
            .build()
    }
}
