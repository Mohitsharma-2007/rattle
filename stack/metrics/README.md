# metrics

Metrics and health checks for the Rattle back end: counters, gauges and histograms that many threads update without a lock, the text that Prometheus reads, two health questions (alive, ready), and a wrapper that counts and times requests by route. Tracking: [#288](https://github.com/openrattleorg/rattle/issues/288). Logs and traces are [#283](https://github.com/openrattleorg/rattle/issues/283) and not here.

```rust
use http::router::Router;
use metrics::{Health, Instrument, Registry};
use server::{Call, Handler};

let registry = Registry::new();
let instrument = Instrument::new(&registry)?;
let health = Health::new().ready_check("db", || db.ping().map_err(|e| e.to_string()));
let shutdown = health.shutdown();            // call shutdown.begin() when asked to stop

let router = instrument.route(Router::new(), "GET", "/users/:id", Box::new(users) as Handler);
let router = health.routes(router);           // GET /livez, GET /readyz

let jobs = registry.counter_vec("jobs_total", "Jobs run, by kind.", &["kind"])?.with(&["mail"])?;
jobs.inc();                                   // keep the handle: no lock, no lookup

// /metrics goes on a listener of its own, see "Who may read it".
let private = Router::new().route("GET", "/metrics", registry.handler());
```

## Metrics

| Kind | Update | Notes |
|---|---|---|
| `Counter` | `inc()`, `add(n)` | A `u64`. Past `u64::MAX` it **stays at `u64::MAX`**: a wrap to zero would look like a restart and lose what was counted. Name it `..._total` |
| `Gauge` | `set(x)`, `add(x)`, `inc()`, `dec()` | An `f64`. `NaN`, `+Inf` and `-Inf` are written as the format says |
| `Histogram` | `observe(x)` | Bucket bounds are finite and increasing, and `+Inf` is added. A value goes in the first bucket whose bound is at least the value. A NaN is ignored |

Every update is an atomic operation: no lock, no waiting, nothing lost (a test has eight threads count 160,000 each of a counter, gauge and histogram and checks the totals). A lock is taken only to make a metric and to look up a label combination (`with`), so keep the handle when the labels are fixed. Updates use `Relaxed` ordering: a scrape reads each number whole, but not all of them as of one instant. A histogram is always consistent with itself, because its count is the sum of its buckets, but its `_sum` can lag one observation behind.

Labels are fixed when the metric is made (`counter_vec(name, help, &["method", "route"])`) and `with` needs one value per label. Making a metric fails, at once, for a name or label the format does not allow (`[a-zA-Z_:][a-zA-Z0-9_:]*` and `[a-zA-Z_][a-zA-Z0-9_]*`, not `__` first), an empty help text, a label `le` on a histogram, buckets that are not finite and increasing, and a name that is taken, also as the `_bucket`, `_sum` or `_count` of a histogram. It never fails later, at a scrape.

## Labels with unbounded values

Every label value that was ever seen is one series, kept for the life of the program. A path or a user's name as a label is how a service runs out of memory. So the registry makes it hard: a metric holds at most `MAX_SERIES` (1000) series and a value is at most `MAX_LABEL_VALUE` (128) bytes. Past that `with` returns an error, nothing is added, and `metrics_refused_series_total` goes up, so you can alert on it. Label by what your code fixes: the route's **pattern** (`/users/:id`), a status, a fixed set of kinds. Never label by what a client sends.

## The text

The Prometheus text format, version 0.0.4 ([spec](https://prometheus.io/docs/instrumenting/exposition_formats/)), `Content-Type: text/plain; version=0.0.4; charset=utf-8`. It is not OpenMetrics: every Prometheus reads this one, and OpenMetrics only adds `# EOF`, `_created`, units and exemplars, which nothing here needs.

The public API for this text is `Registry::render()` and `metrics::expose::CONTENT_TYPE`:

```rust
use metrics::Registry;
use metrics::expose::CONTENT_TYPE;

let registry = Registry::new();
let text = registry.render();          // the current Prometheus text as a String
// Use CONTENT_TYPE as the Content-Type header for the /metrics response.
```

For a sender that writes another format, `registry.snapshot()` gives the same metrics as values; [`telemetry`](../telemetry/README.md) uses it.

`render()` returns the current Prometheus text (format version 0.0.4) as a `String`. `CONTENT_TYPE` is `"text/plain; version=0.0.4; charset=utf-8"`, the value to use in the `Content-Type` header of the `/metrics` response. As described above, a scrape is not one instant: each series is read on its own, but a histogram is always consistent with itself.

| Rule | |
|---|---|
| `# HELP` escapes backslash and line feed; label values also escape `"` | A text can never add a line or end a value |
| Histogram | `_bucket` with `le`, cumulative, increasing, ending in `le="+Inf"`; then `_sum`, `_count`; `_count` equals the `+Inf` bucket |
| Order | Families by name, series by label values: the same state gives the same text, whatever order things were made in |

`promtool check metrics` (Prometheus 3.17.0) reads a scrape that has every case in it, tricky label values and `u64::MAX` included, and reports nothing.

## Health

`health.routes(router)` adds `GET /livez` and `GET /readyz`. They are two questions: **alive**, is the process working so that a restart would not help; **ready**, should it get traffic now. Each is 200 when all its checks pass and 503 otherwise, with `ok` or `failing` and a line per check (`fail db: connection refused`), and `Cache-Control: no-store`. With no checks both are 200.

A check is your function, `Fn() -> Result<(), String>`. Each runs on its own thread, all at once, and an answer waits at most `timeout` (2 s). A check that fails, panics or is too slow fails alone: its line says why, the others and the endpoint answer as usual. Rust cannot stop a thread, so a check that never returns keeps its thread, but it is started only once: later requests wait for that same run and fail with it. A hung check costs one thread, not one per probe. Keep checks short and give them their own timeouts (a database call with a deadline). Return `Err`, do not panic: in a program built with Rattle [a panic aborts](../../rattle/docs/REFERENCE.md#a-panic-aborts), and the whole program ends ([#1162](https://github.com/openrattleorg/rattle/issues/1162)).

**Shutdown.** `health.shutdown()` gives a `Shutdown` you keep. Call `begin()` first when the program is told to stop: ready turns 503 at once, without running its checks, so the load balancer stops sending traffic, and alive stays 200 so nothing restarts the program while it finishes. Wait a little, then stop the listener.

## Counting requests

`Instrument::new(&registry)` makes `http_requests_total` and `http_request_duration_seconds`, by `method`, `route` and `status`. `instrument.route(router, "GET", "/users/:id", handler)` is `router.route(..)` with the handler wrapped; `instrument.wrap(pattern, handler)` wraps one. `http` and `server` are not changed: the pattern is known where the route is added, so it is given there. The label is that pattern, so `/users/1` and `/users/2` are one series. A handler that panics counts as 500 and the panic goes on, so the server still answers 500 (built with `rustc`; under Rattle the program ends). The time is until the handler returns its response, not until a streamed body is sent. A request that matches no route (404, 405) or is refused before routing reaches no handler and is not counted.

## Who may read it

**`/metrics` should not be public.** It shows route names, error rates and traffic, which helps whoever plans an attack, and a scrape costs work. This crate has no login on purpose: who may read is for the program that uses it. The simplest safe way is a second listener on a private address or port that serves only `/metrics` and the health routes (see the example), with the firewall or the container network letting only Prometheus in. `/livez` and `/readyz` are fine on the public port if your platform probes there, but their check names and reasons are shown, so keep secrets out of them.

```sh
stack/test.sh metrics
```

Tests: each claim of the crate doc has one, plus eight threads counting and a scrape in the middle of updates, and the whole thing over a real loopback socket through `server`.

A metric call and the two endpoints never panic: a program built with Rattle aborts on a panic, so a panic in `observe`, which runs on every request, would end the whole server. `no_part_of_the_metrics_code_can_panic_by_construction` scans `src/` with [`no-panic`](../no-panic/README.md); the places that stay carry their reason.
