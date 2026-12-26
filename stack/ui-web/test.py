# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Run the Wasm counter in Chrome and check the total gzip size."""

import base64
import gzip
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from build import HERE, build, counter

LIMIT = 50_000


def browser():
    if os.environ.get("CHROME"):
        return os.environ["CHROME"]
    for name in ["google-chrome", "chromium", "chromium-browser", "chrome",
                 "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"]:
        if path := shutil.which(name):
            return path
    raise SystemExit("Set CHROME to a Chrome or Chromium executable.")


def server_only(directory):
    """Build one app as a server program and as Wasm. Give back the page that the server writes and the Wasm."""
    source = (HERE / "examples/server_only.rs").read_text(encoding="utf-8")
    secret = "server-only-rule-4c19e7"  # A made-up marker. not-a-secret
    server = directory / "shop"
    build(HERE / "examples/server_only.rs", server, native=True, options=["--cfg", "rpc_server"])
    if secret.encode() not in server.read_bytes():
        raise SystemExit("the server program lost its own code, so the check of the Wasm proves nothing")
    # The same app with another rule. If the Wasm held anything of the marked code, the two would differ.
    other = source.replace(f'"{secret}: 140 and 3 for each letter of the day"', '"another rule"').replace("140 + 3 *", "7 + 9 *")
    if other.count("another rule") != 1 or other.count("7 + 9 *") != 1:
        raise SystemExit("examples/server_only.rs has no such rule any more")
    wasm = []
    for name, text in [("this", source), ("other", other)]:
        folder = directory / name
        folder.mkdir()
        (folder / "shop.rs").write_text(text, encoding="utf-8")
        # Panics name the file, which must not be the difference.
        build(folder / "shop.rs", folder / "shop.wasm", options=[f"--remap-path-prefix={folder}=shop"])
        wasm.append((folder / "shop.wasm").read_bytes())
    if secret.encode() in wasm[0] or wasm[0] != wasm[1]:
        raise SystemExit("the Wasm holds code that only the server may have")
    return subprocess.check_output([server], text=True, encoding="utf-8"), wasm[0]


def run(directory):
    counter(directory)
    counter_wasm = (directory / "counter.wasm").read_bytes()
    if os.fsencode(HERE.parent) in counter_wasm:
        raise SystemExit("counter includes the local checkout path")
    # Count the three files as separately transferred resources. Only the
    # local test harness below uses base64, so it needs no server or network.
    size = sum(len(gzip.compress(p.read_bytes(), mtime=0)) for p in directory.iterdir())
    print(f"counter (Wasm, JS and HTML): {size} bytes gzipped")
    if size >= LIMIT:
        raise SystemExit(f"counter must stay below {LIMIT} bytes gzipped")
    wasm = base64.b64encode(counter_wasm).decode()
    profile = directory / "profile.wasm"
    build(HERE / "examples/profile.rs", profile)
    profile_wasm = profile.read_bytes()
    if os.fsencode(HERE.parent) in profile_wasm:
        raise SystemExit("profile includes the local checkout path")
    form = base64.b64encode(profile_wasm).decode()
    greeting = HERE / "examples/greeting.rs"
    server = directory / "server"
    build(greeting, server, native=True)
    markup = subprocess.check_output([server, 'Ü & "🐍" <b>名</b>'], text=True, encoding="utf-8")
    markup += subprocess.check_output([server, "", "🐍 "], text=True, encoding="utf-8")
    client = directory / "greeting.wasm"
    build(greeting, client)
    client_wasm = client.read_bytes()
    if os.fsencode(HERE.parent) in client_wasm:
        raise SystemExit("greeting includes the local checkout path")
    snapshot = base64.b64encode(client_wasm).decode()
    shop_markup, shop_wasm = server_only(directory)
    markup += shop_markup
    shop_wasm = base64.b64encode(shop_wasm).decode()
    dial = directory / "dial.wasm"
    build(HERE / "examples/dial.rs", dial)
    dial_wasm = base64.b64encode(dial.read_bytes()).decode()
    scripts = directory / "scripts.wasm"
    build(HERE / "examples/scripts.rs", scripts)
    scripts_wasm = base64.b64encode(scripts.read_bytes()).decode()
    chatty = directory / "chatty.wasm"
    build(HERE / "examples/chatty.rs", chatty)
    chatty_wasm = base64.b64encode(chatty.read_bytes()).decode()
    interop = directory / "interop.wasm"
    build(HERE / "examples/interop.rs", interop)
    interop_wasm = base64.b64encode(interop.read_bytes()).decode()
    every = directory / "every.wasm"
    build(HERE / "examples/every.rs", every)
    every_wasm = base64.b64encode(every.read_bytes()).decode()
    gestures = directory / "gestures.wasm"
    build(HERE / "examples/gestures.rs", gestures)
    gestures_wasm = base64.b64encode(gestures.read_bytes()).decode()
    device = directory / "device.wasm"
    build(HERE / "examples/device.rs", device)
    device_wasm = base64.b64encode(device.read_bytes()).decode()
    languages = directory / "languages.wasm"
    build(HERE / "examples/languages.rs", languages)
    languages_wasm = base64.b64encode(languages.read_bytes()).decode()
    stopwatch = directory / "stopwatch.wasm"
    build(HERE / "examples/stopwatch.rs", stopwatch)
    stopwatch_wasm = base64.b64encode(stopwatch.read_bytes()).decode()
    later = directory / "later.wasm"
    build(HERE / "examples/later.rs", later)
    later_wasm = base64.b64encode(later.read_bytes()).decode()
    # element.js imports ui.js, which the page inlines just above it.
    element = "\n".join(line for line in (HERE / "element.js").read_text(encoding="utf-8").splitlines()
                         if not line.startswith("import "))
    hydrate = (HERE / "hydrate.js").read_bytes() + b"export {editedFields};"
    hydrate = base64.b64encode(hydrate).decode()
    page = directory / "test.html"
    page.write_text(f"""<!doctype html><meta charset="utf-8"><main></main>{markup}
<script type="module">
{(directory / 'ui.js').read_text(encoding='utf-8')}
// A module of its own, as in a page, so that it cannot use a name of ui.js.
const {{hydrate, editedFields}} = await import("data:text/javascript;base64,{hydrate}");
{element}
{(HERE / 'tests.js').read_text(encoding='utf-8')}
try {{
    const host = document.querySelector("main");
    const bytes = Uint8Array.from(atob("{wasm}"), c => c.charCodeAt(0));
    counter_updates_in_browser(host, new WebAssembly.Module(bytes));
    const profile = Uint8Array.from(atob("{form}"), c => c.charCodeAt(0));
    controlled_profile(host, new WebAssembly.Module(profile));
    patch_kinds_preserve_nodes(host);
    svg_chart_builds_in_its_namespace(host);
    svg_integration_points_and_html_attributes(host);
    rendering_cannot_trigger_another_dispatch(host);
    const client = Uint8Array.from(atob("{snapshot}"), c => c.charCodeAt(0));
    const [plain, joined, shop] = document.querySelectorAll("[data-ui-state]");
    const wasm = new WebAssembly.Module(client);
    hydrate_and_click(plain, wasm);
    hydrate_joined_text(joined, wasm);
    initial_edits_follow_input_rules();
    const priced = Uint8Array.from(atob("{shop_wasm}"), c => c.charCodeAt(0));
    a_page_keeps_what_only_the_server_could_work_out(shop, host, new WebAssembly.Module(priced));
    const dial = Uint8Array.from(atob("{dial_wasm}"), c => c.charCodeAt(0));
    await custom_elements_in_and_out(new WebAssembly.Module(dial));
    const scripts = Uint8Array.from(atob("{scripts_wasm}"), c => c.charCodeAt(0));
    await scripts_talk_both_ways(new WebAssembly.Module(scripts));
    await a_replaced_snippet_cannot_dispatch(host);
    const chatty = Uint8Array.from(atob("{chatty_wasm}"), c => c.charCodeAt(0));
    logs_reach_the_console(host, new WebAssembly.Module(chatty));
    const interop = Uint8Array.from(atob("{interop_wasm}"), c => c.charCodeAt(0));
    await rust_calls_javascript_and_hears_back(new WebAssembly.Module(interop));
    const every = Uint8Array.from(atob("{every_wasm}"), c => c.charCodeAt(0));
    await every_standard_event_reaches_the_app(new WebAssembly.Module(every));
    const gestures = Uint8Array.from(atob("{gestures_wasm}"), c => c.charCodeAt(0));
    await fingers_make_gestures(new WebAssembly.Module(gestures));
    const device = Uint8Array.from(atob("{device_wasm}"), c => c.charCodeAt(0));
    await notifications_and_places_reach_the_app(new WebAssembly.Module(device));
    const languages = Uint8Array.from(atob("{languages_wasm}"), c => c.charCodeAt(0));
    the_app_speaks_the_browsers_languages(new WebAssembly.Module(languages));
    const stopwatch = Uint8Array.from(atob("{stopwatch_wasm}"), c => c.charCodeAt(0));
    await timers_tick_and_stop(new WebAssembly.Module(stopwatch));
    const later = Uint8Array.from(atob("{later_wasm}"), c => c.charCodeAt(0));
    await a_waiting_handler_leaves_the_page_live(new WebAssembly.Module(later));
    document.body.textContent = "passed";
}} catch (error) {{
    document.body.textContent = error.stack;
}}
</script>""", encoding="utf-8")
    result = subprocess.run([browser(), "--headless", "--dump-dom", "--no-first-run",
                             "--disable-background-networking",
                             # Lets the page's timers run before the DOM is dumped.
                             "--virtual-time-budget=10000", f"--user-data-dir={directory / 'profile'}",
                             page.as_uri()], capture_output=True, timeout=60)
    dom = result.stdout.decode()
    if result.returncode or "<body>passed</body>" not in dom:
        raise SystemExit(dom[:500] + result.stderr.decode(errors="replace")[-500:])
    print("counter, forms, patches, SVG, SVG integration points, nested dispatch, hydration, text boundaries, early edits, custom elements, scripts, replaced snippets, console logs, JavaScript interop, every standard event, touch gestures, notifications, geolocation, the browser's languages, timers and waiting handlers passed")


if __name__ == "__main__":
    # Chrome's children may still write to its profile for a moment after it was killed.
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as work:
        run(Path(work))
