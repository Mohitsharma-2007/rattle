# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""`app package --msi` read and installed by programs that are not ours.

Without a word after it (macOS or Linux, with msitools and cabextract):

1. package a program with an icon and a resource whose name is not ASCII;
2. `msiinfo` reads the tables and what the package says of itself;
3. `cabextract` checks the cabinet, and `msiextract` unpacks the files whole;
4. the same input gives the same bytes, in another folder and a second later.

With `--install`, on Windows as an administrator, Windows itself:

1. installs a package, whose program finds its resources, with its entries in the
   Start menu and in the list of installed apps;
2. repairs it when a file is gone;
3. replaces it by a newer version, also when only the old program names a version
   inside, and by another build of the same version;
4. refuses an older version and leaves the newer one whole;
5. removes it, with nothing left.

That changes the computer it runs on, so it is meant for one that is thrown away,
and it refuses to start where the app's folder is already there.

Run: python3 -B stack/app/msi.py [--install]
"""

import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from package import png  # noqa: E402
from test import build  # noqa: E402

NAME = "Hello & co"
PROGRAM = r"""fn main() {
    let program = std::env::current_exe().unwrap();
    let file = program.parent().unwrap().parent().unwrap().join("Resources").join("deep").join("gr\u{fc}\u{df}e.txt");
    print!("{} {}", env!("HELLO"), std::fs::read_to_string(file).unwrap());
}
"""


def say(*command, folder=None):
    done = subprocess.run(command, capture_output=True, cwd=folder)
    assert done.returncode == 0, (command, done.stdout, done.stderr)
    return done.stdout.decode()


def make(command, work, program, version="1.2", greeting="hello from the app", more=()):
    """The app in the new folder `work`, with the files `more` beside its greeting: the package's path."""
    (work / "files/deep").mkdir(parents=True)
    (work / "hello.exe").write_bytes(program)
    (work / "files/deep/gr\u00fc\u00dfe.txt").write_text(greeting)
    for name in more:
        (work / "files" / name).write_text(name)
    (work / "icon.png").write_bytes(png(256))
    (work / "app.json").write_text(json.dumps({
        "name": NAME, "id": "com.example.hello", "version": version, "icon": "icon.png", "resources": "files",
        "copyright": "Copyright 2026 Example", "maintainer": "Example <hello@example.com>", "description": "Says hello"}))
    say(command, "package", work / "hello.exe", "--msi", "--config", work / "app.json", "--out", work / "dist")
    made = work / f"dist/{NAME}-{version}-x64.msi"
    assert [p.name for p in (work / "dist").iterdir()] == [made.name]
    return made


def table(msi, name):
    """The rows of a table, after its three lines of names and kinds. What a stream holds is put beside the package."""
    return [line.split("\t") for line in say("msiinfo", "export", msi, name, folder=msi.parent).replace("\r", "").splitlines()[3:]]


def read():
    with tempfile.TemporaryDirectory() as work:
        work = Path(work).resolve()
        (work / "out").mkdir()
        command = build(work / "out")
        # The start of a program for x86-64, as no Windows linker is needed here.
        program = b"MZ".ljust(60, b"\0") + struct.pack("<I", 64) + b"PE\0\0" + struct.pack("<H", 0x8664) + bytes(range(256)) * 400
        msi = make(command, work / "one", program)

        about = say("msiinfo", "suminfo", msi)
        for line in (f"Subject: {NAME}", "Author: Example", "Template: x64;1033", "Version: 200 (c8)", "Source: 2 (2)"):
            assert line in about, (line, about)
        properties = dict(table(msi, "Property"))
        assert (properties["ProductName"], properties["ProductVersion"], properties["Manufacturer"]) == (NAME, "1.2", "Example")
        assert properties["ProductCode"] in properties["ProductCode"].upper() and properties["ProductCode"] not in about
        tables = say("msiinfo", "tables", msi).split()
        rows = {name: len(table(msi, name)) for name in tables if not name.startswith("_")}
        assert (rows["File"], rows["Component"], rows["Shortcut"], rows["Upgrade"], rows["Icon"]) == (2, 2, 1, 2, 1), rows
        print(f"ok msiinfo reads the {len(rows)} tables, which say what the settings said")

        cabinet = work / "app.cab"
        cabinet.write_bytes(subprocess.run(["msiinfo", "extract", msi, "app.cab"], capture_output=True, check=True).stdout)
        said = say("cabextract", "-t", cabinet)
        assert "All done, no errors" in said, said
        root = work / "root"
        say("msiextract", "-C", root, msi)
        files = {str(p.relative_to(root)): p.read_bytes() for p in root.rglob("*") if p.is_file()}
        home = [name for name in files if name.endswith("bin/hello.exe")][0][:-len("bin/hello.exe")]
        assert files == {
            f"{home}bin/hello.exe": program,
            f"{home}Resources/deep/gr\u00fc\u00dfe.txt": b"hello from the app",
        }, list(files)
        assert home == f"{NAME}/", home
        print("ok cabextract finds no fault in the cabinet, and msiextract unpacks each file whole")

        time.sleep(1.1)
        assert make(command, work / "two", program).read_bytes() == msi.read_bytes()
        print("ok the same input gives the same bytes")


def versioned(path):
    """Writes a resource that gives a program the file version 9.9, for the linker."""
    key = "VS_VERSION_INFO\0".encode("utf-16-le")
    fixed = struct.pack("<13I", 0xfeef04bd, 0x10000, 9 << 16 | 9, 0, 9 << 16 | 9, 0, 0x3f, 0, 0x40004, 1, 0, 0, 0)
    value = b"".ljust(2, b"\0") + fixed
    data = struct.pack("<HHH", 6 + len(key) + len(value), len(fixed), 0) + key + value

    def one(data, kind, name):
        return struct.pack("<IIHHHHIHHII", len(data), 32, 0xffff, kind, 0xffff, name, 0, 0x30, 0x409, 0, 0) + data.ljust((len(data) + 3) // 4 * 4, b"\0")

    path.write_bytes(one(b"", 0, 0) + one(data, 16, 1))


def installed():
    """The entries of the list of installed apps with our name: their values."""
    import winreg
    found = []
    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", 0, winreg.KEY_READ | winreg.KEY_WOW64_64KEY) as top:
        for at in range(winreg.QueryInfoKey(top)[0]):
            with winreg.OpenKey(top, winreg.EnumKey(top, at)) as key:
                values = dict(winreg.EnumValue(key, n)[:2] for n in range(winreg.QueryInfoKey(key)[1]))
            if values.get("DisplayName") == NAME:
                found.append(values)
    return found


def product_icon():
    """Where Windows keeps the icon that its list of installed apps shows for a package of our name."""
    import winreg
    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"SOFTWARE\Classes\Installer\Products", 0, winreg.KEY_READ | winreg.KEY_WOW64_64KEY) as top:
        for at in range(winreg.QueryInfoKey(top)[0]):
            with winreg.OpenKey(top, winreg.EnumKey(top, at)) as key:
                values = dict(winreg.EnumValue(key, n)[:2] for n in range(winreg.QueryInfoKey(key)[1]))
            if values.get("ProductName") == NAME:
                return Path(os.path.expandvars(values.get("ProductIcon", "")))
    raise AssertionError("Windows does not list the package")


def install():
    if sys.platform != "win32":
        raise SystemExit("msi.py --install: Windows only")
    home = Path(os.environ["ProgramW6432"]) / NAME
    shortcut = Path(os.environ["ProgramData"]) / "Microsoft/Windows/Start Menu/Programs" / f"{NAME}.lnk"
    if home.exists() or installed():
        raise SystemExit(f"msi.py: {NAME} is already here")
    with tempfile.TemporaryDirectory() as work:
        work = Path(work).resolve()
        (work / "out").mkdir()
        command = build(work / "out")
        source, resource = work / "hello.rs", work / "version.res"
        source.write_text(PROGRAM)
        versioned(resource)

        def program(says, *flags):
            subprocess.run(["rustc", "--edition", "2024", "-O", *flags, source, "-o", work / "hello.exe"], check=True, env={**os.environ, "HELLO": says})
            return (work / "hello.exe").read_bytes()

        def msiexec(*words, expected=0, view="/qn"):
            log = work / "msi.log"
            done = subprocess.run(["msiexec", *words, view, "/norestart", "/l*v", str(log)], timeout=600)
            if done.returncode != expected:
                print(log.read_text(encoding="utf-16", errors="replace")[-20000:])
                raise SystemExit(f"msiexec {words}: exit {done.returncode}, not {expected}")

        def runs(expected):
            assert say(home / "bin/hello.exe") == expected
            entries = installed()
            assert len(entries) == 1, entries
            return entries[0]

        first = make(command, work / "first", program("one", "-C", f"link-arg={resource}"), more=["old.txt"])
        # With its progress shown, which also runs the steps before it asks to change the computer.
        msiexec("/i", str(first), view="/qr")
        entry = runs("one hello from the app")
        assert (entry["DisplayVersion"], entry["Publisher"], entry["Comments"]) == ("1.2", "Example", "Says hello"), entry
        assert entry["NoModify"] == 1, entry
        assert product_icon().is_file(), "no icon for the list of installed apps"
        assert shortcut.is_file() and (home / "Resources/old.txt").is_file()
        print("ok Windows installs it, and the program finds its resources")

        (home / "Resources/deep/gr\u00fc\u00dfe.txt").unlink()
        msiexec("/fa", str(first))
        runs("one hello from the app")
        print("ok Windows repairs it")

        plain = program("two")
        second = make(command, work / "second", plain, version="1.3")
        msiexec("/i", str(second))
        assert runs("two hello from the app")["DisplayVersion"] == "1.3"
        assert not (home / "Resources/old.txt").exists(), "a file of the old version is left"
        again = make(command, work / "again", plain, version="1.3", greeting="hello again")
        msiexec("/i", str(again))
        runs("two hello again")
        print("ok a newer version and another build of the same one replace it")

        # 1603: the condition that no newer version is there did not hold.
        msiexec("/i", str(first), expected=1603)
        assert runs("two hello again")["DisplayVersion"] == "1.3"
        print("ok an older version is refused")

        msiexec("/x", str(again))
        assert not home.exists() and not shortcut.exists() and not installed()
        print("ok nothing is left once it is removed")

        other = work / "elsewhere"
        msiexec("/i", str(again), f"INSTALLDIR={other}")
        assert say(other / "bin/hello.exe") == "two hello again" and not home.exists()
        msiexec("/x", str(again))
        assert not other.exists()
        print("ok it goes into the folder it is told")


if __name__ == "__main__":
    install() if sys.argv[1:] == ["--install"] else read()
