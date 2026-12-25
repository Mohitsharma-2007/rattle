//! The async mode of the server (issue #270): many connections on a few threads.
//!
//! Owns: `serve_async` and what it runs: a few event-loop threads, each with a
//! `runtime` executor that waits on every one of its connections with one
//! `poll(2)` and so holds an idle connection as a small task and a socket,
//! not a thread; and a fixed pool of worker threads that run what may block,
//! the handler and the pieces of a streamed answer. Never absorbs: what HTTP
//! decides (the `http` crate), the limits and the answers that `lib.rs`
//! already defines (it shares them), and TLS, which is a `Transport` and so
//! stays with one thread per connection until there is an async transport.
//!
//! Each connection is one task. It waits for a request (a first byte, at most
//! the timeout, or the stop), reads it piece by piece with its deadline, has
//! a worker run the handler, and writes the answer with its deadline, then
//! waits for the next one. The reading and the decisions follow `lib.rs`
//! line by line (`run`, `answer`, `read_chunked`, `send_streamed`), so a
//! request gets the same answer in both modes; the tests of `tests/asynch.rs`
//! ask the same questions of this mode over a socket.
//!
//! A handler that panics gets 500 as before. Handlers run at most `workers`
//! at a time; the rest wait in a queue, so a handler that waits for another
//! request's handler to finish needs more workers than it has waiting.

use crate::{
    closing, ends_at_close, final_answer, parse_more, pull, refusal, sweep, Call, Conn, Drain, DrainPlace, End, Handle, Handler, Patience, Plain,
    Sent, Server, Shared, CONTINUE, DRAIN_TIME, MAX_BODY, MAX_DRAIN, MAX_REQUESTS, MAX_UPGRADED, TIMEOUT,
};
use http::chunked::{self, Decoder};
use http::request::{Framing, Parsed};
use http::response::{Response, LAST_CHUNK};
use http::router::{Found, Router};
use runtime::net::TcpStream;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::Future;
use std::io::{self, ErrorKind, Write};
use std::net::{Shutdown as How, SocketAddr};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

/// How many connections the async mode keeps open at once by default. Each is a task and a socket, so what limits
/// it first is the number of files that the program may open.
pub const MAX_ASYNC_CONNECTIONS: usize = 10_000;

/// How the async mode is sized. The number of threads is fixed from the start: `loops + workers`, whatever the
/// number of connections.
#[derive(Clone, Debug)]
pub struct AsyncConfig {
    /// Event-loop threads, each waiting on its share of the connections. Two keep a second one free while the
    /// first reads or writes; more help on machines with many cores.
    pub loops: usize,
    /// Worker threads that run handlers and the pieces of streamed answers. This is how many requests are handled
    /// at the same time; the others wait their turn.
    pub workers: usize,
    /// How many connections may be open at once, not counting switched ones (`MAX_UPGRADED`). One more gets 503.
    pub max_connections: usize,
    /// The `TIMEOUT` of this server: one request to arrive, one answer (or piece) to be taken, an idle
    /// connection to be closed.
    pub timeout: Duration,
    /// A prefix for the names of the threads (`NAME-loop0`, `NAME-work3`, `NAME-switch`), which a debugger or
    /// `top -H` shows. Keep it short: Linux shows 15 characters.
    pub name: String,
}

impl Default for AsyncConfig {
    fn default() -> AsyncConfig {
        AsyncConfig { loops: 2, workers: 8, max_connections: MAX_ASYNC_CONNECTIONS, timeout: TIMEOUT, name: "server".to_owned() }
    }
}

impl AsyncConfig {
    fn check(&self) -> io::Result<()> {
        let bad = |what: &str| Err(io::Error::new(ErrorKind::InvalidInput, format!("AsyncConfig: {what}")));
        match () {
            _ if self.loops == 0 => bad("loops is 0"),
            _ if self.workers == 0 => bad("workers is 0"),
            _ if self.max_connections == 0 => bad("max_connections is 0"),
            _ if self.timeout.is_zero() => bad("timeout is 0"),
            _ => Ok(()),
        }
    }
}

/// Serves `router` on `listener` with the async mode and its defaults, until the listener is broken for good. A
/// program that wants to stop it cleanly uses `Server::serve_async`.
pub fn serve_async(listener: std::net::TcpListener, router: Router<Handler>) -> io::Result<()> {
    Server::new(listener)?.serve_async(router, AsyncConfig::default())
}

impl Server<Plain> {
    /// Serves `router` like `serve`, but on the threads of `config`: the connections are waited on by a few
    /// event loops, not by a thread each. Ends as `serve` does, and `Stopper::stop` works the same way, except
    /// that a connection that waits for a request is closed at once, not within `IDLE_TICK`.
    ///
    /// Plain HTTP only: a `Transport` sets a connection up by blocking calls on its own thread, so another
    /// transport is served with `serve`.
    pub fn serve_async(self, router: Router<Handler>, config: AsyncConfig) -> io::Result<()> {
        self.serve_async_with(router, config, Patience { wait: crate::ACCEPT_WAIT, failures: crate::ACCEPT_FAILURES })
    }

    pub(crate) fn serve_async_with(self, router: Router<Handler>, config: AsyncConfig, patience: Patience) -> io::Result<()> {
        config.check()?;
        let Server { listener, shared, transport: _ } = self;
        // One socket and one handle to it for every loop (on Windows a second handle can block a loop for ever, see
        // `runtime::net::TcpListener`): each takes what comes, and the system hands a connection to one of them.
        let listener = runtime::net::TcpListener::from_std(listener)?;
        let ctx = Arc::new(Ctx {
            router: Arc::new(router),
            shared: Arc::clone(&shared),
            workers: Workers::default(),
            accepting: AtomicUsize::new(config.loops),
            loops: AtomicUsize::new(config.loops),
            fatal: Mutex::new(None),
            patience,
            config,
        });
        // Before the first loop starts, so that a `stop` finds the gates of all of them or of none.
        let gates: Vec<_> = (0..ctx.config.loops).map(|_| Arc::new(Gate::new())).collect();
        shared.acceptors.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone_from(&gates);
        let mut loops = Vec::new();
        let started = start_threads(&ctx, listener, gates, &mut loops);
        if let Err(error) = started {
            // Whatever started is stopped again, and the server is not left half running.
            shared.stopping.store(true, Ordering::SeqCst);
            for gate in shared.acceptors.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter() {
                gate.nudge();
            }
            for thread in loops {
                let _ = thread.join();
            }
            ctx.workers.close();
            shared.state().accepting = false;
            shared.changed.notify_all();
            return Err(error);
        }
        let mut state = shared.state();
        while state.accepting {
            state = shared.changed.wait(state).unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        drop(state);
        if let Some(error) = ctx.fatal.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take() {
            // The listener is broken: the connections that are open end by themselves.
            return Err(error);
        }
        let mut state = shared.state();
        while state.report.is_none() {
            state = shared.changed.wait(state).unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        drop(state);
        for thread in loops {
            let _ = thread.join();
        }
        shared.acceptors.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clear();
        Ok(())
    }
}

fn start_threads(
    ctx: &Arc<Ctx>,
    listener: runtime::net::TcpListener,
    gates: Vec<Arc<Gate>>,
    loops: &mut Vec<std::thread::JoinHandle<()>>,
) -> io::Result<()> {
    for index in 0..ctx.config.workers {
        let ours = Arc::clone(ctx);
        // (A worker is not joined: it may be in a handler that never ends, and `serve` need not wait for it.)
        start(ctx, format!("{}-work{index}", ctx.config.name), move || ours.workers.run())?;
    }
    // (The last loop gets the listener itself, so that it is closed when the loops have dropped theirs.)
    let listeners = vec![listener; gates.len()];
    for (index, (listener, gate)) in listeners.into_iter().zip(gates).enumerate() {
        let ours = Arc::clone(ctx);
        loops.push(start(ctx, format!("{}-loop{index}", ctx.config.name), move || run_loop(ours, listener, gate))?);
    }
    Ok(())
}

/// Counts a thread in `Stopper::async_threads` for as long as it lives.
struct ThreadCount(Arc<Shared>);

impl ThreadCount {
    fn new(shared: &Arc<Shared>) -> ThreadCount {
        shared.threads.fetch_add(1, Ordering::SeqCst);
        ThreadCount(Arc::clone(shared))
    }
}

impl Drop for ThreadCount {
    fn drop(&mut self) {
        self.0.threads.fetch_sub(1, Ordering::SeqCst);
    }
}

fn start(ctx: &Ctx, name: String, job: impl FnOnce() + Send + 'static) -> io::Result<std::thread::JoinHandle<()>> {
    let count = ThreadCount::new(&ctx.shared);
    std::thread::Builder::new().name(name).spawn(move || {
        let _count = count;
        job();
    })
}

/// What every loop, worker and connection of one `serve_async` shares.
struct Ctx {
    router: Arc<Router<Handler>>,
    shared: Arc<Shared>,
    workers: Workers,
    /// Loops whose accept task has not ended, and loops that have not ended (from the start, one that is not running
    /// yet as well).
    accepting: AtomicUsize,
    loops: AtomicUsize,
    /// The first error that ended an accept task for good.
    fatal: Mutex<Option<io::Error>>,
    patience: Patience,
    config: AsyncConfig,
}

impl Ctx {
    fn fail(&self, error: io::Error) {
        self.fatal.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get_or_insert(error);
    }

    /// One loop's accept task is over and its listener closed; the last one tells `serve` and `stop`.
    fn accept_ended(&self, ended: &AtomicBool) {
        if ended.swap(true, Ordering::SeqCst) {
            return;
        }
        if self.accepting.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.shared.state().accepting = false;
            self.shared.changed.notify_all();
        }
    }
}

/// How `stop` and the connection's own task reach each other: a flag for a cut, and the waker of the task, which
/// is woken from any thread when there is something to look at.
pub(crate) struct Gate {
    cut: AtomicBool,
    waker: Mutex<Option<Waker>>,
    /// Once a `101` has handed the socket over, there is no task: a cut shuts this down.
    socket: Mutex<Option<std::net::TcpStream>>,
}

impl Gate {
    pub(crate) fn new() -> Gate {
        Gate { cut: AtomicBool::new(false), waker: Mutex::new(None), socket: Mutex::new(None) }
    }

    fn register(&self, waker: &Waker) {
        let mut slot = self.waker.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if !slot.as_ref().is_some_and(|kept| kept.will_wake(waker)) {
            *slot = Some(waker.clone());
        }
    }

    /// Wakes the task to look at the stop flag.
    pub(crate) fn nudge(&self) {
        let waker = self.waker.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Ends the connection now: its task gives it up at its next look, and a socket that a `101` took is shut down.
    pub(crate) fn cut(&self) {
        self.cut.store(true, Ordering::SeqCst);
        if let Some(socket) = &*self.socket.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) {
            let _ = socket.shutdown(How::Both);
        }
        self.nudge();
    }

    fn is_cut(&self) -> bool {
        self.cut.load(Ordering::SeqCst)
    }
}

/// Why a wait ended without its result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    Timeout,
    Cut,
    Stopping,
}

/// `fut`'s output, unless the connection is cut, `until` passes, or (when `stopping` is given) the server is
/// stopping, first.
async fn guarded<T>(gate: &Gate, stopping: Option<&AtomicBool>, until: Option<Instant>, fut: impl Future<Output = T>) -> Result<T, Stop> {
    let mut fut = std::pin::pin!(fut);
    let mut timer = until.map(runtime::sleep_until);
    std::future::poll_fn(move |cx| {
        // The waker first, then the flags: a cut that comes in between has set its flag before it wakes.
        gate.register(cx.waker());
        if gate.is_cut() {
            return Poll::Ready(Err(Stop::Cut));
        }
        if let Poll::Ready(output) = fut.as_mut().poll(cx) {
            return Poll::Ready(Ok(output));
        }
        if stopping.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
            return Poll::Ready(Err(Stop::Stopping));
        }
        if let Some(timer) = &mut timer {
            if std::pin::Pin::new(timer).poll(cx).is_ready() {
                return Poll::Ready(Err(Stop::Timeout));
            }
        }
        Poll::Pending
    })
    .await
}

type Job = Box<dyn FnOnce() + Send>;

/// The worker threads' queue.
#[derive(Default)]
struct Workers {
    queue: Mutex<(VecDeque<Job>, bool)>,
    ready: Condvar,
}

impl Workers {
    fn submit(&self, job: Job) {
        let mut queue = self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if !queue.1 {
            queue.0.push_back(job);
            self.ready.notify_one();
        }
    }

    /// No more jobs: what is queued is dropped, and each worker ends when it has finished its job.
    fn close(&self) {
        let mut queue = self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        queue.1 = true;
        queue.0.clear();
        self.ready.notify_all();
    }

    fn run(&self) {
        loop {
            let job = {
                let mut queue = self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                loop {
                    if let Some(job) = queue.0.pop_front() {
                        break Some(job);
                    }
                    if queue.1 {
                        break None;
                    }
                    queue = self.ready.wait(queue).unwrap_or_else(|poisoned| poisoned.into_inner());
                }
            };
            match job {
                Some(job) => job(),
                None => return,
            }
        }
    }
}

/// Runs `job` on a worker and waits for it without holding the event loop. `None` when it panicked.
async fn blocking<T: Send + 'static>(workers: &Workers, job: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    struct Slot<T> {
        output: Option<Option<T>>,
        waker: Option<Waker>,
    }
    let slot = Arc::new(Mutex::new(Slot { output: None, waker: None }));
    let theirs = Arc::clone(&slot);
    workers.submit(Box::new(move || {
        let output = catch_unwind(AssertUnwindSafe(job)).ok();
        let waker = {
            let mut slot = theirs.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            slot.output = Some(output);
            slot.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }));
    std::future::poll_fn(|cx| {
        let mut slot = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match slot.output.take() {
            Some(output) => Poll::Ready(output),
            None => {
                slot.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    })
    .await
}

/// The tasks of one loop that are still running: the loop ends when its last one has.
#[derive(Default)]
struct Live {
    count: Cell<usize>,
    waker: RefCell<Option<Waker>>,
}

struct LiveGuard(Rc<Live>);

impl LiveGuard {
    fn new(live: &Rc<Live>) -> LiveGuard {
        live.count.set(live.count.get() + 1);
        LiveGuard(Rc::clone(live))
    }
}

impl Drop for LiveGuard {
    fn drop(&mut self) {
        self.0.count.set(self.0.count.get() - 1);
        if self.0.count.get() == 0 {
            if let Some(waker) = self.0.waker.borrow_mut().take() {
                waker.wake();
            }
        }
    }
}

async fn drained(live: &Live) {
    std::future::poll_fn(|cx| {
        if live.count.get() == 0 {
            return Poll::Ready(());
        }
        *live.waker.borrow_mut() = Some(cx.waker().clone());
        Poll::Pending
    })
    .await;
}

/// A connection's place in the server's count, given back when it ends (or when its thread does, after a `101`).
struct Booking {
    shared: Arc<Shared>,
    id: u64,
    /// It took one of the places of `MAX_UPGRADED`.
    reserved: bool,
}

impl Drop for Booking {
    fn drop(&mut self) {
        let mut state = self.shared.state();
        state.open -= 1;
        if self.reserved {
            state.switched -= 1;
        }
        let id = self.id;
        state.conns.retain(|conn| conn.id != id);
        drop(state);
        self.shared.changed.notify_all();
    }
}

fn run_loop(ctx: Arc<Ctx>, listener: runtime::net::TcpListener, gate: Arc<Gate>) {
    let ended = Arc::new(AtomicBool::new(false));
    let ran = catch_unwind(AssertUnwindSafe(|| runtime::block_on(loop_main(&ctx, listener, gate, &ended))));
    if ran.is_err() {
        // (The reactor could not be made, say.) Not a reason to leave `serve` waiting.
        ctx.fail(io::Error::other("an event loop failed"));
    }
    ctx.accept_ended(&ended);
    if ctx.loops.fetch_sub(1, Ordering::SeqCst) == 1 {
        ctx.workers.close();
    }
}

async fn loop_main(ctx: &Arc<Ctx>, listener: runtime::net::TcpListener, gate: Arc<Gate>, ended: &AtomicBool) {
    let live = Rc::new(Live::default());
    let result = accept_connections(ctx, &listener, &gate, &live).await;
    // Closed before anyone is told: once the last loop is here, a new connection is refused by the system.
    drop(listener);
    if let Err(error) = result {
        ctx.fail(error);
    }
    ctx.accept_ended(ended);
    drained(&live).await;
}

/// The failure of an accept that the test seam asks for (`Shared::fail_accepts`), or none.
fn injected(shared: &Shared) -> Option<io::Error> {
    #[cfg(test)]
    {
        let left = shared.fail_accepts.load(Ordering::SeqCst);
        if left > 0 && shared.fail_accepts.compare_exchange(left, left - 1, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
            return Some(io::Error::other("no file descriptors left"));
        }
    }
    let _ = shared;
    None
}

/// Turns a connection away with a short answer. (It fits in the empty buffer of a new socket, so one attempt that
/// does not wait is enough, and no slow reader can hold the loop.) The connection is drained by a task of its own,
/// or only swept when `MAX_DRAINS` are being drained already.
fn turn_away(shared: &Arc<Shared>, live: &Rc<Live>, socket: std::net::TcpStream, response: Response) {
    if socket.set_nonblocking(true).is_err() {
        return;
    }
    let _ = (&socket).write(&closing(response).to_bytes());
    let Some(place) = DrainPlace::take(shared) else { return sweep(&socket) };
    let Ok(stream) = TcpStream::from_std(socket) else { return };
    let live = LiveGuard::new(live);
    runtime::spawn(async move {
        let _live = live;
        // (No stop can cut it, since it is not among the open ones; it ends by itself a tick after a stop.)
        drain(&stream, &Gate::new(), &place.0.stopping, Drain::new(DRAIN_TIME, MAX_DRAIN)).await;
    });
}

/// Ends a connection after its last answer, as `Drain` says; a cut ends it at once.
pub(crate) async fn drain(stream: &TcpStream, gate: &Gate, stopping: &AtomicBool, mut drain: Drain) {
    if stream.shutdown(How::Write).is_err() {
        return;
    }
    let mut chunk = vec![0u8; 4096];
    while let Some(wait) = drain.wait(stopping.load(Ordering::SeqCst)) {
        let most = drain.left.min(chunk.len());
        // (A stop that `drain` has seen does not end the wait a second time.)
        let unseen = (!drain.stopping).then_some(stopping);
        match guarded(gate, unseen, Some(Instant::now() + wait), stream.read(&mut chunk[..most])).await {
            Ok(Ok(0) | Err(_)) | Err(Stop::Cut) => return,
            Ok(Ok(n)) => drain.left -= n,
            Err(Stop::Timeout | Stop::Stopping) => {}
        }
    }
}

/// Takes connections until the server stops, as `accept_connections` of `lib.rs` does: a failed accept is tried
/// again after `patience.wait`, and only `patience.failures` of them in a row end the loop, with the last error.
async fn accept_connections(ctx: &Arc<Ctx>, listener: &runtime::net::TcpListener, gate: &Gate, live: &Rc<Live>) -> io::Result<()> {
    let shared = &ctx.shared;
    let mut failed = 0;
    loop {
        let accepting = guarded(gate, Some(&shared.stopping), None, async {
            match injected(shared) {
                Some(error) => Err(error),
                None => listener.accept().await,
            }
        })
        .await;
        let stream = match accepting {
            Err(_) => return Ok(()),
            Ok(Ok((stream, _))) => stream,
            Ok(Err(e)) if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::ConnectionAborted | ErrorKind::ConnectionReset) => continue,
            Ok(Err(e)) => {
                if shared.stopping() {
                    return Ok(());
                }
                failed += 1;
                if failed > ctx.patience.failures {
                    return Err(e);
                }
                if guarded(gate, Some(&shared.stopping), None, runtime::sleep(ctx.patience.wait)).await.is_err() {
                    return Ok(());
                }
                continue;
            }
        };
        failed = 0;
        // Counted under the lock that `stop` also takes, after it has set the flag.
        let mut state = shared.state();
        if shared.stopping() {
            drop(state);
            if let Ok(socket) = stream.into_std() {
                turn_away(shared, live, socket, Response::text(503, "shutting down"));
            }
            return Ok(());
        }
        if state.open.saturating_sub(state.switched) >= ctx.config.max_connections {
            drop(state);
            if let Ok(socket) = stream.into_std() {
                turn_away(shared, live, socket, Response::text(503, "busy"));
            }
            continue;
        }
        let id = state.next;
        state.next += 1;
        state.open += 1;
        let ours = Arc::new(Gate::new());
        state.conns.push(Conn { id, handle: Handle::Task(Arc::clone(&ours)), handshaking: false });
        drop(state);
        let booking = Booking { shared: Arc::clone(shared), id, reserved: false };
        let peer = stream.peer_addr().ok();
        runtime::spawn(connection(Arc::clone(ctx), stream, ours, peer, booking, LiveGuard::new(live)));
    }
}

/// What a connection's task reads and writes through.
struct Io {
    stream: TcpStream,
    gate: Arc<Gate>,
    ctx: Arc<Ctx>,
    peer: Option<SocketAddr>,
}

impl Io {
    /// Reads what has arrived, waiting no longer than `until`: `TimedOut` then, as a stream with a deadline gives.
    async fn read(&self, buffer: &mut [u8], until: Option<Instant>) -> io::Result<usize> {
        match guarded(&self.gate, None, until, self.stream.read(buffer)).await {
            Ok(read) => read,
            Err(Stop::Timeout) => Err(ErrorKind::TimedOut.into()),
            Err(_) => Err(ErrorKind::ConnectionAborted.into()),
        }
    }

    /// Has a worker run `job` and waits for it; the wait ends, and the connection with it, when the connection is
    /// cut. (The job itself cannot be called back: it runs to its end on the worker.) `None`: it panicked.
    async fn worker<T: Send + 'static>(&self, job: impl FnOnce() -> T + Send + 'static) -> io::Result<Option<T>> {
        guarded(&self.gate, None, None, blocking(&self.ctx.workers, job)).await.map_err(|_| ErrorKind::ConnectionAborted.into())
    }

    /// Writes all of `bytes` within the timeout of now, as `put` of `lib.rs` does.
    async fn put(&self, bytes: &[u8]) -> io::Result<()> {
        let until = Instant::now().checked_add(self.ctx.config.timeout);
        match guarded(&self.gate, None, until, self.stream.write_all(bytes)).await {
            Ok(written) => written,
            Err(Stop::Timeout) => Err(ErrorKind::TimedOut.into()),
            Err(_) => Err(ErrorKind::ConnectionAborted.into()),
        }
    }
}

async fn connection(ctx: Arc<Ctx>, stream: TcpStream, gate: Arc<Gate>, peer: Option<SocketAddr>, mut booking: Booking, live: LiveGuard) {
    let io = Io { stream, gate, ctx, peer };
    // A client that hangs up early is its own problem, not ours.
    match run(&io, &mut booking).await {
        Ok(End::Switch(response, early)) => hand_over(io, booking, response, early, &live.0),
        // (It keeps its place meanwhile: the booking is dropped at the end.)
        // (A plain socket has one way to end, so a cut answer ends like a whole one.)
        Ok(End::Answered | End::Cut) => {
            // (A stop wakes this task, so it need not look every tick.)
            let limits = Drain { tick: DRAIN_TIME, ..Drain::new(DRAIN_TIME, MAX_DRAIN) };
            drain(&io.stream, &io.gate, &io.ctx.shared.stopping, limits).await;
        }
        Ok(End::Quiet) | Err(_) => {}
    }
}

/// Gives the socket of a `101` to the code that serves the new protocol, on a thread of its own: that code
/// reads and writes with blocking calls and may take hours, so it is not for an event loop or a worker. The
/// head is written there too. The connection keeps its place in the count until that code returns.
fn hand_over(io: Io, booking: Booking, response: Response, early: Vec<u8>, live: &Rc<Live>) {
    let Io { stream, gate, ctx, .. } = io;
    let Ok(socket) = stream.into_std() else { return };
    // The new protocol waits as long as it likes for the peer; a write still may not hang.
    let _ = socket.set_read_timeout(None);
    let _ = socket.set_write_timeout(Some(ctx.config.timeout));
    let (Ok(cutter), Ok(spare)) = (socket.try_clone(), socket.try_clone()) else { return };
    *gate.socket.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(cutter);
    if gate.is_cut() {
        // A stop came in between: it did not see the socket.
        return;
    }
    let head = response.to_head_bytes();
    let then = response.take_over();
    let count = ThreadCount::new(&ctx.shared);
    let job = move || {
        let _count = count;
        let _booking = booking;
        if (&socket).write_all(&head).is_err() {
            return;
        }
        if let Some(then) = then {
            // A panic there ends this connection, not the count of open ones, which `stop` waits on.
            let _ = catch_unwind(AssertUnwindSafe(move || then(Box::new(socket), early)));
        }
    };
    if switch_thread(&ctx, job).is_err() {
        // No thread to serve it: tell the client, as for a full house. (The job, with the connection's place, is gone.)
        turn_away(&ctx.shared, live, spare, Response::text(503, "busy"));
    }
}

/// Starts the thread of a switched connection, unless the test seam says that there is none.
fn switch_thread(ctx: &Ctx, job: impl FnOnce() + Send + 'static) -> io::Result<()> {
    #[cfg(test)]
    if ctx.shared.fail_switches.load(Ordering::SeqCst) {
        return Err(ErrorKind::WouldBlock.into());
    }
    std::thread::Builder::new().name(format!("{}-switch", ctx.config.name)).spawn(job).map(drop)
}

/// One connection's requests, one after the other, as `run` of `lib.rs`.
async fn run(io: &Io, booking: &mut Booking) -> io::Result<End<Response>> {
    let mut buffer = Vec::new();
    for served in 1..=MAX_REQUESTS {
        let Some(mut answer) = answer(io, &mut buffer).await? else { return Ok(End::Quiet) };
        answer.response = final_answer(answer.response);
        let keep = answer.keep && served < MAX_REQUESTS && !io.ctx.shared.stopping();
        let keep = keep && !ends_at_close(&answer.response, answer.head);
        if answer.response.is_switching() {
            let refusal = match () {
                _ if !keep || answer.head => Response::text(503, "cannot switch protocols now"),
                _ if !reserve(&io.ctx.shared, booking) => Response::text(503, "too many switched connections"),
                _ => return Ok(End::Switch(answer.response, buffer)),
            };
            // A refused switch still answers a `HEAD` with no body.
            let refusal = closing(refusal);
            io.put(&if answer.head { refusal.to_head_bytes() } else { refusal.to_bytes() }).await?;
            return Ok(End::Answered);
        }
        let response = if keep { answer.response } else { closing(answer.response) };
        if response.is_streamed() {
            match send_streamed(io, &response, answer.head).await? {
                Sent::Whole if keep => continue,
                Sent::Whole | Sent::Refused => return Ok(End::Answered),
                Sent::Cut => return Ok(End::Cut),
            }
        }
        io.put(&if answer.head { response.to_head_bytes() } else { response.to_bytes() }).await?;
        if !keep {
            break;
        }
    }
    Ok(End::Answered)
}

/// Takes one of the places of `MAX_UPGRADED`, which the connection's booking gives back.
fn reserve(shared: &Shared, booking: &mut Booking) -> bool {
    let mut state = shared.state();
    let free = state.switched < MAX_UPGRADED;
    if free {
        state.switched += 1;
        booking.reserved = true;
    }
    free
}

struct Answer {
    response: Response,
    head: bool,
    keep: bool,
}

/// Reads one request, leaving what follows it in `buffer`, and has the handler answer it: `answer` of `lib.rs`.
/// None when the client left, or sat idle, between requests, or when the server is stopping.
async fn answer(io: &Io, buffer: &mut Vec<u8>) -> io::Result<Option<Answer>> {
    let end = |response| Ok(Some(Answer { response, head: false, keep: false }));
    let timeout = io.ctx.config.timeout;
    let mut deadline = if buffer.is_empty() { None } else { Instant::now().checked_add(timeout) };
    if buffer.is_empty() {
        // Waiting for the first byte: the stop and the idle timeout end the wait. One byte is read, so that an
        // idle connection holds no buffer.
        let mut first = [0u8; 1];
        let idle_until = Instant::now().checked_add(timeout);
        match guarded(&io.gate, Some(&io.ctx.shared.stopping), idle_until, io.stream.read(&mut first)).await {
            Err(Stop::Timeout | Stop::Stopping) => return Ok(None),
            Err(Stop::Cut) => return Err(ErrorKind::ConnectionAborted.into()),
            Ok(Err(e)) => return Err(e),
            Ok(Ok(0)) => return Ok(None),
            Ok(Ok(_)) => {
                // A request has begun: the timeout for the whole of it applies, and a stop waits for it.
                buffer.push(first[0]);
                deadline = Instant::now().checked_add(timeout);
            }
        }
    }
    let mut chunk = vec![0u8; 4096];
    let mut seen = 0;
    let (request, used) = loop {
        match parse_more(buffer, &mut seen) {
            Ok(Parsed::Done(request, used)) => break (request, used),
            Ok(Parsed::Incomplete) => {}
            Err(refused) => return end(refusal(refused)),
        }
        let n = io.read(&mut chunk, deadline).await?;
        if n == 0 {
            return end(Response::text(400, "the request ended early"));
        }
        buffer.extend_from_slice(&chunk[..n]);
    };
    *buffer = buffer.split_off(used);
    let framing = request.framing().expect("parse checked it");
    let length = if let Framing::Length(n) = framing { n } else { 0 };
    let keep = framing == Framing::Length(0) && !request.wants_close();
    let head = request.method == "HEAD";
    let answer = |response| Ok(Some(Answer { response, head, keep }));
    // Past the parsing, an error still answers a `HEAD` with no body; the connection closes, since the body
    // was not read in full or the handler panicked. `end` above is only for errors before the method could be
    // read.
    let failed = |response| Ok(Some(Answer { response, head, keep: false }));
    if length > MAX_BODY {
        return Ok(Some(Answer { response: Response::text(413, "body too large"), head, keep: false }));
    }
    let method = if head { "GET" } else { request.method.as_str() };
    match io.ctx.router.find(method, &request.path) {
        Found::Route(..) => {}
        Found::NotFound => return answer(Response::text(404, "not found")),
        Found::NotAllowed(methods) => {
            let allow = methods.join(", ");
            return answer(Response::text(405, "method not allowed").header("Allow", &allow).expect("tokens"));
        }
    }
    let has_body = framing == Framing::Chunked || length > 0;
    if has_body && buffer.is_empty() && request.expects_continue() {
        io.put(CONTINUE).await?;
    }
    let body = if framing == Framing::Chunked {
        match read_chunked(io, buffer, &mut chunk, deadline).await? {
            Ok(body) => body,
            Err(response) => return failed(response),
        }
    } else {
        let mut body = std::mem::take(buffer);
        *buffer = if body.len() > length { body.split_off(length) } else { Vec::new() };
        while body.len() < length {
            let want = (length - body.len()).min(chunk.len());
            let n = io.read(&mut chunk[..want], deadline).await?;
            if n == 0 {
                return failed(Response::text(400, "the body ended early"));
            }
            body.extend_from_slice(&chunk[..n]);
        }
        body
    };
    let (version, wants_close, peer) = (request.version, request.wants_close(), io.peer);
    let router = Arc::clone(&io.ctx.router);
    let called = io
        .worker(move || {
            let method = if request.method == "HEAD" { "GET" } else { request.method.as_str() };
            match router.find(method, &request.path) {
                Found::Route(handler, params) => Some(handler(&Call { request: &request, params, body: &body, peer })),
                _ => None,
            }
        })
        .await?;
    match called.flatten() {
        Some(response) => {
            // HTTP/1.0 has no chunks: a streamed body there ends with the connection.
            let response = if version == (1, 0) { response.until_close() } else { response };
            Ok(Some(Answer { response, head, keep: !wants_close }))
        }
        None => failed(Response::text(500, "internal server error")),
    }
}

/// Reads a chunked body, leaving what follows it in `buffer`: `read_chunked` of `lib.rs`.
async fn read_chunked(io: &Io, buffer: &mut Vec<u8>, chunk: &mut [u8], deadline: Option<Instant>) -> io::Result<Result<Vec<u8>, Response>> {
    let mut decoder = Decoder::new(chunked::Limits::new(MAX_BODY));
    loop {
        match decoder.feed(buffer) {
            Ok(used) => buffer.drain(..used),
            Err(chunked::Error::Malformed) => return Ok(Err(Response::text(400, "bad chunked body"))),
            Err(chunked::Error::BodyTooLarge) => return Ok(Err(Response::text(413, "body too large"))),
            Err(chunked::Error::LineTooLong) => return Ok(Err(Response::text(431, "chunk line or trailers too large"))),
        };
        if decoder.is_done() {
            return Ok(Ok(decoder.into_body()));
        }
        let n = io.read(chunk, deadline).await?;
        if n == 0 {
            return Ok(Err(Response::text(400, "the body ended early")));
        }
        buffer.extend_from_slice(&chunk[..n]);
    }
}

/// The next piece of a streamed body, produced on a worker, since a producer may block.
async fn next_piece(io: &Io, response: &Response) -> io::Result<Option<io::Result<Vec<u8>>>> {
    let ours = response.clone();
    Ok(io.worker(move || pull(&ours)).await?.unwrap_or_else(|| Some(Err(io::Error::other("a piece panicked")))))
}

/// Writes a streamed response: `send_streamed` of `lib.rs`.
async fn send_streamed(io: &Io, response: &Response, head: bool) -> io::Result<Sent> {
    let has_body = !head && response.has_body();
    let mut next = if has_body { Some(next_piece(io, response).await?) } else { None };
    if let Some(Some(Err(_))) = next {
        io.put(&closing(Response::text(500, "internal server error")).to_bytes()).await?;
        return Ok(Sent::Refused);
    }
    io.put(&response.to_head_bytes()).await?;
    if !has_body {
        return Ok(Sent::Whole);
    }
    let promised = response.promised_length();
    let mut sent: u64 = 0;
    loop {
        let piece = match next.take() {
            Some(piece) => piece,
            None => next_piece(io, response).await?,
        };
        match piece {
            Some(Ok(piece)) => {
                sent += piece.len() as u64;
                if promised.is_some_and(|promised| sent > promised) {
                    return Ok(Sent::Cut);
                }
                let bytes = if response.is_chunked() { http::response::chunk(&piece) } else { piece };
                if !bytes.is_empty() {
                    io.put(&bytes).await?;
                }
            }
            None => {
                if promised.is_some_and(|promised| sent < promised) {
                    return Ok(Sent::Cut);
                }
                if response.is_chunked() {
                    io.put(LAST_CHUNK).await?;
                }
                return Ok(Sent::Whole);
            }
            Some(Err(_)) => return Ok(Sent::Cut),
        }
    }
}
