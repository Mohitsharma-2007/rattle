#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Check the release archive on the signing runner without unpacking or running it.

The archive, SHA256SUMS and VERSION all come from the same job. Compare the
tools with the compiler hash recorded before the build and the tagged source,
then compare the whole archive with the hash recorded before the trial.
"""
import hashlib
import sys
import tarfile
from pathlib import Path

PACKAGE = "rattle-x86_64-linux"


def sha256(file):
    result = hashlib.sha256()
    for chunk in iter(lambda: file.read(1024 * 1024), b""):
        result.update(chunk)
    return result.hexdigest()


def verify(archive, compiler, cargo, tested, tag, commit):
    if cargo.is_symlink() or not cargo.is_file():
        raise ValueError("the tagged cargo-rattle must be a regular file")
    with cargo.open("rb") as source:
        tools = {"rattle": compiler, "cargo-rattle": sha256(source)}
    version = f"{tag}\ncommit {commit}\nrattle sha256 {compiler}\nplatform x86_64-linux\n".encode()
    # Match the seven crates and six outputs that package.sh copies. A
    # successful hello program need not use every one of these files.
    library = {f"std/{crate}.{ext}"
               for crate in ("core", "os", "access", "heap", "global", "alloc", "std")
               for ext in ("rti", "rtc", "rtg", "rtb", "rts", "rto")}
    seen = set()
    directories = set()
    # GNU tar reads all gzip members. Use GzipFile through r:gz for the
    # same behavior. The r|gz stream reader can stop after the first
    # member, missing a later entry that replaces a verified executable.
    with tarfile.open(archive, "r:gz") as tar:
        for member in tar:
            name = member.name
            parts = name.split("/")
            if (parts[0] != PACKAGE or any(p in ("", ".", "..") for p in parts)
                    or "\\" in name or not name.isprintable()):
                raise ValueError(f"unsafe path {name!r}")
            if name in seen:
                raise ValueError(f"duplicate path {name!r}")
            seen.add(name)
            # package.sh writes each directory before its children.
            if name != PACKAGE and name.rpartition("/")[0] not in directories:
                raise ValueError(f"missing parent directory for {name!r}")
            if member.isdir() and member.mode == 0o755 and member.size == 0:
                directories.add(name)
                continue
            path = "/".join(parts[1:])
            if member.type != tarfile.REGTYPE or member.mode != (0o755 if path in tools else 0o644):
                raise ValueError(f"unexpected file type or mode for {name!r}")
            if path in tools:
                if sha256(tar.extractfile(member)) != tools[path]:
                    tool = "compiler" if path == "rattle" else path
                    raise ValueError(f"{tool} differs from the release input")
            elif path == "VERSION":
                if member.size != len(version) or tar.extractfile(member).read() != version:
                    raise ValueError("VERSION differs from the tag, commit or compiler hash")
            elif path not in ("LICENSE", "NOTICE") and path not in library and not path.startswith("licenses/"):
                raise ValueError(f"unexpected file {name!r}")

    files = seen - directories
    for path in (*tools, "VERSION", "LICENSE", "NOTICE", *sorted(library)):
        if f"{PACKAGE}/{path}" not in files:
            raise ValueError(f"missing file {path}")
    if not any(name.startswith(f"{PACKAGE}/licenses/") and
               name.rpartition("/")[2].startswith(("LICENSE", "LICENCE")) for name in files):
        raise ValueError("missing file under licenses/")
    with archive.open("rb") as file:
        if sha256(file) != tested:
            raise ValueError("the archive does not match the tested package")


if __name__ == "__main__":
    if len(sys.argv) != 7:
        sys.exit("usage: verify_package.py ARCHIVE COMPILER_SHA256 CARGO_RATTLE TESTED_SHA256 TAG COMMIT")
    _, archive, compiler, cargo, tested, tag, commit = sys.argv
    try:
        verify(Path(archive), compiler, Path(cargo), tested, tag, commit)
    except (EOFError, OSError, ValueError, tarfile.TarError) as error:
        sys.exit(f"verify_package.py: {error}")
