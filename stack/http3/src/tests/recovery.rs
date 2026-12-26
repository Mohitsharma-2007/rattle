//! Loss detection, the round-trip time and congestion control, with the times
//! and windows worked out by hand from RFC 9002.

use super::Numbers;
use crate::quic::Side;
use crate::quic::congestion::Congestion;
use crate::quic::error::ErrorCode;
use crate::quic::frame::Frame;
use crate::quic::recovery::{Content, INITIAL_RTT, Outcome, Recovery, Rtt, Sent, Space, Timeout, is_persistent};
use std::collections::BTreeSet;

const MS: u64 = 1_000;
const SIZE: u64 = 1_200;

fn recovery(side: Side) -> Recovery {
    Recovery::new(side, SIZE, INITIAL_RTT)
}

/// A server whose handshake is confirmed.
fn confirmed() -> Recovery {
    let mut it = recovery(Side::Server);
    it.on_confirmed(0);
    it
}

/// Sends a full packet that has to be acknowledged.
fn send(it: &mut Recovery, space: Space, now: u64) -> u64 {
    let number = it.next_number(space);
    it.on_sent(space, SIZE, Content::AckEliciting, now);
    number
}

fn ack(it: &mut Recovery, space: Space, ranges: &[(u64, u64)], now: u64) -> Outcome {
    it.on_ack(space, ranges, 0, None, now).unwrap()
}

fn numbers(packets: &[Sent]) -> Vec<u64> {
    packets.iter().map(|it| it.number).collect()
}

/// A connection with samples of 100 ms only: smoothed 100 ms, variation 50 ms.
fn with_sample() -> Recovery {
    let mut it = confirmed();
    send(&mut it, Space::Application, 0);
    ack(&mut it, Space::Application, &[(0, 0)], 100 * MS);
    it
}

#[test]
fn the_round_trip_time_is_smoothed() {
    let mut rtt = Rtt::new(INITIAL_RTT);
    assert_eq!((rtt.smoothed, rtt.variation), (333 * MS, 166_500));
    // The first sample replaces the guess, and its delay is not used.
    rtt.update(100 * MS, 90 * MS, 1);
    assert_eq!((rtt.latest, rtt.smoothed, rtt.variation, rtt.min), (100 * MS, 100 * MS, 50 * MS, 100 * MS));
    // Adjusted 120 ms: 3/4 of 50 + 1/4 of 20, and 7/8 of 100 + 1/8 of 120.
    rtt.update(140 * MS, 20 * MS, 2);
    assert_eq!((rtt.latest, rtt.smoothed, rtt.variation, rtt.min), (140 * MS, 102_500, 42_500, 100 * MS));
}

#[test]
fn a_delay_that_can_not_be_true_is_not_used() {
    let mut rtt = Rtt::new(INITIAL_RTT);
    rtt.update(100 * MS, 0, 1);
    let mut other = rtt;
    // 120 - 20 is the least sample, which may be; 120 - 21 is under it.
    rtt.update(120 * MS, 20 * MS, 2);
    assert_eq!(rtt.smoothed, 100 * MS);
    other.update(120 * MS, 21 * MS, 2);
    assert_eq!(other.smoothed, 102_500);
    other.update(120 * MS, u64::MAX, 3);
    assert_eq!(other.min, 100 * MS);
}

#[test]
fn the_peers_delay_has_a_limit_once_the_handshake_is_confirmed() {
    // Samples of 100 and 180 ms, the second with a delay of 40 ms.
    for (is_confirmed, adjusted) in [(false, 140 * MS), (true, 155 * MS)] {
        let mut it = recovery(Side::Server);
        if is_confirmed {
            it.on_confirmed(0);
        }
        send(&mut it, Space::Application, 0);
        ack(&mut it, Space::Application, &[(0, 0)], 100 * MS);
        send(&mut it, Space::Application, 200 * MS);
        it.on_ack(Space::Application, &[(1, 1)], 40 * MS, None, 380 * MS).unwrap();
        assert_eq!(it.rtt().smoothed, (700 * MS + adjusted) / 8);
    }
}

#[test]
fn only_a_new_largest_number_gives_a_sample() {
    let mut it = with_sample();
    send(&mut it, Space::Application, 200 * MS);
    send(&mut it, Space::Application, 200 * MS);
    ack(&mut it, Space::Application, &[(2, 2)], 300 * MS);
    let before = *it.rtt();
    // 1 is new and 2 isn't.
    assert_eq!(numbers(&ack(&mut it, Space::Application, &[(1, 2)], 310 * MS).acked), [1]);
    assert_eq!(*it.rtt(), before);
    // The peer may hold back the acknowledgment of an ACK for any time.
    it.on_sent(Space::Application, 40, Content::Free, 400 * MS);
    assert_eq!(numbers(&ack(&mut it, Space::Application, &[(3, 3)], 9_000 * MS).acked), [3]);
    assert_eq!(*it.rtt(), before);
}

#[test]
fn a_packet_is_lost_when_the_third_after_it_arrives() {
    let mut it = confirmed();
    for _ in 0..5 {
        send(&mut it, Space::Application, 0);
    }
    let outcome = ack(&mut it, Space::Application, &[(3, 3)], 100 * MS);
    assert_eq!((numbers(&outcome.acked), numbers(&outcome.lost)), (vec![3], vec![0]));
    // A later one is not lost, whatever its age.
    let outcome = ack(&mut it, Space::Application, &[(1, 3)], 9_000 * MS);
    assert_eq!((numbers(&outcome.acked), numbers(&outcome.lost)), (vec![1, 2], vec![]));
    assert_eq!(it.congestion.in_flight(), SIZE);
}

#[test]
fn a_packet_is_lost_after_nine_eighths_of_a_round_trip() {
    let mut it = confirmed();
    send(&mut it, Space::Application, 0);
    send(&mut it, Space::Application, 10 * MS);
    let outcome = ack(&mut it, Space::Application, &[(1, 1)], 110 * MS);
    assert_eq!(numbers(&outcome.lost), []);
    assert_eq!(it.timer(), Some(112_500));
    assert_eq!(it.on_timeout(112_499), Timeout::Nothing);
    let Timeout::Lost(Space::Application, lost) = it.on_timeout(112_500) else { panic!() };
    assert_eq!(numbers(&lost), [0]);
    assert_eq!((it.timer(), it.congestion.in_flight()), (None, 0));
}

#[test]
fn a_very_short_round_trip_still_leaves_a_millisecond() {
    let mut it = confirmed();
    send(&mut it, Space::Application, 0);
    send(&mut it, Space::Application, 0);
    ack(&mut it, Space::Application, &[(1, 1)], 10);
    assert_eq!(it.timer(), Some(MS));
    // And so does the probe: 10 + 1000 + the peer's delay.
    let mut it = confirmed();
    send(&mut it, Space::Application, 0);
    ack(&mut it, Space::Application, &[(0, 0)], 10);
    send(&mut it, Space::Application, 0);
    assert_eq!(it.timer(), Some(10 + MS + 25 * MS));
}

#[test]
fn a_timer_set_for_a_shorter_round_trip_loses_nothing() {
    let mut it = recovery(Side::Server);
    send(&mut it, Space::Initial, 0);
    send(&mut it, Space::Initial, 0);
    send(&mut it, Space::Handshake, 0);
    ack(&mut it, Space::Initial, &[(1, 1)], 100 * MS);
    assert_eq!(it.timer(), Some(112_500));
    // The time in the Handshake space is longer, and it is the same path.
    ack(&mut it, Space::Handshake, &[(0, 0)], 112 * MS);
    assert_eq!(it.on_timeout(112_500), Timeout::Nothing);
    assert_eq!(it.timer(), Some(126 * MS));
    assert!(matches!(it.on_timeout(126 * MS), Timeout::Lost(Space::Initial, _)));
}

#[test]
fn an_acknowledgment_of_what_was_never_sent_is_an_error() {
    let mut it = confirmed();
    send(&mut it, Space::Application, 0);
    let before = format!("{it:?}");
    for ranges in [&[(0, 1)][..], &[(1, 1)], &[(0, u64::MAX)], &[], &[(0, 0), (1, 0)]] {
        let error = it.on_ack(Space::Application, ranges, 0, None, 1).unwrap_err();
        assert_eq!(error.code, ErrorCode::PROTOCOL_VIOLATION);
    }
    // Another space has its own numbers.
    assert!(it.on_ack(Space::Handshake, &[(0, 0)], 0, None, 1).is_err());
    assert_eq!(format!("{it:?}"), before);
    // The same ACK twice is no error, and tells nothing new.
    assert_eq!(numbers(&ack(&mut it, Space::Application, &[(0, 0)], MS).acked), [0]);
    assert_eq!(ack(&mut it, Space::Application, &[(0, 0)], 2 * MS), Outcome::default());
}

#[test]
fn a_probe_waits_twice_as_long_each_time() {
    let mut it = recovery(Side::Server);
    send(&mut it, Space::Initial, 0);
    // 333 + 4 * 166.5 ms.
    assert_eq!(it.timer(), Some(999 * MS));
    assert_eq!(it.on_timeout(999 * MS), Timeout::Probe(Space::Initial));
    // No packet is lost, and the wait is from the last one sent.
    assert_eq!(it.congestion.in_flight(), SIZE);
    assert_eq!(it.timer(), Some(2 * 999 * MS));
    send(&mut it, Space::Initial, 999 * MS);
    assert_eq!(it.timer(), Some(3 * 999 * MS));
    assert_eq!(it.on_timeout(3 * 999 * MS), Timeout::Probe(Space::Initial));
    assert_eq!(it.timer(), Some(5 * 999 * MS));
    // An acknowledgment ends the doubling: 100 + 4 * 50 ms after the last.
    send(&mut it, Space::Initial, 3_000 * MS);
    send(&mut it, Space::Initial, 3_000 * MS);
    ack(&mut it, Space::Initial, &[(0, 2)], 3_100 * MS);
    assert_eq!(it.timer(), Some(3_300 * MS));
    // Any number of them doesn't overflow.
    for _ in 0..100 {
        assert_eq!(it.on_timeout(it.timer().unwrap()), Timeout::Probe(Space::Initial));
    }
}

#[test]
fn application_data_is_not_probed_before_the_handshake_is_confirmed() {
    let mut it = recovery(Side::Server);
    send(&mut it, Space::Application, 0);
    assert_eq!(it.timer(), None);
    it.on_confirmed(500 * MS);
    // The peer may hold its acknowledgment back in this space only.
    assert_eq!(it.timer(), Some((999 + 25) * MS));
    it.set_max_ack_delay(100 * MS, 500 * MS);
    assert_eq!(it.timer(), Some((999 + 100) * MS));
    // The earliest of the spaces comes first.
    send(&mut it, Space::Handshake, 99 * MS);
    assert_eq!(it.on_timeout(1_098 * MS), Timeout::Probe(Space::Handshake));
}

#[test]
fn a_client_probes_until_the_server_must_know_its_address() {
    let mut it = recovery(Side::Client);
    send(&mut it, Space::Initial, 0);
    // 0-RTT data that waits must not stop it.
    send(&mut it, Space::Application, 0);
    ack(&mut it, Space::Initial, &[(0, 0)], 100 * MS);
    assert_eq!(it.timer(), Some(400 * MS));
    assert_eq!(it.on_timeout(400 * MS), Timeout::Probe(Space::Initial));
    assert_eq!(it.timer(), Some(1_000 * MS));
    it.on_handshake_keys(500 * MS);
    assert_eq!(it.on_timeout(1_100 * MS), Timeout::Probe(Space::Handshake));
    // An acknowledgment in the Initial space doesn't end the doubling. The first
    // sample of 100 ms comes again, so 100 + 4 * 37.5 = 250 ms, four times.
    send(&mut it, Space::Initial, 1_100 * MS);
    ack(&mut it, Space::Initial, &[(1, 1)], 1_200 * MS);
    assert_eq!(it.timer(), Some(2_200 * MS));
    // One in the Handshake space does, and nothing is left to wait for.
    send(&mut it, Space::Handshake, 1_200 * MS);
    ack(&mut it, Space::Handshake, &[(0, 0)], 1_300 * MS);
    assert_eq!(it.timer(), None);
}

#[test]
fn a_server_that_can_not_send_sets_no_timer() {
    let mut it = recovery(Side::Server);
    send(&mut it, Space::Initial, 0);
    it.set_blocked(true, 0);
    assert_eq!((it.timer(), it.on_timeout(5_000 * MS)), (None, Timeout::Nothing));
    // Once it can, a time in the past is due at once.
    it.set_blocked(false, 5_000 * MS);
    assert_eq!(it.on_timeout(5_000 * MS), Timeout::Probe(Space::Initial));
}

#[test]
fn a_packet_of_acks_only_is_not_in_flight() {
    let mut it = confirmed();
    it.on_sent(Space::Application, 40, Content::Free, 0);
    assert_eq!((it.congestion.in_flight(), it.timer()), (0, None));
    // Padding counts, but no probe waits for it.
    it.on_sent(Space::Application, 50, Content::Padded, 0);
    assert_eq!((it.congestion.in_flight(), it.timer()), (50, None));
    let outcome = ack(&mut it, Space::Application, &[(0, 1)], MS);
    assert_eq!((outcome.acked.len(), it.congestion.in_flight()), (2, 0));

    let acks = Frame::Ack { ranges: vec![(0, 0)], delay: 0, ecn: None };
    assert_eq!(Content::of(&[]), Content::Free);
    assert_eq!(Content::of(std::slice::from_ref(&acks)), Content::Free);
    assert_eq!(Content::of(&[acks.clone(), Frame::Padding(1)]), Content::Padded);
    assert_eq!(Content::of(&[acks, Frame::Padding(1), Frame::Ping]), Content::AckEliciting);
}

#[test]
fn discarded_keys_take_their_packets_with_them() {
    let mut it = recovery(Side::Server);
    it.on_sent(Space::Initial, 40, Content::Free, 0);
    send(&mut it, Space::Initial, 0);
    send(&mut it, Space::Initial, 0);
    ack(&mut it, Space::Initial, &[(2, 2)], 100 * MS);
    send(&mut it, Space::Handshake, 100 * MS);
    let Timeout::Lost(Space::Initial, lost) = it.on_timeout(112_500) else { panic!() };
    assert_eq!((numbers(&lost), it.congestion.in_flight()), (vec![0, 1], SIZE));
    send(&mut it, Space::Initial, 200 * MS);
    assert_eq!(it.on_timeout(400 * MS), Timeout::Probe(Space::Handshake));
    it.discard(Space::Initial, 400 * MS);
    // Only the Handshake packet is left, and its wait isn't doubled any more.
    assert_eq!((it.congestion.in_flight(), it.timer()), (SIZE, Some(400 * MS)));
    assert_eq!(it.next_number(Space::Initial), 4);
}

#[test]
fn the_first_window_is_ten_datagrams_up_to_a_limit() {
    for (datagram, window) in [(100, 12_000), (1_200, 12_000), (1_472, 14_720), (1_500, 14_720), (9_000, 18_000)] {
        assert_eq!(Congestion::new(datagram).window(), window);
    }
    let mut it = confirmed();
    for _ in 0..10 {
        assert!(it.congestion.may_send(SIZE));
        send(&mut it, Space::Application, 0);
    }
    assert!(it.congestion.may_send(0) && !it.congestion.may_send(1));
}

#[test]
fn the_window_grows_by_what_arrives_and_is_halved_once_a_round_trip() {
    let mut it = confirmed();
    for _ in 0..10 {
        send(&mut it, Space::Application, 0);
    }
    // Slow start: as much more as was acknowledged.
    ack(&mut it, Space::Application, &[(0, 2)], 100 * MS);
    assert_eq!(it.congestion.window(), 13 * SIZE);
    // Now a loss: half of it.
    let outcome = ack(&mut it, Space::Application, &[(7, 7)], 101 * MS);
    assert_eq!(numbers(&outcome.lost), [3, 4]);
    let half = 13 * SIZE / 2;
    assert_eq!(it.congestion.window(), half);
    // One packet may go at once, over the window.
    for size in [SIZE, half] {
        assert!(it.congestion.may_send(size));
    }
    // More losses of the same flight don't cut it again, and arrivals of that
    // flight don't let it grow.
    let outcome = ack(&mut it, Space::Application, &[(9, 9)], 102 * MS);
    assert_eq!((numbers(&outcome.lost), it.congestion.window()), (vec![5, 6], half));
    // After it, one datagram for each window: 7800 bytes are 6.5 packets.
    for number in 10..16 {
        assert_eq!(send(&mut it, Space::Application, 200 * MS), number);
    }
    assert!(!it.congestion.may_send(SIZE));
    ack(&mut it, Space::Application, &[(8, 15)], 300 * MS);
    assert_eq!(it.congestion.window(), half);
    send(&mut it, Space::Application, 300 * MS);
    ack(&mut it, Space::Application, &[(16, 16)], 400 * MS);
    assert_eq!(it.congestion.window(), half + SIZE);
}

#[test]
fn a_window_that_nothing_fills_does_not_grow() {
    let mut it = confirmed();
    it.congestion.set_app_limited(true);
    send(&mut it, Space::Application, 0);
    ack(&mut it, Space::Application, &[(0, 0)], 100 * MS);
    assert_eq!((it.congestion.window(), it.congestion.in_flight()), (12_000, 0));
}

#[test]
fn a_higher_count_of_ecn_marks_cuts_the_window() {
    let mut it = confirmed();
    let counts = [(0, 13_200), (1, 6_600), (1, 6_600), (2, 3_300), (5, 2_400), (6, 2_400)];
    for (number, (ce, window)) in (0..).zip(counts) {
        let now = number * 200 * MS;
        send(&mut it, Space::Application, now);
        it.on_ack(Space::Application, &[(number, number)], 0, Some(ce), now + 100 * MS).unwrap();
        assert_eq!(it.congestion.window(), window, "{number}");
    }
    // Each space has its own count.
    send(&mut it, Space::Handshake, 2_000 * MS);
    assert!(!it.congestion.may_send(u64::MAX));
    it.on_ack(Space::Handshake, &[(0, 0)], 0, Some(1), 2_100 * MS).unwrap();
    assert!(it.congestion.may_send(u64::MAX));
}

fn lost(number: u64, time: u64) -> Sent {
    Sent { number, time, size: SIZE, content: Content::AckEliciting, order: number }
}

#[test]
fn persistent_congestion_is_found_as_in_section_7_6_3() {
    // The times of packets 2 to 8 in the RFC's table, where a period is 2.
    let packets: Vec<Sent> = [1, 2, 3, 4, 5, 6, 8].iter().zip(2..).map(|(time, number)| lost(number, *time)).collect();
    let acked = BTreeSet::from([1, 9]);
    assert!(is_persistent(&packets, &acked, 0, 6));
    // The time has to be longer than the limit, not the same.
    assert!(!is_persistent(&packets, &acked, 0, 7));
    // It counts from the first sample on.
    assert!(!is_persistent(&packets, &acked, 1, 6));
    // Between the two, nothing arrived, in whichever space.
    assert!(!is_persistent(&[packets[0], packets[6]], &BTreeSet::from([5]), 0, 6));
    // Both have to be packets that the peer must acknowledge.
    let mut padded = packets.clone();
    padded[6].content = Content::Padded;
    assert!(!is_persistent(&padded, &acked, 0, 6));
}

#[test]
fn after_persistent_congestion_the_window_starts_again() {
    // Smoothed 100 ms, variation 50 ms: three periods are 975 ms at most.
    let mut it = with_sample();
    for now in [200, 400, 800, 1_600] {
        send(&mut it, Space::Application, now * MS);
    }
    send(&mut it, Space::Application, 1_700 * MS);
    let outcome = ack(&mut it, Space::Application, &[(5, 5)], 1_850 * MS);
    assert_eq!(numbers(&outcome.lost), [1, 2, 3, 4]);
    assert_eq!(it.congestion.window(), 2 * SIZE + SIZE);
    assert_eq!(it.rtt().min, 150 * MS);

    // The same with an arrival between them, in another space.
    let mut it = with_sample();
    send(&mut it, Space::Application, 200 * MS);
    send(&mut it, Space::Application, 700 * MS);
    send(&mut it, Space::Handshake, 800 * MS);
    ack(&mut it, Space::Handshake, &[(0, 0)], 900 * MS);
    send(&mut it, Space::Application, 1_600 * MS);
    send(&mut it, Space::Application, 1_700 * MS);
    let outcome = ack(&mut it, Space::Application, &[(4, 4)], 1_850 * MS);
    assert_eq!(numbers(&outcome.lost), [1, 2, 3]);
    assert!(it.congestion.window() > 3 * SIZE);
}

#[test]
fn what_went_to_the_last_path_says_nothing_about_a_new_one() {
    // RFC 9000 section 9.4.
    let mut it = with_sample();
    let window = Congestion::new(SIZE).window();
    for now in 0..6 {
        send(&mut it, Space::Application, (200 + now) * MS);
    }
    it.on_new_path(SIZE, 210 * MS);
    let is_new = |it: &Recovery| {
        assert_eq!((it.congestion.window(), it.congestion.in_flight()), (window, 0));
        assert_eq!(*it.rtt(), Rtt::new(INITIAL_RTT));
    };
    is_new(&it);
    // It is still acknowledged, with marks or without, or lost.
    let outcome = it.on_ack(Space::Application, &[(5, 5)], 0, Some(1), 300 * MS).unwrap();
    assert_eq!((numbers(&outcome.acked), numbers(&outcome.lost)), (vec![5], vec![1, 2]));
    is_new(&it);
    // What goes to the new one counts.
    let number = send(&mut it, Space::Application, 400 * MS);
    assert_eq!(it.congestion.in_flight(), SIZE);
    ack(&mut it, Space::Application, &[(number, number)], 450 * MS);
    assert_eq!((it.rtt().smoothed, it.congestion.in_flight()), (50 * MS, 0));
    assert_eq!(it.congestion.window(), window + SIZE);
}

#[test]
fn a_new_path_is_not_kept_waiting_for_the_last_one() {
    let mut it = with_sample();
    let number = send(&mut it, Space::Application, 200 * MS);
    for _ in 0..6 {
        it.on_timeout(it.timer().unwrap());
    }
    let last = it.timer().unwrap();
    it.on_new_path(SIZE, 5000 * MS);
    assert!(it.timer().unwrap() < last, "{:?}", it.timer());
    assert!(ack(&mut it, Space::Application, &[(number, number)], 5001 * MS).lost.is_empty());
}

#[test]
fn a_challenge_has_a_number_and_nothing_else() {
    let mut it = with_sample();
    it.on_probe_sent(Space::Application);
    assert_eq!((it.next_number(Space::Application), it.congestion.in_flight(), it.timer()), (2, 0, None));
    let rtt = *it.rtt();
    let outcome = ack(&mut it, Space::Application, &[(1, 1)], 900 * MS);
    assert!(outcome.acked.is_empty() && outcome.lost.is_empty());
    assert_eq!(*it.rtt(), rtt);
}

#[test]
fn packets_are_spread_over_a_round_trip() {
    let it = with_sample();
    // 100 ms * 1200 / 13200, a quarter faster.
    assert_eq!(it.pace(SIZE), 7_272);
    assert_eq!(it.pace(0), 0);
    assert_eq!(it.pace(u64::MAX), u64::MAX);
}

/// A path that drops, delays and reorders: whatever it does, each packet is
/// acknowledged or lost once, the count of bytes in flight is right, and the
/// timer always brings the connection on.
#[test]
fn every_packet_has_one_end_on_a_bad_path() {
    let mut random = Numbers(0x9e37_79b9_7f4a_7c15);
    for round in 0..200 {
        let drop = [0, 5, 30, 70][round % 4];
        let mut it = confirmed();
        let (mut now, mut in_flight, mut ended) = (0, 0, BTreeSet::new());
        let mut arrivals: BTreeSet<(u64, u64)> = BTreeSet::new();
        let mut received = BTreeSet::new();
        let (mut left, mut steps) = (100, 0);
        while left > 0 || in_flight > 0 {
            steps += 1;
            assert!(steps < 20_000, "round {round} doesn't end");
            let mut probe = false;
            let due = arrivals.first().map(|it| it.0);
            if left > 0 && it.congestion.may_send(SIZE) {
                left -= 1;
                probe = true;
            } else if due.is_some_and(|due| it.timer().is_none_or(|timer| due <= timer)) {
                let (at, number) = arrivals.pop_first().unwrap();
                now = at.max(now);
                received.insert(number);
                let mut ranges: Vec<(u64, u64)> = Vec::new();
                for number in received.iter().rev() {
                    match ranges.last_mut() {
                        Some(last) if last.0 == number + 1 => last.0 = *number,
                        _ => ranges.push((*number, *number)),
                    }
                }
                let outcome = ack(&mut it, Space::Application, &ranges, now);
                for packet in outcome.acked.iter().chain(&outcome.lost) {
                    assert!(ended.insert(packet.number));
                    in_flight -= packet.size;
                }
            } else {
                now = it.timer().unwrap().max(now);
                match it.on_timeout(now) {
                    Timeout::Nothing => {}
                    Timeout::Lost(_, lost) => {
                        for packet in lost {
                            assert!(ended.insert(packet.number));
                            in_flight -= packet.size;
                        }
                    }
                    Timeout::Probe(space) => {
                        assert_eq!(space, Space::Application);
                        probe = true;
                    }
                }
            }
            if probe {
                let number = send(&mut it, Space::Application, now);
                in_flight += SIZE;
                if random.below(100) >= drop {
                    arrivals.insert((now + 50 * MS + random.below(30_000) as u64, number));
                }
                now += 100;
            }
            assert_eq!(it.congestion.in_flight(), in_flight);
            assert!(it.congestion.window() >= 2 * SIZE);
        }
        assert_eq!(ended.len() as u64, it.next_number(Space::Application));
        assert_eq!(it.timer(), None);
    }
}
