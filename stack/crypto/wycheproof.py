#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Converts Wycheproof test vectors into the line files that `stack/crypto` tests read.

    python3 -I wycheproof.py DIR              # the small files in src/testdata/wycheproof/
    python3 -I wycheproof.py DIR --all OUT    # every case, into OUT (not committed; the
                                              # ignored tests read it from WYCHEPROOF_DIR)

DIR holds `testvectors_v1/*.json` of https://github.com/C2SP/wycheproof, downloaded by the
caller, for example from `https://raw.githubusercontent.com/C2SP/wycheproof/COMMIT/testvectors_v1/NAME`.
The JSON is data from outside: it is only parsed here, never run. Use `python3 -I`.

Wycheproof is Apache-2.0 (https://github.com/C2SP/wycheproof/blob/main/LICENSE). The line
files are changed copies of its data: converted to lines, with the modulus written without its
sign byte, and, in the small files, cut to every `acceptable` case and the first `PER_FLAG`
cases of each result and set of flags.
"""
import json
import os
import sys

COMMIT = "cb2308fa39a7451e03405ef4796d62dc9924d82d"
PER_FLAG = 3
URL = "https://github.com/C2SP/wycheproof/blob/%s/testvectors_v1/%s"

# (output file, kind, [source files]) for the small files
SMALL = [
    ("rsa_pkcs1_v15.txt", "pkcs1", [
        "rsa_signature_2048_sha256_test.json", "rsa_signature_3072_sha384_test.json", "rsa_signature_4096_sha512_test.json"]),
    ("rsa_pss.txt", "pss", [
        "rsa_pss_2048_sha256_mgf1_32_test.json", "rsa_pss_2048_sha384_mgf1_48_test.json", "rsa_pss_4096_sha512_mgf1_64_test.json"]),
    ("ecdsa_p384.txt", "ecdsa", ["ecdsa_secp384r1_sha256_test.json", "ecdsa_secp384r1_sha384_test.json", "ecdsa_secp384r1_sha512_test.json"]),
]
ALL_PKCS1 = ["rsa_signature_%d_sha%d_test.json" % (b, h) for b in (2048, 3072, 4096) for h in (256, 384, 512)]
# An `ecdsa` group line is `group ecdsa HASH 04||x||y` (the key as SEC 1 writes it).
ALL_ECDSA = ["ecdsa_secp384r1_sha256_test.json", "ecdsa_secp384r1_sha384_test.json", "ecdsa_secp384r1_sha512_test.json"]
ALL_PSS = ["rsa_pss_2048_sha256_mgf1_32_test.json", "rsa_pss_2048_sha384_mgf1_48_test.json", "rsa_pss_3072_sha256_mgf1_32_test.json",
           "rsa_pss_4096_sha256_mgf1_32_test.json", "rsa_pss_4096_sha384_mgf1_48_test.json", "rsa_pss_4096_sha512_mgf1_64_test.json"]


def strip_sign(hex_modulus):
    return hex_modulus[2:] if hex_modulus.startswith("00") else hex_modulus


def convert(directory, kind, names, keep_all):
    out = []
    for name in names:
        data = json.load(open(os.path.join(directory, name), encoding="utf8"))
        out.append("# from %s" % (URL % (COMMIT, name)))
        for group in data["testGroups"]:
            key = group["publicKey"]
            head = "group %s %s " % (kind, group["sha"])
            if kind == "ecdsa":
                assert key["curve"] == "secp384r1", name
                out.append(head + key["uncompressed"])
                head = None
            if head is None:
                pass
            elif kind == "pss":
                assert group["mgf"] == "MGF1" and group["mgfSha"] == group["sha"], name
                head += "%d " % int(group["sLen"])
            if head is not None:
                out.append(head + "%s %s" % (strip_sign(key["modulus"]), key["publicExponent"].lstrip("0") or "0"))
            seen = {}
            for t in group["tests"]:
                if t["result"] != "acceptable" and not keep_all:
                    kinds = t["result"] + " " + ",".join(sorted(t["flags"]))
                    seen[kinds] = seen.get(kinds, 0) + 1
                    if seen[kinds] > PER_FLAG:
                        continue
                out.append("case %d %s %s %s %s" % (
                    t["tcId"], t["result"], ",".join(t["flags"]) or "-", t["msg"] or "-", t["sig"] or "-"))
    return out


def main():
    args = sys.argv[1:]
    if not args:
        sys.exit(__doc__)
    directory = args[0]
    here = os.path.dirname(os.path.abspath(__file__))
    header = [
        "# Wycheproof test vectors, https://github.com/C2SP/wycheproof, commit %s" % COMMIT,
        "# License: Apache-2.0, https://github.com/C2SP/wycheproof/blob/%s/LICENSE" % COMMIT,
        "# Changed: converted to lines by stack/crypto/wycheproof.py, modulus without its sign byte;",
        "# %s" % ("every case." if "--all" in args else "every acceptable case and the first %d cases of each result and set of flags." % PER_FLAG),
        "# group KIND HASH [SALT] MODULUS EXPONENT, then: case ID RESULT FLAGS MESSAGE SIGNATURE (all hex; - is empty)",
    ]
    if "--all" in args:
        dest = args[args.index("--all") + 1]
        os.makedirs(dest, exist_ok=True)
        for fname, kind, names in (("rsa_pkcs1_v15.txt", "pkcs1", ALL_PKCS1), ("rsa_pss.txt", "pss", ALL_PSS),
                                    ("ecdsa_p384.txt", "ecdsa", ALL_ECDSA)):
            with open(os.path.join(dest, fname), "w", newline="\n") as f:
                f.write("\n".join(header + convert(directory, kind, names, True)) + "\n")
    else:
        dest = os.path.join(here, "src", "testdata", "wycheproof")
        for fname, kind, names in SMALL:
            with open(os.path.join(dest, fname), "w", newline="\n") as f:
                f.write("\n".join(header + convert(directory, kind, names, False)) + "\n")


if __name__ == "__main__":
    main()
