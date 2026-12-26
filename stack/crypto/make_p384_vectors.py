#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Makes src/testdata/p384_made.txt: P-384 keys and ECDSA signatures under SHA-256, SHA-384 and
SHA-512, written with Python's own big-number arithmetic and `hashlib`, apart from the Rust code.

    python3 -I make_p384_vectors.py

Deterministic (fixed seed). The private keys are for the test and are thrown away.
"""
import hashlib
import os
import random

P = 2**384 - 2**128 - 2**96 + 2**32 - 1
N = 0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFC7634D81F4372DDF581A0DB248B0A77AECEC196ACCC52973
G = (0xAA87CA22BE8B05378EB1C71EF320AD746E1D3B628BA79B9859F741E082542A385502F25DBF55296C3A545E3872760AB7,
     0x3617DE4A96262C6F5D9E98BF9292DC29F8F41DBD289A147CE9DA3113B5F0B8C00A60B1CE1D7E819D7A431D7C90EA0E5F)
MESSAGE = b"a message that the test signs"


def add(a, b):
    if a is None:
        return b
    if b is None:
        return a
    if a[0] == b[0]:
        if (a[1] + b[1]) % P == 0:
            return None
        lam = (3 * a[0] * a[0] - 3) * pow(2 * a[1], -1, P) % P
    else:
        lam = (b[1] - a[1]) * pow(b[0] - a[0], -1, P) % P
    x = (lam * lam - a[0] - b[0]) % P
    return (x, (lam * (a[0] - x) - a[1]) % P)


def mul(k, point):
    acc = None
    while k:
        if k & 1:
            acc = add(acc, point)
        point = add(point, point)
        k >>= 1
    return acc


def der(r, s):
    def integer(v):
        raw = v.to_bytes((v.bit_length() + 7) // 8 or 1, "big")
        if raw[0] & 0x80:
            raw = b"\0" + raw
        return b"\x02" + bytes([len(raw)]) + raw
    body = integer(r) + integer(s)
    return b"\x30" + (bytes([len(body)]) if len(body) < 128 else b"\x81" + bytes([len(body)])) + body


def sign(d, name, message, k):
    e = int.from_bytes(hashlib.new(name, message).digest()[:48], "big")
    r = mul(k, G)[0] % N
    return r, pow(k, -1, N) * (e + r * d) % N


def main():
    rng = random.Random(384)
    lines = ["# Made by stack/crypto/make_p384_vectors.py (fixed seed). key X Y; then",
             "# sig HASH MESSAGE SIGNATURE (DER) and sig_malleable (the same with s replaced by n - s), hex."]
    for _ in range(4):
        d = rng.randrange(1, N)
        lines.append("key %096x %096x" % mul(d, G))
        for name in ("sha256", "sha384", "sha512"):
            r, s = sign(d, name, MESSAGE, rng.randrange(1, N))
            lines.append("sig %s %s %s" % (name, MESSAGE.hex(), der(r, s).hex()))
            lines.append("sig_malleable %s %s %s" % (name, MESSAGE.hex(), der(r, N - s).hex()))
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "src", "testdata", "p384_made.txt")
    with open(path, "w", newline="\n") as f:
        f.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
