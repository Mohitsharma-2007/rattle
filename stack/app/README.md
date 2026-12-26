# app

The `app` command creates, serves and bundles a web app (issue #264), and
packages a desktop program as a macOS app, a Linux `.deb` or `.rpm`, or a Windows
`.msi` (issue #355). It uses `files` to serve, `server` for the socket and `assets`
for the hashed names, `compress` and `crypto` for a Linux or Windows package, and
`image` for a Windows icon. Standard library only.

```
app new shop                # writes shop/: index.html, assets/, README.md
app serve shop              # http://127.0.0.1:8000/ while you change it
app serve shop --port 9000
app bundle shop             # writes shop/dist/ to put on a host
app bundle shop --out site
app package target/shop --dmg   # writes dist/Shop.app and dist/Shop-1.0.dmg
app package target/shop --deb   # writes dist/com.example.shop_1.0_amd64.deb
app package target/shop --rpm   # writes dist/com.example.shop-1.0-1.x86_64.rpm
app package shop.exe --msi      # writes dist/Shop-1.0-x64.msi
app completions zsh         # the script that completes all this in a shell
app doctor                  # looks for the tools a build with ui needs
```

An app's folder has its pages at the top (`index.html` and any other
`.html`) and everything they load under `assets/`.

- `new` refuses a name that is not lowercase letters, digits and inner
  hyphens starting with a letter, and a folder that is already there.
- `serve` listens on 127.0.0.1 only. A path that ends in `/` gets that
  folder's `index.html`; everything else is `files`, which never leaves the
  folder and hides dot files.
- `serve` reloads hot (issue #263). Each page gets a small script that
  listens on `/__app/changes`; the server looks at the folder four times a
  second. A changed style sheet is swapped in place, a changed page patches
  only the text and attributes that changed (so what your scripts did stays),
  and any other change, or a file that comes or goes, reloads the page. Dot
  files and `dist/` are not watched.
- `bundle` writes `assets/` under hashed names, its style sheets and scripts
  minified (`assets --minify-css --minify-js`), then each page with its
  `src` and `href` to `assets/...` pointed at the hashed files, and an import
  map before its first script so a module's own imports find them too. A
  page that names a missing asset stops the bundle before any page is
  written. The bundle expects the site at the root of its host, as the
  import map names `/assets/`.
- `completions bash|zsh|fish` prints a script (issue #1161) that completes the
  commands, their options, folders and the shells' names. For bash, add
  `eval "$(app completions bash)"` to `~/.bashrc`. For zsh, add
  `eval "$(app completions zsh)"` to `~/.zshrc` after `compinit`. For fish,
  write it to `~/.config/fish/completions/app.fish`.
- `doctor` looks for what an app written with `ui` needs to be compiled to
  WebAssembly: rustc, a linker, rustc's WebAssembly library and Python. It
  compiles two empty programs to be sure, in a temporary folder it deletes.
  Under each missing tool is the way to get it; it installs nothing itself.
  Chrome, which only the browser tests use, may be missing. The exit status
  is 1 when a needed tool is missing. An app of plain pages needs none of
  them. `doctor` itself has to be built with rustc: a program built with
  Rattle can't start others yet, and says so.

## A macOS app

`app package PROGRAM` makes a program you have built into an app that opens from
Finder. It reads `app.json` (or `--config FILE`), whose paths are from the folder
it is in:

```json
{
  "name": "Shop",
  "id": "com.example.shop",
  "version": "1.0",
  "icon": "icon.png",
  "resources": "files",
  "macos": "13.0",
  "copyright": "Copyright 2026 Example"
}
```

The first three are required. The icon is a square PNG of 128, 256, 512 or 1024
pixels; the files of `resources` go into `Contents/Resources`, which the program
finds beside its own folder (`../Resources`); `macos` is the oldest version it
runs on, 11.0 if not given. A key it does not know is an error.

Two more keys declare a permission, each with the reason that macOS shows when it asks
the user:

| Key | What it adds to the app |
|---|---|
| `camera` | `NSCameraUsageDescription`, and the camera entitlement in the signature |
| `microphone` | `NSMicrophoneUsageDescription`, and the audio input entitlement |

Without the key macOS does not ask: it ends a program that tries. A component asks and
looks at the answer with [`ui_desktop::native`](../ui-desktop/README.md). A `.deb`,
`.rpm` or `.msi` has no such permissions, so there the two keys do nothing.

| Option | What |
|---|---|
| `--out OUT` | The folder to write into, `dist` if not given |
| `--dmg` | Also a compressed disk image, the app beside a link to Applications |
| `--sign IDENTITY` | Signs with this identity of your keychain, with the hardened runtime and a timestamp. Without it the app is signed for no one (ad hoc): it runs on your Mac, and others are warned |

The app is made beside its place and moved there once it is whole and its
signature checks, so a failure leaves the earlier app. Only an app with the same
`id` is ever replaced. A link among the resources is refused.

It does not send the app to Apple to be notarised, which others' Macs ask for
before they open it without a warning, and it does not build the program or join two
into one for both kinds of Mac (`lipo` does). On Linux and Windows it writes the
app unsigned and refuses `--sign` and `--dmg`.

## A Linux package

`app package PROGRAM --deb` makes a package that Debian, Ubuntu and the systems made
from them install. It works on any system, runs no other tool and downloads
nothing. It reads the same `app.json`, with two more keys that a `.deb` needs and
one it may have:

```json
{
  "maintainer": "Example <shop@example.com>",
  "description": "Sells tea",
  "depends": "libc6 (>= 2.34), libssl3"
}
```

`depends` names the Debian packages your program needs; `app` does not look for them,
so without the key the package asks for none. The processor (amd64, arm64, riscv64,
i386 or armhf) is read from the program, which has to be built for Linux.

| Where | What |
|---|---|
| `/usr/lib/ID/bin/PROGRAM` | The program, with a link to it in `/usr/bin` |
| `/usr/lib/ID/Resources/` | The files of `resources`: `../Resources` from the program's own folder, as on macOS |
| `/usr/share/applications/` | Its entry in the desktop's menu |
| `/usr/share/icons/`, `/usr/share/pixmaps/` | Its icon, as it is |

A program started through the link finds its own folder with
`std::env::current_exe`, which gives the real path on Linux.

The package's name is the `id` in lowercase. No script runs when it is installed or
removed. The same input gives the same bytes: every file has the date 1 January 2000
and belongs to root. The package is not signed; a package archive signs its list of
packages, not each one.

`app package PROGRAM --rpm` makes the same package for Fedora, openSUSE and the
systems made from them. It asks for `description` and `license`, and the needs have
their own key, since these systems name their packages differently:

```json
{
  "description": "Sells tea",
  "license": "Apache-2.0",
  "requires": "glibc >= 2.34, openssl-libs"
}
```

One `app.json` can have the keys of both. The files lie in the same places. Of the
folders the package owns only `/usr/lib/ID` and `/usr/share/doc/ID`, as the others
are the system's. The processor is x86_64, aarch64, riscv64, i686 or armv7hl, and the
release is always 1. `rpm` from version 4.14 checks the package's SHA-256 digests; there is no MD5
or SHA-1 one for older versions. The package is not signed, so a system set
to install only signed packages refuses it.

## A Windows package

`app package PROGRAM --msi` makes a package that Windows Installer installs, for
everyone who uses the computer. It works on any system, runs no other tool and
downloads nothing. It reads the same `app.json` and asks for `maintainer`, whose name
without the e-mail address Windows shows as the publisher; `description` is shown too
if it is there. The program's name has to end in `.exe`, and its processor (x64, arm64
or x86) is read from it.

| Where | What |
|---|---|
| `Program Files\NAME\bin\PROGRAM.exe` | The program |
| `Program Files\NAME\Resources\` | The files of `resources`: `..\Resources` from the program's own folder, as on macOS |
| The Start menu | A shortcut, with the icon |
| The list of installed apps | Its name, version, publisher and icon, and the way to remove it |

To install into another folder: `msiexec /i Shop-1.0-x64.msi INSTALLDIR="D:\Shop"`.

- A package replaces the one with the same `id` that is installed: an older version, or
  another build of the same one. Over a newer version it refuses to install.
- Windows compares three numbers, the first two up to 255 and the third up to 65535; a
  larger number is an error.
- A name or path that Windows can't hold is an error: `aux.txt`, `a:b`, a name that ends
  in a dot, two files whose names differ only in capitals, or a path that is too long.
- No program or script of the package runs when it is installed or removed. The same
  input gives the same bytes, dated 1 January 2000.
- The package is not signed, so Windows warns that it does not know the publisher.

Android and iOS packages are still to come.

## A GitHub release

[`release.yml`](release.yml) is a workflow for your app's own repository. It
publishes what you built as a GitHub release, beside a `SHA256SUMS` file in
the format `sha256sum --check` reads. Copy it to `.github/workflows/release.yml`
there, change its `Build` step to your build, and list the files to publish
in `FILES`. Then push a tag that starts with `v`:

```
git tag v1.0
git push origin v1.0
```

It writes the sums, makes a draft release and uploads the files and
`SHA256SUMS` to it. Then it downloads them back and checks every sum, and
only then publishes the release. It stops in these cases:

- **Before any release is made:** a file in `FILES` is missing or empty,
  `FILES` names nothing, or two files have the same name (a release names
  each file by its own name).
- **Leaving the release a draft:** a file or `SHA256SUMS` is missing from
  the release, or something differs from what was built.

A draft that was left behind is yours to look at and delete, and a
second run with the same tag stops until you do.

As it stands, its `Build` step fails on purpose: no Rattle compiler can be
downloaded yet, so it doesn't guess at your build (#1371). It doesn't sign
anything. `python3 -B stack/app/release_test.py` runs its steps with a stand-in
for `gh`, and `stack/test.sh` runs that too.

## Library API

The public modules declared in [`src/lib.rs`](src/lib.rs) are
[`args`](src/args.rs), [`cabinet`](src/cabinet.rs),
[`complete`](src/complete.rs), [`compound`](src/compound.rs), [`deb`](src/deb.rs),
[`doctor`](src/doctor.rs), [`msi`](src/msi.rs),
[`package`](src/package.rs), [`page`](src/page.rs),
[`rpm`](src/rpm.rs), [`run`](src/run.rs),
[`template`](src/template.rs), and [`watch`](src/watch.rs). The CLI is one
caller; these modules can also be used directly. A small pure starting point
is `args::parse`/`Command` and `template::valid_name`:

```rust
use app::args::{self, Command};
use app::template;

fn main() {
    let command = args::parse(&["new", "shop"]).unwrap();
    assert_eq!(command, Command::New { name: "shop".to_string() });

    assert!(template::valid_name("shop"));
    assert!(!template::valid_name("Shop"));
}
```

See [`args::parse` and `Command`](src/args.rs) for command parsing and
[`template::valid_name`](src/template.rs) for name validation.
[`run::create`](src/run.rs) is the filesystem entry point for `new`.

Build and test: `stack/test.sh app`. Negative controls: `stack/controls.py app`.
In a real browser: `python3 -B stack/app/test.py` serves a new app to
headless Chrome, sees that its button takes no click before its script listens,
edits the page before it has asked for changes (the edit shows),
clicks its counter, then edits the page's text (the counter
keeps its clicks, nothing reloads), its style sheet (swapped in place) and
its shape (the page reloads).
On a Mac: `python3 -B stack/app/package.py` packages a program, asks `codesign`,
`plutil` and `sips` about the app, and runs it from its mounted disk image.
With `ar` and each `tar` of this machine: `python3 -B stack/app/deb.py` makes a `.deb`
and reads it back; with `file` and `bsdtar`, `python3 -B stack/app/rpm.py` does so for a `.rpm`. On Debian and Ubuntu a test also has `dpkg-deb` unpack one and runs it, and on a Linux with `rpm` another asks it about a `.rpm`.
With `msiinfo`, `msiextract` and `cabextract`, `python3 -B stack/app/msi.py` makes a `.msi` and
reads it back. With `--install`, on Windows, it has Windows install, repair, replace and
remove one; [`windows-packages.yml`](../../.github/workflows/windows-packages.yml) does
that on a GitHub runner.
