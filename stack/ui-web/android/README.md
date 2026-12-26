# ui-web Android host

One Android `Activity` showing an ordinary [`ui-web`](../README.md) app in the
system `WebView`. The default app is a routed ordinary Rattle UI app that shows
the counter on `/` together with routes to `/post/42` and `/tags/rust`. The
[`counter`](../examples/counter.rs) example is also packaged unchanged for the
acceptance test, built to Wasm with `rustc` just like the browser tests.

## What it does

- Serves only the built app files from APK assets on the local origin
  `https://appassets.androidplatform.net/`: `/` (`index.html`), `/ui.js`,
  `/app.wasm`, `/history.js`, and `/counter.wasm` for the counter example.
- Uses no JavaScript interface, no `WebChromeClient`, no permissions (including
  no `INTERNET`), no cleartext traffic, and no remote navigation. Non-allowlisted
  requests and navigations are refused.
- Overrides `onBackPressed()` and sets `android:enableOnBackInvokedCallback="false"`
  so Android back calls `WebView.goBack()` while the app has history and exits
  at the root. Routes use [`ui-state`'s browser history](../../ui-state/browser/history.js).
- Declares `android:configChanges` for orientation/screen size and similar
  changes, so rotation keeps the Activity, WebView and Wasm state alive.
- Adds system-bar insets around the WebView so the app is usable edge-to-edge
  on current Android releases.

## Build

Requirements: a JDK with `javac`/`keytool`, `rustc` with the
`wasm32-unknown-unknown` target, and Android SDK platform `android-36` with
build-tools `36.0.0`. No Gradle, AndroidX, Cargo or network download is used.

```sh
export ANDROID_HOME=/path/to/android-sdk
python3 -B stack/ui-web/android/build.py /tmp/rattle-ui-android
```

This writes `/tmp/rattle-ui-android/app.apk`, built with a throwaway debug
keystore inside the temporary build directory. Pass `--keystore PATH` to reuse
a debug keystore, or `--app counter` to package the unchanged counter example.

## Emulator test

Requirements: SDK `platform-tools`, `emulator`, `cmdline-tools`, and the
system image `system-images;android-36;default;arm64-v8a`.

```sh
export ANDROID_HOME=/path/to/android-sdk
python3 -B stack/ui-web/test_android.py
```

The test builds the routed app and counter APKs, an instrumentation test APK
and a throwaway keystore inside a temporary directory outside the repository.
It boots an emulator, installs them, and runs two instrumentation modes:

- `app`: starts the routed app at `/`, waits for `Count 0`, sends a real
  `input tap` on the button to read `Count 1`, taps through `/post/42` and
  `/tags/rust`, sends real Android back (`input keyevent 4`) twice and verifies
  `/post/42` then `/` with `Count 1` still shown, then rotates to landscape and
  back and verifies `Count 1` survives.
- `counter`: installs the unchanged counter example, taps it (`Count 0` to
  `Count 1`) and verifies rotation keeps `Count 1`.

An existing AVD named `rattle-ui-1466` is used when present. Otherwise a
private AVD is created in the temporary directory; pass `--private-avd` to force
that, or `--avd NAME` to choose an installed AVD. The emulator process is
stopped and the temporary files are removed afterwards.

## Checks and CI

The test is run locally and recorded in the pull request. Wiring it into the
repository checker (`tools/check.py`) or GitHub Actions touches owner-only
paths (`.github/`, `tools/`) and is intentionally left for a maintainer follow-up.
The browser tests run by `tools/check.py` still need Chrome; the Android test
does not.
