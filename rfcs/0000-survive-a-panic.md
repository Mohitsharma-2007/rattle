- Start date: 2026-12-24
- RFC PR: (fill in after opening)
- Tracking issue: #1162

# Summary

A panic in one request must not end a server for good. This note compares three ways: unwinding, a supervisor that starts the process again, and several worker processes. It recommends the last two as one design: `stack/server` gets a supervisor that keeps the listening socket and runs one or more workers of the same program, and starts a new one when one dies. A panic still ends the worker that it happens in. The compiler, the runtime and the proofs change in nothing beyond [#237](https://github.com/openrattleorg/rattle/issues/237), which lets a program start another. Unwinding is not built.

# Motivation

Rattle has no unwinding. A panic ends the process with `SIGILL`, no destructor runs, and `std::panic::catch_unwind` never gives an `Err` ([reference](../rattle/docs/REFERENCE.md#a-panic-aborts)). `stack/server` catches a handler's panic, answers 500 and goes on, but only when built with rustc. Built with Rattle, one bad index in one handler ends the server for every client.

In `stack/`, 23 single tests that pass with rustc fail under Rattle for this reason (#1571). They are in the server, the async runtime, jobs, logs, metrics, middleware, the client's pool and the UI crates.

Two things exist already and stay the first defence:

- A handler can return an error instead (`server::fallible`), and the [`no-panic`](../stack/no-panic/README.md) scan finds many of the places where it doesn't.
- A function marked `#[never_panics]` is proved not to panic.

Neither helps with a panic that nobody foresaw, a stack overflow or a full heap. The last two print nothing, and rustc's `catch_unwind` doesn't catch them either.

# Guide-level explanation

The program says that it wants to be supervised, before it does anything else:

```rust
fn main() -> std::io::Result<()> {
    server::supervised(Workers::one(), || TcpListener::bind("0.0.0.0:8080"), |listener| {
        server::serve(listener, router())
    })
}
```

The first process binds the socket and starts the same program again as a worker, which gets the socket. The worker serves. If it dies, the supervisor writes one line that says how, and starts another.

| What happens | Built with rustc | Built with Rattle, today | With this note |
|---|---|---|---|
| The request whose handler panics | 500 | The connection closes | The connection closes |
| The worker's other open requests | Go on | Close | Close |
| A new connection just after | Served | Refused | Waits in the socket's queue, then served |
| State in the process's memory | Stays | Lost | That worker's is lost |
| A stack overflow or a full heap | The server ends | The server ends | As a panic |

So this is not what rustc gives, and the documentation has to say so. The row `server-panic-500` of `FUNCTIONALITY-CHECKLIST.yaml` promises a 500, which doesn't hold under Rattle. It becomes `No`, and a new row says what holds: after a panic, the server keeps taking connections.

# Reference-level explanation

## The supervisor

It is a module of `stack/server`, in the dialect that both compilers build, and uses only `std`.

1. It binds the listening socket and starts each worker with `Command`: the same program with the same arguments, a pipe as standard input, and the socket left open. One variable in the environment says "worker" and gives the socket's number.
2. It waits for each worker on a thread of its own.
3. When a worker ends with 0, that worker is done. Any other end is written to the log with its status: 132 is a panic, 133 is a full heap or stack.
4. It starts a new one at once if the old one lived for at least 10 seconds. Otherwise it waits first: 100 ms, then twice as long each time, up to 10 seconds. So a program that dies at its start doesn't use up a processor.

The supervisor never reads a byte from a client. That is what keeps it alive: no request can make it panic. It should be marked `#[never_panics]` where the dialect allows it.

## Stopping

The supervisor holds the write end of the pipe of step 1, and never writes to it. When it closes, the worker calls `Stopper::stop` with its deadline, finishes what is open and ends with 0. That covers both cases: the supervisor is told to stop and closes the pipes, or the supervisor dies and Linux closes them, so no worker is left behind. A worker that is still there after the deadline gets `Child::kill`.

## One worker or several

One is the default. Several take connections from the same socket, and Linux gives each connection to one of them. Then a panic closes only the requests of one worker. But the stack keeps some state in one process's memory: `session::store::Memory`, the counts of the rate limit, live UI sessions, sign-ins that wait. With several workers each has its own, so a program may ask for more than one only if it keeps such state elsewhere. No check can see that, and the documentation of `Workers` has to say it first.

## What it needs

| From | What |
|---|---|
| #237 | Starting, waiting and killing, as in its own note. Nothing here can be built before |
| `std` | `TcpListener` from an `OwnedFd`, which only `File` has today, and a way to leave one descriptor open in the child |
| The compiler, the runtime, the proofs | Nothing |

## Steps

1. Now, with no code: `server-panic-500` becomes `No`. `stack/server/README.md` already says that a handler must return an error.
2. After #237: the two additions to `std`, with their proofs.
3. The supervisor, with tests over a real socket: a handler that panics, and the next connection is served; a connection made while no worker runs is served by the next one; a program that dies at its start is started ever more slowly; the supervisor is killed, and the worker ends; a stop lets an open request finish.
4. The new row of the checklist, and `stack/notes` starts supervised.

Until Windows can start a process, `supervised` gives the error `Unsupported` there. It never quietly serves without a supervisor.

# Soundness and the trusted base

Nothing becomes trusted and nothing stops being trusted by this note. The supervisor and its workers are ordinary programs, and a verdict on the program holds for each process by itself. It says nothing about the two together, for instance that a worker is started again. What #237 adds to the trusted base is in that note.

Dying at a panic is also the safer end. No other code sees what the panicking code left half changed, and `Mutex` needs no poisoning.

# Drawbacks

- The request that panics gets no answer, and the open requests of that worker are cut.
- Whoever finds a request that panics can send it again and again. Each time, one worker's open requests are cut, and after quick deaths the wait grows to 10 seconds. With unwinding, the same request would cost one 500. The cure is to repair the handler, and the line in the log says where it panicked.
- Memory is used once more for each process.
- The 23 tests stay red under Rattle. Those that check a caught panic hold for rustc only, and have to say so.
- Code that catches a panic for one task, as `runtime`, `jobs` and `ui-desktop` do, gets nothing from this. There, one task's panic still ends the worker.

# Alternatives

| | Unwinding | Supervisor, one worker | Several workers |
|---|---|---|---|
| Compiler | A second way out of every call that may panic, with the drops on it, in the lowering, the borrow checker and code generation | Nothing | Nothing |
| Runtime | Finding the way out, and a caught panic's payload | #237 | #237 |
| Logic and proofs | A second outcome in the meaning of MIR, in every contract and in the backend's theorem | #237 | #237 |
| `std` | `lock` and `join` give a `Result` again, and every unsafe block must hold when a call inside it panics | Two small additions | Two small additions |
| The request that panics | 500 | Closed | Closed |
| Other requests | Go on | Cut | Only that worker's are cut |
| A full stack or heap | Not caught | Started again | Started again |

**Why not unwinding.** Today a contract says what holds when a function returns, and a panic ends the run, so nothing has to hold after it. With unwinding, code runs after a panic, so each function also has to say what holds then. The borrow checker's proof rests on "Nothing unwinds, so no value is dropped on the way out of a call" (`rattle/compiler/borrowck/README.md`). `std` alone is about 250,000 lines of source, contracts and proofs that were written with that rule, and the backend's refinement about 150,000. It would touch most of what is proved, for the one case that a supervisor doesn't serve: an answer to the request that panicked.

**Leave it to the system.** systemd or a container's restart policy starts a dead server again, and `stack/deploy` sets such a policy where it can. That works today and stays good advice. But the listening socket is gone in between, so clients are refused, unless the system holds the socket. And a program that somebody starts by hand has no such thing.

**A process for each request.** A panic would then cost exactly one request. But a start for every request is slow, and nothing in memory is shared.

**Do nothing.** Then one bad index ends a server.

# Prior art

- PostgreSQL has a process for each connection. If one crashes, the parent ends the others too, since they share memory, and starts anew.
- nginx has a parent that holds the sockets and never serves, and workers that it starts again.
- Erlang's supervisors restart what dies, and count how often, so that a fault that comes back at once isn't hidden for ever.
- Go recovers a panic in a handler and closes that connection. Rust's web servers catch the unwinding, as `stack/server` does with rustc, unless the program is built with `panic = "abort"`.

# Unresolved questions

To settle here:

1. Is a closed connection good enough for the request that panicked? If a 500 is a must, only unwinding gives it.
2. Should the supervisor give up after some number of quick deaths and end with an error, so that the system above it notices? The text above goes on for ever, at most every 10 seconds.

Can wait for the implementation:

3. The names `supervised` and `Workers`.
4. Whether the socket for HTTP/3, which is UDP, can go to several workers. Packets of one connection have to reach the same one, so at first only one worker may have it.

# Revisions

- 2026-12-24: first draft.
