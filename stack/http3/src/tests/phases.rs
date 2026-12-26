use crate::quic::error::{Discard, ErrorCode};
use crate::quic::header::{self, Header, Packet};
use crate::quic::phases::Phases;
use crate::quic::protect::{Keys, OpenError, Suite};

/// Two sides whose keys fit each other.
fn sides() -> (Phases, Phases) {
    let key = |byte| Keys::new(Suite::ChaCha20Poly1305, &[byte; 32]);
    let (mut a, mut b) = (Phases::default(), Phases::default());
    a.set_writing(key(1));
    b.set_reading(key(1));
    b.set_writing(key(2));
    a.set_reading(key(2));
    (a, b)
}

fn seal(from: &mut Phases, number: u64, has_ack: bool) -> Vec<u8> {
    let (keys, key_phase) = from.sealing().unwrap();
    let header = Header::OneRtt { dcid: Vec::new(), spin: false, key_phase };
    let packet = keys.seal(&header, number, 4, &[1]).unwrap();
    from.on_sent(number, has_ack);
    packet
}

/// The generation of the keys that opened the packet.
fn open(to: &mut Phases, packet: &[u8], largest: u64, now: u64) -> Result<u64, OpenError> {
    let Ok((Packet::Protected(it), _)) = header::read(packet, 0) else { panic!() };
    to.open(packet, it.number_at, Some(largest), now, 10).map(|it| it.1)
}

fn is_violation(result: Result<u64, OpenError>) -> bool {
    matches!(result, Err(OpenError::Close(it)) if it.code == ErrorCode::KEY_UPDATE_ERROR)
}

/// A side that updates its keys whenever the test wants.
fn force(it: &mut Phases, number: u64, generation: u64) {
    it.on_ack(number, generation).unwrap();
    assert!(it.update());
}

#[test]
fn an_update_is_answered_with_new_keys() {
    let (mut a, mut b) = sides();
    let old = seal(&mut a, 0, false);
    let late = seal(&mut a, 1, false);
    assert!(!a.update(), "no packet with the first keys arrived");
    force(&mut a, 0, 0);
    let new = seal(&mut a, 2, false);
    assert_eq!(a.sealed(), 1);
    assert_eq!(open(&mut b, &old, 0, 0), Ok(0));
    assert_eq!(b.timer(), None);
    assert_eq!(open(&mut b, &new, 0, 100), Ok(1));
    assert!(b.sealing().unwrap().1, "the answer has the new keys");
    // Late packets open until three probe periods later.
    assert_eq!(b.timer(), Some(130));
    b.on_timeout(129);
    assert_eq!(open(&mut b, &late, 2, 129), Ok(0));
    b.on_timeout(130);
    assert_eq!(open(&mut b, &late, 2, 130), Err(OpenError::Discard(Discard::Forged)));
    // The answer settles it for the first side, which may go on when it is acknowledged
    // and the keys before are gone.
    let answer = seal(&mut b, 0, true);
    assert_eq!(open(&mut a, &answer, 0, 140), Ok(1));
    assert!(!a.update());
    a.on_ack(2, 1).unwrap();
    assert!(!a.update());
    a.on_timeout(170);
    assert!(a.update());
    assert!(!a.update());
}

#[test]
fn nothing_opens_without_keys() {
    let (mut a, _) = sides();
    let packet = seal(&mut a, 0, false);
    assert_eq!(open(&mut Phases::default(), &packet, 0, 0), Err(OpenError::Discard(Discard::NoKeys)));
    assert!(Phases::default().sealing().is_none() && !Phases::default().update());
}

#[test]
fn older_keys_on_a_higher_number_are_an_error() {
    // Seen after the new keys.
    let (mut a, mut b) = sides();
    let mut slow = a.clone();
    let first = seal(&mut a, 0, false);
    open(&mut b, &first, 0, 0).unwrap();
    force(&mut a, 0, 0);
    let new = seal(&mut a, 5, false);
    let (mut seen_before, before) = (b.clone(), seal(&mut slow, 6, false));
    open(&mut b, &new, 0, 0).unwrap();
    assert!(is_violation(open(&mut b, &before, 5, 0)));
    // Seen before them.
    open(&mut seen_before, &before, 0, 0).unwrap();
    assert!(is_violation(open(&mut seen_before, &new, 6, 0)));
    // Between a late packet with the old keys and one with the new ones.
    let (mut a, mut b) = sides();
    let mut slow = a.clone();
    seal(&mut a, 0, false);
    force(&mut a, 0, 0);
    let (low, high) = (seal(&mut a, 5, false), seal(&mut a, 9, false));
    open(&mut b, &high, 0, 0).unwrap();
    assert_eq!(open(&mut b, &seal(&mut slow, 7, false), 9, 0), Ok(0));
    assert!(is_violation(open(&mut b, &low, 9, 0)));
}

#[test]
fn a_second_update_waits_for_an_answer_to_the_first() {
    for has_answer in [true, false] {
        let (mut a, mut b) = sides();
        for number in 0..3 {
            let packet = seal(&mut a, number, true);
            let result = open(&mut b, &packet, number, 0);
            if number == 2 && !has_answer {
                assert!(is_violation(result));
                break;
            }
            assert_eq!(result, Ok(number));
            // Any packet of the other side, but only an ACK frame is an answer.
            let answer = seal(&mut b, number, has_answer);
            open(&mut a, &answer, number, 100 * number).unwrap();
            a.on_timeout(u64::MAX);
            force(&mut a, number, number);
        }
    }
}

#[test]
fn an_acknowledgment_of_new_keys_has_to_have_them() {
    let (mut a, _) = sides();
    seal(&mut a, 0, false);
    force(&mut a, 0, 0);
    seal(&mut a, 1, false);
    // Packet 0 had the old keys, so that says nothing.
    assert!(a.on_ack(0, 0).is_ok());
    assert!(a.on_ack(1, 1).is_ok());
    assert_eq!(a.on_ack(1, 0).unwrap_err().code, ErrorCode::KEY_UPDATE_ERROR);
}

#[test]
fn a_changed_packet_updates_nothing() {
    let (mut a, mut b) = sides();
    seal(&mut a, 0, false);
    force(&mut a, 0, 0);
    let new = seal(&mut a, 1, false);
    let mut bad = new.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert_eq!(open(&mut b, &bad, 0, 0), Err(OpenError::Discard(Discard::Forged)));
    assert!(!b.sealing().unwrap().1);
    assert_eq!(open(&mut b, &new, 0, 0), Ok(1));
}
