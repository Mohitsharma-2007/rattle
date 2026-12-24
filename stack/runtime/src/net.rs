//! Non-blocking TCP: a listener that accepts and streams that read and
//! write without blocking the thread, each waiting in the reactor.
//!
//! Owns: retrying an operation that would block once its socket is ready,
//! and connecting. Never absorbs: protocols on top of the bytes. Connecting
//! (name lookup and the handshake) runs on a helper thread, as the
//! standard library connects only by blocking; it wakes the task when done.

use std::future::Future;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, ToSocketAddrs};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use crate::executor::{current, with_current};
use crate::reactor::{Interest, Raw};

#[cfg(unix)]
fn raw(socket: &impl std::os::fd::AsRawFd) -> Raw {
    socket.as_raw_fd()
}

#[cfg(windows)]
fn raw(socket: &impl std::os::windows::io::AsRawSocket) -> Raw {
    socket.as_raw_socket()
}

/// Ends once `fd` is ready for `interest` (or the wait is woken another
/// way). Dropped, it is forgotten.
struct Ready {
    fd: Raw,
    interest: Interest,
    key: Option<u64>,
}

impl Future for Ready {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.key.is_some() {
            self.forget();
            return Poll::Ready(());
        }
        let (fd, interest) = (self.fd, self.interest);
        let key = current("a socket", |core| core.reactor.borrow_mut().register(fd, interest, cx.waker().clone()));
        self.key = Some(key);
        Poll::Pending
    }
}

impl Ready {
    fn forget(&mut self) {
        if let Some(key) = self.key.take() {
            with_current(|core| core.reactor.borrow_mut().forget(key));
        }
    }
}

impl Drop for Ready {
    fn drop(&mut self) {
        self.forget();
    }
}

/// Runs `op` until it does not block, waiting for `interest` between tries.
async fn retry<T>(fd: Raw, interest: Interest, mut op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    loop {
        match op() {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                Ready { fd, interest, key: None }.await;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            result => return result,
        }
    }
}

/// Sockets the reactor waits on, for tests that check a dropped wait leaves
/// nothing behind.
pub fn pending() -> usize {
    current("net::pending", |core| core.reactor.borrow().len())
}

/// A listening socket. A clone is the same handle, for a program whose threads all take connections from one
/// socket; the socket is closed when the last clone is dropped. It is not a second handle to the socket as
/// `try_clone` of `std` makes one: on Windows an `accept` through one handle can block for ever when another takes
/// the connection first, although both are non-blocking.
#[derive(Clone)]
pub struct TcpListener {
    inner: Arc<std::net::TcpListener>,
}

impl TcpListener {
    /// Binds now; binding does not block.
    pub fn bind(address: impl ToSocketAddrs) -> io::Result<TcpListener> {
        let inner = std::net::TcpListener::bind(address)?;
        inner.set_nonblocking(true)?;
        Ok(TcpListener { inner: Arc::new(inner) })
    }

    /// Takes a listener that `std` made and makes it non-blocking.
    pub fn from_std(inner: std::net::TcpListener) -> io::Result<TcpListener> {
        inner.set_nonblocking(true)?;
        Ok(TcpListener { inner: Arc::new(inner) })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.inner.local_addr()
    }

    pub(crate) fn handle(&self) -> Raw {
        raw(&*self.inner)
    }

    /// The next connection, once one arrives.
    pub async fn accept(&self) -> io::Result<(TcpStream, SocketAddr)> {
        let (stream, peer) = retry(self.handle(), Interest::Read, || self.inner.accept()).await?;
        stream.set_nonblocking(true)?;
        Ok((TcpStream { inner: stream }, peer))
    }
}

pub struct TcpStream {
    inner: std::net::TcpStream,
}

impl TcpStream {
    /// Connects to `address` on a helper thread, so the runtime's thread
    /// never blocks; resolves once connected or refused.
    pub async fn connect(address: impl ToSocketAddrs + Send + 'static) -> io::Result<TcpStream> {
        struct Slot {
            result: Option<io::Result<std::net::TcpStream>>,
            waker: Option<Waker>,
        }
        let slot = Arc::new(Mutex::new(Slot { result: None, waker: None }));
        let theirs = Arc::clone(&slot);
        std::thread::Builder::new().name("runtime-connect".into()).spawn(move || {
            let result = std::net::TcpStream::connect(address);
            let waker = {
                let mut slot = theirs.lock().unwrap_or_else(|e| e.into_inner());
                slot.result = Some(result);
                slot.waker.take()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
        })?;
        let stream = std::future::poll_fn(|cx| {
            let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
            match slot.result.take() {
                Some(result) => Poll::Ready(result),
                None => {
                    slot.waker = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        })
        .await?;
        stream.set_nonblocking(true)?;
        Ok(TcpStream { inner: stream })
    }

    /// Takes a connection that `std` made and makes it non-blocking.
    pub fn from_std(inner: std::net::TcpStream) -> io::Result<TcpStream> {
        inner.set_nonblocking(true)?;
        Ok(TcpStream { inner })
    }

    /// Gives the connection back to `std`, blocking again, as `std` makes it.
    pub fn into_std(self) -> io::Result<std::net::TcpStream> {
        self.inner.set_nonblocking(false)?;
        Ok(self.inner)
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.inner.local_addr()
    }

    pub fn peer_addr(&self) -> io::Result<SocketAddr> {
        self.inner.peer_addr()
    }

    /// Reads what has arrived, waiting until something has; `Ok(0)` at
    /// the end of the stream.
    pub async fn read(&self, buffer: &mut [u8]) -> io::Result<usize> {
        retry(raw(&self.inner), Interest::Read, || (&self.inner).read(buffer)).await
    }

    /// Fills `buffer`, or fails with `UnexpectedEof`.
    pub async fn read_exact(&self, mut buffer: &mut [u8]) -> io::Result<()> {
        while !buffer.is_empty() {
            match self.read(buffer).await? {
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                n => buffer = &mut buffer[n..],
            }
        }
        Ok(())
    }

    /// Reads until the end of the stream.
    pub async fn read_to_end(&self, out: &mut Vec<u8>) -> io::Result<usize> {
        let start = out.len();
        let mut buffer = [0; 8192];
        loop {
            match self.read(&mut buffer).await? {
                0 => return Ok(out.len() - start),
                n => out.extend_from_slice(&buffer[..n]),
            }
        }
    }

    /// Writes what the socket takes now, waiting until it takes something.
    pub async fn write(&self, bytes: &[u8]) -> io::Result<usize> {
        retry(raw(&self.inner), Interest::Write, || (&self.inner).write(bytes)).await
    }

    /// Writes all of `bytes`.
    pub async fn write_all(&self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            match self.write(bytes).await? {
                0 => return Err(io::ErrorKind::WriteZero.into()),
                n => bytes = &bytes[n..],
            }
        }
        Ok(())
    }

    /// Shuts down reading, writing or both; does not block.
    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        self.inner.shutdown(how)
    }
}
