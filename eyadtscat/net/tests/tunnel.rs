use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_eyad-net");

struct Kill(Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn id(key: &str) -> String {
    let out = Command::new(BIN).args(["id", "--key", key]).output().unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// Starts a tunnel end and returns the address it listens on.
fn start(args: &[&str]) -> (Kill, String) {
    let mut child = Command::new(BIN).args(args).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    (Kill(child), line.trim().rsplit(' ').next().unwrap().to_string())
}

#[test]
fn carries_bytes_for_the_known_peer_only() {
    let dir = std::env::temp_dir().join(format!("eyad-tunnel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let key = |n: &str| dir.join(n).to_str().unwrap().to_string();
    let (helper, main, stranger) = (key("helper"), key("main"), key("stranger"));
    let (helper_id, main_id) = (id(&helper), id(&main));

    // An echo service that only this machine can reach.
    let echo = TcpListener::bind("127.0.0.1:0").unwrap();
    let echo_at = echo.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for s in echo.incoming().flatten() {
            std::thread::spawn(move || std::io::copy(&mut &s, &mut &s));
        }
    });

    let (_a, serve_at) = start(&["tunnel-serve", "--key", &helper, "--listen", "127.0.0.1:0", "--peer", &main_id, "--to", &echo_at]);
    let (_b, open_at) = start(&["tunnel-open", "--key", &main, "--connect", &serve_at, "--peer", &helper_id, "--listen", "127.0.0.1:0"]);
    let (_c, bad_at) = start(&["tunnel-open", "--key", &stranger, "--connect", &serve_at, "--peer", &helper_id, "--listen", "127.0.0.1:0"]);

    // 20 MB out and back, written and read at the same time.
    let data: Vec<u8> = (0..20_000_000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
    let conn = TcpStream::connect(&open_at).unwrap();
    conn.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let (mut w, out) = (conn.try_clone().unwrap(), data.clone());
    let writer = std::thread::spawn(move || w.write_all(&out).unwrap());
    let mut back = vec![0u8; data.len()];
    (&conn).read_exact(&mut back).unwrap();
    writer.join().unwrap();
    assert!(back == data);

    let mut bad = TcpStream::connect(&bad_at).unwrap();
    bad.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let _ = bad.write_all(b"let me in");
    let mut got = [0u8; 16];
    assert!(matches!(bad.read(&mut got), Ok(0) | Err(_)), "a stranger must get nothing back");
    std::fs::remove_dir_all(dir).unwrap();
}
