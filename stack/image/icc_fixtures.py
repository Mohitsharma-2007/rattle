#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Writes the ICC profiles of src/icc/tests.rs, and the sRGB that LittleCMS
turns some colours into with each, into that file between its GENERATED
FIXTURES lines. test.py uses the same profiles on random pictures.

The profiles are made here from the primaries and the white of each colour
space, as ICC.1:2022 says, so none is another maker's file. LittleCMS comes
with Pillow (`ImageCms`); NumPy is needed too. Run it again to make them anew:

    python3 stack/image/icc_fixtures.py [path/to/src/icc/tests.rs]
"""

import io
import os
import struct
import sys

import numpy as np
from PIL import Image, ImageCms, features

HERE = os.path.dirname(os.path.abspath(__file__))
TESTS = os.path.join(HERE, "src", "icc", "tests.rs")
BEGIN = "// BEGIN GENERATED FIXTURES"
END = "// END GENERATED FIXTURES"

D50 = (0.9642, 1.0, 0.8249)
D65_XY = (0.3127, 0.3290)
# Bradford's matrix, with which a white is adapted to D50 (Annex E).
BRADFORD = np.array([[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]])


def fixed(value):
    return struct.pack(">i", round(value * 65536))


def xyz_tag(xyz):
    return b"XYZ \0\0\0\0" + b"".join(map(fixed, xyz))


def curv(*values):
    return b"curv\0\0\0\0" + struct.pack(f">I{len(values)}H", len(values), *values)


def para(kind, *values):
    return b"para\0\0\0\0" + struct.pack(">HH", kind, 0) + b"".join(map(fixed, values))


def colorants(primaries, white=D65_XY):
    """The XYZ of the three primaries (x, y), scaled to add up to the white
    and adapted from it to D50."""
    def xyz(x, y):
        return np.array([x / y, 1.0, (1 - x - y) / y])
    columns = np.array([xyz(*p) for p in primaries]).T
    columns = columns * np.linalg.solve(columns, xyz(*white))
    scale = (BRADFORD @ np.array(D50)) / (BRADFORD @ xyz(*white))
    return (np.linalg.inv(BRADFORD) @ np.diag(scale) @ BRADFORD @ columns).T


def profile(primaries, curves, version):
    """A display profile: its header, its tag table, and each tag's data
    once, as the three curves are often one."""
    tags = [(b"wtpt", xyz_tag(D50))]
    tags += zip((b"rXYZ", b"gXYZ", b"bXYZ"), map(xyz_tag, colorants(primaries)))
    tags += zip((b"rTRC", b"gTRC", b"bTRC"), curves)
    table, data, at = b"", b"", {}
    for name, body in tags:
        if body not in at:
            at[body] = 132 + 12 * len(tags) + len(data)
            data += body + bytes(-len(body) % 4)
        table += name + struct.pack(">II", at[body], len(body))
    rest = struct.pack(">4xB3x4s4s4s12x4s24xI", version, b"mntr", b"RGB ", b"XYZ ", b"acsp", 1)
    rest += b"".join(map(fixed, D50)) + bytes(48) + struct.pack(">I", len(tags)) + table + data
    return struct.pack(">I", len(rest) + 4) + rest


SRGB_CURVE = para(3, 2.4, 1 / 1.055, 0.055 / 1.055, 1 / 12.92, 0.04045)
P3 = [(0.680, 0.320), (0.265, 0.690), (0.150, 0.060)]
PROFILES = {
    "SRGB": ("sRGB's primaries, with its curve as parametric kind 3.",
             profile([(0.64, 0.33), (0.30, 0.60), (0.15, 0.06)], [SRGB_CURVE] * 3, 4)),
    "DISPLAY_P3": ("Display P3, with sRGB's curve.", profile(P3, [SRGB_CURVE] * 3, 4)),
    "ADOBE_RGB": ("Adobe RGB (1998), with its gamma of 563 / 256.",
                  profile([(0.64, 0.33), (0.21, 0.71), (0.15, 0.06)], [curv(563)] * 3, 2)),
    "REC_2020": ("Rec. 2020, with its curve as parametric kind 4.",
                 profile([(0.708, 0.292), (0.170, 0.797), (0.131, 0.046)],
                         [para(4, 1 / 0.45, 1 / 1.0993, 0.0993 / 1.0993, 1 / 4.5, 0.08145, 0, 0)] * 3, 4)),
    "THREE_CURVES": ("P3's primaries, with a table of 17 entries, a linear curve and a gamma of 1.8.",
                     profile(P3, [curv(*(round((i / 16) ** 2.2 * 65535) for i in range(17))), curv(),
                                  para(0, 1.8)], 4)),
}


def littlecms(icc, rgb, fast=False):
    """The RGB bytes `rgb` turned from the profile `icc` into sRGB, relative
    to white. `fast` is LittleCMS's default, which optimises the steps; for a
    few colours its answer is then one step further from ours."""
    flags = ImageCms.Flags.NONE if fast else ImageCms.Flags.NOOPTIMIZE
    transform = ImageCms.buildTransform(ImageCms.ImageCmsProfile(io.BytesIO(icc)), ImageCms.createProfile("sRGB"),
                                        "RGB", "RGB", ImageCms.Intent.RELATIVE_COLORIMETRIC, flags)
    return ImageCms.applyTransform(Image.frombytes("RGB", (len(rgb) // 3, 1), bytes(rgb)), transform).tobytes()


def literal(data):
    """A Rust string of hex digits, 100 a line."""
    text = data.hex()
    return '"' + "\\\n     ".join(text[i:i + 100] for i in range(0, len(text), 100)) + '"'


def main():
    path = sys.argv[1] if len(sys.argv) > 1 else TESTS
    colours = bytes(v for r in (0, 90, 255) for g in (0, 90, 255) for b in (0, 90, 255) for v in (r, g, b))
    colours += bytes((1, 1, 1, 128, 128, 128, 200, 100, 50, 10, 20, 30, 234, 51, 35, 117, 251, 76, 40, 60, 200))
    parts = [f"/// RGB colours.\nconst COLOURS: &str =\n    {literal(colours)};\n"]
    for name, (what, icc) in PROFILES.items():
        parts.append(f"/// {what}\nconst {name}: Fixture = Fixture {{\n    icc: {literal(icc)},\n"
                     f"    srgb: {literal(littlecms(icc, colours))},\n}};\n")
    generated = (f"{BEGIN}\n// Written by icc_fixtures.py with LittleCMS {features.version('littlecms2')} (Pillow "
                 f"{Image.__version__}); run it again\n// rather than editing these by hand.\n\n" + "\n".join(parts) + END)
    with open(path) as f:
        text = f.read()
    start, end = text.index(BEGIN), text.index(END) + len(END)
    with open(path, "w") as f:
        f.write(text[:start] + generated + text[end:])
    print(f"wrote {len(parts)} fixtures into {path}")


if __name__ == "__main__":
    main()
