//! An avatar: a picture of a person or thing, named for a screen reader,
//! falling back to the name's initials when the picture cannot load.
//!
//! Owns: the image-or-initials state and the initials of a name.
//! Never absorbs: loading the image or styling it.

use crate::part::Part;
use ui::element::{BuildError, Element};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Avatar {
    src: String,
    name: String,
    failed: bool,
}

impl Avatar {
    /// An avatar showing the image at `src`, named `name`.
    pub fn new(src: &str, name: &str) -> Avatar {
        Avatar { src: src.to_string(), name: name.to_string(), failed: false }
    }

    pub fn src(&self) -> &str {
        &self.src
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether the image is shown, rather than the initials.
    pub fn has_image(&self) -> bool {
        !self.failed
    }

    /// The image could not load: show the initials instead.
    pub fn failed(&mut self) {
        self.failed = true;
    }

    /// Try the image again.
    pub fn retry(&mut self) {
        self.failed = false;
    }

    /// The first letter of the first word and of the last word, uppercased:
    /// one word gives one letter, and no words give `?`. A letter whose
    /// uppercase is several characters (`ß` is `SS`) is kept whole.
    pub fn initials(&self) -> String {
        let mut words = self.name.split_whitespace();
        let Some(first) = words.next() else {
            return "?".to_string();
        };
        let last = words.next_back();
        let mut initials = String::new();
        if let Some(letter) = first.chars().next() {
            initials.extend(letter.to_uppercase());
        }
        if let Some(letter) = last.and_then(|word: &str| word.chars().next()) {
            initials.extend(letter.to_uppercase());
        }
        initials
    }

    /// The avatar: the image, or the initials as an image named `name`.
    pub fn view(&self) -> Result<Element, BuildError> {
        if self.failed {
            Part::new("span", "avatar")
                .attr("data-state", "initials")
                .attr("role", "img")
                .attr("aria-label", &self.name)
                .child(
                    Part::new("span", "initials")
                        .attr("aria-hidden", "true")
                        .text(&self.initials())
                        .build(),
                )
                .build()
        } else {
            Part::new("img", "avatar")
                .attr("data-state", "image")
                .attr("src", &self.src)
                .attr("alt", &self.name)
                .build()
        }
    }
}
