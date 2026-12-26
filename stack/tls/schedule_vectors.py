#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Cuts the key schedule values of RFC 8448 (sections 3, 5, 6 and 7: secrets, hashes, finished keys, write keys and
IVs; section 4: how a session is resumed) out of the text of the RFC and writes `src/rfc8448_vectors.rs`. The handshake messages of the same traces are in
`src/rfc8448.rs`, made by `vectors.py`.

    schedule_vectors.py RFC8448.txt            # check: src/rfc8448_vectors.rs is what the text gives
    schedule_vectors.py RFC8448.txt --write    # write it

The text is read from a file that you downloaded (https://www.rfc-editor.org/rfc/rfc8448.txt); nothing is fetched.
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "src", "rfc8448_vectors.rs")
TRACES = ((3, "simple 1-RTT"), (5, "HelloRetryRequest"), (6, "client authentication"), (7, "compatibility mode"))
FIELDS = (
    ("ecdhe", 'extract secret "handshake"', "IKM"),
    ("early", 'extract secret "early"', "secret"),
    ("derived_for_handshake", "derive secret for handshake", "expanded"),
    ("handshake", 'extract secret "handshake"', "secret"),
    ("client_handshake_traffic", 'derive secret "tls13 c hs traffic"', "expanded"),
    ("server_handshake_traffic", 'derive secret "tls13 s hs traffic"', "expanded"),
    ("derived_for_main", "derive secret for master", "expanded"),
    ("main", 'extract secret "master"', "secret"),
    ("client_application_traffic", 'derive secret "tls13 c ap traffic"', "expanded"),
    ("server_application_traffic", 'derive secret "tls13 s ap traffic"', "expanded"),
    ("hash_to_server_hello", 'derive secret "tls13 c hs traffic"', "hash"),
    ("hash_to_server_finished", 'derive secret "tls13 c ap traffic"', "hash"),
)
KEYS = (
    ("server", "derive write traffic keys for handshake data", "server handshake"),
    ("server", "derive write traffic keys for application data", "server application"),
    ("client", "derive write traffic keys for application data", "client application"),
)
# Resumption: (name, section, role, title, field). The ticket is made at the end of section 3 and used in section 4.
RESUMED = (
    ("hash_to_client_finished", 3, "client", 'derive secret "tls13 res master"', "hash"),
    ("resumption", 3, "client", 'derive secret "tls13 res master"', "expanded"),
    ("nonce", 3, "server", 'generate resumption secret "tls13 resumption"', "hash"),
    ("psk", 3, "server", 'generate resumption secret "tls13 resumption"', "expanded"),
    ("early", 4, "client", 'extract secret "early"', "secret"),
    ("binder_hash", 4, "client", "calculate PSK binder", "binder hash"),
    ("binder_key", 4, "client", "calculate PSK binder", "PRK"),
    ("binder_finished_key", 4, "client", "calculate PSK binder", "expanded"),
    ("binder", 4, "client", "calculate PSK binder", "finished"),
    ("derived_for_handshake", 4, "server", "derive secret for handshake", "expanded"),
    ("ecdhe", 4, "server", 'extract secret "handshake"', "IKM"),
    ("handshake", 4, "server", 'extract secret "handshake"', "secret"),
    ("hash_to_server_hello", 4, "server", 'derive secret "tls13 c hs traffic"', "hash"),
    ("client_handshake_traffic", 4, "server", 'derive secret "tls13 c hs traffic"', "expanded"),
    ("server_handshake_traffic", 4, "server", 'derive secret "tls13 s hs traffic"', "expanded"),
    ("main", 4, "server", 'extract secret "master"', "secret"),
)


def read_text(path):
    lines = []
    for line in open(path, encoding="utf8").read().split("\n"):
        if line.startswith("Thomson ") or line.startswith("RFC 8448 ") or line.strip() == "":
            continue
        lines.append(line)
    return "\n".join(lines)


def section(text, n):
    heads = [(m.start(), m.group(1)) for m in re.finditer(r"^(\d+)\.  [A-Z]", text, re.M)]
    for i, (pos, num) in enumerate(heads):
        if num == str(n):
            return text[pos:heads[i + 1][0] if i + 1 < len(heads) else len(text)]
    raise KeyError(n)


def blocks(sec):
    """(role, title, fields) of each "{client}" or "{server}" block; a field is (name, hex) when it is hex."""
    out = []
    parts = re.split(r"^   \{(client|server)\}  ", sec, flags=re.M)
    for i in range(1, len(parts), 2):
        role, body = parts[i], parts[i + 1]
        title, _, rest = body.partition(":\n")
        fields = []
        for m in re.finditer(r"^      (\S[^:\n]*?):  ((?:.*)(?:\n         .*)*)", rest, re.M):
            toks = m.group(2).split()
            if toks and all(re.fullmatch(r"[0-9a-f]{2}", t) for t in toks):
                fields.append((re.sub(r" \(\d+ octets\)", "", m.group(1)), "".join(toks)))
        out.append((role, title.replace("\n", " ").strip(), fields))
    return out


def get(bl, role, title, field):
    return [dict(f)[field] for r, t, f in bl if r == role and t.startswith(title) and field in dict(f)][0]


def trace(n, name, bl):
    out = ["pub const TRACE_%d: Trace = Trace {" % n, '    name: "%s",' % name, "    section: %d," % n]
    for field, title, key in FIELDS:
        out.append('    %s: "%s",' % (field, get(bl, "server", title, key)))
    fin_server = [f for r, t, f in bl if r == "server" and t.startswith("calculate finished")][0]
    fin_client = [f for r, t, f in bl if r == "client" and t.startswith("calculate finished") and len(f) > 2][0]
    for who, fin in (("server", fin_server), ("client", fin_client)):
        out.append('    %s_finished_key: "%s",' % (who, dict(fin)["expanded"]))
        out.append('    %s_verify_data: "%s",' % (who, dict(fin)["finished"]))
    out.append("    keys: &[")
    for role, title, label in KEYS:
        for r, t, f in bl:
            if r == role and t.startswith(title) and f:
                d = dict(f)
                out.append("        (")
                for value in (label, d["PRK"], d["key expanded"], d["iv expanded"]):
                    out.append('            "%s",' % value)
                out.append("        ),")
                break
    out += ["    ],", "};"]
    return out


def generate(text):
    out = [
        "// Generated by `schedule_vectors.py` from the text of RFC 8448. Do not edit.",
        "// Copyright 2026 Open Rattle contributors",
        "// SPDX-License-Identifier: Apache-2.0",
        "",
        "//! The values of the key schedule of RFC 8448 (the traces of TLS 1.3): sections 3, 5, 6 and 7, and of the",
        "//! resumption in section 4. All lowercase hex. The handshake messages of the same traces are in `rfc8448.rs`.",
        "",
        "pub struct Trace {",
        "    pub name: &'static str,",
        "    /// The section of RFC 8448: the messages are the handshake items of that section in `rfc8448.rs`.",
        "    pub section: u32,",
    ]
    out += ["    pub %s: &'static str," % f for f, _, _ in FIELDS]
    for who in ("server", "client"):
        out += ["    pub %s_finished_key: &'static str," % who, "    pub %s_verify_data: &'static str," % who]
    out += [
        "    /// (name, traffic secret, write key of 16 bytes, write IV of 12 bytes): the AES-128-GCM keys of the RFC.",
        "    pub keys: &'static [(&'static str, &'static str, &'static str, &'static str)],",
        "}",
    ]
    for n, name in TRACES:
        out += ["", *trace(n, name, blocks(section(text, n)))]
    out += ["", "/// How the session of section 3 is resumed in section 4: from its ticket to the main secret.", "pub struct Resumed {"]
    out += ["    pub %s: &'static str," % name for name, *_ in RESUMED]
    out += ["}", "", "pub const TRACE_4: Resumed = Resumed {"]
    out += ['    %s: "%s",' % (f, get(blocks(section(text, n)), role, title, key)) for f, n, role, title, key in RESUMED]
    out += ["};"]
    return "\n".join(out) + "\n"


def main():
    args = [a for a in sys.argv[1:] if a != "--write"]
    if len(args) != 1:
        sys.exit(__doc__)
    want = generate(read_text(args[0]))
    if "--write" in sys.argv:
        with open(OUT, "w", newline="\n") as f:
            f.write(want)
        print("wrote", OUT)
        return
    have = open(OUT, newline="").read()
    if have != want:
        sys.exit("src/rfc8448_vectors.rs is not what the text gives; run with --write")
    print("src/rfc8448_vectors.rs matches the text of RFC 8448")


if __name__ == "__main__":
    main()
