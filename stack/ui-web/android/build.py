# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Build the Android WebView app with rustc and pinned Android SDK tools."""

import argparse
import importlib.util
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import zipfile

HERE = Path(__file__).resolve().parent
STACK = HERE.parents[1]
BUILD_TOOLS = "36.0.0"
PLATFORM = "android-36"
MIN_SDK = 24
TARGET_SDK = 36
VERSION_CODE = 1
VERSION_NAME = "1.0"
STAMP = (1981, 1, 1, 0, 0, 0)
DEBUG_ALIAS = "androiddebugkey"
DEBUG_PASSWORD = "android"  # public Android debug password, not a secret


def sdk_root():
    """Return the Android SDK root that holds the pinned platform/build-tools."""
    for name in ("ANDROID_HOME", "ANDROID_SDK_ROOT"):
        value = os.environ.get(name)
        if value:
            root = Path(value)
            if (root / "platforms" / PLATFORM / "android.jar").is_file():
                return root
            raise SystemExit(f"{name} does not contain platforms/{PLATFORM}/android.jar: {root}")
    for name in ("sdkmanager", "avdmanager"):
        found = shutil.which(name)
        if found:
            for parent in Path(found).resolve().parents:
                if ((parent / "platforms" / PLATFORM / "android.jar").is_file()
                        and (parent / "build-tools" / BUILD_TOOLS / "aapt2").is_file()):
                    return parent
    for root in (Path.home() / "Library/Android/sdk", Path.home() / "Android/Sdk"):
        if (root / "platforms" / PLATFORM / "android.jar").is_file():
            return root
    raise SystemExit(
        f"Set ANDROID_HOME to an SDK with platform {PLATFORM} and build-tools {BUILD_TOOLS}")


def jdk_tool(name):
    home = os.environ.get("JAVA_HOME")
    if home:
        candidate = Path(home) / "bin" / name
        if candidate.is_file():
            return str(candidate)
    found = shutil.which(name)
    if not found:
        raise SystemExit(f"{name} not found; install a JDK")
    return found


def environment():
    env = os.environ.copy()
    home = env.get("JAVA_HOME")
    if home:
        env["PATH"] = str(Path(home) / "bin") + os.pathsep + env.get("PATH", "")
    return env


ENV = environment()


def run(command, **kwargs):
    subprocess.run(command, check=True, env=ENV, **kwargs)


def make_keystore(path, keytool):
    path.parent.mkdir(parents=True, exist_ok=True)
    run([keytool, "-genkeypair", "-noprompt",
         "-keystore", str(path), "-storetype", "PKCS12",
         "-storepass", DEBUG_PASSWORD, "-keypass", DEBUG_PASSWORD,
         "-alias", DEBUG_ALIAS, "-keyalg", "RSA", "-keysize", "2048",
         "-validity", "10000", "-dname", "CN=Android Debug,O=Android,C=US"])


def assemble(base, dex, output):
    """Put classes.dex beside aapt2's entries in a deterministic zip."""
    entries = []
    with zipfile.ZipFile(base) as apk:
        for item in apk.infolist():
            entries.append((item.filename, item.compress_type, apk.read(item.filename)))
    entries.append(("classes.dex", zipfile.ZIP_DEFLATED, Path(dex).read_bytes()))
    entries.sort(key=lambda entry: entry[0])
    with zipfile.ZipFile(output, "w") as apk:
        for name, kind, data in entries:
            info = zipfile.ZipInfo(name, date_time=STAMP)
            info.compress_type = kind
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            info.flag_bits = 0
            apk.writestr(info, data, compress_type=kind, compresslevel=9)


def check_local_paths(apk, prefixes):
    """Refuse an APK that contains a path from this machine."""
    with zipfile.ZipFile(apk) as archive:
        blobs = [archive.read(name) for name in archive.namelist()]
    blobs.append(Path(apk).read_bytes())
    for prefix in prefixes:
        needle = os.fsencode(str(prefix))
        if any(needle in blob for blob in blobs):
            raise SystemExit(f"{apk} includes the local path {prefix}")


def stage_assets(kind, assets, ui_web_build):
    if kind == "counter":
        ui_web_build.counter(assets)
        return
    if kind != "app":
        raise SystemExit(f"unknown app kind: {kind}")
    assets.mkdir(parents=True, exist_ok=True)
    ui_web_build.build(STACK / "ui-web" / "examples" / "app.rs", assets / "app.wasm")
    shutil.copyfile(STACK / "ui-web" / "src" / "ui.js", assets / "ui.js")
    shutil.copyfile(STACK / "ui-state" / "browser" / "history.js", assets / "history.js")
    shutil.copyfile(HERE / "app.html", assets / "index.html")


def build(output, keystore=None, app="app"):
    """Write a signed app.apk to OUTPUT and return its path."""
    output = Path(output).resolve()
    output.mkdir(parents=True, exist_ok=True)
    sdk = sdk_root()
    build_tools = sdk / "build-tools" / BUILD_TOOLS
    android_jar = sdk / "platforms" / PLATFORM / "android.jar"
    tools = {name: str(build_tools / name)
             for name in ("aapt2", "d8", "zipalign", "apksigner")}
    for path in (android_jar, *(Path(tool) for tool in tools.values())):
        if not path.is_file():
            raise SystemExit(
                f"missing {path}; install SDK platform {PLATFORM} and build-tools {BUILD_TOOLS}")
    javac = jdk_tool("javac")
    keytool = jdk_tool("keytool")

    with tempfile.TemporaryDirectory(prefix="rattle-ui-android-") as temporary:
        work = Path(temporary)
        key = Path(keystore).expanduser().resolve() if keystore else work / "debug.keystore"
        if not key.exists():
            make_keystore(key, keytool)
        assets = work / "assets"
        spec = importlib.util.spec_from_file_location(
            "rattle_ui_web_build", STACK / "ui-web" / "build.py")
        ui_web_build = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(ui_web_build)
        stage_assets(app, assets, ui_web_build)

        classes = work / "classes"
        classes.mkdir()
        sources = sorted(str(path) for path in (HERE / "src").rglob("*.java"))
        run([javac, "-source", "8", "-target", "8", "-Xlint:-options",
             "-classpath", str(android_jar), "-d", str(classes), *sources])
        dex = work / "dex"
        dex.mkdir()
        run([tools["d8"], "--min-api", str(MIN_SDK), "--lib", str(android_jar),
             "--output", str(dex),
             *sorted(str(path) for path in classes.rglob("*.class"))])
        base = work / "base.apk"
        run([tools["aapt2"], "link", "-o", str(base),
             "--manifest", str(HERE / "AndroidManifest.xml"),
             "-I", str(android_jar), "-A", str(assets),
             "--min-sdk-version", str(MIN_SDK), "--target-sdk-version", str(TARGET_SDK),
             "--version-code", str(VERSION_CODE), "--version-name", VERSION_NAME,
             "--no-compile-sdk-metadata"])
        unsigned = work / "unsigned.apk"
        assemble(base, dex / "classes.dex", unsigned)
        aligned = work / "aligned.apk"
        run([tools["zipalign"], "-f", "4", str(unsigned), str(aligned)])
        built = work / "app.apk"
        run([tools["apksigner"], "sign", "--ks", str(key), "--ks-type", "PKCS12",
             "--ks-key-alias", DEBUG_ALIAS, "--ks-pass", f"pass:{DEBUG_PASSWORD}",
             "--key-pass", f"pass:{DEBUG_PASSWORD}", "--min-sdk-version", str(MIN_SDK),
             "--v1-signing-enabled", "false", "--v2-signing-enabled", "true",
             "--v3-signing-enabled", "true", "--v4-signing-enabled", "false",
             "--out", str(built), str(aligned)])
        check_local_paths(built, (STACK, sdk, key, output, work))
        result = output / "app.apk"
        shutil.copyfile(built, result)
    return result


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="output directory for app.apk")
    parser.add_argument("--keystore", type=Path,
                        help="debug keystore path; a throwaway one is made if omitted")
    parser.add_argument("--app", choices=("app", "counter"), default="app",
                        help="ordinary UI app to package (default: routed counter app)")
    args = parser.parse_args(argv)
    print(build(args.output, keystore=args.keystore, app=args.app))


if __name__ == "__main__":
    main(sys.argv[1:])
