# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Open a real window with examples/check.rs on macOS, off the screen, and let its page check itself. Then ask
for files with examples/dialog.rs: a stand-in for the user answers and cancels, and real panels are made, never seen,
and cancelled. Then take pictures with examples/picture.rs and read them with Python's zlib and macOS's own image
reader. Then let the host program examples/offscreen.rs draw an app into its own memory, and click and type in it.
Last, run examples/server.rs as a server and as an app that calls it.

    python3 -B stack/ui-desktop/test.py          # nothing appears
    python3 -B stack/ui-desktop/test.py --show   # the window comes up for a second
"""

from pathlib import Path
import os
import struct
import subprocess
import sys
import tempfile
import threading
import zlib

HERE = Path(__file__).resolve().parent

# (folder, crate name), each built on the ones before it.
CRATES = [("foreign", "foreign"), ("ui", "ui"), ("ui-state", "ui_state"), ("json", "json"), ("ui-web", "ui_web"),
          ("compress", "compress"), ("ui-desktop", "ui_desktop")]
# What examples/server.rs needs besides, for `rpc`.
SERVER_CRATES = [("no-panic", "no_panic"), ("http", "http"), ("http2", "http2"), ("crypto", "crypto"), ("ws", "ws"),
                 ("runtime", "runtime"), ("server", "server"), ("tls", "tls"), ("x509", "x509"), ("client", "client"),
                 ("session", "session"), ("rpc", "rpc")]


def build(directory):
    flags = ["rustc", "--edition=2024", "-Dwarnings", "-L", str(directory)]

    def crates(them):
        for folder, name in them:
            target = directory / f"lib{name}.rlib"
            subprocess.run([*flags, "--crate-type=rlib", "--crate-name", name, HERE.parent / folder / "src/lib.rs",
                            "-o", target], check=True)
            flags.extend(["--extern", f"{name}={target}"])

    crates(CRATES)
    for example in ("counter", "check", "native", "dialog", "picture", "offscreen", "window", "ticks"):
        subprocess.run([*flags, HERE / f"examples/{example}.rs", "-o", directory / example], check=True)
    crates(SERVER_CRATES)
    source = HERE / "examples/server.rs"
    subprocess.run([*flags, source, "-o", directory / "shop"], check=True)
    subprocess.run([*flags, "--cfg", "rpc_server", source, "-o", directory / "shop-server"], check=True)
    return directory


def window(directory, home):
    """The app hears its window's size and dark or light, on its first page and after each change."""
    done = subprocess.run([directory / "window", "--check"], capture_output=True, text=True, timeout=60, env=home)
    lines = [line.rsplit(", ", 2) for line in done.stdout.splitlines()]
    sizes = ["640 by 480, wide, turned 0", "560 by 400, wide, turned 0", "320 by 400, narrow, turned 1",
             "320 by 400, narrow, turned 1"]
    # This computer says whether it starts dark and whether motion is reduced. The last line has the other scheme.
    schemes, motions = [line[1] for line in lines], {line[2] for line in lines}
    if (done.returncode or [line[0] for line in lines] != sizes or len(set(schemes[:3])) != 1
            or set(schemes) != {"dark", "light"} or len(motions) != 1):
        raise SystemExit(f"window: exit {done.returncode}\n{done.stdout}{done.stderr}")
    print("desktop window: its size and dark or light reach the app")


def timers(directory, home):
    """The app's timers run by themselves, stop with their component and start again."""
    done = subprocess.run([directory / "ticks"], capture_output=True, text=True, timeout=60, env=home)
    if done.returncode or done.stdout != "passed\n":
        raise SystemExit(f"timers: exit {done.returncode}\n{done.stdout}{done.stderr}")
    print("desktop timers: they tick, stop and start again")


def dialogs(work, home):
    chosen = r'Some(["/tmp/a \"b\" \\ é\u{2028}.png", "/tmp/日本.jpg"])'
    for user, opened in (("double", chosen), ("panel", "Some([])")):
        done = subprocess.run([work / "dialog", user], capture_output=True, text=True, timeout=60, env=home)
        shown = f"Ok(Ok(())), then opened {opened}"
        # The stand-in is done with the first of two before the app asks for the second.
        twice = f"Ok(Ok(())) Ok(Ok(())), then opened {opened}, then opened {opened}" if user == "double" else \
            f"Ok(Ok(())) Ok(Err(AlreadyOpen)), then opened {opened}"
        expected = [f"open: {shown}", f"folder: {shown}", "save: Ok(Ok(())), then saved Some([])", f"twice: {twice}",
                    "misnamed: Ok(Err(BadEvent))", "window: true, then closed", f"open: {shown}"]
        # The second window hears of its own panel, the first does not, and one that closes takes its panel with it.
        if done.returncode or done.stdout.splitlines() != [f"second: {shown}", " | ".join(expected)]:
            raise SystemExit(f"{user}: exit {done.returncode}\n{done.stdout}{done.stderr}")
    print("desktop panels: a stand-in for the user chose and cancelled, real panels of two windows were made and cancelled")


def pixels(file):
    """The size and rows of a PNG file as Picture.png writes it, with every check sum looked at."""
    data = file.read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", file
    at, chunks = 8, {}
    while at < len(data):
        length, kind = struct.unpack(">I4s", data[at:at + 8])
        body = data[at + 8:at + 8 + length]
        assert struct.unpack(">I", data[at + 8 + length:at + 12 + length])[0] == zlib.crc32(kind + body), kind
        chunks[kind] = body
        at += 12 + length
    width, height, *form = struct.unpack(">IIBBBBB", chunks[b"IHDR"])
    assert form == [8, 6, 0, 0, 0], form
    raw = zlib.decompress(chunks[b"IDAT"])  # checks its Adler-32
    step = 1 + width * 4
    assert len(raw) == step * height and not any(raw[::step]), "one unfiltered row after another"
    return width, height, [raw[y * step + 1:(y + 1) * step] for y in range(height)]


def near(rows, x, y, colour):
    got = tuple(rows[y][x * 4:x * 4 + 4])
    if any(abs(a - b) > 3 for a, b in zip(got, (*colour, 255))):
        raise SystemExit(f"pixel {x},{y} of {len(rows[0]) // 4}x{len(rows)} is {got}, not {colour}")


def offscreen(work, home):
    done = subprocess.run([work / "offscreen"], capture_output=True, text=True, timeout=60, env=home)
    refused = 'ShortcutRefused { name: "go", why: Failed }'
    wanted = [
        "drawn", "moving", "hover", refused, "typed", "clicked 3 times", "dropped", "dropped", "closed its window", "closed",
    ]
    if done.returncode or done.stdout.splitlines() != wanted:
        raise SystemExit(f"offscreen: exit {done.returncode}\n{done.stdout}{done.stderr}")
    print("off-screen app: drawn into the host's memory, clicked and typed in")


def calls(work, home):
    """An app calls functions of its server on another thread, and its page goes on meanwhile."""
    app, server = work / "shop", work / "shop-server"
    body = b"the shop has no such thing"
    if body not in server.read_bytes() or body in app.read_bytes():
        raise SystemExit("the body of a server function belongs in the server and not in the app")
    with subprocess.Popen([server], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True) as running:
        late = threading.Timer(60, running.kill)
        late.start()
        try:
            base = running.stdout.readline().strip()
            done = subprocess.run([app, base, "--check"], capture_output=True, text=True, timeout=50, env=home)
        finally:
            late.cancel()
            running.kill()
    lines = done.stdout.splitlines()
    # The shop opens at the same time as the first answer comes, so its line may be before or after that one.
    opened = [line for line in lines if line.startswith("opened")]
    rest = [line for line in lines if not line.startswith("opened")]
    wanted = ["ready", "the page goes on", "tea: 3 coins", "no gold here", "no server", "the work panicked",
              "tea: 3 coins"]
    if done.returncode or opened != ["opened: Some(Ok(true))"] or rest != wanted:
        raise SystemExit(f"server: exit {done.returncode}\n{done.stdout}{done.stderr}")
    print("desktop app and its server: answers, errors, no server and a panic, and the page never waited")


def pictures(work, home):
    red, blue, white = (200, 40, 0), (0, 0, 255), (255, 255, 255)
    folder = work / "pictures"
    folder.mkdir()
    # The setting for a Mac that always shows scrollbars: the page is a little taller than the picture, and still as wide.
    command = [work / "picture", folder, "-AppleShowScrollBars", "Always"]
    done = subprocess.run(command, capture_output=True, text=True, timeout=60, env=home)
    if done.returncode or done.stdout.splitlines()[-1:] != ["no picture of an app that stopped"]:
        raise SystemExit(f"exit {done.returncode}\n{done.stdout}{done.stderr}")
    for name, size, edge in (("quarter", (200, 100), 50), ("most", (200, 100), 150), ("large", (3000, 2000), 1500)):
        file = folder / f"{name}.png"
        width, height, rows = pixels(file)
        assert (width, height) == size, (name, width, height)
        near(rows, 0, 0, red)
        near(rows, edge - 2, 18, red)
        near(rows, edge + 2, 18, white)
        near(rows, 2, 22, blue)
        near(rows, 38, 58, blue)
        near(rows, 42, 40, white)
        near(rows, width - 1, height - 1, white)
        if not any(min(row[:400]) < 128 for row in rows[62:100]):
            raise SystemExit(f"{name}: no text under the square")
        # macOS reads the file too, and finds the same pixels.
        other = folder / f"{name}.bmp"
        subprocess.run(["sips", "-s", "format", "bmp", file, "--out", other], check=True, capture_output=True)
        bmp = other.read_bytes()
        start, (w, h), bits = *struct.unpack("<I", bmp[10:14]), struct.unpack("<ii", bmp[18:26]), bmp[28]
        assert (w, abs(h)) == size and bits in (24, 32), (w, h, bits)
        line = (w * bits // 8 + 3) // 4 * 4
        first = start if h < 0 else start + (abs(h) - 1) * line
        b, g, r = bmp[first:first + 3]
        near([bytes((r, g, b, 255))], 0, 0, red)
    if (folder / "quarter.png").read_bytes() != (folder / "again.png").read_bytes():
        raise SystemExit("two pictures of the same state differ")
    print("desktop pictures: four taken with no window, read back by zlib and sips")


def main():
    if sys.platform != "darwin":
        raise SystemExit("ui-desktop: the window is macOS only for now")
    with tempfile.TemporaryDirectory() as work:
        try:
            # The web view keeps its caches under the home folder; this one goes with the test.
            home = {**os.environ, "CFFIXED_USER_HOME": work}
            directory = build(Path(work))
            check = directory / "check"
            # Another program, which holds a shortcut that the first one asks for.
            with subprocess.Popen([check, "--hold"], stdout=subprocess.PIPE, text=True, env=home) as other:
                late = threading.Timer(60, other.kill)
                late.start()
                try:
                    held = other.stdout.readline().strip()
                    if held != 'Shortcut { name: "held" }':
                        raise SystemExit(f"the other program holds no shortcut: {held}")
                    done = subprocess.run([check, *sys.argv[1:]], capture_output=True, text=True, timeout=60, env=home)
                finally:
                    late.cancel()
                    other.kill()
            window(directory, home)
            timers(directory, home)
            dialogs(Path(work), home)
            pictures(Path(work), home)
            offscreen(Path(work), home)
            calls(Path(work), home)
        except subprocess.TimeoutExpired as late:
            raise SystemExit(f"no result within 60 seconds: {late.stdout} {late.stderr}")
    lines = done.stdout.splitlines()
    # The first page opens a second window and closes it. The first window shows three pages, and each starts the app again and drops the state before it.
    passed = [line for line in lines if line.startswith("passed")]
    if done.returncode or len(passed) != 1 or lines != ["panel dropped", "dropped", "dropped", passed[0], "dropped", "closed 1"]:
        raise SystemExit(f"exit {done.returncode}\n{done.stdout}{done.stderr}")
    print(f"desktop window: {passed[0]}")


if __name__ == "__main__":
    main()
