//! Drives two real windows for the tests of the window commands on Windows, and says how they are.
//!
//! Measures with calls of its own, not with those of `webview`, so that a wrong measurement there is seen. Needs
//! WebView2; with `visible` it also needs a desktop to show the windows on.

use super::webview::turn;
pub(super) use crate::webview::{Act, Happened};
use crate::webview::{App, Follow, Program, Request, Response, Window, hotkey, run, wake};
use std::any::Any;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

type Id = *mut std::ffi::c_void;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

/// `MONITORINFO`
#[repr(C)]
struct Screen {
    size: u32,
    all: Rect,
    work: Rect,
    flags: u32,
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn FindWindowExW(parent: Id, after: Id, class: *const u16, title: *const u16) -> Id;
    fn GetWindowThreadProcessId(window: Id, process: *mut u32) -> u32;
    fn GetWindowTextW(window: Id, text: *mut u16, room: i32) -> i32;
    fn GetClientRect(window: Id, rect: *mut Rect) -> i32;
    fn GetWindowRect(window: Id, rect: *mut Rect) -> i32;
    fn GetDpiForWindow(window: Id) -> u32;
    fn GetWindowLongW(window: Id, which: i32) -> i32;
    fn GetActiveWindow() -> Id;
    fn IsZoomed(window: Id) -> i32;
    fn IsIconic(window: Id) -> i32;
    fn IsWindowVisible(window: Id) -> i32;
    fn ShowWindowAsync(window: Id, how: i32) -> i32;
    fn SetWindowPos(window: Id, after: Id, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
    fn MonitorFromWindow(window: Id, otherwise: u32) -> Id;
    fn MonitorFromPoint(point: Point, otherwise: u32) -> Id;
    fn GetMonitorInfoW(screen: Id, about: *mut Screen) -> i32;
    fn EnumDisplayMonitors(canvas: Id, part: *const Rect, each: EachScreen, passed_on: isize) -> i32;
    fn GetDC(window: Id) -> Id;
    fn ReleaseDC(window: Id, canvas: Id) -> i32;
    fn PrintWindow(window: Id, canvas: Id, flags: u32) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateCompatibleDC(like: Id) -> Id;
    fn CreateCompatibleBitmap(like: Id, width: i32, height: i32) -> Id;
    fn SelectObject(canvas: Id, object: Id) -> Id;
    fn GetPixel(canvas: Id, x: i32, y: i32) -> u32;
    fn DeleteObject(object: Id) -> i32;
    fn DeleteDC(canvas: Id) -> i32;
}

#[link(name = "dwmapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn DwmGetWindowAttribute(window: Id, which: u32, value: *mut Rect, size: u32) -> i32;
}

#[link(name = "shcore", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetDpiForMonitor(screen: Id, kind: i32, across: *mut u32, down: *mut u32) -> i32;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegGetValueW(
        root: isize, key: *const u16, value: *const u16, flags: u32, kind: Id, data: *mut u32, size: *mut u32,
    ) -> i32;
}

/// `MONITORENUMPROC`: a screen, a canvas, where the screen is, and what the caller passed on.
type EachScreen = unsafe extern "system" fn(Id, Id, *const Rect, isize) -> i32;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// How a window and its page are now. While it is minimized, `page`, `corner` and `inner` mean nothing.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Seen {
    pub(super) title: String,
    /// The size of the page's area, in points.
    pub(super) page: (f64, f64),
    /// The top left corner that one sees, in points of the main screen.
    pub(super) corner: (f64, f64),
    pub(super) maximized: bool,
    pub(super) minimized: bool,
    pub(super) on_top: bool,
    pub(super) shown: bool,
    /// It has the keyboard, or gets it as soon as the program is the one in use. A test program often is not.
    pub(super) in_front: bool,
    /// None of the program's other windows lies over it.
    pub(super) uppermost: bool,
    /// It has a title bar.
    pub(super) framed: bool,
    /// Its page is exactly as large as the screen that it is on, and in the same place.
    pub(super) fills_screen: bool,
    /// `innerWidth` and `innerHeight` of the page.
    pub(super) inner: (f64, f64),
    /// What `matchMedia` says about `prefers-color-scheme`.
    pub(super) dark_page: bool,
    /// The title bar is drawn dark. Only for a window with one that is `shown`.
    pub(super) dark_bar: bool,
    /// How many change events the page got from `matchMedia` since it was loaded.
    pub(super) changes: u32,
}

/// What a user does, or another program.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum How {
    Maximize,
    Minimize,
    Restore,
    Reload,
    NextPage,
    /// Moves the window and nothing else: its corner goes to this place, in points of the main screen.
    MoveTo(f64, f64),
}

type Look = Box<dyn FnOnce(&Seen)>;
type Heard = Box<dyn FnOnce(&[Happened])>;

pub(super) enum Step {
    Act(u64, Act),
    User(u64, How),
    Look(u64, Look),
    Heard(u64, Heard),
}

pub(super) fn act(window: u64, act: Act) -> Step {
    Step::Act(window, act)
}

pub(super) fn user(window: u64, how: How) -> Step {
    Step::User(window, how)
}

pub(super) fn look(window: u64, check: impl FnOnce(&Seen) + 'static) -> Step {
    Step::Look(window, Box::new(check))
}

pub(super) fn heard(window: u64, check: impl FnOnce(&[Happened]) + 'static) -> Step {
    Step::Heard(window, Box::new(check))
}

/// Both numbers differ by at most 2, which rounding at a scale of the screen can do.
pub(super) fn near(one: (f64, f64), other: (f64, f64)) -> bool {
    (one.0 - other.0).abs() <= 2.0 && (one.1 - other.1).abs() <= 2.0
}

/// Whether the system shows programs dark.
pub(super) fn system_dark() -> bool {
    const THIS_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const NUMBER: u32 = 0x10;
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let (value, mut light, mut size) = (wide("AppsUseLightTheme"), 1, 4);
    // SAFETY: both names end in a zero, and `light` has room for the 4 bytes that `size` says. If the value is not
    // there, `light` stays 1, as the system does.
    unsafe { RegGetValueW(THIS_USER, key.as_ptr(), value.as_ptr(), NUMBER, null_mut(), &mut light, &mut size) };
    light == 0
}

/// Opens both windows, waits for their pages, does the steps in order and closes them. A step that fails ends the test
/// once both are closed.
pub(super) fn run_windows(visible: bool, steps: Vec<Step>) {
    drive(visible, Vec::new(), steps);
}

/// As `run_windows` with visible windows, but `acts` are asked for before either page is there.
pub(super) fn early(acts: Vec<(u64, Act)>, steps: Vec<Step>) {
    drive(true, acts, steps);
}

/// As `run_windows` with visible windows, but window 2 is a child of window 1.
pub(super) fn run_child(steps: Vec<Step>) {
    drive_as(Opening::Child, true, Vec::new(), steps);
}

/// As `run_windows` with visible windows, but the smallest size of window 1 is larger than the main screen.
pub(super) fn run_large(steps: Vec<Step>) {
    drive_as(Opening::Large, true, Vec::new(), steps);
}

/// The top left corner of a screen that is not the main one, in points of the main screen, if there is one.
pub(super) fn other_screen() -> Option<(f64, f64)> {
    let other = screens().into_iter().find(|screen| (screen.left, screen.top) != (0, 0))?;
    Some((f64::from(other.left) / main_scale(), f64::from(other.top) / main_scale()))
}

/// Where the screens are, in pixels. The main one begins at (0, 0).
fn screens() -> Vec<Rect> {
    unsafe extern "system" fn each(_: Id, _: Id, screen: *const Rect, found: isize) -> i32 {
        // SAFETY: Windows passes a rectangle that is valid for this call, and `found` as it is below.
        unsafe { (*(found as *mut Vec<Rect>)).push(*screen) };
        1
    }
    let mut found: Vec<Rect> = Vec::new();
    // SAFETY: `found` is valid until this returns, and nothing else uses it meanwhile.
    unsafe { EnumDisplayMonitors(null_mut(), null_mut(), each, &raw mut found as isize) };
    found
}

/// How the two windows are opened.
#[derive(Clone, Copy, PartialEq)]
enum Opening {
    Apart,
    Child,
    Large,
}

const TITLES: [&str; 2] = ["one", "two"];
const SIZE: (f64, f64) = (400.0, 300.0);
/// Where each is when the steps begin. They don't cover each other.
const PLACES: [(f64, f64); 2] = [(300.0, 200.0), (800.0, 200.0)];
/// Nothing happened for this long: the window is quiet.
const QUIET: Duration = Duration::from_millis(250);
const TOO_LONG: Duration = Duration::from_secs(20);

const PAGE: &str = "<!doctype html><style>:root{color-scheme:light dark}</style><body>test<script>
const dark = matchMedia('(prefers-color-scheme: dark)'); let changes = 0;
function say(what) { fetch(`/said?${what},${innerWidth},${innerHeight},${dark.matches},${changes}`) }
dark.onchange = () => { changes += 1; say(0) }; onresize = () => say(0); say(0);
</script>";

/// What a page said last: the number of the question, its size, dark or not, and the changes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Said {
    question: u32,
    inner: (f64, f64),
    dark: bool,
    changes: u32,
}

#[derive(Default)]
struct Page {
    shown: Option<Id>,
    said: Option<Said>,
    happened: Vec<Happened>,
}

#[derive(Default)]
struct Notes {
    pages: [Page; 2],
    failed: Option<Box<dyn Any + Send>>,
}

struct Driver {
    notes: Rc<RefCell<Notes>>,
    to_do: VecDeque<(u64, Act)>,
    steps: VecDeque<Step>,
    /// Both windows are where they start.
    placed: bool,
    /// Both pages are there.
    ready: bool,
    /// When something last happened, and when the step that is under way began.
    last: Instant,
    began: Instant,
    question: u32,
    before: Option<Said>,
    ended: bool,
    /// Dropped with the program, which ends the user's thread.
    user: Sender<(usize, How)>,
}

/// Wakes the program again and again, and does what a user does: from outside, as the program is not to be in the
/// middle of a call then.
fn outside(asked: Receiver<(usize, How)>) {
    // Has the thread of the window do it, changes no size and no order, and does not activate.
    const ONLY_MOVE: u32 = 0x4000 | 0x01 | 0x04 | 0x10;

    loop {
        match asked.recv_timeout(Duration::from_millis(10)) {
            Ok((shown, how)) => {
                let shown = shown as Id;
                // SAFETY: calls with no pointers but the window, for any thread. One that is gone changes nothing.
                unsafe {
                    match how {
                        How::Maximize => _ = ShowWindowAsync(shown, 3),
                        How::Minimize => _ = ShowWindowAsync(shown, 6),
                        How::Restore => _ = ShowWindowAsync(shown, 9),
                        How::MoveTo(x, y) => {
                            let (x, y) = ((x * main_scale()).round() as i32, (y * main_scale()).round() as i32);
                            SetWindowPos(shown, null_mut(), x, y, 0, 0, ONLY_MOVE);
                        }
                        How::Reload | How::NextPage => unreachable!("the page does these"),
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => wake(),
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn drive(visible: bool, acts: Vec<(u64, Act)>, steps: Vec<Step>) {
    drive_as(Opening::Apart, visible, acts, steps);
}

fn drive_as(opening: Opening, visible: bool, acts: Vec<(u64, Act)>, steps: Vec<Step>) {
    let _turn = turn();
    let notes = Rc::new(RefCell::new(Notes::default()));
    let window = |title: &str, min_size, parent| {
        let title = title.to_owned();
        Act::Open(Window { title, size: SIZE, min_size, resizable: true, title_bar: true, visible, parent })
    };
    let smallest = if opening == Opening::Large { main_screen() } else { (50.0, 50.0) };
    let parent = (opening == Opening::Child).then_some(1);
    let open = [(1, window(TITLES[0], smallest, None)), (2, window(TITLES[1], (50.0, 50.0), parent))];
    let (user, asked) = channel();
    let driver = Driver {
        notes: notes.clone(),
        to_do: open.into_iter().chain(acts).collect(),
        steps: steps.into(),
        placed: false,
        ready: false,
        last: Instant::now(),
        began: Instant::now(),
        question: 0,
        before: None,
        ended: false,
        user,
    };
    let outside = thread::spawn(move || outside(asked));
    let follow = |_: &str, _| Follow::Here;
    let app = App { title: "test", visible, scheme: "app", url: "app://localhost/", follow };
    let answer = run(&app, Box::new(driver));
    outside.join().expect("that thread does not panic");
    if let Some(failed) = notes.borrow_mut().failed.take() {
        resume_unwind(failed);
    }
    assert_eq!(answer, Ok(()));
}

impl Driver {
    fn page<T>(&self, window: u64, get: impl FnOnce(&mut Page) -> T) -> T {
        get(&mut self.notes.borrow_mut().pages[window as usize - 1])
    }

    fn shown(&self, window: u64) -> Id {
        self.page(window, |page| page.shown).expect("the window was found when the steps began")
    }

    /// Puts both windows where they start.
    fn place(&mut self) {
        const KEEP_SIZE_AND_ORDER: u32 = 0x01 | 0x04 | 0x10;
        for (window, (x, y)) in (1..).zip(PLACES) {
            let shown = find(Some(TITLES[window as usize - 1]));
            let (outer, seen, scale) = (window_rect(shown), seen_rect(shown), main_scale());
            let (x, y) = ((x * scale) as i32 + outer.left - seen.left, (y * scale) as i32 + outer.top - seen.top);
            // SAFETY: the window is one of this thread's.
            unsafe { SetWindowPos(shown, null_mut(), x, y, 0, 0, KEEP_SIZE_AND_ORDER) };
            // SAFETY: a call with no pointer but the window. It is on the main screen now, so this is a second source.
            assert_eq!(f64::from(unsafe { GetDpiForWindow(shown) }) / 96.0, scale, "the scale of the main screen");
            self.page(window, |page| page.shown = Some(shown));
        }
        self.last = Instant::now();
    }

    /// How the window is, once it is quiet and its page gave the same answer twice.
    fn seen(&mut self, window: u64) -> Option<(Seen, Option<(u64, Act)>)> {
        let shown = self.shown(window);
        let said = self.page(window, |page| page.said).filter(|said| said.question == self.question);
        let same = |one: Said, other: Said| Said { question: 0, ..one } == Said { question: 0, ..other };
        match (said, self.before) {
            (Some(said), Some(before)) if same(said, before) => {
                self.before = None;
                Some((state(shown, said), None))
            }
            _ => None,
        }
    }

    fn step(&mut self) -> Option<(u64, Act)> {
        if self.last.elapsed() < QUIET {
            return None;
        }
        if !self.ready {
            self.ready = (1..=2).all(|window| self.page(window, |page| page.said.is_some()));
            self.began = if self.ready { Instant::now() } else { self.began };
            return None;
        }
        if let Some(&Step::Look(window, _)) = self.steps.front() {
            if let Some((seen, _)) = self.seen(window) {
                let Some(Step::Look(_, check)) = self.steps.pop_front() else { unreachable!("it was the first") };
                check(&seen);
                self.began = Instant::now();
                return None;
            }
            // Ask, and ask again: the page may be loading, and one answer alone may be from before a change.
            self.before = self.page(window, |page| page.said).filter(|said| said.question == self.question);
            self.question += 1;
            self.last = Instant::now() - QUIET + Duration::from_millis(60);
            return Some((window, Act::Script(format!("say({})", self.question))));
        }
        let step = self.steps.pop_front();
        self.last = Instant::now();
        self.began = Instant::now();
        match step {
            None => {
                self.ended = true;
                self.to_do.push_back((2, Act::Close));
                Some((1, Act::Close))
            }
            Some(Step::Act(window, act)) => Some((window, act)),
            Some(Step::Heard(window, check)) => {
                let list = self.page(window, |page| std::mem::take(&mut page.happened));
                check(&list);
                None
            }
            Some(Step::User(window, how)) => {
                let code = match how {
                    How::Reload => "location.reload()",
                    How::NextPage => "location = '/next'",
                    _ => {
                        self.user.send((self.shown(window) as usize, how)).expect("that thread waits");
                        return None;
                    }
                };
                Some((window, Act::Script(code.to_owned())))
            }
            Some(Step::Look(..)) => unreachable!("done above"),
        }
    }
}

impl Program for Driver {
    fn serve(&mut self, window: u64, request: &Request<'_>) -> Response {
        self.last = self.last.max(Instant::now() - QUIET + Duration::from_millis(30));
        let mut body = PAGE;
        if let Some((_, said)) = request.url.split_once("/said?") {
            let parts: Vec<&str> = said.split(',').collect();
            let number = |at: usize| parts[at].parse::<f64>().unwrap_or(-1.0);
            let said = Said {
                question: number(0) as u32,
                inner: (number(1), number(2)),
                dark: parts[3] == "true",
                changes: number(4) as u32,
            };
            if said.question == 0 {
                self.last = Instant::now();
            }
            self.page(window, |page| page.said = Some(said));
            body = "";
        }
        Response { status: 200, content_type: "text/html".to_owned(), body: body.as_bytes().to_vec() }
    }

    fn happened(&mut self, window: u64, what: Happened) {
        self.last = Instant::now();
        self.page(window, |page| page.happened.push(what));
    }

    fn chosen(&mut self, _: u64) {}

    fn pressed(&mut self, _: u64) {}

    fn refused(&mut self, _: u64, _: hotkey::Refusal) {}

    fn next(&mut self) -> Option<(u64, Act)> {
        let opening = matches!(self.to_do.front(), Some((_, Act::Open(_))));
        if (opening || self.placed || self.ended) && let Some(next) = self.to_do.pop_front() {
            self.last = Instant::now();
            return Some(next);
        }
        if self.ended {
            return None;
        }
        // Windows calls this from a function that must not unwind, so a failure waits until `run` has returned.
        let step = catch_unwind(AssertUnwindSafe(|| {
            assert!(self.began.elapsed() < TOO_LONG, "the page or the window did not answer in {TOO_LONG:?}");
            if !self.placed {
                self.place();
                self.placed = true;
                return self.to_do.pop_front();
            }
            self.step()
        }));
        step.unwrap_or_else(|failed| {
            self.notes.borrow_mut().failed = Some(failed);
            self.ended = true;
            self.to_do = VecDeque::from([(2, Act::Close)]);
            Some((1, Act::Close))
        })
    }
}

/// This process's window with this title, or its uppermost one. Windows goes through them from the top down.
fn find(title: Option<&str>) -> Id {
    let (class, text) = (wide("OpenRattleWebView"), title.map(wide));
    let text = text.as_ref().map_or(null(), |text| text.as_ptr());
    let mut found = null_mut();
    loop {
        let mut process = 0;
        // SAFETY: a text ends in a zero, or is null for any title, and `process` is valid for the call.
        unsafe {
            found = FindWindowExW(null_mut(), found, class.as_ptr(), text);
            GetWindowThreadProcessId(found, &mut process);
        }
        assert!(!found.is_null(), "no window with the title {title:?}");
        if process == std::process::id() {
            return found;
        }
    }
}

fn window_rect(shown: Id) -> Rect {
    let mut rect = Rect::default();
    // SAFETY: `rect` is valid for the call.
    unsafe { GetWindowRect(shown, &mut rect) };
    rect
}

/// Without the invisible part around it.
fn seen_rect(shown: Id) -> Rect {
    const SEEN: u32 = 9;
    let mut rect = Rect::default();
    // SAFETY: `rect` is valid for the call and has the size that is said.
    let answer = unsafe { DwmGetWindowAttribute(shown, SEEN, &mut rect, size_of::<Rect>() as u32) };
    assert_eq!(answer, 0, "Windows does not say what one sees of the window");
    rect
}

fn main_scale() -> f64 {
    let (mut across, mut down) = (0, 0);
    // SAFETY: both numbers are valid for the call. The main screen has the point (0, 0).
    let answer = unsafe { GetDpiForMonitor(MonitorFromPoint(Point { x: 0, y: 0 }, 1), 0, &mut across, &mut down) };
    assert_eq!(answer, 0, "the main screen has no scale");
    f64::from(across) / 96.0
}

/// The size of the main screen in points. A page as large as this has a window that is larger than the screen.
fn main_screen() -> (f64, f64) {
    let main = screens().into_iter().find(|screen| (screen.left, screen.top) == (0, 0)).expect("one begins at (0, 0)");
    (f64::from(main.right) / main_scale(), f64::from(main.bottom) / main_scale())
}

fn state(shown: Id, said: Said) -> Seen {
    const STYLE: i32 = -16;
    const EXTENDED_STYLE: i32 = -20;
    const TITLED: i32 = 0x00C0_0000;
    const ON_TOP: i32 = 0x08;
    let (outer, seen) = (window_rect(shown), seen_rect(shown));
    let (mut page, mut text) = (Rect::default(), vec![0; 512]);
    let mut screen = Screen { size: size_of::<Screen>() as u32, all: outer, work: outer, flags: 0 };
    // SAFETY: each pointer is valid for its call, and `text` has room for as many letters as is said.
    let (length, scale, style, extended) = unsafe {
        GetClientRect(shown, &mut page);
        GetMonitorInfoW(MonitorFromWindow(shown, 2), &mut screen);
        let length = GetWindowTextW(shown, text.as_mut_ptr(), text.len() as i32);
        let scale = f64::from(GetDpiForWindow(shown)) / 96.0;
        (length, scale, GetWindowLongW(shown, STYLE), GetWindowLongW(shown, EXTENDED_STYLE))
    };
    let framed = style & TITLED == TITLED;
    let whole = (screen.all.right - screen.all.left, screen.all.bottom - screen.all.top);
    // SAFETY: calls with no pointers but the window.
    let (maximized, minimized, visible, front) = unsafe {
        (IsZoomed(shown) != 0, IsIconic(shown) != 0, IsWindowVisible(shown) != 0, GetActiveWindow() == shown)
    };
    Seen {
        title: String::from_utf16_lossy(&text[..length as usize]),
        page: (f64::from(page.right) / scale, f64::from(page.bottom) / scale),
        corner: (f64::from(seen.left) / main_scale(), f64::from(seen.top) / main_scale()),
        maximized,
        minimized,
        on_top: extended & ON_TOP != 0,
        shown: visible,
        in_front: front,
        uppermost: find(None) == shown,
        framed,
        fills_screen: outer == screen.all && (page.right, page.bottom) == whole,
        inner: said.inner,
        dark_page: said.dark,
        dark_bar: framed && visible && !minimized && bar_is_dark(shown, outer),
        changes: said.changes,
    }
}

/// Has the window draw itself on a canvas, also when another one covers it, and looks at the middle of its title bar.
fn bar_is_dark(shown: Id, outer: Rect) -> bool {
    const ALL_OF_IT: u32 = 2;
    let (width, height) = (outer.right - outer.left, outer.bottom - outer.top);
    // SAFETY: each object is made here and freed here, and the canvas keeps none of them.
    let colour = unsafe {
        let screen = GetDC(null_mut());
        let (canvas, picture) = (CreateCompatibleDC(screen), CreateCompatibleBitmap(screen, width, height));
        let before = SelectObject(canvas, picture);
        PrintWindow(shown, canvas, ALL_OF_IT);
        let colour = GetPixel(canvas, width / 2, 12);
        SelectObject(canvas, before);
        DeleteObject(picture);
        DeleteDC(canvas);
        ReleaseDC(null_mut(), screen);
        colour
    };
    colour & 0xFF < 0x80 && colour >> 8 & 0xFF < 0x80 && colour >> 16 & 0xFF < 0x80
}
