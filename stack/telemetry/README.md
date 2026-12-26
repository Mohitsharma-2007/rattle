# telemetry

Sends an app's logs, request spans and metrics to a collector or to a cloud's
monitoring, with the OpenTelemetry protocol: OTLP over HTTP, in its JSON form
([#1428](https://github.com/openrattleorg/rattle/issues/1428)).

## Read this first

This is plain Rust, **tested and not proved**, and it has had **no outside
review**. It was **never run against a real collector or cloud**: the tests
have a small one of their own, over plain http on the same machine.

```rust
let registry = Registry::new();
let mut settings = Settings::new("https://collector.example:4318", "shop");
settings.roots = Some(roots); // as for `client`
settings.sign = Arc::new(|_url, _body| vec![("Authorization".into(), format!("Bearer {}", token()))]);
let exporter = Exporter::start(settings, &registry)?;

// The log goes to stderr as before, and a copy to the service.
let logger = Logger::new(Sink::new(exporter.copy(std::io::stderr())), Level::Info);
// ... the app runs, with `log::Requests` and `metrics::Instrument` as before ...
exporter.shutdown(Duration::from_secs(5));
```

## What is sent

| Kind | From |
|---|---|
| Logs | Each line of the `log` crate: time, level, message and fields, with its trace. What `log` hides stays hidden. A number is always sent as a double |
| Spans | The line that `log::Requests` writes for each request: method, route pattern, status and duration |
| Metrics | Everything in the `metrics` registry, at each interval. Values count from the start of the app |

## The properties it keeps

Tested in `src/tests.rs`:

- **The app never waits for the network.** A line goes into a queue, and one
  thread sends. If the service hangs, writing thousands of lines is as fast as
  before.
- **The queue has a limit:** 8192 lines or 8 MiB, and 64 KiB for one line.
  What does not fit, or does not arrive, is counted in
  `telemetry_dropped_total`, by `kind`, which `/metrics` shows too.
- A request that fails for now (no answer, or 408, 429, 502, 503 or 504) is
  tried five times, with a wait that doubles from one second or the one that
  the service asks for, at most 30 seconds. Any other refusal is final.
  Metrics are tried once, since the next report has the same counts.
- Data leaves this machine over https only.

## Limits

- **Only the JSON form.** For a service that takes only the binary form, or a
  login that `sign` cannot make, put an OpenTelemetry collector between.
  `sign` gets the URL and the body, so it can sign for AWS with
  `object_store::sigv4`, or add a token for another cloud.
- One span for each request. No spans inside a handler, and the `sampled` bit
  of a caller is not looked at: each request is sent.
- If an answer is lost on its way back, the next try sends the same lines
  again.
- Lines are kept in memory only: a crash loses those of the last interval,
  which the log's first place still has.
- One exporter for each registry, one TLS connection for each request.
