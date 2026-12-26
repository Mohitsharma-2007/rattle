//! Tests of resumption (`ticket.rs`, and what `connection.rs` and `client.rs` do with tickets): the client and the
//! server of this crate against each other, with clocks that the tests set, and the server against hellos that the
//! tests write by hand. The client against a server that answers wrongly is in `client_tests.rs`, the keys of the
//! tickets are in `ticket.rs`, and a stranger's client and server are in `connection_openssl.rs` and
//! `client_openssl.rs`.

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use crate::builder::Hello;
    use crate::client::harness::{self as client_harness, Pinned};
    use crate::client::{CertError, CertVerifier, ClientConfig, ClientConnection, Presented, ServerName, Session};
    use crate::client::{Status as ClientStatus, ECDSA_SECP256R1_SHA256};
    use crate::client_auth::harness::Known;
    use crate::client_auth::ClientAuth;
    use crate::client_hello::ClientHello;
    use crate::connection::harness::{self as server_harness, Scripted};
    use crate::connection::{Failed, ServerConfig, ServerConnection, Status};
    use crate::connection_tests::tests::{feed, Client};
    use crate::extension::{self, types, PskOffer};
    use crate::schedule::{EarlySecret, Psk, Transcript};
    use crate::server::ServerHello;
    use crate::ticket::harness::{tickets, Hands, START};
    use crate::ticket::Tickets;
    use crate::AlertDescription as A;

    const MINUTE: u64 = 60_000;

    /// Takes the pinned certificate, and counts how often it was asked for each kind of verdict.
    struct Counting {
        pinned: Pinned,
        full: Arc<AtomicUsize>,
        again: Arc<AtomicUsize>,
        /// What `verify_again` says of a chain that it would otherwise take.
        later: Result<(), CertError>,
    }

    impl CertVerifier for Counting {
        fn schemes(&self) -> &[u16] {
            &[ECDSA_SECP256R1_SHA256]
        }

        fn verify(&self, presented: &Presented<'_>) -> Result<(), CertError> {
            self.full.fetch_add(1, Ordering::SeqCst);
            self.pinned.verify(presented)
        }

        fn verify_again(&self, chain: &[&[u8]], name: &ServerName) -> Result<(), CertError> {
            self.again.fetch_add(1, Ordering::SeqCst);
            self.pinned.verify_again(chain, name).and(self.later)
        }
    }

    fn pinned() -> Pinned {
        Pinned { leaf: server_harness::chain()[0].clone(), key: server_harness::key().verifying_key() }
    }

    /// A server with tickets of an hour, and a client that keeps them: each with the clock that it reads.
    struct World {
        server: Arc<ServerConfig>,
        server_clock: Hands,
        client: Arc<ClientConfig>,
        client_clock: Hands,
        tickets: Arc<Tickets>,
        full: Arc<AtomicUsize>,
        again: Arc<AtomicUsize>,
        /// The seed of the next connection's random source: no two connections have the same key shares.
        seed: u8,
    }

    impl World {
        fn new() -> World {
            World::with(|_, _| {}, Ok(()))
        }

        fn with(change: impl FnOnce(&mut ServerConfig, &mut ClientConfig), later: Result<(), CertError>) -> World {
            let (tickets, server_clock) = tickets();
            let tickets = Arc::new(tickets);
            let mut server = server_harness::config();
            server.tickets = Some(Arc::clone(&tickets));
            let client_clock = Hands::at(START + 5 * MINUTE);
            let (full, again) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
            let verifier = Counting { pinned: pinned(), full: Arc::clone(&full), again: Arc::clone(&again), later };
            let mut client = client_harness::config_for("example.com", Box::new(verifier));
            client.resumption = Some(Box::new(client_clock.clone()));
            change(&mut server, &mut client);
            let (server, client) = (Arc::new(server), Arc::new(client));
            World { server, server_clock, client, client_clock, tickets, full, again, seed: 0 }
        }

        /// How many tickets the newest key of the server has sealed.
        fn tickets_sealed(&self) -> u64 {
            crate::ticket::harness::sealed(&self.tickets)
        }

        fn both(&self, by: u64) {
            self.server_clock.forward(by);
            self.client_clock.forward(by);
        }

        fn server_connection(&mut self) -> ServerConnection {
            self.seed += 1;
            ServerConnection::new(Arc::clone(&self.server), Box::new(Scripted::new(40 + self.seed)))
        }

        fn random(&mut self) -> Box<Scripted> {
            self.seed += 1;
            Box::new(Scripted::new(90 + self.seed))
        }

        /// A full handshake, and the session that the client has afterwards.
        fn first(&mut self) -> (ClientConnection, ServerConnection, Session) {
            let mut client = ClientConnection::new(Arc::clone(&self.client), self.random()).unwrap();
            let mut server = self.server_connection();
            pump(&mut client, &mut server).unwrap();
            assert!(connected(&client, &server) && !client.is_resumed() && !server.is_resumed());
            let session = client.take_session().expect("a ticket came with the server's answer to the Finished");
            (client, server, session)
        }

        /// A connection that offers `session`, and the server's side of it, with the handshake done or failed.
        fn again(&mut self, session: Session) -> (ClientConnection, ServerConnection, Result<(), (bool, Failed)>) {
            let mut client = ClientConnection::resume(session, self.random()).unwrap();
            let mut server = self.server_connection();
            let result = pump(&mut client, &mut server);
            (client, server, result)
        }

        /// `again` for a session that has to end in a full handshake that works, with the server's certificate judged.
        fn falls_back(&mut self, session: Session, why: &str) {
            let before = self.full.load(Ordering::SeqCst);
            let (mut client, mut server, result) = self.again(session);
            assert_eq!(result, Ok(()), "{why}");
            assert!(connected(&client, &server), "{why}");
            assert!(!client.is_resumed() && !server.is_resumed(), "{why}");
            assert_eq!(self.full.load(Ordering::SeqCst), before + 1, "the certificate was not judged: {why}");
            echo(&mut client, &mut server);
        }
    }

    /// Carries bytes between the two until neither has more to say. The error says whether it was the client's.
    fn pump(client: &mut ClientConnection, server: &mut ServerConnection) -> Result<(), (bool, Failed)> {
        for _ in 0..16 {
            let (out, back) = (client.output(), server.output());
            if out.is_empty() && back.is_empty() {
                return Ok(());
            }
            let mut at = 0;
            while at < out.len() {
                at += server.receive(&out[at..]).map_err(|failed| (false, failed))?;
            }
            let mut at = 0;
            while at < back.len() {
                at += client.receive(&back[at..]).map_err(|failed| (true, failed))?;
            }
        }
        panic!("no end");
    }

    fn connected(client: &ClientConnection, server: &ServerConnection) -> bool {
        matches!(client.status(), ClientStatus::Connected { .. }) && matches!(server.status(), Status::Connected { .. })
    }

    fn echo(client: &mut ClientConnection, server: &mut ServerConnection) {
        client.write(b"to the server").unwrap();
        pump(client, server).unwrap();
        assert_eq!(server.read(100), b"to the server");
        server.write(b"to the client").unwrap();
        pump(client, server).unwrap();
        assert_eq!(client.read(100), b"to the client");
    }

    /// The handshake message in the first record of `bytes`.
    fn first_message(bytes: &[u8]) -> Vec<u8> {
        assert_eq!(bytes[0], 22, "a handshake record in the clear");
        bytes[5..5 + usize::from(u16::from_be_bytes([bytes[3], bytes[4]]))].to_vec()
    }

    /// The types of the records in `bytes`.
    fn record_types(bytes: &[u8]) -> Vec<u8> {
        let (mut at, mut kinds) = (0, Vec::new());
        while at < bytes.len() {
            kinds.push(bytes[at]);
            at += 5 + usize::from(u16::from_be_bytes([bytes[at + 3], bytes[at + 4]]));
        }
        kinds
    }

    /// The ticket and the age that the hello of a connection for `session` offers, if it offers any.
    fn offered(session: Session) -> Option<(Vec<u8>, u32)> {
        let mut client = ClientConnection::resume(session, Box::new(Scripted::new(1))).unwrap();
        offer_in(&first_message(&client.output()))
    }

    /// The ticket and the age that a hello of our client offers, if it offers any.
    fn offer_in(message: &[u8]) -> Option<(Vec<u8>, u32)> {
        let hello = ClientHello::parse_message(message).unwrap();
        assert!(hello.extensions.unwrap().get(types::EARLY_DATA).is_none(), "early data is never offered");
        let offers: Vec<PskOffer<'_>> = hello.pre_shared_key?.iter().collect();
        assert_eq!((offers.len(), hello.psk_modes), (1, Some(&[extension::PSK_DHE_KE][..])));
        assert_eq!(hello.before_binders(message).unwrap().len(), message.len() - 35);
        Some((offers[0].identity.to_vec(), offers[0].obfuscated_ticket_age))
    }

    // ----- the trace of RFC 8448 -----

    /// The hello of section 4, read as a server reads it: what `ClientHello` says the binder covers and the binder that
    /// it finds are those that the PSK of the trace checks out with, and with no other.
    #[test]
    fn the_binder_of_rfc_8448_section_4_checks_out_as_the_server_checks_it() {
        use crate::rfc8448::ITEMS;
        use crate::rfc8448_vectors::TRACE_4;
        use crate::testing::{unhex, unhex32};
        let item = ITEMS.iter().find(|i| i.section == 4 && i.kind == "handshake" && i.from == "client").expect("a hello");
        let message = unhex(item.payload);
        let hello = ClientHello::parse_message(&message).unwrap();
        assert_eq!(hello.psk_modes, Some(&[extension::PSK_DHE_KE][..]));
        assert!(hello.extensions.unwrap().get(types::EARLY_DATA).is_some(), "the trace has early data, which we ignore");
        let offers: Vec<PskOffer<'_>> = hello.pre_shared_key.unwrap().iter().collect();
        assert_eq!(offers.len(), 1);
        let covered = hello.before_binders(&message).unwrap();
        let hash = Transcript::new().hash_with(covered);
        let key = |psk: [u8; 32]| EarlySecret::with_psk(&Psk::from_bytes(psk)).binder_key();
        assert!(key(unhex32(TRACE_4.psk)).verify(&hash, offers[0].binder));
        let mut other = unhex32(TRACE_4.psk);
        other[31] ^= 1;
        assert!(!key(other).verify(&hash, offers[0].binder));
        // one byte more or less of the hello, and it does not
        assert!(!key(unhex32(TRACE_4.psk)).verify(&Transcript::new().hash_with(&covered[..covered.len() - 1]), offers[0].binder));
        assert!(!key(unhex32(TRACE_4.psk)).verify(&Transcript::new().hash_with(&message[..covered.len() + 1]), offers[0].binder));
        // and a client of ours makes that binder for that hello: it is written over the place that the trace has it in
        assert_eq!(key(unhex32(TRACE_4.psk)).verify_data(&hash)[..], *offers[0].binder);
    }

    // ----- a good ticket -----

    #[test]
    fn a_good_ticket_resumes_the_session_with_a_fresh_key_exchange_and_no_certificate() {
        let mut world = World::new();
        let (mut one, _, session) = world.first();
        assert!(one.take_session().is_none(), "a session is given once");
        assert_eq!(format!("{session:?}"), "Session { Dns(\"example.com\"), .. }");
        let first_secrets = client_harness::secrets(&one).unwrap();
        world.both(10 * MINUTE);

        let mut client = ClientConnection::resume(session, world.random()).unwrap();
        let mut server = world.server_connection();
        let hello = client.output();
        let parsed_bytes = first_message(&hello);
        let parsed = ClientHello::parse_message(&parsed_bytes).unwrap();
        let last = parsed.extensions.unwrap().iter().last().unwrap();
        assert_eq!(last.kind, types::PRE_SHARED_KEY, "the last extension");
        assert_eq!(parsed.psk_modes, Some(&[1u8][..]), "psk_dhe_ke and nothing else");
        assert!(parsed.key_shares.unwrap().iter().count() == 2, "the shares of a full handshake");
        feed(&mut server, &hello, 1 << 20).unwrap();
        let flight = server.output();
        // ServerHello, the compatibility record, and one record with EncryptedExtensions and Finished: no certificate
        let answer_bytes = first_message(&flight);
        let answer = ServerHello::parse_message(&answer_bytes).unwrap();
        assert_eq!(answer.pre_shared_key, Some(0));
        assert!(answer.key_share.is_some(), "a key exchange with the PSK");
        assert_eq!(record_types(&flight)[..2], [22, 20], "the hello and the compatibility record in the clear");
        assert!(flight.len() < 300, "a flight of {} bytes has a certificate in it", flight.len());
        let mut at = 0;
        while at < flight.len() {
            at += client.receive(&flight[at..]).unwrap();
        }
        pump(&mut client, &mut server).unwrap();
        assert!(connected(&client, &server) && client.is_resumed() && server.is_resumed());
        assert_eq!(client.alpn(), Some(&b"h2"[..]));
        assert_eq!(server.status(), Status::Connected { alpn: Some(b"h2".to_vec()), server_name: Some("example.com".into()) });
        assert_eq!(server.client_certificate(), None);
        echo(&mut client, &mut server);
        // the certificate was judged once, in the full handshake, and asked about again before the session was offered
        assert_eq!((world.full.load(Ordering::SeqCst), world.again.load(Ordering::SeqCst)), (1, 1));
        // the connection remembers the certificates of the session's first handshake
        assert_eq!(client_harness::chain(&client), server_harness::chain());
        assert_eq!(client.peer_certificate(), Some(&server_harness::chain()[0][..]));
        // the keys are new ones
        assert_ne!(client_harness::secrets(&client).unwrap(), first_secrets);

        // and a resumed connection gives a session to come back with, which ends when the first one would have
        let again = client.take_session().expect("a ticket on the resumed connection");
        world.both(10 * MINUTE);
        let (client, server, result) = world.again(again);
        assert_eq!(result, Ok(()));
        assert!(client.is_resumed() && server.is_resumed());
        assert_eq!(client_harness::chain(&client), server_harness::chain());
        assert_eq!((world.full.load(Ordering::SeqCst), world.again.load(Ordering::SeqCst)), (1, 2));
    }

    #[test]
    fn a_ticket_that_is_used_twice_gets_a_key_exchange_of_its_own_each_time() {
        let mut world = World::new();
        // (a `Session` cannot be copied, so the second use of the ticket is a hello written by hand)
        let (ticket, psk) = ticket_and_key(&mut world);
        let hello = hand_made(&ticket, &psk, |_| {}, |_| {});
        let flights: Vec<Vec<u8>> = (0..2)
            .map(|_| {
                let mut server = world.server_connection();
                feed(&mut server, &hello, 1 << 20).unwrap();
                server.output()
            })
            .collect();
        let shares: Vec<Vec<u8>> = flights
            .iter()
            .map(|flight| {
                let message = first_message(flight);
                let answer = ServerHello::parse_message(&message).unwrap();
                assert_eq!(answer.pre_shared_key, Some(0));
                let Some(crate::server::ServerKeyShare::Entry(entry)) = answer.key_share else { panic!("no share") };
                entry.key_exchange.to_vec()
            })
            .collect();
        assert_ne!(shares[0], shares[1], "the same key exchange twice");
    }

    // ----- a client that offers none -----

    #[test]
    fn a_client_that_offers_no_ticket_gets_a_full_handshake_and_a_ticket_only_from_a_server_that_has_them() {
        let mut world = World::new();
        let (mut client, mut server, _) = world.first();
        assert_eq!(world.full.load(Ordering::SeqCst), 1);
        assert_eq!(client_harness::chain(&client), server_harness::chain());
        echo(&mut client, &mut server);
        // the hello of an ordinary connection has no PSK, whatever the configuration keeps
        let mut plain = ClientConnection::new(Arc::clone(&world.client), world.random()).unwrap();
        let hello_bytes = first_message(&plain.output());
        let hello = ClientHello::parse_message(&hello_bytes).unwrap();
        assert!(hello.pre_shared_key.is_none());
        assert_eq!(hello.psk_modes, Some(&[extension::PSK_DHE_KE][..]), "how it would come back with a ticket");
        // a client that keeps no tickets says nothing of them, and so the server sends it none
        let keeps_none = Arc::new(client_harness::config_for("example.com", Box::new(pinned())));
        let mut plain = ClientConnection::new(Arc::clone(&keeps_none), world.random()).unwrap();
        let hello_bytes = first_message(&plain.output());
        assert!(ClientHello::parse_message(&hello_bytes).unwrap().psk_modes.is_none());
        let sent = world.tickets_sealed();
        let mut plain = ClientConnection::new(keeps_none, world.random()).unwrap();
        let mut server = world.server_connection();
        pump(&mut plain, &mut server).unwrap();
        assert!(connected(&plain, &server));
        echo(&mut plain, &mut server);
        assert_eq!(world.tickets_sealed(), sent, "a ticket for a client that named no mode");

        // a server without tickets sends none, and takes none that another server issued
        let (_, _, session) = world.first();
        let without = Arc::new(server_harness::config());
        let mut client = ClientConnection::new(Arc::clone(&world.client), world.random()).unwrap();
        let mut server = ServerConnection::new(Arc::clone(&without), Box::new(Scripted::new(3)));
        pump(&mut client, &mut server).unwrap();
        assert!(connected(&client, &server));
        assert!(client.take_session().is_none(), "a ticket from a server that has none");
        let mut client = ClientConnection::resume(session, world.random()).unwrap();
        let mut server = ServerConnection::new(without, Box::new(Scripted::new(4)));
        pump(&mut client, &mut server).unwrap();
        assert!(connected(&client, &server) && !client.is_resumed() && !server.is_resumed());

        // a client that was not told to keep tickets has no session, though the server sent a ticket
        let mut config = client_harness::config_for("example.com", Box::new(pinned()));
        assert!(config.resumption.is_none(), "off unless asked for");
        config.alpn = vec![b"h2".to_vec()];
        let mut client = ClientConnection::new(Arc::new(config), world.random()).unwrap();
        let mut server = world.server_connection();
        pump(&mut client, &mut server).unwrap();
        assert!(connected(&client, &server));
        assert!(client.take_session().is_none());
        assert!(ServerConfig::new(server_harness::chain(), Box::new(server_harness::Failing)).tickets.is_none());
    }

    #[test]
    fn no_session_is_given_before_the_handshake_is_done_or_after_a_failure() {
        let mut world = World::new();
        let mut client = ClientConnection::new(Arc::clone(&world.client), world.random()).unwrap();
        assert!(client.take_session().is_none());
        let mut server = world.server_connection();
        pump(&mut client, &mut server).unwrap();
        // a record that does not open ends the connection, and its session with it
        assert!(client.receive(&[23, 3, 3, 0, 20, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20]).is_err());
        assert!(client.take_session().is_none());
    }

    // ----- a ticket that is too old -----

    #[test]
    fn a_ticket_that_is_too_old_for_the_server_leads_to_a_full_handshake() {
        let mut world = World::new();
        let (_, _, session) = world.first();
        // one millisecond before the hour the session is resumed
        world.server_clock.forward(60 * MINUTE - 1);
        let (client, server, result) = world.again(session);
        assert_eq!(result, Ok(()));
        assert!(client.is_resumed() && server.is_resumed(), "the last millisecond");
        // at the hour it is not: the client's clock is slow, and it still offers
        let mut world = World::new();
        let (_, _, session) = world.first();
        world.server_clock.forward(60 * MINUTE);
        world.falls_back(session, "an hour after the full handshake");
        // a server whose clock went back to before the session began
        let mut world = World::new();
        world.server_clock.forward(10 * MINUTE);
        let (_, _, session) = world.first();
        world.server_clock.back(1);
        world.falls_back(session, "a session from the future");
        // and one that has no clock any more
        let mut world = World::new();
        let (_, _, session) = world.first();
        world.server_clock.stop();
        let (mut client, server, result) = world.again(session);
        assert_eq!(result, Ok(()));
        assert!(connected(&client, &server) && !server.is_resumed());
        assert!(client.take_session().is_none(), "a ticket from a server without a clock");
    }

    #[test]
    fn a_session_ends_one_lifetime_after_its_full_handshake_however_often_it_is_resumed() {
        let mut world = World::new();
        let (_, _, session) = world.first();
        world.both(40 * MINUTE);
        let (mut client, server, _) = world.again(session);
        assert!(client.is_resumed() && server.is_resumed());
        let mut session = client.take_session().expect("a ticket for the 20 minutes that are left");
        assert_eq!(*client_harness::session_parts(&mut session).1, 20 * MINUTE, "the lifetime that the ticket says");
        world.both(20 * MINUTE - 1);
        let (mut client, server, _) = world.again(session);
        assert!(client.is_resumed() && server.is_resumed(), "the last millisecond");
        assert!(client.take_session().is_none(), "no ticket for less than a second");
        // a client that believes its ticket to be good for longer is not believed
        let mut world = World::new();
        let (_, _, session) = world.first();
        world.both(40 * MINUTE);
        let (mut client, _, _) = world.again(session);
        let mut session = client.take_session().unwrap();
        *client_harness::session_parts(&mut session).1 = 60 * MINUTE;
        world.both(20 * MINUTE);
        world.falls_back(session, "an hour after the full handshake, with a ticket of 40 minutes ago");
    }

    /// A server may give a ticket on every resumed connection, each good for 7 days. The client counts from the full
    /// handshake, where it saw the certificate: 7 days after that it offers nothing, whatever the newest ticket says.
    #[test]
    fn a_client_ends_a_session_seven_days_after_its_full_handshake_whatever_tickets_came_since() {
        const WEEK: u64 = 7 * 24 * 60 * MINUTE;
        let mut world = World::new();
        let began = START + 5 * MINUTE;
        let (_, _, mut session) = world.first();
        assert_eq!(*client_harness::session_first(&mut session), began, "the client's clock at the full handshake");
        world.both(40 * MINUTE);
        let (mut client, _, _) = world.again(session);
        assert!(client.is_resumed());
        let mut session = client.take_session().unwrap();
        assert_eq!(*client_harness::session_first(&mut session), began, "a resumed connection begins no session");
        // the newest ticket is a week younger than the session: one millisecond before the week is over, and at it
        let mut in_its_last = |left: u64| {
            let (_, _, mut session) = world.first();
            let now = *client_harness::session_parts(&mut session).2;
            *client_harness::session_first(&mut session) = now + left - WEEK;
            offered(session).is_some()
        };
        assert!(in_its_last(1), "the last millisecond of the week");
        assert!(!in_its_last(0), "a week after the full handshake");
        // and a session that says it began after now is not offered
        let (_, _, mut session) = world.first();
        *client_harness::session_first(&mut session) += 1;
        assert!(offered(session).is_none(), "a session from the future");
    }

    /// The same week by the time that the process has counted. A clock that was set back makes a session look younger,
    /// and the age of its newest ticket says nothing of when it began.
    #[test]
    fn a_clock_that_was_set_back_does_not_lengthen_a_session_whatever_tickets_came_since() {
        const HOUR: u64 = 60 * MINUTE;
        const DAY: u64 = 24 * HOUR;
        let ago = |by: u64| Instant::now().checked_sub(Duration::from_millis(by));
        if ago(8 * DAY).is_none() {
            println!("skipped: the clock of this system cannot say a time so long before it started");
            return;
        }
        // a resumed connection begins no session by this clock either: its ticket goes with the start of the first one
        let mut world = World::new();
        let (_, _, mut session) = world.first();
        let first_at = ago(HOUR).unwrap();
        *client_harness::session_first_at(&mut session) = first_at;
        let (mut client, _, _) = world.again(session);
        assert!(client.is_resumed());
        let mut session = client.take_session().unwrap();
        assert_eq!(*client_harness::session_first_at(&mut session), first_at, "a new start on a resumed connection");
        // A ticket of 7 days came on day 6 of the session. So many hours later, with a clock that was set back by some
        // hours since, the ticket and the session are both young enough by the clock, and so is the ticket by the time
        // that was counted. The session is not, from the 24th hour on.
        for (hours, back, offer) in [(23, 1, true), (24, 1, false), (30, 24, false)] {
            let (_, _, mut session) = world.first();
            *client_harness::session_first_at(&mut session) = ago(6 * DAY + hours * HOUR).unwrap();
            client_harness::make_older(&mut session, Duration::from_millis(hours * HOUR));
            *client_harness::session_first(&mut session) -= 6 * DAY + (hours - back) * HOUR;
            let (_, lifetime, received) = client_harness::session_parts(&mut session);
            *lifetime = 7 * DAY;
            *received -= (hours - back) * HOUR;
            assert_eq!(offered(session).is_some(), offer, "{hours} hours after the ticket, set back by {back}");
        }
    }

    #[test]
    fn a_client_offers_no_ticket_that_is_too_old_by_its_own_clock_or_from_after_now() {
        let mut world = World::new();
        let (_, _, session) = world.first();
        world.client_clock.forward(17 * MINUTE + 5);
        let (ticket, age) = offered(session).expect("a ticket of 17 minutes");
        assert!(ticket.len() == 74 + "example.com".len());
        // the age is the milliseconds since the ticket came, plus the ticket's own number (the script's bytes)
        let age_add = u32::from_be_bytes([45, 46, 47, 48]);
        assert_eq!(age.wrapping_sub(age_add), (17 * MINUTE + 5) as u32);

        let (_, _, session) = world.first();
        world.client_clock.forward(60 * MINUTE - 1);
        assert!(offered(session).is_some(), "the last millisecond");
        let (_, _, session) = world.first();
        world.client_clock.forward(60 * MINUTE);
        assert!(offered(session).is_none(), "at its lifetime");
        let (_, _, session) = world.first();
        world.client_clock.back(1);
        assert!(offered(session).is_none(), "the clock went back to before the ticket came");
        // (the same for a ticket alone that says so, of a session that began in time)
        let (_, _, mut session) = world.first();
        *client_harness::session_parts(&mut session).2 += 1;
        assert!(offered(session).is_none(), "a ticket from after now");
        // A clock that went back by less makes a ticket look younger. The process has counted the time itself: a
        // ticket of 10 seconds that came 5 seconds ago is offered, and after 10 seconds it is not, whatever the
        // clock says.
        for (seconds, offer) in [(5, true), (10, false)] {
            let (_, _, mut session) = world.first();
            *client_harness::session_parts(&mut session).1 = 10_000;
            client_harness::make_older(&mut session, std::time::Duration::from_secs(seconds));
            assert_eq!(offered(session).is_some(), offer, "{seconds} seconds by the clock of the process");
        }
        let (_, _, session) = world.first();
        world.client_clock.stop();
        assert!(offered(session).is_none(), "no clock");
        // and the connection that does not offer is a full handshake that works
        world.client_clock.set(START);
        let (_, _, session) = world.first();
        world.client_clock.forward(61 * MINUTE);
        world.falls_back(session, "too old for the client");
        assert_eq!(world.again.load(Ordering::SeqCst), 3, "the three that were young enough to ask about");
    }

    #[test]
    fn a_session_is_not_offered_when_the_verifier_no_longer_takes_its_certificate() {
        for refusal in [CertError::Expired, CertError::UnknownIssuer, CertError::NotForName] {
            let mut world = World::with(|_, _| {}, Err(refusal));
            let (_, _, session) = world.first();
            assert!(offered(session).is_none(), "{refusal:?}");
            let (_, _, session) = world.first();
            world.falls_back(session, "the certificate is judged again in a full handshake");
            assert_eq!(world.again.load(Ordering::SeqCst), 2);
        }
        // the chain that is asked about is the one of the first handshake: another one is not taken
        let mut world = World::new();
        let (_, _, mut session) = world.first();
        client_harness::session_chain(&mut session)[0] = vec![0x30, 3, 9, 9, 9];
        assert!(offered(session).is_none());
        // a verifier that knows nothing of resumption resumes nothing
        struct Plain(Pinned);
        impl CertVerifier for Plain {
            fn schemes(&self) -> &[u16] {
                self.0.schemes()
            }
            fn verify(&self, presented: &Presented<'_>) -> Result<(), CertError> {
                self.0.verify(presented)
            }
        }
        let mut world = World::with(|_, client| client.verifier = Box::new(Plain(pinned())), Ok(()));
        let (_, _, session) = world.first();
        assert!(offered(session).is_none(), "the default of verify_again");
    }

    // ----- a ticket that was changed -----

    #[test]
    fn a_ticket_that_was_changed_leads_to_a_full_handshake_and_tells_nothing() {
        let mut world = World::new();
        let (_, _, session) = world.first();
        let length = offered(session).unwrap().0.len();
        for at in [0, 7, 8, 15, 16, 40, length - 17, length - 1] {
            let (_, _, mut session) = world.first();
            client_harness::session_parts(&mut session).0[at] ^= 0x40;
            world.falls_back(session, &format!("byte {at} of the ticket changed"));
        }
        let (_, _, mut session) = world.first();
        client_harness::session_parts(&mut session).0.truncate(length - 1);
        world.falls_back(session, "a ticket cut short");
        let (_, _, mut session) = world.first();
        *client_harness::session_parts(&mut session).0 = b"not a ticket of this server".to_vec();
        world.falls_back(session, "a ticket of somebody else");
        // a ticket of a server with other keys
        let (_, _, session) = world.first();
        let other = Tickets::with(Box::new(Scripted::new(200)), Box::new(world.server_clock.clone()), 3600).unwrap();
        let mut config = server_harness::config();
        config.tickets = Some(Arc::new(other));
        world.server = Arc::new(config);
        world.falls_back(session, "sealed by another server");
    }

    /// A hello written by hand that offers `ticket` with the binder that `psk` gives (or the binder as changed), after
    /// `change` has been applied: what a server does with it is in its first flight.
    fn hand_made(ticket: &[u8], psk: &[u8; 32], change: impl FnOnce(&mut Hello), spoil: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut hello = Hello::tls13();
        hello.set(types::ALPN, extension::write_alpn(&[b"h2"]).unwrap());
        hello.offer_psk(ticket);
        change(&mut hello);
        let mut message = hello.message();
        let parsed = ClientHello::parse_message(&message).unwrap();
        if let Some(offers) = parsed.pre_shared_key {
            let covered = message.len() - offers.binders_len();
            let hash = Transcript::new().hash_with(&message[..covered]);
            let binder = EarlySecret::with_psk(&Psk::from_bytes(*psk)).binder_key().verify_data(&hash);
            let end = message.len();
            message[end - 32..].copy_from_slice(&binder);
        }
        spoil(&mut message);
        let mut record = vec![22, 3, 1, (message.len() >> 8) as u8, message.len() as u8];
        record.extend(message);
        record
    }

    /// The session of a full handshake as a hand-made hello needs it: the ticket and its key.
    fn ticket_and_key(world: &mut World) -> (Vec<u8>, [u8; 32]) {
        let (_, _, mut session) = world.first();
        let psk = client_harness::session_psk(&session);
        (client_harness::session_parts(&mut session).0.clone(), psk)
    }

    /// What the server answers to `hello`: whether its ServerHello takes the PSK, or the alert.
    fn answer(world: &mut World, hello: &[u8]) -> Result<bool, A> {
        let mut server = world.server_connection();
        feed(&mut server, hello, 1 << 20).map_err(|failed| failed.alert.description)?;
        let flight = server.output();
        let message = first_message(&flight);
        let answer = ServerHello::parse_message(&message).unwrap();
        assert!(answer.key_share.is_some(), "an answer without a key exchange");
        let taken = answer.pre_shared_key.is_some();
        // a flight without certificates is short
        assert_eq!(flight.len() < 300, taken);
        Ok(taken)
    }

    #[test]
    fn a_wrong_binder_for_a_ticket_that_opens_is_decrypt_error_and_for_one_that_does_not_is_nothing() {
        let mut world = World::new();
        let (ticket, psk) = ticket_and_key(&mut world);
        assert_eq!(answer(&mut world, &hand_made(&ticket, &psk, |_| {}, |_| {})), Ok(true), "the hand-made hello is good");
        // each byte of the binder counts
        for back in [1, 16, 32] {
            let spoiled = hand_made(&ticket, &psk, |_| {}, |m| {
                let at = m.len() - back;
                m[at] ^= 1;
            });
            assert_eq!(answer(&mut world, &spoiled), Err(A::DecryptError), "byte {back} from the end");
        }
        // the binder of another key, and the right binder for a hello that was changed afterwards (its random)
        assert_eq!(answer(&mut world, &hand_made(&ticket, &[9; 32], |_| {}, |_| {})), Err(A::DecryptError));
        assert_eq!(answer(&mut world, &hand_made(&ticket, &psk, |_| {}, |m| m[10] ^= 1)), Err(A::DecryptError));
        // the alert is the last thing that the server says
        let mut server = world.server_connection();
        let failed = feed(&mut server, &hand_made(&ticket, &[9; 32], |_| {}, |_| {}), 1 << 20).unwrap_err();
        assert_eq!((failed.alert.description, failed.from_peer), (A::DecryptError, false));
        assert_eq!(record_types(&server.output()), [21]);
        // a ticket that does not open: the binder is not looked at, right or wrong
        let mut changed = ticket.clone();
        changed[20] ^= 1;
        assert_eq!(answer(&mut world, &hand_made(&changed, &psk, |_| {}, |_| {})), Ok(false));
        assert_eq!(answer(&mut world, &hand_made(&changed, &[9; 32], |_| {}, |_| {})), Ok(false));
        // a ticket that is too old and has a wrong binder: the binder comes first
        world.server_clock.forward(60 * MINUTE);
        assert_eq!(answer(&mut world, &hand_made(&ticket, &psk, |_| {}, |_| {})), Ok(false), "too old");
        assert_eq!(answer(&mut world, &hand_made(&ticket, &[9; 32], |_| {}, |_| {})), Err(A::DecryptError));
    }

    #[test]
    fn a_psk_without_a_key_exchange_is_never_taken_and_early_data_is_ignored() {
        let mut world = World::new();
        let (ticket, psk) = ticket_and_key(&mut world);
        let modes = |modes: &'static [u8]| move |h: &mut Hello| h.set(types::PSK_KEY_EXCHANGE_MODES, [&[modes.len() as u8][..], modes].concat());
        // psk_ke alone: a full handshake, whatever the binder is
        assert_eq!(answer(&mut world, &hand_made(&ticket, &psk, modes(&[0]), |_| {})), Ok(false));
        assert_eq!(answer(&mut world, &hand_made(&ticket, &[9; 32], modes(&[0]), |_| {})), Ok(false));
        assert_eq!(answer(&mut world, &hand_made(&ticket, &psk, modes(&[7, 0]), |_| {})), Ok(false), "an unknown mode");
        // psk_dhe_ke among others, in any place: resumed, with a key exchange (`answer` checks the share)
        assert_eq!(answer(&mut world, &hand_made(&ticket, &psk, modes(&[0, 1]), |_| {})), Ok(true));
        assert_eq!(answer(&mut world, &hand_made(&ticket, &psk, modes(&[1, 0]), |_| {})), Ok(true));
        // a hello with early_data: the session is resumed, nothing in the answer speaks of early data, and data that
        // comes before the Finished is refused as from any client
        let early = |h: &mut Hello| {
            let at = h.extensions.len() - 1;
            h.extensions.insert(at, (types::EARLY_DATA, Vec::new()));
        };
        let hello = hand_made(&ticket, &psk, early, |_| {});
        assert_eq!(answer(&mut world, &hello), Ok(true));
        let mut server = world.server_connection();
        feed(&mut server, &hello, 1 << 20).unwrap();
        server.output();
        let early_record = [&[23u8, 3, 3, 0, 24][..], &[7; 24]].concat();
        assert!(feed(&mut server, &early_record, 1 << 20).is_err(), "early data was taken");
        assert!(server.read(100).is_empty());
    }

    #[test]
    fn a_session_is_resumed_only_for_the_server_name_that_it_began_with_and_by_its_first_identity() {
        let mut world = World::new();
        let (ticket, psk) = ticket_and_key(&mut world);
        let name = |name: &'static str| move |h: &mut Hello| h.set(types::SERVER_NAME, extension::write_server_name(name).unwrap());
        assert_eq!(answer(&mut world, &hand_made(&ticket, &psk, name("example.com"), |_| {})), Ok(true));
        assert_eq!(answer(&mut world, &hand_made(&ticket, &psk, name("example.org"), |_| {})), Ok(false));
        assert_eq!(answer(&mut world, &hand_made(&ticket, &psk, |h| h.remove(types::SERVER_NAME), |_| {})), Ok(false));
        // the application protocol is chosen anew: a session of h2 is resumed by a hello that has only http/1.1
        let other = |h: &mut Hello| h.set(types::ALPN, extension::write_alpn(&[b"http/1.1"]).unwrap());
        let hello = hand_made(&ticket, &psk, other, |_| {});
        let mut server = world.server_connection();
        feed(&mut server, &hello, 1 << 20).unwrap();
        assert!(ServerHello::parse_message(&first_message(&server.output())).unwrap().pre_shared_key.is_some());
        // two identities: the first is the one that is looked at. A stranger's first: a full handshake.
        let two = |first: &'static [u8], second: Vec<u8>| {
            move |h: &mut Hello| {
                let offers = [
                    PskOffer { identity: first, obfuscated_ticket_age: 0, binder: &[0; 32] },
                    PskOffer { identity: &second, obfuscated_ticket_age: 0, binder: &[0; 32] },
                ];
                h.set(types::PRE_SHARED_KEY, extension::write_offered_psks(&offers).unwrap());
            }
        };
        assert_eq!(answer(&mut world, &hand_made(b"a stranger", &psk, two(b"a stranger", ticket.clone()), |_| {})), Ok(false));
    }

    // ----- a server that asks for certificates, a retry, QUIC -----

    #[test]
    fn a_server_that_asks_for_certificates_issues_no_ticket_and_takes_none() {
        let mut world = World::new();
        let (ticket, psk) = ticket_and_key(&mut world);
        let known = || Box::new(Known { leaf: vec![0x30, 1, 1], key: server_harness::key().verifying_key() });
        for client_auth in [ClientAuth::Optional(known()), ClientAuth::Required(known())] {
            // the same keys, so the ticket opens: it is the setting that refuses
            let mut config = server_harness::config();
            config.tickets = Some(Arc::clone(&world.tickets));
            config.client_auth = client_auth;
            world.server = Arc::new(config);
            let hello = hand_made(&ticket, &psk, |_| {}, |_| {});
            assert_eq!(answer(&mut world, &hello), Ok(false));
            // the full flight asks for the certificate, and waits for it
            let mut server = world.server_connection();
            feed(&mut server, &hello, 1 << 20).unwrap();
            assert!(server.output().len() > 300);
            assert_eq!(server.status(), Status::Handshaking);
        }
        // and a client that is let in without a certificate gets no ticket
        let mut config = server_harness::config();
        config.tickets = Some(Arc::clone(&world.tickets));
        config.client_auth = ClientAuth::Optional(known());
        let mut server = ServerConnection::new(Arc::new(config), Box::new(Scripted::new(40)));
        let mut client = Client::new();
        client.hold = true;
        client.takes_tickets = true;
        let hello = client.hello();
        feed(&mut server, &hello, 1 << 20).unwrap();
        client.process(&server.output(), 1 << 20);
        assert!(client.request.is_some());
        let mut sent = client.say(&[11, 0, 0, 4, 0, 0, 0, 0]);
        sent.extend(client.finish());
        feed(&mut server, &sent, 1 << 20).unwrap();
        assert!(matches!(server.status(), Status::Connected { .. }));
        client.process(&server.output(), 1 << 20);
        assert!(client.tickets.is_empty(), "a ticket from a server that asks who its clients are");
        // the same client and a server that does not ask: one ticket, with nothing in it of early data
        let mut config = server_harness::config();
        config.tickets = Some(Arc::clone(&world.tickets));
        let mut server = ServerConnection::new(Arc::new(config), Box::new(Scripted::new(40)));
        let mut client = Client::new();
        client.takes_tickets = true;
        let hello = client.hello();
        feed(&mut server, &hello, 1 << 20).unwrap();
        crate::connection_tests::tests::run(&mut server, &mut client, 1 << 20);
        assert_eq!(client.types, [2, 8, 11, 15, 20, 4]);
        let ticket = crate::ticket::NewSessionTicket::parse(&client.tickets[0]).unwrap();
        assert_eq!((ticket.lifetime, ticket.nonce, ticket.extensions.iter().count()), (3600, &[0u8][..], 0));
    }

    #[test]
    fn after_a_hello_retry_request_the_binder_is_made_again_and_the_session_is_resumed() {
        let mut world = World::with(|_, client| client.ask_for_retry = true, Ok(()));
        let (first, _, session) = world.first();
        assert!(client_harness::retried(&first));
        let mut client = ClientConnection::resume(session, world.random()).unwrap();
        let mut server = world.server_connection();
        let hello = client.output();
        let first_bytes = first_message(&hello);
        feed(&mut server, &hello, 1 << 20).unwrap();
        let request = server.output();
        assert!(ServerHello::parse_message(&first_message(&request)).unwrap().is_hello_retry_request());
        let mut at = 0;
        while at < request.len() {
            at += client.receive(&request[at..]).unwrap();
        }
        let second = client.output();
        let second_bytes = first_message(&second);
        let (one, two) = (ClientHello::parse_message(&first_bytes).unwrap(), ClientHello::parse_message(&second_bytes).unwrap());
        let (one, two) = (one.pre_shared_key.unwrap().iter().next().unwrap(), two.pre_shared_key.unwrap().iter().next().unwrap());
        assert_eq!(one.identity, two.identity);
        assert_ne!(one.binder, two.binder, "the binder of the first hello again");
        let last = ClientHello::parse_message(&second_bytes).unwrap().extensions.unwrap().iter().last().unwrap().kind;
        assert_eq!(last, types::PRE_SHARED_KEY, "after the key share that was asked for");
        feed(&mut server, &second, 1 << 20).unwrap();
        pump(&mut client, &mut server).unwrap();
        assert!(connected(&client, &server) && client.is_resumed() && server.is_resumed());
        assert!(client_harness::retried(&client));
        echo(&mut client, &mut server);

        // a second hello with the binder of the first one (over the hello alone) is refused
        let (_, _, session) = world.first();
        let mut client = ClientConnection::resume(session, world.random()).unwrap();
        let mut server = world.server_connection();
        let hello = client.output();
        feed(&mut server, &hello, 1 << 20).unwrap();
        let request = server.output();
        let mut at = 0;
        while at < request.len() {
            at += client.receive(&request[at..]).unwrap();
        }
        let mut second = client.output();
        let (stale, end) = (first_message(&hello), second.len());
        second[end - 32..].copy_from_slice(&stale[stale.len() - 32..]);
        assert_eq!(feed(&mut server, &second, 1 << 20).unwrap_err().alert.description, A::DecryptError);
    }

    /// A connection that offers `session` to a server that asks for a second hello, with `between` done to the clocks
    /// and to the session before the request arrives: both sides at the end, and the two hellos.
    fn with_a_retry(
        world: &mut World,
        session: Session,
        between: impl FnOnce(&World, &mut Session),
    ) -> (ClientConnection, ServerConnection, Vec<u8>, Vec<u8>) {
        let mut client = ClientConnection::resume(session, world.random()).unwrap();
        let mut server = world.server_connection();
        let hello = client.output();
        feed(&mut server, &hello, 1 << 20).unwrap();
        let request = server.output();
        between(world, client_harness::offered_session(&mut client));
        let mut at = 0;
        while at < request.len() {
            at += client.receive(&request[at..]).unwrap();
        }
        let second = client.output();
        // (the server refuses a second hello that differs from the first in what may not change)
        feed(&mut server, &second, 1 << 20).unwrap();
        pump(&mut client, &mut server).unwrap();
        assert!(connected(&client, &server) && client_harness::retried(&client));
        (client, server, first_message(&hello), first_message(&second))
    }

    #[test]
    fn the_second_hello_offers_the_ticket_with_the_age_that_it_has_then() {
        let mut world = World::with(|_, client| client.ask_for_retry = true, Ok(()));
        let (_, _, session) = world.first();
        world.client_clock.forward(17 * MINUTE);
        let later = |world: &World, _: &mut Session| world.client_clock.forward(20_005);
        let (mut client, mut server, one, two) = with_a_retry(&mut world, session, later);
        let (one, two) = (offer_in(&one).expect("an offer"), offer_in(&two).expect("an offer again"));
        assert_eq!(one.0, two.0, "the same ticket");
        assert_eq!(two.1.wrapping_sub(one.1), 20_005, "the milliseconds between the two hellos");
        // the server has checked the binder of the second hello, with that age in it, and taken the session
        assert!(client.is_resumed() && server.is_resumed());
        echo(&mut client, &mut server);
        assert_eq!(world.again.load(Ordering::SeqCst), 2, "the verifier is asked before each hello");
    }

    #[test]
    fn a_session_that_may_not_be_offered_any_more_is_left_out_of_the_second_hello() {
        type Between = fn(&World, &mut Session);
        let cases: [(&str, bool, Between); 7] = [
            ("the last millisecond of the ticket", true, |world, _| world.client_clock.forward(60 * MINUTE - 1)),
            ("the ticket at its lifetime", false, |world, _| world.client_clock.forward(60 * MINUTE)),
            ("the ticket at its lifetime, as the process counts", false, |_, session| {
                *client_harness::session_parts(session).1 = 10_000;
                client_harness::make_older(session, Duration::from_secs(10));
            }),
            ("a clock that went back to before the ticket", false, |world, _| world.client_clock.back(1)),
            ("no clock", false, |world, _| world.client_clock.stop()),
            ("a week after the full handshake", false, |_, session| {
                *client_harness::session_first(session) -= 7 * 24 * 60 * MINUTE;
            }),
            ("a certificate that the verifier no longer takes", false, |_, session| {
                client_harness::session_chain(session)[0] = vec![0x30, 3, 9, 9, 9];
            }),
        ];
        for (why, offer, between) in cases {
            let mut world = World::with(|_, client| client.ask_for_retry = true, Ok(()));
            let (_, _, session) = world.first();
            let (mut client, mut server, one, two) = with_a_retry(&mut world, session, between);
            assert!(offer_in(&one).is_some(), "{why}");
            assert_eq!(offer_in(&two).is_some(), offer, "{why}");
            assert_eq!((client.is_resumed(), server.is_resumed()), (offer, offer), "{why}");
            // without the session the certificate is judged again, and both sides have the keys of that handshake
            assert_eq!(world.full.load(Ordering::SeqCst), if offer { 1 } else { 2 }, "{why}");
            assert_eq!(client.peer_certificate(), Some(&server_harness::chain()[0][..]), "{why}");
            echo(&mut client, &mut server);
        }
    }

    #[test]
    fn over_quic_no_ticket_is_issued_kept_or_taken() {
        use crate::quic::{Level, Output, QuicHandshake};
        let mut world = World::new();
        let (ticket, psk) = ticket_and_key(&mut world);
        let outputs = |side: &mut QuicHandshake| {
            let mut all = Vec::new();
            while let Some(output) = side.next_output() {
                if let Output::Crypto { level, bytes } = output {
                    all.push((level, bytes));
                }
            }
            all
        };
        let mut client = QuicHandshake::client(Arc::clone(&world.client), world.random(), b"client".to_vec()).unwrap();
        let mut server =
            QuicHandshake::server(Arc::clone(&world.server), Box::new(Scripted::new(40)), b"server".to_vec()).unwrap();
        let mut from_server = Vec::new();
        for _ in 0..6 {
            for (level, bytes) in outputs(&mut client) {
                server.receive(level, &bytes).unwrap();
            }
            let back = outputs(&mut server);
            for (level, bytes) in &back {
                client.receive(*level, bytes).unwrap();
            }
            from_server.extend(back);
        }
        assert!(client.is_complete() && server.is_complete());
        assert!(from_server.iter().all(|(level, _)| *level != Level::Application), "a ticket over QUIC");
        // the client has `resumption` set, and over QUIC it keeps neither the secret of a session nor a ticket
        let ticket_of_another = crate::ticket::write_new_session_ticket(3600, 1, &[0], b"a ticket").unwrap();
        client.receive(Level::Application, &ticket_of_another).unwrap();
        assert!(!client.keeps_tickets());
        // a hello with a ticket of the same keys: the full flight
        let mut hello = hand_made(&ticket, &psk, |h| {
            h.session_id = Vec::new();
            h.suites = vec![0x13, 0x03];
            let at = h.extensions.len() - 2;
            h.extensions.insert(at, (types::QUIC_TRANSPORT_PARAMETERS, b"client".to_vec()));
        }, |_| {});
        hello.drain(..5);
        let mut server =
            QuicHandshake::server(Arc::clone(&world.server), Box::new(Scripted::new(41)), b"server".to_vec()).unwrap();
        server.receive(Level::Initial, &hello).unwrap();
        let flight = outputs(&mut server);
        let answer = ServerHello::parse_message(&flight[0].1).unwrap();
        assert!(answer.pre_shared_key.is_none());
        assert!(flight[1].1.len() > 120, "a flight with the certificate");
    }
}
