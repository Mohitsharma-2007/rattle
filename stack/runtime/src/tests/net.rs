use crate::net::{self, TcpListener, TcpStream};
use crate::{block_on, spawn, timeout, Elapsed};
use std::net::Shutdown;
use std::rc::Rc;
use std::time::Duration;

/// Echoes each connection back until its writer shuts down.
async fn echo(stream: TcpStream) {
    let mut buffer = [0; 4096];
    loop {
        match stream.read(&mut buffer).await.unwrap() {
            0 => break,
            n => stream.write_all(&buffer[..n]).await.unwrap(),
        }
    }
    stream.shutdown(Shutdown::Write).unwrap();
}

#[test]
fn many_streams_progress_at_once_on_one_thread() {
    block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = spawn(async move {
            for _ in 0..2 {
                let (stream, _) = listener.accept().await.unwrap();
                spawn(echo(stream));
            }
        });
        let mut clients = Vec::new();
        for seed in [3u8, 7] {
            clients.push(spawn(async move {
                // Far more than socket buffers hold: the echo must read and
                // write while this client still writes, on the same thread.
                let sent: Vec<u8> = (0..4 << 20).map(|i: u32| (i as u8).wrapping_mul(seed)).collect();
                let stream = Rc::new(connect(address).await.unwrap());
                let writer = Rc::clone(&stream);
                let payload = sent.clone();
                let writing = spawn(async move {
                    writer.write_all(&payload).await.unwrap();
                    writer.shutdown(Shutdown::Write).unwrap();
                });
                let mut back = Vec::new();
                stream.read_to_end(&mut back).await.unwrap();
                writing.await.unwrap();
                back == sent
            }));
        }
        for client in clients {
            assert!(client.await.unwrap(), "an echo came back changed");
        }
        server.await.unwrap();
    });
}

#[test]
fn a_dropped_read_leaves_nothing_waiting() {
    block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let accepting = spawn(async move { listener.accept().await.unwrap().0 });
        let stream = connect(address).await.unwrap();
        let _held = accepting.await.unwrap();
        let mut buffer = [0; 8];
        assert_eq!(timeout(Duration::from_millis(20), stream.read(&mut buffer)).await.unwrap_err(), Elapsed);
        assert_eq!(net::pending(), 0);
    });
}

#[test]
fn connecting_to_a_closed_port_fails() {
    // Port 0 is never listened on, so the connect fails whatever else runs.
    // (A port that a listener just gave up can be handed to another test's
    // listener, or a socket's own source port, before this connect: the connect
    // then succeeds and takes a connection that test is waiting for.)
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
    let result = block_on(connect(address));
    assert!(result.is_err());
}

/// Connects, failing the test instead of hanging when the helper thread's
/// wake is lost.
async fn connect(address: std::net::SocketAddr) -> std::io::Result<TcpStream> {
    timeout(Duration::from_secs(5), TcpStream::connect(address)).await.expect("the connect's wake never arrived")
}

#[test]
fn a_connection_that_std_made_is_served_without_blocking_and_goes_back_blocking() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    // The peer sends its byte only after 300 ms, so a read that blocks the thread
    // would hold the other task for that long.
    let peer = std::thread::spawn(move || {
        use std::io::Write;
        let mut socket = std::net::TcpStream::connect(address).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        socket.write_all(b"a").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        socket.write_all(b"b").unwrap();
    });
    let (accepted, _) = listener.accept().unwrap();
    let back = block_on(async {
        let stream = TcpStream::from_std(accepted).unwrap();
        let mut buffer = [0; 1];
        let waiting = timeout(Duration::from_millis(50), stream.read(&mut buffer));
        let ticking = spawn(async { crate::sleep(Duration::from_millis(10)).await });
        assert_eq!(waiting.await.unwrap_err(), Elapsed, "the read waited on the socket, not on the thread");
        ticking.await.unwrap();
        stream.read_exact(&mut buffer).await.unwrap();
        assert_eq!(&buffer, b"a");
        stream.into_std().unwrap()
    });
    // Blocking again: this read waits for the second byte instead of failing with WouldBlock.
    use std::io::Read;
    let mut byte = [0; 1];
    (&back).read_exact(&mut byte).unwrap();
    assert_eq!(&byte, b"b");
    peer.join().unwrap();
}

#[test]
fn a_listener_that_std_made_accepts_without_blocking() {
    let std_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = std_listener.local_addr().unwrap();
    let clone = std_listener.try_clone().unwrap();
    // The client comes when it is told to, after the accept has timed out. An accept that held the thread would never
    // get there: the client comes by itself in the end, and the accept that takes it fails the test.
    let (timed_out, wait) = std::sync::mpsc::channel::<()>();
    let late = std::thread::spawn(move || {
        let _ = wait.recv_timeout(Duration::from_secs(30));
        std::net::TcpStream::connect(address).unwrap()
    });
    block_on(async {
        let listener = TcpListener::from_std(clone).unwrap();
        let waiting = timeout(Duration::from_millis(50), listener.accept());
        let tick = spawn(async { crate::sleep(Duration::from_millis(10)).await });
        assert!(waiting.await.is_err(), "nothing had come yet: the thread was held by the accept");
        tick.await.unwrap();
        timed_out.send(()).unwrap();
        let (stream, _) = timeout(Duration::from_secs(5), listener.accept()).await.unwrap().unwrap();
        drop(stream);
    });
    late.join().unwrap();
    drop(std_listener);
}

/// Two threads that share a listener share its one handle. (What a second handle does is seen on Windows only, where
/// an accept that comes too late can block for ever: `server`'s `many_rounds_of_one_connection_leave_no_loop_behind`.)
#[test]
fn a_clone_of_a_listener_is_the_same_handle() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let clone = listener.clone();
    assert_eq!(clone.handle(), listener.handle(), "a clone made a second handle to the socket");
    drop(listener);
    // The socket is open as long as one of them is.
    let address = clone.local_addr().unwrap();
    let client = std::thread::spawn(move || std::net::TcpStream::connect(address).unwrap());
    block_on(async {
        timeout(Duration::from_secs(5), clone.accept()).await.expect("the clone takes no connection").unwrap();
    });
    client.join().unwrap();
}
