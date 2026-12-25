//! HTTP/3 (RFC 9114) over QUIC, for the same routes and handlers as over TCP. It joins the crate `http3`, which
//! holds no socket, to a UDP socket, a clock and threads.
//!
//! ```text
//!   let tls = https::Tls::from_pem_files(chain_path, key_path)?;
//!   let running = https::h3::Server::new(UdpSocket::bind("0.0.0.0:8443")?, &tls)?;
//!   let stopper = running.stopper();                             // to stop it, from any thread
//!   running.serve(routes())?;                                    // beside https::serve(.., routes(), tls)
//! ```
//!
//! A browser asks for HTTP/3 only after an answer over TCP told it of it, with a field that the program adds:
//! `Alt-Svc: h3=":8443"` (RFC 7838, RFC 9114 section 3.1.1). So serve both, on the same port number.
//!
//! # How it runs
//!
//! * The thread that calls `serve` reads the socket and hands each datagram to its connection (`Endpoint`). It never
//!   waits for a connection: one that doesn't keep up loses datagrams, as in a full network, and QUIC sends them again.
//! * Each connection has a thread that holds all of its state, and from its first request on a second one that runs the
//!   handlers. So acknowledgments and resets go on while a handler works. A connection answers one request at a time,
//!   in the order in which they are whole, as over HTTP/2.
//! * A request goes through the very checks that one over HTTP/2 goes through (`server::request_of`), so a handler can't
//!   tell the versions apart. On top of them its scheme has to be `https` (421 if it isn't).
//! * A client may move to another address, as a phone does that leaves the Wi-Fi (RFC 9000 section 9): the connection
//!   goes on. A handler sees the last address that the client has shown to be at.
//!
//! # Its limits
//!
//! * `server::MAX_CONNECTIONS` connections: the next client is refused. A connection keeps its place until its handler has
//!   returned, also when the client has left, so clients that come and go can't pile up handlers.
//! * While `server::MAX_HANDSHAKES` clients haven't shown that they are at their address, the next one has to first (a Retry
//!   packet). A handshake that isn't done within `server::HANDSHAKE_TIMEOUT` is dropped.
//! * `server::MAX_STREAMS` requests at a time on a connection, bodies of `server::MAX_BODY` (413) and fields of
//!   `http::request::MAX_HEAD` (431).
//! * Within `server::TIMEOUT` a request has to be whole and a waiting answer has to move on, or it is given up; a connection
//!   with no request for as long is closed, after a GOAWAY.
//!
//! # Not here
//!
//! No 0-RTT, no server push, no WebSockets (RFC 9220), no `100 Continue`. Nothing finds out whether the path takes
//! datagrams of over 1232 bytes. On a socket bound to `0.0.0.0` or `::` the system picks the address that an answer
//! comes from, so a machine with several addresses needs one socket for each. Like the rest of this crate it is tested,
//! not proved, and has had no outside review.

use super::{ErrorKind, FAREWELL, Tls, io};
use crate::{Arc, Duration, Handler, Instant, Router, ServerConfig, SystemRandom};
use http::request::{MAX_HEAD, Request};
use http::response::Response;
use http3::error::ErrorCode;
use http3::message;
use http3::qpack::Header;
use http3::quic::connection::{Config, Connection, Start};
use http3::quic::endpoint::{Endpoint, Limits, Newcomer, Route};
use http3::quic::lifetime::Phase;
use http3::quic::params::Params;
use http3::server::{Event, MIN_UNI_STREAMS, SendError};
use server::{Bad, HANDSHAKE_TIMEOUT, MAX_BODY, MAX_CONNECTIONS, MAX_HANDSHAKES, MAX_STREAMS, Report, TIMEOUT};
use std::collections::{BTreeMap, VecDeque};
use std::net::{SocketAddr, UdpSocket};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::thread::{Builder, JoinHandle};
use tls::connection::Random;

/// The largest datagram that is taken. A client learns it in the handshake.
const MAX_RECEIVED: usize = 1500;
/// The largest that is sent: it fits in the 1280 bytes that every IPv6 network carries.
const MAX_SENT: usize = 1232;
/// How many messages wait for a connection's thread. More are dropped.
const QUEUE: usize = 128;
/// How many of them it takes before it sends.
const BATCH: usize = 32;
/// The longest that a thread waits before it looks at the clock and at a stop.
const TICK: Duration = Duration::from_millis(50);
/// How long to wait after a read of the socket that failed, and after how many in a row to give up: as `server` does
/// with its listener.
const READ_WAIT: Duration = Duration::from_millis(100);
const READ_FAILURES: u32 = 600;
/// How long `stop` waits for `serve` to see that it is over.
const END_WAIT: Duration = Duration::from_secs(5);
/// How many bytes a client may send ahead on one request, and on all together.
const STREAM_WINDOW: u64 = 256 * 1024;
const WINDOW: u64 = 1024 * 1024;
/// For its control stream and the two of QPACK, on which little comes.
const UNI_WINDOW: u64 = 16 * 1024;
/// How much of an answer waits for its acknowledgment.
const SEND_BUFFER: usize = 256 * 1024;
/// Far under the 2^23 packets that AES-GCM allows for one key (RFC 9001 section 6.6).
const UPDATE_AFTER: u64 = 1 << 20;

/// The limits that the tests make smaller.
#[derive(Clone, Copy)]
pub(crate) struct Bounds {
    pub connections: usize,
    pub strangers: usize,
    pub handshake: Duration,
    pub timeout: Duration,
}

/// A UDP socket ready to serve. Take a `Stopper` from it before `serve`.
pub struct Server {
    socket: Arc<UdpSocket>,
    config: Arc<ServerConfig>,
    bounds: Bounds,
    shared: Arc<Shared>,
}

/// Asks a running `Server` to stop. Clone it and use it from any thread.
#[derive(Clone)]
pub struct Stopper(Arc<Shared>);

struct Shared {
    stopping: AtomicBool,
    /// The deadline of the stop has passed.
    cutting: AtomicBool,
    failed: AtomicU64,
    /// The time that the connections and the tokens count from.
    epoch: Instant,
    state: Mutex<State>,
    changed: Condvar,
}

struct State {
    endpoint: Endpoint,
    /// The way to each connection's thread.
    queues: BTreeMap<u64, SyncSender<Message>>,
    serving: bool,
    report: Option<Report>,
}

/// What a connection's thread waits for.
enum Message {
    Datagram(Vec<u8>, SocketAddr),
    /// From its handlers' thread.
    Answer(Answer),
    Piece(Option<io::Result<Vec<u8>>>),
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The time in microseconds, as `http3` counts it.
    fn now(&self) -> u64 {
        self.epoch.elapsed().as_micros() as u64
    }

    fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    fn is_cutting(&self) -> bool {
        self.cutting.load(Ordering::SeqCst)
    }

    fn is_over(&self) -> bool {
        self.is_cutting() || self.is_stopping() && self.state().endpoint.is_empty()
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>, time: Duration) -> MutexGuard<'a, State> {
        self.changed.wait_timeout(state, time).unwrap_or_else(|poisoned| poisoned.into_inner()).0
    }
}

impl Server {
    /// Serves on `socket` with the certificate and the key of `tls`. Fails if the system gives no random bytes.
    pub fn new(socket: UdpSocket, tls: &Tls) -> io::Result<Server> {
        let bounds = Bounds { connections: MAX_CONNECTIONS, strangers: MAX_HANDSHAKES, handshake: HANDSHAKE_TIMEOUT, timeout: TIMEOUT };
        Server::with_bounds(socket, tls, bounds)
    }

    pub(crate) fn with_bounds(socket: UdpSocket, tls: &Tls, bounds: Bounds) -> io::Result<Server> {
        let (mut token_secret, mut reset_key) = ([0; 32], [0; 32]);
        for secret in [&mut token_secret, &mut reset_key] {
            SystemRandom.fill(secret).map_err(|_| io::Error::other("the system gives no random bytes"))?;
        }
        let limits = Limits { connections: bounds.connections, strangers: bounds.strangers };
        let endpoint = Endpoint::new(limits, token_secret, reset_key);
        let shared = Shared {
            stopping: AtomicBool::new(false),
            cutting: AtomicBool::new(false),
            failed: AtomicU64::new(0),
            epoch: Instant::now(),
            state: Mutex::new(State { endpoint, queues: BTreeMap::new(), serving: false, report: None }),
            changed: Condvar::new(),
        };
        Ok(Server { socket: Arc::new(socket), config: Arc::clone(&tls.quic), bounds, shared: Arc::new(shared) })
    }

    pub fn stopper(&self) -> Stopper {
        Stopper(Arc::clone(&self.shared))
    }

    /// Serves `router` until `Stopper::stop` has finished (then `Ok`), or until `READ_FAILURES` reads of the socket in a row
    /// have failed (then the last error).
    pub fn serve(self, router: Router<Handler>) -> io::Result<()> {
        let router = Arc::new(router);
        self.shared.state().serving = true;
        let result = self.receive(&router);
        if result.is_err() {
            // Nothing reaches the connections any more.
            self.shared.cutting.store(true, Ordering::SeqCst);
        }
        self.shared.state().serving = false;
        self.shared.changed.notify_all();
        result?;
        let mut state = self.shared.state();
        while state.report.is_none() {
            state = self.shared.wait(state, END_WAIT);
        }
        Ok(())
    }

    fn receive(&self, router: &Arc<Router<Handler>>) -> io::Result<()> {
        self.socket.set_read_timeout(Some(TICK))?;
        // Room for any datagram: Windows reports one that doesn't fit as an error, and a client could send only those.
        let mut buffer = vec![0; 1 << 16];
        let mut failed = 0;
        while !self.shared.is_over() {
            match self.socket.recv_from(&mut buffer) {
                Ok((len, from)) => {
                    failed = 0;
                    if len <= MAX_RECEIVED {
                        self.take(&buffer[..len], from, router);
                    }
                }
                // (Windows tells here that nobody took an earlier answer.)
                Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::Interrupted | ErrorKind::ConnectionReset) => failed = 0,
                Err(e) => {
                    failed += 1;
                    if failed > READ_FAILURES {
                        return Err(e);
                    }
                    std::thread::sleep(READ_WAIT);
                }
            }
        }
        Ok(())
    }

    /// One datagram.
    fn take(&self, datagram: &[u8], from: SocketAddr, router: &Arc<Router<Handler>>) {
        let mut state = self.shared.state();
        match state.endpoint.route(datagram, from, self.shared.now(), &mut SystemRandom) {
            Route::To(connection) => {
                if let Some(queue) = state.queues.get(&connection) {
                    let _ = queue.try_send(Message::Datagram(datagram.to_vec(), from));
                }
            }
            Route::New(newcomer) => {
                // (The flag is read under the lock that `stop` takes after it has set it, so it misses no connection.)
                if self.shared.is_stopping() {
                    state.endpoint.forget(newcomer.connection);
                    return;
                }
                let (sender, queue) = mpsc::sync_channel(QUEUE);
                let _ = sender.try_send(Message::Datagram(datagram.to_vec(), from));
                state.queues.insert(newcomer.connection, sender.clone());
                drop(state);
                let place = Place { shared: Arc::clone(&self.shared), connection: newcomer.connection };
                let (socket, config, router, bounds) = (Arc::clone(&self.socket), Arc::clone(&self.config), Arc::clone(router), self.bounds);
                // Without a thread the place is given back, and the client tries again.
                let _ = Builder::new().spawn(move || {
                    let shared = Arc::clone(&place.shared);
                    if let Some(session) = Session::new(shared, socket, config, router, bounds, sender, newcomer, from) {
                        session.run(queue);
                    }
                    drop(place);
                });
            }
            Route::Answer(bytes) => {
                drop(state);
                let _ = self.socket.send_to(&bytes, from);
            }
            Route::Drop => {}
        }
    }
}

/// A connection's place, given back when it is dropped, also by a panic.
struct Place {
    shared: Arc<Shared>,
    connection: u64,
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut state = self.shared.state();
        state.endpoint.forget(self.connection);
        state.queues.remove(&self.connection);
        drop(state);
        self.shared.changed.notify_all();
    }
}

impl Stopper {
    /// True once `stop` was called.
    pub fn is_stopping(&self) -> bool {
        self.0.is_stopping()
    }

    /// How many connections ended before their handshake was done, since the server started, but for a stop.
    pub fn failed_handshakes(&self) -> u64 {
        self.0.failed.load(Ordering::SeqCst)
    }

    /// Stops the server and waits up to `deadline` for it to finish. New clients get no answer from now on, and the
    /// connections are told to send no more requests (GOAWAY). Those that were taken are answered, and a connection is
    /// closed once its client has the answers. What is still open at `deadline` is cut off, and counted; its handler may
    /// still run to its end. Calling it again, from any thread, is harmless.
    pub fn stop(&self, deadline: Duration) -> Report {
        let shared = &*self.0;
        // (A deadline past what the clock can hold is none.)
        let until = Instant::now().checked_add(deadline);
        shared.stopping.store(true, Ordering::SeqCst);
        let mut state = shared.state();
        while !state.endpoint.is_empty() {
            let left = until.map_or(END_WAIT, |until| until.saturating_duration_since(Instant::now()));
            if left.is_zero() {
                break;
            }
            state = shared.wait(state, left);
        }
        let cut_off = state.endpoint.len();
        shared.cutting.store(true, Ordering::SeqCst);
        let patience = Instant::now() + END_WAIT;
        while state.serving && Instant::now() < patience {
            state = shared.wait(state, TICK);
        }
        let woken = !state.serving;
        let report = *state.report.get_or_insert(Report { cut_off, woken });
        drop(state);
        shared.changed.notify_all();
        report
    }
}

/// A request that isn't whole yet.
struct Open {
    request: Request,
    body: Vec<u8>,
    since: Instant,
}

/// What is to be answered next.
enum Task {
    Run { stream: u64, request: Request, body: Vec<u8> },
    /// (An answer to HEAD has no body: RFC 9110 section 9.3.2.)
    Send { stream: u64, response: Response, is_head: bool },
}

impl Task {
    fn stream(&self) -> u64 {
        match self {
            Task::Run { stream, .. } | Task::Send { stream, .. } => *stream,
        }
    }
}

/// A response in the form that HTTP/3 sends.
struct Answer {
    status: u16,
    fields: Vec<(String, String)>,
    body: Body,
}

enum Body {
    Whole(Vec<u8>),
    Pieces { promised: Option<u64>, first: Option<io::Result<Vec<u8>>> },
}

/// What follows once the bytes at hand were taken.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Then {
    /// Nothing, until the handlers' thread says more.
    Wait,
    AskForMore,
    Finish,
}

/// The answer that is being sent.
struct Answering {
    stream: u64,
    bytes: Vec<u8>,
    /// How many of them were taken.
    done: usize,
    then: Then,
    /// The last time that some were.
    since: Instant,
    promised: Option<u64>,
    /// How many bytes its pieces had.
    produced: u64,
}

enum Job {
    /// With the client's address.
    Run(Request, Vec<u8>, SocketAddr),
    /// The next piece of the last answer.
    Next,
    /// Nobody wants the rest of it.
    Drop,
}

/// The thread that runs the handlers of a connection.
struct Worker {
    jobs: Sender<Job>,
    thread: JoinHandle<()>,
}

fn work(jobs: Receiver<Job>, replies: SyncSender<Message>, router: &Router<Handler>) {
    let mut current = None;
    for job in jobs {
        let reply = match job {
            Job::Next => Message::Piece(current.as_ref().and_then(server::pull)),
            Job::Run(request, body, peer) => {
                let is_head = request.method == "HEAD";
                let mut response = server::answer_of(router, Some(peer), &request, &body);
                let answer = answer_with(&mut response, is_head);
                forget(current.replace(response));
                Message::Answer(answer)
            }
            Job::Drop => {
                forget(current.take());
                continue;
            }
        };
        if replies.send(reply).is_err() {
            break;
        }
    }
    forget(current);
}

/// What a program does when its pieces are dropped may panic too.
fn forget(response: Option<Response>) {
    let _ = catch_unwind(AssertUnwindSafe(|| drop(response)));
}

/// Takes the first piece too, so that its failure is a clean 500.
fn answer_with(response: &mut Response, is_head: bool) -> Answer {
    // HTTP/3 has no 101, and no other status under 200 ends an answer (RFC 9114 sections 4.1 and 4.5).
    if response.status < 200 {
        *response = Response::text(501, "this connection cannot switch protocols");
    }
    let has_body = !is_head && response.has_body();
    let mut first = None;
    if has_body && response.is_streamed() {
        first = server::pull(response);
        if let Some(Err(_)) = first {
            *response = Response::text(500, "internal server error");
        }
    }
    let (status, fields) = (response.status, server::fields_of(response));
    let body = if !has_body {
        Body::Whole(Vec::new())
    } else if response.is_streamed() {
        Body::Pieces { promised: response.promised_length(), first }
    } else {
        Body::Whole(std::mem::take(&mut response.body))
    };
    Answer { status, fields, body }
}

/// One connection, on its own thread.
struct Session {
    shared: Arc<Shared>,
    socket: Arc<UdpSocket>,
    router: Arc<Router<Handler>>,
    bounds: Bounds,
    /// The way back from the handlers' thread.
    replies: SyncSender<Message>,
    id: u64,
    /// Where the client has shown to be.
    peer: SocketAddr,
    conn: Connection,
    http: http3::server::Server,
    is_settled: bool,
    open: BTreeMap<u64, Open>,
    todo: VecDeque<Task>,
    answering: Option<Answering>,
    worker: Option<Worker>,
    /// The handlers' thread has a job that it will reply to.
    is_busy: bool,
    born: Instant,
    /// The last time that a request began or an answer ended.
    active: Instant,
    /// Since the GOAWAY: how long the client may take to have everything.
    leaving: Option<Duration>,
}

impl Session {
    #[allow(clippy::too_many_arguments)]
    fn new(
        shared: Arc<Shared>, socket: Arc<UdpSocket>, config: Arc<ServerConfig>, router: Arc<Router<Handler>>, bounds: Bounds,
        replies: SyncSender<Message>, newcomer: Newcomer, peer: SocketAddr,
    ) -> Option<Session> {
        let params = Params {
            max_idle_timeout: 30_000,
            max_udp_payload_size: MAX_RECEIVED as u64,
            initial_max_data: WINDOW,
            initial_max_stream_data_bidi_remote: STREAM_WINDOW,
            initial_max_stream_data_uni: UNI_WINDOW,
            initial_max_streams_bidi: MAX_STREAMS.into(),
            initial_max_streams_uni: MIN_UNI_STREAMS,
            // One in use, and some for when the client moves.
            active_connection_id_limit: 4,
            stateless_reset_token: Some(newcomer.reset_token),
            ..Params::default()
        };
        let quic = Config { params, max_datagram: MAX_SENT, send_buffer: SEND_BUFFER, update_after: UPDATE_AFTER };
        let start = Start { config: quic, source: newcomer.id, original: newcomer.original, peer, now: shared.now() };
        let conn = Connection::server(start, newcomer.arrival, config, Box::new(SystemRandom)).ok()?;
        let now = Instant::now();
        Some(Session {
            shared,
            socket,
            router,
            bounds,
            replies,
            id: newcomer.connection,
            peer,
            conn,
            http: http3::server::Server::new(MAX_HEAD as u32),
            is_settled: false,
            open: BTreeMap::new(),
            todo: VecDeque::new(),
            answering: None,
            worker: None,
            is_busy: false,
            born: now,
            active: now,
            leaving: None,
        })
    }

    fn run(mut self, queue: Receiver<Message>) {
        while self.conn.phase() != Phase::Over && self.turn(&queue) {}
        if !self.is_settled && !self.shared.is_stopping() {
            self.shared.failed.fetch_add(1, Ordering::SeqCst);
        }
        // The handler may still run, and the connection keeps its place until it has returned.
        drop(queue);
        if let Some(worker) = self.worker.take().filter(|_| !self.shared.is_cutting()) {
            drop(worker.jobs);
            let _ = worker.thread.join();
        }
    }

    /// Waits for something to do, and does it. False if the connection needn't wait for its end.
    fn turn(&mut self, queue: &Receiver<Message>) -> bool {
        let due = self.conn.timer().map_or(u64::MAX, |it| it.saturating_sub(self.shared.now()));
        let mut next = queue.recv_timeout(Duration::from_micros(due).min(TICK)).ok();
        let mut taken = 0;
        while let Some(message) = next {
            match message {
                Message::Datagram(bytes, from) => self.conn.receive(&bytes, from, None, self.shared.now()),
                Message::Answer(answer) => {
                    self.is_busy = false;
                    self.start(answer);
                }
                Message::Piece(piece) => {
                    self.is_busy = false;
                    self.go_on(piece);
                }
            }
            taken += 1;
            next = if taken < BATCH { queue.try_recv().ok() } else { None };
        }
        self.conn.on_timeout(self.shared.now());
        if !self.is_settled && self.conn.is_complete() {
            self.settle();
        }
        let is_stopping = self.shared.is_stopping();
        if self.shared.is_cutting() || is_stopping && !self.is_settled {
            self.close(ErrorCode::NO_ERROR);
        } else if self.is_settled && self.conn.phase() == Phase::Open {
            self.follow();
            self.keep_ids();
            self.look();
            self.expire();
            self.answer();
            self.leave(is_stopping);
        }
        self.send();
        let is_late = !self.is_settled && self.born.elapsed() >= self.bounds.handshake;
        !is_late && !(is_stopping && self.conn.phase() != Phase::Open)
    }

    fn send(&mut self) {
        while let Some((to, datagram)) = self.conn.send(self.shared.now()) {
            // One that the system doesn't take is as good as lost.
            let _ = self.socket.send_to(&datagram, to);
        }
    }

    fn close(&mut self, code: ErrorCode) {
        self.conn.close(code.0, "", self.shared.now());
    }

    /// The handshake is complete.
    fn settle(&mut self) {
        self.is_settled = true;
        self.active = Instant::now();
        self.offer_token();
    }

    /// For the client's next connection, from the address where it is now.
    fn offer_token(&mut self) {
        let token = self.shared.state().endpoint.settle(self.id, self.peer, self.shared.now(), &mut SystemRandom);
        if let Some(token) = token {
            self.conn.offer_token(token);
        }
    }

    /// The client may have moved.
    fn follow(&mut self) {
        let address = self.conn.peer_address();
        if address != self.peer {
            self.peer = address;
            self.offer_token();
        }
    }

    /// Gives the client the IDs that it wants, and takes back those that it is done with.
    fn keep_ids(&mut self) {
        while let Some(id) = self.conn.next_retired_id() {
            self.shared.state().endpoint.retire(self.id, &id);
        }
        for _ in 0..self.conn.needed_ids() {
            let mut state = self.shared.state();
            let Some((id, token)) = state.endpoint.new_id(self.id, &mut SystemRandom) else { return };
            if !self.conn.issue_id(&id, token) {
                state.endpoint.retire(self.id, &id);
                return;
            }
        }
    }

    /// Looks at what the client did.
    fn look(&mut self) {
        loop {
            match self.http.next_event(self.conn.streams()) {
                Ok(Some(event)) => self.take(event),
                Ok(None) => return,
                Err(code) => return self.close(code),
            }
        }
    }

    fn take(&mut self, event: Event) {
        match event {
            Event::Request { stream, request } => {
                self.active = Instant::now();
                let is_head = request.method == b"HEAD";
                match check(&request) {
                    Ok(request) => {
                        self.open.insert(stream, Open { request, body: Vec::new(), since: Instant::now() });
                    }
                    Err(Bad::Malformed) => self.http.cancel(stream, ErrorCode::MESSAGE_ERROR, self.conn.streams()),
                    Err(Bad::Answer(response)) => self.todo.push_back(Task::Send { stream, response, is_head }),
                }
            }
            Event::TooLarge { stream } => {
                self.active = Instant::now();
                // (Its method isn't known, so the answer has no body, and a length of 0: right for GET and for HEAD.)
                self.todo.push_back(Task::Send { stream, response: Response::new(431), is_head: true });
            }
            Event::Data { stream, bytes } => {
                let Some(open) = self.open.get_mut(&stream) else { return };
                open.body.extend_from_slice(&bytes);
                if open.body.len() > MAX_BODY {
                    let is_head = open.request.method == "HEAD";
                    self.open.remove(&stream);
                    self.todo.push_back(Task::Send { stream, response: too_large(), is_head });
                }
            }
            // (`http3` has checked that the body is as long as `content-length` says.)
            Event::End { stream } => {
                if let Some(Open { request, body, .. }) = self.open.remove(&stream) {
                    self.todo.push_back(Task::Run { stream, request, body });
                }
            }
            // `answer` tries it each time.
            Event::Room { .. } => {}
            Event::Gone { stream } => {
                self.active = Instant::now();
                self.open.remove(&stream);
                self.todo.retain(|task| task.stream() != stream);
                if self.answering.as_ref().is_some_and(|it| it.stream == stream) {
                    self.end_answer();
                }
            }
        }
    }

    /// Gives up the requests that aren't whole in time.
    fn expire(&mut self) {
        let timeout = self.bounds.timeout;
        let late: Vec<u64> = self.open.iter().filter(|(_, open)| open.since.elapsed() >= timeout).map(|(id, _)| *id).collect();
        for stream in late {
            self.open.remove(&stream);
            self.http.cancel(stream, ErrorCode::REQUEST_CANCELLED, self.conn.streams());
            self.active = Instant::now();
        }
    }

    /// Goes on with the answers as far as it can.
    fn answer(&mut self) {
        loop {
            if self.answering.is_some() {
                self.push();
            }
            // (A handler whose client has left still runs.)
            if self.answering.is_some() || self.is_busy {
                return;
            }
            let Some(task) = self.todo.pop_front() else { return };
            let stream = task.stream();
            self.answering = Some(Answering { stream, bytes: Vec::new(), done: 0, then: Then::Wait, since: Instant::now(), promised: None, produced: 0 });
            match task {
                Task::Run { request, body, .. } => {
                    let is_head = request.method == "HEAD";
                    if !self.ask(Job::Run(request, body, self.peer)) {
                        self.start(answer_with(&mut Response::text(503, "busy"), is_head));
                    }
                }
                Task::Send { mut response, is_head, .. } => self.start(answer_with(&mut response, is_head)),
            }
        }
    }

    /// Gives the handlers' thread a job that it replies to. False if the system has no thread for it.
    fn ask(&mut self, job: Job) -> bool {
        if self.worker.is_none() {
            let (jobs, queue) = mpsc::channel();
            let (replies, router) = (self.replies.clone(), Arc::clone(&self.router));
            let Ok(thread) = Builder::new().spawn(move || work(queue, replies, &router)) else { return false };
            self.worker = Some(Worker { jobs, thread });
        }
        self.is_busy = self.worker.as_ref().is_some_and(|it| it.jobs.send(job).is_ok());
        self.is_busy
    }

    fn end_answer(&mut self) {
        self.answering = None;
        self.active = Instant::now();
        if let Some(worker) = &self.worker {
            let _ = worker.jobs.send(Job::Drop);
        }
    }

    /// Ends the answer so that the client sees that it was cut.
    fn cut(&mut self, code: ErrorCode) {
        if let Some(it) = &self.answering {
            self.http.cancel(it.stream, code, self.conn.streams());
        }
        self.end_answer();
    }

    /// Sends the head of an answer.
    fn start(&mut self, answer: Answer) {
        let Some(it) = &mut self.answering else { return };
        let is_end = matches!(&answer.body, Body::Whole(bytes) if bytes.is_empty());
        let fields = answer.fields.iter().map(|(name, value)| Header::new(name.as_bytes(), value.as_bytes())).collect();
        let head = message::Response { status: answer.status, fields };
        match self.http.respond(it.stream, &head, is_end, self.conn.streams()) {
            Ok(()) if is_end => self.end_answer(),
            Ok(()) => match answer.body {
                Body::Whole(bytes) => {
                    (it.bytes, it.then, it.since) = (bytes, Then::Finish, Instant::now());
                }
                Body::Pieces { promised, first } => {
                    it.promised = promised;
                    self.go_on(first);
                }
            },
            Err(SendError::Gone) => self.end_answer(),
            // The handler gave fields that no client may take, or more than this one takes.
            Err(_) => {
                let plain = message::Response { status: 500, fields: vec![Header::new(b"content-length", b"0")] };
                if self.http.respond(it.stream, &plain, true, self.conn.streams()).is_err() {
                    self.cut(ErrorCode::INTERNAL_ERROR);
                } else {
                    self.end_answer();
                }
            }
        }
    }

    /// Takes the next piece of a streamed answer, or its end.
    fn go_on(&mut self, piece: Option<io::Result<Vec<u8>>>) {
        let Some(it) = &mut self.answering else { return };
        let bytes = match piece {
            Some(Ok(bytes)) => Some(bytes),
            None => None,
            Some(Err(_)) => return self.cut(ErrorCode::INTERNAL_ERROR),
        };
        it.produced += bytes.as_ref().map_or(0, |it| it.len() as u64);
        // A body that isn't as long as promised is cut.
        if it.promised.is_some_and(|promised| if bytes.is_some() { it.produced > promised } else { it.produced != promised }) {
            return self.cut(ErrorCode::INTERNAL_ERROR);
        }
        it.then = if bytes.is_some() { Then::AskForMore } else { Then::Finish };
        (it.bytes, it.done, it.since) = (bytes.unwrap_or_default(), 0, Instant::now());
    }

    /// Sends what the client has room for.
    fn push(&mut self) {
        let Some(it) = &mut self.answering else { return };
        if it.then == Then::Wait {
            return;
        }
        match self.http.send(it.stream, &it.bytes[it.done..], self.conn.streams()) {
            Ok(0) => {}
            Ok(count) => {
                it.done += count;
                it.since = Instant::now();
            }
            Err(_) => return self.end_answer(),
        }
        if it.done < it.bytes.len() {
            if it.since.elapsed() >= self.bounds.timeout {
                self.cut(ErrorCode::REQUEST_CANCELLED);
            }
        } else if it.then == Then::Finish {
            let _ = self.http.finish(it.stream, self.conn.streams());
            self.end_answer();
        } else {
            it.then = Then::Wait;
            if !self.ask(Job::Next) {
                self.cut(ErrorCode::INTERNAL_ERROR);
            }
        }
    }

    /// Ends a connection that has nothing to do: first a GOAWAY, so that the client knows which requests were never
    /// looked at (RFC 9114 section 5.2), and the close once it has all that was sent.
    fn leave(&mut self, is_stopping: bool) {
        let is_quiet = self.open.is_empty() && self.todo.is_empty() && self.answering.is_none() && !self.is_busy;
        let has_all = self.http.is_idle() && self.conn.streams().has_arrived();
        match self.leaving {
            None if is_stopping || is_quiet && self.active.elapsed() >= self.bounds.timeout => {
                // A client that is gone, and has all of its answers, isn't waited for long.
                self.leaving = Some(if is_quiet && has_all { FAREWELL.min(self.bounds.timeout) } else { self.bounds.timeout });
                self.active = Instant::now();
                self.http.go_away();
                self.look();
            }
            Some(patience) if is_quiet && (has_all || self.active.elapsed() >= patience) => self.close(ErrorCode::NO_ERROR),
            _ => {}
        }
    }
}

fn too_large() -> Response {
    Response::text(413, "body too large")
}

/// The request as a handler sees it, if it may.
fn check(request: &message::Request) -> Result<Request, Bad> {
    let fields = request.to_fields().map_err(|_| Bad::Malformed)?;
    let (all, declared) = server::request_of(fields.into_iter().map(|it| (it.name, it.value)))?;
    if !request.scheme.as_ref().is_some_and(|it| it.eq_ignore_ascii_case(b"https")) {
        return Err(Bad::Answer(Response::text(421, "this server has https only")));
    }
    if declared.is_some_and(|it| it > MAX_BODY) {
        return Err(Bad::Answer(too_large()));
    }
    Ok(all)
}
