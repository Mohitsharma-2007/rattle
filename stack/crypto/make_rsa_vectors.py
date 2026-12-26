#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Makes src/testdata/rsa_made.txt: RSA keys that Wycheproof does not have (a modulus that is not a
multiple of 8 bits long, and the exponents 3, 17 and 2^32 - 1), each with PKCS#1 v1.5 and PSS
signatures of a short message under all three hashes.

    python3 -I make_rsa_vectors.py

It is deterministic (a fixed seed) and uses only Python's `hashlib` and its own arithmetic, so
that the encodings are written a second time, apart from the Rust ones. The private keys are for
the test and are thrown away. They are not secret and nothing may use them for anything else.
"""
import hashlib
import math
import os
import random

PREFIX = {
    "sha256": bytes.fromhex("3031300d060960864801650304020105000420"),
    "sha384": bytes.fromhex("3041300d060960864801650304020205000430"),
    "sha512": bytes.fromhex("3051300d060960864801650304020305000440"),
}
MESSAGE = b"a message that the test signs"


def is_prime(n, rng):
    if n < 4:
        return n in (2, 3)
    if n % 2 == 0:
        return False
    for p in (3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37):
        if n % p == 0:
            return n == p
    d, r = n - 1, 0
    while d % 2 == 0:
        d //= 2
        r += 1
    for _ in range(24):
        a = rng.randrange(2, n - 1)
        x = pow(a, d, n)
        if x in (1, n - 1):
            continue
        for _ in range(r - 1):
            x = x * x % n
            if x == n - 1:
                break
        else:
            return False
    return True


def prime(bits, e, rng):
    while True:
        p = rng.getrandbits(bits) | (1 << (bits - 1)) | (1 << (bits - 2)) | 1
        if is_prime(p, rng) and math.gcd(p - 1, e) == 1:
            return p


def make_key(bits, e, rng):
    while True:
        p = prime((bits + 1) // 2, e, rng)
        q = prime(bits // 2, e, rng)
        n = p * q
        if p != q and n.bit_length() == bits:
            return n, pow(e, -1, (p - 1) * (q - 1) // math.gcd(p - 1, q - 1))


def pkcs1(n, d, hname, msg):
    k = (n.bit_length() + 7) // 8
    t = PREFIX[hname] + hashlib.new(hname, msg).digest()
    em = b"\x00\x01" + b"\xff" * (k - len(t) - 3) + b"\x00" + t
    return pow(int.from_bytes(em, "big"), d, n).to_bytes(k, "big")


def mgf1(hname, seed, length):
    out = b""
    c = 0
    while len(out) < length:
        out += hashlib.new(hname, seed + c.to_bytes(4, "big")).digest()
        c += 1
    return out[:length]


def pss(n, d, hname, salt_len, msg, rng, damage=None):
    """A PSS signature. `damage` makes one thing wrong, with everything else right, so that only one
    check of the verifier can refuse it (RFC 8017, 9.1.2): "high_bit" sets a bit at or above emBits (in
    the leading byte that is dropped when emLen is one less than the modulus, or in the unused top bits
    of the first byte), "trailer" writes BD in place of BC, "separator" writes 02 in place of 01."""
    k = (n.bit_length() + 7) // 8
    em_bits = n.bit_length() - 1
    em_len = (em_bits + 7) // 8
    h_len = hashlib.new(hname).digest_size
    salt = bytes(rng.getrandbits(8) for _ in range(salt_len))
    h = hashlib.new(hname, b"\x00" * 8 + hashlib.new(hname, msg).digest() + salt).digest()
    db = b"\x00" * (em_len - salt_len - h_len - 2) + (b"\x02" if damage == "separator" else b"\x01") + salt
    masked = bytearray(x ^ y for x, y in zip(db, mgf1(hname, h, len(db))))
    masked[0] &= 0xFF >> (8 * em_len - em_bits)
    em = bytes(masked) + h + (b"\xbd" if damage == "trailer" else b"\xbc")
    number = int.from_bytes(em, "big")
    if damage == "high_bit":
        # The lowest bit at or above emBits that keeps the number below n.
        for b in range(em_bits, 8 * k):
            if number + (1 << b) < n:
                number += 1 << b
                break
        else:
            return None
    return pow(number, d, n).to_bytes(k, "big")


def icbrt(x):
    """The largest r with r^3 <= x."""
    lo, hi = 0, 1 << (x.bit_length() // 3 + 2)
    while lo < hi:
        mid = (lo + hi + 1) // 2
        if mid ** 3 <= x:
            lo = mid
        else:
            hi = mid - 1
    return lo


def forgery(n, hname, msg):
    """Bleichenbacher's forgery for e = 3: s with s^3 = 00 01 FF 00 DigestInfo digest garbage."""
    k = (n.bit_length() + 7) // 8
    head = b"\x00\x01\xff\x00" + PREFIX[hname] + hashlib.new(hname, msg).digest()
    low = int.from_bytes(head + b"\x00" * (k - len(head)), "big")
    s = icbrt(low) + 1
    cube = s ** 3
    assert cube < n and cube.to_bytes(k, "big").startswith(head)
    return s.to_bytes(k, "big")


def main():
    rng = random.Random(20261220)
    lines = [
        "# Made by stack/crypto/make_rsa_vectors.py (fixed seed). key BITS MODULUS EXPONENT; then",
        "# pkcs1 HASH MESSAGE SIGNATURE and pss HASH SALT MESSAGE SIGNATURE, all hex; a forgery for exponent 3;",
        "# and pss_high_bit, pss_trailer, pss_separator: PSS signatures with one thing wrong, to be refused.",
    ]
    for bits, e in [(2048, 3), (2049, 65537), (2055, 17), (3072, 4294967295), (4096, 65537), (4093, 3)]:
        n, d = make_key(bits, e, rng)
        assert pow(pow(12345, e, n), d, n) == 12345
        lines.append("key %d %x %x" % (bits, n, e))
        if (bits, e) == (2048, 3):
            lines.append("forged sha256 %s %s" % (MESSAGE.hex(), forgery(n, "sha256", MESSAGE).hex()))
        for h in ("sha256", "sha384", "sha512"):
            lines.append("pkcs1 %s %s %s" % (h, MESSAGE.hex(), pkcs1(n, d, h, MESSAGE).hex()))
            hl = hashlib.new(h).digest_size
            for salt in (hl, 0, 7):
                lines.append("pss %s %d %s %s" % (h, salt, MESSAGE.hex(), pss(n, d, h, salt, MESSAGE, rng).hex()))
            for damage in ("high_bit", "trailer", "separator"):
                damaged = pss(n, d, h, hl, MESSAGE, rng, damage)
                if damaged:
                    lines.append("pss_%s %s %d %s %s" % (damage, h, hl, MESSAGE.hex(), damaged.hex()))
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "src", "testdata", "rsa_made.txt")
    with open(path, "w", newline="\n") as f:
        f.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
