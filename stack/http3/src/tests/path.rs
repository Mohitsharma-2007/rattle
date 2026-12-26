//! Whether the peer is at an address (RFC 9000 section 8), with times in
//! microseconds.

use crate::quic::frame::Frame;
use crate::quic::path::{Answer, FULL_DATAGRAM, MAX_RESPONSES, Path};
use crate::quic::recovery::{INITIAL_RTT, Recovery};
use crate::quic::Side;

/// The probe period of a path that nobody has measured: 333 ms and four times half
/// of that.
const SLOW: u64 = 999_000;

fn data(value: u8) -> [u8; 8] {
    [value; 8]
}

#[test]
fn a_server_sends_at_most_three_times_what_came() {
    let mut it = Path::new(false);
    assert_eq!(it.room(), 0);
    it.on_datagram(1_200);
    assert_eq!(it.room(), 3_600);
    it.on_sent(3_599);
    assert_eq!(it.room(), 1);
    it.on_sent(1);
    assert_eq!(it.room(), 0);
    it.on_datagram(10);
    assert_eq!(it.room(), 30);
    // More than allowed must not turn around.
    it.on_sent(100);
    assert_eq!(it.room(), 0);
    it.on_datagram(u64::MAX);
    assert_eq!(it.room(), u64::MAX - 3_700);
}

#[test]
fn a_known_address_has_no_limit() {
    let mut it = Path::new(false);
    assert!(!it.is_validated());
    it.on_validated();
    it.on_sent(1_000_000);
    assert_eq!((it.is_validated(), it.room()), (true, u64::MAX));
    assert_eq!((Path::new(true).is_validated(), Path::new(true).room()), (true, u64::MAX));
}

#[test]
fn the_right_answer_validates_the_path() {
    let mut it = Path::new(false);
    assert!(!it.is_checking() && !it.is_challenge_due(0));
    assert_eq!(it.challenge(data(1), FULL_DATAGRAM, 0), None);
    it.start(10, 0);
    assert!(it.is_checking() && it.is_challenge_due(10) && !it.is_challenge_due(9));
    assert_eq!(it.challenge(data(1), FULL_DATAGRAM, 10), Some(Frame::PathChallenge(data(1))));
    assert_eq!(it.on_response(data(2), 20, 0), Answer::Unknown);
    assert_eq!((it.is_validated(), it.is_checking()), (false, true));
    assert_eq!(it.on_response(data(1), 20, 0), Answer::Path);
    assert_eq!((it.is_validated(), it.is_checking(), it.timer()), (true, false, None));
    // The same answer again says nothing.
    assert_eq!(it.on_response(data(1), 21, 0), Answer::Unknown);
}

#[test]
fn an_answer_to_a_small_datagram_shows_only_the_address() {
    let mut it = Path::new(false);
    it.start(0, 0);
    it.challenge(data(1), FULL_DATAGRAM - 1, 0);
    assert_eq!(it.on_response(data(1), 50, 0), Answer::Address);
    assert_eq!((it.is_validated(), it.room(), it.is_checking()), (true, u64::MAX, true));
    // The check for full datagrams starts at once and has its own time.
    assert!(it.is_challenge_due(50));
    assert_eq!(it.on_response(data(1), 51, 0), Answer::Unknown);
    it.challenge(data(2), FULL_DATAGRAM, 60);
    assert!(!it.on_timeout(50 + 3 * SLOW - 1));
    assert_eq!(it.on_response(data(2), 70, 0), Answer::Path);
}

#[test]
fn challenges_are_as_far_apart_as_initial_packets() {
    let mut it = Path::new(false);
    it.start(0, 0);
    assert!(it.challenge(data(1), FULL_DATAGRAM, 0).is_some());
    assert_eq!((it.timer(), it.is_challenge_due(SLOW - 1)), (Some(SLOW), false));
    assert_eq!(it.challenge(data(2), FULL_DATAGRAM, SLOW - 1), None);
    assert!(it.challenge(data(2), FULL_DATAGRAM, SLOW).is_some());
    // The next would come when the check is over.
    assert_eq!(it.timer(), Some(3 * SLOW));
    assert!(!it.is_challenge_due(3 * SLOW));
    // An answer to any of them will do.
    assert_eq!(it.on_response(data(1), SLOW + 1, 0), Answer::Path);
}

#[test]
fn a_check_without_an_answer_fails() {
    for (period, wait) in [(0, SLOW), (SLOW - 1, SLOW), (2 * SLOW, 2 * SLOW)] {
        let mut it = Path::new(false);
        it.start(5, period);
        it.challenge(data(1), FULL_DATAGRAM, 5);
        assert!(!it.on_timeout(5 + 3 * wait - 1) && !it.has_failed());
        assert!(it.on_timeout(5 + 3 * wait) && it.has_failed());
        assert_eq!((it.is_checking(), it.is_validated(), it.timer()), (false, false, None));
        assert!(!it.on_timeout(5 + 3 * wait));
        assert_eq!(it.on_response(data(1), 5 + 3 * wait, 0), Answer::Unknown);
        // It may be tried again.
        it.start(9 * wait, period);
        assert!(!it.has_failed() && it.is_challenge_due(9 * wait));
    }
}

#[test]
fn a_check_that_nobody_needs_ends_without_a_result() {
    let mut it = Path::new(true);
    it.start(10, 0);
    it.challenge(data(1), FULL_DATAGRAM, 10).unwrap();
    // It is asked again before it fails.
    assert_eq!(it.end(), Some(10 + 3 * SLOW));
    assert!(it.timer() < it.end());
    it.stop();
    assert_eq!((it.timer(), it.end(), it.is_checking()), (None, None, false));
    assert!(!it.on_timeout(u64::MAX) && it.is_validated());
}

#[test]
fn each_challenge_gets_one_answer() {
    let mut it = Path::new(true);
    assert_eq!(it.next_response(100), None);
    it.on_challenge(data(1));
    it.on_challenge(data(2));
    assert_eq!(it.next_response(8), None);
    let frame = it.next_response(9);
    assert_eq!(frame, Some(Frame::PathResponse(data(1))));
    let mut out = Vec::new();
    frame.unwrap().encode(&mut out).unwrap();
    assert_eq!(out.len(), 9);
    assert_eq!(it.next_response(9), Some(Frame::PathResponse(data(2))));
    assert_eq!(it.next_response(9), None);
}

#[test]
fn of_a_flood_of_challenges_the_last_are_answered() {
    let mut it = Path::new(true);
    (0..100).for_each(|value| it.on_challenge(data(value)));
    let answers: Vec<Frame> = std::iter::from_fn(|| it.next_response(100)).collect();
    let last: Vec<Frame> = (100 - MAX_RESPONSES as u8..100).map(|it| Frame::PathResponse(data(it))).collect();
    assert_eq!(answers, last);
}

#[test]
fn the_probe_period_has_the_peers_delay() {
    let mut it = Recovery::new(Side::Client, 1_200, INITIAL_RTT);
    assert_eq!(it.probe_period(), SLOW + 25_000);
    it.set_max_ack_delay(1_000, 0);
    assert_eq!(it.probe_period(), SLOW + 1_000);
}
