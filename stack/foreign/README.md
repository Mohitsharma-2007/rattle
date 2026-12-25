# foreign

The calls into other languages that the stack needs and plain Rust cannot make. Each is one module with its
declarations, its `unsafe` blocks with their `SAFETY` comments, and safe functions around them; the crates that use it
stay free of `unsafe`. Tracking: [#850](https://github.com/openrattleorg/rattle/issues/850). It is the first crate
in `test.sh`, uses no other crate, and has no dependency.

| Module | What | Notes |
|---|---|---|
| `prng` (Windows only) | `process_prng(buf) -> bool` | `ProcessPrng` of `bcryptprimitives.dll`: one call fills the whole buffer; `true` unless the system says 0. An empty buffer is `true` with no call. Windows 8 or later, by the page |
| `webview` (macOS; on Windows without `picture` and `take`) | `run(app, program) -> Result<(), Error>`, `picture(app, size, program) -> Result<Picture, Error>`, `take(window)`, `quit()`, `wake()` | Windows with the system's web view (AppKit and WebKit, through the Objective-C runtime). `program` answers every request of their pages, hears what happens to them, which item of a menu was chosen and which shortcut of the whole system was pressed (`webview::hotkey`, through Carbon, which is loaded when the first is asked for), and says what to do with them and with the menus (`Act`, `webview::menu`); `app.follow` says which links they may follow. `picture` keeps them off the screen and returns the pixels of one page as they are when the program calls `take`. On macOS the main thread only; any other gets an error. On Windows any thread, but one program at a time. Another thread can only `wake` the program, which is then asked what it wants done |
| `webview::offscreen` (macOS only) | `Offscreen::open(app, size, program) -> Result<Offscreen, Error>`, `draw(&mut [u8])`, `press`, `release`, `move_to`, `key`, `wait` | The same for a host program that has its own window and loop: no window is shown, `draw` writes the pixels of the program's first window into the caller's memory, and the mouse and the keys come from the caller |
| `platform` (macOS only) | `badge(label)`, `declared(key)`, `media_status(media)`, `ask_media(media)` | The Dock icon's label, whether `Info.plist` has a reason, and the permission for the camera and the microphone. `ask_media` is refused without that reason |
| `panel` (macOS only) | `show(window, panel, answer) -> Result<(), NotShown>`, `dismiss(window)` | A panel for opening or saving a file, over a window of `webview`. `answer` is called once with the paths, none if the user cancelled, or dropped by `dismiss` |

On any other system the crate is empty.

`ProcessPrng` is declared with `#[link(name = "bcryptprimitives", kind = "raw-dylib")]`, so `rustc` writes the import
itself: no import library, no build script, no dependency. It is what Rust's own `std` takes its random keys from.
[`crypto::random`](../crypto/README.md#random-bytes) is its only user, and decides what a failure means (an error and a
zeroed buffer): this crate has no logic of its own to get wrong.

`webview` opens the frameworks (CoreGraphics too, for a picture) with `dlopen` when it is called. They are not linked,
because every program that uses `crypto` links this crate too. So does `platform`. Their only user is
[`ui-desktop`](../ui-desktop/README.md), which decides what to answer.

On Windows `webview` opens the system's libraries with `LoadLibraryExW` in the same way, and finds the installed
WebView2 through the registry key that Edge's updater keeps. It then calls the library of that WebView2 itself, without
Microsoft's `WebView2Loader.dll`, which would have to be shipped with every program. Microsoft documents the loader and
not that function, so a later WebView2 could change it; `run` answers `NoFramework` when the function is gone.

## Tests

`stack\test.ps1 foreign` on Windows: an empty buffer, nine sizes up to 70,000 bytes (every 4 KiB must hold a nonzero
byte, and the end must be written), two fills that differ, and a fill of 33 MiB in one call with about half of its bits
set. That last check finds a broken source (zeros, a pattern), nothing finer. Then, with WebView2 but without a screen:
a second program is refused while one runs, on another thread too; the next one runs after a panic before the first
message (a later one ends the process), and after the thread of the last one has ended; `quit` closes a window and its
child without telling the program; and a program that ends while WebView2 starts leaves it the time to wake its process.
Then two windows, most of them on the screen, get each command that changes one, alone, together and in one go, also
while the user maximizes or minimizes them, and the test measures them with its own calls to Windows. Six of these are
about a second screen and check nothing without one. All leave WebView2's files in
`%LOCALAPPDATA%\foreign-tests`. On macOS,
`stack/test.sh foreign`: a window off the main thread is refused, and what it was given is dropped, and a picture of an
impossible size is refused; the window itself is tested by `stack/ui-desktop/test.py`. Outside an app `platform` finds no
reason and asks nothing, and leaves the Dock icon alone without a window; `stack/ui-desktop/native.py` uses it in an app.
On Linux the crate has no code, so its test binary has no tests. Nothing here is proved.
