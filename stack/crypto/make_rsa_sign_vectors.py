#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Makes src/testdata/rsa_sign.txt: RSA private keys and the PKCS#1 v1.5 signatures that OpenSSL makes
with them. Such a signature has nothing random in it, so ours must be the same bytes.

    python3 -I make_rsa_sign_vectors.py

It needs the `openssl` program. Every run makes new keys. They are for the test: they are not
secret, and nothing may use them for anything else.
"""
import os
import subprocess
import tempfile

MESSAGE = b"a message that the test signs"


def openssl(*args, given=None):
    return subprocess.run(["openssl", *args], input=given, stdout=subprocess.PIPE, check=True).stdout


def integers(der):
    """The INTEGERs of one SEQUENCE (RSAPrivateKey, RFC 8017 appendix A.1.2)."""
    def element(at):
        length, at = der[at + 1], at + 2
        if length >= 0x80:
            count = length - 0x80
            length, at = int.from_bytes(der[at:at + count], "big"), at + count
        return at, at + length
    at, end = element(0)
    found = []
    while at < end:
        start, at = element(at)
        found.append(int.from_bytes(der[start:at], "big"))
    return found


def main():
    version = openssl("version").decode().split()[1]
    lines = [
        f"# Made by stack/crypto/make_rsa_sign_vectors.py with OpenSSL {version}. key BITS MODULUS EXPONENT PRIVATE;",
        "# then its signatures of the test's message: sign HASH SIGNATURE. Throwaway keys, not secret.",
    ]
    with tempfile.TemporaryDirectory() as folder:
        path = os.path.join(folder, "key.pem")
        for bits in (2048, 2050, 3072, 4096):
            openssl("genpkey", "-quiet", "-algorithm", "RSA", "-pkeyopt", f"rsa_keygen_bits:{bits}", "-out", path)
            _, n, e, d, *_ = integers(openssl("rsa", "-in", path, "-traditional", "-outform", "DER"))
            whole = [f"{x:x}".zfill(len(f"{x:x}") + 1 & ~1) for x in (n, e, d)]
            lines.append(" ".join(["key", str(n.bit_length()), *whole]))
            for name in ("sha256", "sha384", "sha512"):
                lines.append(f"sign {name} {openssl('dgst', '-' + name, '-sign', path, given=MESSAGE).hex()}")
    out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "src", "testdata", "rsa_sign.txt")
    with open(out, "w", encoding="utf-8") as file:
        file.write("\n".join(lines) + "\n")


main()
