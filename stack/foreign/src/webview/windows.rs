//! Windows with the system's web view on Windows: a window of `user32` with WebView2 in it.
//!
//! Does what `webview.rs` does on macOS, for the same callers: `run` opens the windows its `Program` asks for, asks it
//! for every page and file they load, tells it what happens to them, and returns when the last one is closed. Nothing
//! here listens on a port: WebView2 hands each request for a URL of the program's own scheme to this process, on the
//! thread that called `run`. What `Act` lists and `perform` leaves out is not there on Windows yet (issue 261).
//!
//! WebView2 is part of Windows 11 and comes with Edge on Windows 10. Its runtime is opened where the registry says it
//! is, so that no program has to bring Microsoft's `WebView2Loader.dll`.
//!
//! WebView2 makes its objects while the event loop runs, so a window is there before its view: what is to be done to
//! the view by then waits in `Open::waiting`. And it frees a view's handlers when the view is closed, so a window is
//! never closed inside a call from WebView2: what the program wants done is done by a message of its own (`SETTLE`).

mod com;
mod program;
mod win32;

pub use program::*;

use com::{Com, Outcome, handler};
use std::cell::{Cell, RefCell};
use std::mem::transmute;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::time::{Duration, Instant};
use win32::{
    Change, Class, Id, Limits, Message, Placement, Point, Rect, Screen, System, function, keep_classes, library, system,
    wide,
};

const DESTROY: u32 = 0x02;
const MOVE: u32 = 0x03;
const SIZE: u32 = 0x05;
const ACTIVATE: u32 = 0x06;
const SET_FOCUS: u32 = 0x07;
const CLOSE: u32 = 0x10;
const SHOWN: u32 = 0x18;
const SETTING_CHANGED: u32 = 0x1A;
const GET_LIMITS: u32 = 0x24;
const PLACE_CHANGES: u32 = 0x46;
const SCREENS_CHANGED: u32 = 0x7E;
const SCALE_CHANGED: u32 = 0x02E0;
/// To the hidden window: ask the program what it wants done.
const SETTLE: u32 = 0x8000;
/// To a window: its view is gone, close it.
const GONE: u32 = 0x8001;
/// To a window: it is back, or has another size or place, so it gets what waited (`catch_up`).
const LATER: u32 = 0x8002;
const TITLED: u32 = 0x00C0_0000;
const RESIZABLE_AND_MAXIMIZABLE: u32 = 0x0005_0000;
/// The parts of a style that a window is without while it fills the screen.
const FRAME: u32 = TITLED | RESIZABLE_AND_MAXIMIZABLE;
/// How far, at the most, a corner may be from the top left of the main screen, in points.
const THE_MOST: f64 = 16384.0;

/// One open window, in `OPEN` from the time it is made until Windows says that it is destroyed.
struct Open {
    window: u64,
    shown: Id,
    visible: bool,
    min_size: (f64, f64),
    style: u32,
    /// `None` until WebView2 has made it.
    view: Option<View>,
    /// What to do to the view once it is there.
    waiting: Vec<Act>,
    /// The last size and place in points that were asked for and that the window does not have yet. `catch_up` gives
    /// them to it.
    later_size: Option<(f64, f64)>,
    later_place: Option<(f64, f64)>,
    /// Full screen, it has not gone yet to the screen that `later_place` is on.
    new_place: bool,
    /// It is to fill the screen.
    full: bool,
    /// How it was before it filled the screen; `None` while it does not.
    before: Option<Before>,
    /// It is leaving the maximized state, and is not to come out over other windows.
    keeps_order: bool,
    /// What `Act::Dark` asked for last.
    dark: Option<bool>,
}

/// How a window was before it filled the screen: what Windows needs to maximize it again, its rectangle, and the size
/// of its page in points at the scale it had.
struct Before {
    placement: Placement,
    all: Rect,
    page: (f64, f64),
    scale: f64,
}

#[derive(Clone)]
struct View {
    controller: Com,
    view: Com,
}

/// What is needed from `App` later.
struct Shared {
    scheme: String,
    url: String,
}

thread_local! {
    static PROGRAM: RefCell<Option<Box<dyn Program>>> = const { RefCell::new(None) };
    static OPEN: RefCell<Vec<Open>> = const { RefCell::new(Vec::new()) };
    static SHARED: RefCell<Option<Shared>> = const { RefCell::new(None) };
    static ENVIRONMENT: RefCell<Option<Com>> = const { RefCell::new(None) };
    static FOLLOW: Cell<fn(&str, bool) -> Follow> = const { Cell::new(refuse) };
    /// This is the thread that runs the program.
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    static SETTLING: Cell<bool> = const { Cell::new(false) };
    /// The event loop is to end, and whether that is because there is no web view.
    static ENDED: Cell<bool> = const { Cell::new(false) };
    static FAILED: Cell<bool> = const { Cell::new(false) };
    /// By when the process of WebView2 is awake (`Running::drop`), from the time that the first view is asked for.
    static AWAKE: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// A program runs, on whatever thread. One at a time in the whole process, since there is one `HIDDEN`.
static TAKEN: AtomicBool = AtomicBool::new(false);

/// The hidden window that gets `SETTLE`, null while no program runs. Any thread may post to it.
static HIDDEN: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(null_mut());

fn refuse(_: &str, _: bool) -> Follow {
    Follow::Refuse
}

/// The program's own scheme, for `com`.
fn scheme() -> String {
    SHARED.with_borrow(|shared| shared.as_ref().map(|shared| shared.scheme.clone()).unwrap_or_default())
}

/// The origin of the program's pages: their URL up to its path.
fn origin() -> String {
    SHARED.with_borrow(|shared| {
        let Some(Shared { url, .. }) = shared else { return String::new() };
        let host = url.find("://").map_or(0, |at| at + 3);
        url[..url[host..].find('/').map_or(url.len(), |at| host + at)].to_owned()
    })
}

/// Something about the open window with this number.
fn named<T>(window: u64, get: impl FnOnce(&mut Open) -> T) -> Option<T> {
    OPEN.with_borrow_mut(|open| open.iter_mut().find(|open| open.window == window).map(get))
}

/// Something about the open window that this is.
fn which<T>(shown: Id, get: impl FnOnce(&mut Open) -> T) -> Option<T> {
    OPEN.with_borrow_mut(|open| open.iter_mut().find(|open| open.shown == shown).map(get))
}

/// Calls the program, unless it is gone or this is reached from inside one of its own calls.
fn program<T>(call: impl FnOnce(&mut (dyn Program + 'static)) -> T) -> Option<T> {
    PROGRAM.with(|program| {
        let mut program = program.try_borrow_mut().ok()?;
        Some(call(program.as_deref_mut()?))
    })
}

/// Tells the program, and later does what it wants done.
fn tell(shown: Id, what: Happened) {
    if let Some(window) = which(shown, |open| open.window) {
        program(|program| program.happened(window, what));
        wake();
    }
}

/// Does what the program wants done, until it wants nothing more. Windows calls `procedure` while it does one of these
/// things; what the program wants then is done by the call already here.
fn settle(system: &System) {
    if SETTLING.replace(true) {
        return;
    }
    while let Some((window, act)) = program(|program| program.next()).flatten() {
        perform(system, window, act);
    }
    SETTLING.set(false);
    if OPEN.with_borrow(Vec::is_empty) {
        quit();
    }
}

/// There is no web view: ends the event loop, and `run` says so.
fn fail() {
    FAILED.set(true);
    quit();
}

/// Pixels in a point, where this window is.
fn scale(system: &System, shown: Id) -> f64 {
    // SAFETY: a window that is gone has no scale, which is 0.
    f64::from(unsafe { (system.dots_per_inch)(shown) }.max(1)) / 96.0
}

/// The size of a window whose page has this size in points.
fn outer(system: &System, shown: Id, style: u32, (width, height): (f64, f64)) -> (i32, i32) {
    let scale = scale(system, shown);
    // In this order, what is not a number becomes one.
    let pixels = |points: f64| (points.max(0.0).min(MAX_SIDE as f64) * scale).round() as i32;
    let mut frame = Rect { left: 0, top: 0, right: pixels(width), bottom: pixels(height) };
    // SAFETY: `frame` is valid for the call. When it fails, the frame stays that of the page.
    unsafe { (system.frame_rect)(&mut frame, style, 0, 0, (scale * 96.0) as u32) };
    (frame.right - frame.left, frame.bottom - frame.top)
}

/// Pixels in a point, on the screen at (0, 0), which is the main one: every corner is counted from it, on every screen.
/// `1.0` when Windows does not say.
fn main_scale(system: &System) -> f64 {
    const THE_MAIN_SCREEN: u32 = 1;
    const THE_EFFECTIVE_DOTS: i32 = 0;
    // SAFETY: `point` is a live value, and the flags ask for the monitor that holds it.
    let monitor = unsafe { (system.monitor_at)(Point { x: 0, y: 0 }, THE_MAIN_SCREEN) };
    if monitor.is_null() {
        return 1.0;
    }
    let (mut across, mut down) = (0_u32, 0_u32);
    // SAFETY: `monitor` is one that Windows gave, and both numbers have room for what it writes.
    if unsafe { (system.screen_dots)(monitor, THE_EFFECTIVE_DOTS, &mut across, &mut down) } < 0 {
        return 1.0;
    }
    f64::from(across.max(1)) / 96.0
}

/// The rectangle that you see: the frame of the window that the screen shows, in pixels of the whole screen, also for
/// a hidden window. The one of `window_rect` when Windows does not say.
fn seen(system: &System, shown: Id) -> Rect {
    const FRAME_BOUNDS: u32 = 9;
    let mut seen = Rect::default();
    // SAFETY: `seen` has room for the rectangle, and Windows fills it for a live window, hidden or not.
    if unsafe { (system.window_part)(shown, FRAME_BOUNDS, &mut seen, size_of::<Rect>() as u32) } == 0 {
        return seen;
    }
    rect(system.window_rect, shown)
}

/// Gives a window what was asked for and what it does not have yet, in this order: it leaves full screen, gets its size
/// and its place, and fills the screen. One that is to stay full screen would no longer fill it with another size or
/// place, so there these go on waiting, but it goes at once to the screen that its new place is on.
fn catch_up(system: &System, shown: Id) {
    if waits(system, shown) {
        return;
    }
    // What is done is taken out before any call: Windows may call `procedure` inside it.
    let leaves = which(shown, |open| (open.style, if open.full { None } else { open.before.take() }));
    let Some((style, before)) = leaves else { return };
    if let Some(before) = before {
        leave_full(system, shown, style, before);
    }
    let waited = which(shown, |open| match open.before {
        Some(_) => (None, None),
        None => (open.later_size.take(), open.later_place.take()),
    });
    let Some((size, corner)) = waited else { return };
    if size.is_some() || corner.is_some() {
        leave_maximized(system, shown);
    }
    if let Some(size) = size {
        resize(system, shown, style, size);
    }
    if let Some(corner) = corner {
        place(system, shown, corner);
    }
    if which(shown, |open| open.full) == Some(true) {
        fill(system, shown, screen_of_new_place(system, shown));
    }
}

/// The screen that most of a full screen window will be on at the place it was given since the last call, if it was
/// given one: the screen of its middle, at the size it has when it is neither full screen nor maximized.
fn screen_of_new_place(system: &System, shown: Id) -> Option<Id> {
    const THE_NEAREST: u32 = 2;
    let place = which(shown, |open| {
        let new = std::mem::take(&mut open.new_place);
        let size = open.before.as_ref()?.placement.normal;
        open.later_place.filter(|_| new).map(|corner| (corner, size))
    });
    let ((x, y), Rect { left, top, right, bottom }) = place??;
    let scale = main_scale(system);
    let middle = Point {
        x: (x * scale).round() as i32 + (right - left) / 2,
        y: (y * scale).round() as i32 + (bottom - top) / 2,
    };
    // SAFETY: a call with no pointers.
    Some(unsafe { (system.monitor_at)(middle, THE_NEAREST) })
}

/// Has `catch_up` look at a window after the message that Windows is busy with, if it may have something to do.
fn catch_up_later(system: &System, shown: Id) {
    let sized = |open: &mut Open| open.later_size.is_some() || open.later_place.is_some();
    if which(shown, |open| sized(open) || open.full || open.before.is_some()) == Some(true) {
        // SAFETY: a message with no pointers in it.
        unsafe { (system.post_message)(shown, LATER, 0, 0) };
    }
}

/// Whether a window has to be back before it can get anything: a minimized one would forget it, and one that Windows
/// hides because its parent is minimized would be shown by it.
fn waits(system: &System, shown: Id) -> bool {
    const VISIBLE: i32 = 0x1000_0000;
    // SAFETY: two calls with no pointers.
    let (minimized, style) = unsafe { ((system.is_minimized)(shown) != 0, (system.window_style)(shown, STYLE)) };
    minimized || (style & VISIBLE == 0 && which(shown, |open| open.visible) == Some(true))
}

/// Which of the numbers that `window_style` reads is the style.
const STYLE: i32 = -16;

/// Takes the frame off a window, if it still has it, and has it fill `on`, or else the screen that it is on. Its place
/// in front of or behind other windows stays, and so does the keyboard.
fn fill(system: &System, shown: Id, on: Option<Id>) {
    const THE_NEAREST: u32 = 2;
    const KEEP_ORDER_NEW_FRAME: u32 = 0x0004 | 0x0010 | 0x0020;
    let mut screen = Screen { size: size_of::<Screen>() as u32, ..Screen::default() };
    // SAFETY: a call with no pointers.
    let on = on.unwrap_or_else(|| unsafe { (system.monitor_of)(shown, THE_NEAREST) });
    // SAFETY: `screen` says its size and is valid for the call.
    if unsafe { (system.monitor_info)(on, &mut screen) } == 0 {
        return;
    }
    let Rect { left, top, right, bottom } = screen.all;
    let now = rect(system.window_rect, shown);
    if which(shown, |open| open.before.is_some()) == Some(true) {
        if (now.left, now.top, now.right, now.bottom) == (left, top, right, bottom) {
            return;
        }
    } else {
        let mut placement = Placement { size: size_of::<Placement>() as u32, ..Placement::default() };
        // SAFETY: `placement` says its size and is valid for the call.
        if unsafe { (system.placement)(shown, &mut placement) } == 0 {
            return;
        }
        let (page, scale) = (rect(system.client_rect, shown), scale(system, shown));
        let page = (f64::from(page.right) / scale, f64::from(page.bottom) / scale);
        _ = which(shown, |open| open.before = Some(Before { placement, all: now, page, scale }));
        // SAFETY: the window is live and belongs to this thread, and neither call has a pointer.
        unsafe { (system.set_window_style)(shown, STYLE, (system.window_style)(shown, STYLE) & !(FRAME as i32)) };
    }
    // SAFETY: as above.
    unsafe {
        (system.set_position)(shown, null_mut(), left, top, right - left, bottom - top, KEEP_ORDER_NEW_FRAME);
    }
}

/// Gives a window that filled the screen the frame of its `style`, and the place, the size and the state of `before`.
fn leave_full(system: &System, shown: Id, style: u32, before: Before) {
    const NO_SCREEN: u32 = 0;
    const MAXIMIZED: u32 = 3;
    const NORMAL_NOT_ACTIVE: u32 = 4;
    const KEEP_ORDER_NEW_FRAME: u32 = 0x0004 | 0x0010 | 0x0020;
    const ONLY_NEW_FRAME: u32 = 0x0001 | 0x0002 | KEEP_ORDER_NEW_FRAME;
    let Before { mut placement, all: Rect { left, top, right, bottom }, page, scale: scale_before } = before;
    let maximized = placement.show == MAXIMIZED;
    // SAFETY: the window is live and belongs to this thread, and `placement` is as Windows wrote it, but for how to
    // show.
    unsafe {
        (system.set_window_style)(shown, STYLE, (system.window_style)(shown, STYLE) | (style & FRAME) as i32);
        let middle = Point { x: (left + right) / 2, y: (top + bottom) / 2 };
        if maximized || (system.monitor_at)(middle, NO_SCREEN).is_null() {
            // Windows also finds a place for one whose screen is gone.
            placement.show = if maximized { MAXIMIZED } else { NORMAL_NOT_ACTIVE };
            (system.set_placement)(shown, &placement);
            (system.set_position)(shown, null_mut(), 0, 0, 0, 0, ONLY_NEW_FRAME);
        } else {
            // Another program may have maximized it meanwhile.
            leave_maximized(system, shown);
            // Not by `placement`: for a window at one side of its screen it has an older place and size. Twice, because
            // the first may take it to a screen with another scale, which changes its size (`SCALE_CHANGED`).
            for _ in 0..2 {
                let (width, height) = (right - left, bottom - top);
                (system.set_position)(shown, null_mut(), left, top, width, height, KEEP_ORDER_NEW_FRAME);
            }
        }
    }
    if !maximized && scale(system, shown) != scale_before {
        resize(system, shown, style, page);
    }
}

/// Draws the title bar of a window dark or light, or as the system is with `None`: Windows itself draws it light for
/// every window that does not ask. Before Windows 11 it may stay light.
fn paint_bar(system: &System, shown: Id, dark: Option<bool>) {
    const DARK_FRAME: u32 = 20;
    let dark = i32::from(dark.unwrap_or_else(|| system_dark(system)));
    // SAFETY: `dark` is valid for the call, and has the size that is said.
    unsafe { (system.set_window_part)(shown, DARK_FRAME, &dark, size_of::<i32>() as u32) };
}

/// Whether the user has programs dark. Light when Windows does not say.
fn system_dark(system: &System) -> bool {
    const THIS_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const NUMBER: u32 = 0x10;
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let value = wide("AppsUseLightTheme");
    let (mut light, mut size) = (1_u32, size_of::<u32>() as u32);
    // SAFETY: both names end in a zero, and `size` is what `light` has room for, in bytes.
    let failed = unsafe {
        let (key, value, into) = (key.as_ptr(), value.as_ptr(), (&raw mut light).cast());
        (system.registry_value)(THIS_USER, key, value, NUMBER, null_mut(), into, &mut size)
    };
    failed == 0 && light == 0
}

/// Leaves the maximized state, so that a new size or place is what the window is left with. Only a window that really
/// is maximized is told to: for a hidden one the call would show it. The window does not get the keyboard, and stays in
/// front of or behind other windows as it was: Windows would bring it out over them, so `procedure` says no to that.
fn leave_maximized(system: &System, shown: Id) {
    const RESTORED_NOT_ACTIVE: i32 = 4;
    // SAFETY: a call with no pointers.
    if unsafe { (system.is_maximized)(shown) } != 0 {
        _ = which(shown, |open| open.keeps_order = true);
        // SAFETY: the window is live and belongs to this thread, and it really is maximized.
        unsafe { (system.show_window)(shown, RESTORED_NOT_ACTIVE) };
        _ = which(shown, |open| open.keeps_order = false);
    }
}

/// Makes the page of `shown` this size in points, at the scale of the screen that it is on, and keeps the corner that
/// you see where it is.
fn resize(system: &System, shown: Id, style: u32, (width, height): (f64, f64)) {
    const NO_ZORDER: u32 = 0x0004;
    const NOT_ACTIVE: u32 = 0x0010;
    let at = rect(system.window_rect, shown);
    let (left, top) = (at.left, at.top);
    let (width, height) = outer(system, shown, style, (width, height));
    // SAFETY: the window is live and belongs to this thread, and the flags keep the corner where it is, and do not
    // change the order or give the window the keyboard.
    unsafe { (system.set_position)(shown, null_mut(), left, top, width, height, NO_ZORDER | NOT_ACTIVE) };
}

/// Puts the corner that you see of `shown` at this place, in points of the main screen. The pixels that you do not see
/// may be others on another screen, so when the corner is not there after the first move, this moves it once more.
fn place(system: &System, shown: Id, (x, y): (f64, f64)) {
    const KEEP_SIZE_AND_ORDER: u32 = 0x0001 | 0x0004 | 0x0010;
    let scale = main_scale(system);
    let (x, y) = ((x * scale).round() as i32, (y * scale).round() as i32);
    for _ in 0..2 {
        let (all, seen) = (rect(system.window_rect, shown), seen(system, shown));
        if (seen.left, seen.top) == (x, y) {
            return;
        }
        let (left, top) = (all.left + x - seen.left, all.top + y - seen.top);
        // SAFETY: the window is live and belongs to this thread, and this passes no pointer.
        unsafe { (system.set_position)(shown, null_mut(), left, top, 0, 0, KEEP_SIZE_AND_ORDER) };
    }
}

/// The rectangle that `read`, one of `client_rect` and `window_rect`, has for a window.
fn rect(read: unsafe extern "system" fn(Id, *mut Rect) -> i32, shown: Id) -> Rect {
    let mut rect = Rect::default();
    // SAFETY: `rect` is valid for the call; for a window that is gone nothing is written.
    unsafe { read(shown, &mut rect) };
    rect
}

/// Opens `new` as `window`. Its page is loaded once its view is there.
fn open(system: &System, window: u64, new: &Window) {
    const POPUP: u32 = 0x8000_0000;
    const CLOSABLE_AND_MINIMIZABLE: u32 = 0x000A_0000;
    const NOT_OVER_CHILDREN: u32 = 0x0200_0000;
    const ANYWHERE: i32 = i32::MIN;
    const SIZE_ONLY: u32 = 0x02 | 0x04 | 0x10;
    let style = CLOSABLE_AND_MINIMIZABLE
        | NOT_OVER_CHILDREN
        | if new.title_bar { TITLED } else { POPUP }
        | if new.resizable { RESIZABLE_AND_MAXIMIZABLE } else { 0 };
    let above = new.parent.and_then(|parent| named(parent, |open| open.shown)).unwrap_or(null_mut());
    let title = wide(&new.title);
    // SAFETY: the class is registered by `start`, and both names end in a zero. The new window belongs to this thread.
    let shown = unsafe {
        let (at, size) = ((ANYWHERE, ANYWHERE), (ANYWHERE, ANYWHERE));
        let (class, title) = (wide(CLASS), title.as_ptr());
        (system.create_window)(
            0, class.as_ptr(), title, style, at.0, at.1, size.0, size.1, above, null_mut(), null_mut(), null_mut(),
        )
    };
    if shown.is_null() {
        return fail();
    }
    let size = (new.size.0.max(1.0), new.size.1.max(1.0));
    let (width, height) = outer(system, shown, style, size);
    // SAFETY: `shown` was made above.
    unsafe { (system.set_position)(shown, null_mut(), 0, 0, width, height, SIZE_ONLY) };
    let (visible, min_size) = (new.visible, new.min_size);
    let new = Open {
        window,
        shown,
        visible,
        min_size,
        style,
        view: None,
        waiting: Vec::new(),
        later_size: None,
        later_place: None,
        new_place: false,
        full: false,
        before: None,
        keeps_order: false,
        dark: None,
    };
    OPEN.with_borrow_mut(|open| open.push(new));
    paint_bar(system, shown, None);
    if visible {
        const NORMAL: i32 = 1;
        // SAFETY: `shown` was made above.
        unsafe { (system.show_window)(shown, NORMAL) };
        focus(system, shown);
    }
    make_view(window);
}

/// Brings a window to the front. One that fills the screen or a side of it stays that way.
fn focus(system: &System, shown: Id) {
    const AS_BEFORE: i32 = 9;
    // SAFETY: a window that is gone changes nothing.
    unsafe {
        if (system.is_minimized)(shown) != 0 {
            (system.show_window)(shown, AS_BEFORE);
        }
        (system.set_foreground)(shown);
    }
}

/// Puts `shown` in front of the windows of all other programs, or ends that. Neither moves it, changes its size, shows
/// it or gives it the keyboard. Now and then Windows says yes and does nothing. Asking for the opposite first helps
/// then, and this tries that once.
fn on_top(system: &System, shown: Id, on: bool) {
    const TOP: Id = -1_isize as Id;
    const NOT_TOP: Id = -2_isize as Id;
    const EXTENDED_STYLE: i32 = -20;
    const ON_TOP: i32 = 0x0000_0008;
    /// It keeps its size and place, and does not become the active window.
    const ORDER_ONLY: u32 = 0x0001 | 0x0002 | 0x0010;
    let (wanted, other) = if on { (TOP, NOT_TOP) } else { (NOT_TOP, TOP) };
    // SAFETY: the window is live and belongs to this thread. None of these calls has a pointer, and the flags keep the
    // window where it is and as it was.
    unsafe {
        (system.set_position)(shown, wanted, 0, 0, 0, 0, ORDER_ONLY);
        if ((system.window_style)(shown, EXTENDED_STYLE) & ON_TOP != 0) != on {
            (system.set_position)(shown, other, 0, 0, 0, 0, ORDER_ONLY);
            (system.set_position)(shown, wanted, 0, 0, 0, 0, ORDER_ONLY);
        }
    }
}

/// Asks for the view of a window, unless WebView2 has not started yet; then `started` does.
fn make_view(window: u64) {
    const LONGEST: Duration = Duration::from_millis(500);
    let Some(environment) = ENVIRONMENT.with_borrow(Clone::clone) else { return };
    let Some(shown) = named(window, |open| open.shown) else { return };
    let made = handler(com::CONTROLLER_MADE, window, view_made);
    AWAKE.set(AWAKE.get().or_else(|| Some(Instant::now() + LONGEST)));
    // SAFETY: `environment` is WebView2's, and the handler has the interface that it wants.
    if unsafe { com::create_controller(environment.id(), shown, made.id()) } < 0 {
        fail();
    }
}

/// WebView2 has started, or could not.
fn started(_: u64, outcome: usize, environment: Id) {
    // SAFETY: WebView2 lends a live environment, or null with an outcome that says why.
    let environment = unsafe { Com::lent(environment) };
    if (outcome as Outcome) < 0 || environment.is_none() {
        return fail();
    }
    ENVIRONMENT.set(environment);
    for window in OPEN.with_borrow(|open| open.iter().map(|open| open.window).collect::<Vec<_>>()) {
        make_view(window);
    }
}

/// The view of `window` is there, or could not be made.
fn view_made(window: u64, outcome: usize, controller: Id) {
    // SAFETY: as in `started`, for a controller.
    let controller = unsafe { Com::lent(controller) };
    let Some(shown) = named(window, |open| open.shown) else {
        // Closed in the meantime.
        if let Some(controller) = controller {
            // SAFETY: it is a controller, and nobody else has it.
            unsafe { com::close(controller.id()) };
        }
        return;
    };
    let Some(system) = system() else { return };
    let ready = controller.filter(|_| (outcome as Outcome) >= 0).and_then(|controller| {
        // SAFETY: a controller has a view, which it hands over with a count.
        let view = unsafe { com::object(|view| com::view(controller.id(), view)) }?;
        Some(View { controller, view })
    });
    let Some(view) = ready else { return fail() };
    AWAKE.set(Some(Instant::now()));
    if !prepare(system, window, shown, &view) {
        // SAFETY: the controller is live, as `view` has a count on it. It is not in `OPEN`, so nobody else closes it.
        unsafe { com::close(view.controller.id()) };
        return fail();
    }
    let waiting = named(window, |open| {
        open.view = Some(view);
        std::mem::take(&mut open.waiting)
    });
    for act in waiting.unwrap_or_default() {
        perform(system, window, act);
    }
}

/// Has a new view ask this program for its pages and where it may go, and loads the first page. `false` if WebView2
/// refused any of it: a view that does not ask must not be shown.
fn prepare(system: &System, window: u64, shown: Id, view: &View) -> bool {
    const EVERY_KIND: i32 = 0;
    const PAGES: i32 = 1;
    const BY_PROGRAM: i32 = 0;
    let Some(url) = SHARED.with_borrow(|shared| Some(wide(&shared.as_ref()?.url))) else { return false };
    let own = wide(&format!("{}/*", origin()));
    let (controller, page) = (view.controller.id(), view.view.id());
    let mut token = 0;
    let fine = |outcome: Outcome| outcome >= 0;
    // SAFETY: both are live and what their names say, and each handler has the interface that its event wants. WebView2
    // takes a count on a handler that it keeps, and copies the text.
    unsafe {
        if let Some(settings) = com::object(|settings| com::settings(page, settings)) {
            com::enable_status_bar(settings.id(), 0);
            com::enable_dev_tools(settings.id(), 0);
        }
        let going = handler(com::NAVIGATION_STARTING, window, navigation_starting);
        let new_window = handler(com::NEW_WINDOW_REQUESTED, window, new_window_requested);
        let failed = handler(com::PROCESS_FAILED, window, process_failed);
        let asked = handler(com::RESOURCE_REQUESTED, window, resource_requested);
        let ready = fine(com::on_navigation_starting(page, going.id(), &mut token))
            && fine(com::on_frame_navigation_starting(page, going.id(), &mut token))
            && fine(com::on_new_window_requested(page, new_window.id(), &mut token))
            && fine(com::on_process_failed(page, failed.id(), &mut token))
            && fine(com::on_resource_requested(page, asked.id(), &mut token))
            && fine(com::ask_for_resources(page, own.as_ptr(), EVERY_KIND))
            // Without this a site gets the request for its page even when `navigation_starting` cancels it.
            && fine(com::ask_for_resources(page, wide("*").as_ptr(), PAGES))
            && fine(com::set_bounds(controller, rect(system.client_rect, shown)))
            && fine(com::navigate(page, url.as_ptr()));
        if ready && (system.foreground)() == shown {
            com::move_focus(controller, BY_PROGRAM);
        }
        ready
    }
}

/// The page in `window` wants something from the program.
fn resource_requested(window: u64, _: usize, event: Id) {
    let Some(system) = system() else { return };
    let Some(environment) = ENVIRONMENT.with_borrow(Clone::clone) else { return };
    // SAFETY: WebView2 lends a live event for the length of this call. Its request, URL, method and body are read
    // before it ends; the body is null when there is none. The stream copies the answer, whose length is the slice's.
    unsafe {
        let Some(request) = com::object(|request| com::request(event, request)) else { return };
        let url = com::text(|url| com::request_url(request.id(), url));
        let method = com::text(|method| com::request_method(request.id(), method));
        let body = com::object(|body| com::request_body(request.id(), body));
        let body = body.map(|body| contents(&body)).unwrap_or_default();
        let request = Request { method: &method, url: &url, body: &body };
        let own = url.starts_with(&format!("{}/", origin()));
        let answer = if own { program(|program| program.serve(window, &request)) } else { None };
        // A page of another site, or the program is gone, or a request arrived while another is being answered, or the
        // answer is longer than a stream can be.
        let answer = answer.filter(|answer| u32::try_from(answer.body.len()).is_ok());
        let none = || Response { status: 503, content_type: "text/plain".to_owned(), body: Vec::new() };
        let answer = answer.unwrap_or_else(none);
        let fields = wide(&format!("Content-Type: {}\r\nCache-Control: no-store", answer.content_type));
        let stream = Com::owned((system.memory_stream)(answer.body.as_ptr(), answer.body.len() as u32));
        let (body, status) = (stream.as_ref().map_or(null_mut(), Com::id), i32::from(answer.status));
        // Without a word here, the page never runs a module that it gets, and says nothing.
        let reason = wide(if answer.status < 400 { "OK" } else { "Refused" });
        let response = com::object(|response| {
            com::create_response(environment.id(), body, status, reason.as_ptr(), fields.as_ptr(), response)
        });
        if let Some(response) = response {
            com::set_response(event, response.id());
        }
    }
    wake();
}

/// All that is left in a stream.
///
/// # Safety
/// `stream` has the interface `ISequentialStream`.
unsafe fn contents(stream: &Com) -> Vec<u8> {
    let (mut all, mut part) = (Vec::new(), [0; 4096]);
    loop {
        let mut got = 0;
        // SAFETY: by the contract, and `part` has room for as much as is asked.
        let outcome = unsafe { com::read(stream.id(), part.as_mut_ptr(), part.len() as u32, &mut got) };
        all.extend_from_slice(&part[..part.len().min(got as usize)]);
        if outcome < 0 || got == 0 {
            return all;
        }
    }
}

/// The page, or a frame in it, wants to go to a URL.
fn navigation_starting(_: u64, _: usize, event: Id) {
    // SAFETY: WebView2 lends a live event for the length of this call. A URL that cannot be read is empty, which no
    // program follows.
    unsafe {
        let url = com::text(|url| com::navigation_url(event, url));
        let mut by_user = 0;
        com::navigation_by_user(event, &mut by_user);
        if follow(&url, by_user != 0) != Follow::Here {
            com::cancel_navigation(event, 1);
        }
    }
}

/// The page wants a new window (`target="_blank"`), which this renderer does not open.
fn new_window_requested(_: u64, _: usize, event: Id) {
    // SAFETY: as in `navigation_starting`.
    unsafe {
        com::set_new_window_handled(event, 1);
        let url = com::text(|url| com::new_window_url(event, url));
        let mut by_user = 0;
        com::new_window_by_user(event, &mut by_user);
        follow(&url, by_user != 0);
    }
}

/// Asks the program where this URL opens, and gives it to the system if that is outside.
fn follow(url: &str, by_user: bool) -> Follow {
    let follow = FOLLOW.get()(url, by_user);
    if follow == Follow::Outside {
        let url = wide(url);
        // This can take seconds, and the windows would not answer until then. Without a thread nothing opens.
        _ = std::thread::Builder::new().spawn(move || outside(&url));
    }
    follow
}

/// Opens this URL, which ends in a zero, in the program that the user has for it.
fn outside(url: &[u16]) {
    const ONE_THREAD: u32 = 2;
    const NORMAL: i32 = 1;
    let Some(system) = system() else { return };
    // SAFETY: both texts end in a zero, and the rest may be null. COM, which opening a URL may need, starts on this
    // thread and ends on it.
    unsafe {
        let com = (system.start_com)(null_mut(), ONE_THREAD);
        (system.execute)(null_mut(), wide("open").as_ptr(), url.as_ptr(), null(), null(), NORMAL);
        if com >= 0 {
            (system.end_com)();
        }
    }
}

/// A process of WebView2 died. When it was the page's own, the page is loaded again; when it was the one behind all of
/// them, the view is gone, and its window closes.
fn process_failed(window: u64, _: usize, event: Id) {
    const BROWSER: i32 = 0;
    const PAGE: i32 = 1;
    let mut kind = -1;
    // SAFETY: as in `navigation_starting`.
    unsafe { com::failed_kind(event, &mut kind) };
    let Some((shown, view)) = named(window, |open| (open.shown, open.view.clone())) else { return };
    match (kind, view, system()) {
        // SAFETY: the view is live, as this has a count on it.
        (PAGE, Some(view), _) => _ = unsafe { com::reload(view.view.id()) },
        // SAFETY: a message with no pointers in it.
        (BROWSER, _, Some(system)) => _ = unsafe { (system.post_message)(shown, GONE, 0, 0) },
        _ => {}
    }
}

/// What the browser's own protocol wants to know to run this code. `ExecuteScript` is shorter, but for WebView2 it is
/// the user at work: for some seconds after it a page may open other programs, and nobody has clicked.
fn evaluate(code: &str) -> String {
    let mut json = String::from(r#"{"userGesture":false,"expression":""#);
    for letter in code.chars() {
        match letter {
            '"' | '\\' => json.extend(['\\', letter]),
            '\0'..='\u{1f}' => json.push_str(&format!("\\u{:04x}", u32::from(letter))),
            _ => json.push(letter),
        }
    }
    json + r#""}"#
}

/// What the browser's own protocol wants to know to show a page dark or light, or as the system is with `None`.
fn colour_scheme(dark: Option<bool>) -> String {
    let scheme = match dark {
        Some(true) => "dark",
        Some(false) => "light",
        None => "",
    };
    format!(r#"{{"features":[{{"name":"prefers-color-scheme","value":"{scheme}"}}]}}"#)
}

fn perform(system: &System, window: u64, act: Act) {
    if let Act::Open(new) = &act {
        return open(system, window, new);
    }
    if let Act::Hold(new) = &act {
        // The app learns that it cannot have the keys.
        program(|program| program.refused(new.number, hotkey::Refusal::Failed));
        return;
    }
    // Closed in the meantime.
    let open = named(window, |open| (open.shown, open.visible, open.view.clone()));
    let Some((shown, visible, view)) = open else { return };
    match act {
        Act::Script(code) => match view {
            Some(view) => {
                let (name, values) = (wide("Runtime.evaluate"), wide(&evaluate(&code)));
                // SAFETY: the view is live, as this has a count on it. It copies both texts, and null means that nobody
                // asks for the result.
                unsafe { com::call_protocol(view.view.id(), name.as_ptr(), values.as_ptr(), null_mut()) };
            }
            None => _ = named(window, |open| open.waiting.push(Act::Script(code))),
        },
        Act::Focus if visible => focus(system, shown),
        // SAFETY: this window is live and belongs to this thread. Windows copies the text before this returns.
        Act::Title(text) => unsafe { _ = (system.set_title)(shown, wide(&text).as_ptr()) },
        Act::Zoom(zoom) => match view {
            // SAFETY: the controller is live, as `view` has a count on it, and this passes no pointer.
            Some(view) => unsafe { _ = com::set_zoom(view.controller.id(), zoom) },
            // The view is not there yet, so this waits for it, as `Script` does.
            None => _ = named(window, |open| open.waiting.push(Act::Zoom(zoom))),
        },
        Act::Dark(dark) => {
            _ = named(window, |open| open.dark = dark);
            paint_bar(system, shown, dark);
            match view {
                Some(view) => {
                    // Only this view hears of it, on every page. The setting of WebView2 itself is for all windows, and
                    // it is kept on disk.
                    let (name, values) = (wide("Emulation.setEmulatedMedia"), wide(&colour_scheme(dark)));
                    // SAFETY: as for `Script`.
                    unsafe { com::call_protocol(view.view.id(), name.as_ptr(), values.as_ptr(), null_mut()) };
                }
                None => _ = named(window, |open| open.waiting.push(Act::Dark(dark))),
            }
        }
        Act::Size(width, height) => {
            _ = named(window, |open| open.later_size = Some((width, height)));
            catch_up(system, shown);
        }
        Act::Position(x, y) => {
            let (x, y) = (x.clamp(-THE_MOST, THE_MOST), y.clamp(-THE_MOST, THE_MOST));
            _ = named(window, |open| (open.later_place, open.new_place) = (Some((x, y)), true));
            catch_up(system, shown);
        }
        Act::FullScreen(full) if visible => {
            _ = named(window, |open| open.full = full);
            catch_up(system, shown);
        }
        Act::Minimized(yes) if visible => {
            const MINIMIZE: i32 = 6;
            const RESTORE: i32 = 9;
            // SAFETY: this window is live and belongs to this thread. It is restored only when it really is
            // minimized, so a maximized window that is not minimized keeps its size.
            unsafe {
                if yes {
                    (system.show_window)(shown, MINIMIZE);
                } else if (system.is_minimized)(shown) != 0 {
                    (system.show_window)(shown, RESTORE);
                }
            }
        }
        Act::OnTop(on) => on_top(system, shown, on),
        // SAFETY: a message with no pointers in it.
        Act::AskToClose => _ = unsafe { (system.post_message)(shown, CLOSE, 0, 0) },
        // SAFETY: the window belongs to this thread. `procedure` hears of it before this returns.
        Act::Close => _ = unsafe { (system.destroy_window)(shown) },
        // Not on Windows yet.
        _ => {}
    }
}

/// Takes a window out of `OPEN`, so that no call about it reaches the program again, and closes its view.
fn forget(shown: Id) -> Option<u64> {
    let open = OPEN.with_borrow_mut(|open| {
        let at = open.iter().position(|open| open.shown == shown)?;
        Some(open.remove(at))
    })?;
    if let Some(View { controller, .. }) = &open.view {
        // SAFETY: the controller is live, as this has a count on it. No call from WebView2 is under way: a window is
        // only destroyed from the event loop or by `settle`.
        unsafe { com::close(controller.id()) };
    }
    Some(open.window)
}

const CLASS: &str = "OpenRattleWebView";

/// What Windows calls for each message to one of the windows, on the thread that made it.
unsafe extern "system" fn procedure(shown: Id, message: u32, first: usize, second: isize) -> isize {
    const MINIMIZED: usize = 1;
    const FOR_PROGRAM: i32 = 0;
    const PLACE_AND_SIZE: u32 = 0x04 | 0x10;
    let Some(system) = system() else { return 0 };
    let view = which(shown, |open| open.view.clone()).flatten();
    match message {
        SETTLE if shown == HIDDEN.load(Ordering::Acquire) => settle(system),
        SIZE if first != MINIMIZED => {
            let page = rect(system.client_rect, shown);
            if let Some(view) = view {
                // SAFETY: the controller is live, as this has a count on it.
                unsafe { com::set_bounds(view.controller.id(), page) };
            }
            let scale = scale(system, shown);
            tell(shown, Happened::Resized(f64::from(page.right) / scale, f64::from(page.bottom) / scale));
            catch_up_later(system, shown);
        }
        SHOWN => {
            // Its parent may be back.
            if first != 0 {
                catch_up_later(system, shown);
            }
            // SAFETY: the message as it came. This is what hides and shows a window with its parent.
            return unsafe { (system.default_procedure)(shown, message, first, second) };
        }
        LATER | SCREENS_CHANGED => catch_up(system, shown),
        SETTING_CHANGED => {
            // The user may have made programs dark or light.
            if let Some(dark) = which(shown, |open| open.dark) {
                paint_bar(system, shown, dark);
            }
            // SAFETY: the message as it came.
            return unsafe { (system.default_procedure)(shown, message, first, second) };
        }
        MOVE => {
            if let Some(view) = view {
                // SAFETY: as above.
                unsafe { com::parent_moved(view.controller.id()) };
            }
            // SAFETY: a call with no pointers. A minimized window is said to be far off the screen.
            if unsafe { (system.is_minimized)(shown) } == 0 {
                let (at, scale) = (seen(system, shown), main_scale(system));
                tell(shown, Happened::Moved(f64::from(at.left) / scale, f64::from(at.top) / scale));
            }
            catch_up_later(system, shown);
        }
        ACTIVATE => {
            tell(shown, if first & 0xFFFF == 0 { Happened::Blurred } else { Happened::Focused });
            // SAFETY: the message as it came. This is what gives the window the keyboard.
            return unsafe { (system.default_procedure)(shown, message, first, second) };
        }
        SET_FOCUS => {
            if let Some(view) = view {
                // SAFETY: as above.
                unsafe { com::move_focus(view.controller.id(), FOR_PROGRAM) };
            }
        }
        // The program decides, and closes the window itself.
        CLOSE => tell(shown, Happened::CloseAsked),
        // SAFETY: the window belongs to this thread.
        GONE => _ = unsafe { (system.destroy_window)(shown) },
        DESTROY => {
            if let Some(window) = forget(shown) {
                program(|program| program.happened(window, Happened::Closed));
                wake();
            }
        }
        PLACE_CHANGES => {
            const KEEP_ORDER: u32 = 0x0004;
            if which(shown, |open| open.keeps_order) == Some(true) {
                // SAFETY: with this message, `second` points at a change that is ours to change until this returns.
                unsafe { (*(second as *mut Change)).flags |= KEEP_ORDER };
            }
            // SAFETY: the message as it came, but for the order.
            return unsafe { (system.default_procedure)(shown, message, first, second) };
        }
        GET_LIMITS => {
            // One that fills the screen is as large as that, whatever its smallest size.
            let limits = which(shown, |open| open.before.is_none().then_some((open.style, open.min_size)));
            if let Some((style, min_size)) = limits.flatten() {
                let (width, height) = outer(system, shown, style, min_size);
                // SAFETY: with this message, `second` points at limits that are ours to change until this returns.
                unsafe { (*(second as *mut Limits)).smallest = [width, height] };
            }
        }
        SCALE_CHANGED => {
            // SAFETY: with this message, `second` points at the place and size that the window should have now.
            let Rect { left, top, right, bottom } = unsafe { *(second as *const Rect) };
            // SAFETY: a call with no pointers.
            unsafe {
                (system.set_position)(shown, null_mut(), left, top, right - left, bottom - top, PLACE_AND_SIZE);
            }
        }
        // SAFETY: the message as it came.
        _ => return unsafe { (system.default_procedure)(shown, message, first, second) },
    }
    0
}

/// `CreateWebViewEnvironmentWithOptionsInternal`, what `WebView2Loader.dll` calls to start the runtime: whether to look
/// for one that runs, the kind of runtime, the folder for its files, the options and the handler for the environment.
type Start = unsafe extern "system" fn(bool, i32, *const u16, Id, Id) -> Outcome;

/// Opens the runtime that is installed for all users or for this one.
fn runtime(system: &System) -> Option<Start> {
    const KEY: &str = r"SOFTWARE\Microsoft\EdgeUpdate\ClientState\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    const EVERY_USER: isize = 0x8000_0002_u32 as i32 as isize;
    const THIS_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const TEXT_OF_32_BITS: u32 = 0x02 | 0x0002_0000;
    let folder = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86" => "x86",
        _ => "x64",
    };
    [EVERY_USER, THIS_USER].into_iter().find_map(|root| {
        let mut path = vec![0_u16; 1024];
        let mut size = (size_of::<u16>() * path.len()) as u32;
        let (key, value) = (wide(KEY), wide("EBWebView"));
        // SAFETY: both names end in a zero, and `size` is what `path` has room for, in bytes.
        let failed = unsafe {
            let (key, value) = (key.as_ptr(), value.as_ptr());
            (system.registry_value)(root, key, value, TEXT_OF_32_BITS, null_mut(), path.as_mut_ptr(), &mut size)
        };
        if failed != 0 {
            return None;
        }
        path.truncate(path.iter().position(|&unit| unit == 0)?);
        path.extend(wide(&format!(r"\EBWebView\{folder}\EmbeddedBrowserWebView.dll")));
        let found = function(library(&path, false), c"CreateWebViewEnvironmentWithOptionsInternal")?;
        // SAFETY: the function has this name and this type in every runtime that has it.
        Some(unsafe { transmute::<Id, Start>(found) })
    })
}

/// Where WebView2 keeps the files of this program's pages: under the user's own local folder, by the program's name.
fn files() -> Vec<u16> {
    let local = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    let program = std::env::current_exe().ok();
    let name = program.as_ref().and_then(|path| path.file_stem()).unwrap_or("Open Rattle".as_ref());
    local.join(name).join("WebView2").as_os_str().encode_wide().chain([0]).collect()
}

/// Opens the windows that `program` asks for, each showing `app.url`, and hands it every request they make, on this
/// thread. Returns once the last window is closed or `quit` is called. While it runs, a call on any thread answers
/// `AlreadyRunning`.
pub fn run(app: &App<'_>, program: Box<dyn Program>) -> Result<(), Error> {
    let system = system().ok_or(Error::NoFramework)?;
    let start = runtime(system).filter(|_| keep_classes(system)).ok_or(Error::NoFramework)?;
    if TAKEN.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        return Err(Error::AlreadyRunning);
    }
    const ONE_THREAD: u32 = 2;
    const EACH_SCREEN_ITS_OWN: isize = -4;
    // SAFETY: a call with no pointers. `Running` ends COM again, once, if this went well.
    if unsafe { (system.start_com)(null_mut(), ONE_THREAD) } < 0 {
        TAKEN.store(false, Ordering::Release);
        return Err(Error::NotMainThread);
    }
    // SAFETY: a call with no pointers.
    let scaling = unsafe { (system.set_thread_scaling)(EACH_SCREEN_ITS_OWN) };
    RUNNING.set(true);
    let _running = Running { system, scaling };
    event_loop(system, start, app, program)
}

/// The program that runs. Dropping it closes what is open and puts the thread and the process back as they were, also
/// when the program panics before the first message. Later, Windows or WebView2 has called it, and Rust ends the whole
/// process when a panic gets that far.
struct Running {
    system: &'static System,
    scaling: isize,
}

impl Drop for Running {
    fn drop(&mut self) {
        // Dropped last, when all is in order: this is the caller's code, which may panic too.
        let _program = PROGRAM.take();
        let system = self.system;
        // All are forgotten first, so that the program does not hear of it: with a window, Windows closes its children.
        let open = OPEN.with_borrow(|open| open.iter().map(|open| open.shown).collect::<Vec<_>>());
        for shown in &open {
            forget(*shown);
        }
        // SAFETY: the windows belong to this thread. One that is gone already, or null, changes nothing.
        unsafe {
            for shown in open {
                (system.destroy_window)(shown);
            }
            (system.destroy_window)(HIDDEN.swap(null_mut(), Ordering::AcqRel));
        }
        // For the first view, a thread of WebView2 in this process makes another process that sleeps, and wakes it a
        // little later. If this process ended in between, that one would sleep for good. Nothing says when it is awake:
        // once its window is gone, a view is answered for at once. So this waits, with the windows gone already.
        if let Some(awake) = AWAKE.take() {
            std::thread::sleep(awake.saturating_duration_since(Instant::now()));
        }
        ENVIRONMENT.set(None);
        SHARED.set(None);
        SETTLING.set(false);
        // SAFETY: `scaling` is what the thread had. `run` started COM, and the last object went with `ENVIRONMENT`.
        unsafe {
            (system.set_thread_scaling)(self.scaling);
            (system.end_com)();
        }
        RUNNING.set(false);
        TAKEN.store(false, Ordering::Release);
    }
}

fn event_loop(system: &System, start: Start, app: &App<'_>, program: Box<dyn Program>) -> Result<(), Error> {
    const ARROW: *const u16 = 32512 as *const u16;
    const WINDOW_COLOUR: Id = 6 as Id;
    const FOR_MESSAGES: Id = -3_isize as Id;
    const INSTALLED: i32 = 0;
    ENDED.set(false);
    FAILED.set(false);
    FOLLOW.set(app.follow);
    SHARED.set(Some(Shared { scheme: app.scheme.to_owned(), url: app.url.to_owned() }));
    PROGRAM.set(Some(program));
    let name = wide(CLASS);
    let ready = handler(com::ENVIRONMENT_MADE, 0, started);
    // SAFETY: the class is complete and its name ends in a zero; when it is there from an earlier run, nothing changes.
    // `start` has the arguments of its type. Each message is written by the call that waits for it.
    unsafe {
        (system.register_class)(&Class {
            size: size_of::<Class>() as u32,
            style: 0,
            procedure,
            class_extra: 0,
            window_extra: 0,
            instance: null_mut(),
            icon: null_mut(),
            cursor: (system.load_cursor)(null_mut(), ARROW),
            background: WINDOW_COLOUR,
            menu: null(),
            name: name.as_ptr(),
            small_icon: null_mut(),
        });
        let hidden = (system.create_window)(
            0, name.as_ptr(), null(), 0, 0, 0, 0, 0, FOR_MESSAGES, null_mut(), null_mut(), null_mut(),
        );
        HIDDEN.store(hidden, Ordering::Release);
        if hidden.is_null() || start(true, INSTALLED, files().as_ptr(), com::options(), ready.id()) < 0 {
            fail();
        } else {
            settle(system);
        }
        let mut message = Message::EMPTY;
        while !ENDED.get() && (system.get_message)(&mut message, null_mut(), 0, 0) > 0 {
            (system.translate_message)(&message);
            (system.dispatch_message)(&message);
        }
    }
    if FAILED.get() { Err(Error::NoFramework) } else { Ok(()) }
}

/// Has the program asked soon what it wants (`Program::next`), on its own thread and from its event loop. This is the
/// one function here for any thread. When no program runs by then, nothing happens.
pub fn wake() {
    let hidden = HIDDEN.load(Ordering::Acquire);
    if let Some(system) = system().filter(|_| !hidden.is_null()) {
        // SAFETY: a message with no pointers in it. To a window that is gone, it is lost.
        unsafe { (system.post_message)(hidden, SETTLE, 0, 0) };
    }
}

/// Ends the event loop, so that `run` closes every window and returns. Safe to call while a request is being
/// answered. Does nothing when no window is open on this thread.
pub fn quit() {
    if RUNNING.get() {
        ENDED.set(true);
        wake(); // the loop looks at `ENDED` after its next message
    }
}
