//! The functions of Windows that `webview` calls, opened when they are first asked for.
//!
//! Owns `System` and the types its functions need. They are not linked: every program that uses `crypto` links this
//! crate, and none of them should load the libraries of a window. Never absorbs a call of one of them.

use std::ffi::{CStr, c_char, c_void};
use std::mem::transmute;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::sync::mpsc::channel;
use std::thread;

/// A handle or a pointer to something of the system.
pub(super) type Id = *mut c_void;
pub(super) type WindowProcedure = unsafe extern "system" fn(Id, u32, usize, isize) -> isize;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Rect {
    pub(super) left: i32,
    pub(super) top: i32,
    pub(super) right: i32,
    pub(super) bottom: i32,
}

/// A point of two numbers, as `POINT`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Point {
    pub(super) x: i32,
    pub(super) y: i32,
}

/// `MONITORINFO`
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Screen {
    pub(super) size: u32,
    pub(super) all: Rect,
    pub(super) without_taskbar: Rect,
    pub(super) flags: u32,
}

/// `WINDOWPLACEMENT`: how a window is shown, and the place and size it has when it is neither minimized nor maximized.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Placement {
    pub(super) size: u32,
    pub(super) flags: u32,
    pub(super) show: u32,
    pub(super) minimized: Point,
    pub(super) maximized: Point,
    pub(super) normal: Rect,
}

/// `WNDCLASSEXW`
#[repr(C)]
pub(super) struct Class {
    pub(super) size: u32,
    pub(super) style: u32,
    pub(super) procedure: WindowProcedure,
    pub(super) class_extra: i32,
    pub(super) window_extra: i32,
    pub(super) instance: Id,
    pub(super) icon: Id,
    pub(super) cursor: Id,
    pub(super) background: Id,
    pub(super) menu: *const u16,
    pub(super) name: *const u16,
    pub(super) small_icon: Id,
}

/// `MSG`
#[repr(C)]
pub(super) struct Message {
    window: Id,
    message: u32,
    first: usize,
    second: isize,
    time: u32,
    x: i32,
    y: i32,
    private: u32,
}

impl Message {
    pub(super) const EMPTY: Self =
        Self { window: null_mut(), message: 0, first: 0, second: 0, time: 0, x: 0, y: 0, private: 0 };
}

/// `MINMAXINFO`: five points of two numbers, the fourth of which is the smallest size.
#[repr(C)]
pub(super) struct Limits {
    pub(super) before: [i32; 6],
    pub(super) smallest: [i32; 2],
    pub(super) largest: [i32; 2],
}

/// `WINDOWPOS`: how a window is about to change.
#[repr(C)]
pub(super) struct Change {
    pub(super) windows: [Id; 2],
    pub(super) place_and_size: [i32; 4],
    pub(super) flags: u32,
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: Id, flags: u32) -> Id;
    fn GetProcAddress(library: Id, name: *const c_char) -> Id;
}

/// Text as Windows wants it: UTF-16 with a zero at the end.
pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Opens a library: one of the system's own by its name, or any by its full path. Never closed again. Null if it is
/// not there.
pub(super) fn library(path: &[u16], of_system: bool) -> Id {
    const FROM_ITS_FOLDER: u32 = 0x100;
    const SYSTEM_FOLDER: u32 = 0x800;
    assert_eq!(path.last(), Some(&0));
    let flags = if of_system { SYSTEM_FOLDER } else { FROM_ITS_FOLDER | SYSTEM_FOLDER };
    // SAFETY: `path` ends in a zero, by the line above. The flags keep Windows from looking in the program's folder or
    // the current one, where someone else could have put a library with this name, or one that this library needs.
    unsafe { LoadLibraryExW(path.as_ptr(), null_mut(), flags) }
}

/// A function of `library`, if both are there.
pub(super) fn function(library: Id, name: &CStr) -> Option<Id> {
    if library.is_null() {
        return None;
    }
    // SAFETY: `library` is one that `LoadLibraryExW` opened, and `name` is a C string.
    Some(unsafe { GetProcAddress(library, name.as_ptr()) }).filter(|found| !found.is_null())
}

/// Each function with its type from the page of the same name on learn.microsoft.com.
macro_rules! system {
    ($($library:literal { $($name:ident: $function:literal ($($argument:ty),*) -> $answer:ty;)* })*) => {
        pub(super) struct System {
            $($(pub(super) $name: unsafe extern "system" fn($($argument),*) -> $answer,)*)*
        }

        fn load() -> Option<System> {
            $(
                let opened = library(&wide($library), true);
                $(
                    // SAFETY: the name is that of a function with this type, and it is there.
                    let $name = unsafe {
                        let found = function(opened, $function)?;
                        transmute::<Id, unsafe extern "system" fn($($argument),*) -> $answer>(found)
                    };
                )*
            )*
            Some(System { $($($name,)*)* })
        }
    };
}

system! {
    "user32.dll" {
        register_class: c"RegisterClassExW" (*const Class) -> u16;
        load_cursor: c"LoadCursorW" (Id, *const u16) -> Id;
        create_window: c"CreateWindowExW" (u32, *const u16, *const u16, u32, i32, i32, i32, i32, Id, Id, Id, Id) -> Id;
        default_procedure: c"DefWindowProcW" (Id, u32, usize, isize) -> isize;
        destroy_window: c"DestroyWindow" (Id) -> i32;
        set_title: c"SetWindowTextW" (Id, *const u16) -> i32;
        window_style: c"GetWindowLongW" (Id, i32) -> i32;
        set_window_style: c"SetWindowLongW" (Id, i32, i32) -> i32;
        placement: c"GetWindowPlacement" (Id, *mut Placement) -> i32;
        set_placement: c"SetWindowPlacement" (Id, *const Placement) -> i32;
        show_window: c"ShowWindow" (Id, i32) -> i32;
        is_minimized: c"IsIconic" (Id) -> i32;
        is_maximized: c"IsZoomed" (Id) -> i32;
        monitor_at: c"MonitorFromPoint" (Point, u32) -> Id;
        monitor_of: c"MonitorFromWindow" (Id, u32) -> Id;
        monitor_info: c"GetMonitorInfoW" (Id, *mut Screen) -> i32;
        set_foreground: c"SetForegroundWindow" (Id) -> i32;
        foreground: c"GetForegroundWindow" () -> Id;
        set_position: c"SetWindowPos" (Id, Id, i32, i32, i32, i32, u32) -> i32;
        client_rect: c"GetClientRect" (Id, *mut Rect) -> i32;
        window_rect: c"GetWindowRect" (Id, *mut Rect) -> i32;
        dots_per_inch: c"GetDpiForWindow" (Id) -> u32;
        frame_rect: c"AdjustWindowRectExForDpi" (*mut Rect, u32, i32, u32, u32) -> i32;
        count_as_with_windows: c"IsGUIThread" (i32) -> i32;
        set_thread_scaling: c"SetThreadDpiAwarenessContext" (isize) -> isize;
        get_message: c"GetMessageW" (*mut Message, Id, u32, u32) -> i32;
        translate_message: c"TranslateMessage" (*const Message) -> i32;
        dispatch_message: c"DispatchMessageW" (*const Message) -> isize;
        post_message: c"PostMessageW" (Id, u32, usize, isize) -> i32;
    }
    "dwmapi.dll" {
        window_part: c"DwmGetWindowAttribute" (Id, u32, *mut Rect, u32) -> i32;
        set_window_part: c"DwmSetWindowAttribute" (Id, u32, *const i32, u32) -> i32;
    }
    "shcore.dll" {
        screen_dots: c"GetDpiForMonitor" (Id, i32, *mut u32, *mut u32) -> i32;
    }
    "ole32.dll" {
        start_com: c"CoInitializeEx" (Id, u32) -> i32;
        end_com: c"CoUninitialize" () -> ();
        allocate: c"CoTaskMemAlloc" (usize) -> Id;
        free: c"CoTaskMemFree" (Id) -> ();
    }
    "shlwapi.dll" {
        memory_stream: c"SHCreateMemStream" (*const u8, u32) -> Id;
    }
    "shell32.dll" {
        execute: c"ShellExecuteW" (Id, *const u16, *const u16, *const u16, *const u16, i32) -> Id;
    }
    "advapi32.dll" {
        registry_value: c"RegGetValueW" (isize, *const u16, *const u16, u32, Id, *mut u16, *mut u32) -> i32;
    }
}

/// The functions, or `None` on a Windows that lacks one of them (before Windows 10, version 1607).
pub(super) fn system() -> Option<&'static System> {
    static SYSTEM: OnceLock<Option<System>> = OnceLock::new();
    SYSTEM.get_or_init(load).as_ref()
}

/// Has a sleeping thread that counts as one with windows, from the first call to the end of the process. Windows
/// forgets a process's window classes when its last such thread ends, but WebView2 registers its own only once: it
/// would end the process when a later thread calls `run`. `false` if there is no such thread.
pub(super) fn keep_classes(system: &'static System) -> bool {
    static KEPT: OnceLock<bool> = OnceLock::new();
    *KEPT.get_or_init(|| {
        let (tell, told) = channel();
        let sleep = move || {
            // SAFETY: a call with no pointers. It answers 1 when the thread counts, and an error's number when not.
            let _ = tell.send(unsafe { (system.count_as_with_windows)(1) } == 1);
            loop {
                thread::park();
            }
        };
        thread::Builder::new().name("keep_classes".to_owned()).spawn(sleep).is_ok() && told.recv() == Ok(true)
    })
}
