//! `TlsStream` over loopback sockets, against `ServerConnection` in a thread of the test. Each claim of the module
//! doc has a test here: truncation (in the handshake and after it), `close_notify` on `close` and on drop, a
//! deadline for the socket, a failure that stays one, and no byte lost or doubled by a timeout.

#[cfg(test)]
mod tests {
    use std::io::{self, Read, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use crate::client::harness::{self, Pinned};
    use crate::client::{CertVerifier, ClientConfig};
    use crate::connection::harness::{self as server_harness, Scripted};
    use crate::connection::{EcdsaP256, Failed, Limits, ServerConfig, ServerConnection, Status as ServerStatus};
    use crate::error::AlertDescription;
    use crate::stream::{ConnectError, Error, TlsStream, Timeouts};

    fn pinned() -> Box<dyn CertVerifier> {
        Box::new(Pinned { leaf: server_harness::chain()[0].clone(), key: server_harness::key().verifying_key() })
    }

    fn client_config() -> Arc<ClientConfig> {
        Arc::new(harness::config(pinned()))
    }

    fn server_config(limits: Limits) -> Arc<ServerConfig> {
        let mut config = ServerConfig::new(server_harness::chain(), Box::new(EcdsaP256(server_harness::key())));
        config.alpn = vec![b"h2".to_vec()];
        config.limits = limits;
        Arc::new(config)
    }

    fn listen() -> (TcpListener, SocketAddr) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        (listener, address)
    }

    fn soon(seconds: u64) -> Option<Instant> {
        Some(Instant::now() + Duration::from_secs(seconds))
    }

    /// The server's side of a connection: the socket and the state machine.
    struct Peer {
        tcp: TcpStream,
        conn: ServerConnection,
        /// How the connection failed, if it did (the client's alert, say).
        failed: Option<Failed>,
    }

    impl Peer {
        fn new(tcp: TcpStream, limits: Limits) -> Peer {
            tcp.set_nodelay(true).unwrap();
            tcp.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            Peer { tcp, conn: ServerConnection::new(server_config(limits), Box::new(Scripted::new(40))), failed: None }
        }

        /// One read from the socket handed to the state machine; what it has to say goes out. `Ok(0)`: the end.
        fn step(&mut self) -> io::Result<usize> {
            let mut buf = [0u8; 4096];
            let n = self.tcp.read(&mut buf)?;
            let mut at = 0;
            while at < n {
                match self.conn.receive(&buf[at..n]) {
                    Ok(taken) => at += taken,
                    Err(failed) => {
                        self.failed = Some(failed);
                        let _ = self.send();
                        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{failed:?}")));
                    }
                }
            }
            self.send()?;
            Ok(n)
        }

        fn send(&mut self) -> io::Result<()> {
            let out = self.conn.output();
            self.tcp.write_all(&out)
        }

        fn handshake(&mut self) {
            // (`Closing`: the client's whole answer, its close_notify too, came in one read)
            while !matches!(self.conn.status(), ServerStatus::Connected { .. } | ServerStatus::Closing) {
                assert!(self.step().expect("the server reads") > 0, "the client went away in the handshake");
            }
        }

        fn write(&mut self, data: &[u8]) {
            let mut at = 0;
            while at < data.len() {
                at += self.conn.write(&data[at..]).unwrap();
                self.send().unwrap();
            }
        }

        fn read_all_until_close(&mut self) -> (Vec<u8>, bool) {
            let mut got = Vec::new();
            loop {
                got.extend(self.conn.read(1 << 20));
                if self.conn.end_of_input().is_ok() {
                    return (got, true);
                }
                match self.step() {
                    Ok(0) | Err(_) => {
                        got.extend(self.conn.read(1 << 20));
                        return (got, self.conn.end_of_input().is_ok());
                    }
                    Ok(_) => {}
                }
            }
        }
    }

    /// Runs `script` against the first connection, in a thread; the client's address and the thread.
    fn serve<T: Send + 'static>(script: impl FnOnce(Peer) -> T + Send + 'static) -> (SocketAddr, JoinHandle<T>) {
        serve_with(Limits::default(), script)
    }

    fn serve_with<T: Send + 'static>(
        limits: Limits,
        script: impl FnOnce(Peer) -> T + Send + 'static,
    ) -> (SocketAddr, JoinHandle<T>) {
        let (listener, address) = listen();
        let handle = thread::spawn(move || script(Peer::new(listener.accept().unwrap().0, limits)));
        (address, handle)
    }

    fn connect(address: SocketAddr) -> Result<TlsStream<TcpStream>, ConnectError> {
        let tcp = TcpStream::connect(address).unwrap();
        TlsStream::connect_with(tcp, client_config(), Box::new(Scripted::new(90)), soon(20))
    }

    #[test]
    fn a_hundred_thousand_bytes_go_out_and_come_back_and_the_close_is_clean_both_ways() {
        let (address, server) = serve(|mut peer| {
            peer.handshake();
            let (got, closed) = peer.read_all_until_close();
            peer.write(&got);
            peer.conn.close();
            peer.send().unwrap();
            (got.len(), closed)
        });
        let mut stream = connect(address).unwrap();
        assert_eq!(stream.alpn(), Some(b"h2".to_vec()));
        assert_eq!(stream.peer_certificate(), Some(&server_harness::chain()[0][..]));
        let data: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        stream.write_all(&data).unwrap();
        stream.close().unwrap();
        // The echo ends with the server's close_notify: that is an end of the data and no error.
        let mut back = Vec::new();
        stream.read_to_end(&mut back).unwrap();
        assert_eq!(back, data);
        assert_eq!(server.join().unwrap(), (100_000, true));
    }

    #[test]
    fn the_end_of_the_socket_without_a_close_notify_is_a_truncation_not_an_end_of_the_data() {
        let (address, server) = serve(|mut peer| {
            peer.handshake();
            peer.write(&[7u8; 5000]);
            // No close_notify: the socket just ends.
            drop(peer.tcp);
        });
        let mut stream = connect(address).unwrap();
        let mut got = Vec::new();
        let error = stream.read_to_end(&mut got).unwrap_err();
        server.join().unwrap();
        assert_eq!(got, vec![7u8; 5000], "what came before the cut is still read");
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(stream.error(), Some(Error::Truncated));
        assert!(error.to_string().contains("close_notify"), "{error}");
    }

    #[test]
    fn a_close_notify_ends_the_data_although_the_socket_stays_open() {
        let (done, wait) = mpsc::channel::<()>();
        let (address, server) = serve(move |mut peer| {
            peer.handshake();
            peer.write(&[3u8; 1000]);
            peer.conn.close();
            peer.send().unwrap();
            // The socket stays open until the client has read: one that waits for its end is stuck for ten seconds.
            let _ = wait.recv_timeout(Duration::from_secs(10));
        });
        let mut stream = connect(address).unwrap();
        let started = Instant::now();
        let mut got = Vec::new();
        stream.read_to_end(&mut got).unwrap();
        assert_eq!(got, vec![3u8; 1000]);
        assert!(started.elapsed() < Duration::from_secs(5), "the read waited for the end of the socket: {:?}", started.elapsed());
        drop(done);
        assert_eq!(stream.error(), None);
        drop(stream);
        server.join().unwrap();
    }

    #[test]
    fn the_end_of_the_socket_inside_the_handshake_is_a_truncation_too() {
        // Before the first byte of the server's flight, and after a few.
        for bytes_before_the_cut in [0usize, 60] {
            let (address, server) = serve(move |mut peer| {
                // The hello is read in both cases: a socket that is closed with unread bytes sends a reset, not an end.
                let mut buf = [0u8; 4096];
                let n = peer.tcp.read(&mut buf).unwrap();
                if bytes_before_the_cut > 0 {
                    // Send only the first bytes of the answer.
                    peer.conn.receive(&buf[..n]).unwrap();
                    let out = peer.conn.output();
                    peer.tcp.write_all(&out[..bytes_before_the_cut.min(out.len())]).unwrap();
                }
                drop(peer.tcp);
            });
            let error = connect(address).unwrap_err();
            server.join().unwrap();
            assert!(matches!(error, ConnectError::Tls(Error::Truncated)), "cut after {bytes_before_the_cut} bytes: {error}");
        }
    }

    #[test]
    fn a_close_notify_in_the_middle_of_the_handshake_is_not_a_finished_handshake() {
        let (address, server) = serve(|mut peer| {
            // (the hello is read and not answered)
            peer.tcp.read(&mut [0u8; 4096]).unwrap();
            // An unprotected close_notify (level warning, description 0) where the ServerHello should be.
            peer.tcp.write_all(&[0x15, 3, 3, 0, 2, 1, 0]).unwrap();
            let mut rest = Vec::new();
            let _ = peer.tcp.read_to_end(&mut rest);
        });
        let error = connect(address).unwrap_err();
        let ConnectError::Tls(Error::Failed(failed)) = error else { panic!("{error}") };
        assert!(failed.from_peer);
        server.join().unwrap();
    }

    #[test]
    fn a_refused_certificate_sends_the_alert_and_the_error_says_which() {
        let (address, server) = serve(|mut peer| {
            // The handshake cannot finish: the client sends its alert instead of its Finished.
            while let Ok(n) = peer.step() {
                assert!(n > 0, "the client went away without an alert");
            }
            peer.failed
        });
        let wrong = Pinned { leaf: vec![0x30, 0, 0], key: server_harness::key().verifying_key() };
        let config = Arc::new(harness::config(Box::new(wrong)));
        let tcp = TcpStream::connect(address).unwrap();
        let error = TlsStream::connect_with(tcp, config, Box::new(Scripted::new(90)), soon(20)).unwrap_err();
        let ConnectError::Tls(Error::Failed(failed)) = error else { panic!("{error}") };
        assert_eq!((failed.alert.description, failed.from_peer), (AlertDescription::UnknownCa, false));
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("no path to a trusted root"), "{error}");
        // The server got the alert.
        let heard = server.join().unwrap().expect("the server heard an alert");
        assert_eq!((heard.alert.description, heard.from_peer), (AlertDescription::UnknownCa, true));
    }

    #[test]
    fn after_a_failure_every_call_gives_the_same_error() {
        let (address, server) = serve(|mut peer| {
            peer.handshake();
            // An alert in the clear after the handshake: a fatal `internal_error` (80).
            peer.tcp.write_all(&[0x15, 3, 3, 0, 2, 2, 80]).unwrap();
            let mut rest = Vec::new();
            let _ = peer.tcp.read_to_end(&mut rest);
        });
        let mut stream = connect(address).unwrap();
        let first = stream.read(&mut [0u8; 10]).unwrap_err();
        let Some(Error::Failed(failed)) = stream.error() else { panic!("{first}") };
        // (a plain alert after the handshake has protected the records is not an alert to trust: it is a fault)
        assert_eq!(failed.alert.description, AlertDescription::UnexpectedMessage);
        assert!(first.to_string().contains("UnexpectedMessage"), "{first}");
        let kept = stream.error();
        for second in [stream.read(&mut [0u8; 10]).unwrap_err(), stream.write(b"x").unwrap_err()] {
            assert_eq!(stream.error(), kept);
            assert_eq!(second.to_string(), first.to_string());
            assert_eq!(second.kind(), first.kind());
        }
        drop(stream);
        server.join().unwrap();
    }

    #[test]
    fn a_connect_to_a_server_that_says_nothing_ends_at_the_deadline() {
        // The server takes the connection and says nothing, for longer than the deadline and shorter than a hang.
        let (address, server) = serve(|peer| {
            thread::sleep(Duration::from_secs(4));
            drop(peer);
        });
        let started = Instant::now();
        let tcp = TcpStream::connect(address).unwrap();
        let deadline = Some(Instant::now() + Duration::from_millis(400));
        let error = TlsStream::connect_with(tcp, client_config(), Box::new(Scripted::new(90)), deadline).unwrap_err();
        assert!(matches!(error.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock), "{error}");
        let took = started.elapsed();
        assert!(took >= Duration::from_millis(350) && took < Duration::from_secs(3), "{took:?}");
        server.join().unwrap();
    }

    #[test]
    fn a_read_that_timed_out_can_be_tried_again_and_loses_nothing() {
        let (address, server) = serve(|mut peer| {
            peer.handshake();
            thread::sleep(Duration::from_millis(900));
            peer.write(b"late");
            let _ = peer.read_all_until_close();
        });
        let mut stream = connect(address).unwrap();
        stream.set_deadline(Some(Instant::now() + Duration::from_millis(300)));
        let error = stream.read(&mut [0u8; 16]).unwrap_err();
        assert!(matches!(error.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock), "{error}");
        stream.set_deadline(soon(20));
        let mut buf = [0u8; 16];
        let n = stream.read(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"late");
        // A deadline that has passed fails before the socket is touched.
        stream.set_deadline(Some(Instant::now() - Duration::from_secs(1)));
        assert_eq!(stream.read(&mut buf).unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert_eq!(stream.write(b"x").unwrap_err().kind(), io::ErrorKind::TimedOut);
        stream.set_deadline(soon(20));
        stream.close().unwrap();
        server.join().unwrap();
    }

    #[test]
    fn a_write_that_timed_out_leaves_no_hole_and_no_double() {
        let (gave_up, wait) = mpsc::channel::<()>();
        let (address, server) = serve(move |mut peer| {
            peer.handshake();
            // Not reading until the client has given up: its writes fill the buffers and wait.
            let _ = wait.recv_timeout(Duration::from_secs(10));
            peer.read_all_until_close()
        });
        let mut stream = connect(address).unwrap();
        let started = Instant::now();
        stream.set_deadline(Some(started + Duration::from_millis(600)));
        let pattern: Vec<u8> = (0..(1 << 20)).map(|i: u32| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
        let mut accepted = 0usize;
        let mut stuck = None;
        // Up to 64 MiB: enough to fill any socket buffer and the queues.
        for round in 0..64 {
            let mut at = 0;
            while at < pattern.len() {
                match stream.write(&pattern[at..]) {
                    Ok(n) => {
                        at += n;
                        accepted += n;
                    }
                    Err(e) => {
                        stuck = Some(e);
                        break;
                    }
                }
            }
            if stuck.is_some() {
                assert!(round > 0 || at > 0, "nothing was accepted at all");
                break;
            }
        }
        let stuck = stuck.expect("the writes never waited, so the test proved nothing");
        // The timeout reached the socket: the write that was stuck gave up at the deadline, not when the server
        // started to read (after 10 s).
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        drop(gave_up);
        assert!(matches!(stuck.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock), "{stuck}");
        // The bytes accepted are all of them that the server may get: flush the rest, then close.
        stream.set_deadline(soon(60));
        stream.flush().unwrap();
        stream.close().unwrap();
        let (got, closed) = server.join().unwrap();
        assert!(closed);
        assert_eq!(got.len(), accepted);
        let expected: Vec<u8> = pattern.iter().cycle().take(accepted).copied().collect();
        assert!(got == expected, "the bytes that arrived are not the bytes that were accepted");
    }

    #[test]
    fn a_server_that_sends_one_byte_at_a_time_is_read_whole() {
        let (address, server) = serve(|mut peer| {
            // The server's flight, one byte per write.
            peer.step().unwrap();
            let out = peer.conn.output();
            for byte in &out {
                peer.tcp.write_all(&[*byte]).unwrap();
            }
            peer.handshake();
            let data: Vec<u8> = (0..3000u32).map(|i| i as u8).collect();
            let sealed = {
                let mut sent = 0;
                let mut bytes = Vec::new();
                while sent < data.len() {
                    sent += peer.conn.write(&data[sent..]).unwrap();
                    bytes.extend(peer.conn.output());
                }
                bytes
            };
            for byte in &sealed {
                peer.tcp.write_all(&[*byte]).unwrap();
            }
            peer.conn.close();
            peer.send().unwrap();
        });
        let mut stream = connect(address).unwrap();
        let mut got = Vec::new();
        stream.read_to_end(&mut got).unwrap();
        assert_eq!(got, (0..3000u32).map(|i| i as u8).collect::<Vec<u8>>());
        server.join().unwrap();
    }

    #[test]
    fn close_sends_one_close_notify_and_so_does_a_stream_that_is_dropped() {
        for explicit in [true, false] {
            let (address, server) = serve(|mut peer| {
                peer.handshake();
                peer.read_all_until_close()
            });
            let mut stream = connect(address).unwrap();
            stream.write_all(b"hello").unwrap();
            if explicit {
                stream.close().unwrap();
                stream.close().unwrap();
                let after = stream.write(b"more").unwrap_err();
                assert_eq!(after.kind(), io::ErrorKind::BrokenPipe);
            }
            drop(stream);
            let (got, closed) = server.join().unwrap();
            assert_eq!((got, closed), (b"hello".to_vec(), true), "explicit close: {explicit}");
        }
    }

    #[test]
    fn dropping_a_stream_never_waits_for_a_peer_that_reads_nothing() {
        // The peer finishes the handshake and reads no more, and the send buffer is filled (through the socket
        // itself, so that the stream has set no timeout on it), so that not even a `close_notify` fits. A drop has
        // to return anyway: with no deadline the write would block for ever, and with a far one until then. (The
        // client runs in a thread, so that a stuck drop fails the test.)
        for deadline in [None, soon(60)] {
            let (release, wait) = std::sync::mpsc::channel::<()>();
            let (shaken, handshake_done) = std::sync::mpsc::channel::<()>();
            let (address, server) = serve(move |mut peer| {
                peer.handshake();
                shaken.send(()).unwrap();
                let _ = wait.recv_timeout(Duration::from_secs(30));
                drop(peer);
            });
            let (done, finished) = std::sync::mpsc::channel();
            let client = thread::spawn(move || {
                let tcp = TcpStream::connect(address).unwrap();
                // (a handshake deadline would leave its timeouts on the socket: the case of `None` has none)
                let mut stream = TlsStream::connect_with(tcp, client_config(), Box::new(Scripted::new(90)), deadline).unwrap();
                handshake_done.recv_timeout(Duration::from_secs(10)).unwrap(); // the server reads nothing more
                stream.get_mut().set_nonblocking(true).unwrap();
                // Full means that not one byte is taken for a while: the system goes on moving bytes to the peer's
                // buffer after the first refusal, and a big write is refused where a small one still fits.
                let chunk = vec![7u8; 64 * 1024];
                let (mut size, mut refused) = (chunk.len(), 0);
                while refused < 10 {
                    match stream.get_mut().write(&chunk[..size]) {
                        Ok(_) => refused = 0,
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock && size > 1 => size = 1,
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            refused += 1;
                            thread::sleep(Duration::from_millis(20));
                        }
                        Err(e) => panic!("{e}"),
                    }
                }
                stream.get_mut().set_nonblocking(false).unwrap();
                let started = Instant::now();
                drop(stream);
                let _ = done.send(started.elapsed());
            });
            let waited = finished.recv_timeout(Duration::from_secs(10));
            drop(release); // lets the peer go, so that a client that is stuck ends too
            server.join().unwrap();
            let waited = waited.unwrap_or_else(|_| panic!("the client was still stuck after 10 s (deadline {deadline:?})"));
            client.join().unwrap();
            assert!(waited < Duration::from_secs(1), "the drop waited {waited:?}");
        }
    }

    #[test]
    fn a_stream_that_failed_sends_no_close_notify_when_dropped() {
        let (address, server) = serve(|mut peer| {
            peer.handshake();
            peer.tcp.write_all(&[0x15, 3, 3, 0, 2, 2, 80]).unwrap();
            peer.read_all_until_close()
        });
        let mut stream = connect(address).unwrap();
        assert!(stream.read(&mut [0u8; 4]).is_err());
        drop(stream);
        let (_, closed) = server.join().unwrap();
        assert!(!closed);
    }

    #[test]
    fn key_updates_on_both_sides_do_not_disturb_the_data() {
        // Each side changes its write key after every second record.
        let limits = Limits { rekey_after: 2, ..Limits::default() };
        let (address, server) = serve_with(limits, |mut peer| {
            peer.handshake();
            // Echo each message as it comes, until the client closes.
            let mut echoed = 0;
            loop {
                let data = peer.conn.read(1 << 20);
                if !data.is_empty() {
                    echoed += data.len();
                    peer.write(&data);
                } else if peer.conn.end_of_input().is_ok() || peer.step().map_or(true, |n| n == 0) {
                    break;
                }
            }
            echoed
        });
        let mut config = harness::config(pinned());
        config.limits.rekey_after = 2;
        let tcp = TcpStream::connect(address).unwrap();
        let mut stream = TlsStream::connect_with(tcp, Arc::new(config), Box::new(Scripted::new(90)), soon(20)).unwrap();
        let mut total = 0;
        for i in 0..40u8 {
            let message = vec![i; 100 + usize::from(i)];
            stream.write_all(&message).unwrap();
            let mut back = vec![0u8; message.len()];
            stream.read_exact(&mut back).unwrap();
            assert_eq!(back, message);
            total += message.len();
        }
        stream.close().unwrap();
        assert_eq!(server.join().unwrap(), total);
    }

    #[test]
    fn a_stream_with_no_deadline_leaves_the_timeouts_of_the_socket_alone() {
        let (address, server) = serve(|mut peer| {
            peer.handshake();
            peer.write(b"x");
            let _ = peer.read_all_until_close();
        });
        let tcp = TcpStream::connect(address).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(17))).unwrap();
        tcp.set_write_timeout(Some(Duration::from_secs(19))).unwrap();
        let mut stream = TlsStream::connect_with(tcp, client_config(), Box::new(Scripted::new(90)), None).unwrap();
        assert_eq!(stream.read(&mut [0u8; 1]).unwrap(), 1);
        assert_eq!(stream.get_ref().read_timeout().unwrap(), Some(Duration::from_secs(17)));
        assert_eq!(stream.get_ref().write_timeout().unwrap(), Some(Duration::from_secs(19)));
        stream.close().unwrap();
        server.join().unwrap();
    }

    #[test]
    fn a_full_read_queue_holds_the_input_until_it_is_read_and_loses_none() {
        // The connection takes 600 bytes of data at a time from the socket; the server sends 80,000 in one go.
        let (address, server) = serve(|mut peer| {
            peer.handshake();
            let data: Vec<u8> = (0..80_000u32).map(|i| (i % 253) as u8).collect();
            peer.write(&data);
            peer.conn.close();
            peer.send().unwrap();
            data.len()
        });
        let mut config = harness::config(pinned());
        config.limits.read_queue = 600;
        let tcp = TcpStream::connect(address).unwrap();
        let mut stream = TlsStream::connect_with(tcp, Arc::new(config), Box::new(Scripted::new(90)), soon(20)).unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 97];
        loop {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
        }
        assert_eq!(got, (0..80_000u32).map(|i| (i % 253) as u8).collect::<Vec<u8>>());
        assert_eq!(server.join().unwrap(), 80_000);
    }

    /// A socket whose writes can be refused, so that ciphertext is left unsent, as a timeout leaves it.
    struct RefusingWrites {
        tcp: TcpStream,
        refuse: Arc<AtomicBool>,
    }

    impl Read for RefusingWrites {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.tcp.read(buf)
        }
    }

    impl Write for RefusingWrites {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self.refuse.load(Ordering::SeqCst) {
                return Err(io::Error::new(io::ErrorKind::WouldBlock, "the socket does not take it"));
            }
            self.tcp.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.tcp.flush()
        }
    }

    impl Timeouts for RefusingWrites {
        fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
            self.tcp.set_read_timeout(timeout)
        }
        fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
            self.tcp.set_write_timeout(timeout)
        }
    }

    #[test]
    fn plaintext_drained_before_a_failed_flush_is_still_given_to_the_caller() {
        let data: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        let whole = data.clone();
        let (address, server) = serve(move |mut peer| {
            peer.handshake();
            peer.write(&data);
            let _ = peer.read_all_until_close();
        });
        let tcp = TcpStream::connect(address).unwrap();
        let refuse = Arc::new(AtomicBool::new(false));
        let socket = RefusingWrites { tcp, refuse: refuse.clone() };
        let mut stream = TlsStream::connect_with(socket, client_config(), Box::new(Scripted::new(90)), soon(20)).unwrap();
        let mut buf = [0u8; 100];
        let mut got = Vec::new();
        let n = stream.read(&mut buf).unwrap();
        got.extend_from_slice(&buf[..n]);
        // A write that the socket does not take keeps its ciphertext for the next flush, as a timeout does,
        // and is no error: the connection has taken the bytes.
        refuse.store(true, Ordering::SeqCst);
        assert_eq!(stream.write(b"x").unwrap(), 1);
        // The connection has plaintext queued: the read drains it and then fails to flush. It has to give
        // the plaintext anyway, or it is lost: the connection no longer has it.
        let n = stream.read(&mut buf).unwrap();
        got.extend_from_slice(&buf[..n]);
        refuse.store(false, Ordering::SeqCst);
        while got.len() < whole.len() {
            let n = stream.read(&mut buf).unwrap();
            assert!(n > 0, "the stream ended early at {} bytes", got.len());
            got.extend_from_slice(&buf[..n]);
        }
        assert_eq!(got, whole);
        stream.close().unwrap();
        server.join().unwrap();
    }

    #[test]
    fn a_close_that_failed_goes_on_when_it_is_called_again_or_the_stream_is_dropped() {
        for again in [true, false] {
            let (address, server) = serve(|mut peer| {
                peer.handshake();
                peer.read_all_until_close()
            });
            let refuse = Arc::new(AtomicBool::new(false));
            let socket = RefusingWrites { tcp: TcpStream::connect(address).unwrap(), refuse: refuse.clone() };
            let mut stream = TlsStream::connect_with(socket, client_config(), Box::new(Scripted::new(90)), soon(20)).unwrap();
            refuse.store(true, Ordering::SeqCst);
            assert_eq!(stream.write(b"x").unwrap(), 1);
            // As long as the socket takes nothing, every call says so.
            for _ in 0..2 {
                assert_eq!(stream.close().unwrap_err().kind(), io::ErrorKind::WouldBlock);
            }
            refuse.store(false, Ordering::SeqCst);
            if again {
                stream.close().unwrap();
            }
            drop(stream);
            // The data and one `close_notify` arrive.
            assert_eq!(server.join().unwrap(), (b"x".to_vec(), true), "closed again: {again}");
        }
    }

    #[test]
    fn a_stream_cannot_be_started_without_random_numbers() {
        let mut random = Scripted::new(1);
        random.fail_on = Some(1);
        let (listener, address) = listen();
        let tcp = TcpStream::connect(address).unwrap();
        let error = TlsStream::connect_with(tcp, client_config(), Box::new(random), soon(5)).unwrap_err();
        // (with a deadline: a start that wrongly worked would wait for a server that is not there)
        assert!(matches!(error, ConnectError::Tls(Error::Start(_))), "{error}");
        drop(listener);
    }
}
