//! Random bytes from the operating system (the plan's step 2, `rfcs/0398-https.md`; issue 242).
//!
//! [`fill`] fills a buffer with bytes from the kernel's random number generator, **or fails**.
//! There is no third outcome: it never returns after a short fill, and it never falls back to
//! another source (a clock, a counter, `RandomState`, a file in the working directory) when the
//! kernel's is missing. A secret key made from a quiet fallback is worse than no key, so the caller
//! gets an [`Error`] and has to stop. [`array`] is `fill` for a fixed size.
//!
//! # Where the bytes come from
//!
//! * **Linux and macOS (every `unix` target): the character device `/dev/urandom`.** This is what the
//!   plan names. Stable Rust's `std` has no call for the kernel's generator (`getrandom(2)` and
//!   `getentropy(3)` need `unsafe` and `libc`, and `std::hash::RandomState` is not a promise of
//!   random keys), and this crate has no `unsafe` and no dependency.
//! * **Windows: `ProcessPrng` of `bcryptprimitives.dll`**, the call that Rust's own `std` takes its
//!   random keys from (the page says Windows 8 or later; the stack's `WSAPoll` code needs Windows 10). It needs an
//!   `extern` declaration and so `unsafe` in plain Rust, so the declaration and its one call live in the
//!   crate `foreign` (module `prng`), and this crate keeps no `unsafe`. One call fills the whole
//!   buffer: there is no short fill to join and no interrupt to retry. An empty buffer is `Ok` at once
//!   with no call. A result of 0 (the page says it always returns TRUE, so none is expected) is
//!   `Error::Read(Other)`, with the buffer zeroed as for every error.
//! * **Any other system: [`Error::Unsupported`], always.** Faking a source for the sake of running there
//!   is the one thing this module must not do.
//!
//! How it gets there when the crate is compiled with the Rattle compiler (step 10 of the plan, no
//! change to callers): Rattle's `std` has `os::linux::getrandom` (a contract and a hand proof,
//! `rattle/library/std/src/os/linux.rt`) and, for the Windows target, `ProcessPrng` declared in
//! `rattle/library/std/src/os/windows/bcryptprimitives.rt` (the page says: Windows 8 or later,
//! "always returns TRUE", so it has no error to report). `fill` then becomes a loop over
//! `getrandom` on Linux (which can return fewer bytes than asked for, like `read`, so the same
//! loop as below) and, on Windows, the same one call of `ProcessPrng` without `foreign`. `getrandom` without flags waits until
//! the kernel's pool is ready, which `/dev/urandom` does not (below), so that port also removes the
//! early-boot caveat.
//!
//! # What the code does about what a `read` can do
//!
//! `random(4)` (the Linux manual page) says that a read from `/dev/urandom` of more than 256 bytes
//! "may return less than the requested number of bytes or fail with the error EINTR", and that one
//! read returns at most 32 MB. So:
//!
//! * a **short read** is not the end: the loop reads again for the rest, so `buf[..n]` is never
//!   left to the caller to finish;
//! * an **interrupted read** (`ErrorKind::Interrupted`) is tried again, as `Read::read_exact` does;
//! * a read of **zero bytes** for a non-empty rest is the end of the file: [`Error::EndOfFile`];
//! * **any other error** ends the fill: [`Error::Read`];
//! * a reader that says it read **more bytes than there was room for** is lying, and is refused
//!   (`Error::Read(InvalidData)`); `Read`'s contract forbids it, and a slice is never indexed past
//!   its end here;
//! * the file is checked to be a **character device** once it is open ([`Error::NotADevice`]): if
//!   `/dev/urandom` is a regular file, say in a broken container image, its bytes are not random
//!   and the "random" bytes would be a file's content. The check is on the open file, not on the
//!   path, so nothing can be swapped between the check and the read.
//!
//! When anything fails, **all of `buf` is set to zero** before the error is returned, so that a
//! caller who ignores the `Result` does not use bytes that are half random and half old: it uses
//! zeros, which is wrong in a way that shows. Do not rely on this; check the `Result`.
//!
//! The device is opened and closed in each call. No file descriptor is kept between calls, so
//! there is no state to share between threads, nothing to inherit into a child process, and a
//! failure of one call says nothing about the next. A handshake needs a few calls, so the extra
//! `open` does not matter.
//!
//! # Bounds
//!
//! There is no arithmetic besides `filled += n`, where `n` is at most `buf.len() - filled` (checked
//! before the addition), so `filled` never passes `buf.len()` and cannot overflow.
//!
//! # What is not covered
//!
//! * **Early boot on Linux.** `random(4)`: "When read during early boot time, /dev/urandom may
//!   return data prior to the entropy pool being initialized." A server that starts at boot,
//!   before the kernel has gathered entropy, could draw keys that are weaker than they look. The
//!   remedy for now is to start it late (a service manager can wait for the network, which
//!   happens long after); the remedy in the end is the `getrandom` of the port.
//! * **Whether the bytes are random.** The tests below check that the code reads what a source
//!   gives, in order, once, and that every failure is reported. They do not test the kernel. The
//!   few checks on the real device (not all zero, two calls differ, the bits are about half ones) can
//!   only find a source that is broken in an obvious way.
//! * **Fork and snapshots.** The kernel's generator is the kernel's; this module does nothing about
//!   a virtual machine that is restored from a snapshot.
//! * The code is plain Rust, tested and not proved, with no outside review.

use std::fmt;
use std::io::ErrorKind;
#[cfg(any(unix, test))]
use std::io::Read;

/// Why no random bytes were made. Every case leaves `buf` all zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// This system has no source here (any that is neither Unix nor Windows). Nothing was tried.
    Unsupported,
    /// `/dev/urandom` could not be opened. The kind is what `open` said.
    Open(ErrorKind),
    /// The file that was opened is not a character device, so it is not the kernel's generator.
    NotADevice,
    /// A read failed, or claimed to have read too much. The kind is what the read said.
    Read(ErrorKind),
    /// The source ended before the buffer was full.
    EndOfFile,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unsupported => write!(f, "this system has no source of random bytes here"),
            Error::Open(kind) => write!(f, "cannot open the random device: {kind}"),
            Error::NotADevice => write!(f, "the random device is not a character device"),
            Error::Read(kind) => write!(f, "cannot read random bytes: {kind}"),
            Error::EndOfFile => write!(f, "the source of random bytes ended early"),
        }
    }
}

impl std::error::Error for Error {}

/// The kernel's generator on every Unix system the crate runs on today (see the module doc).
#[cfg(unix)]
const DEVICE: &str = "/dev/urandom";

/// Fills `buf` with random bytes from the operating system, all of it or an `Err`.
///
/// On `Err`, `buf` is all zero. On `Ok`, every byte of `buf` was written by the kernel.
pub fn fill(buf: &mut [u8]) -> Result<(), Error> {
    #[cfg(unix)]
    {
        fill_from_path(std::path::Path::new(DEVICE), buf)
    }
    #[cfg(windows)]
    {
        fill_with(foreign::prng::process_prng, buf)
    }
    #[cfg(not(any(unix, windows)))]
    {
        buf.fill(0);
        Err(Error::Unsupported)
    }
}

/// The Windows way, with the call as a parameter so that a test on any system can stand in for it:
/// `prng` fills all of its buffer and says whether it succeeded. It is called once, and not at all for
/// an empty buffer. When it says no, `buf` is zeroed and the error is `Read(Other)`.
#[cfg(any(windows, test))]
fn fill_with<F: FnOnce(&mut [u8]) -> bool>(prng: F, buf: &mut [u8]) -> Result<(), Error> {
    if buf.is_empty() {
        return Ok(());
    }
    if prng(buf) {
        Ok(())
    } else {
        buf.fill(0);
        Err(Error::Read(ErrorKind::Other))
    }
}

/// `N` random bytes: [`fill`] on a new array.
pub fn array<const N: usize>() -> Result<[u8; N], Error> {
    let mut out = [0u8; N];
    fill(&mut out)?;
    Ok(out)
}

/// [`fill`] with the device's path as a parameter, so that a test can name another file.
#[cfg(unix)]
fn fill_from_path(path: &std::path::Path, buf: &mut [u8]) -> Result<(), Error> {
    use std::os::unix::fs::FileTypeExt;
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) => {
            buf.fill(0);
            return Err(Error::Open(e.kind()));
        }
    };
    let is_device = match file.metadata() {
        Ok(meta) => meta.file_type().is_char_device(),
        Err(e) => {
            buf.fill(0);
            return Err(Error::Read(e.kind()));
        }
    };
    if !is_device {
        buf.fill(0);
        return Err(Error::NotADevice);
    }
    fill_from(&mut file, buf)
}

/// Reads exactly `buf.len()` bytes from `source`, in order, each byte once; or fails with `buf` zeroed.
#[cfg(any(unix, test))]
fn fill_from<R: Read>(source: &mut R, buf: &mut [u8]) -> Result<(), Error> {
    match read_all(source, buf) {
        Ok(()) => Ok(()),
        Err(e) => {
            buf.fill(0);
            Err(e)
        }
    }
}

/// The loop: invariant `filled <= buf.len()`, and `buf[..filled]` is what the source gave, in order.
#[cfg(any(unix, test))]
fn read_all<R: Read>(source: &mut R, buf: &mut [u8]) -> Result<(), Error> {
    let mut filled = 0;
    while filled < buf.len() {
        let room = buf.len() - filled;
        match source.read(&mut buf[filled..]) {
            Ok(0) => return Err(Error::EndOfFile),
            Ok(n) if n > room => return Err(Error::Read(ErrorKind::InvalidData)),
            Ok(n) => filled += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(Error::Read(e.kind())),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    /// What a reader does at one call.
    enum Step {
        /// Gives up to this many bytes of its counter (1, 2, 3, ...).
        Give(usize),
        /// Fails, leaving the buffer as it was.
        Fail(ErrorKind),
        /// Writes 9 bytes of 0xEE into the buffer, then fails: a read that spoils the buffer and says so.
        Spoil(ErrorKind),
        /// Writes bytes and claims to have read this many, which may be more than there is room for.
        Claim(usize),
        /// The end of the file.
        End,
    }

    /// A reader that follows a script; after the script, the end of the file.
    struct Script {
        steps: Vec<Step>,
        next: usize,
        counter: u8,
        calls: usize,
    }

    impl Script {
        fn new(steps: Vec<Step>) -> Script {
            Script { steps, next: 0, counter: 0, calls: 0 }
        }

        fn write(&mut self, out: &mut [u8], n: usize) {
            let n = n.min(out.len());
            for b in &mut out[..n] {
                self.counter = self.counter.wrapping_add(1);
                *b = self.counter;
            }
        }
    }

    impl Read for Script {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            self.calls += 1;
            let step = self.steps.get(self.next);
            self.next += 1;
            match step {
                Some(&Step::Give(n)) => {
                    let n = n.min(out.len());
                    self.write(out, n);
                    Ok(n)
                }
                Some(&Step::Fail(kind)) => Err(io::Error::from(kind)),
                Some(&Step::Spoil(kind)) => {
                    out[..9].fill(0xEE);
                    Err(io::Error::from(kind))
                }
                Some(&Step::Claim(n)) => {
                    self.write(out, n);
                    Ok(n)
                }
                Some(&Step::End) | None => Ok(0),
            }
        }
    }

    /// The bytes 1, 2, ..., n: what a `Script` gives.
    fn counted(n: usize) -> Vec<u8> {
        (1..=n).map(|i| i as u8).collect()
    }

    #[test]
    fn short_reads_are_joined_in_order_and_each_byte_comes_once() {
        // One byte at a time, then sizes that do not divide the buffer, then more than is left.
        let mut buf = [0xAAu8; 40];
        let mut source = Script::new(vec![
            Step::Give(1), Step::Give(1), Step::Give(7), Step::Give(3), Step::Give(100),
        ]);
        assert_eq!(fill_from(&mut source, &mut buf), Ok(()));
        assert_eq!(buf.to_vec(), counted(40));
        // 1 + 1 + 7 + 3 + 28: the fifth read was cut to the room that was left, and it was the last.
        assert_eq!(source.calls, 5);
        // The source is not read again once the buffer is full.
        let mut source = Script::new(vec![Step::Give(10), Step::Give(10)]);
        let mut buf = [0u8; 20];
        assert_eq!(fill_from(&mut source, &mut buf), Ok(()));
        assert_eq!(source.calls, 2);
        assert_eq!(buf.to_vec(), counted(20));
    }

    #[test]
    fn a_whole_buffer_in_one_read_and_an_empty_buffer_in_none() {
        let mut buf = [0u8; 33];
        let mut source = Script::new(vec![Step::Give(33)]);
        assert_eq!(fill_from(&mut source, &mut buf), Ok(()));
        assert_eq!(buf.to_vec(), counted(33));
        // Exactly the room is not a lie.
        let mut source = Script::new(vec![Step::Claim(16)]);
        assert_eq!(fill_from(&mut source, &mut [0u8; 16]), Ok(()));
        // An empty buffer needs no read: this source would fail it.
        let mut source = Script::new(vec![Step::Fail(ErrorKind::Other)]);
        assert_eq!(fill_from(&mut source, &mut []), Ok(()));
        assert_eq!(source.calls, 0);
    }

    #[test]
    fn an_interrupted_read_is_tried_again() {
        let mut buf = [0u8; 8];
        let mut source = Script::new(vec![
            Step::Fail(ErrorKind::Interrupted), Step::Fail(ErrorKind::Interrupted), Step::Give(8),
        ]);
        assert_eq!(fill_from(&mut source, &mut buf), Ok(()));
        assert_eq!(buf.to_vec(), counted(8));
        assert_eq!(source.calls, 3);
    }

    #[test]
    fn end_of_file_is_an_error_not_a_short_fill() {
        // Nothing, one byte, some, all but one: every one is an error.
        for given in [0usize, 1, 5, 15] {
            let mut steps = Vec::new();
            if given > 0 {
                steps.push(Step::Give(given));
            }
            steps.push(Step::End);
            let mut source = Script::new(steps);
            assert_eq!(fill_from(&mut source, &mut [0xAAu8; 16]), Err(Error::EndOfFile), "after {given} bytes");
        }
        // A real file that has ended: /dev/null reads zero bytes.
        #[cfg(unix)]
        assert_eq!(fill_from_path(std::path::Path::new("/dev/null"), &mut [0xAAu8; 16]), Err(Error::EndOfFile));
    }

    #[test]
    fn a_read_error_is_reported_with_its_kind() {
        let kinds = [ErrorKind::Other, ErrorKind::PermissionDenied, ErrorKind::WouldBlock, ErrorKind::UnexpectedEof];
        for kind in kinds {
            let mut source = Script::new(vec![Step::Fail(kind)]);
            assert_eq!(fill_from(&mut source, &mut [0xAAu8; 16]), Err(Error::Read(kind)));
        }
    }

    #[test]
    fn a_reader_that_claims_more_than_the_room_is_refused() {
        // One byte too many is already a lie; so is a great many.
        for claim in [17usize, 18, 1000] {
            let mut source = Script::new(vec![Step::Claim(claim)]);
            assert_eq!(
                fill_from(&mut source, &mut [0xAAu8; 16]),
                Err(Error::Read(ErrorKind::InvalidData)),
                "a claim of {claim}"
            );
        }
        // The room is what is left, not the whole buffer: 4 bytes are in, 12 fit, 13 is a lie.
        let mut source = Script::new(vec![Step::Give(4), Step::Claim(13)]);
        assert_eq!(fill_from(&mut source, &mut [0xAAu8; 16]), Err(Error::Read(ErrorKind::InvalidData)));
    }

    #[test]
    fn a_failed_fill_leaves_no_random_bytes_behind() {
        let failures = [
            vec![Step::Spoil(ErrorKind::Other)],
            vec![Step::Claim(100)],
        ];
        for steps in failures {
            let mut buf = [0xAAu8; 16];
            assert!(fill_from(&mut Script::new(steps), &mut buf).is_err());
            assert_eq!(buf, [0u8; 16], "what the reader wrote before it failed must not stay");
        }
    }

    #[test]
    fn errors_say_what_happened() {
        assert_eq!(Error::Unsupported.to_string(), "this system has no source of random bytes here");
        assert_eq!(Error::NotADevice.to_string(), "the random device is not a character device");
        assert_eq!(Error::EndOfFile.to_string(), "the source of random bytes ended early");
        assert!(Error::Open(ErrorKind::NotFound).to_string().starts_with("cannot open the random device: "));
        assert!(Error::Read(ErrorKind::Other).to_string().starts_with("cannot read random bytes: "));
    }

    /// A file of this process in the temp folder, removed when the guard drops.
    #[cfg(unix)]
    struct Temp(std::path::PathBuf);

    #[cfg(unix)]
    impl Temp {
        fn new(name: &str, content: &[u8]) -> Temp {
            let path = std::env::temp_dir().join(format!("crypto-random-{}-{name}", std::process::id()));
            std::fs::write(&path, content).unwrap();
            Temp(path)
        }
    }

    #[cfg(unix)]
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_character_device_is_read_into_every_byte() {
        // /dev/zero is a character device that gives zeros: it must be read, every byte written.
        let mut buf = [0xAAu8; 100];
        assert_eq!(fill_from_path(std::path::Path::new("/dev/zero"), &mut buf), Ok(()));
        assert_eq!(buf, [0u8; 100]);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_is_not_a_device_is_refused_and_not_read() {
        let file = Temp::new("regular", &[0x5Au8; 64]);
        let mut buf = [0xAAu8; 32];
        assert_eq!(fill_from_path(&file.0, &mut buf), Err(Error::NotADevice));
        assert_eq!(buf, [0u8; 32], "the file's bytes must not be in the buffer");
        let mut buf = [0xAAu8; 8];
        assert_eq!(fill_from_path(std::path::Path::new("/"), &mut buf), Err(Error::NotADevice));
        assert_eq!(buf, [0u8; 8]);
    }

    #[cfg(unix)]
    #[test]
    fn a_missing_device_is_an_open_error() {
        let mut buf = [0xAAu8; 8];
        let path = std::env::temp_dir().join("crypto-random-there-is-no-such-file");
        assert_eq!(fill_from_path(&path, &mut buf), Err(Error::Open(ErrorKind::NotFound)));
        assert_eq!(buf, [0u8; 8]);
    }

    #[test]
    fn the_windows_call_is_made_once_not_for_nothing_and_a_no_leaves_zeros() {
        // A call that fills the buffer with 7s and says yes: once, for the whole buffer.
        let mut calls = 0;
        let mut buf = [0xAAu8; 40];
        let result = fill_with(|b| { calls += 1; b.fill(7); true }, &mut buf);
        assert_eq!((result, calls, buf), (Ok(()), 1, [7u8; 40]));
        // An empty buffer needs no call: this one would fail it.
        let mut calls = 0;
        assert_eq!(fill_with(|_| { calls += 1; false }, &mut []), Ok(()));
        assert_eq!(calls, 0);
        // A call that spoils the buffer and says no: an error, nothing of the call is left, one call only.
        let mut calls = 0;
        let mut buf = [0xAAu8; 16];
        let result = fill_with(|b| { calls += 1; b.fill(0xEE); false }, &mut buf);
        assert_eq!((result, calls, buf), (Err(Error::Read(ErrorKind::Other)), 1, [0u8; 16]));
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn the_real_source_gives_fresh_bytes_for_every_size_and_past_one_read_of_the_kernel() {
        for len in [0usize, 1, 2, 31, 32, 33, 255, 256, 257, 4095, 4096, 4097, 70_000] {
            let mut buf = vec![0u8; len];
            assert_eq!(fill(&mut buf), Ok(()));
            // Every 16 or more bytes must hold a nonzero byte (a false alarm: chance 2^-128 each).
            for piece in buf.chunks(4096).filter(|p| p.len() >= 16) {
                assert!(piece.iter().any(|&b| b != 0), "a piece of a {len}-byte fill was left empty");
            }
            // The very end, so that a fill that stops short is seen at once.
            let tail = &buf[len.saturating_sub(16)..];
            assert!(len < 16 || tail.iter().any(|&b| b != 0), "the end of {len} bytes was not written");
        }
        // Two fills differ, and arrays work.
        let a: [u8; 32] = array().unwrap();
        let b: [u8; 32] = array().unwrap();
        assert_ne!(a, b, "two 32-byte fills were equal (chance 2^-256)");
        assert_ne!(a, [0u8; 32]);
        assert_eq!(array::<0>(), Ok([0u8; 0]));
        // On Unix, random(4): one read gives at most 32 MB, so 33 MiB takes at least two reads.
        let len = 33 << 20;
        let mut buf = vec![0u8; len];
        assert_eq!(fill(&mut buf), Ok(()));
        let tail = &buf[len - (1 << 20)..];
        assert!(tail.chunks(4096).all(|p| p.iter().any(|&b| b != 0)), "the end was not written");
        // About half of the bits of the last MiB are ones: 4,194,304 of 8,388,608, with a standard
        // deviation of 1,448. Allowed: 6 deviations (a false alarm: 2 in a billion). This finds a
        // source that is broken in an obvious way (zeros, a pattern of ones), nothing finer.
        let ones: u64 = tail.iter().map(|b| u64::from(b.count_ones())).sum();
        assert!(ones.abs_diff(4_194_304) < 8_700, "{ones} one bits in a MiB");
    }

    #[cfg(not(any(unix, windows)))]
    #[test]
    fn without_a_source_it_fails_and_leaves_zeros() {
        let mut buf = [0xAAu8; 16];
        assert_eq!(fill(&mut buf), Err(Error::Unsupported));
        assert_eq!(buf, [0u8; 16]);
        assert_eq!(array::<4>(), Err(Error::Unsupported));
    }
}
