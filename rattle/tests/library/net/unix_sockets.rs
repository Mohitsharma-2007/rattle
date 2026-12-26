// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Listeners, streams and datagrams that are named by paths in the scratch folder.

#![targets("x86_64-linux")]

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixDatagram, UnixListener, UnixStream};
use std::{env, fs};

fn listening() -> io::Result<()> {
    println!("nobody listens: {:?}", UnixStream::connect("listener").err().map(|it| it.kind()));
    let listener = UnixListener::bind("listener")?;
    println!("again: {:?}", UnixListener::bind("listener").err().map(|it| it.kind()));
    println!("listener: {:?}", listener.local_addr()?);

    listener.set_nonblocking(true)?;
    println!("no client: {:?}", listener.accept().err().map(|it| it.kind()));
    listener.set_nonblocking(false)?;

    let mut client = UnixStream::connect("listener")?;
    let (mut server, peer) = listener.accept()?;
    println!("peers: {} {:?}", peer.is_unnamed(), client.peer_addr()?);
    client.write_all(b"to the server")?;
    client.shutdown(Shutdown::Write)?;
    let mut text = String::new();
    server.read_to_string(&mut text)?;
    server.write_all(text.replace("server", "client").as_bytes())?;
    drop(server);
    text.clear();
    client.read_to_string(&mut text)?;
    println!("{text}");

    let second = UnixStream::connect("listener")?;
    let accepted = listener.try_clone()?.incoming().next().unwrap()?;
    (&second).write_all(b"x")?;
    println!("incoming: {}", (&accepted).read(&mut [0; 4])?);

    drop(listener);
    println!("closed: {:?}", UnixStream::connect("listener").err().map(|it| it.kind()));
    fs::remove_file("listener")
}

fn datagrams() -> io::Result<()> {
    let (receiver, sender) = (UnixDatagram::bind("receiver")?, UnixDatagram::bind("sender")?);
    let mut buffer = [0; 8];
    println!("sent: {}", sender.send_to(b"one", "receiver")?);
    println!("sent: {}", UnixDatagram::unbound()?.send_to(b"four", "receiver")?);
    let (length, from) = receiver.recv_from(&mut buffer)?;
    println!("received: {length} {from:?} {:?}", &buffer[..length]);
    let (length, from) = receiver.recv_from(&mut buffer)?;
    println!("received: {length} {from:?} {:?}", &buffer[..length]);

    receiver.set_nonblocking(true)?;
    println!("nothing left: {:?}", receiver.recv(&mut buffer).err().map(|it| it.kind()));
    sender.connect("receiver")?;
    println!("connected: {:?} {} {}", sender.peer_addr()?, sender.send(b"hi")?, receiver.recv(&mut buffer)?);

    let (one, other) = UnixDatagram::pair()?;
    println!("pair: {} {}", one.send(b"pair")?, other.recv(&mut buffer)?);
    fs::remove_file("receiver")?;
    fs::remove_file("sender")
}

fn main() -> io::Result<()> {
    env::set_current_dir(env::args().nth(1).unwrap())?;
    listening()?;
    datagrams()
}
