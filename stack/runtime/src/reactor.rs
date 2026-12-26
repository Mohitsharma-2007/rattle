//! The reactor: one wait for the next timer, a ready socket or a wake from
//! another thread.
//!
//! Owns: the sockets tasks wait on, the wake pipe and the `poll(2)` call
//! (`WSAPoll` on Windows), the crate's only `unsafe`. Never absorbs:
//! reading or writing, which stays in `net`, or which task runs next, which
//! stays in `executor`. On a system that is neither Unix nor Windows there
//! are no sockets to wait on: the wait sleeps on the thread until a timer
//! is due or a waker unparks it.

use std::task::Waker;
use std::time::Duration;

/// What a socket is waited on for.
#[cfg(any(unix, windows))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Interest {
    Read,
    Write,
}

#[cfg(unix)]
mod sys {
    use std::io::{self, Read, Write};
    use std::os::fd::{AsRawFd, RawFd};
    use std::os::unix::net::UnixStream;

    /// What `net` hands the reactor to wait on: a file descriptor.
    pub(crate) type Raw = RawFd;
    use std::sync::atomic::{AtomicBool, Ordering};

    pub(crate) const POLLIN: i16 = 0x1;
    pub(crate) const POLLOUT: i16 = 0x4;

    /// `struct pollfd`, the same on Linux and macOS.
    #[repr(C)]
    pub(crate) struct PollFd {
        pub(crate) fd: i32,
        pub(crate) events: i16,
        pub(crate) revents: i16,
    }

    #[cfg(any(all(target_os = "linux", not(target_env = "")), target_os = "android"))]
    type Count = std::os::raw::c_ulong;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    type Count = std::os::raw::c_uint;

    #[cfg(not(all(target_os = "linux", target_env = "")))]
    unsafe extern "C" {
        fn poll(fds: *mut PollFd, count: Count, timeout_ms: i32) -> i32;
    }

    /// Waits until one of `fds` is ready or `timeout_ms` passes (-1: no
    /// limit). An interrupted wait returns as if it timed out.
    #[cfg(not(all(target_os = "linux", target_env = "")))]
    pub(crate) fn wait(fds: &mut [PollFd], timeout_ms: i32) -> io::Result<()> {
        let count = Count::try_from(fds.len()).map_err(|_| io::Error::other("too many sockets"))?;
        // SAFETY: `fds` is a live, exclusively borrowed slice of `count`
        // `#[repr(C)]` pollfd records, which poll(2) reads and whose
        // `revents` it writes, and nothing else; it keeps no pointer.
        let result = unsafe { poll(fds.as_mut_ptr(), count, timeout_ms) };
        if result < 0 {
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
        Ok(())
    }

    /// The same under Rattle, the one Linux build whose `target_env` is empty. It links no C library, so the call is
    /// that of its `std`, which takes the records as bytes.
    #[cfg(all(target_os = "linux", target_env = ""))]
    pub(crate) fn wait(fds: &mut [PollFd], timeout_ms: i32) -> io::Result<()> {
        const INTERRUPTED: isize = -4;
        let count = u32::try_from(fds.len()).map_err(|_| io::Error::other("too many sockets"))?;
        let mut records: Vec<u8> = Vec::with_capacity(fds.len() * 8);
        for entry in fds.iter() {
            records.extend_from_slice(&entry.fd.to_ne_bytes());
            records.extend_from_slice(&entry.events.to_ne_bytes());
            records.extend_from_slice(&[0, 0]);
        }
        let result = std::os::linux::poll(&mut records, count, timeout_ms as u32);
        if result < 0 {
            return if result == INTERRUPTED { Ok(()) } else { Err(io::Error::from_raw_os_error(-result as i32)) };
        }
        for (entry, record) in fds.iter_mut().zip(records.chunks_exact(8)) {
            entry.revents = i16::from_ne_bytes([record[6], record[7]]);
        }
        Ok(())
    }

    /// A pipe a waker on any thread writes a byte to, so a waiting poll(2)
    /// returns. Only while the runtime waits, so most wakes write nothing.
    pub(crate) struct Notify {
        read: UnixStream,
        write: UnixStream,
        waiting: AtomicBool,
    }

    impl Notify {
        pub(crate) fn new() -> io::Result<Notify> {
            let (read, write) = UnixStream::pair()?;
            read.set_nonblocking(true)?;
            write.set_nonblocking(true)?;
            Ok(Notify { read, write, waiting: AtomicBool::new(false) })
        }

        pub(crate) fn wake(&self) {
            if self.waiting.swap(false, Ordering::SeqCst) {
                // A full pipe already holds a wake.
                let _ = (&self.write).write(&[1]);
            }
        }

        pub(crate) fn fd(&self) -> Raw {
            self.read.as_raw_fd()
        }

        /// Called before the executor last looks at its ready queue: a
        /// waker that pushes after that look sees `waiting` and writes.
        pub(crate) fn start_waiting(&self) {
            self.waiting.store(true, Ordering::SeqCst);
        }

        pub(crate) fn stop_waiting(&self) {
            self.waiting.store(false, Ordering::SeqCst);
            let mut buffer = [0; 64];
            while matches!((&self.read).read(&mut buffer), Ok(n) if n > 0) {}
        }
    }
}

#[cfg(windows)]
mod sys {
    //! `WSAPoll` (Microsoft: win32/api/winsock2/nf-winsock2-wsapoll), the same wait as `poll(2)` for sockets.
    use std::io::{self, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::os::windows::io::{AsRawSocket, RawSocket};
    use std::sync::atomic::{AtomicBool, Ordering};

    /// What `net` hands the reactor to wait on: a socket handle.
    pub(crate) type Raw = RawSocket;

    // `WSAPOLLFD` events (winsock2.h). `POLLIN` of Unix is the two bits `POLLRDNORM | POLLRDBAND`; `POLLWRNORM`
    // is what a plain write waits for. `POLLERR`, `POLLHUP` and `POLLNVAL` come only in `revents`.
    pub(crate) const POLLIN: i16 = 0x0100;
    pub(crate) const POLLOUT: i16 = 0x0010;

    /// `WSAPOLLFD`: a `SOCKET` (a pointer-sized number, not an `i32`), then the two sets of events.
    #[repr(C)]
    pub(crate) struct PollFd {
        pub(crate) fd: usize,
        pub(crate) events: i16,
        pub(crate) revents: i16,
    }

    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn WSAPoll(fds: *mut PollFd, count: u32, timeout_ms: i32) -> i32;
    }

    /// Waits until one of `fds` is ready or `timeout_ms` passes (-1: no limit). `fds` is never empty here: the
    /// wake socket is always in it, and the page says that the array must hold a valid socket. A failed call is
    /// an error (`SOCKET_ERROR`), which the caller turns into waking every socket, so each retries and sees why.
    pub(crate) fn wait(fds: &mut [PollFd], timeout_ms: i32) -> io::Result<()> {
        let count = u32::try_from(fds.len()).map_err(|_| io::Error::other("too many sockets"))?;
        // SAFETY: `fds` is a live, exclusively borrowed slice of `count` `#[repr(C)]` `WSAPOLLFD` records,
        // which WSAPoll reads and whose `revents` it writes, and nothing else; it keeps no pointer.
        let result = unsafe { WSAPoll(fds.as_mut_ptr(), count, timeout_ms) };
        if result < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }

    /// Windows has no socket pair, so the wake pair is a loopback TCP connection: a waker writes a byte to one
    /// end while the runtime waits, which makes the other end readable. Only while the runtime waits, so most
    /// wakes write nothing.
    pub(crate) struct Notify {
        read: TcpStream,
        write: TcpStream,
        waiting: AtomicBool,
    }

    impl Notify {
        pub(crate) fn new() -> io::Result<Notify> {
            let listener = TcpListener::bind("127.0.0.1:0")?;
            let write = TcpStream::connect(listener.local_addr()?)?;
            // Another process may connect to the port first: only our own connection is taken.
            let read = loop {
                let (stream, peer) = listener.accept()?;
                if Some(peer) == write.local_addr().ok() {
                    break stream;
                }
            };
            read.set_nonblocking(true)?;
            write.set_nonblocking(true)?;
            write.set_nodelay(true)?;
            Ok(Notify { read, write, waiting: AtomicBool::new(false) })
        }

        pub(crate) fn wake(&self) {
            if !self.waiting.swap(false, Ordering::SeqCst) {
                return;
            }
            // A full buffer already holds a wake.
            let _ = (&self.write).write(&[1]);
        }

        pub(crate) fn fd(&self) -> Raw {
            self.read.as_raw_socket()
        }

        /// Called before the executor last looks at its ready queue: a waker that pushes after that look sees
        /// `waiting` and writes.
        pub(crate) fn start_waiting(&self) {
            self.waiting.store(true, Ordering::SeqCst);
        }

        pub(crate) fn stop_waiting(&self) {
            self.waiting.store(false, Ordering::SeqCst);
            let mut buffer = [0; 64];
            while matches!((&self.read).read(&mut buffer), Ok(n) if n > 0) {}
        }
    }
}

#[cfg(any(unix, windows))]
pub(crate) use sys::{Notify, Raw};

#[cfg(not(any(unix, windows)))]
pub(crate) struct Notify {
    thread: std::thread::Thread,
}

#[cfg(not(any(unix, windows)))]
impl Notify {
    pub(crate) fn new() -> std::io::Result<Notify> {
        Ok(Notify { thread: std::thread::current() })
    }

    pub(crate) fn wake(&self) {
        self.thread.unpark();
    }

    /// A park token already keeps a wake that comes before the wait.
    pub(crate) fn start_waiting(&self) {}
}

#[derive(Default)]
pub(crate) struct Reactor {
    /// One-shot: each is woken once, at the first wait it is ready in.
    #[cfg(any(unix, windows))]
    waiting: Vec<(u64, Raw, Interest, Waker)>,
    #[cfg(any(unix, windows))]
    next_key: u64,
}

impl Reactor {
    /// Wakes `waker` once `fd` is ready for `interest`. The key forgets it.
    #[cfg(any(unix, windows))]
    pub(crate) fn register(&mut self, fd: Raw, interest: Interest, waker: Waker) -> u64 {
        let key = self.next_key;
        self.next_key += 1;
        self.waiting.push((key, fd, interest, waker));
        key
    }

    #[cfg(any(unix, windows))]
    pub(crate) fn forget(&mut self, key: u64) {
        self.waiting.retain(|entry| entry.0 != key);
    }

    /// Sockets waited on, for tests.
    #[cfg(any(unix, windows))]
    pub(crate) fn len(&self) -> usize {
        self.waiting.len()
    }

    pub(crate) fn clear(&mut self) {
        #[cfg(any(unix, windows))]
        self.waiting.clear();
    }

    /// Waits up to `timeout` (`None`: until something happens) and returns
    /// the wakers of the sockets that became ready. A waker from another
    /// thread ends the wait through `notify`.
    #[cfg(any(unix, windows))]
    pub(crate) fn wait(&mut self, timeout: Option<Duration>, notify: &Notify) -> Vec<Waker> {
        use sys::{PollFd, POLLIN, POLLOUT};
        let mut fds: Vec<PollFd> = Vec::with_capacity(self.waiting.len() + 1);
        fds.push(PollFd { fd: notify.fd() as _, events: POLLIN, revents: 0 });
        for &(_, fd, interest, _) in &self.waiting {
            let events = if interest == Interest::Read { POLLIN } else { POLLOUT };
            fds.push(PollFd { fd: fd as _, events, revents: 0 });
        }
        let timeout_ms = milliseconds(timeout);
        // A failed poll(2) wakes every socket: each retries and sees why.
        let failed = sys::wait(&mut fds, timeout_ms).is_err();
        notify.stop_waiting();
        let mut woken = Vec::new();
        let mut index = 0;
        self.waiting.retain_mut(|entry| {
            index += 1;
            // Any of POLLERR, POLLHUP and POLLNVAL counts as ready too.
            if failed || fds[index].revents != 0 {
                woken.push(entry.3.clone());
                false
            } else {
                true
            }
        });
        woken
    }

    #[cfg(not(any(unix, windows)))]
    pub(crate) fn wait(&mut self, timeout: Option<Duration>, _notify: &Notify) -> Vec<Waker> {
        match timeout {
            Some(timeout) if timeout.is_zero() => {}
            Some(timeout) => std::thread::park_timeout(timeout),
            None => std::thread::park(),
        }
        Vec::new()
    }
}

/// A poll(2) timeout: rounded up, so a timer is never woken early and
/// waited on again in a busy loop.
#[cfg(any(unix, windows))]
fn milliseconds(timeout: Option<Duration>) -> i32 {
    match timeout {
        None => -1,
        Some(timeout) => {
            let ms = timeout.as_nanos().div_ceil(1_000_000);
            i32::try_from(ms).unwrap_or(i32::MAX)
        }
    }
}
