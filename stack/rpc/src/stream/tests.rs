//! Stream functions end to end, over a real socket.

use crate::{mount, Error, Events, HttpTransport, Reply, Transport, MAX_FAILURES};
use http::router::Router;
use std::io;
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// Calls of `ticks`, and the `Last-Event-ID` each was given.
static TICK_CALLS: Mutex<Vec<Option<String>>> = Mutex::new(Vec::new());
/// How many events `ticks` has sent, on every call.
static TICKS_SENT: AtomicUsize = AtomicUsize::new(0);

crate::stream_fn! {
    /// 1 to `last`, each with its number as id. Its first call drops the
    /// connection after `drop_after` events.
    fn ticks(cx: &mut Context, last: u32, drop_after: u32) -> Result<Events<u32>, String> {
        let after = cx.last_event_id().map(str::to_string);
        let call = {
            let mut calls = TICK_CALLS.lock().unwrap();
            calls.push(after.clone());
            calls.len()
        };
        if last == 0 {
            return Err("nothing to send".to_string());
        }
        let start = after.and_then(|id| id.parse::<u32>().ok()).map_or(1, |n| n + 1);
        let events = (start..=last).map(move |n| {
            if call == 1 && n > drop_after {
                return Err(io::Error::other("the connection drops"));
            }
            TICKS_SENT.fetch_add(1, Ordering::SeqCst);
            Ok((n.to_string(), n))
        });
        Ok(Events::new(events).retry(Duration::from_millis(10)))
    }
}

fn with_server(run: impl FnOnce(&HttpTransport)) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = server::Server::new(listener).unwrap();
    let stopper = server.stopper();
    let router = mount(Router::new(), vec![ticks::route()]);
    let serving = std::thread::spawn(move || server.serve(router));
    run(&HttpTransport::new(&format!("http://{address}")));
    stopper.stop(Duration::from_secs(5));
    serving.join().unwrap().unwrap();
}

/// The one test that calls `ticks`, since its counters are shared.
#[test]
fn a_dropped_stream_resumes_after_the_last_event_and_gives_each_once() {
    with_server(|transport| {
        let mut subscription = ticks::subscribe(transport, 5, 2);
        let got: Vec<u32> = subscription.by_ref().map(Result::unwrap).collect();
        assert_eq!(got, vec![1, 2, 3, 4, 5]);
        assert_eq!(subscription.last_id(), Some("5"));
        assert_eq!(subscription.next(), None, "a stream that ended stays ended");
        // Two calls: the first, and one that went on after event 2. The
        // `end` event means no third.
        assert_eq!(*TICK_CALLS.lock().unwrap(), vec![None, Some("2".to_string())]);
        assert_eq!(TICKS_SENT.load(Ordering::SeqCst), 5);

        // The function's own error ends the subscription, typed, and no
        // call follows it.
        TICK_CALLS.lock().unwrap().clear();
        let errors: Vec<_> = ticks::subscribe(transport, 0, 0).collect();
        assert_eq!(errors, vec![Err(Error::Failed("nothing to send".to_string()))]);
        assert_eq!(TICK_CALLS.lock().unwrap().len(), 1);

        // Arguments of the wrong type are the server's 400, never retried.
        let refused: Vec<Result<u32, Error<String>>> = crate::subscribe(transport, "ticks", vec![crate::Value::Bool(true)]).collect();
        assert!(matches!(refused.as_slice(), [Err(Error::Status(400, _))]), "{refused:?}");
        assert_eq!(TICK_CALLS.lock().unwrap().len(), 1, "the body never ran");
    });
}

#[test]
fn a_stream_is_written_until_the_connection_closes() {
    let events = Events::new(std::iter::once(Ok(("1".to_string(), 1u32))));
    let response = events.into_values().into_response();
    assert!(response.is_streamed());
    assert!(!response.is_chunked());
}

/// A transport whose every call fails, counting them.
struct Down(AtomicUsize);

impl Transport for Down {
    fn post(&self, _: &str, _: &str, _: Vec<u8>) -> Result<Reply, String> {
        Err("down".to_string())
    }
    fn open(&self, _: &str, _: &str, _: Vec<u8>, _: &[(&str, &str)]) -> Result<crate::Opened, String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err("down".to_string())
    }
}

/// A transport that keeps the default `open`.
struct Plain;

impl Transport for Plain {
    fn post(&self, _: &str, _: &str, _: Vec<u8>) -> Result<Reply, String> {
        Err("no".to_string())
    }
}

#[test]
fn a_server_that_cannot_be_reached_is_given_up_after_a_bound() {
    let down = Down(AtomicUsize::new(0));
    let got: Vec<Result<u32, Error<String>>> = ticks::subscribe(&down, 5, 5).retry(Duration::from_millis(1)).collect();
    assert!(matches!(got.as_slice(), [Err(Error::Transport(why))] if why.contains("down")), "{got:?}");
    assert_eq!(down.0.load(Ordering::SeqCst), MAX_FAILURES as usize);
    let got: Vec<Result<u32, Error<String>>> = ticks::subscribe(&Plain, 5, 5).retry(Duration::from_millis(1)).collect();
    assert!(matches!(got.as_slice(), [Err(Error::Transport(why))] if why.contains("cannot stream")), "{got:?}");
}
