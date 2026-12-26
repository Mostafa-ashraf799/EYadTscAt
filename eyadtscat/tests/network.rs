use eyadtscat::coordinator::{self, Config};
use eyadtscat::proto::{self, Msg, VERSION};
use eyadtscat::task::{split_primes, split_render, Task};
use eyadtscat::transport::Tcp;
use eyadtscat::worker;
use std::net::SocketAddr;
use std::thread;
use std::time::Duration;

fn start(tasks: Vec<Task>, replicas: usize, stall: u64) -> (SocketAddr, thread::JoinHandle<Result<Vec<Vec<u8>>, String>>) {
    let tcp = Tcp::listen("127.0.0.1:0").unwrap();
    let addr = tcp.local_addr().unwrap();
    let cfg = Config { replicas, chunk_timeout: Duration::from_secs(20), stall_timeout: Duration::from_secs(stall) };
    (addr, thread::spawn(move || coordinator::run(tcp, tasks, cfg)))
}

fn honest(addr: SocketAddr) {
    thread::spawn(move || worker::run(&mut Tcp::connect(addr).unwrap(), None, &Default::default()));
}

fn total(r: &[Vec<u8>]) -> u64 {
    r.iter().map(|v| u64::from_le_bytes(v[..8].try_into().unwrap())).sum()
}

#[test]
fn two_workers_count_primes() {
    let (addr, job) = start(split_primes(1_000_000, 10), 2, 20);
    honest(addr);
    honest(addr);
    assert_eq!(total(&job.join().unwrap().unwrap()), 78_498);
}

#[test]
fn render_matches_local_run() {
    let (addr, job) = start(split_render(64, 48, 6), 2, 20);
    honest(addr);
    honest(addr);
    let local = Task::Render { width: 64, height: 48, y0: 0, y1: 48 }.run(None, &Default::default()).unwrap();
    assert_eq!(job.join().unwrap().unwrap().concat(), local);
}

#[test]
fn disconnect_mid_job_is_reassigned() {
    let (addr, job) = start(split_primes(100_000, 8), 2, 20);
    let quitter = thread::spawn(move || {
        let mut s = Tcp::connect(addr).unwrap();
        proto::write(&mut s, &Msg::Hello { version: VERSION }).unwrap();
        proto::read(&mut s).unwrap(); // takes a chunk, then vanishes
    });
    quitter.join().unwrap();
    honest(addr);
    honest(addr);
    assert_eq!(total(&job.join().unwrap().unwrap()), 9_592);
}

#[test]
fn lying_worker_is_outvoted() {
    let (addr, job) = start(split_primes(100_000, 6), 2, 20);
    thread::spawn(move || {
        let mut s = Tcp::connect(addr).unwrap();
        proto::write(&mut s, &Msg::Hello { version: VERSION }).unwrap();
        while let Ok(Msg::Work { id, .. }) = proto::read(&mut s) {
            let _ = proto::write(&mut s, &Msg::Done { id, data: 999u64.to_le_bytes().to_vec() });
        }
    });
    thread::sleep(Duration::from_millis(200));
    honest(addr);
    honest(addr);
    assert_eq!(total(&job.join().unwrap().unwrap()), 9_592);
}

#[test]
fn one_worker_is_not_enough() {
    let (addr, job) = start(split_primes(1000, 2), 2, 1);
    honest(addr);
    assert!(job.join().unwrap().is_err());
}

#[test]
fn worker_refuses_oversized_work() {
    assert!(!Task::Primes { from: 0, to: u64::MAX }.valid());
    assert!(!Task::Render { width: 100_000, height: 100_000, y0: 0, y1: 100_000 }.valid());
}
