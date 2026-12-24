# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Follow dark mode, less motion and resizing on a real page.

The first frame is drawn from what the window says before the app starts;
later changes arrive as `window-change` and the root element stays where it is."""

import base64
import json
from pathlib import Path
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent)]

from build import build
from chrome import Chrome

SETUP = """(async () => {
    document.body.innerHTML = "<div id='app'></div>";
    const {mount} = await import(URL.createObjectURL(new Blob([UI_JS], {type: "text/javascript"})));
    const bytes = Uint8Array.from(atob(WASM), c => c.charCodeAt(0));
    const {instance} = await WebAssembly.instantiate(bytes);
    window.unmount = mount(document.querySelector("#app"), instance.exports);
    window.root = document.querySelector("#theme");
    window.see = () => {
        const el = document.querySelector("#theme");
        if (!el) return null;
        const css = getComputedStyle(el);
        return {
            scheme: el.dataset.scheme, calm: el.dataset.calm, narrow: el.dataset.narrow,
            size: el.dataset.size, turns: Number(el.dataset.turns),
            background: css.backgroundColor, color: css.color, text: el.textContent,
            same: el === window.root, innerWidth, innerHeight,
            inner: innerWidth + "x" + innerHeight,
        };
    };
    return true;
})()"""


def check(ok, what):
    if not ok:
        raise SystemExit("FAIL " + what)


def run(chrome, directory):
    build(HERE / "examples/theme.rs", directory / "theme.wasm")
    wasm = base64.b64encode((directory / "theme.wasm").read_bytes()).decode()
    ui_js = (HERE / "src/ui.js").read_text(encoding="utf-8")
    ask = chrome.evaluate

    def media(scheme, motion):
        chrome.page("Emulation.setEmulatedMedia", {"features": [
            {"name": "prefers-color-scheme", "value": scheme},
            {"name": "prefers-reduced-motion", "value": motion},
        ]})

    def viewport(width, height):
        chrome.page("Emulation.setDeviceMetricsOverride", {
            "width": width, "height": height, "deviceScaleFactor": 1, "mobile": False})

    # The window has its preferences and size before the app starts.
    media("dark", "reduce")
    viewport(320, 480)
    ask(f"window.UI_JS = {json.dumps(ui_js)}; window.WASM = {json.dumps(wasm)}; true")
    check(ask(SETUP), "the app starts")

    first = ask("see()")
    check(first is not None, "the app shows its theme")
    check(first["scheme"] == "dark", f"the first frame is dark: {first}")
    check(first["calm"] == "yes", f"the first frame asks for less motion: {first}")
    check(first["narrow"] == "yes", f"the first frame is narrow: {first}")
    check(first["size"] == first["inner"], f"the first frame has the window's size: {first}")
    check(first["background"] == "rgb(17, 17, 17)", f"dark background: {first}")
    check(first["color"] == "rgb(238, 238, 238)", f"dark text: {first}")
    check(first["turns"] == 0, f"no turn yet: {first}")

    # Light while running, and the same root element.
    media("light", "reduce")
    chrome.wait("document.querySelector('#theme')?.dataset.scheme", "light", "dark mode turns light")
    chrome.wait("getComputedStyle(document.querySelector('#theme')).backgroundColor",
                "rgb(255, 255, 255)", "the background turns light")
    light = ask("see()")
    check(light["color"] == "rgb(0, 0, 0)", f"light text: {light}")
    check(light["calm"] == "yes" and light["narrow"] == "yes", f"only the scheme changed: {light}")
    check(light["same"], "the root element is kept across the scheme change")
    check(light["turns"] == 1, f"one watched change woke: {light}")
    check("light" in light["text"], f"the visible text says light: {light['text']}")

    # Dark again.
    media("dark", "reduce")
    chrome.wait("document.querySelector('#theme')?.dataset.scheme", "dark", "light mode turns dark")
    chrome.wait("getComputedStyle(document.querySelector('#theme')).backgroundColor",
                "rgb(17, 17, 17)", "the background turns dark again")

    # Less motion turns off while everything else stays.
    media("dark", "no-preference")
    chrome.wait("document.querySelector('#theme')?.dataset.calm", "no", "less motion turns off")
    calm = ask("see()")
    check(calm["scheme"] == "dark" and calm["narrow"] == "yes", f"only motion changed: {calm}")
    check(calm["same"], "the root element is kept across the motion change")

    # A wider window: the narrow query stops matching and the size is reported.
    viewport(800, 600)
    chrome.wait("document.querySelector('#theme')?.dataset.narrow", "no", "the app sees the wider window")
    chrome.wait("(() => { const el = document.querySelector('#theme');"
                " return el ? el.dataset.size === innerWidth + 'x' + innerHeight : false; })()",
                True, "the app sees the new size")
    wide = ask("see()")
    check(wide["innerWidth"] == 800 and wide["innerHeight"] == 600, f"the emulated viewport: {wide}")
    check(wide["size"] == f"{wide['innerWidth']}x{wide['innerHeight']}", f"the reported size: {wide}")
    check(wide["same"], "the root element is kept across the resize")
    check("800x600" in wide["text"], f"the visible text has the new size: {wide['text']}")

    # Once stopped, changing the window again does nothing.
    ask("unmount(); true")
    check(ask("document.querySelector('#theme') === null"), "the app is gone after unmount")
    media("light", "reduce")
    viewport(500, 400)
    check(ask("see() === null"), "no app follows the window after unmount")

    print("theme passed: dark, light, less motion and resizing followed the window")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as work:
        chrome = Chrome(Path(work) / "profile")
        try:
            run(chrome, Path(work))
        finally:
            chrome.close()
