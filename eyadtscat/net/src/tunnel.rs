//! A private pipe between two of your devices: plain TCP on each machine,
//! EYabT's encrypted link between them, and only one known peer on each end.
//! One secure session per TCP connection.
use bytes::Bytes;
use eyabt_core::Identity;
use eyabt_sdk::{NodeId, SystemClock};
use eyabt_secure::{Role, SecureConfig, SecureLink};
use eyabt_transport::Transport;
use eyabt_transport_tcp::TcpLink;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const MAX_SESSIONS: usize = 32;
const HANDSHAKE: Duration = Duration::from_secs(10);
const CHUNK: usize = 60 * 1024;
/// Stop taking data from the far side while the local program is this far behind.
const MAX_BACKLOG: usize = 4 * 1024 * 1024;

fn secure(stream: TcpStream, role: Role, identity: Arc<Identity>, peer: NodeId) -> Result<SecureLink, String> {
    let link = TcpLink::from_stream(stream).map_err(|e| e.to_string())?;
    let link = SecureLink::new(Box::new(link), role, identity, Arc::new(SystemClock), SecureConfig::pinned(peer))
        .map_err(|e| e.to_string())?;
    let start = Instant::now();
    while !link.is_ready() {
        link.advance_handshake();
        if !link.is_open() || start.elapsed() > HANDSHAKE {
            return Err("the other side is not the expected device".into());
        }
        thread::sleep(Duration::from_millis(2));
    }
    Ok(link)
}

/// Copies both ways until either side closes. Nothing here blocks on the local
/// program, so a slow reader cannot stall the other direction.
fn pump(mut local: TcpStream, link: SecureLink) -> std::io::Result<()> {
    local.set_nonblocking(true)?;
    local.set_nodelay(true)?;
    let mut buf = vec![0u8; CHUNK];
    let mut backlog: Vec<u8> = Vec::new();
    let (mut local_done, mut far_done) = (false, false);
    loop {
        let mut moved = false;
        while !far_done && backlog.len() < MAX_BACKLOG {
            match link.try_recv() {
                Ok(Some(frame)) => backlog.extend_from_slice(&frame),
                Ok(None) => break,
                Err(_) => far_done = true,
            }
            moved = true;
        }
        if !backlog.is_empty() {
            match local.write(&backlog) {
                Ok(n) => {
                    backlog.drain(..n);
                    moved |= n > 0;
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => return Err(e),
            }
        }
        if !local_done && !far_done {
            match local.read(&mut buf) {
                Ok(0) => local_done = true,
                Ok(n) => {
                    if link.send(Bytes::copy_from_slice(&buf[..n])).is_err() {
                        far_done = true;
                    }
                    moved = true;
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) => return Err(e),
            }
        }
        if local_done || (far_done && backlog.is_empty()) {
            return Ok(());
        }
        if !moved {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

fn accept_loop(listen: SocketAddr, session: impl Fn(TcpStream) -> Result<(), String> + Send + Sync + 'static) -> Result<(), String> {
    let listener = TcpListener::bind(listen).map_err(|e| format!("cannot listen on {listen}: {e}"))?;
    println!("tunnel listening on {}", listener.local_addr().map_err(|e| e.to_string())?);
    let session = Arc::new(session);
    let live = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        if live.load(Ordering::SeqCst) >= MAX_SESSIONS {
            continue;
        }
        live.fetch_add(1, Ordering::SeqCst);
        let (session, live) = (session.clone(), live.clone());
        thread::spawn(move || {
            if let Err(e) = session(stream) {
                eprintln!("tunnel: {e}");
            }
            live.fetch_sub(1, Ordering::SeqCst);
        });
    }
    Ok(())
}

fn local_only(addr: SocketAddr, what: &str) -> Result<(), String> {
    addr.ip().is_loopback().then_some(()).ok_or_else(|| format!("{what} must be on this machine (127.0.0.1)"))
}

/// The device that has the service: lets the one known peer reach it.
pub fn serve(identity: Arc<Identity>, peer: NodeId, listen: SocketAddr, to: SocketAddr) -> Result<(), String> {
    local_only(to, "--to")?;
    accept_loop(listen, move |remote| {
        // Prove who is calling before touching the local service.
        let link = secure(remote, Role::Responder, identity.clone(), peer)?;
        let local = TcpStream::connect_timeout(&to, HANDSHAKE).map_err(|e| format!("{to}: {e}"))?;
        pump(local, link).map_err(|e| e.to_string())
    })
}

/// The device that wants the service: a local port that leads to it.
pub fn open(identity: Arc<Identity>, peer: NodeId, connect: SocketAddr, listen: SocketAddr) -> Result<(), String> {
    local_only(listen, "--listen")?;
    accept_loop(listen, move |local| {
        let remote = TcpStream::connect_timeout(&connect, HANDSHAKE).map_err(|e| format!("{connect}: {e}"))?;
        let link = secure(remote, Role::Initiator, identity.clone(), peer)?;
        pump(local, link).map_err(|e| e.to_string())
    })
}
