# jobs

Background jobs and scheduled tasks in plain Rust: a pool of worker threads with retries, cron times in a time zone, and a queue kept on one append-only file so jobs survive restarts. Tracking: [#284](https://github.com/openrattleorg/rattle/issues/284).

| Module | What | Notes |
|---|---|---|
| `queue` | `Queue`, `Job`, `Failed` | `Queue::new(workers)`; `push`, `wait_idle`, `done`, `take_failed`, `shutdown` |
| `cron` | `Cron`, `CronError` | `Cron::parse("*/15 9-17 * * mon-fri")`; `next_after(t, &zone)`; `matches(date, hour, minute)` |
| `schedule` | `Scheduler`, `Running`, `system_clock` | `add(cron, now, make_job)`; `due(now)` gives the jobs due; `spawn(queue, clock)` runs it on a thread |
| `durable` | `Durable`, `Job`, `Error` | `Durable::open(path)`; `enqueue`, `take`, `done`, `fail`, `release`, `dead`, `forget`, `compact` |

```rust
let queue = Arc::new(Queue::new(4));
queue.push(Job::new("send welcome mail", move |_try| send(&to)).tries(5).backoff(Duration::from_secs(2))).ok(); // Err(job) only after shutdown

let mut scheduler = Scheduler::new(Zone::tzif(&std::fs::read("/usr/share/zoneinfo/Europe/Paris")?)?);
scheduler.add(Cron::parse("0 3 * * *")?, system_clock(), || Job::new("nightly report", |_| report()));
let running = scheduler.spawn(Arc::clone(&queue), system_clock);
```

## Jobs

A job is a name and a function given its try number (1 for the first). An `Err` or a panic is a failure: with tries left, the job waits `backoff`, then twice that, four times, and so on (at most a day), and runs again; with none left, it goes to `take_failed` with the error of every try. A panic leaves the worker alive and reads `panicked: <message>`, but only when built with `rustc`: under Rattle [a panic aborts](../../rattle/docs/REFERENCE.md#a-panic-aborts) and the whole program ends, so a job must return `Err`, not panic ([#1162](https://github.com/openrattleorg/rattle/issues/1162)). Ready jobs run in the order they became ready.

`shutdown` stops taking jobs (a `push` after it gives the job back), lets the running jobs finish, joins the workers and returns the names of the jobs that had not started or were waiting for their next try. Dropping the queue does the same.

## Cron times

Five fields, `minute hour day month weekday`, as in most Unix crons: `*`, `5`, `1-5`, `*/15`, `1-30/2`, `5/20` (5 to the end, every 20), lists joined by commas, three-letter English names for months and weekdays, and Sunday as 0 or 7. When both the day of the month and the weekday are given (neither starts with `*`), either one matching is enough. `@yearly`, `@monthly`, `@weekly`, `@daily` and `@hourly` stand for their five fields. A time that no date has (`0 0 30 2 *`) is refused.

`Cron::parse_with_seconds("*/10 * * * * *")` runs every ten seconds. It takes six fields, never five or an `@` name: seconds (0 to 59) first, written like the others. `Cron::parse` runs at second zero.

Times are wall-clock times in the scheduler's zone (see [`datetime`](../datetime/README.md)). When the clocks go forward past a time, it does not run that day; when they go back over it, it runs the first time only.

## Scheduling

`due(now)` returns the job of each task whose time has come, in the order the tasks were added, and moves each to its first time after `now`. A task asleep past several of its times (the machine slept) runs once, not once per missed time. The thread from `spawn` reads its clock about once a second, so a job can be pushed a second late, and a time in every second (`* * * * * *`) loses one now and then; `Running::stop` (or dropping it) stops it.

## Durable queue

`durable` keeps a queue on one append-only file, so jobs survive restarts. A job is a kind and a byte payload given to `enqueue`, with a bound on how many times it may fail. The file holds one record per event — enqueue, done, failed and forget — each with a length, its complement and a checksum, and every record is fsynced before the call that added it returns.

On `Durable::open` the file is replayed: a torn last record (the file ends in the middle of it) or a tail of zeros after the last one, as a crash during a write can leave, is cut off the file, and any other damage is refused. A job not marked done is handed out again, so delivery is at-least-once: a job taken and not resolved comes back after a restart. A job that fails `max_attempts` times is dead and stays on the dead list (`dead`) until `forget` removes it. `release` puts a taken job back without counting a failure, for a worker that cannot run it now; it writes nothing, since the file does not record what is taken.

`compact` rewrites the file with the jobs not done and the next id and renames the new file over the old one; if it is interrupted, the old file is still there and the leftover new file is ignored on the next open.

Only one opener at a time: the system holds a lock on `<path>.lock`, and a second opener gets `Error::Locked`. The lock goes away with the process, so a queue left by a crash or a power cut opens again. The `.lock` file stays; do not remove it while the queue may be in use. A done job is freed from memory at once, but its records stay in the file until `compact`, so call it now and then. Limits: payloads up to `MAX_PAYLOAD` (1 MiB), kinds up to `MAX_KIND` (4 KiB), and `MAX_PENDING` (1000) jobs not done and not dead.

## What it does not do

- **Share one queue between machines**: `queue` lives in memory and `durable` allows one process at a time. A database is the place for that.
- **Async jobs**: a job is a plain function on a worker thread.
- **Years** in cron times, and `@reboot`.

## Tests

`stack/test.sh jobs`. They check cron times against fixed answers and against minute-by-minute and second-by-second scans across both clock changes in New York, a zone changing at 00:30 and one half an hour off, refused times; a queue of 50 jobs on 3 workers with a job that fails three times and its doubling waits, one that fails every try and once panics, shutdown with a job running, jobs waiting and one waiting for a retry; and a scheduler, by `due` and on its thread with a clock the test moves. The `durable` tests replay the file across restarts, truncate it at every byte of its last record, refuse corruption earlier in it, enforce the limits, run jobs to the dead list and forget them, release taken ones, cut off long tails of zeros, compact, and hold the lock against a second opener.
