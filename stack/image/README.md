# image

PNG and JPEG read and written, pictures made smaller, and their colours turned into sRGB, in plain Rust, for the asset pipeline ([`assets`](../assets/README.md)). Tracking: [#323](https://github.com/openrattleorg/rattle/issues/323).

```rust
let (format, picture) = image::decode(&std::fs::read("photo.jpg")?)?;
let width = 800;
let small = image::resize(&picture, width, image::resize::height_for(&picture, width)).unwrap();
let bytes = match format {
    image::Format::Jpeg => image::jpeg::encode(&small, 82).unwrap(),
    image::Format::Png => image::png::encode(&small),
};
```

| Module | Function | Notes |
|---|---|---|
| (root) | `Image`, `decode(bytes)`, `Format::of(bytes)` | 8-bit RGBA, colour not multiplied by alpha, with the file's ICC profile; at most `MAX_PIXELS` (8192 × 8192) |
| `png` | `decode(bytes)`, `encode(&Image)` | Every colour type, bit depth and interlacing; writes the smallest of grey, colour and a palette of 1 to 8 bits |
| `jpeg` | `decode(bytes)`, `encode(&Image, quality)` | Baseline, extended and progressive with Huffman codes; writes baseline 4:2:0 with tables made for each picture |
| `resize` | `resize(&Image, width, height)`, `height_for(&Image, width)` | Lanczos with three lobes, in linear light, colour weighted by alpha |
| `icc` | `to_srgb(&Image)` | The colours of a picture with an ICC profile, such as Display P3, in sRGB; the picture has no profile afterwards |

## What it promises

- **Reading matches other decoders.** A JPEG reads as libjpeg-turbo reads it (Pillow, and most browsers): the same integer inverse DCT, the same smooth upsampling of half-size chroma, the same YCbCr to RGB. A PNG reads exactly, with 16-bit samples rounded to the nearest 8-bit value.
- **Writing keeps the picture.** A PNG reads back as exactly the pixels given. A JPEG is written as libjpeg writes it, step by step: Pillow with `optimize=True, subsampling=2` writes the same bytes.
- **Resizing works on light.** Pixels are averaged in linear light, with the colour weighted by its alpha: a black and white checkerboard becomes the grey it looks like (188 in sRGB, not 128), and a transparent pixel's colour never shows at the edge of an opaque one.
- **What would look different is refused.** A file that uses a part of its format not read here is `Unsupported`, so a caller can leave it as it is: an animated PNG (its other frames would be lost), a PNG whose colours are given by a gamma or primaries other than sRGB's with no `sRGB` or `iCCP` chunk, a CMYK JPEG, arithmetic coding, 12-bit and lossless JPEG.
- **A damaged file is an error, never a panic.** Truncated and changed files, a picture larger than `MAX_PIXELS` (refused before its pixels take memory), and a small zlib stream that would inflate past the picture's size are all errors.
- **Colours turn into sRGB as LittleCMS turns them**, within one step of 255 (below). `decode` never does it: an app calls `icc::to_srgb` where it wants sRGB, best before `resize`. Alpha is kept, a grey stays a grey (when the profile's three curves are the same and its colours add up to white), and a picture that is in sRGB already keeps its pixels.
- **The same input gives the same bytes**, so a resized picture's hashed name in `assets` changes only when its source does.

A JPEG's EXIF orientation is applied when it is read, so a picture is upright as a browser shows it, and the files written carry no EXIF. The ICC profile is kept from the file read to the file written, so a Display P3 photo stays Display P3; resizing treats the numbers with sRGB's curve, which is also Display P3's.

## Colours into sRGB

```rust
let picture = match image::icc::to_srgb(&picture) {
    Ok(converted) => converted,
    // Tables, grey or CMYK, another version: its profile stays with it.
    Err(image::Error::Unsupported(_)) => picture,
    Err(damaged) => return Err(damaged),
};
```

- **Read:** RGB profiles of ICC versions 2 and 4 that are a matrix and three curves (a gamma, a table, or parametric), as Display P3, Adobe RGB and Rec. 2020 are.
- **`Unsupported`, each with its own words:** a profile with tables (`A2B0` and the like), of grey or CMYK, that does not lead to XYZ, of another version or a device link, with more than 100 tags, or whose colours do not add up to the white D50, as in some old profiles.
- **Colours are relative to white**, and what sRGB cannot show is clipped in each channel. The profile's own white (`wtpt`, `chad`) and a `cicp` tag are not used.
- **A damaged profile is an error, never a panic**, and its size and counts cost neither memory nor time.
- **The arithmetic is only what IEEE 754 fixes to the last bit** (`+ - * /`, no `powf`), so other machines should give the same bytes. A test pins them; it has been run on x86-64, with rustc and with Rattle's compiler.
- The one step holds for LittleCMS with its `NOOPTIMIZE` flag, as the test asks it, and by default, where it takes a shorter way for 8-bit pictures: compared once over all 2^24 colours with 16 profiles.

## What it does not do

- **AVIF and WebP**: the next step of #323. An AV1 encoder is its own large piece of work.
- **GIF**, and the other frames of an animated PNG.
- **Colour conversion** to anything but sRGB, and from profiles with tables or of grey.
- **16-bit output**: 16-bit PNGs are read as 8 bits.
- **The smallest PNG**: `png::encode` compares its direct layout with a palette layout when one is available (for images with at most 256 distinct RGBA pixels), compressing each with `compress::zlib`. That encoder chooses the shortest stored, fixed-code or dynamic-code DEFLATE form, but the result is not guaranteed to be smaller than another encoder's PNG.

## Tests

`stack/test.sh image`: fixed files from other encoders (Pillow, ImageMagick) in every PNG layout and the JPEG layouts above, with the pixels Pillow and ImageMagick read from them; round trips; the layout PNG writing picks; colour chunks; damaged, truncated and mutated files; resizing (linear light, alpha, flat pictures, gradients); and ICC profiles (known colours against LittleCMS, every refusal, the edge of every limit, damaged and random profiles). `jpeg_fixtures.py`, `png_fixtures.py` and `icc_fixtures.py` write the fixtures into the tests.

`python3 -B stack/image/test.py` (Pillow and ImageMagick) reads 200 random JPEGs and 200 random PNGs of every kind with this crate and with Pillow or ImageMagick, and compares every pixel; it also has Pillow read back 40 JPEGs and 60 PNGs written here, and compares 30 resized pictures with Pillow's Lanczos filter run in linear light on colour multiplied by alpha (NumPy). On the last run every JPEG read identical to Pillow, every JPEG written was byte for byte Pillow's, every PNG read exactly as the others read it, and no resized pixel was more than 1 from the reference.
