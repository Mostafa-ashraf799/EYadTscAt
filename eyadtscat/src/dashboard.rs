//! A read-only web page for the hub's operator, on this machine only.
//! It never changes anything and never shows prompts or AI answers.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PAGE: &str = include_str!("dashboard.html");
const MAX_REQUEST: u64 = 8 * 1024;

/// What the page shows. The hub replaces it as things change.
#[derive(Default)]
pub struct View {
    pub json: String,
    /// The picture being rendered, as far as it has been verified.
    pub picture: Arc<Vec<u8>>,
}

/// Starts serving in the background; returns the address actually used.
pub fn serve(addr: &str, view: Arc<Mutex<View>>) -> io::Result<SocketAddr> {
    let addr: SocketAddr = addr.parse().map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "must be ip:port"))?;
    if !addr.ip().is_loopback() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "the dashboard has no password, so it must be on 127.0.0.1"));
    }
    let listener = TcpListener::bind(addr)?;
    let at = listener.local_addr()?;
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            // One at a time is enough for one operator; a stuck client times out.
            let _ = answer(stream, at, &view);
        }
    });
    Ok(at)
}

fn answer(mut stream: TcpStream, at: SocketAddr, view: &Mutex<View>) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut lines = BufReader::new((&stream).take(MAX_REQUEST)).lines();
    let request = lines.next().transpose()?.unwrap_or_default();
    let mut host = String::new();
    for line in lines {
        let line = line?;
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("host") {
                host = value.trim().to_string();
            }
        }
    }
    // A web site elsewhere must not read this by pointing its name at us.
    let local = host == at.to_string() || host == format!("localhost:{}", at.port());
    let path = request.split(' ').nth(1).unwrap_or("");
    let path = path.split('?').next().unwrap_or("");
    let (status, kind, body): (&str, &str, Vec<u8>) = match (request.starts_with("GET "), local, path) {
        (false, ..) | (_, false, _) => ("403 Forbidden", "text/plain", b"refused".to_vec()),
        (_, _, "/") => ("200 OK", "text/html; charset=utf-8", PAGE.into()),
        (_, _, "/state") => {
            let json = view.lock().unwrap_or_else(|e| e.into_inner()).json.clone();
            ("200 OK", "application/json", json.into_bytes())
        }
        (_, _, "/picture.bmp") => {
            let picture = view.lock().unwrap_or_else(|e| e.into_inner()).picture.clone();
            ("200 OK", "image/bmp", picture.to_vec())
        }
        _ => ("404 Not Found", "text/plain", b"not found".to_vec()),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(&body)
}
