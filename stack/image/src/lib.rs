// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! `image`: PNG and JPEG read and written, and pictures made smaller, in
//! plain Rust, for the asset pipeline (`assets`). Issue #323.
//!
//! Owns: the pixels of a picture (`Image`, 8-bit RGBA), reading and writing
//! PNG (`png`) and JPEG (`jpeg`), resampling (`resize`), and turning colours
//! into sRGB (`icc`). Never absorbs: which widths a site wants or what the
//! files are called (`assets`), other formats (AVIF, WebP, GIF), colour
//! management beyond carrying a picture's ICC profile from the file read to
//! the file written, or into sRGB when a caller asks.
//!
//! The properties it keeps, tested in `tests.rs`, `png/tests.rs`,
//! `jpeg/tests.rs` and `icc/tests.rs`:
//! - a picture reads as other decoders read it, exactly: a JPEG as
//!   libjpeg-turbo, a PNG as Pillow and ImageMagick, checked against fixed
//!   files written by other encoders and, in `test.py`, against Pillow on
//!   random files;
//! - what `png::encode` writes reads back as the same pixels, and what
//!   `jpeg::encode` writes reads back close to them;
//! - resizing works on light, not on the numbers that stand for it: it
//!   averages in linear light with the colour weighted by its alpha, so a
//!   black and white checkerboard becomes the grey it looks like and a
//!   transparent pixel gives no colour to its neighbours;
//! - colours turn into sRGB as LittleCMS turns them, within one step, and
//!   only when a caller asks;
//! - a damaged, truncated or too large file is an error, never a panic, and
//!   one that uses a part of the format that is not read here (a CMYK JPEG,
//!   a PNG with a gamma other than sRGB's) is `Unsupported`, so a caller can
//!   leave it as it is.

pub mod icc;
pub mod jpeg;
pub mod png;
pub mod resize;

pub use resize::resize;

/// The most pixels a picture may have: 8192 × 8192. A file that says it is
/// larger is refused before memory is taken for it.
pub const MAX_PIXELS: u64 = 1 << 26;

/// Why a file could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The file ends before it should.
    Truncated,
    /// Not a valid file of its format; what is wrong.
    Invalid(&'static str),
    /// Valid, but uses a part of the format that is not read here; which.
    Unsupported(&'static str),
    /// More than `MAX_PIXELS` pixels, or a width or height of 0.
    TooLarge,
    /// A checksum (a PNG chunk's CRC-32 or its zlib stream's Adler-32) is
    /// wrong.
    Check,
}

/// A picture: its size, its pixels as 8-bit red, green, blue and alpha, row
/// by row from the top, with colour not multiplied by alpha, in the colour
/// space that its ICC profile names, or sRGB when it has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    icc: Option<Vec<u8>>,
}

impl Image {
    /// A picture of `width` × `height` pixels, or `None` if `pixels` is not
    /// four bytes for each, or the size is 0 or over `MAX_PIXELS`.
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Option<Image> {
        let count = width as u64 * height as u64;
        if width == 0 || height == 0 || count > MAX_PIXELS || pixels.len() as u64 != count * 4 {
            return None;
        }
        Some(Image { width, height, pixels, icc: None })
    }

    /// The same picture with `icc`, the bytes of an ICC profile, as its
    /// colour space.
    pub fn with_icc(mut self, icc: Option<Vec<u8>>) -> Image {
        self.icc = icc;
        self
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Four bytes for each pixel: red, green, blue, alpha.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// The ICC profile the picture's colours are in, if the file had one.
    pub fn icc(&self) -> Option<&[u8]> {
        self.icc.as_deref()
    }

    /// Whether every pixel has full alpha.
    pub fn is_opaque(&self) -> bool {
        self.pixels.chunks_exact(4).all(|p| p[3] == 255)
    }
}

/// Whether `width` × `height` is a size a picture may have.
pub(crate) fn check_size(width: u32, height: u32) -> Result<(), Error> {
    if width == 0 || height == 0 || width as u64 * height as u64 > MAX_PIXELS {
        return Err(Error::TooLarge);
    }
    Ok(())
}

/// The formats read and written here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
}

impl Format {
    /// The format of a file by its first bytes, whatever its name says.
    pub fn of(bytes: &[u8]) -> Option<Format> {
        if bytes.starts_with(png::SIGNATURE) {
            Some(Format::Png)
        } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some(Format::Jpeg)
        } else {
            None
        }
    }
}

/// The picture in `bytes`, PNG or JPEG by its first bytes.
pub fn decode(bytes: &[u8]) -> Result<(Format, Image), Error> {
    match Format::of(bytes) {
        Some(Format::Png) => png::decode(bytes).map(|image| (Format::Png, image)),
        Some(Format::Jpeg) => jpeg::decode(bytes).map(|image| (Format::Jpeg, image)),
        None => Err(Error::Invalid("neither a PNG nor a JPEG signature")),
    }
}

#[cfg(test)]
mod tests;
