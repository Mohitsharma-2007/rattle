//! Shortcuts that work while another program is in front.
//!
//! Owns `Hotkey`, `Refusal` and what is registered with macOS. A press goes to `Program::pressed` by its number. The
//! calls are Carbon's: AppKit has none that need no permission from the user. Never absorbs a menu item's shortcut,
//! which AppKit handles while the program is in front.

pub use super::program::hotkey::*;
use super::menu::Held;
use super::*;
use std::mem::transmute;

type Status = i32;

#[repr(C)]
#[derive(Clone, Copy)]
struct Name {
    signature: u32,
    id: u32,
}

#[repr(C)]
struct Kind {
    class: u32,
    kind: u32,
}

type Handler = unsafe extern "C" fn(Id, Id, *mut c_void) -> Status;

/// The functions used here, each with its type from the headers `CarbonEvents.h`, `CarbonEventsCore.h`,
/// `TextInputSources.h`, `LowMem.h` and `UnicodeUtilities.h` of the macOS SDK.
macro_rules! carbon {
    ($($name:ident: $function:literal ($($argument:ty),*) $(-> $answer:ty)?;)*) => {
        #[derive(Clone, Copy)]
        struct Carbon {
            $($name: unsafe extern "C" fn($($argument),*) $(-> $answer)?,)*
            layout_data: *const Id,
        }

        /// Opens the framework, or says nothing if it or one of its functions is not there.
        fn load() -> Option<Carbon> {
            // SAFETY: `dlopen` and `dlsym` get C strings. Each name is that of a function with the type its field
            // has, or of the one constant, an object, and a null is refused before it becomes a function pointer.
            unsafe {
                let library = dlopen(c"/System/Library/Frameworks/Carbon.framework/Carbon".as_ptr(), RTLD_LAZY);
                if library.is_null() {
                    return None;
                }
                let find = |name: &CStr| Some(dlsym(library, name.as_ptr())).filter(|found| !found.is_null());
                Some(Carbon {
                    $($name: transmute::<Id, unsafe extern "C" fn($($argument),*) $(-> $answer)?>(find($function)?),)*
                    layout_data: find(c"kTISPropertyUnicodeKeyLayoutData")?.cast(),
                })
            }
        }
    };
}

carbon! {
    register: c"RegisterEventHotKey" (u32, u32, Name, Id, u32, *mut Id) -> Status;
    unregister: c"UnregisterEventHotKey" (Id) -> Status;
    target: c"GetEventDispatcherTarget" () -> Id;
    install: c"InstallEventHandler" (Id, Handler, usize, *const Kind, *mut c_void, *mut Id) -> Status;
    get: c"GetEventParameter" (Id, u32, u32, *mut u32, usize, *mut usize, *mut Name) -> Status;
    create: c"CreateEvent" (Id, u32, u32, f64, u32, *mut Id) -> Status;
    set: c"SetEventParameter" (Id, u32, u32, usize, *const Name) -> Status;
    queue: c"GetMainEventQueue" () -> Id;
    post: c"PostEventToQueue" (Id, Id, i16) -> Status;
    release: c"ReleaseEvent" (Id);
    system: c"CopySymbolicHotKeys" (*mut Id) -> Status;
    layout: c"TISCopyCurrentKeyboardLayoutInputSource" () -> Id;
    property: c"TISGetInputSourceProperty" (Id, Id) -> Id;
    keyboard: c"LMGetKbdType" () -> u8;
    translate: c"UCKeyTranslate" (*const u8, u16, u16, u32, u32, u32, *mut u32, usize, *mut usize, *mut u16) -> Status;
}

unsafe extern "C" {
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

const SIGNATURE: u32 = u32::from_be_bytes(*b"ratl");
const KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const PRESSED: u32 = 5;
const DIRECT: u32 = u32::from_be_bytes(*b"----");
const NAME: u32 = u32::from_be_bytes(*b"hkid");
const DONE: Status = 0;

thread_local! {
    static CARBON: Option<Carbon> = load();
    /// The shortcuts that are registered: the number of each, and what macOS knows it by.
    static HOLDING: RefCell<Vec<(u64, Id)>> = const { RefCell::new(Vec::new()) };
    static LISTENING: Cell<bool> = const { Cell::new(false) };
}

/// Called for every press of a registered shortcut.
unsafe extern "C" fn pressed(_: Id, event: Id, _: *mut c_void) -> Status {
    const NOT_HANDLED: Status = -9874;
    let Some(carbon) = CARBON.with(|carbon| *carbon) else { return NOT_HANDLED };
    let mut name = Name { signature: 0, id: 0 };
    // SAFETY: Carbon passes the live event, and copies at most the size of `name` into it.
    let got =
        unsafe { (carbon.get)(event, DIRECT, NAME, null_mut(), size_of::<Name>(), null_mut(), &raw mut name) };
    let find = |holding: &Vec<(u64, Id)>| holding.iter().find(|(number, _)| *number as u32 == name.id).copied();
    let Some((number, _)) = HOLDING.with_borrow(find) else { return NOT_HANDLED };
    if got != DONE || name.signature != SIGNATURE {
        return NOT_HANDLED;
    }
    program(|program| program.pressed(number));
    settle();
    DONE
}

/// Registers a shortcut for this program alone.
///
/// # Safety
/// Main thread, and AppKit is open, inside a pool.
pub(super) unsafe fn hold(new: &Hotkey) -> Result<(), Refusal> {
    const ALONE: u32 = 1;
    const EXISTS: Status = -9878;
    let carbon = CARBON.with(|carbon| *carbon).ok_or(Refusal::Failed)?;
    // SAFETY: by the contract. Carbon copies the one `Kind` and writes one pointer; `pressed` is a function and
    // so lives as long as the handler, which is never removed.
    unsafe {
        let code = code(&carbon, new.key, new.held.shift).ok_or(Refusal::NoKey)?;
        let held = modifiers(new.held);
        if of_the_system(&carbon, code, held, new.key) {
            return Err(Refusal::Taken);
        }
        let target = (carbon.target)();
        if !LISTENING.get() {
            let kind = Kind { class: KEYBOARD, kind: PRESSED };
            if (carbon.install)(target, pressed, 1, &raw const kind, null_mut(), null_mut()) != DONE {
                return Err(Refusal::Failed);
            }
            LISTENING.set(true);
        }
        let name = Name { signature: SIGNATURE, id: new.number as u32 };
        let mut held_as = null_mut();
        match (carbon.register)(code, held, name, target, ALONE, &raw mut held_as) {
            DONE => HOLDING.with_borrow_mut(|holding| holding.push((new.number, held_as))),
            EXISTS => return Err(Refusal::Taken),
            _ => return Err(Refusal::Failed),
        }
        Ok(())
    }
}

/// Gives back the shortcuts whose number `which` picks.
pub(super) fn let_go(which: impl Fn(u64) -> bool) {
    let Some(carbon) = CARBON.with(|carbon| *carbon) else { return };
    HOLDING.with_borrow_mut(|holding| {
        for (_, held_as) in holding.extract_if(.., |(number, _)| which(*number)) {
            // SAFETY: `register` gave it to this thread, and it leaves the list, so it is given back once.
            unsafe { (carbon.unregister)(held_as) };
        }
    });
}

/// Puts a press of this shortcut in the program's queue of events, where macOS puts a real one. One that is not
/// registered is left out.
///
/// # Safety
/// Main thread, and AppKit is open.
pub(super) unsafe fn press(number: u64) {
    const STANDARD: i16 = 1;
    let Some(carbon) = CARBON.with(|carbon| *carbon) else { return };
    if !HOLDING.with_borrow(|holding| holding.iter().any(|(held, _)| *held == number)) {
        return;
    }
    let name = Name { signature: SIGNATURE, id: number as u32 };
    // SAFETY: by the contract. The event is this function's until `release`, the queue takes a count of its own,
    // and the parameter is copied.
    unsafe {
        let mut event = null_mut();
        if (carbon.create)(null_mut(), KEYBOARD, PRESSED, 0.0, 0, &raw mut event) == DONE {
            (carbon.set)(event, DIRECT, NAME, size_of::<Name>(), &raw const name);
            (carbon.post)((carbon.queue)(), event, STANDARD);
            (carbon.release)(event);
        }
    }
}

const COMMAND: u32 = 1 << 8;
const SHIFT: u32 = 1 << 9;
const OPTION: u32 = 1 << 11;
const CONTROL: u32 = 1 << 12;

fn modifiers(held: Held) -> u32 {
    [(held.command, COMMAND), (held.shift, SHIFT), (held.option, OPTION), (held.control, CONTROL)]
        .into_iter()
        .filter(|(held, _)| *held)
        .fold(0, |all, (_, bit)| all | bit)
}

/// Whether macOS itself uses this shortcut now, by the list in its keyboard settings.
///
/// # Safety
/// As `hold`.
unsafe fn of_the_system(carbon: &Carbon, code: u32, held: u32, key: char) -> bool {
    /// The fn key, which macOS counts as held for the keys that a small keyboard has only with it.
    const FN: u32 = 1 << 17;
    let far = ('\u{f700}'..='\u{f8ff}').contains(&key) || key == '\u{7f}';
    // SAFETY: by the contract. The answer is an `NSArray` of `NSDictionary` with these keys, which this function
    // owns and gives to the pool; what is in it lives as long.
    unsafe {
        let mut all = null_mut();
        if (carbon.system)(&raw mut all) != DONE {
            return false;
        }
        send(all, sel(c"autorelease"));
        (0..send_for_int(all, sel(c"count"))).any(|at| {
            let one = send_int(all, sel(c"objectAtIndex:"), at);
            let value = |name| send_for_int(send_id(one, sel(c"objectForKey:"), string(name)), sel(c"integerValue"));
            let mask = value("kHISymbolicHotKeyModifiers") as u32;
            value("kHISymbolicHotKeyEnabled") != 0
                && value("kHISymbolicHotKeyCode") as u32 == code
                && mask & (COMMAND | SHIFT | OPTION | CONTROL) == held
                && (far || mask & FN == 0)
        })
    }
}

/// The number of the key that has this character in the keyboard layout in use, by itself or else with Shift when
/// that is held.
///
/// # Safety
/// As `hold`.
unsafe fn code(carbon: &Carbon, key: char, shift: bool) -> Option<u32> {
    // The same on every keyboard, from `Events.h`.
    const FUNCTION: [u32; 20] =
        [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80, 90];
    let known = match key {
        '\r' => 36,
        '\t' => 48,
        ' ' => 49,
        '\u{8}' => 51,
        '\u{1b}' => 53,
        '\u{7f}' => 117,
        '\u{f700}' => 126,
        '\u{f701}' => 125,
        '\u{f702}' => 123,
        '\u{f703}' => 124,
        '\u{f704}'..='\u{f717}' => FUNCTION[key as usize - 0xf704],
        '\u{f729}' => 115,
        '\u{f72b}' => 119,
        '\u{f72c}' => 116,
        '\u{f72d}' => 121,
        // SAFETY: by the contract.
        _ => return unsafe { code_in_layout(carbon, key, shift) },
    };
    Some(known)
}

/// # Safety
/// As `hold`.
unsafe fn code_in_layout(carbon: &Carbon, key: char, shift: bool) -> Option<u32> {
    const DISPLAY: u16 = 3;
    const NO_DEAD_KEYS: u32 = 1;
    const WITH_SHIFT: u32 = SHIFT >> 8;
    const KEYPAD: std::ops::RangeInclusive<u16> = 65..=92;
    let mut buffer = [0; 2];
    let wanted: &[u16] = key.encode_utf16(&mut buffer);
    // SAFETY: by the contract. The layout is this function's to give to the pool, and its data, an `NSData` or
    // null, lives as long. `translate` reads that data, and writes at most the 4 units it is told of.
    unsafe {
        let source = send((carbon.layout)(), sel(c"autorelease"));
        if source.is_null() {
            return None;
        }
        let layout = send_for_bytes((carbon.property)(source, *carbon.layout_data), sel(c"bytes"));
        if layout.is_null() {
            return None;
        }
        let keyboard = (carbon.keyboard)().into();
        let gives = |code: u16, held: u32| {
            let (mut dead, mut length, mut text) = (0, 0, [0; 4]);
            let (size, text_at) = (text.len(), text.as_mut_ptr());
            let done = (carbon.translate)(
                layout, code, DISPLAY, held, keyboard, NO_DEAD_KEYS, &raw mut dead, size, &raw mut length, text_at,
            );
            done == DONE && text.get(..length) == Some(wanted)
        };
        let find = |held| (0..128).find(|code| !KEYPAD.contains(code) && gives(*code, held));
        find(0).or_else(|| find(WITH_SHIFT).filter(|_| shift)).map(u32::from)
    }
}
