//! WebView2's objects, called through their tables of functions, and the few that this program hands to it.
//!
//! Owns `Com`, a counted pointer to such an object, the functions of WebView2 that `webview` calls, each by its place
//! in the table that `WebView2.idl` gives its interface, and the objects WebView2 calls back. Never absorbs what a
//! call back means, which belongs to `windows`.

use super::win32::{Id, Rect, system, wide};
use std::ffi::c_void;
use std::mem::transmute;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};

/// Negative when the call failed.
pub(super) type Outcome = i32;
const FINE: Outcome = 0;
const NO_INTERFACE: Outcome = 0x8000_4002_u32 as i32;
const NO_MEMORY: Outcome = 0x8007_000E_u32 as i32;

/// The name of an interface.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Guid(u32, u16, u16, [u8; 8]);

const fn guid(id: u128) -> Guid {
    Guid((id >> 96) as u32, (id >> 80) as u16, (id >> 64) as u16, (id as u64).to_be_bytes())
}

const UNKNOWN: Guid = guid(0x00000000_0000_0000_c000_000000000046);
const OPTIONS: Guid = guid(0x2fde08a8_1e9a_4766_8c05_95a9ceb9d1c5);
const OPTIONS_4: Guid = guid(0xac52d13f_0d38_475a_9dca_876580d6793e);
const SCHEME: Guid = guid(0xd60ac92c_37a6_4b26_a39e_95cfe59047bb);
pub(super) const ENVIRONMENT_MADE: Guid = guid(0x4e8a3389_c9d8_4bd2_b6b5_124fee6cc14d);
pub(super) const CONTROLLER_MADE: Guid = guid(0x6c4819f3_c9b7_4260_8127_c9f5bde7f68c);
pub(super) const RESOURCE_REQUESTED: Guid = guid(0xab00b74c_15f1_4646_80e8_e76341d25d71);
pub(super) const NAVIGATION_STARTING: Guid = guid(0x9adbe429_f36d_432b_9ddc_f8881fbd76e3);
pub(super) const NEW_WINDOW_REQUESTED: Guid = guid(0xd4c185fe_c81c_4989_97af_2d3fa7ab5651);
pub(super) const PROCESS_FAILED: Guid = guid(0x79e0aea4_990b_42d9_aa1d_0fcc2e5bc7f1);

/// An object with a count of ours, given back when this is dropped.
pub(super) struct Com(Id);

impl Com {
    /// Takes over a count that `object` already has for us; `None` for null.
    ///
    /// # Safety
    /// `object` is null or a live object of COM.
    pub(super) unsafe fn owned(object: Id) -> Option<Self> {
        // Not `then_some`, which would make one of null first, and drop it.
        if object.is_null() { None } else { Some(Self(object)) }
    }

    /// Adds a count to an object that WebView2 only lends us.
    ///
    /// # Safety
    /// As for `owned`.
    pub(super) unsafe fn lent(object: Id) -> Option<Self> {
        // SAFETY: by the contract; the clone has the new count, and the one that was lent is not given back.
        unsafe { Self::owned(object) }.map(|lent| {
            let ours = lent.clone();
            std::mem::forget(lent);
            ours
        })
    }

    pub(super) fn id(&self) -> Id {
        self.0
    }
}

impl Clone for Com {
    fn clone(&self) -> Self {
        // SAFETY: the object is live while `self` has its count. `AddRef` is the second function of every object.
        unsafe { add_count(self.0) };
        Self(self.0)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: as in `clone`; `Release` is the third, and gives back the one count that `self` had.
        unsafe { release(self.0) };
    }
}

/// Functions of an object by their place in its table, after the three that every object has at 0 to 2.
macro_rules! calls {
    ($($place:literal $name:ident($($argument:ident: $type:ty),*) -> $answer:ty;)*) => {
        $(
            /// # Safety
            /// `object` is live and has the interface that this function is listed under.
            pub(super) unsafe fn $name(object: Id $(, $argument: $type)*) -> $answer {
                // SAFETY: by the contract, the object starts with a pointer to its table, which has a function of
                // this type at this place.
                unsafe {
                    let table = *object.cast::<*const Id>();
                    let call: unsafe extern "system" fn(Id $(, $type)*) -> $answer = transmute(*table.add($place));
                    call(object $(, $argument)*)
                }
            }
        )*
    };
}

// IUnknown
calls! {
    1 add_count() -> u32;
    2 release() -> u32;
}
// ISequentialStream
calls! {
    3 read(into: *mut u8, size: u32, got: *mut u32) -> Outcome;
}
// ICoreWebView2Environment
calls! {
    3 create_controller(window: Id, made: Id) -> Outcome;
    4 create_response(body: Id, status: i32, reason: *const u16, fields: *const u16, response: *mut Id) -> Outcome;
}
// ICoreWebView2Controller
calls! {
    6 set_bounds(bounds: Rect) -> Outcome;
    8 set_zoom(zoom: f64) -> Outcome;
    12 move_focus(reason: i32) -> Outcome;
    23 parent_moved() -> Outcome;
    24 close() -> Outcome;
    25 view(view: *mut Id) -> Outcome;
}
// ICoreWebView2
calls! {
    3 settings(settings: *mut Id) -> Outcome;
    5 navigate(url: *const u16) -> Outcome;
    7 on_navigation_starting(handler: Id, token: *mut i64) -> Outcome;
    17 on_frame_navigation_starting(handler: Id, token: *mut i64) -> Outcome;
    25 on_process_failed(handler: Id, token: *mut i64) -> Outcome;
    31 reload() -> Outcome;
    36 call_protocol(name: *const u16, values: *const u16, done: Id) -> Outcome;
    44 on_new_window_requested(handler: Id, token: *mut i64) -> Outcome;
    55 on_resource_requested(handler: Id, token: *mut i64) -> Outcome;
    57 ask_for_resources(url: *const u16, kind: i32) -> Outcome;
}
// ICoreWebView2Settings
calls! {
    10 enable_status_bar(on: i32) -> Outcome;
    12 enable_dev_tools(on: i32) -> Outcome;
}
// ICoreWebView2WebResourceRequestedEventArgs
calls! {
    3 request(request: *mut Id) -> Outcome;
    5 set_response(response: Id) -> Outcome;
}
// ICoreWebView2WebResourceRequest
calls! {
    3 request_url(url: *mut *mut u16) -> Outcome;
    5 request_method(method: *mut *mut u16) -> Outcome;
    7 request_body(body: *mut Id) -> Outcome;
}
// ICoreWebView2NavigationStartingEventArgs
calls! {
    3 navigation_url(url: *mut *mut u16) -> Outcome;
    4 navigation_by_user(by_user: *mut i32) -> Outcome;
    8 cancel_navigation(cancel: i32) -> Outcome;
}
// ICoreWebView2NewWindowRequestedEventArgs
calls! {
    3 new_window_url(url: *mut *mut u16) -> Outcome;
    6 set_new_window_handled(handled: i32) -> Outcome;
    8 new_window_by_user(by_user: *mut i32) -> Outcome;
}
// ICoreWebView2ProcessFailedEventArgs
calls! {
    3 failed_kind(kind: *mut i32) -> Outcome;
}

/// The object that a function writes to the pointer it is given, with the count it has for us.
///
/// # Safety
/// `call` writes null or a live object there, or fails.
pub(super) unsafe fn object(call: impl FnOnce(*mut Id) -> Outcome) -> Option<Com> {
    let mut made = null_mut();
    if call(&mut made) < 0 {
        return None;
    }
    // SAFETY: by the contract.
    unsafe { Com::owned(made) }
}

/// The text that a function writes to the pointer it is given; empty when it fails.
///
/// # Safety
/// `call` writes null or text that ends in a zero and was made with `CoTaskMemAlloc` for us, or fails.
pub(super) unsafe fn text(call: impl FnOnce(*mut *mut u16) -> Outcome) -> String {
    let mut start = null_mut();
    if call(&mut start) < 0 || start.is_null() {
        return String::new();
    }
    // SAFETY: by the contract; the text is copied before it is given back, once.
    unsafe {
        let mut length = 0;
        while *start.add(length) != 0 {
            length += 1;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(start, length));
        if let Some(system) = system() {
            (system.free)(start.cast());
        }
        text
    }
}

/// What to do when WebView2 calls back: the window it is about, and the two arguments of the call. The first is a
/// pointer, or an `Outcome` in its low 32 bits.
pub(super) type Called = fn(u64, usize, Id);

/// An object with one function, `Invoke`, which every call back of WebView2 is.
#[repr(C)]
struct Handler {
    table: &'static HandlerTable,
    count: AtomicU32,
    interface: Guid,
    window: u64,
    called: Called,
}

#[repr(C)]
struct HandlerTable {
    query: unsafe extern "system" fn(*const Handler, *const Guid, *mut *const c_void) -> Outcome,
    add: unsafe extern "system" fn(*const Handler) -> u32,
    release: unsafe extern "system" fn(*const Handler) -> u32,
    invoke: unsafe extern "system" fn(*const Handler, usize, Id) -> Outcome,
}
static HANDLER: HandlerTable =
    HandlerTable { query: handler_query, add: handler_add, release: handler_release, invoke: handler_invoke };

/// An object of this interface for WebView2 to call back.
pub(super) fn handler(interface: Guid, window: u64, called: Called) -> Com {
    let new = Handler { table: &HANDLER, count: AtomicU32::new(1), interface, window, called };
    Com(Box::into_raw(Box::new(new)).cast())
}

unsafe extern "system" fn handler_query(
    this: *const Handler, wanted: *const Guid, found: *mut *const c_void,
) -> Outcome {
    // SAFETY: the caller has a count on `this`, and the other two are valid by the rules of `QueryInterface`.
    unsafe {
        if *wanted != UNKNOWN && *wanted != (*this).interface {
            *found = null_mut();
            return NO_INTERFACE;
        }
        handler_add(this);
        *found = this.cast();
    }
    FINE
}

unsafe extern "system" fn handler_add(this: *const Handler) -> u32 {
    // SAFETY: the caller has a count on `this`.
    unsafe { &*this }.count.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn handler_release(this: *const Handler) -> u32 {
    // SAFETY: the caller gives back a count it has. With the last one nobody else has the pointer, which `handler` made
    // from a box.
    unsafe {
        let left = (*this).count.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            drop(Box::from_raw(this.cast_mut()));
        }
        left
    }
}

unsafe extern "system" fn handler_invoke(this: *const Handler, first: usize, second: Id) -> Outcome {
    // SAFETY: the caller has a count on `this`. Both arguments of every `Invoke` that is used here fit in a register.
    let Handler { window, called, .. } = unsafe { &*this };
    called(*window, first, second);
    FINE
}

/// An object that is never freed (it says so to whoever counts): a pointer to its table of functions, as COM has it.
#[repr(C)]
struct Fixed<Functions: 'static>(&'static Functions);

type Query = unsafe extern "system" fn(Id, *const Guid, *mut Id) -> Outcome;
type Count = extern "system" fn(Id) -> u32;
/// Writes a text, or null for none.
type GetText = unsafe extern "system" fn(Id, *mut Id) -> Outcome;
type GetFlag = unsafe extern "system" fn(Id, *mut i32) -> Outcome;
/// Writes how many there are, and an array of them.
type GetList = unsafe extern "system" fn(Id, *mut u32, *mut Id) -> Outcome;
/// Takes a text or a flag, both of which fit in a register.
type Put = extern "system" fn(Id, Id) -> Outcome;
type PutList = extern "system" fn(Id, u32, Id) -> Outcome;

/// `ICoreWebView2EnvironmentOptions`
#[repr(C)]
struct OptionsTable {
    query: Query,
    add: Count,
    release: Count,
    browser_arguments: GetText,
    put_browser_arguments: Put,
    language: GetText,
    put_language: Put,
    oldest_runtime: GetText,
    put_oldest_runtime: Put,
    signs_in_with_windows_account: GetFlag,
    put_signs_in_with_windows_account: Put,
}
/// Everything as it is by default, but for the oldest runtime that will do.
static THE_OPTIONS: Fixed<OptionsTable> = Fixed(&OptionsTable {
    query: options_query,
    add: one_count,
    release: one_count,
    browser_arguments: no_text,
    put_browser_arguments: ignored,
    language: no_text,
    put_language: ignored,
    oldest_runtime,
    put_oldest_runtime: ignored,
    signs_in_with_windows_account: no,
    put_signs_in_with_windows_account: ignored,
});

/// `ICoreWebView2EnvironmentOptions4`
#[repr(C)]
struct SchemesTable {
    query: Query,
    add: Count,
    release: Count,
    schemes: GetList,
    put_schemes: PutList,
}
/// The program's own scheme.
static THE_SCHEMES: Fixed<SchemesTable> = Fixed(&SchemesTable {
    query: options_query,
    add: one_count,
    release: one_count,
    schemes,
    put_schemes: both_ignored,
});

/// `ICoreWebView2CustomSchemeRegistration`
#[repr(C)]
struct SchemeTable {
    query: Query,
    add: Count,
    release: Count,
    name: GetText,
    is_as_secure_as_https: GetFlag,
    put_is_as_secure_as_https: Put,
    allowed_origins: GetList,
    put_allowed_origins: PutList,
    has_host: GetFlag,
    put_has_host: Put,
}
static THE_SCHEME: Fixed<SchemeTable> = Fixed(&SchemeTable {
    query: scheme_query,
    add: one_count,
    release: one_count,
    name: scheme_name,
    is_as_secure_as_https: yes,
    put_is_as_secure_as_https: ignored,
    allowed_origins,
    put_allowed_origins: both_ignored,
    has_host: yes, // so the page has an origin
    put_has_host: ignored,
});

/// What to start WebView2 with. It asks for the scheme and the origin while it starts, on this thread.
pub(super) fn options() -> Id {
    (&raw const THE_OPTIONS).cast_mut().cast()
}

/// # Safety
/// `wanted` and `found` are valid, by the rules of `QueryInterface`.
unsafe fn answer(wanted: *const Guid, found: *mut Id, known: &[(Guid, Id)]) -> Outcome {
    // SAFETY: by the contract.
    unsafe {
        let object = known.iter().find(|(id, _)| *id == *wanted).map(|(_, object)| *object);
        *found = object.unwrap_or(null_mut());
        if object.is_some() { FINE } else { NO_INTERFACE }
    }
}

unsafe extern "system" fn options_query(_: Id, wanted: *const Guid, found: *mut Id) -> Outcome {
    let schemes = (&raw const THE_SCHEMES).cast_mut().cast();
    // SAFETY: by the rules of `QueryInterface`, as in the one below.
    unsafe { answer(wanted, found, &[(UNKNOWN, options()), (OPTIONS, options()), (OPTIONS_4, schemes)]) }
}

unsafe extern "system" fn scheme_query(this: Id, wanted: *const Guid, found: *mut Id) -> Outcome {
    // SAFETY: as above.
    unsafe { answer(wanted, found, &[(UNKNOWN, this), (SCHEME, this)]) }
}

extern "system" fn one_count(_: Id) -> u32 {
    1
}

extern "system" fn ignored(_: Id, _: Id) -> Outcome {
    FINE
}

extern "system" fn both_ignored(_: Id, _: u32, _: Id) -> Outcome {
    FINE
}

// SAFETY, for all below: WebView2 passes a valid pointer to write each answer to, and frees what it gets with
// `CoTaskMemFree`.

unsafe extern "system" fn yes(_: Id, answer: *mut i32) -> Outcome {
    unsafe { *answer = 1 };
    FINE
}

unsafe extern "system" fn no(_: Id, answer: *mut i32) -> Outcome {
    unsafe { *answer = 0 };
    FINE
}

unsafe extern "system" fn no_text(_: Id, answer: *mut Id) -> Outcome {
    unsafe { *answer = null_mut() };
    FINE
}

unsafe extern "system" fn oldest_runtime(_: Id, answer: *mut Id) -> Outcome {
    unsafe { give(answer, &wide("118.0.2088.41")) }
}

unsafe extern "system" fn scheme_name(_: Id, answer: *mut Id) -> Outcome {
    unsafe { give(answer, &wide(&super::scheme())) }
}

unsafe extern "system" fn schemes(_: Id, count: *mut u32, answer: *mut Id) -> Outcome {
    unsafe {
        *count = 1;
        give(answer, &[&raw const THE_SCHEME])
    }
}

/// Only the program's own pages may post to it.
unsafe extern "system" fn allowed_origins(_: Id, count: *mut u32, answer: *mut Id) -> Outcome {
    unsafe {
        *count = 1;
        let mut origin = null_mut();
        let outcome = give(&mut origin, &wide(&super::origin()));
        if outcome < 0 { outcome } else { give(answer, &[origin]) }
    }
}

/// Writes to `answer` a copy of `items` that the caller frees.
///
/// # Safety
/// `answer` is valid for a write.
unsafe fn give<T: Copy>(answer: *mut Id, items: &[T]) -> Outcome {
    // SAFETY: by the contract, and `CoTaskMemAlloc` gives null or room for all of `items`, aligned for any of them.
    unsafe {
        let room = system().map_or(null_mut(), |system| (system.allocate)(size_of::<T>() * items.len()));
        *answer = room;
        if room.is_null() {
            return NO_MEMORY;
        }
        room.cast::<T>().copy_from_nonoverlapping(items.as_ptr(), items.len());
    }
    FINE
}
