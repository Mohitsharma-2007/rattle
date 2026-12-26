#!/usr/bin/env python3
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0

"""check.py STD_SRC [--write]

A hand-written Windows twin (`NAME.windows.rt`) is a copy of its original (`NAME.rt`) with a few lines changed. For each
pair named in `PAIRS` this checks two things.

1. The public interface is the same. The interface of a file is its text with every function body cut out: the item
   headers and their contracts (`requires`, `ensures`, `spec`, `always`, `ghost`, `panics_only_if`, ...) stay. The two
   interfaces may differ only on the lines of `INTERFACE_DIFFERENCES`, each with its reason, and they have to differ on
   exactly those.
2. Every other difference is listed. The unified diff between the original and the twin is kept in `twins/NAME.diff`;
   a change of the original (new lines, a changed contract) or of the twin that is not in that file fails the check, so
   that whoever changes `env.rt` reads the twin next to it. `--write` writes the files again."""
import difflib
import os
import re
import sys

PAIRS = {
    "env": ("env.rt", "env.windows.rt"),
    "strings": ("env/strings.rt", "env/strings.windows.rt"),
    "lookup": ("net/lookup.rt", "net/lookup.windows.rt"),
    "settings": ("net/dns/settings.rt", "net/dns/settings.windows.rt"),
    "signal": ("signal.rt", "signal.windows.rt"),
    "control": ("fs/control.rt", "fs/control.windows.rt"),
}

# What the interfaces of a pair may differ in: (pair, a line of the original, its line in the twin, the reason).
# An empty twin line means the line is gone. Lines that are only comments are not part of an interface.
INTERFACE_DIFFERENCES = {
    "control": [
        ("use crate::fs::{AsPath, File, Metadata, OpenOptions, Permissions};",
         "use crate::fs::{AsPath, File, Metadata, OpenOptions, Permissions, metadata};", "copy asks the size of the target"),
        ("use crate::fs::system::to_unit;", "use crate::fs::system::{to_string, to_unit};", "copy makes the paths that Windows takes"),
    ],
    "signal": [
        ('use core::marker::Model;\nuse core::mem::ManuallyDrop;\nuse crate::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd, RawFd};\nuse crate::os::linux;\nuse crate::thread;\nconst SIG_BLOCK: u32 = 0;\nconst NEW_DESCRIPTOR: u32 = 0xffff_ffff;\nconst SFD_CLOEXEC: u32 = 0x8_0000;', '', 'the signalfd, the signal mask and the check for a started thread are gone'),
        ('', 'use core::sync::atomic::{AtomicU32, Ordering};\nuse crate::os::windows::error::errno_of;\nuse crate::os::windows::kernel32::{GetLastError, SetConsoleCtrlHandler};\nuse crate::sync::futex;\nconst CTRL_C_EVENT: u32 = 0;\nconst CTRL_BREAK_EVENT: u32 = 1;\nconst CTRL_CLOSE_EVENT: u32 = 2;\nstatic WANTED: AtomicU32 = AtomicU32::new(0);\nstatic PENDING: AtomicU32 = AtomicU32::new(0);\nstatic ARRIVALS: AtomicU32 = AtomicU32::new(0);\nstatic NEVER: AtomicU32 = AtomicU32::new(0);\nconst NOT_YET: u32 = 0;\nconst ADDING: u32 = 1;\nconst ADDED: u32 = 2;\nstatic HANDLER: AtomicU32 = AtomicU32::new(NOT_YET);\nfn event_of(signal: Signal) -> Option<u32>\nfn signal_of(event: u32) -> Option<Signal>\nextern "win64" fn on_event(event: u32) -> i32\n#[unconfined]\nfn install() -> io::Result<()>', 'the console handler, its state and the helpers that read it are new'),
        ("pub struct Signals(OwnedFd);\nimpl Model for Signals {\n    ghost Value = { ℕ };\n    ghost Signals = { λ file. file.descriptor };\nimpl Drop for Signals {\n    #[partial]\n    #[never_panics]\n    #[unconfined]\n    fn drop(&mut self);\n}\nimpl AsFd for Signals {\n    fn as_fd(&self) -> BorrowedFd<'_>\n}\nimpl AsRawFd for Signals {\n    fn as_raw_fd(&self) -> RawFd\n}", '#[derive(Drop)]\npub struct Signals {\n    events: u32,', 'a subscription is a set of events, not a descriptor, so there is no `Model`, `Drop` body, `AsFd` or `AsRawFd`'),
        ('        always io { specs.io.Own (specs.signals.IsSubscribing signals.now io.old) io.log }\n        ensures io { specs.signals.Subscribes signals.now io.old io.new result }\n    {\n        always io { specs.io.Own (specs.signals.IsWaiting self.now io.old) io.log }\n        ensures io { (it : specs.signals.IsWaiting self.now io.old io.new) × specs.signals.Gives it.last.call result }\n    {\n        always io { specs.io.Own (specs.linux.Appends (specs.signals.closing self) io.old) io.log }\n        ensures io { specs.signals.Answers (specs.signals.closing self) io.old io.new result }\n    {', '', 'the clauses about the log of Linux system calls do not hold for Windows'),
        ('#[never_panics]\nfn set_of(signals: &[Signal]) -> [u8; 8]\n    ensures value { result ≡ specs.signals.as_bytes (specs.signals.bits signals.now) }\n    ensures allowed { specs.linux.may_start "rt_sigprocmask_block" [ result ] ≡ true }\n{', '', '`set_of` makes the signal mask of Linux and is gone'),
    ],
    "env": [
        ("    pub const FAMILY: &str = \"unix\";", "    pub const FAMILY: &str = \"windows\";", "the constants of the target"),
        ("    pub const OS: &str = \"linux\";", "    pub const OS: &str = \"windows\";", "the constants of the target"),
        ("    pub const DLL_EXTENSION: &str = \"so\";", "    pub const DLL_EXTENSION: &str = \"dll\";", "the constants of the target"),
        ("    pub const DLL_PREFIX: &str = \"lib\";", "    pub const DLL_PREFIX: &str = \"\";", "the constants of the target"),
        ("    pub const DLL_SUFFIX: &str = \".so\";", "    pub const DLL_SUFFIX: &str = \".dll\";", "the constants of the target"),
        ("    pub const EXE_EXTENSION: &str = \"\";", "    pub const EXE_EXTENSION: &str = \"exe\";", "the constants of the target"),
        ("    pub const EXE_SUFFIX: &str = \"\";", "    pub const EXE_SUFFIX: &str = \".exe\";", "the constants of the target"),
        ("const NAMES_HAVE_SIGNS: bool = true;", "const NAMES_HAVE_SIGNS: bool = false;", "a name ends at the first `=` after its first byte"),
        ("", "use crate::os::windows::env::{environment, inputs};", "the twin reads `inputs::ensure` and compares names"),
        ("fn after_name(mut name: &[u8], mut entry: &'static [u8]) -> Option<&'static [u8]>", "fn after_name(name: &[u8], entry: &'static [u8]) -> Option<&'static [u8]>", "private; the twin does not walk `name` and `entry` away"),
    ],
    "lookup": [
        ("", "use crate::os::windows::net::{names, resolve};", "the hosts file's place, and which names are `localhost`"),
    ],
    "settings": [
        ("use crate::fs;", "", "of_system no longer reads /etc/resolv.conf, and an interface is not named by a file"),
        ("use crate::io::{self, ErrorKind};", "use crate::io;", "ErrorKind was for the missing resolv.conf"),
        ("use crate::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV6, parse};",
         "use crate::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6, parse};", "of_system makes an IPv6 server"),
        ("", "use crate::os::windows::net::resolve;", "of_system asks Windows for the servers"),
        ("use crate::string::String;", "", "index_of_name built a path"),
        ("#[partial]", "", "index_of_name is gone with /sys/class/net"),
        ("#[never_panics]", "", "index_of_name is gone with /sys/class/net"),
        ("#[unconfined]", "", "index_of_name is gone with /sys/class/net"),
        ("fn index_of_name(name: &str) -> Option<u32>", "", "there is no /sys/class/net on Windows"),
    ],
    "strings": [
        ("", "use crate::os::windows::env::buffers::next_size;", "temp_dir's buffer grows by `next_size`, which ends"),
        ("", "use crate::os::windows::kernel32::GetTempPathW;", "temp_dir calls GetTempPathW"),
        ("", "use crate::os::windows::wide::from_wide_lossy;", "temp_dir turns UTF-16 into UTF-8"),
        ("use crate::fs;", "", "home_dir no longer reads /etc/passwd"),
        ("use crate::os::linux;", "", "home_dir no longer asks getuid"),
        ("#[partial]", "", "listed_home is gone with /etc/passwd"),
        ("", "#[partial]\n#[unconfined]", "temp_dir calls Windows, so it is partial and unconfined, as home_dir is"),
        ("fn listed_home(line: &[u8], user: u32) -> Option<&[u8]>", "", "listed_home is gone with /etc/passwd"),
        ("    rest: Option<&'a [u8]>,", "    rest: &'a [u8],\n    owes: bool,", "private fields of SplitPaths: a list with an empty piece is not the same as an ended one"),
        ("    ghost SplitPaths = { λ rest. specs.env.bytes_of rest };",
         "    ghost SplitPaths = { λ rest owes. specs.env.bytes_of (Some rest) };", "the model of the private fields"),
    ],
}
KEYWORD = re.compile(r"^\s*(pub\s+)?(const\s+)?(unsafe\s+)?(extern\s+\"[^\"]*\"\s+)?fn\b")


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def interface(text):
    """The lines of `text` outside function bodies, comments left out."""
    out = []
    lines = text.split("\n")
    i = 0
    while i < len(lines):
        line = lines[i]
        if KEYWORD.match(line):
            # The header runs to the line that opens the body: a `{` that nothing closes on its line.
            while True:
                out.append(lines[i])
                if lines[i].count("{") > lines[i].count("}"):
                    break
                if lines[i].rstrip().endswith(";"):
                    # A function without a body (`fn drop(&mut self);`): its header ends here.
                    break
                i += 1
            if lines[i].strip() != "{":
                out[-1] = re.sub(r"\s*\{$", "", lines[i])
            depth = lines[i].count("{") - lines[i].count("}")
            while depth > 0:
                i += 1
                depth += lines[i].count("{") - lines[i].count("}")
        elif line.strip() and not line.strip().startswith("//"):
            out.append(line)
        i += 1
    return out


def main():
    std = sys.argv[1]
    write = "--write" in sys.argv
    here = os.path.dirname(os.path.abspath(__file__))
    bad = []
    for name, (original, twin) in PAIRS.items():
        a, b = read(os.path.join(std, original)), read(os.path.join(std, twin))
        # 1. The interface.
        ia, ib = interface(a), interface(b)
        allowed = INTERFACE_DIFFERENCES[name]
        differ = [l for l in difflib.unified_diff(ia, ib, lineterm="", n=0)
                  if l[:1] in "+-" and l[:3] not in ("+++", "---")]
        expected = []
        for before, after, _why in allowed:
            expected += [("-" + x) for x in before.split("\n") if x] + [("+" + x) for x in after.split("\n") if x]
        if sorted(differ) != sorted(expected):
            extra = [l for l in differ if l not in expected]
            missing = [l for l in expected if l not in differ]
            bad.append(f"{twin}: the interface differs from {original} on lines that are not allowed {extra}, "
                       f"or lacks allowed ones {missing}")
        # 2. The diff.
        diff = "".join(l.rstrip() + "\n"
                       for l in difflib.unified_diff(a.split("\n"), b.split("\n"), original, twin, lineterm="", n=1))
        path = os.path.join(here, name + ".diff")
        if write:
            with open(path, "w", encoding="utf-8", newline="\n") as f:
                f.write(diff)
        elif read(path) != diff:
            bad.append(f"{twin} or {original} changed: the difference between them is not twins/{name}.diff any more "
                       "(read it, then --write)")
    for message in bad:
        print(message)
    if not bad:
        print("twins: the interfaces are the same but for the listed lines, "
              "and the differences are those of twins/*.diff")
    sys.exit(1 if bad else 0)


main()
