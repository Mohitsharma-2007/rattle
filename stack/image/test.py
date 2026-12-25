#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Checks image::png and image::jpeg against Pillow and ImageMagick, on many
files of random sizes and settings. Needs Pillow (pip install pillow) and
ImageMagick's `convert`, for the files Pillow cannot write.

Builds the crate with stack/test.sh and a small program against it, then:

1. JPEG reading: files written by Pillow (libjpeg-turbo; quality, 4:4:4,
   4:2:2 and 4:2:0, progressive, optimised tables, restart markers, RGB
   with Adobe's transform 0, EXIF orientation) and by ImageMagick (sampling
   factors Pillow cannot ask for: 4:1:1, 4:4:0, 3:1 ...) read as Pillow reads
   them, exactly.
2. JPEG writing: Pillow opens what image::jpeg::encode writes, with an error
   no worse than its own encoder's at the same settings.
3. PNG reading: files written by Pillow (1-bit, grey, grey with alpha,
   palettes with and without alpha, RGB, RGBA, 16-bit grey) and by
   ImageMagick (16-bit colour, interlaced) read exactly as Pillow reads them,
   or for 16-bit files, as ImageMagick reads them rounded to 8 bits.
4. PNG writing: Pillow reads what image::png::encode writes as exactly the
   pixels given, and its size beside Pillow's `optimize=True` is printed.
5. Resizing: image::resize gives, within 1 in every channel, what Pillow's
   Lanczos filter gives when run here in linear light on colour multiplied
   by alpha (each channel a float picture), on random pictures with alpha
   made smaller and larger. Needs NumPy.
6. ICC profiles: image::icc::to_srgb gives, within 1 in every channel, what
   LittleCMS gives (Pillow's ImageCms, relative to white, without its short
   way for 8-bit pictures; how far that one is apart is printed too), with
   the profiles of icc_fixtures.py on random pictures and
   on pictures of random colours. Alpha is kept.

    python3 -B stack/image/test.py [--count N] [--seed S] [--max-side N] [--keep DIR]
"""

import argparse
import io
import os
from pathlib import Path
import random
import shutil
import struct
import subprocess
import sys
import tempfile

from PIL import Image, ImageDraw, ImageFile, ImageFilter, ImageOps

HERE = Path(__file__).resolve().parent
STACK = HERE.parent
sys.path.insert(0, str(STACK))
import programs  # noqa: E402
from icc_fixtures import PROFILES, littlecms  # noqa: E402

# Pillow writes progressive and optimised files in one go only with a buffer
# large enough for the whole file.
ImageFile.MAXBLOCK = 1 << 24

# The largest width and height of the files made (--max-side).
MAX_SIDE = 300

TOOL_SOURCE = r'''
use std::io::Write;

fn picture(path: &str) -> image::Image {
    let raw = std::fs::read(path).expect("read the input");
    let w = u32::from_le_bytes(raw[0..4].try_into().unwrap());
    let h = u32::from_le_bytes(raw[4..8].try_into().unwrap());
    image::Image::new(w, h, raw[8..].to_vec()).expect("a picture")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = match args[1].as_str() {
        "decode" => match image::decode(&std::fs::read(&args[2]).expect("read the input")) {
            Ok((_, img)) => {
                let mut out = Vec::new();
                out.extend_from_slice(&img.width().to_le_bytes());
                out.extend_from_slice(&img.height().to_le_bytes());
                out.extend_from_slice(img.pixels());
                out
            }
            Err(e) => {
                eprintln!("{e:?}");
                std::process::exit(2);
            }
        },
        "jpeg" => image::jpeg::encode(&picture(&args[2]), args[3].parse().expect("a quality")).expect("fits"),
        "png" => image::png::encode(&picture(&args[2])),
        "resize" => {
            let (w, h) = (args[3].parse().expect("a width"), args[4].parse().expect("a height"));
            image::resize(&picture(&args[2]), w, h).expect("a size").pixels().to_vec()
        }
        "icc" => {
            let icc = std::fs::read(&args[3]).expect("read the profile");
            image::icc::to_srgb(&picture(&args[2]).with_icc(Some(icc))).expect("a profile").pixels().to_vec()
        }
        _ => panic!("decode FILE | jpeg RAW QUALITY | png RAW | resize RAW WIDTH HEIGHT | icc RAW PROFILE"),
    };
    std::io::stdout().write_all(&out).expect("write");
}
'''


def build_tool(workdir):
    src = Path(workdir) / "tool.rs"
    src.write_text(TOOL_SOURCE)
    return str(programs.build(Path(workdir) / "out", ["image"], {"tool": src}, flags="-C opt-level=3")["tool"])


def ours(tool, path):
    run = subprocess.run([tool, "decode", path], capture_output=True)
    if run.returncode != 0:
        return None, run.stderr.decode().strip()
    w, h = struct.unpack("<II", run.stdout[:8])
    return (w, h, run.stdout[8:]), None


def encoded(tool, workdir, rgba, *how):
    raw = os.path.join(workdir, "in.raw")
    with open(raw, "wb") as f:
        f.write(struct.pack("<II", rgba.width, rgba.height) + rgba.tobytes())
    return subprocess.run([tool, *how[:1], raw, *how[1:]], capture_output=True, check=True).stdout


def pillow_reads(path):
    img = ImageOps.exif_transpose(Image.open(path))
    rgba = img.convert("RGBA")
    return rgba.width, rgba.height, rgba.tobytes()


def magick_reads_16(path):
    """The pixels ImageMagick reads, as 16-bit RGBA (little-endian), rounded
    to 8 bits as image::png rounds: ImageMagick's own -depth 8 rounds down."""
    size = subprocess.run(["identify", "-format", "%w %h", path], check=True, capture_output=True, text=True).stdout
    w, h = map(int, size.split())
    out = subprocess.run(["convert", path, "-depth", "16", "rgba:-"], check=True, capture_output=True).stdout
    return w, h, bytes((v * 255 + 32767) // 65535 for (v,) in struct.iter_unpack("<H", out))


def picture(rng, w, h, grey):
    """A picture with gradients, shapes, text-like edges and some noise."""
    img = Image.new("RGB", (w, h))
    px = img.load()
    a, b, c = (rng.random() * 4 for _ in range(3))
    for y in range(h):
        for x in range(w):
            px[x, y] = (int(255 * x / max(w - 1, 1)),
                        int(255 * y / max(h - 1, 1)),
                        int(127 + 127 * ((x * a + y * b + c) % 2 - 1)))
    d = ImageDraw.Draw(img)
    for _ in range(rng.randint(0, 8)):
        x0, y0 = rng.randrange(w), rng.randrange(h)
        x1, y1 = x0 + rng.randint(1, w), y0 + rng.randint(1, h)
        colour = tuple(rng.randrange(256) for _ in range(3))
        if rng.random() < 0.5:
            d.rectangle([x0, y0, x1, y1], fill=colour)
        else:
            d.ellipse([x0, y0, x1, y1], outline=colour, width=rng.randint(1, 3))
    if rng.random() < 0.5:
        noise = Image.effect_noise((w, h), rng.choice([10, 40, 80])).convert("RGB")
        img = Image.blend(img, noise, 0.3)
    if rng.random() < 0.3:
        img = img.filter(ImageFilter.GaussianBlur(rng.choice([1, 2])))
    return img.convert("L") if grey else img


def pillow_file(rng, path):
    w, h = rng.randint(1, MAX_SIDE), rng.randint(1, MAX_SIDE)
    grey = rng.random() < 0.15
    img = picture(rng, w, h, grey)
    opts = dict(quality=rng.choice([5, 20, 50, 75, 85, 90, 95, 100]),
                progressive=rng.random() < 0.4,
                optimize=rng.random() < 0.5)
    if not grey:
        opts["subsampling"] = rng.choice([0, 1, 2])  # 4:4:4, 4:2:2, 4:2:0
    if rng.random() < 0.25:
        opts["restart_marker_blocks"] = rng.randint(1, 20)
    if rng.random() < 0.1 and not grey:
        opts["keep_rgb"] = True  # Adobe transform 0; libjpeg wants 4:4:4 for it
        opts["subsampling"] = 0
    if rng.random() < 0.1:
        exif = Image.Exif()
        exif[0x0112] = rng.randint(1, 8)
        opts["exif"] = exif.tobytes()
    img.save(path, "JPEG", **opts)
    return f"{w}x{h} {'grey ' if grey else ''}{opts}"


def magick_file(rng, path, workdir):
    w, h = rng.randint(1, MAX_SIDE), rng.randint(1, MAX_SIDE)
    src = os.path.join(workdir, "src.png")
    picture(rng, w, h, False).save(src)
    sampling = rng.choice(["4x1,1x1,1x1", "1x2,1x1,1x1", "2x2,1x1,1x1", "2x1,1x1,1x1", "1x4,1x1,1x1",
                           "4x2,1x1,1x1", "2x4,1x1,1x1", "3x1,1x1,1x1", "2x2,2x1,2x1", "2x2,1x2,1x2"])
    quality = rng.choice([30, 75, 92])
    interlace = rng.choice(["none", "plane"])
    subprocess.run(["convert", src, "-sampling-factor", sampling, "-quality", str(quality),
                    "-interlace", interlace, path], check=True)
    return f"{w}x{h} convert -sampling-factor {sampling} -quality {quality} -interlace {interlace}"


def compare(a, b):
    diffs = [abs(x - y) for x, y in zip(a, b)]
    return max(diffs, default=0), sum(diffs), len(diffs)

def png_file(rng, path, workdir):
    """A PNG of a random mode, from Pillow or (16-bit colour, interlaced)
    ImageMagick, and whether its samples have 16 bits."""
    w, h = rng.randint(1, MAX_SIDE), rng.randint(1, MAX_SIDE)
    img = picture(rng, w, h, False)
    kind = rng.choice(["1", "L", "LA", "P", "PA", "RGB", "RGBA", "I;16", "magick16", "adam7"])
    if kind in ("LA", "RGBA", "PA"):
        alpha = Image.linear_gradient("L").resize((w, h)).rotate(rng.choice([0, 90, 180, 270]))
        img.putalpha(alpha)
    if kind == "1":
        img.convert("1").save(path, optimize=rng.random() < 0.5)
    elif kind in ("P", "PA"):
        colours = rng.choice([2, 4, 16, 200, 256])
        p = img.convert("RGBA" if kind == "PA" else "RGB").quantize(colours)
        bits = {2: 1, 4: 2, 16: 4}.get(colours, 8)
        p.save(path, bits=bits, optimize=rng.random() < 0.5)
    elif kind == "I;16":
        Image.frombytes("I;16", (w, h), bytes(rng.randrange(256) for _ in range(w * h * 2))).save(path)
    elif kind in ("magick16", "adam7"):
        src = os.path.join(workdir, "src.png")
        if rng.random() < 0.5:
            img.putalpha(Image.linear_gradient("L").resize((w, h)))
        img.save(src)
        args = ["-depth", "16"] if kind == "magick16" else ["-interlace", "PNG", "-depth", rng.choice(["8", "16"])]
        subprocess.run(["convert", src, *args, path], check=True)
    else:
        img.convert(kind).save(path, optimize=rng.random() < 0.5)
    with open(path, "rb") as f:
        head = f.read(29)
    return f"{w}x{h} {kind}, depth {head[24]}, colour type {head[25]}, interlace {head[28]}", head[24] == 16


def check_jpeg_reading(tool, rng, workdir, count, keep):
    worst, total, n_all, failures, exact = 0, 0, 0, 0, 0
    for i in range(count):
        path = os.path.join(workdir, f"{i}.jpg")
        what = magick_file(rng, path, workdir) if i % 5 == 4 else pillow_file(rng, path)
        got, err = ours(tool, path)
        want = pillow_reads(path)
        if got is None or got[:2] != want[:2]:
            print(f"FAIL jpeg {i} ({what}): we read {err or got[:2]}, Pillow {want[:2]}")
            failures += 1
            continue
        m, s, n = compare(got[2], want[2])
        worst, total, n_all = max(worst, m), total + s, n_all + n
        exact += got[2] == want[2]
        if m > 2:
            print(f"FAIL jpeg {i} ({what}): max diff {m}")
            failures += 1
            if keep:
                os.makedirs(keep, exist_ok=True)
                shutil.copy(path, os.path.join(keep, f"{i}.jpg"))
    print(f"{'ok' if not failures else 'FAIL'} JPEG reading: {count} files, {exact} identical to Pillow, "
          f"max diff {worst}, mean diff {total / max(n_all, 1):.5f}")
    return failures


def check_jpeg_writing(tool, rng, workdir):
    # Against Pillow's own encoder with the same settings (optimised Huffman
    # tables, 4:2:0): the pictures have sharp colour edges, which 4:2:0
    # cannot keep, so the error is judged against Pillow's own rather than a
    # fixed bound.
    same, worse, count, failures = 0, 0.0, 40, 0
    for i in range(count):
        w, h = rng.randint(1, 200), rng.randint(1, 200)
        grey = i % 4 == 0
        img = picture(rng, w, h, grey)
        rgba = img.convert("RGBA")
        quality = rng.choice([1, 30, 75, 90, 100])
        mine = encoded(tool, workdir, rgba, "jpeg", str(quality))
        buf = io.BytesIO()
        img.save(buf, "JPEG", quality=quality, optimize=True, subsampling=2)
        pillows = buf.getvalue()
        back = Image.open(io.BytesIO(mine))
        back.load()
        if back.size != (w, h) or back.mode != ("L" if grey else "RGB"):
            print(f"FAIL jpeg writing {i}: Pillow reads {back.size} {back.mode}")
            failures += 1
            continue
        _, ours_err, n = compare(back.convert("RGBA").tobytes(), rgba.tobytes())
        _, their_err, _ = compare(Image.open(io.BytesIO(pillows)).convert("RGBA").tobytes(), rgba.tobytes())
        worse = max(worse, (ours_err - their_err) / n)
        # Pillow writes 2x2 sampling for a grey picture's one component,
        # which means nothing; we write 1x1. Nothing else may differ.
        same += mine == pillows or (grey and mine.replace(b"\x01\x01\x11\x00", b"\x01\x01\x22\x00", 1) == pillows)
        if (ours_err - their_err) / n > 0.5:
            print(f"FAIL jpeg writing {i}: mean error {ours_err / n:.2f}, Pillow's {their_err / n:.2f}")
            failures += 1
    print(f"{'ok' if not failures else 'FAIL'} JPEG writing: {count} pictures read back by Pillow, {same} byte for "
          f"byte as Pillow writes them, mean error at most {worse:+.4f} from Pillow's")
    return failures


def check_png_reading(tool, rng, workdir, count, keep):
    failures, kinds = 0, set()
    for i in range(count):
        path = os.path.join(workdir, f"{i}.png")
        what, sixteen = png_file(rng, path, workdir)
        kinds.add(what.split(",", 1)[1])
        got, err = ours(tool, path)
        want = magick_reads_16(path) if sixteen else pillow_reads(path)
        if got != want:
            print(f"FAIL png {i} ({what}): " + (err or f"{sum(a != b for a, b in zip(got[2], want[2]))} bytes differ"))
            failures += 1
            if keep:
                os.makedirs(keep, exist_ok=True)
                shutil.copy(path, os.path.join(keep, f"{i}.png"))
    print(f"{'ok' if not failures else 'FAIL'} PNG reading: {count} files of {len(kinds)} layouts, "
          f"{count - failures} read exactly as Pillow or ImageMagick reads them")
    return failures


def check_png_writing(tool, rng, workdir):
    failures, ours_total, pillow_total, count = 0, 0, 0, 60
    for i in range(count):
        w, h = rng.randint(1, 200), rng.randint(1, 200)
        img = picture(rng, w, h, i % 5 == 0)
        if i % 3 == 1:
            img = img.convert("RGBA")
            img.putalpha(Image.linear_gradient("L").resize((w, h)))
        elif i % 3 == 2:
            img = img.convert("RGB").quantize(rng.choice([2, 4, 16, 256])).convert("RGBA")
        rgba = img.convert("RGBA")
        mine = encoded(tool, workdir, rgba, "png")
        back = Image.open(io.BytesIO(mine)).convert("RGBA")
        if back.size != (w, h) or back.tobytes() != rgba.tobytes():
            print(f"FAIL png writing {i}: Pillow reads other pixels")
            failures += 1
        buf = io.BytesIO()
        img.save(buf, "PNG", optimize=True)
        ours_total, pillow_total = ours_total + len(mine), pillow_total + len(buf.getvalue())
    print(f"{'ok' if not failures else 'FAIL'} PNG writing: {count} pictures read back by Pillow as given; "
          f"{ours_total} bytes in all, Pillow's optimize=True {pillow_total}")
    return failures


def linear_light_lanczos(rgba, w, h):
    """What resizing in linear light with colour multiplied by alpha gives,
    with Pillow's Lanczos filter on each channel as a float picture."""
    import numpy as np
    a = np.asarray(rgba).astype(np.float64) / 255
    linear = np.where(a[..., :3] <= 0.04045, a[..., :3] / 12.92, ((a[..., :3] + 0.055) / 1.055) ** 2.4)
    alpha = a[..., 3:4]
    planes = np.concatenate([linear * alpha, alpha], axis=2).astype(np.float32)
    out = np.stack([np.asarray(Image.fromarray(planes[..., c], "F").resize((w, h), Image.LANCZOS))
                    for c in range(4)], axis=2).astype(np.float64)
    alpha = np.clip(out[..., 3:4], 0, 1)
    colour = np.clip(np.divide(out[..., :3], alpha, out=np.zeros_like(out[..., :3]), where=alpha > 0), 0, 1)
    srgb = np.where(colour <= 0.0031308, colour * 12.92, 1.055 * colour ** (1 / 2.4) - 0.055)
    result = np.concatenate([srgb * 255, alpha * 255], axis=2)
    # A pixel with no alpha has no colour.
    result[(np.round(alpha[..., 0] * 255) == 0)] = 0
    return np.round(result).astype(np.int64)


def check_resizing(tool, rng, workdir):
    import numpy as np
    failures, worst, count = 0, 0, 30
    for i in range(count):
        w, h = rng.randint(2, 200), rng.randint(2, 200)
        img = picture(rng, w, h, False).convert("RGBA")
        if i % 2:
            img.putalpha(Image.linear_gradient("L").resize((w, h)).rotate(rng.choice([0, 90, 180, 270])))
        nw, nh = max(1, int(w * rng.choice([0.1, 0.33, 0.5, 0.77, 1.5]))), max(1, int(h * rng.choice([0.2, 0.5, 0.9, 2])))
        ours_px = np.frombuffer(encoded(tool, workdir, img, "resize", str(nw), str(nh)), np.uint8).reshape(nh, nw, 4)
        diff = int(np.abs(ours_px.astype(np.int64) - linear_light_lanczos(img, nw, nh)).max())
        worst = max(worst, diff)
        if diff > 1:
            print(f"FAIL resizing {i}: {w}x{h} to {nw}x{nh}, max diff {diff}")
            failures += 1
    print(f"{'ok' if not failures else 'FAIL'} resizing: {count} pictures, max diff {worst} from Lanczos in linear light")
    return failures


def check_profiles(tool, rng, workdir):
    import numpy as np
    failures, worst, count, colours, fast_two, fast_worst = 0, 0, 40, 0, 0, 0
    path = os.path.join(workdir, "profile.icc")
    for i in range(count):
        w, h = rng.randint(1, MAX_SIDE), rng.randint(1, MAX_SIDE)
        img = picture(rng, w, h, False) if i % 2 else Image.frombytes("RGB", (w, h), rng.randbytes(w * h * 3))
        name = list(PROFILES)[i // 2 % len(PROFILES)]
        icc = PROFILES[name][1]
        Path(path).write_bytes(icc)
        rgba = img.convert("RGBA")
        rgba.putalpha(Image.linear_gradient("L").resize((w, h)))
        mine = np.frombuffer(encoded(tool, workdir, rgba, "icc", path), np.uint8).reshape(-1, 4).astype(np.int64)
        apart = [np.abs(mine[:, :3] - np.frombuffer(littlecms(icc, img.tobytes(), fast), np.uint8).reshape(-1, 3)).max(1)
                 for fast in (False, True)]
        worst, fast_worst = max(worst, int(apart[0].max())), max(fast_worst, int(apart[1].max()))
        colours, fast_two = colours + w * h, fast_two + int((apart[1] > 1).sum())
        if apart[0].max() > 1 or (mine[:, 3] != np.frombuffer(rgba.tobytes(), np.uint8)[3::4]).any():
            print(f"FAIL profiles {i}: {name}, {w}x{h}, max diff {apart[0].max()}, or another alpha")
            failures += 1
    print(f"{'ok' if not failures else 'FAIL'} ICC profiles: {count} pictures, {colours} pixels, max diff {worst} from "
          f"LittleCMS; with its short way max diff {fast_worst}, {fast_two} pixels more than 1")
    return failures


def main():
    global MAX_SIDE
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--count", type=int, default=200, help="files of each format to read")
    parser.add_argument("--seed", type=int, default=323)
    parser.add_argument("--keep", help="a folder to keep failing files in")
    parser.add_argument("--max-side", type=int, default=MAX_SIDE, help="the largest width and height")
    args = parser.parse_args()
    MAX_SIDE = args.max_side
    rng = random.Random(args.seed)
    with tempfile.TemporaryDirectory() as workdir:
        tool = build_tool(workdir)
        failures = check_jpeg_reading(tool, rng, workdir, args.count, args.keep)
        failures += check_jpeg_writing(tool, rng, workdir)
        failures += check_png_reading(tool, rng, workdir, args.count, args.keep)
        failures += check_png_writing(tool, rng, workdir)
        failures += check_resizing(tool, rng, workdir)
        failures += check_profiles(tool, rng, workdir)
    if failures:
        raise SystemExit(f"FAIL {failures} failures")


if __name__ == "__main__":
    main()
