# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Build the browser counter, without Cargo or external packages."""

from pathlib import Path
import shutil
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import programs  # noqa: E402


def build(app, output, *, native=False, server=False, also=(), options=()):
    """Build `app` with ui-web and what it needs, and the crates in `also`. rustc gets `options` for `app` alone."""
    crates = ["ui-web", *also, *(["server"] if native and server else [])]
    # Rust embeds source locations in panic messages, even after stripping. test.sh names a library's files
    # from stack/, and the app's file is named in full.
    options = [f"--remap-path-prefix={HERE.parent}=stack", *options]
    flags, compiler = "", None
    if not native:
        # The page's program is rustc's until Rattle has the browser for a target.
        flags, compiler = "--target=wasm32-unknown-unknown -Copt-level=z -Cpanic=abort", "rustc"
        options = ["--crate-type=cdylib", "-Clto", "-Cstrip=symbols", *options]
    name = Path(app).stem.replace("-", "_")
    with tempfile.TemporaryDirectory() as work:
        built = programs.build(work, crates, {name: (app, *options)}, flags=flags, compiler=compiler)
        shutil.copyfile(built[name], output)
        shutil.copymode(built[name], output)


def counter(directory):
    directory.mkdir(parents=True, exist_ok=True)
    build(HERE / "examples/counter.rs", directory / "counter.wasm")
    shutil.copyfile(HERE / "examples/index.html", directory / "index.html")
    shutil.copyfile(HERE / "src/ui.js", directory / "ui.js")


def profile(directory):
    directory.mkdir(parents=True, exist_ok=True)
    build(HERE / "examples/profile.rs", directory / "profile.wasm")
    shutil.copyfile(HERE / "examples/profile.html", directory / "index.html")
    shutil.copyfile(HERE / "src/ui.js", directory / "ui.js")


if __name__ == "__main__":
    if len(sys.argv) == 2:
        counter(Path(sys.argv[1]))
    elif len(sys.argv) == 3 and sys.argv[2] == "profile":
        profile(Path(sys.argv[1]))
    else:
        sys.exit("usage: python3 build.py OUTPUT_DIRECTORY [profile]")
