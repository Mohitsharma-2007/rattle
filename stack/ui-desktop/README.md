# ui-desktop

Desktop windows for [`ui-state`](../ui-state/README.md) apps ([#261](https://github.com/openrattleorg/rattle/issues/261)).
The app runs in the program itself as native code, with files, threads and sockets at hand, and the system's own web
view shows it. No browser is bundled, nothing is compiled to WebAssembly and no port is opened.

**macOS, and part of it on Windows.** Windows opens windows, runs their apps, changes the windows and closes them; what
it leaves out so far is [listed below](#on-windows). On Linux the crate builds and `run` answers `Err(Error::Unsupported)`.

```rust
fn main() -> Result<(), ui_desktop::Error> {
    let window = Config::new("Counter").size(420.0, 240.0);
    ui_desktop::run::<Counter>(&window, || 0)
}
```

`Counter` is an ordinary app: the one in [examples/counter.rs](examples/counter.rs) would run in a browser through
[`ui-web`](../ui-web/README.md) with only its `main` changed. To run it:

```sh
STACK_OUT=/tmp/desktop stack/test.sh ui-desktop
cd /tmp/desktop && rustc --edition 2024 -L . --extern ui=libui.rlib --extern ui_state=libui_state.rlib \
  --extern ui_desktop=libui_desktop.rlib PATH/TO/stack/ui-desktop/examples/counter.rs && ./counter
```

On Windows, in PowerShell:

```powershell
$env:STACK_OUT = "$env:TEMP\desktop"; powershell -NoProfile -File stack\test.ps1 ui-desktop
cd $env:TEMP\desktop
rustc --edition 2024 -L . --extern ui=libui.rlib --extern ui_state=libui_state.rlib `
  --extern ui_desktop=libui_desktop.rlib PATH\TO\stack\ui-desktop\examples\counter.rs; .\counter
```

| Setting | What |
|---|---|
| `Config::new(title)` | 800 by 600 points, resizable. The title is also the program's name in its menu |
| `size`, `min_size`, `resizable` | Of the page, without the title bar |
| `title_bar(false)` | No title bar and no buttons: a popup, or a page that draws its own |
| `position(x, y)` | From the top left of the main screen; near its middle otherwise |
| `child(true)` | For `open`: stays in front of the window that opens it, moves with it and closes with it, as a dialog does |
| `head(html)` | Styles, scripts and links for the page's `<head>`. Not escaped: never text from a user |
| `asset(path, type, bytes)` | A file the page loads at `path`, kept in the program with `include_bytes!`. Write spaces and accents as they are |
| `visible(false)` | Runs the page with no window on the screen, for a test |
| `quit()` | Closes every window from a handler; `run` returns |

## More windows

`open` starts another app in a window of its own, from a handler of an app that runs in one. Each has its own state;
`run` returns when the last one is closed.

```rust
("settings", _) => {
    let main = ui_desktop::this().unwrap();
    let config = Config::new("Settings").size(320.0, 200.0).child(true);
    state.settings = Some(ui_desktop::open::<Settings>(&config, move || SettingsState::new(main)).unwrap());
}
// On the root element: "data-on-window-closed" and "data-on-window-message", both naming "window".
("window", event) => match WindowEvent::read(&event) {
    Some(WindowEvent::Message { text, .. }) => state.theme = text,
    Some(WindowEvent::Closed { .. }) => state.settings = None,
    _ => {}
},
```

| On a `Window` | What |
|---|---|
| `set_title`, `set_size`, `set_position` | Points, of the page and from the top left of the main screen |
| `set_zoom(factor)` | 1 is the page's own size; between 0.1 and 10 |
| `set_color_scheme(scheme)` | Dark or light whatever the system is; `None` follows the system again |
| `set_on_top`, `set_full_screen`, `set_minimized`, `focus` | A window that is not `visible` ignores the last three |
| `send(text)` | Hands text to the app in that window |
| `ask_to_close()` | What its close button does, for a page that draws its own |
| `close()` | Closes it without asking |

They are done after the handler's answer, in order. A window that is gone by then is left alone.

| Listener on the app's root element | `WindowEvent` |
|---|---|
| `data-on-window-resize`, `data-on-window-move` | `Resized { width, height }`, `Moved { x, y }` |
| `data-on-window-change` | `Changed`: `environment()` says something else now, see below |
| `data-on-window-focus`, `data-on-window-blur` | `Focused`, `Blurred` |
| `data-on-window-close` | `CloseAsked`: the user wants to close it, and `Control::prevent_default` keeps it open |
| `data-on-window-closed` | `Closed { window }`: one that this app opened is gone, and its state is dropped |
| `data-on-window-message` | `Message { from, text }` |
| `data-on-menu` | `Menu { item }`: the user chose the item with this name, in a menu this app set or showed |
| `data-on-shortcut` | `Shortcut { name }`: the user pressed the keys this app registered under this name |
| `data-on-shortcut-refused` | `ShortcutRefused { name, why }`: they do not work, and the app holds nothing under this name |

An event that comes before the window's app has started waits for it; one that comes while the page is being replaced by
another is lost. A window whose app has not started, or did not answer the last time it was asked, closes at once.

## Its size, dark mode and reduced motion

An app can choose its layout by the size of its window, and follow the user's dark mode and wish for less motion.
`environment()` says how they are now for the window whose app runs, and `report` passes that to a
`ui_state::window::Window` of [`ui-state`](../ui-state/README.md), which wakes only the readers of what changed:

```rust
fn first() -> State {
    let mut window = Window::new(Size { width: 0.0, height: 0.0 });
    ui_desktop::report(&mut window); // the first page is already right
    let narrow = window.watch(Query::all([Condition::MaxWidth(500.0)]));
    State { window, narrow }
}
// in `view`, on the app's root element: data-on-window-change="changed"
// in `on_event`:
"changed" => ui_desktop::report(&mut state.window),
```

[examples/window.rs](examples/window.rs) is a whole app that does this. The event `window-change` comes after each
change, also one the app made itself with `set_size` or `set_color_scheme`. Each window has its own size and scheme,
and its app hears only of those. The size is that of the page, in points, without the title bar. A page's own CSS media
queries work as in a browser and need none of this.

## Features of macOS

A component calls a feature of the system through [`ui_desktop::native`](src/native.rs)
([#350](https://github.com/openrattleorg/rattle/issues/350)):

```rust
native::call(Badge("3".into()))      // a label on the Dock icon: Ok(Some("3")) is what macOS then shows
native::access(Permission::Camera)   // Undeclared, NotAsked, Refused, Blocked, Allowed or Unsupported
native::ask(Permission::Camera)      // macOS asks the user; look at `access` in a later event
```

A feature is a `Plugin`: a value with one method, `run`, and the list of permissions it `NEEDS`. `call` runs it
only when every one is `Allowed`, and otherwise says which is missing and why. An app adds its own the same way;
[examples/native.rs](examples/native.rs) has one that needs the camera.

The app says in its `app.json` why it wants a permission, and `app package` puts that into the app
([`camera` and `microphone`](../app/README.md#a-macos-app)). Without it, or outside an app, the permission is
`Undeclared` and `ask` does nothing, because macOS ends a program that asks without a reason.

### Opening and saving files

The system's own panels are plugins too ([`ui_desktop::dialog`](src/dialog.rs)). `call` shows one and returns; the
answer comes later, as an event with the name you give, on the app's root element:

```rust
("add", _) => state.shown = native::call(OpenFile::new("opened").message("Pictures to add").extensions(&["png"]).many()),
("export", _) => state.shown = native::call(SaveFile::new("saved", "Untitled.txt")),
// On the root element: "data-on-opened" and "data-on-saved", naming these.
("opened", event) => state.pictures.extend(dialog::paths(&event).unwrap_or_default()),
("saved", event) => if let Some([path]) = dialog::paths(&event).as_deref() { state.write_to(path) },
```

| | What |
|---|---|
| `OpenFile::new(event)` | One file; `many()` for several, `folders()` for a folder instead |
| `SaveFile::new(event, name)` | A place for a file, with a name to begin with. macOS asks before a name that is taken |
| `message`, `extensions` | A line at the top; the endings a name may have |
| `dialog::paths(&event)` | What the user chose, empty if they cancelled |
| `Ok(Err(NotShown))` | `NoWindow`, `AlreadyOpen` (one panel at a time in all windows) or `BadEvent`; then no event comes |
| `dialog::answer_with(user)` | For your tests: `user` gives the paths and no panel is shown |

Nothing is opened, read or written: the app does that with the path. The answer goes to the window
whose app asked. A panel closes without an answer when that window's page starts again or the window closes. Under
`visible(false)`, where nobody could answer, it is made, transparent, and cancelled at once.

| What is there | What is not |
|---|---|
| The panels for files | A first folder, files and folders in one panel, a file input in the page |
| The Dock label; how the camera and the microphone stand, and asking for them | Taking a picture or a sound, location, Bluetooth, notifications |
| macOS | iOS and Android, Windows and Linux: every permission is `Unsupported` |
| A plugin's `NEEDS`, checked when it is called | Copying `NEEDS` into `app.json` by itself: you write the reason there |

## Work that takes a while, and calls to a server

A handler that blocks holds up its page. What the page itself is to answer, a handler awaits with
[`js::call_async`](../ui-web/README.md#call-javascript-with-typed-answers) in a future that it spawns; the window goes on
meanwhile. For any other work, `task::start` runs the work on a thread of its own and returns; when it is
done, the app gets an event with the name you give, on its root element, and takes the answer. That is how an app calls
a server function of [`rpc`](../rpc/README.md), which blocks until the server answered
([#1160](https://github.com/openrattleorg/rattle/issues/1160)):

```rust
("ask", _) => {
    let transport = HttpTransport::new("http://127.0.0.1:8080");
    state.asked = task::start("priced", move || price::call(&transport, "tea".to_owned())).ok();
}
// On the root element: "data-on-priced", naming this.
("priced", _) => if let Some(answer) = state.asked.as_ref().and_then(Task::take) { state.price = answer },
```

| | What |
|---|---|
| `task::start(event, work)` | From a handler, or while the app makes its first state. A `Task`, or `NotStarted`: `NoWindow`, `BadEvent` or `NoThread` |
| `task.take()` | The answer, once; `None` while the work goes on; `Err(Panicked)` if it panicked |
| Dropping the `Task` | Nobody waits any more: no event comes. The work itself goes on |

The event goes to the window whose app asked. The crate knows nothing of servers: the work can be anything, such as
reading a large file. Each piece of work has a thread, so start few at a time. What is not done when the program ends is
cut off, and `picture` does not wait for it.

[examples/server.rs](examples/server.rs) is an app and its server from one source: the body of a function is only in
the program built with `--cfg rpc_server`. Over the internet the app needs `https://`, for which `HttpTransport` takes
the certificates to trust in `options.tls`; it keeps no `Secure` cookies, so a sign-in that uses them does not work yet.

## Pictures

`picture` takes an app and a state as `run` does, shows no window, and returns what the page looks like, for a test
that compares pixels or for a screenshot:

```rust
let picture = ui_desktop::picture::<Counter>(&window, || 3)?;
assert_eq!(picture.pixel(10, 10), Some([200, 40, 0, 255])); // red, green, blue, opacity
std::fs::write("counter.png", picture.png())?;
```

It is taken once the app has drawn itself and its `<img>` images and fonts are there, one pixel for each point of
`size`, in sRGB and in the light appearance. An image that only a style names is not waited for if the app added the
element. An image that never finishes loading is waited for without end; an app that can't start or quits first, or a
side over 16,384 points, is `Err(NoPicture)`. The system draws the text, so its exact pixels can differ
between two versions of macOS or two screens: compare boxes and colours, or allow a small difference. It pictures an
app's first state, so give it the state you want to see. It shows no scrollbars,
whatever the Mac's setting. It was only tried with a user logged in to the Mac's desktop.

## Inside another program

A program with a window and a loop of its own, such as a game, can show an app in its own picture: a menu, a tool
panel. `Offscreen` never opens a window. The host asks for a picture when it wants one, in memory that it owns, and
passes on the mouse and the keys that are meant for the app:

```rust
let mut panel = Offscreen::open::<Counter>(&Config::new("Counter").size(300.0, 200.0), || 0)?;
let mut pixels = vec![0; 300 * 200 * 4]; // the host's own, for its texture
// for each picture the host draws:
panel.move_to(mouse.x, mouse.y);
panel.click(20.0, 20.0);
panel.text("hello");
panel.key(Key::Enter);
panel.render(&mut pixels)?;
```

The page gets the same events as from a person, so focus, hover, typing and submitting work, and animations run. The
pixels are laid out as in `Picture`. The app only runs while the host is in `render` (or runs the main thread's run
loop), and input arrives in the order it was given, so what a click changes is in one of the next pictures. A small
panel took about a millisecond on the Mac it was tried on.

| Good to know | |
|---|---|
| `render` answers `Err(NoPicture)` and leaves the memory alone | It has another length, the app quit or can't start, or the page was silent for 10 seconds |
| `is_open()` is `false` once the app called `quit` | The host's own event loop goes on; drop the `Offscreen` |
| The host's menu, its delegate and its windows are left as they are | Its run loop does run inside `render`, so a timer of the host can fire there |
| The hidden window is in `NSApplication`'s list and says that it is visible | WebKit stops the animations of a page that is not. A host that goes through that list will meet it |
| The page is opaque and has one pixel for each point | No see-through panels and no Retina sharpness yet |
| Pixels go through memory | Copying them into a texture of the graphics card is the host's work |
| Not there yet | The wheel, the other mouse buttons, a double click, keys held with Shift or Command, a new size |
| In a drag the page reads `event.buttons` as 0 | macOS reports the real mouse there; `pointerdown` and `pointerup` are right |

## Menus and a tray icon

A menu is a value. An app makes it again whenever what it shows changes, in a handler or in a
[`reactive`](../ui-state/README.md) effect that reads the signals; setting the menu that is there already does nothing.

```rust
graph.effect(move |cx| {
    let save = Item::new("Save", "save").shortcut(&command_s).unwrap().enabled(*cx.read(dirty)?);
    menu::set_menus(vec![Menu::new("File").item(save), Menu::edit(), Menu::window()]);
    None
});
// On the root element: "data-on-menu", naming "menu".
("menu", event) => if let Some(WindowEvent::Menu { item }) = WindowEvent::read(&event) { state.choose(&item) },
```

| In `menu` | What |
|---|---|
| `Menu::new(title)` | `item`, `separator` and `menu`, for a menu inside it, add to its end |
| `Item::new(label, name)` | `shortcut` for keys that work while the program is in front, `enabled`, `checked` |
| `Menu::edit()`, `Menu::window()` | What macOS does itself: copy and paste, minimize and close. The bar has these two until it is set |
| `set_menus(menus)` | The menu bar, after the program's own menu. One for the program: the last app that set it hears of its items |
| `set_tray(Some(Tray::new(title, menu)))` | An icon in the system's menu bar. `image` takes the bytes of a PNG, of which macOS uses the shape |
| `show_menu(menu)` | A menu at the pointer, for `data-on-contextmenu` with `Control::prevent_default` |
| `choose(name)` | Chooses an item as the user would, for a test. One that is not enabled does nothing |

Leave `Menu::edit()` out and Command-C does nothing in a text field. When the window whose app set them closes, the bar
has its first menus again and the tray icon goes. An app in a `picture` or in `offscreen` has no menus: these calls do
nothing there, and leave the host program's own menu alone.

## Shortcuts that work in every program

An app can ask for keys that reach it whatever program is in front. For keys that work only while this program is in
front, give an item of a menu a `shortcut`.

```rust
shortcuts::register("find", &Shortcut::new("k", COMMAND_SHIFT))?;
// On the root element: "data-on-shortcut" and "data-on-shortcut-refused", both naming "shortcut".
("shortcut", event) => match WindowEvent::read(&event) {
    Some(WindowEvent::Shortcut { .. }) => state.find(),
    Some(WindowEvent::ShortcutRefused { why, .. }) => state.say_why(why),
    _ => {}
},
```

| In `shortcuts` | What |
|---|---|
| `register(name, shortcut)` | Asks for the keys. A name that is there already gets the new ones. `Err(NoSuchKey)` for a key no shortcut can have |
| `unregister(name)` | Gives them back. Closing the window does too |
| `press(name)` | Does what a press of the keys does, for a test. Nothing for keys that were refused or given back |

| `Refusal` | Why the keys do not work |
|---|---|
| `Taken` | macOS uses them, or a program holds them for itself, this one too |
| `NoKey` | The user's keyboard layout has no such key |
| `Failed` | macOS said no for another reason |

The keys are held for this program alone, so no other gets them while it runs. macOS does not tell when another program
holds the same keys without asking for them alone: they are then registered here with no word of it. A letter is looked
up in the keyboard layout in use when it is registered, and stays on that key if the user changes the layout. An app in
`offscreen` is refused with `Failed`, since the keys are the host program's to give, and one in a `picture` hears nothing.

## How it works

The page is drawn by `ui-web`'s own [`ui.js`](../ui-web/src/ui.js), so events, forms, focus, custom events, logs
(in the web view's console) and `ui_web::script` work as they do in a browser. In a browser `ui.js` calls the app's
WebAssembly exports; here [`desktop.js`](src/desktop.js) turns each call into a request for
`app://localhost/__app/...`, which the web view hands to this process. The requests are synchronous, so a handler can
still cancel a submit or a link, and a slow handler holds up the page, as it does in a browser.

| What it keeps | Why |
|---|---|
| Nothing listens on a port | No other program or site can talk to the app |
| The window opens only the program's own pages, in frames too | No site runs beside the app, where it could call it |
| A clicked `http`, `https` or `mailto` link opens in the user's own browser; every other scheme is refused | A page can't start other programs |
| A handler's cancel reaches the browser in time | A handled submit never leaves the page |
| Closing a window drops its app's state, and `run` returns after the last one | Files and sockets it owns are closed |
| Reloading the page, or going back to it, starts the app again from its first state | As in a browser |
| The app runs for the page itself, never for a copy of it in a frame | A window holds one app, and the page around the frame is using it |
| A second `run` while a window is open answers `Err(AlreadyRunning)` and leaves its app alone | Another window is for `open` |

If the user quits the program instead (Command-Q, the Dock, logging out), macOS ends the process: the app's state is
dropped first, no window is asked, and `run` does not return.

The calls to AppKit and WebKit, and on Windows to WebView2, are in [`foreign::webview`](../foreign/README.md); this
crate has no `unsafe`. Those libraries, the Objective-C runtime and the declarations in that module are trusted. These
are tests, not proofs.

## On Windows

The web view is WebView2, which is part of Windows 11. The program looks for it when `run` is called, and nothing of it
is shipped or linked: without it, or with one that does not start, `run` answers `Err(Error::NoWebView)`. It keeps its
files in `%LOCALAPPDATA%\PROGRAM NAME\WebView2`.

| Not there yet | What happens |
|---|---|
| Menus and the tray icon | Nothing is shown |
| Shortcuts that work in every program | Refused with `Failed` |
| `picture`, `Offscreen`, panels for files, permissions | An error or `Unsupported`, as on Linux |

Windows chooses where a window opens; without a title bar that is the top left of the main screen. With `position` it
moves from there at once, which can be seen. `alert` shows WebView2's own dialog, and a file input is left to WebView2
too (not tried).

A point is a pixel at a scale of 100%. A size counts with the scale of the screen that the window is on, a place with
that of the main screen, wherever the window is. A new size or place ends the maximized state. For a window that is
minimized or fills the screen, it waits until the window is back. But a full screen window with a place on another
screen goes to that screen at once and fills it.

A window that does not have the keyboard when it fills the screen isn't brought to the front, so the taskbar can cover
its edge until the user clicks it. The title bar is as dark or light as the system, or as `set_color_scheme` says;
before Windows 11 it may stay light (not tried). A window that is not `visible` changes too, but WebView2 doesn't tell
its page, so its app does not hear of a new size or scheme.

With some AMD drivers the pointer stands still while a window fills the screen, though it works: seen on a Radeon RX
7800 XT, and other WebView2 and Chromium apps have it too. Starting the program with
`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--disable-direct-composition` avoids it.

A program that ends before its first page is there takes up to half a second longer, with its windows gone: WebView2
starts a process asleep and wakes it from this program. On a very slow computer that can be too short, and the process
stays, asleep, until the user logs out.

A `child` window stays in front of the one that opens it and closes with it, but does not move with it. WebView2 says
that the user asked for a page, not that it was by a click on a link: for a few seconds after a click or a key, a script
of the page can open the browser too.

## What it doesn't do yet

Linux, and [the rest of Windows](#on-windows); a texture of the graphics card as the target
([#346](https://github.com/openrattleorg/rattle/issues/346)). A link with `target="_blank"` to one of the app's own
pages does nothing, and on macOS neither do a file input and `alert`. Work on another thread tells the app once, when it
is done: it can't yet report how far it is, and it can't be stopped.

## Tests

```sh
stack/test.sh ui-desktop
stack/controls.py ui-desktop    # and foreign
python3 -B stack/ui-desktop/test.py          # macOS
python3 -B stack/ui-desktop/native.py        # macOS
python -B stack/ui-desktop/click.py          # Windows; shows windows and takes the mouse for a second
```

The first tests every answer to the window without one, on any system. `click.py` opens a real window on Windows with
[examples/click.rs](examples/click.rs), clicks its button twice with the mouse and closes it by its X. Before that the
page tries to leave for another site, which must not get a request, and a message from the app must not pass for a click
of the user. `test.py` opens real windows on macOS, off the screen. In both,
[examples/window.rs](examples/window.rs) resizes its own and turns it from light to dark or back, and the test checks
what the app heard. [examples/ticks.rs](examples/ticks.rs) has a timer that ticks by itself, stops with its component
and starts again. Then comes one (`--show` puts it on the screen) with [examples/check.rs](examples/check.rs), where a script in the page clicks, types and submits,
runs a script of the app, loads assets, chooses items of the menu bar and of the tray icon's menu, registers, presses
and gives back a shortcut, asks for one that another program holds, opens a second window that is resized, moved, zoomed and refuses to close once, puts itself in a frame, tries to leave for another
site, goes to another page and back, and then has the app quit. Then it runs
[examples/dialog.rs](examples/dialog.rs) twice: a stand-in for the user chooses two files and cancels a save, and real
panels are made, unseen, and cancelled by the program, also in a second window that closes with its panel. A program
can't press a panel's Open button, so an answer with a file from a real panel is not tested. Then it takes pictures with
[examples/picture.rs](examples/picture.rs), one of them larger than most screens, and reads the files back with Python's
zlib and with macOS's own image reader. Then [examples/offscreen.rs](examples/offscreen.rs) is a host program: it draws
an app into its own memory, moves over a button, clicks it, types in a field and reads the pixels. After that it builds
[examples/server.rs](examples/server.rs) as a server and as an app, on this Mac and over plain `http://`: the server
holds its first answer back until the page has called three more times, and then come an answer, the function's own error,
a server that is not there, work that panics and a task that was dropped. CI does not run `test.py` yet; the unit tests
of `task`, which it does run, stand in for the page but not for the wake-up of the main thread.

`native.py` packages [examples/native.rs](examples/native.rs) with `app package` and runs it off the screen: a component
puts a label on the Dock icon and takes it away, and the camera is declared where the microphone is not. It never asks
for the camera, which would put a question on the screen, so the question itself and the answers `Allowed` and
`Refused` are not tested on a real Mac.
