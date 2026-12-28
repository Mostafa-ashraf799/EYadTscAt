use eyadtscat::dashboard::{serve, View};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};

fn get(at: SocketAddr, first: &str, host: &str) -> String {
    let mut s = TcpStream::connect(at).unwrap();
    write!(s, "{first} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
    let mut reply = Vec::new();
    s.read_to_end(&mut reply).unwrap();
    String::from_utf8_lossy(&reply).into_owned()
}

#[test]
fn serves_this_machine_only_and_only_reads() {
    assert!(serve("0.0.0.0:0", Arc::default()).is_err());
    let view = Arc::new(Mutex::new(View { json: "{\"job\":null}".into(), ..Default::default() }));
    let at = serve("127.0.0.1:0", view).unwrap();
    let host = at.to_string();
    assert!(get(at, "GET /", &host).contains("<title>EYadTscAt"));
    assert!(get(at, "GET /state", &host).ends_with("{\"job\":null}"));
    assert!(get(at, "GET /state", "evil.example").starts_with("HTTP/1.1 403"));
    assert!(get(at, "POST /state", &host).starts_with("HTTP/1.1 403"));
    assert!(get(at, "GET /../book.csv", &host).starts_with("HTTP/1.1 404"));
}
