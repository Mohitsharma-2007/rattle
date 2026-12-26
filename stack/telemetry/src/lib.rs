// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! `telemetry`: sends the logs, the spans and the metrics of an app to a collector or a cloud's monitoring, with the
//! OpenTelemetry protocol (OTLP over HTTP, in its JSON form). See issue #1428.
//!
//! Owns: `Exporter` and its thread, the queue between it and the app (`queue`), and the JSON of the protocol
//! (`otlp`). Never absorbs: making a log line (`log`) or a metric (`metrics`); it reads what those crates write.
//!
//! The properties it keeps, tested in `tests.rs`: the app never waits for the network, whether the monitoring is
//! down, slow or gone; the queue has a limit, and what does not fit or does not arrive is counted by kind in
//! `telemetry_dropped_total`; the log goes on to where it went before; a try that the service calls a passing problem
//! is made again a few times, any other is not; what goes out crosses a network only over TLS; a header that
//! `Settings::sign` gives is never printed.

use client::url::Url;
use client::{Options, Roots};
use metrics::{Counter, Registry};
use std::fmt;
use std::io::{self, Write};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

mod otlp;
mod queue;
mod send;
#[cfg(test)]
mod tests;

pub use queue::{MAX_LINE, MAX_LINES, MAX_QUEUE};

use queue::Queue;

/// Gives the header fields that prove who sends, for a URL and a body: a key, a token, or a signature of the body. It
/// runs on the exporter's thread before each request, so it may fetch a new token.
pub type Sign = Arc<dyn Fn(&str, &[u8]) -> Vec<(String, String)> + Send + Sync>;

#[derive(Clone)]
pub struct Settings {
    /// Where the service is, such as `https://collector.example:4318`. `/v1/logs` and so on are added to it.
    pub address: String,
    /// The name of the app (`service.name`).
    pub service: String,
    /// The certificates to trust for `https`.
    pub roots: Option<Arc<Roots>>,
    /// How often metrics are sent, and the longest that a line waits. Ten seconds.
    pub interval: Duration,
    /// No fields.
    pub sign: Sign,
    /// The wait before the second try. It doubles each time.
    pub(crate) retry: Duration,
}

impl Settings {
    pub fn new(address: &str, service: &str) -> Settings {
        Settings {
            address: address.to_string(),
            service: service.to_string(),
            roots: None,
            interval: Duration::from_secs(10),
            sign: Arc::new(|_, _| Vec::new()),
            retry: Duration::from_secs(1),
        }
    }
}

/// Why there is no exporter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    BadAddress(&'static str),
    /// `telemetry_dropped_total` cannot be made in this registry.
    Metric(metrics::Error),
    /// The system gave no thread.
    Thread,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadAddress(why) => f.write_str(why),
            Error::Metric(error) => write!(f, "telemetry_dropped_total: {error}"),
            Error::Thread => f.write_str("no thread for the exporter"),
        }
    }
}

impl std::error::Error for Error {}

/// What was lost, by kind.
#[derive(Clone)]
struct Dropped {
    logs: Counter,
    traces: Counter,
    metrics: Counter,
}

/// The sender. When it is dropped, it still sends what is in the queue, but nobody waits for that: call `shutdown` at
/// the end of the program.
pub struct Exporter {
    queue: Arc<Queue>,
    dropped: Dropped,
}

impl Exporter {
    /// Starts the thread that sends the metrics of `registry` and the lines that `copy` collects.
    pub fn start(settings: Settings, registry: &Registry) -> Result<Exporter, Error> {
        let url = Url::parse(&settings.address).map_err(|_| Error::BadAddress("the address is not a URL"))?;
        let here = url.host == "localhost" || url.host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
        if !url.secure && !here {
            return Err(Error::BadAddress("plain http is for a collector on this machine only"));
        }
        if url.secure && settings.roots.is_none() {
            return Err(Error::BadAddress("https needs the certificates to trust"));
        }
        if url.target.contains('?') {
            return Err(Error::BadAddress("the address has a query"));
        }
        let help = "Log records, spans and metric points that did not reach the monitoring service.";
        let counters = registry.counter_vec("telemetry_dropped_total", help, &["kind"]).map_err(Error::Metric)?;
        let counter = |kind: &str| counters.with(&[kind]).map_err(Error::Metric);
        let dropped = Dropped { logs: counter("logs")?, traces: counter("traces")?, metrics: counter("metrics")? };
        let queue = Arc::new(Queue::new());
        let worker = send::Worker {
            address: settings.address.trim_end_matches('/').to_string(),
            options: Options {
                timeout: Duration::from_secs(10),
                max_body: 64 * 1024,
                tls: settings.roots.clone(),
                ..Options::default()
            },
            settings,
            registry: registry.clone(),
            queue: Arc::clone(&queue),
            dropped: dropped.clone(),
            started: SystemTime::now(),
        };
        std::thread::Builder::new().name("telemetry".to_string()).spawn(move || worker.run()).map_err(|_| Error::Thread)?;
        Ok(Exporter { queue, dropped })
    }

    /// A writer for `log::Sink::new`: each line goes to `writer` as before, and a copy to the monitoring service.
    pub fn copy<W: Write>(&self, writer: W) -> Copy<W> {
        Copy { writer, queue: Arc::clone(&self.queue), dropped: self.dropped.logs.clone() }
    }

    /// Sends what is left, for at most `limit`. True if the exporter came to its end in that time.
    pub fn shutdown(self, limit: Duration) -> bool {
        self.queue.close();
        self.queue.finished(limit)
    }
}

impl Drop for Exporter {
    fn drop(&mut self) {
        self.queue.close();
    }
}

/// See `Exporter::copy`. Each write has to be whole lines, as those of `log::Sink` are.
pub struct Copy<W> {
    writer: W,
    queue: Arc<Queue>,
    dropped: Counter,
}

impl<W: Write> Write for Copy<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // First the copy: it does not depend on the disk or the pipe behind `writer`.
        for line in bytes.split(|b| *b == b'\n').filter(|line| !line.is_empty()) {
            if !std::str::from_utf8(line).is_ok_and(|line| self.queue.push(line)) {
                self.dropped.inc();
            }
        }
        self.writer.write_all(bytes)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}
