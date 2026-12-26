#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""The package index: its record format, the record builder and rules V1 to V6 of the validator.

This is steps 1 and 3 of rfcs/0554-package-index.md (section 2, "What the validator does"). `check` reads two folders, the
index as it is on `main` (OLD) and the index with a pull request applied (NEW), and says whether the change may merge
(V1 to V3). It never touches the network, never runs a subprocess, and reads only the folders it is given (and never
follows a symbolic link). `archive` is V4 to V6, for the archive of one record: `check_archive` reads a zip from its bytes
and never extracts it, and `Download` fetches one, with the network behind two functions that it is given. `bazel query`
(V7) is not here.

Today nothing calls this program (no workflow does). It will decide what a bot merges, so every refusal has a stable code (`--explain`
prints them all with the rule that gives each) and hostile input is refused with a reason and never ends in a traceback.

  crate_index.py check OLD NEW --author ID [--approved ID]... [--approved-login ID=LOGIN]... [--recent-new-names N]
                          [--author-login LOGIN] [--json]
      V1 to V3 for one pull request, and the host of V4 and `requires` for a new version. OLD and NEW are index
      folders. ID is the numeric GitHub id of the pull request's author. --approved lists the ids of the accounts that
      approved it (an `owners` record that adds an account needs that account's approval), and --approved-login the
      login that GitHub gave each of them (the added account's `login` has to be that one). --recent-new-names is how
      many new names this account added in the last 24 hours and has open (the bot counts them from the index's
      history and its open pull requests); it is required when the change adds a new name.
  crate_index.py lint INDEX
      Check a whole index folder on its own: every package file, the names, and the names against each other.
  crate_index.py build MANIFEST --url URL --sha256 HEX --size BYTES --license SPDX [--description TEXT]
                                   [--repository URL]
      Print the index line (with its final newline) of the version that the archive's manifest describes.
  crate_index.py archive NAME RECORD (--file ZIP | --download --index MAIN) [--number N --head SHA] [--json]
      V4 to V6 for one `version` record of the package NAME (RECORD is a file with its one line). With --file the
      archive is that file and nothing touches the network. With --download the archive is fetched from the record's
      `url` with the rules of V4, from this machine, at the hosts of MAIN/hosts.txt (MAIN is the index folder as it is on
      `main`). It checks the length and hash, the zip, and that the record is the one made from the manifest inside.
      With --json the object has `number` and `head` (the two options, passed on, or null), `archive_sha256` (the hash of
      the bytes that were read, or null if none were) and the verdict's `status`, `code`, `rule` and `detail`. The bot's
      `validate` and a later `recheck` job run this one command and compare these four.
  crate_index.py --explain
      Print every reason code of V1 to V3 and the builder with its rule and its words. --explain-archive: those of V4 to V6.

One line of text says the verdict: `ok: ...`, `refuse CODE: ...` or `hold CODE: ...` (a maintainer must look), or one
JSON object with --json. The exit code is the same, and a workflow merges only on 0:

  0  the change is valid           1  refused           2  held for a maintainer
  3  the arguments or the folders cannot be read (no verdict)           4  a bug in this program (no verdict)

A reason names the file and the line or field, and is one line of ASCII. Text that came from the input is in it
only as a quoted JSON string, cut short, with every backtick escaped. It is still a stranger's text: whoever shows a
reason to people shows it in a fenced code block, which that text cannot close, so nothing in it is read as markup.

Standard library only (`socket`, `ssl` and `threading` are imported by the two functions of the real network, and nowhere
else). Python 3.13 and 3.14. The vectors in crate_index_vectors/ are the specification as data: any other implementation of the format (`stack/cargo-rattle`, the website builder) passes the same files.
"""
import argparse
import bisect
import hashlib
import ipaddress
import json
import os
import re
import stat
import struct
import sys
import time
import zlib

# Limits. The record and file limits are the RFC's (section 1); the rest are this program's own, to keep a hostile
# input small.
MOST_RECORD = 4096  # bytes of one line, without its newline
MOST_FILE = 1 << 20  # bytes of a package file
MOST_ARCHIVE = 32 << 20  # `size` of a version: the largest archive (crates.bzl `_MOST_BYTES`)
LEAST_ARCHIVE = 22  # the smallest zip there is: an end-of-directory record and nothing else
MOST_TEXT = 280  # characters of a description or a yank reason
MOST_URL = 1024  # characters of a url or repository
MOST_LICENSE = 128  # characters of an SPDX expression
MOST_ID = (1 << 53) - 1  # the largest GitHub id (a JSON number that every reader keeps exact)
MOST_DEPTH = 6  # nesting of a record: the deepest legal one (owners) has 3
MOST_DIGITS = 18  # digits of a JSON integer
MOST_TREE_FILES = 2_000_000  # files in one folder tree
MOST_TREE_DEPTH = 8  # folders deep in a tree
MOST_MANIFEST = 1 << 20  # bytes of a manifest that `build` reads
MOST_MANIFEST_DEPTH = 16
MOST_NEW_NAMES = 3  # new names an account may add in 24 hours (V2), counting its open pull requests
MOST_REQUIRES = 32  # names in `requires`: each one is a file that the validator reads
SHORTEST_NAME, LONGEST_NAME = 3, 32  # V2, in the index only

# Every code: (rule, status, words). A reason says more (the file, the line, the field); the code and the rule are
# fixed. The test checks that this table, the code and the vectors agree.
CODES = {
    # The file and its lines (V1: "Each line is JSON without duplicate keys, with exactly the keys above").
    "file-size": ("V1", "refuse", "a package file is larger than 1 MiB"),
    "file-empty": ("V1", "refuse", "a package file has no bytes"),
    "bom": ("V1", "refuse", "a byte order mark: the file is UTF-8 with none"),
    "utf8": ("V1", "refuse", "bytes that are not UTF-8"),
    "crlf": ("V1", "refuse", "a carriage return: lines end in \\n alone"),
    "final-newline": ("V1", "refuse", "the file does not end in a newline"),
    "blank-line": ("V1", "refuse", "an empty line"),
    "record-size": ("V1", "refuse", "a record is longer than 4 KiB"),
    "json-syntax": ("V1", "refuse", "a line is not JSON"),
    "json-trailing": ("V1", "refuse", "data follows the JSON value on its line"),
    "json-depth": ("V1", "refuse", "JSON nested too deeply"),
    "json-duplicate-key": ("V1", "refuse", "an object has one key twice"),
    "json-constant": ("V1", "refuse", "NaN, Infinity or -Infinity"),
    "json-number": ("V1", "refuse", "a number that is not a whole number of at most 18 digits"),
    "not-object": ("V1", "refuse", "a record is not a JSON object"),
    "record-type": ("V1", "refuse", "`t` is missing or is not owners, version, yank or unyank"),
    "key-unknown": ("V1", "refuse", "a key that the record type does not have"),
    "key-missing": ("V1", "refuse", "a key that the record type needs"),
    "key-order": ("V1", "refuse", "the keys are not in the order of the RFC's table"),
    "field-type": ("V1", "refuse", "a field has the wrong JSON type"),
    "vers-form": ("V1", "refuse", "a version is not three numbers without leading zeros"),
    "sha256-form": ("V1", "refuse", "a hash is not 64 lowercase hex digits"),
    "url-form": ("V1", "refuse", "a url or repository is not a plain https:// URL: a lowercase host name, no port, query or fragment, only the characters of the RFC"),
    "size-range": ("V1", "refuse", "`size` is not from 22 to 33554432"),
    "crates-form": ("V1", "refuse", "`crates` is not the sorted names of crates of this package"),
    "requires-form": ("V1", "refuse", "`requires` is not an object of at most 32 names and versions, sorted by name"),
    "text-form": ("V1", "refuse", "text that is empty, too long, padded, or has control or invisible characters"),
    "license-form": ("V1", "refuse", "`license` is not an SPDX expression"),
    "owners-form": ("V1", "refuse", "an `owners` entry that is not a numeric id and a login, or names an account twice"),
    "owners-empty": ("V1", "refuse", "an `owners` record with no owner in it"),
    "not-canonical": ("V1", "refuse", "a line is valid JSON but is not the compact form that the builder writes"),
    "first-record": ("V1", "refuse", "the first line of a file is not an `owners` record"),
    "version-duplicate": ("V1", "refuse", "a version has two records"),
    "yank-unknown": ("V1", "refuse", "a yank or unyank names a version that has no record before it"),
    "yank-state": ("V1", "refuse", "a yank of a yanked version, or an unyank of one that is not yanked"),
    # The change (V1).
    "tree-special": ("V1", "refuse", "a link or another file that is not a plain file"),
    "tree-limit": ("V1", "refuse", "a folder tree with too many files, or too deep"),
    "no-change": ("V1", "refuse", "nothing changed"),
    "change-count": ("V1", "refuse", "more than one file changed"),
    "path-form": ("V1", "refuse", "the changed file is not packages/XX/NAME.json with XX the first two letters of NAME"),
    "file-deleted": ("V1", "refuse", "the change deletes a file"),
    "file-mode": ("V1", "refuse", "the change only alters a file's executable bit"),
    "not-append": ("V1", "refuse", "the file after the change does not begin with the exact bytes of the file before"),
    "lines-combo": ("V1", "refuse", "the added lines are not one allowed set of records"),
    # The name (V2).
    "name-form": ("V2", "refuse", "a name is not 3 to 32 lowercase letters and digits starting with a letter"),
    "name-reserved": ("V2", "refuse", "a name in reserved.txt, or a device name of Windows"),
    "name-confusable": ("V2", "refuse", "a name whose confusable key is another name's"),
    "name-near": ("V2", "hold", "a name one edit away from another name"),
    "name-rate": ("V2", "refuse", "an account that added three new names in 24 hours adds another"),
    "reserved-invalid": ("V2", "refuse", "reserved.txt is missing or is not one name per line"),
    # The owner (V3).
    "owner-author": ("V3", "refuse", "the author is not an owner (for a new name: not the one owner)"),
    "owners-same": ("V3", "refuse", "an `owners` record that changes nothing"),
    "owners-login": ("V3", "refuse", "an `owners` record that changes the login of an owner who stays"),
    "login-github": ("V3", "refuse", "an added owner whose login is not the one that GitHub gave the bot for that account"),
    "owners-approval": ("V3", "hold", "an added owner who has not approved the pull request"),
    "owners-remove": ("V3", "hold", "an owner other than the author is removed"),
    # What a version asks of the rest of the index (V3 for `requires`, V4 for the host: the parts of them that need no network).
    "requires-unknown": ("V3", "refuse", "a `requires` that names a package or a version that the index does not have"),
    "requires-yanked": ("V3", "refuse", "a `requires` that names a version that is yanked"),
    "hosts-invalid": ("V4", "refuse", "hosts.txt is missing or is not one lowercase host name per line"),
    "url-host": ("V4", "refuse", "the host of `url` is not in hosts.txt"),
    # The builder (section 1: "The validator builds the record from [the manifest]").
    "manifest-form": ("build", "refuse", "a manifest that is not an object of the keys crates.bzl takes"),
    "manifest-name": ("build", "refuse", "the name in the manifest is not a name of the index"),
    "rattle-form": ("build", "refuse", "`rattle` is not a commit of 40 or 64 lowercase hex digits"),
}

# The exit code of each verdict (the module's docstring has the others).
STATUS_EXIT = {"ok": 0, "refuse": 1, "hold": 2}
EXIT_UNREADABLE, EXIT_BUG = 3, 4

OWNERS_KEYS = ["t", "github"]
VERSION_KEYS = ["t", "vers", "url", "sha256", "size", "crates", "requires", "rattle", "description", "license", "repository"]
VERSION_REQUIRED = ["t", "vers", "url", "sha256", "size", "crates", "requires", "license"]
YANK_KEYS = ["t", "vers", "reason"]
UNYANK_KEYS = ["t", "vers"]

# `[0-9]`, never `\d`, which takes other scripts' digits. A number has at most 9 digits: well inside Starlark's range.
_NUMBER = r"(?:0|[1-9][0-9]{0,8})"
_VERS = re.compile(r"%s(?:\.%s){2}" % (_NUMBER, _NUMBER))
_SHA256 = re.compile(r"[0-9a-f]{64}")
_NAME = re.compile(r"[a-z][a-z0-9]*")
_LOGIN = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]{0,38}")
_COMMIT = re.compile(r"(?:[0-9a-f]{40}|[0-9a-f]{64})")
_CRATE_TAIL = re.compile(r"[a-z0-9_]*")
# A URL of the index: https, a lowercase host, no port (it is 443), no user name, query or fragment, and a path of the
# unreserved characters of RFC 3986 and `/`, with `%XX` for any other byte. One spelling for one URL.
_URL = re.compile(r"https://([a-z0-9.-]+)((?:/[A-Za-z0-9._~%-]*)*)")
_ESCAPE = re.compile(r"%([0-9A-F]{2})")
_UNRESERVED = frozenset(b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")
_PACKAGE_PATH = re.compile(r"packages/([^/]*)/([^/]*)")
# Characters that no text of a record may have: controls, format controls (zero width, direction), line and
# paragraph separators, surrogates, private use, tags and non-characters. Listed by range, not by Unicode category,
# so that a newer Python gives the same verdict.
# Besides those: spaces that are not U+0020 (no-break, en, em, ideographic and the others), the fillers that draw nothing
# (Hangul, braille blank, Khmer), the combining grapheme joiner, and the variation selectors that carry hidden data.
_BAD_TEXT = re.compile(
    "[\u0000-\u001f\u007f-\u00a0\u00ad\u034f\u061c\u115f\u1160\u1680\u17b4\u17b5\u180b-\u180f\u2000-\u200f\u2028-\u202f"
    "\u205f-\u206f\u2800\u3000\u3164\ufe00-\ufe0f\ufeff\uffa0\ufff9-\ufffb"
    "\ud800-\udfff\ue000-\uf8ff\ufdd0-\ufdef\U000e0000-\U000e01ef\U000f0000-\U0010ffff"
    + "".join(chr(plane * 0x10000 + low) for plane in range(17) for low in (0xfffe, 0xffff)) + "]"
)
# Names that Windows cannot have as a file name, with or without an extension.
_WINDOWS_DEVICES = frozenset(["con", "prn", "aux", "nul"] + ["com%d" % n for n in range(10)] + ["lpt%d" % n for n in range(10)])
_ALPHABET = "abcdefghijklmnopqrstuvwxyz0123456789"
# The names that Windows opens as a device in any folder, with or without an extension (`con.txt`, and `con .txt`, since a
# space before the dot is dropped). `conin$` and `conout$` are the console's input and output.
_WINDOWS_FILE_DEVICES = _WINDOWS_DEVICES | frozenset(["conin$", "conout$"])
# Characters that Windows has no file name with (the backslash and the controls are refused before), and the names of files
# that `crates.bzl` refuses (`_BUILD_FILES`, in lowercase).
_WINDOWS_CHARACTERS = re.compile(r'[<>:"|?*]')
_BAZEL_FILES = frozenset(["build", "build.bazel", "module.bazel", "repo.bazel", "workspace", "workspace.bazel"])


class Stop(Exception):
    """A verdict that is not `ok`: a code of CODES and the words that name the file, line or field."""

    def __init__(self, status, code, detail):
        super().__init__(code, detail)
        self.status, self.code, self.detail = status, code, detail


def refuse(code, detail):
    return Stop("refuse", code, detail)


def hold(code, detail):
    return Stop("hold", code, detail)


def q(value, limit=48):
    """Text from the input as a quoted JSON string, cut short, with every non-ASCII character and every backtick
    escaped. The backtick is escaped so that the text cannot close a fenced code block that a reason is shown in."""
    text = value if isinstance(value, str) else repr(value)
    cut = text[:limit]
    return json.dumps(cut).replace("`", "\\u0060") + ("..." if len(text) > limit else "")


# ---------------------------------------------------------------------------------------------------------------------
# JSON, read strictly.


class _Bad(Exception):
    def __init__(self, code, detail):
        super().__init__(code, detail)
        self.code, self.detail = code, detail


def _pairs(items):
    found = {}
    for key, value in items:
        if key in found:
            raise _Bad("json-duplicate-key", "the key %s is there twice" % q(key))
        found[key] = value
    return found


def _no_float(text):
    raise _Bad("json-number", "the number %s is not a whole number" % q(text))


def _whole(text):
    if len(text.lstrip("-")) > MOST_DIGITS:
        raise _Bad("json-number", "the number %s has more than %d digits" % (q(text), MOST_DIGITS))
    return int(text)


def _no_constant(text):
    raise _Bad("json-constant", "%s is not a number" % q(text))


_DECODER = json.JSONDecoder(object_pairs_hook=_pairs, parse_float=_no_float, parse_int=_whole, parse_constant=_no_constant)


def _deepest(text):
    """How deeply brackets nest in a JSON text, not counting those inside strings."""
    depth = deepest = 0
    in_string = escaped = False
    for char in text:
        if in_string:
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == '"':
                in_string = False
        elif char == '"':
            in_string = True
        elif char in "[{":
            depth += 1
            deepest = max(deepest, depth)
        elif char in "]}":
            depth -= 1
    return deepest


def loads(text, most_depth=MOST_DEPTH):
    """The one JSON value that `text` is. Duplicate keys, NaN, floats, huge numbers, deep nesting and any data after
    the value raise `_Bad` with the code that says which."""
    if _deepest(text) > most_depth:
        raise _Bad("json-depth", "the JSON nests more than %d levels" % most_depth)
    try:
        value, end = _DECODER.raw_decode(text)
    except RecursionError:
        raise _Bad("json-depth", "the JSON nests too deeply") from None
    except ValueError as error:
        raise _Bad("json-syntax", "this is not JSON: %s at character %d" % (error.msg, error.pos + 1)) from None
    if end != len(text):
        raise _Bad("json-trailing", "data follows the JSON value, from character %d" % (end + 1))
    return value


def dumps(record):
    """A record as the RFC writes it: `json.dumps(record, separators=(",", ":"), ensure_ascii=False)`."""
    return json.dumps(record, separators=(",", ":"), ensure_ascii=False)


# ---------------------------------------------------------------------------------------------------------------------
# The fields of a record.


def _keys(value, order, required, where):
    for key in value:
        if key not in order:
            raise refuse("key-unknown", "%s has the key %s, which a `%s` record does not have" % (where, q(key), value["t"]))
    for key in required:
        if key not in value:
            raise refuse("key-missing", "%s has no `%s`" % (where, key))
    if list(value) != [key for key in order if key in value]:
        raise refuse("key-order", "%s has its keys in the order %s, and the RFC's table has %s" % (
            where, ",".join(q(k) for k in value), ",".join(q(k) for k in order if k in value)))


def _whole_number(value, low, high, code, field, where):
    if type(value) is not int:
        raise refuse("field-type", "%s: `%s` has to be a whole number" % (where, field))
    if not low <= value <= high:
        raise refuse(code, "%s: `%s` is %d, and has to be from %d to %d" % (where, field, value, low, high))
    return value


def _string(value, field, where):
    if type(value) is not str:
        raise refuse("field-type", "%s: `%s` has to be text" % (where, field))
    return value


def _text(value, field, where, least=1, most=MOST_TEXT):
    text = _string(value, field, where)
    if not least <= len(text) <= most:
        raise refuse("text-form", "%s: `%s` has %d characters, and has to have %d to %d" % (where, field, len(text), least, most))
    if _BAD_TEXT.search(text):
        raise refuse("text-form", "%s: `%s` has a control, invisible or private character" % (where, field))
    if text != text.strip():
        raise refuse("text-form", "%s: `%s` starts or ends with a space" % (where, field))
    return text


def _vers(value, field, where):
    text = _string(value, field, where)
    if not _VERS.fullmatch(text):
        raise refuse("vers-form", "%s: `%s` is %s, and has to be three numbers without leading zeros, like \"0.1.0\"" % (where, field, q(text)))
    return text


def _sha256(value, where):
    text = _string(value, "sha256", where)
    if not _SHA256.fullmatch(text):
        raise refuse("sha256-form", "%s: `sha256` has to be 64 lowercase hex digits, not %s" % (where, q(text)))
    return text


def _url(value, field, where):
    text = _string(value, field, where)
    problem = _url_problem(text)
    if problem:
        raise refuse("url-form", "%s: `%s` %s: %s" % (where, field, problem, q(text)))
    return text


def _url_problem(text):
    """Why this is not a URL that the index takes, or None. Only its form: whether the host is safe to fetch is V4."""
    if len(text) > MOST_URL:
        return "is longer than %d characters" % MOST_URL
    found = _URL.fullmatch(text)
    if not found:
        return "has to be https:// and a lowercase host, with no port, user name, query or fragment, and a path of letters, digits, `-._~` and `/`"
    host, path = found.groups()
    labels = host.split(".")
    if len(labels) < 2 or any(not it or len(it) > 63 or it[0] == "-" or it[-1] == "-" for it in labels) or len(host) > 253:
        return "has a host that is not a domain name with a dot in it"
    if not labels[-1][0].isalpha():
        return "has a host that looks like an IP address"
    if path:
        if len(_ESCAPE.findall(path)) != path.count("%"):
            return "has a `%` that is not followed by two upper case hex digits"
        for digits in _ESCAPE.findall(path):
            byte = int(digits, 16)
            if byte in _UNRESERVED or byte in (0x2f, 0x5c) or byte < 0x20 or byte == 0x7f:
                return "has the escape %%%s, which stands for a character that is written as it is, or for `/`, `\\` or a control" % digits
        parts = path.split("/")[1:]
        if any(not it for it in parts[:-1]) or any(it in (".", "..") for it in parts):
            return "has a path with an empty, `.` or `..` part"
    return None


def _license(value, where):
    text = _string(value, "license", where)
    if not 1 <= len(text) <= MOST_LICENSE or not _spdx(text):
        raise refuse("license-form", "%s: `license` is %s, and has to be an SPDX expression like \"Apache-2.0 OR MIT\"" % (where, q(text)))
    return text


def _spdx(text):
    """Whether `text` has the form of an SPDX license expression: ids, `+`, `WITH`, `AND`, `OR`, brackets, single
    spaces. Whether an id is on the SPDX list is not asked: the list changes."""
    tokens = re.findall(r"\(|\)| |[A-Za-z0-9.:+-]+", text)
    if "".join(tokens) != text:
        return False
    words = [it for it in tokens if it != " "]
    rebuilt = ""
    for index, word in enumerate(words):
        if index and words[index - 1] != "(" and word != ")":
            rebuilt += " "
        rebuilt += word
    if rebuilt != text:
        return False
    position = 0
    depth = 0

    def simple():
        nonlocal position
        if position >= len(words) or words[position] in ("(", ")", "AND", "OR", "WITH"):
            return False
        word = words[position]
        position += 1
        if word.startswith("DocumentRef-"):
            reference, _, rest = word.partition(":")
            return bool(re.fullmatch(r"DocumentRef-[A-Za-z0-9.-]+", reference) and re.fullmatch(r"LicenseRef-[A-Za-z0-9.-]+", rest))
        if word.startswith("LicenseRef-"):
            return bool(re.fullmatch(r"LicenseRef-[A-Za-z0-9.-]+", word))
        return bool(re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9.-]*\+?", word))

    def term():
        nonlocal position, depth
        if position < len(words) and words[position] == "(":
            position += 1
            depth += 1
            if depth > 8 or not expression() or position >= len(words) or words[position] != ")":
                return False
            position += 1
            depth -= 1
            return True
        if not simple():
            return False
        if position < len(words) and words[position] == "WITH":
            position += 1
            if position >= len(words) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9.-]*", words[position]) or words[position] in ("AND", "OR"):
                return False
            position += 1
        return True

    def expression():
        nonlocal position
        if not term():
            return False
        while position < len(words) and words[position] in ("AND", "OR"):
            position += 1
            if not term():
                return False
        return True

    return expression() and position == len(words)


def _owners_list(value, where):
    if type(value) is not list:
        raise refuse("field-type", "%s: `github` has to be a list" % where)
    if not value:
        raise refuse("owners-empty", "%s: `github` is empty, and a package needs an owner" % where)
    seen_ids, seen_logins = set(), set()
    for number, entry in enumerate(value, 1):
        here = "%s: entry %d of `github`" % (where, number)
        if type(entry) is not dict:
            raise refuse("owners-form", "%s is not an object" % here)
        if list(entry) != ["id", "login"]:
            raise refuse("owners-form", "%s has the keys %s, and has to have exactly \"id\" and \"login\", in that order" % (
                here, ",".join(q(k) for k in entry)))
        if type(entry["id"]) is not int:
            raise refuse("owners-form", "%s: `id` has to be a whole number" % here)
        _whole_number(entry["id"], 1, MOST_ID, "owners-form", "id", here)
        login = _string(entry["login"], "login", here)
        if not _LOGIN.fullmatch(login):
            raise refuse("owners-form", "%s has the login %s, and a login has 1 to 39 letters, digits, dashes and underscores" % (here, q(login)))
        if entry["id"] in seen_ids or login.lower() in seen_logins:
            raise refuse("owners-form", "%s names an account that is in the list already" % here)
        seen_ids.add(entry["id"])
        seen_logins.add(login.lower())
    return value


def _crate_ok(crate, name):
    """crates.bzl: a crate is named `NAME`, or `NAME_` and more lowercase letters, digits and underscores."""
    return crate == name or (crate.startswith(name + "_") and _CRATE_TAIL.fullmatch(crate[len(name) + 1:]) is not None)


def _crates(value, name, where):
    if type(value) is not list or not value or any(type(it) is not str for it in value):
        raise refuse("crates-form", "%s: `crates` has to be a list of one or more crate names" % where)
    for crate in value:
        if len(crate) > 64 or not _crate_ok(crate, name):
            raise refuse("crates-form", "%s: the crate %s has to be named %s, or %s and more lowercase letters, digits and underscores" % (
                where, q(crate), q(name), q(name + "_")))
    if value != sorted(set(value)):
        raise refuse("crates-form", "%s: `crates` has to be sorted, with no name twice" % where)
    return value


def _requires(value, name, where):
    if type(value) is not dict:
        raise refuse("requires-form", "%s: `requires` has to be an object" % where)
    if len(value) > MOST_REQUIRES:
        raise refuse("requires-form", "%s: `requires` names %d packages, and the most is %d" % (where, len(value), MOST_REQUIRES))
    for key, version in value.items():
        if not _NAME.fullmatch(key) or len(key) > LONGEST_NAME or key == name:
            raise refuse("requires-form", "%s: `requires` has the name %s, and has to name other packages" % (where, q(key)))
        if type(version) is not str or not _VERS.fullmatch(version):
            raise refuse("requires-form", "%s: `requires` asks for %s of %s, and has to ask for a version like \"0.1.0\"" % (where, q(version), q(key)))
    if list(value) != sorted(value):
        raise refuse("requires-form", "%s: `requires` has to be sorted by name" % where)
    return value


def check_record(value, name, where):
    """The record `value` (a parsed line) of the package `name`, or a refusal. It is the same dictionary, since the
    JSON reader has made a new one and key order is part of what is checked."""
    if type(value) is not dict:
        raise refuse("not-object", "%s is not a JSON object" % where)
    kind = value.get("t")
    if list(value)[:1] != ["t"] or type(kind) is not str or kind not in ("owners", "version", "yank", "unyank"):
        raise refuse("record-type", "%s has no `t` first, or has %s, and `t` is one of owners, version, yank and unyank" % (where, q(kind)))
    if kind == "owners":
        _keys(value, OWNERS_KEYS, OWNERS_KEYS, where)
        _owners_list(value["github"], where)
    elif kind == "version":
        _keys(value, VERSION_KEYS, VERSION_REQUIRED, where)
        _vers(value["vers"], "vers", where)
        _url(value["url"], "url", where)
        _sha256(value["sha256"], where)
        _whole_number(value["size"], LEAST_ARCHIVE, MOST_ARCHIVE, "size-range", "size", where)
        _crates(value["crates"], name, where)
        _requires(value["requires"], name, where)
        if "rattle" in value:
            commit = _string(value["rattle"], "rattle", where)
            if not _COMMIT.fullmatch(commit):
                raise refuse("rattle-form", "%s: `rattle` is %s, and has to be a commit of 40 or 64 lowercase hex digits" % (where, q(commit)))
        if "description" in value:
            _text(value["description"], "description", where)
        _license(value["license"], where)
        if "repository" in value:
            _url(value["repository"], "repository", where)
    elif kind == "yank":
        _keys(value, YANK_KEYS, YANK_KEYS, where)
        _vers(value["vers"], "vers", where)
        _text(value["reason"], "reason", where)
    else:
        _keys(value, UNYANK_KEYS, UNYANK_KEYS, where)
        _vers(value["vers"], "vers", where)
    return value


def line_bytes(record):
    """The line of a record, with its newline, as the RFC says the builder writes it."""
    return (dumps(record) + "\n").encode("utf-8")


# ---------------------------------------------------------------------------------------------------------------------
# A package file.


class State:
    """What the lines of a package file say so far."""

    def __init__(self):
        self.records = []  # the validated records, in order
        self.owners = []  # the latest `owners` list
        self.versions = {}  # vers -> its record
        self.yanked = set()

    def add(self, record, where):
        kind = record["t"]
        if not self.records and kind != "owners":
            raise refuse("first-record", "%s is a `%s` record, and the first line of a file has to be `owners`" % (where, kind))
        if kind == "owners":
            self.owners = record["github"]
        elif kind == "version":
            if record["vers"] in self.versions:
                raise refuse("version-duplicate", "%s: the version %s has a record already" % (where, q(record["vers"])))
            self.versions[record["vers"]] = record
        else:
            if record["vers"] not in self.versions:
                raise refuse("yank-unknown", "%s: %s has no `version` record before this line" % (where, q(record["vers"])))
            if (kind == "yank") == (record["vers"] in self.yanked):
                raise refuse("yank-state", "%s: the version %s is %s" % (
                    where, q(record["vers"]), "yanked already" if kind == "yank" else "not yanked, so there is nothing to undo"))
            (self.yanked.add if kind == "yank" else self.yanked.discard)(record["vers"])
        self.records.append(record)


def parse_line(raw, name, where):
    """One line (bytes, without its newline) as a validated record."""
    if raw == b"":
        raise refuse("blank-line", "%s is empty, and a package file has no blank line" % where)
    if len(raw) > MOST_RECORD:
        raise refuse("record-size", "%s has %d bytes, and a record has at most %d" % (where, len(raw), MOST_RECORD))
    if raw.startswith(b"\xef\xbb\xbf"):
        raise refuse("bom", "%s starts with a byte order mark" % where)
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError as error:
        raise refuse("utf8", "%s is not UTF-8 (byte %d)" % (where, error.start + 1)) from None
    if "\r" in text:
        raise refuse("crlf", "%s has a carriage return, and lines end in \\n alone" % where)
    try:
        value = loads(text)
    except _Bad as bad:
        raise refuse(bad.code, "%s: %s" % (where, bad.detail)) from None
    record = check_record(value, name, where)
    if dumps(record) != text:
        raise refuse("not-canonical", "%s is not the compact form: it has to read %s" % (where, q(dumps(record), 120)))
    return record


def parse_file(data, name, where):
    """A whole package file as a State, or the first refusal."""
    if len(data) > MOST_FILE:
        raise refuse("file-size", "%s has %d bytes, and a package file has at most %d" % (where, len(data), MOST_FILE))
    if not data:
        raise refuse("file-empty", "%s has no bytes" % where)
    if data.startswith(b"\xef\xbb\xbf"):
        raise refuse("bom", "%s starts with a byte order mark" % where)
    if not data.endswith(b"\n"):
        raise refuse("final-newline", "%s does not end in a newline" % where)
    state = State()
    for number, raw in enumerate(data.split(b"\n")[:-1], 1):
        here = "%s line %d" % (where, number)
        state.add(parse_line(raw, name, here), here)
    return state


# ---------------------------------------------------------------------------------------------------------------------
# Folder trees, read without following a link.


class MemTree:
    """A tree held in memory: path ("packages/ht/http.json") -> bytes, or (bytes, executable). For tests."""

    def __init__(self, files):
        self._data = {}
        self.files = {}
        for path, content in files.items():
            data, executable = content if isinstance(content, tuple) else (content, False)
            self._data[path] = data
            self.files[path] = (len(data), bool(executable))

    def read(self, path, limit):
        return self._data[path][:limit]

    def chunks(self, path):
        yield self._data[path]


class DirTree:
    """A folder on disk. It lists every file below it once, and refuses a link or any file that is not a plain file,
    a tree of more than MOST_TREE_FILES files, or one deeper than MOST_TREE_DEPTH. A top-level `.git` is ignored."""

    def __init__(self, root):
        self.root = os.fspath(root)
        self.files = {}
        if not os.path.isdir(self.root):
            raise NotADirectoryError(self.root)
        pending = [("", self.root, 0)]
        while pending:
            prefix, folder, depth = pending.pop()
            with os.scandir(folder) as entries:
                for entry in entries:
                    if not prefix and entry.name == ".git":
                        continue
                    path = prefix + entry.name
                    info = entry.stat(follow_symlinks=False)
                    if stat.S_ISLNK(info.st_mode) or getattr(info, "st_file_attributes", 0) & getattr(stat, "FILE_ATTRIBUTE_REPARSE_POINT", 0):
                        raise refuse("tree-special", "%s is a link, which an index has none of" % q(path))
                    if stat.S_ISDIR(info.st_mode):
                        if depth + 1 > MOST_TREE_DEPTH:
                            raise refuse("tree-limit", "%s is more than %d folders deep" % (q(path), MOST_TREE_DEPTH))
                        pending.append((path + "/", entry.path, depth + 1))
                    elif stat.S_ISREG(info.st_mode):
                        if len(self.files) >= MOST_TREE_FILES:
                            raise refuse("tree-limit", "the tree %s has more than %d files" % (q(self.root), MOST_TREE_FILES))
                        self.files[path] = (info.st_size, bool(info.st_mode & 0o111))
                    else:
                        raise refuse("tree-special", "%s is not a plain file" % q(path))

    def _open(self, path):
        flags = os.O_RDONLY | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0)
        handle = os.open(os.path.join(self.root, *path.split("/")), flags)
        if not stat.S_ISREG(os.fstat(handle).st_mode):
            os.close(handle)
            raise refuse("tree-special", "%s is not a plain file" % q(path))
        return os.fdopen(handle, "rb")

    def read(self, path, limit):
        with self._open(path) as file:
            return file.read(limit)

    def chunks(self, path):
        with self._open(path) as file:
            while True:
                piece = file.read(1 << 16)
                if not piece:
                    return
                yield piece


def _same_bytes(old, new, path):
    a, b = old.chunks(path), new.chunks(path)
    left = right = b""
    while True:
        while len(left) < 65536:
            piece = next(a, b"")
            if not piece:
                break
            left += piece
        while len(right) < 65536:
            piece = next(b, b"")
            if not piece:
                break
            right += piece
        if not left and not right:
            return True
        size = min(len(left), len(right))
        if size == 0 or left[:size] != right[:size]:
            return False
        left, right = left[size:], right[size:]


def changes(old, new):
    """The files that differ between two trees, as sorted (path, kind) with kind added, deleted, changed or mode."""
    found = []
    for path in sorted(set(old.files) | set(new.files)):
        before, after = old.files.get(path), new.files.get(path)
        if before is None:
            found.append((path, "added"))
        elif after is None:
            found.append((path, "deleted"))
        elif before[0] != after[0] or not _same_bytes(old, new, path):
            found.append((path, "changed"))
        elif before[1] != after[1]:
            found.append((path, "mode"))
    return found


# ---------------------------------------------------------------------------------------------------------------------
# Names (V2).


def confusable_key(name):
    """`0` read as `o`, `1` as `l`, `rn` as `m` (RFC, V2)."""
    return name.replace("0", "o").replace("1", "l").replace("rn", "m")


def _neighbors(name):
    """Every name one edit away: a letter dropped, added or changed, or two neighbors swapped."""
    found = set()
    for index in range(len(name) + 1):
        for letter in _ALPHABET:
            found.add(name[:index] + letter + name[index:])
    for index in range(len(name)):
        found.add(name[:index] + name[index + 1:])
        for letter in _ALPHABET:
            found.add(name[:index] + letter + name[index + 1:])
        if index + 1 < len(name):
            found.add(name[:index] + name[index + 1] + name[index] + name[index + 2:])
    found.discard(name)
    return found


def package_name(path):
    """The name that a path `packages/XX/NAME.json` gives, or None when the path has no such shape. The folder
    has to be the name's first two letters."""
    found = _PACKAGE_PATH.fullmatch(path)
    if not found or not found.group(2).endswith(".json"):
        return None
    name = found.group(2)[:-5]
    if not _NAME.fullmatch(name) or len(name) > LONGEST_NAME or found.group(1) != name[:2]:
        return None
    return name


def read_reserved(tree):
    """The names of reserved.txt: one per line, `\\n`, no blank line."""
    if "reserved.txt" not in tree.files:
        raise refuse("reserved-invalid", "the index has no reserved.txt")
    data = tree.read("reserved.txt", MOST_FILE + 1)
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        raise refuse("reserved-invalid", "reserved.txt is not UTF-8") from None
    if len(data) > MOST_FILE or not text.endswith("\n") and text:
        raise refuse("reserved-invalid", "reserved.txt is too large or does not end in a newline")
    names = text.split("\n")[:-1]
    for number, name in enumerate(names, 1):
        if not _NAME.fullmatch(name) or len(name) > LONGEST_NAME:
            raise refuse("reserved-invalid", "reserved.txt line %d is %s, and has to be a name" % (number, q(name)))
    return names


def read_hosts(tree):
    """The hosts of hosts.txt: the only hosts that a download may ask (RFC, V4). One lowercase host name per line, `\\n`,
    no blank line, none twice, and none that looks like an address."""
    if "hosts.txt" not in tree.files:
        raise refuse("hosts-invalid", "the index has no hosts.txt")
    data = tree.read("hosts.txt", MOST_FILE + 1)
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        raise refuse("hosts-invalid", "hosts.txt is not UTF-8") from None
    if len(data) > MOST_FILE or not text.endswith("\n"):
        raise refuse("hosts-invalid", "hosts.txt is too large or does not end in a newline")
    hosts = text.split("\n")[:-1]
    for number, host in enumerate(hosts, 1):
        if _url_problem("https://" + host) or "/" in host or host in hosts[:number - 1]:
            raise refuse("hosts-invalid", "hosts.txt line %d is %s, and has to be a lowercase host name that no line has before" % (number, q(host)))
    return hosts


def _check_host(record, hosts, where):
    """V4, the part of it that needs no network: the host of a version's `url` is on the list."""
    host = record["url"].split("/")[2]
    if host not in hosts:
        raise refuse("url-host", "%s: the host %s of `url` is not in hosts.txt, which names the hosts that a download may ask" % (where, q(host)))


def _check_requires(tree, record, where):
    """V3, `requires`: every package and version that a new `version` asks for is in the index (at main, `tree`), and not
    yanked. So a requirement can only name what exists when it is merged, and no cycle can be made."""
    for dep, vers in record["requires"].items():
        path = "packages/%s/%s.json" % (dep[:2], dep)
        if path not in tree.files:
            raise refuse("requires-unknown", "%s: `requires` names the package %s, which the index does not have" % (where, q(dep)))
        if tree.files[path][0] > MOST_FILE:
            raise refuse("file-size", "%s at main has more than %d bytes" % (path, MOST_FILE))
        try:
            state = parse_file(tree.read(path, MOST_FILE + 1), dep, "%s at main" % path)
        except Stop as stop:
            raise Stop(stop.status, stop.code, "the index itself is not valid: " + stop.detail) from None
        if vers not in state.versions:
            raise refuse("requires-unknown", "%s: `requires` asks for %s of %s, which the index does not have" % (where, q(vers), q(dep)))
        if vers in state.yanked:
            raise refuse("requires-yanked", "%s: `requires` asks for %s of %s, which is yanked" % (where, q(vers), q(dep)))


def _all_names(tree):
    return sorted(filter(None, (package_name(path) for path in tree.files)))


def check_name(name, others, reserved):
    """V2 for a new `name`, given the names that exist and the reserved ones. Returns nothing, or raises."""
    if not _NAME.fullmatch(name) or not SHORTEST_NAME <= len(name) <= LONGEST_NAME:
        raise refuse("name-form", "the name %s is not %d to %d lowercase letters and digits, starting with a letter" % (
            q(name), SHORTEST_NAME, LONGEST_NAME))
    if name in reserved or name in _WINDOWS_DEVICES:
        raise refuse("name-reserved", "the name %s is reserved" % q(name))
    key = confusable_key(name)
    for other in list(reserved) + list(others):
        if confusable_key(other) == key:
            raise refuse("name-confusable", "the name %s reads like the %s %s, whose confusable key is the same, %s" % (
                q(name), "reserved name" if other in reserved else "name", q(other), q(key)))
    close = _neighbors(name) & (set(reserved) | set(others))
    if close:
        raise hold("name-near", "the name %s is one edit from %s, so a maintainer decides" % (q(name), q(sorted(close)[0])))


# ---------------------------------------------------------------------------------------------------------------------
# The change (V1 to V3).


class Verdict:
    def __init__(self, status, code, detail):
        self.status, self.code, self.detail = status, code, detail

    def as_dict(self):
        return {"status": self.status, "code": self.code, "rule": code_rule(self.code) if self.code else "", "detail": self.detail}

    def line(self):
        if self.status == "ok":
            return "ok: %s" % self.detail
        return "%s %s: %s" % (self.status, self.code, self.detail)


def _added_kinds(old_exists, added):
    kinds = [it["t"] for it in added]
    allowed = [["owners", "version"]] if not old_exists else [["version"], ["yank"], ["unyank"], ["owners"]]
    if kinds not in allowed:
        wanted = "owners and version, for a new name" if not old_exists else "one `version`, one `yank`, one `unyank` or one `owners`"
        raise refuse("lines-combo", "the change adds %s, and an allowed change adds %s" % (
            "no line" if not kinds else ", ".join(kinds), wanted))


def _check_owner_record(record, old_owners, author, approved, logins, where):
    """V3 for an added `owners` record that changes the owners of a package that exists."""
    before = {it["id"]: it["login"] for it in old_owners}
    after = {it["id"]: it["login"] for it in record["github"]}
    if before == after:
        raise refuse("owners-same", "%s changes nothing" % where)
    for ident in before.keys() & after.keys():
        if before[ident] != after[ident]:
            raise refuse("owners-login", "%s changes the login of the owner %d from %s to %s" % (where, ident, q(before[ident]), q(after[ident])))
    removed = sorted(before.keys() - after.keys())
    added = sorted(after.keys() - before.keys())
    if any(it != author for it in removed):
        raise hold("owners-remove", "%s removes %s, and only the author may remove themselves" % (where, q(", ".join(str(it) for it in removed if it != author))))
    missing = [it for it in added if it not in approved]
    if missing:
        raise hold("owners-approval", "%s adds the account %d, which has not approved the pull request" % (where, missing[0]))
    # `login` is shown on the website, so it has to be the one that GitHub gives the account: the bot read it from the review.
    for ident in added:
        if logins.get(ident, "").lower() != after[ident].lower():
            raise refuse("login-github", "%s gives the account %d the login %s, and GitHub's is %s" % (
                where, ident, q(after[ident]), q(logins[ident]) if ident in logins else "not given"))


def check(old, new, *, author, approved=(), recent_new_names=None, author_login=None, logins=None):
    """V1 to V3 (and the host of V4) for the change from index tree `old` to `new`. Returns a Verdict. The arguments are
    what the bot knows and the folders do not: the author's numeric GitHub id, the ids that approved the pull request
    and their logins as GitHub gave them (`logins`, id to login; an `owners` record that adds an account needs it), and
    how many new names the author added in the last 24 hours, with the older open pull requests (needed when this adds
    one). Raises ValueError for a bad argument."""
    if type(author) is not int or not 1 <= author <= MOST_ID:
        raise ValueError("author has to be a numeric GitHub id")
    approved = frozenset(approved)
    logins = dict(logins or {})
    try:
        return _check(old, new, author, approved, recent_new_names, author_login, logins)
    except Stop as stop:
        return Verdict(stop.status, stop.code, stop.detail)


def _check(old, new, author, approved, recent_new_names, author_login, logins):
    found = changes(old, new)
    if not found:
        raise refuse("no-change", "the two trees are the same")
    if len(found) > 1:
        raise refuse("change-count", "%d files changed, and exactly one file of packages/ may: %s" % (
            len(found), ", ".join(q(path, 60) for path, _ in found[:3]) + (", ..." if len(found) > 3 else "")))
    path, kind = found[0]
    if kind == "deleted":
        raise refuse("file-deleted", "%s is deleted, and a package file is never deleted" % q(path, 80))
    if kind == "mode":
        raise refuse("file-mode", "%s has the same bytes and another executable bit" % q(path, 80))
    shape = _PACKAGE_PATH.fullmatch(path)
    if not shape or not shape.group(2).endswith(".json"):
        raise refuse("path-form", "the changed file %s is not packages/XX/NAME.json" % q(path, 80))
    name = shape.group(2)[:-5]
    if not _NAME.fullmatch(name) or not SHORTEST_NAME <= len(name) <= LONGEST_NAME:
        raise refuse("name-form", "the name %s in the path is not %d to %d lowercase letters and digits, starting with a letter" % (
            q(name), SHORTEST_NAME, LONGEST_NAME))
    if shape.group(1) != name[:2]:
        raise refuse("path-form", "the changed file %s is in the folder %s, and it has to be %s, the first two letters of the name" % (
            q(path, 80), q(shape.group(1)), q(name[:2])))
    where = path
    exists = path in old.files
    if exists:
        if old.files[path][0] > MOST_FILE:
            raise refuse("file-size", "%s at main has more than %d bytes" % (path, MOST_FILE))
        old_data = old.read(path, MOST_FILE + 1)
        try:
            old_state = parse_file(old_data, name, "%s at main" % path)
        except Stop as stop:
            raise Stop(stop.status, stop.code, "the index itself is not valid: " + stop.detail) from None
    else:
        old_data, old_state = b"", State()
    if new.files[path][0] > MOST_FILE:
        raise refuse("file-size", "%s has more than %d bytes" % (path, MOST_FILE))
    new_data = new.read(path, MOST_FILE + 1)
    if not new_data.startswith(old_data):
        raise refuse("not-append", "%s does not begin with the %d bytes that it has at main" % (path, len(old_data)))
    new_state = parse_file(new_data, name, where)
    added = new_state.records[len(old_state.records):]
    _added_kinds(exists, added)

    # V2, for a name that is new.
    if not exists:
        if recent_new_names is None:
            raise ValueError("the change adds a new name, so recent_new_names (--recent-new-names) is needed")
        if recent_new_names >= MOST_NEW_NAMES:
            raise refuse("name-rate", "this account added %d new names in 24 hours, and may add %d" % (recent_new_names, MOST_NEW_NAMES))
        check_name(name, [it for it in _all_names(old) if it != name], read_reserved(old))

    # V3.
    if not exists:
        first = added[0]["github"]
        if len(first) != 1 or first[0]["id"] != author:
            raise refuse("owner-author", "%s: the first `owners` of a new name has to name the author, %d, alone" % (where, author))
        if author_login is not None and first[0]["login"].lower() != author_login.lower():
            raise refuse("owner-author", "%s: the login %s is not the author's, %s" % (where, q(first[0]["login"]), q(author_login)))
    elif author not in {it["id"] for it in old_state.owners}:
        raise refuse("owner-author", "%s: the author, %d, is not an owner of the package at main" % (where, author))
    elif added[0]["t"] == "owners":
        _check_owner_record(added[0], old_state.owners, author, approved, logins, where)
        return Verdict("ok", "", "a new `owners` record for %s" % name)

    # What a new version asks of the rest of the index: the host of its archive (V4) and its requirements (V3).
    for record in added:
        if record["t"] == "version":
            _check_host(record, read_hosts(old), where)
            _check_requires(old, record, where)
    if not exists:
        return Verdict("ok", "", "the new package %s, owned by %d, with its first version %s" % (name, author, added[1]["vers"]))
    record = added[0]
    return Verdict("ok", "", "a `%s` record of %s for %s" % (record["t"], record["vers"], name))


def lint(tree):
    """A whole index on its own: every file under packages/ is valid, its names are, and no two names are confusable."""
    reserved = read_reserved(tree)
    read_hosts(tree)  # its form is checked; the hosts of old records are not, since a host may be taken off the list
    names = {}
    for path in sorted(tree.files):
        if not path.startswith("packages/"):
            continue
        name = package_name(path)
        if name is None:
            raise refuse("path-form", "the file %s is not packages/XX/NAME.json" % q(path, 80))
        if not SHORTEST_NAME <= len(name) <= LONGEST_NAME:
            raise refuse("name-form", "the name %s is not %d to %d characters" % (q(name), SHORTEST_NAME, LONGEST_NAME))
        if name in reserved or name in _WINDOWS_DEVICES:
            raise refuse("name-reserved", "the name %s is reserved" % q(name))
        state = parse_file(tree.read(path, MOST_FILE + 1), name, path)
        names[name] = state
    for name, state in sorted(names.items()):
        for record in state.versions.values():
            where = "packages/%s/%s.json version %s" % (name[:2], name, record["vers"])
            for dep, vers in record["requires"].items():
                if dep not in names or vers not in names[dep].versions:
                    raise refuse("requires-unknown", "%s: `requires` asks for %s of %s, which the index does not have" % (where, q(vers), q(dep)))
    keys = {}
    for other in list(reserved) + sorted(names):
        key = confusable_key(other)
        if key in keys and keys[key] != other:
            raise refuse("name-confusable", "the names %s and %s have the same confusable key" % (q(keys[key]), q(other)))
        keys[key] = other
    return Verdict("ok", "", "%d packages, %d versions" % (len(names), sum(len(it.versions) for it in names.values())))


# ---------------------------------------------------------------------------------------------------------------------
# The record builder.


def read_manifest(text):
    """A manifest (the `Rattle.json` of an archive) as a dictionary, read strictly."""
    try:
        if text.startswith("\ufeff"):
            raise refuse("bom", "the manifest starts with a byte order mark")
        value = loads(text.strip(" \t\r\n"), MOST_MANIFEST_DEPTH)
    except _Bad as bad:
        raise refuse(bad.code, "the manifest: " + bad.detail) from None
    if type(value) is not dict:
        raise refuse("manifest-form", "the manifest is not a JSON object")
    return value


def build_version(manifest, *, url, sha256, size, license, description=None, repository=None):
    """The index line (bytes, with its newline) of one version. `manifest` is what the archive's Rattle.json says,
    as crates.bzl reads it (its keys are name, version, crates and rattle, plus `requires`, which the RFC for
    packages adds in its step 3). The rest is what the author gives. The line is checked by the validator's own
    rules before it is returned, so that the builder cannot write a line that the validator refuses."""
    if type(manifest) is not dict:
        raise refuse("manifest-form", "the manifest is not a JSON object")
    for key in manifest:
        if key not in ("name", "version", "crates", "requires", "rattle"):
            raise refuse("manifest-form", "the manifest has the key %s, which crates.bzl does not take" % q(key))
    for key in ("name", "version", "crates"):
        if key not in manifest:
            raise refuse("manifest-form", "the manifest has no `%s`" % key)
    name = manifest["name"]
    if type(name) is not str or not _NAME.fullmatch(name) or not SHORTEST_NAME <= len(name) <= LONGEST_NAME:
        raise refuse("manifest-name", "the manifest's name %s is not %d to %d lowercase letters and digits, starting with a letter" % (
            q(name), SHORTEST_NAME, LONGEST_NAME))
    crates = manifest["crates"]
    if type(crates) is not dict or not crates:
        raise refuse("manifest-form", "`crates` of the manifest has to be an object with at least one crate")
    record = {"t": "version", "vers": manifest["version"], "url": url, "sha256": sha256, "size": size,
              "crates": sorted(crates), "requires": manifest.get("requires", {})}
    if type(record["requires"]) is dict:
        record["requires"] = {key: record["requires"][key] for key in sorted(record["requires"])}
    if "rattle" in manifest:
        record["rattle"] = manifest["rattle"]
    if description is not None:
        record["description"] = description
    record["license"] = license
    if repository is not None:
        record["repository"] = repository
    check_record(record, name, "the record of %s" % q(name))
    return line_bytes(record)


def build_owners(accounts):
    """An `owners` line from a list of (id, login)."""
    record = {"t": "owners", "github": [{"id": ident, "login": login} for ident, login in accounts]}
    check_record(record, "x", "the `owners` record")
    return line_bytes(record)


def build_yank(vers, reason):
    record = {"t": "yank", "vers": vers, "reason": reason}
    check_record(record, "x", "the `yank` record")
    return line_bytes(record)


def build_unyank(vers):
    record = {"t": "unyank", "vers": vers}
    check_record(record, "x", "the `unyank` record")
    return line_bytes(record)


# ---------------------------------------------------------------------------------------------------------------------
# The archive (V4 to V6). `check_archive` is a pure function of bytes. `Download` does V4 and has no network of its
# own: it is given two functions, so that a test runs it against fakes.

# Every code of V4 to V6: (rule, status, words). Like CODES, but kept apart, so that the vectors of V1 to V3 (data files)
# still list every code of their table. The test checks that this table, the code and the tests agree.
ARCHIVE_CODES = {
    # The download (V4).
    "dl-url": ("V4", "refuse", "a url or a redirect that is not in the form of a `url` of the index (a redirect may have a query)"),
    "dl-scheme": ("V4", "refuse", "a url or a redirect that is not https"),
    "dl-host": ("V4", "refuse", "a url or a redirect at a host that is not in hosts.txt"),
    "dl-host-private": ("V4", "refuse", "a host that resolves to an address that is not globally reachable, or to no address"),
    "dl-redirects": ("V4", "refuse", "more than three redirects"),
    "dl-redirect-form": ("V4", "refuse", "a redirect with no usable `Location`"),
    "dl-status": ("V4", "refuse", "an answer other than 200 and a redirect"),
    "dl-response": ("V4", "refuse", "an answer that is not well-formed HTTP, or has an encoding that is not taken"),
    "dl-unreachable": ("V4", "refuse", "the name does not resolve, the connection fails, or the certificate is not valid for the host"),
    "dl-too-big": ("V4", "refuse", "more than 32 MiB"),
    "dl-timeout": ("V4", "refuse", "the whole download takes longer than the time limit"),
    "dl-length": ("V4", "refuse", "the archive has another length than the record's `size`"),
    "dl-hash": ("V4", "refuse", "the archive has another SHA-256 than the record's `sha256`"),
    # The zip (V5).
    "zip-structure": ("V5", "refuse", "not a zip, or a zip with a header, a comment of the archive or bytes that are not where they have to be"),
    "zip-feature": ("V5", "refuse", "Zip64, several disks, encryption, a method but stored and deflate, or another thing that is not taken"),
    "zip-entries": ("V5", "refuse", "no entry, or more than 10,000"),
    "zip-layout": ("V5", "refuse", "bytes that no entry owns, or entries that overlap"),
    "zip-name-form": ("V5", "refuse", "an entry name that is empty, longer than 200 bytes, has a part longer than 64, or has a byte but printable ASCII"),
    "zip-name-backslash": ("V5", "refuse", "an entry name with a backslash"),
    "zip-name-absolute": ("V5", "refuse", "an entry name that starts with a slash"),
    "zip-name-dots": ("V5", "refuse", "an entry name with a part that is empty, `.`, `..`, or ends in a dot or a space"),
    "zip-name-prefix": ("V5", "refuse", "an entry name that does not start with NAME-VERS/"),
    "zip-name-windows": ("V5", "refuse", "an entry name that Windows cannot have: a device name (CON, NUL, COM1), one of < > : \" | ? *, or a part that starts with a space"),
    "zip-name-bazel": ("V5", "refuse", "an entry named like a file for Bazel: BUILD, BUILD.bazel, MODULE.bazel, REPO.bazel, WORKSPACE, WORKSPACE.bazel or *.bzl"),
    "zip-name-depth": ("V5", "refuse", "an entry more than 16 folders below NAME-VERS/"),
    "zip-name-duplicate": ("V5", "refuse", "two entries with one name, also after case folding"),
    "zip-name-conflict": ("V5", "refuse", "an entry that is a file and also a folder of another entry"),
    "zip-symlink": ("V5", "refuse", "an entry that is a symbolic link"),
    "zip-special": ("V5", "refuse", "an entry that is not a plain file or a folder, or whose name and mode disagree"),
    "zip-local-mismatch": ("V5", "refuse", "a local header that disagrees with the central directory"),
    "zip-deflate": ("V5", "refuse", "compressed data that is not one valid deflate stream of the length that the directory gives"),
    "zip-size-mismatch": ("V5", "refuse", "an entry that is larger or smaller than the directory says"),
    "zip-crc": ("V5", "refuse", "an entry whose CRC-32 is not the directory's"),
    "zip-bomb": ("V5", "refuse", "more than 256 MiB uncompressed"),
    # The manifest (V6). The JSON codes of CODES are used for what is wrong in its text.
    "manifest-missing": ("V6", "refuse", "no NAME-VERS/Rattle.json"),
    "manifest-size": ("V6", "refuse", "a manifest of more than 1 MiB"),
    "manifest-identity": ("V6", "refuse", "a manifest for another name or version than the package's"),
    "manifest-mismatch": ("V6", "refuse", "a record that is not the one made from the manifest"),
}

MOST_ENTRIES = 10_000  # V5
MOST_UNPACKED = 256 << 20  # V5: bytes of all entries, uncompressed
MOST_NAME_BYTES = 200  # V5: an entry name, with its NAME-VERS/ (a Windows path has 260 and the archive is unpacked below a long one)
MOST_PART_BYTES = 64  # V5: one part of an entry name
MOST_FOLDERS_DEEP = 16  # V5: folders below NAME-VERS/ (the file is not counted)
MOST_REDIRECTS = 3  # V4
MOST_SECONDS = 60  # V4: the whole download, redirects included
MOST_HEAD = 16 << 10  # V4: bytes of an answer's header (and of a trailer)
MOST_LOCATION = 2048  # V4
_PIECE = 1 << 16  # bytes read or inflated at a time
MANIFEST_NAME = "Rattle.json"
MOST_ADDRESSES = 32  # V4: answers of one lookup
MOST_TRIES = 4  # V4: addresses of one host that are tried

_ZIP_END, _ZIP_CENTRAL, _ZIP_LOCAL, _ZIP_DESCRIPTOR, _ZIP64_LOCATOR = b"PK\x05\x06", b"PK\x01\x02", b"PK\x03\x04", b"PK\x07\x08", b"PK\x06\x07"
_ZIP_END_SIZE, _ZIP_CENTRAL_SIZE, _ZIP_LOCAL_SIZE = 22, 46, 30
_STORED, _DEFLATED = 0, 8
# Flag bits that a zip may have: 1 and 2 (the level of deflate), 3 (the sizes follow the data) and 11 (UTF-8 names).
_FLAGS_OK = 0x0002 | 0x0004 | 0x0008 | 0x0800
# Extra fields that change what a reader understands: Zip64, AES encryption, a name that replaces the entry's name.
_EXTRA_NOT_TAKEN = {0x0001: "Zip64", 0x9901: "AES encryption", 0x7075: "a Unicode path that replaces the name"}
_S_IFMT, _S_IFREG, _S_IFDIR, _S_IFLNK = 0o170000, 0o100000, 0o040000, 0o120000


def _no(code, detail):
    """A refusal by one of ARCHIVE_CODES (or by a code of CODES that the archive part uses)."""
    return Stop("refuse", code, detail)


def code_rule(code):
    """The rule (V1 to V6, build) that a code belongs to."""
    return (CODES.get(code) or ARCHIVE_CODES[code])[0]


def _same_size_as(record, data):
    """V4: the length and the SHA-256 of the archive are the record's."""
    if len(data) > MOST_ARCHIVE:
        raise _no("dl-too-big", "the archive has %d bytes, and the most is %d" % (len(data), MOST_ARCHIVE))
    if len(data) != record["size"]:
        raise _no("dl-length", "the archive has %d bytes, and the record's `size` is %d" % (len(data), record["size"]))
    if hashlib.sha256(data).hexdigest() != record["sha256"]:
        raise _no("dl-hash", "the archive's SHA-256 is not the record's `sha256`")


# ---------------------------------------------------------------------------------------------------------------------
# V5: the zip, read from its bytes. `zipfile` is not used: it takes what this refuses (two entries of one name, a
# directory that disagrees with the local headers, bytes before or after the archive).


class Entry:
    """One entry of the central directory, and where its data is."""

    def __init__(self, name, made, flags, method, stamp, day, crc, csize, usize, offset, attributes):
        self.name, self.made, self.flags, self.method, self.time, self.date = name, made, flags, method, stamp, day
        self.crc, self.csize, self.usize, self.offset, self.attributes = crc, csize, usize, offset, attributes
        self.text = name.decode("latin-1")  # any byte is a character here, so that the name can be quoted in a reason
        self.is_dir = self.text.endswith("/")
        self.parts = []  # the checked parts of the name, below which `parts[0]` is NAME-VERS
        self.start = self.end = 0  # the data in the archive, once the local header is read

    def where(self):
        return "the entry %s" % q(self.text)


def _need(data, at, count, what):
    if at < 0 or at + count > len(data):
        raise _no("zip-structure", "%s is cut short: it needs %d bytes from byte %d, and the archive has %d" % (what, count, at, len(data)))


def _end_record(data):
    """(entries, size of the central directory, where it starts) from the end record, which has to be the last 22 bytes."""
    size = len(data)
    if size < _ZIP_END_SIZE:
        raise _no("zip-structure", "the archive has %d bytes, and a zip has at least %d" % (size, _ZIP_END_SIZE))
    at = size - _ZIP_END_SIZE
    if data[at:at + 4] != _ZIP_END:
        raise _no("zip-structure", "the last 22 bytes are not the end record (a zip comment, or bytes after the archive, are not taken)")
    _, disk, directory_disk, here, total, length, offset, comment = struct.unpack_from("<4sHHHHIIH", data, at)
    if comment:
        raise _no("zip-structure", "the end record has a comment of %d bytes, and a package archive has none" % comment)
    if disk or directory_disk or here != total:
        raise _no("zip-feature", "the archive is in more than one part")
    if total == 0xFFFF or length == 0xFFFFFFFF or offset == 0xFFFFFFFF or (at >= 20 and data[at - 20:at - 16] == _ZIP64_LOCATOR):
        raise _no("zip-feature", "the archive is Zip64")
    if not 1 <= total <= MOST_ENTRIES:
        raise _no("zip-entries", "the archive has %d entries, and a package archive has 1 to %d" % (total, MOST_ENTRIES))
    if offset + length != at:
        raise _no("zip-structure", "the central directory (%d bytes from byte %d) does not end where the end record starts (byte %d)" % (length, offset, at))
    return total, length, offset


def _extra(extra, where):
    """The extra field has to be a chain of (id, size, bytes) that fills it exactly, and none of the ids that change meaning."""
    at = 0
    while at < len(extra):
        if at + 4 > len(extra):
            raise _no("zip-structure", "%s has an extra field that is cut short" % where)
        ident, length = struct.unpack_from("<HH", extra, at)
        if at + 4 + length > len(extra):
            raise _no("zip-structure", "%s has an extra field of %d bytes that does not fit" % (where, length))
        if ident in _EXTRA_NOT_TAKEN:
            raise _no("zip-feature", "%s has an extra field for %s" % (where, _EXTRA_NOT_TAKEN[ident]))
        at += 4 + length


def _name_parts(entry, prefix):
    """The checks of V5 on one name, in the order that the vectors expect. The parts of the name below the prefix."""
    name = entry.name
    if not name or len(name) > MOST_NAME_BYTES:
        raise _no("zip-name-form", "%s has %d bytes, and a name has 1 to %d" % (entry.where(), len(name), MOST_NAME_BYTES))
    bad = next((i for i, byte in enumerate(name) if not 0x20 <= byte <= 0x7e), None)
    if bad is not None:
        raise _no("zip-name-form", "%s has the byte 0x%02x at %d, and a name is printable ASCII only (readers differ on any other byte)" % (
            entry.where(), name[bad], bad + 1))
    text = entry.text
    if "\\" in text:
        raise _no("zip-name-backslash", "%s has a backslash" % entry.where())
    if text.startswith("/"):
        raise _no("zip-name-absolute", "%s starts with a slash" % entry.where())
    parts = (text[:-1] if entry.is_dir else text).split("/")
    for part in parts:
        if part in ("", ".", "..") or part[-1] in ". ":
            raise _no("zip-name-dots", "%s has a part %s, and a part is not empty, `.` or `..`, and does not end in a dot or a space" % (
                entry.where(), q(part)))
    if parts[0] != prefix or (len(parts) == 1 and not entry.is_dir):
        raise _no("zip-name-prefix", "%s does not start with %s" % (entry.where(), q(prefix + "/")))
    # What a file system or a build tool of the reader would take for something else (the RFC, V5).
    for part in parts:
        if len(part) > MOST_PART_BYTES:
            raise _no("zip-name-form", "%s has a part of %d bytes, and a part has at most %d" % (entry.where(), len(part), MOST_PART_BYTES))
        if _WINDOWS_CHARACTERS.search(part) or part[0] == " " or part.split(".")[0].rstrip(" ").lower() in _WINDOWS_FILE_DEVICES:
            raise _no("zip-name-windows", "%s has the part %s, which Windows cannot have in a name" % (entry.where(), q(part)))
        if part.lower() in _BAZEL_FILES or part.lower().endswith(".bzl"):
            raise _no("zip-name-bazel", "%s has the part %s, a name that Bazel reads as a build file" % (entry.where(), q(part)))
    if len(parts) - 1 - (0 if entry.is_dir else 1) > MOST_FOLDERS_DEEP:
        raise _no("zip-name-depth", "%s is more than %d folders deep" % (entry.where(), MOST_FOLDERS_DEEP))
    return parts


def _kind(entry):
    """Plain file or folder, from the Unix mode in the high 16 bits of the external attributes and the DOS folder bit.
    Whatever system made the entry, those bits are read, so that a link is refused if they say so. (An entry made on
    MS-DOS or NTFS has no mode bits, or the ones that Python's zipfile writes from the file's mode.)"""
    kind = (entry.attributes >> 16) & _S_IFMT
    if kind == _S_IFLNK:
        raise _no("zip-symlink", "%s is a symbolic link" % entry.where())
    if kind not in (0, _S_IFREG, _S_IFDIR):
        raise _no("zip-special", "%s is not a plain file or a folder (mode %06o)" % (entry.where(), kind))
    says_folder = kind == _S_IFDIR or bool(entry.attributes & 0x10)
    if (entry.is_dir and kind == _S_IFREG) or (not entry.is_dir and says_folder):
        raise _no("zip-special", "%s has a name and a mode that disagree about whether it is a folder" % entry.where())
    if entry.is_dir and entry.usize:
        raise _no("zip-special", "%s is a folder with data" % entry.where())


def _central(data, prefix):
    """The entries of the central directory, each checked by itself, in the order of the directory."""
    total, length, offset = _end_record(data)
    entries, at = [], offset
    for number in range(total):
        here = "entry %d of the central directory" % (number + 1)
        _need(data, at, _ZIP_CENTRAL_SIZE, here)
        (signature, made, needed, flags, method, clock_time, clock_date, crc, csize, usize, name_length, extra_length, comment_length,
         disk, _internal, attributes, local) = struct.unpack_from("<4sHHHHHHIIIHHHHHII", data, at)
        if signature != _ZIP_CENTRAL:
            raise _no("zip-structure", "%s does not start with its signature" % here)
        body = at + _ZIP_CENTRAL_SIZE
        _need(data, body, name_length + extra_length + comment_length, here)
        entry = Entry(data[body:body + name_length], made, flags, method, clock_time, clock_date, crc, csize, usize, local, attributes)
        entry.parts = _name_parts(entry, prefix)
        _extra(data[body + name_length:body + name_length + extra_length], entry.where())
        at = body + name_length + extra_length + comment_length
        if flags & ~_FLAGS_OK:
            raise _no("zip-feature", "%s has the flags 0x%04x (%s)" % (entry.where(), flags, "it is encrypted" if flags & 0x0041 else "a flag that is not taken"))
        if method not in (_STORED, _DEFLATED):
            raise _no("zip-feature", "%s has the compression method %d, and only stored (0) and deflate (8) are taken" % (entry.where(), method))
        if needed > 20 or disk or 0xFFFFFFFF in (csize, usize, local):
            raise _no("zip-feature", "%s needs a zip reader above version 2.0, or is on another disk, or has Zip64 sizes" % entry.where())
        if method == _STORED and csize != usize:
            raise _no("zip-size-mismatch", "%s is stored, and has %d bytes in the archive and %d when read" % (entry.where(), csize, usize))
        _kind(entry)
        entries.append(entry)
    if at != offset + length:
        raise _no("zip-structure", "the central directory has %d bytes, and its entries fill %d" % (length, at - offset))
    return entries, offset


def _names(entries):
    """No two entries of one name (after case folding), and no entry that is a file and a folder of another. Memory is the
    names themselves: no string is made for any prefix of a name."""
    seen = {}
    for entry in entries:
        key = "/".join(entry.parts).casefold()
        if key in seen:
            raise _no("zip-name-duplicate", "%s has the same name as %s, if case is ignored" % (entry.where(), seen[key].where()))
        seen[key] = entry
    keys = sorted(seen)
    for key, entry in seen.items():
        if entry.is_dir:
            continue
        # Every key below `key + "/"` is one unbroken run in sorted order, from the first key that is not before `key + "/"`.
        # (The key right after `key` is not enough: `a-b` sorts between `a` and `a/c`.)
        below = bisect.bisect_left(keys, key + "/")
        if below < len(keys) and keys[below].startswith(key + "/"):
            raise _no("zip-name-conflict", "%s is a file, and also the folder of %s" % (entry.where(), seen[keys[below]].where()))


def _local(data, entries, directory):
    """The local headers: one for each entry, agreeing with the central directory, and the entries tile the bytes up to
    the central directory with nothing between them (so no entry overlaps another, and nothing hides in a gap)."""
    cursor = 0
    for entry in sorted(entries, key=lambda it: it.offset):
        where = entry.where()
        if entry.offset != cursor:
            raise _no("zip-layout", "%s starts at byte %d, and the entry before it (or the start) ends at byte %d" % (where, entry.offset, cursor))
        _need(data, cursor, _ZIP_LOCAL_SIZE, "the local header of %s" % where)
        (signature, needed, flags, method, clock_time, clock_date, crc, csize, usize, name_length,
         extra_length) = struct.unpack_from("<4sHHHHHIIIHH", data, cursor)
        if signature != _ZIP_LOCAL:
            raise _no("zip-structure", "the local header of %s does not start with its signature" % where)
        if needed > 20:  # the same rule as for the directory's copy of the field
            raise _no("zip-feature", "the local header of %s needs a zip reader above version 2.0" % where)
        _need(data, cursor + _ZIP_LOCAL_SIZE, name_length + extra_length, "the local header of %s" % where)
        body = cursor + _ZIP_LOCAL_SIZE
        if data[body:body + name_length] != entry.name:
            raise _no("zip-local-mismatch", "the local header of %s has another name than the central directory" % where)
        _extra(data[body + name_length:body + name_length + extra_length], "the local header of %s" % where)
        for field, here, there in (("flags", flags, entry.flags), ("method", method, entry.method), ("time", clock_time, entry.time),
                                   ("date", clock_date, entry.date)):
            if here != there:
                raise _no("zip-local-mismatch", "the local header of %s has another %s than the central directory (%d and %d)" % (where, field, here, there))
        later = bool(flags & 0x0008)  # the CRC and the sizes follow the data
        for field, here, there in (("CRC-32", crc, entry.crc), ("compressed size", csize, entry.csize), ("size", usize, entry.usize)):
            if here != there and not (later and here == 0):
                raise _no("zip-local-mismatch", "the local header of %s has another %s than the central directory" % (where, field))
        entry.start = body + name_length + extra_length
        entry.end = entry.start + entry.csize
        if entry.end > directory:
            raise _no("zip-layout", "the data of %s runs past the start of the central directory" % where)
        cursor = entry.end
        if later:
            # A descriptor: with its signature or without, 12 bytes of CRC, sizes, all as the directory says.
            for skip in (4, 0):
                if skip and data[cursor:cursor + 4] != _ZIP_DESCRIPTOR:
                    continue
                if cursor + skip + 12 <= len(data) and struct.unpack_from("<III", data, cursor + skip) == (entry.crc, entry.csize, entry.usize):
                    cursor += skip + 12
                    break
            else:
                raise _no("zip-local-mismatch", "the data descriptor of %s does not say what the central directory says" % where)
    if cursor != directory:
        raise _no("zip-layout", "%d bytes between the last entry (byte %d) and the central directory are no entry's" % (directory - cursor, cursor))


def _read(data, entry, budget, keep):
    """Inflate or take one entry in pieces, counting; the CRC-32 and the sizes are checked. Returns (bytes if `keep`,
    bytes read). It stops at the first byte past the entry's size or past `budget`, never after the whole expansion."""
    where = entry.where()
    view = memoryview(data)[entry.start:entry.end]
    kept = bytearray()
    crc = produced = 0
    if entry.method == _STORED:
        crc, produced = zlib.crc32(view), len(view)
        if keep:
            kept += view
    else:
        stream = zlib.decompressobj(-15)
        fed, tail = 0, b""
        while not stream.eof:
            if tail:
                piece = tail
            elif fed < len(view):
                piece = view[fed:fed + _PIECE]
                fed += len(piece)
            else:
                raise _no("zip-deflate", "%s has a deflate stream that is cut short" % where)
            try:
                out = stream.decompress(piece, _PIECE)
            except zlib.error as error:
                raise _no("zip-deflate", "%s has a deflate stream that is not valid (%s)" % (where, q(str(error), 60))) from None
            if not out and not stream.eof and stream.unconsumed_tail == tail and tail:
                raise _no("zip-deflate", "%s has a deflate stream that does not move" % where)
            tail = stream.unconsumed_tail
            produced += len(out)
            if produced > entry.usize:
                raise _no("zip-size-mismatch", "%s has more than the %d bytes that the central directory says" % (where, entry.usize))
            if produced > budget:
                raise _no("zip-bomb", "the archive has more than %d bytes when read, and the most is %d" % (MOST_UNPACKED, MOST_UNPACKED))
            crc = zlib.crc32(out, crc)
            if keep:
                kept += out
        if stream.unused_data or tail or fed != len(view):
            raise _no("zip-deflate", "%s has bytes after the end of its deflate stream" % where)
    if produced != entry.usize:
        raise _no("zip-size-mismatch", "%s has %d bytes, and the central directory says %d" % (where, produced, entry.usize))
    if crc != entry.crc:
        raise _no("zip-crc", "%s has the CRC-32 %08x, and the central directory says %08x" % (where, crc, entry.crc))
    return bytes(kept), produced


class Archive:
    """What `check_archive` found: the number of entries, the bytes when read, and the manifest."""

    def __init__(self, entries, unpacked, manifest):
        self.entries, self.unpacked, self.manifest = entries, unpacked, manifest


def _differences(built, record):
    """The keys in which two records differ, or a note that only the order does."""
    missing = object()
    keys = [key for key in list(built) + [it for it in record if it not in built] if built.get(key, missing) != record.get(key, missing)]
    return keys or ["the order of the keys"]


def check_manifest(manifest, name, vers, record):
    """V6: the manifest is the package's own, and the record is the one that the builder makes from it."""
    if manifest.get("name") != name or manifest.get("version") != vers:
        raise _no("manifest-identity", "the manifest is for %s %s, and the package is %s %s" % (
            q(manifest.get("name")), q(manifest.get("version")), q(name), q(vers)))
    built = build_version(manifest, url=record["url"], sha256=record["sha256"], size=record["size"], license=record["license"],
                          description=record.get("description"), repository=record.get("repository"))
    if built != line_bytes(record):
        different = _differences(loads(built[:-1].decode("utf-8")), record)
        raise _no("manifest-mismatch", "the record is not the one made from the manifest: %s differ" % ", ".join(q(it) for it in different))


def check_archive(data, name, vers, record):
    """V5 and V6 (and the length and hash of V4) for the bytes of one archive, the package `name`, the version `vers` and
    its record (a dict that `check_record` took). Returns an `Archive`, or raises `Stop`. Nothing but the bytes is read,
    nothing is written, and no more than MOST_UNPACKED bytes are ever inflated, in pieces."""
    if type(record) is not dict or record.get("t") != "version" or record.get("vers") != vers:
        raise ValueError("the record is not the `version` record of %s" % vers)
    check_record(record, name, "the record")
    _same_size_as(record, data)
    prefix = "%s-%s" % (name, vers)
    entries, directory = _central(data, prefix)
    _names(entries)
    _local(data, entries, directory)
    if sum(entry.usize for entry in entries) > MOST_UNPACKED:
        raise _no("zip-bomb", "the central directory says %d bytes when read, and the most is %d" % (sum(entry.usize for entry in entries), MOST_UNPACKED))
    wanted = prefix + "/" + MANIFEST_NAME
    manifest_entry = next((entry for entry in entries if entry.text == wanted), None)
    if manifest_entry is None:
        raise _no("manifest-missing", "the archive has no %s" % q(wanted))
    if manifest_entry.usize > MOST_MANIFEST:
        raise _no("manifest-size", "the manifest has %d bytes, and the most is %d" % (manifest_entry.usize, MOST_MANIFEST))
    total, text = 0, b""
    for entry in entries:
        content, count = _read(data, entry, MOST_UNPACKED - total, entry is manifest_entry)
        total += count
        if entry is manifest_entry:
            text = content
    try:
        decoded = text.decode("utf-8")
    except UnicodeDecodeError:
        raise refuse("utf8", "the manifest is not UTF-8") from None
    manifest = read_manifest(decoded)
    check_manifest(manifest, name, vers, record)
    return Archive(len(entries), total, manifest)


# ---------------------------------------------------------------------------------------------------------------------
# V4: the download. No network here: `Download` is given a resolver and a connector. The two real ones are below, a few
# lines at the edge, and only the command line uses them.

_PORT = 443
# Not globally reachable, though `is_global` of the Python version may say so: Azure's host service (the runners are on
# Azure), the deprecated 6to4 relay anycast, and the documentation range that Python knows only since 3.13.
_ALSO_NOT_PUBLIC = [ipaddress.ip_network(it) for it in ("168.63.129.16/32", "192.88.99.0/24", "3fff::/20")]
_GLOBAL_UNICAST = ipaddress.ip_network("2000::/3")
_REDIRECTS = (301, 302, 303, 307, 308)
_TOKEN = rb"[!#$%&'*+.^_`|~0-9A-Za-z-]+"
_STATUS_LINE = re.compile(rb"HTTP/1\.[01] ([0-9]{3})(?: [\x20-\x7e]*)?")
_HEADER_LINE = re.compile(rb"(" + _TOKEN + rb"):[ \t]*([\x20-\x7e\t]*?)[ \t]*")
_SCHEME = re.compile(r"[A-Za-z][A-Za-z0-9+.-]*:")
_QUERY = re.compile(r"(?:[A-Za-z0-9._~&=+-]|%[0-9A-Fa-f]{2})*")  # of a redirect only; a url of the index has none


def address_problem(text):
    """Why a host may not be connected to at this address (a string of the form that an IP address has), or None. An allow
    rule: an IPv4 address has to be globally reachable by `is_global` (the IANA special-purpose registries) and not
    multicast, and an IPv6 address has to be in 2000::/3 and globally reachable. So everything that carries an IPv4 address
    or tunnels to one (mapped, NAT64, 6to4, Teredo, the deprecated `::a.b.c.d`) is refused with no need to look inside it, and
    so is a range that no list has heard of. Also refused: 168.63.129.16 (Azure's host service, which looks public), the
    6to4 relay anycast and 3fff::/20. A zone (`%eth0`) or any text that is no address is refused. The answer is fixed by a
    table in the tests, since `is_global` changed between Python releases."""
    try:
        ip = ipaddress.ip_address(text)
    except ValueError:
        return "is no IP address"
    if ip.version == 6:
        if ip.scope_id:
            return "has a zone"
        if ip not in _GLOBAL_UNICAST:
            return "is not in 2000::/3, so it is not an IPv6 address of the internet and may carry an IPv4 one"
    if not ip.is_global or ip.is_multicast or any(ip in net for net in _ALSO_NOT_PUBLIC):
        return "is not globally reachable"
    return None


def _target(text, hosts, redirect):
    """(host, path with its query) of a URL that V4 may fetch, or a refusal. The first URL is a `url` of the index (V3: no
    port, query or fragment). A redirect is the same, and may have a query too (GitHub's own has one), made of the characters
    below and `%XX`. Whatever the server said is never put into a reason."""
    if not text.startswith("https://"):
        raise _no("dl-scheme", "the URL is not https://")
    base, mark, query = text.partition("?")
    if mark and (not redirect or not _QUERY.fullmatch(query)):
        raise _no("dl-url", "the URL has a query that is not allowed here")
    problem = _url_problem(base)
    if problem:
        raise _no("dl-url", "the URL %s" % problem)
    host, path = _URL.fullmatch(base).groups()
    if host not in hosts:
        raise _no("dl-host", "the host of the URL is not in hosts.txt, which names the hosts that a download may ask")
    return host, (path or "/") + mark + query


class _Wire:
    """A connection read under the one deadline of the download, always in pieces."""

    def __init__(self, connection, deadline, clock):
        self.connection, self.deadline, self.clock = connection, deadline, clock
        self.buffer = bytearray()

    def more(self, most):
        """One piece of at most `most` bytes from the connection (empty at its end)."""
        remaining = self.deadline - self.clock()
        if remaining <= 0:
            raise _no("dl-timeout", "the download took longer than the time limit")
        try:
            self.connection.settimeout(remaining)
            piece = self.connection.recv(most)
        except TimeoutError:
            raise _no("dl-timeout", "the download took longer than the time limit") from None
        except OSError as error:
            raise _no("dl-unreachable", "the connection failed while reading (%s)" % type(error).__name__) from None
        if self.clock() > self.deadline:
            raise _no("dl-timeout", "the download took longer than the time limit")
        return bytes(piece)

    def line(self):
        """The next line, without its CRLF, from the buffer or the connection (at most MOST_HEAD bytes)."""
        while True:
            end = self.buffer.find(b"\r\n")
            if end >= 0:
                line = bytes(self.buffer[:end])
                del self.buffer[:end + 2]
                return line
            if len(self.buffer) > MOST_HEAD:
                raise _no("dl-response", "a line of the answer is longer than %d bytes" % MOST_HEAD)
            piece = self.more(_PIECE)
            if not piece:
                raise _no("dl-response", "the connection ended in the middle of the answer")
            self.buffer += piece

    def take(self, count, into):
        """Exactly `count` bytes, appended to `into`, from the buffer and then the connection in pieces."""
        have = bytearray(self.buffer[:count])
        del self.buffer[:count]
        while len(have) < count:
            piece = self.more(min(_PIECE, count - len(have)))
            if not piece:
                raise _no("dl-response", "the connection ended before the whole body came")
            have += piece
        into += have


class Download:
    """V4. `hosts` are the lines of hosts.txt of the index on `main`. `resolve(host, timeout)` gives the addresses of a host
    (text) in at most `timeout` seconds, or raises `TimeoutError`. `connect(host, port, address, timeout)` opens a TLS
    connection to ONE address for the name `host` (the certificate has to be valid for the name; the address is where the
    packets go) and gives an object with `sendall`, `recv`, `settimeout` and `close`, as a socket has. `clock()` is
    seconds, never going back. With fakes for these three, every rule can be tried without a network.

    `fetch(url, size)` returns the body, or raises `Stop`. Each URL, the first and every redirect, has to be `https` on
    port 443 at a host of `hosts`, with the form of a `url` of the index (a redirect may also have a query), and the host's
    addresses all have to be public (one that is not refuses the host, whatever else it says). The connection goes to one
    of the addresses that were checked, never to the name again. Redirects: at most three. The time limit is for all of it,
    the lookups included. The body: at most `max_bytes` and at most `size` bytes, and the read stops at the first byte past
    it. No reason has a word that the server said."""

    def __init__(self, resolve, connect, hosts, clock=time.monotonic, *, seconds=MOST_SECONDS, max_bytes=MOST_ARCHIVE,
                 redirects=MOST_REDIRECTS):
        self._resolve, self._connect, self._clock, self._hosts = resolve, connect, clock, tuple(hosts)
        self._seconds, self._max_bytes, self._redirects = seconds, max_bytes, redirects

    def fetch(self, url, size=None):
        deadline = self._clock() + self._seconds
        current, followed = url, 0
        while True:
            host, path = _target(current, self._hosts, redirect=followed > 0)
            connection = self._open(host, self._addresses(host, deadline), deadline)
            try:
                wire = _Wire(connection, deadline, self._clock)
                status, headers = self._ask(wire, host, path)
                if status in _REDIRECTS:
                    if followed == self._redirects:
                        raise _no("dl-redirects", "the answer is a redirect after %d redirects, and at most %d are followed" % (followed, self._redirects))
                    followed += 1
                    current = self._location(host, headers)
                    continue
                if status != 200:
                    raise _no("dl-status", "the answer is %d, and only 200 and a redirect are taken" % status)
                return self._body(wire, headers, size)
            finally:
                try:
                    connection.close()
                except OSError:
                    pass

    def _addresses(self, host, deadline):
        remaining = deadline - self._clock()
        if remaining <= 0:
            raise _no("dl-timeout", "the download took longer than the time limit")
        try:
            found = self._resolve(host, remaining)
        except TimeoutError:
            raise _no("dl-timeout", "the download took longer than the time limit") from None
        except OSError as error:
            raise _no("dl-unreachable", "the host %s does not resolve (%s)" % (q(host), type(error).__name__)) from None
        if type(found) not in (list, tuple) or not 1 <= len(found) <= MOST_ADDRESSES or any(type(it) is not str for it in found):
            raise _no("dl-unreachable", "the host %s has no usable answer from the resolver" % q(host))
        for address in found:
            problem = address_problem(address)
            if problem:
                raise _no("dl-host-private", "the host %s resolves to an address that is not public, or no address at all" % q(host))
        return list(dict.fromkeys(found))

    def _open(self, host, addresses, deadline):
        last = "no address"
        for address in addresses[:MOST_TRIES]:
            remaining = deadline - self._clock()
            if remaining <= 0:
                raise _no("dl-timeout", "the download took longer than the time limit")
            try:
                return self._connect(host, _PORT, address, remaining)
            except OSError as error:
                last = type(error).__name__
        raise _no("dl-unreachable", "no connection to %s (%s)" % (q(host), last))

    def _ask(self, wire, host, path):
        request = "GET %s HTTP/1.1\r\nHost: %s\r\nUser-Agent: crate-index-validator\r\nAccept: */*\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n" % (
            path, host)
        try:
            wire.connection.sendall(request.encode("ascii"))
        except OSError as error:
            raise _no("dl-unreachable", "the connection failed while sending (%s)" % type(error).__name__) from None
        while b"\r\n\r\n" not in wire.buffer:
            if len(wire.buffer) > MOST_HEAD:
                raise _no("dl-response", "the header of the answer is longer than %d bytes" % MOST_HEAD)
            piece = wire.more(_PIECE)
            if not piece:
                raise _no("dl-response", "the connection ended before the header of the answer did")
            wire.buffer += piece
        end = wire.buffer.index(b"\r\n\r\n")
        head = bytes(wire.buffer[:end])
        del wire.buffer[:end + 4]
        lines = head.split(b"\r\n")
        found = _STATUS_LINE.fullmatch(lines[0]) if len(head) <= MOST_HEAD and len(lines) <= 101 else None
        if not found:
            raise _no("dl-response", "the first line of the answer is not an HTTP/1 status line, or the header is too long")
        headers = {}
        for line in lines[1:]:
            header = _HEADER_LINE.fullmatch(line)
            if not header:
                raise _no("dl-response", "a header line of the answer is not `name: value`")
            headers.setdefault(header.group(1).lower().decode("ascii"), []).append(header.group(2).decode("ascii"))
        return int(found.group(1)), headers

    def _location(self, host, headers):
        """The absolute URL of a redirect: an `https://` URL, or a path from the root on the same host."""
        values = headers.get("location", [])
        if len(values) != 1 or not values[0] or len(values[0]) > MOST_LOCATION:
            raise _no("dl-redirect-form", "the redirect has no `Location`, or more than one, or one that is empty or too long")
        where = values[0]
        if where.startswith("https://"):
            return where
        if _SCHEME.match(where):
            raise _no("dl-scheme", "the redirect goes to a URL that is not https://")
        if where.startswith("/") and not where.startswith("//"):
            return "https://%s%s" % (host, where)
        raise _no("dl-redirect-form", "the redirect goes to something that is neither an https:// URL nor a path from the root")

    def _body(self, wire, headers, size):
        top = self._max_bytes if size is None else min(self._max_bytes, size)

        def check(length):
            if length > self._max_bytes:
                raise _no("dl-too-big", "the body has more than %d bytes" % self._max_bytes)
            if length > top:
                raise _no("dl-length", "the body has more than the %d bytes that the record's `size` says" % size)

        if any(it.strip().lower() not in ("", "identity") for it in headers.get("content-encoding", [])):
            raise _no("dl-response", "the answer has a content encoding, and the archive is taken as it is")
        coding, lengths = headers.get("transfer-encoding"), headers.get("content-length")
        if coding and lengths:
            raise _no("dl-response", "the answer has both a Transfer-Encoding and a Content-Length")
        body = bytearray()
        if coding:
            if [it.strip().lower() for it in coding] != ["chunked"]:
                raise _no("dl-response", "the answer has a Transfer-Encoding that is not `chunked`")
            while True:
                found = re.fullmatch(rb"[0-9a-fA-F]{1,8}", wire.line())
                if not found:
                    raise _no("dl-response", "a chunk of the answer has no size, or one with an extension")
                count = int(found.group(0), 16)
                if count == 0:
                    break
                check(len(body) + count)
                wire.take(count, body)
                if wire.line() != b"":
                    raise _no("dl-response", "a chunk of the answer does not end in CRLF")
            trailer = 0
            while wire.line() != b"":
                trailer += 1
                if trailer > 100:
                    raise _no("dl-response", "the answer has too many trailer lines")
            return bytes(body)
        if lengths:
            if len(set(lengths)) != 1 or not re.fullmatch(r"[0-9]{1,18}", lengths[0]):
                raise _no("dl-response", "the answer has a Content-Length that is not one whole number")
            count = int(lengths[0])
            check(count)
            if len(wire.buffer) > count:
                raise _no("dl-response", "the answer has more bytes than its Content-Length says")
            wire.take(count, body)
            return bytes(body)
        body += wire.buffer
        wire.buffer.clear()
        check(len(body))
        while True:
            piece = wire.more(min(_PIECE, top + 1 - len(body)))
            if not piece:
                return bytes(body)
            body += piece
            check(len(body))


def download_archive(downloader, record):
    """V4 for one record: the bytes of its archive, when they are what the record says (length and SHA-256)."""
    data = downloader.fetch(record["url"], record["size"])
    _same_size_as(record, data)
    return data


def check_download(downloader, name, record):
    """V4 to V6 for one `version` record by download: (the verdict, the SHA-256 of the bytes that came, or None when none
    came). The bot's `validate` and a later `recheck` job both run this, so that the hash that each saw can be compared."""
    digest = None
    try:
        data = downloader.fetch(record["url"], record["size"])
        digest = hashlib.sha256(data).hexdigest()
        found = check_archive(data, name, record["vers"], record)
    except Stop as stop:
        return Verdict(stop.status, stop.code, stop.detail), digest
    return _archive_ok(name, record, found), digest


def _archive_ok(name, record, found):
    return Verdict("ok", "", "the archive of %s %s has %d entries and %d bytes when read, and the record is the one made from its manifest" % (
        name, record["vers"], found.entries, found.unpacked))


def system_resolve(host, timeout):
    """The real lookup, for the command line: every address of `host`, in at most `timeout` seconds. `getaddrinfo` cannot be
    interrupted, so it runs in a thread that is given up on (it is a daemon, and the job ends with the command). Not run by
    a test against a real name."""
    import socket
    import threading
    box = []

    def look():
        try:
            box.append(sorted({info[4][0] for info in socket.getaddrinfo(host, None, type=socket.SOCK_STREAM)}))
        except OSError as error:
            box.append(error)
    thread = threading.Thread(target=look, daemon=True)
    thread.start()
    thread.join(timeout)
    if thread.is_alive() or not box:
        raise TimeoutError("the lookup took longer than the time limit")
    if isinstance(box[0], OSError):
        raise box[0]
    return box[0]


def system_connect(host, port, address, timeout):
    """The real connection, for the command line: TCP to `address` (no proxy is read from the environment), then TLS 1.2 or
    later for the name `host` with the system's certificates and the check of the name. Not run against a real server."""
    import socket
    import ssl
    sock = socket.create_connection((address, port), timeout)
    try:
        sock.settimeout(timeout)
        context = ssl.create_default_context()
        context.minimum_version = ssl.TLSVersion.TLSv1_2
        return context.wrap_socket(sock, server_hostname=host)
    except BaseException:
        sock.close()
        raise


# ---------------------------------------------------------------------------------------------------------------------
# The command line.


class _Parser(argparse.ArgumentParser):
    def error(self, message):
        self.print_usage(sys.stderr)
        sys.stderr.write("crate_index: %s\n" % message)
        sys.exit(EXIT_UNREADABLE)


def _number(text):
    if not re.fullmatch(r"[0-9]{1,18}", text):
        raise argparse.ArgumentTypeError("%r is not a whole number" % text)
    return int(text)


def _account(text):
    found = re.fullmatch(r"([0-9]{1,18})=(%s)" % _LOGIN.pattern, text)
    if not found:
        raise argparse.ArgumentTypeError("%r is not ID=LOGIN" % text)
    return int(found.group(1)), found.group(2)


def _head(text):
    if not re.fullmatch(r"[0-9a-f]{40}", text):
        raise argparse.ArgumentTypeError("%r is not a commit (40 lower case hex digits)" % text)
    return text


def explain():
    width = max(len(code) for code in CODES)
    return "\n".join("%-*s  %-5s %-6s %s" % (width, code, rule, status, words) for code, (rule, status, words) in CODES.items())


def explain_archive():
    width = max(len(code) for code in ARCHIVE_CODES)
    return "\n".join("%-*s  %-5s %-6s %s" % (width, code, rule, status, words) for code, (rule, status, words) in ARCHIVE_CODES.items())


def _archive_command(args):
    """The `archive` subcommand: V4 to V6 for one record, from a file or by download. Returns the verdict and the SHA-256 of
    the archive that was read (None if none was). The real network is only here."""
    with open(args.record, "rb") as file:
        raw = file.read(MOST_RECORD + 2)
    if not raw.endswith(b"\n") or len(raw) > MOST_RECORD + 1:
        raise ValueError("the record file has to be one line that ends in a newline, of at most %d bytes" % MOST_RECORD)
    record = parse_line(raw[:-1], args.name, "the record file")
    if record["t"] != "version":
        raise ValueError("the record file has a `%s` record, and `archive` takes a `version` record" % record["t"])
    if args.download:
        if args.index is None:
            raise ValueError("--download needs --index, the folder of the index on main, for its hosts.txt")
        hosts = read_hosts(DirTree(args.index))
        return check_download(Download(system_resolve, system_connect, hosts), args.name, record)
    with open(args.file, "rb") as file:
        data = file.read(MOST_ARCHIVE + 1)
    digest = hashlib.sha256(data).hexdigest()
    try:
        return _archive_ok(args.name, record, check_archive(data, args.name, record["vers"], record)), digest
    except Stop as stop:
        return Verdict(stop.status, stop.code, stop.detail), digest


def _print(verdict, as_json, extra=None):
    if as_json:
        print(json.dumps(dict(extra or {}, **verdict.as_dict()), ensure_ascii=True, separators=(",", ":")))
    else:
        print(verdict.line())
    return STATUS_EXIT[verdict.status]


def main(argv=None):
    parser = _Parser(prog="crate_index.py", description="The package index: validator V1 to V3 and record builder.")
    parser.add_argument("--explain", action="store_true", help="print every reason code with its rule and words")
    parser.add_argument("--explain-archive", action="store_true", help="the same for the codes of V4 to V6")
    sub = parser.add_subparsers(dest="command")
    p = sub.add_parser("check", help="V1 to V3 for the change from OLD to NEW")
    p.add_argument("old")
    p.add_argument("new")
    p.add_argument("--author", type=_number, required=True)
    p.add_argument("--approved", type=_number, action="append", default=[])
    p.add_argument("--approved-login", type=_account, action="append", default=[])
    p.add_argument("--recent-new-names", type=_number)
    p.add_argument("--author-login")
    p.add_argument("--json", action="store_true")
    p = sub.add_parser("lint", help="check a whole index folder")
    p.add_argument("index")
    p.add_argument("--json", action="store_true")
    p = sub.add_parser("archive", help="V4 to V6 for the archive of one record")
    p.add_argument("name")
    p.add_argument("record")
    where = p.add_mutually_exclusive_group(required=True)
    where.add_argument("--file")
    where.add_argument("--download", action="store_true")
    p.add_argument("--index", help="with --download: the folder of the index on main, for its hosts.txt")
    p.add_argument("--number", type=_number, help="the pull request: it is only passed on to the JSON")
    p.add_argument("--head", type=_head, help="its head commit, 40 hex digits: it is only passed on to the JSON")
    p.add_argument("--json", action="store_true")
    p = sub.add_parser("build", help="the index line of a version, from its manifest")
    p.add_argument("manifest")
    p.add_argument("--url", required=True)
    p.add_argument("--sha256", required=True)
    p.add_argument("--size", type=_number, required=True)
    p.add_argument("--license", required=True)
    p.add_argument("--description")
    p.add_argument("--repository")
    args = parser.parse_args(argv)
    if args.explain or args.explain_archive:
        print(explain() if args.explain else explain_archive())
        return 0
    if args.command is None:
        parser.error("say check, lint, archive or build, or --explain")
    try:
        if args.command == "archive":
            verdict, digest = _archive_command(args)
            return _print(verdict, args.json, {"number": args.number, "head": args.head, "archive_sha256": digest})
        if args.command == "build":
            with open(args.manifest, "rb") as file:
                data = file.read(MOST_MANIFEST + 1)
            if len(data) > MOST_MANIFEST:
                raise refuse("manifest-form", "the manifest has more than %d bytes" % MOST_MANIFEST)
            try:
                text = data.decode("utf-8")
            except UnicodeDecodeError:
                raise refuse("utf8", "the manifest is not UTF-8") from None
            line = build_version(read_manifest(text), url=args.url, sha256=args.sha256, size=args.size, license=args.license,
                                 description=args.description, repository=args.repository)
            sys.stdout.buffer.write(line)
            sys.stdout.buffer.flush()
            return 0
        if args.command == "lint":
            return _print(lint(DirTree(args.index)), args.json)
        return _print(check(DirTree(args.old), DirTree(args.new), author=args.author, approved=args.approved,
                            recent_new_names=args.recent_new_names, author_login=args.author_login,
                            logins=dict(args.approved_login)), args.json)
    except Stop as stop:
        if args.command == "build":
            sys.stderr.write("%s %s: %s\n" % (stop.status, stop.code, stop.detail))
            return STATUS_EXIT[stop.status]
        extra = {"number": args.number, "head": args.head, "archive_sha256": None} if args.command == "archive" else None
        return _print(Verdict(stop.status, stop.code, stop.detail), getattr(args, "json", False), extra)
    except (OSError, ValueError) as error:
        sys.stderr.write("crate_index: cannot read the input: %s%s\n" % (type(error).__name__, ": %s" % error if isinstance(error, ValueError) else ""))
        return EXIT_UNREADABLE
    except Exception as error:  # a bug here must never look like a verdict
        sys.stderr.write("crate_index: internal error (%s); this is a bug, not a verdict\n" % type(error).__name__)
        return EXIT_BUG


if __name__ == "__main__":
    sys.exit(main())
