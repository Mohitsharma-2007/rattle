# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Move a box by a spring and by keyframes on a real page, frame by frame, and
see that it goes straight to its place for a person who asks for less motion."""

import base64
import json
from pathlib import Path
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent)]

from build import build
from chrome import Chrome

# The page counts the frames it is asked for and not yet given. `watch` presses
# a button and gives what is drawn, frame by frame, until nothing has been asked
# for some frames long. Its own frames go round the count.
SETUP = """(async () => {
    const real = requestAnimationFrame, cancel = cancelAnimationFrame;
    const asked = new Set();
    window.open_ = asked;
    window.requestAnimationFrame = f => {
        const id = real(now => { asked.delete(id); f(now); });
        asked.add(id);
        return id;
    };
    window.cancelAnimationFrame = id => { asked.delete(id); cancel(id); };
    window.drawn = () => new Promise(done => real(() => {
        const box = document.querySelector("#box");
        done([Number(box.dataset.at), new DOMMatrix(getComputedStyle(box).transform).e]);
    }));
    window.press = name => document.querySelector("#" + name).click();
    window.watch = async (name, most = 600) => {
        press(name);
        const seen = [];
        for (let still = 0; still < 5 && seen.length < most;) {
            seen.push(await drawn());
            still = asked.size ? 0 : still + 1;
        }
        return seen;
    };
    const {mount} = await import(URL.createObjectURL(new Blob([UI_JS], {type: "text/javascript"})));
    const bytes = Uint8Array.from(atob(WASM), c => c.charCodeAt(0));
    const {instance} = await WebAssembly.instantiate(bytes);
    window.unmount = mount(document.body, instance.exports);
    return true;
})()"""


def check(ok, what):
    if not ok:
        raise SystemExit("FAIL " + what)


def run(chrome, directory):
    build(HERE / "examples/motion.rs", directory / "motion.wasm")
    wasm = base64.b64encode((directory / "motion.wasm").read_bytes()).decode()
    ui_js = (HERE / "src/ui.js").read_text(encoding="utf-8")

    def asks_for(motion):
        chrome.page("Emulation.setEmulatedMedia",
                    {"features": [{"name": "prefers-reduced-motion", "value": motion}]})

    def watch(name, most=600):
        """What the app and the screen showed, frame by frame."""
        seen = chrome.evaluate(f"watch({name!r}, {most})")
        check(seen, f"{name}: the page did not answer")
        check(all(abs(at - shown) < 0.01 for at, shown in seen), f"{name}: the screen is behind the app: {seen}")
        return [at for at, _ in seen]

    def places(seen):
        return [at for i, at in enumerate(seen) if i == 0 or at != seen[i - 1]]

    asks_for("no-preference")
    chrome.evaluate(f"window.UI_JS = {json.dumps(ui_js)}; window.WASM = {json.dumps(wasm)}; true")
    check(chrome.evaluate(SETUP), "the app starts")
    check(chrome.evaluate("open_.size") == 0, "nothing moves yet, and no frame is asked for")

    seen = watch("right")
    check(len(places(seen)) > 20, f"the spring moves a little each frame: {seen}")
    check(max(seen) > 310, f"it swings past its target: {max(seen)}")
    check(seen[-1] == 300, f"it ends on its target: {seen[-1]}")
    check(chrome.evaluate("open_.size") == 0, "no frame is asked for once it rests")
    spring = len(places(seen))

    seen = watch("shake")
    check(max(seen) > 315 and min(seen) < 285 and seen[-1] == 300, f"keyframes go right, left and back: {seen}")
    check(seen.index(max(seen)) < seen.index(min(seen)), f"in that order: {seen}")

    # Turned round on its way: it goes on from where it is.
    # Both in one call, as it does not wait for this program between two.
    half, seen = ([at for at, _ in part] for part in
                  chrome.evaluate("(async () => [await watch('left', 8), await watch('right')])()"))
    check(0 < half[-1] < 300, f"it is on its way: {half}")
    check(abs(seen[0] - half[-1]) < 60 and seen[-1] == 300, f"it turns round where it is: {half} {seen}")

    # Started and stopped before the first frame, and stopped on its way.
    chrome.evaluate("press('left'); press('halt'); true")
    seen = watch("halt")
    check(set(seen) == {300}, f"a stop before the first frame: {seen}")
    check(chrome.evaluate("open_.size") == 0, "a stop before the first frame leaves no frame asked for")
    half = watch("left", 8)
    seen = watch("halt")
    check(len(set(seen)) == 1 and 0 < seen[0] < 300, f"a stop holds it where it is: {seen}")
    check(watch("right")[-1] == 300, "it moves again after a stop")

    asks_for("reduce")
    check(places(watch("left"))[-1] == 0, "less motion: it gets there")
    check(set(watch("right")) <= {0, 300}, "less motion: nothing in between")
    check(set(watch("shake")) == {300}, "less motion: no shake")

    # The setting can change while it moves.
    asks_for("no-preference")
    half = watch("left", 8)
    check(0 < half[-1] < 300, f"it moves again: {half}")
    asks_for("reduce")
    seen = watch("left")
    check(len(places(seen)) <= 2 and seen[-1] == 0, f"less motion ends it on its way: {seen}")

    asks_for("no-preference")
    watch("right", 8)
    check(chrome.evaluate("open_.size") == 1, "one frame is asked for while it moves")
    check(chrome.evaluate("unmount(); open_.size") == 0, "the end of the app ends its frames")
    print(f"motion passed: the spring was drawn in {spring} places")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as work:
        chrome = Chrome(Path(work) / "profile")
        try:
            run(chrome, Path(work))
        finally:
            chrome.close()
