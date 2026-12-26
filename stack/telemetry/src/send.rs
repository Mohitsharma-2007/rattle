// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! The thread that sends. Only this thread waits for the network.

use crate::queue::{Queue, BATCH};
use crate::{otlp, Dropped, Settings};
use client::request::Request;
use client::{Options, Response};
use json::Value;
use metrics::{Counter, Registry};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// How often one request is tried.
const TRIES: u32 = 5;
/// The longest wait between two tries, also if the service asks for more.
const MAX_WAIT: Duration = Duration::from_secs(30);

pub(crate) struct Worker {
    pub(crate) address: String,
    pub(crate) options: Options,
    pub(crate) settings: Settings,
    pub(crate) registry: Registry,
    pub(crate) queue: Arc<Queue>,
    pub(crate) dropped: Dropped,
    pub(crate) started: SystemTime,
}

/// What came of one try.
#[derive(Debug, PartialEq)]
pub(crate) enum Sent {
    /// Taken, but for this many.
    Taken(u64),
    /// Not now. The time is the one that the service asks for.
    Later(Option<Duration>),
    Never,
}

impl Worker {
    pub(crate) fn run(self) {
        let mut tick = Instant::now() + self.settings.interval;
        loop {
            let closing = self.queue.wait_for_batch(tick);
            loop {
                let lines = self.queue.take();
                let last = lines.len() < BATCH;
                self.send_lines(&lines);
                // At the end all of them go, before that a part of a batch waits for its turn.
                if lines.is_empty() || (last && !closing) {
                    break;
                }
            }
            if closing || Instant::now() >= tick {
                self.send_metrics();
                tick = Instant::now() + self.settings.interval;
            }
            if closing {
                break;
            }
        }
    }

    fn send_lines(&self, lines: &[String]) {
        let service = &self.settings.service;
        let read: Vec<Value> = lines.iter().filter_map(|line| json::decode(line).ok()).collect();
        let records: Vec<Value> = read.iter().filter_map(otlp::record).collect();
        self.dropped.logs.add((lines.len() - records.len()) as u64);
        let spans: Vec<Value> = read.iter().filter_map(otlp::span).collect();
        let (logs, traces) = (records.len(), spans.len());
        self.deliver("/v1/logs", logs, &otlp::logs(service, records), TRIES, &self.dropped.logs);
        self.deliver("/v1/traces", traces, &otlp::traces(service, spans), TRIES, &self.dropped.traces);
    }

    /// Tried once: the values count from the start of the app, so the next report makes up for a lost one.
    fn send_metrics(&self) {
        let (points, body) = otlp::metrics(&self.settings.service, &self.registry.snapshot(), self.started, SystemTime::now());
        self.deliver("/v1/metrics", points, &body, 1, &self.dropped.metrics);
    }

    fn deliver(&self, path: &str, count: usize, body: &Value, tries: u32, dropped: &Counter) {
        if count == 0 {
            return;
        }
        let (count, body, mut wait) = (count as u64, json::encode(body), self.settings.retry);
        for left in (0..tries).rev() {
            match self.post(path, body.as_bytes()) {
                Sent::Taken(refused) => return dropped.add(refused.min(count)),
                Sent::Later(asked) if left > 0 && !self.queue.closing() => {
                    self.queue.pause(asked.unwrap_or(wait).min(MAX_WAIT));
                    if self.queue.closing() {
                        break;
                    }
                    wait *= 2;
                }
                _ => break,
            }
        }
        dropped.add(count);
    }

    fn post(&self, path: &str, body: &[u8]) -> Sent {
        let url = format!("{}{path}", self.address);
        let request = Request::new("POST", &url).and_then(|request| {
            let request = request.body(body).header("Content-Type", "application/json")?;
            (self.settings.sign)(&url, body).iter().try_fold(request, |request, (name, value)| request.header(name, value))
        });
        let Ok(request) = request else { return Sent::Never };
        client::send(&request, &self.options).map_or(Sent::Later(None), |response| judge(&response))
    }
}

/// By the protocol: these five are worth another try, and the rest is not.
pub(crate) fn judge(response: &Response) -> Sent {
    match response.status {
        200..=299 => Sent::Taken(refused(&response.body).unwrap_or(0)),
        408 | 429 | 502 | 503 | 504 => {
            Sent::Later(response.header("Retry-After").and_then(|s| s.parse().ok()).map(Duration::from_secs))
        }
        _ => Sent::Never,
    }
}

/// How many the service took no part of: `{"partialSuccess":{"rejectedLogRecords":"3"}}`. Each kind has its own name.
fn refused(body: &[u8]) -> Option<u64> {
    let answer = json::decode(std::str::from_utf8(body).ok()?).ok()?;
    let partial = answer.get("partialSuccess")?;
    let count = ["rejectedLogRecords", "rejectedSpans", "rejectedDataPoints"].iter().find_map(|name| partial.get(name))?;
    count.as_str().map_or_else(|| count.as_f64().map(|n| n as u64), |text| text.parse().ok())
}

impl Drop for Worker {
    /// Also if `Settings::sign` panicked: from now on each line is counted as dropped and nobody waits.
    fn drop(&mut self) {
        self.dropped.logs.add(self.queue.finish() as u64);
    }
}
