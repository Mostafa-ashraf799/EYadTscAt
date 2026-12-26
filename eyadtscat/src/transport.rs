//! The only file that knows about the network. Replace it (e.g. with EYabT)
//! by implementing `Link` and `Acceptor`; nothing else needs to change.
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::time::Duration;

/// A reliable, ordered byte stream to one peer.
pub trait Link: Read + Write + Send {
    fn set_timeout(&mut self, t: Option<Duration>) -> io::Result<()>;
}

/// Yields incoming links without blocking.
pub trait Acceptor {
    fn poll_accept(&mut self) -> io::Result<Option<Box<dyn Link>>>;
}

impl Link for TcpStream {
    fn set_timeout(&mut self, t: Option<Duration>) -> io::Result<()> {
        self.set_read_timeout(t)?;
        self.set_write_timeout(t)
    }
}

/// Plain TCP: NOT encrypted and NOT authenticated. Trusted machines only.
pub struct Tcp(TcpListener);

impl Tcp {
    pub fn listen(addr: &str) -> io::Result<Self> {
        let l = TcpListener::bind(addr)?;
        l.set_nonblocking(true)?;
        Ok(Tcp(l))
    }
    pub fn local_addr(&self) -> io::Result<std::net::SocketAddr> {
        self.0.local_addr()
    }
    pub fn connect(addr: impl ToSocketAddrs) -> io::Result<TcpStream> {
        TcpStream::connect(addr)
    }
}

impl Acceptor for Tcp {
    fn poll_accept(&mut self) -> io::Result<Option<Box<dyn Link>>> {
        match self.0.accept() {
            Ok((s, _)) => {
                s.set_nonblocking(false)?;
                Ok(Some(Box::new(s)))
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(e),
        }
    }
}
