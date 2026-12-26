# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
"""Build the Android WebView app and run the counter/back/rotation emulator test.

Requires an Android SDK with platform android-36, build-tools 36.0.0,
platform-tools, emulator, cmdline-tools and system image
system-images;android-36;default;arm64-v8a, plus javac/keytool and rustc with
the wasm32-unknown-unknown target. Everything built, including the throwaway
debug keystore and a private AVD, lives in a temporary directory outside the repo.
"""

import argparse
import importlib.util
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
ANDROID = HERE / "android"
SYSTEM_IMAGE = "system-images;android-36;default;arm64-v8a"
PACKAGE = "org.openrattle.ui"
TEST_PACKAGE = "org.openrattle.ui.test"
TEST_RUNNER = TEST_PACKAGE + "/" + TEST_PACKAGE + ".UiTest"


def load_build():
    spec = importlib.util.spec_from_file_location("rattle_android_build", ANDROID / "build.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def build_test_apk(build, output, keystore):
    sdk = build.sdk_root()
    android_jar = sdk / "platforms" / build.PLATFORM / "android.jar"
    tools = sdk / "build-tools" / build.BUILD_TOOLS
    with tempfile.TemporaryDirectory(prefix="rattle-ui-android-test-") as temporary:
        work = Path(temporary)
        classes = work / "classes"
        classes.mkdir()
        sources = sorted(str(path) for path in (ANDROID / "androidTest" / "src").rglob("*.java"))
        build.run([build.jdk_tool("javac"), "-source", "8", "-target", "8", "-Xlint:-options",
                   "-classpath", str(android_jar), "-d", str(classes), *sources])
        dex = work / "dex"
        dex.mkdir()
        build.run([str(tools / "d8"), "--min-api", str(build.MIN_SDK), "--lib", str(android_jar),
                   "--output", str(dex),
                   *sorted(str(path) for path in classes.rglob("*.class"))])
        base = work / "base.apk"
        build.run([str(tools / "aapt2"), "link", "-o", str(base),
                   "--manifest", str(ANDROID / "androidTest" / "AndroidManifest.xml"),
                   "-I", str(android_jar), "--min-sdk-version", str(build.MIN_SDK),
                   "--target-sdk-version", str(build.TARGET_SDK),
                   "--version-code", "1", "--version-name", "1.0",
                   "--no-compile-sdk-metadata"])
        unsigned = work / "unsigned.apk"
        build.assemble(base, dex / "classes.dex", unsigned)
        aligned = work / "aligned.apk"
        build.run([str(tools / "zipalign"), "-f", "4", str(unsigned), str(aligned)])
        build.run([str(tools / "apksigner"), "sign", "--ks", str(keystore),
                   "--ks-type", "PKCS12", "--ks-key-alias", build.DEBUG_ALIAS,
                   "--ks-pass", "pass:" + build.DEBUG_PASSWORD,
                   "--key-pass", "pass:" + build.DEBUG_PASSWORD,
                   "--min-sdk-version", str(build.MIN_SDK),
                   "--v1-signing-enabled", "false", "--v2-signing-enabled", "true",
                   "--v3-signing-enabled", "true", "--v4-signing-enabled", "false",
                   "--out", str(output), str(aligned)])
    build.check_local_paths(output, (build.STACK, sdk, Path(keystore).parent, work))
    return output


def pick_port(adb):
    out = subprocess.run([adb, "devices"], capture_output=True, text=True, timeout=30).stdout
    used = set()
    for line in out.splitlines():
        if line.startswith("emulator-"):
            used.add(int(line.split()[0].split("-")[1]))
    for port in range(5554, 5680, 2):
        if port in used:
            continue
        sockets = []
        try:
            for number in (port, port + 1):
                sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
                sockets.append(sock)
                sock.bind(("127.0.0.1", number))
            return port
        except OSError:
            pass
        finally:
            for sock in sockets:
                sock.close()
    raise SystemExit("no free emulator console port in 5554..5678")


class Emulator:
    def __init__(self, work, build, adb, emulator, avdmanager, existing_avd=None):
        self.work = work
        self.build = build
        self.adb = adb
        self.emulator = emulator
        self.avdmanager = avdmanager
        self.avd_home = None
        self.existing_avd = existing_avd
        self.serial = None
        self.process = None
        self.log_path = work / "emulator.log"
        self.log = None

    def create_avd(self):
        if self.existing_avd:
            self.name = self.existing_avd
            return
        self.avd_home = self.work / "avd"
        self.avd_home.mkdir()
        self.name = "rattle-ui-test"
        env = os.environ.copy()
        env.update(self.env_for_sdk())
        env["ANDROID_AVD_HOME"] = str(self.avd_home)
        command = [self.avdmanager, "create", "avd", "--force", "--name", self.name,
                   "--package", SYSTEM_IMAGE, "--device", "pixel_6"]
        result = subprocess.run(command, input="no\n", capture_output=True, text=True,
                                env=env, timeout=120)
        if result.returncode != 0:
            raise RuntimeError("avdmanager create avd failed:\n" + result.stdout + result.stderr)
        config = self.avd_home / (self.name + ".avd") / "config.ini"
        lines = config.read_text(encoding="utf-8").splitlines()
        lines = ["disk.dataPartition.size=1024M" if line.startswith("disk.dataPartition.size=")
                 else line for line in lines]
        config.write_text("\n".join(lines) + "\n", encoding="utf-8")

    def env_for_sdk(self):
        sdk = self.build.sdk_root()
        return {
            "ANDROID_HOME": str(sdk),
            "ANDROID_SDK_ROOT": str(sdk),
            "PATH": os.pathsep.join([str(sdk / "platform-tools"), str(sdk / "emulator"),
                                     str(sdk / "cmdline-tools/latest/bin"),
                                     os.environ.get("PATH", "")]),
        }

    def start(self):
        self.create_avd()
        port = pick_port(self.adb)
        self.serial = f"emulator-{port}"
        env = os.environ.copy()
        env.update(self.env_for_sdk())
        if self.avd_home is not None:
            env["ANDROID_AVD_HOME"] = str(self.avd_home)
        self.log = open(self.log_path, "wb")
        command = [self.emulator, "-avd", self.name, "-port", str(port),
                   "-no-window", "-no-audio", "-no-boot-anim", "-no-snapshot",
                   "-gpu", "swiftshader_indirect", "-no-metrics"]
        self.process = subprocess.Popen(command, stdout=self.log, stderr=subprocess.STDOUT,
                                        env=env, cwd=self.work)
        self.adb_run("wait-for-device", timeout=90)
        deadline = time.time() + 180
        while time.time() < deadline:
            if self.process.poll() is not None:
                raise RuntimeError("emulator exited with " + str(self.process.returncode))
            result = self.adb_run("shell", "getprop", "sys.boot_completed",
                                  check=False, timeout=20)
            if result.returncode == 0 and result.stdout.strip() == "1":
                break
            time.sleep(2)
        else:
            raise RuntimeError("emulator did not finish booting in 180 seconds")
        self.adb_run("shell", "settings", "put", "global", "hide_error_dialogs", "1", check=False)
        self.adb_run("shell", "input", "keyevent", "224", check=False)
        self.adb_run("shell", "wm", "dismiss-keyguard", check=False)
        self.adb_run("shell", "input", "keyevent", "82", check=False)
        deadline = time.time() + 120
        focus = ""
        while time.time() < deadline:
            result = self.adb_run(
                "shell", "dumpsys window | grep -E 'mCurrentFocus|mDreamingLockscreen' | head -4",
                check=False, timeout=30)
            focus = " ".join(result.stdout.split())
            if "Not Responding" in focus or "responding" in focus:
                self.adb_run("shell", "input", "keyevent", "4", check=False)
                time.sleep(2)
                continue
            if ("mCurrentFocus=Window" in focus
                    and "FallbackHome" not in focus
                    and "mDreamingLockscreen=false" in focus):
                break
            time.sleep(2)
        else:
            raise RuntimeError("launcher did not get window focus: " + focus)
        time.sleep(0.5)

    def adb_run(self, *args, check=True, timeout=180, binary=False):
        command = [self.adb, "-s", self.serial, *args]
        result = subprocess.run(command, capture_output=True, text=not binary, timeout=timeout)
        if check and result.returncode != 0:
            output = result.stderr if binary else result.stdout + result.stderr
            raise RuntimeError(f"{' '.join(command)} failed ({result.returncode}):\n{output}")
        return result

    def log_tail(self, size=4000):
        try:
            if self.log:
                self.log.flush()
            data = self.log_path.read_bytes()
            return data[-size:].decode("utf-8", "replace")
        except OSError:
            return ""

    def stop(self):
        if self.serial and self.process and self.process.poll() is None:
            try:
                self.adb_run("emu", "kill", check=False, timeout=20)
            except Exception:
                pass
            try:
                self.process.wait(timeout=15)
            except subprocess.TimeoutExpired:
                self.process.terminate()
                try:
                    self.process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    self.process.kill()
                    self.process.wait(timeout=5)
        if self.log:
            self.log.close()
            self.log = None


def instrument(emulator, mode):
    emulator.adb_run("logcat", "-c", check=False, timeout=30)
    result = subprocess.run(
        [emulator.adb, "-s", emulator.serial, "shell", "am", "instrument", "-w",
         "-e", "mode", mode, TEST_RUNNER],
        capture_output=True, text=True, timeout=180)
    output = result.stdout + result.stderr
    if result.returncode != 0 or ("PASS " + mode) not in output or ("FAIL " + mode) in output:
        logcat = emulator.adb_run("logcat", "-d", "-s", "RattleUiTest:V",
                                  check=False, timeout=30).stdout
        raise RuntimeError(
            f"instrumentation {mode} failed (exit {result.returncode}):\n{output}\n"
            f"logcat:\n{logcat[-6000:]}\nboot log:\n{emulator.log_tail()}")
    for line in output.splitlines():
        if ("PASS " + mode) in line or "INSTRUMENTATION_CODE" in line:
            print(line.strip(), flush=True)
    return output


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--avd", help="use an existing installed AVD by name")
    parser.add_argument("--private-avd", action="store_true",
                        help="always make a private AVD in the temporary directory")
    args = parser.parse_args(argv)
    existing_avd = args.avd
    if not existing_avd and not args.private_avd:
        avd_home = Path(os.environ.get("ANDROID_AVD_HOME", Path.home() / ".android" / "avd"))
        if (avd_home / "rattle-ui-1466.ini").is_file():
            existing_avd = "rattle-ui-1466"
    build = load_build()
    sdk = build.sdk_root()
    adb = str(sdk / "platform-tools" / "adb")
    emulator = str(sdk / "emulator" / "emulator")
    avdmanager = str(sdk / "cmdline-tools" / "latest" / "bin" / "avdmanager")
    if not avdmanager or not Path(avdmanager).is_file():
        avdmanager = shutil.which("avdmanager")
    for tool in (adb, emulator, avdmanager):
        if not tool or not Path(tool).is_file():
            raise SystemExit(f"missing Android tool: {tool}")
    if not (sdk / "system-images" / "android-36" / "default" / "arm64-v8a").is_dir():
        raise SystemExit(f"missing Android system image {SYSTEM_IMAGE} under {sdk}")

    with tempfile.TemporaryDirectory(prefix="rattle-ui-android-test-") as temporary:
        work = Path(temporary)
        keystore = work / "debug.keystore"
        counter_apk = build.build(work / "counter", keystore=keystore, app="counter")
        app_apk = build.build(work / "app", keystore=keystore, app="app")
        test_apk = build_test_apk(build, work / "test.apk", keystore)
        print(f"built app APK ({app_apk.stat().st_size} bytes), "
              f"counter APK ({counter_apk.stat().st_size} bytes), test APK", flush=True)

        emulator_driver = Emulator(work, build, adb, emulator, avdmanager, existing_avd=existing_avd)
        try:
            emulator_driver.start()
            print(f"booted {emulator_driver.serial} with AVD {emulator_driver.name}", flush=True)
            for package in (PACKAGE, TEST_PACKAGE):
                emulator_driver.adb_run("uninstall", package, check=False, timeout=60)
            emulator_driver.adb_run("install", "-r", "-t", str(app_apk), timeout=120)
            emulator_driver.adb_run("install", "-r", "-t", str(test_apk), timeout=120)
            instrument(emulator_driver, "app")
            emulator_driver.adb_run("shell", "am", "force-stop", PACKAGE, check=False)
            emulator_driver.adb_run("install", "-r", "-t", str(counter_apk), timeout=120)
            instrument(emulator_driver, "counter")
        except Exception:
            if emulator_driver.log:
                print("\n--- emulator log tail ---\n" + emulator_driver.log_tail(), file=sys.stderr)
            raise
        finally:
            emulator_driver.stop()
    print("Android emulator test passed")


if __name__ == "__main__":
    main(sys.argv[1:])
