//! Hands chunks to workers. A chunk is accepted only when `replicas`
//! different workers return identical bytes.
use crate::proto::{self, Msg};
use crate::sched::Sched;
use crate::task::Task;
use crate::transport::{Acceptor, Link};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub struct Config {
    pub replicas: usize,
    /// A worker that takes longer than this on one chunk is dropped.
    pub chunk_timeout: Duration,
    /// The job fails if nothing at all happens for this long.
    pub stall_timeout: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Config { replicas: 2, chunk_timeout: Duration::from_secs(120), stall_timeout: Duration::from_secs(180) }
    }
}

struct State {
    sched: Sched,
    last_progress: Instant,
}

type Shared = Arc<(Mutex<State>, Condvar)>;

fn serve(mut link: Box<dyn Link>, worker: u32, shared: Shared, cfg: Config) {
    if link.set_timeout(Some(Duration::from_secs(10))).is_err() {
        return;
    }
    match proto::read(&mut *link) {
        Ok(Msg::Hello { version: proto::VERSION }) => {}
        _ => return,
    }
    if link.set_timeout(Some(cfg.chunk_timeout)).is_err() {
        return;
    }
    eprintln!("worker {worker} joined");
    let (lock, cv) = &*shared;
    loop {
        let i = {
            let mut s = lock.lock().unwrap();
            loop {
                if s.sched.over() || s.sched.banned(worker) {
                    drop(s);
                    let _ = proto::write(&mut *link, &Msg::Bye);
                    return;
                }
                if let Some(i) = s.sched.assign(worker) {
                    break i;
                }
                s = cv.wait_timeout(s, Duration::from_millis(100)).unwrap().0;
            }
        };
        let task = lock.lock().unwrap().sched.task(i).clone();
        let reply = proto::write(&mut *link, &Msg::Work { id: i as u32, task }).and_then(|_| proto::read(&mut *link));
        let mut s = lock.lock().unwrap();
        cv.notify_all();
        match reply {
            Ok(Msg::Done { id, data }) if id == i as u32 && s.sched.task(i).accepts(&data) => {
                s.last_progress = Instant::now();
                let _ = s.sched.submit(i, worker, data);
            }
            _ => {
                s.sched.release(i);
                eprintln!("worker {worker} lost; chunk {i} goes to someone else");
                return;
            }
        }
    }
}

/// Runs the job and returns one accepted result per task, in order.
pub fn run(mut acceptor: impl Acceptor, tasks: Vec<Task>, cfg: Config) -> Result<Vec<Vec<u8>>, String> {
    if cfg.replicas == 0 || tasks.iter().any(|t| !t.valid()) {
        return Err("invalid job".into());
    }
    let shared: Shared = Arc::new((
        Mutex::new(State {
            sched: Sched::new(tasks, cfg.replicas),
            last_progress: Instant::now(),
        }),
        Condvar::new(),
    ));
    let mut threads = Vec::new();
    let mut next_id = 0;
    loop {
        if let Some(link) = acceptor.poll_accept().map_err(|e| e.to_string())? {
            let s = shared.clone();
            let id = next_id;
            next_id += 1;
            threads.push(thread::spawn(move || serve(link, id, s, cfg)));
        }
        {
            let mut s = shared.0.lock().unwrap();
            if !s.sched.over() && s.last_progress.elapsed() > cfg.stall_timeout {
                s.sched.fail(format!("no progress; need at least {} working workers", cfg.replicas));
            }
            if s.sched.over() {
                break;
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    shared.1.notify_all();
    // Threads still waiting on a slow worker are left to time out on their own.
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && threads.iter().any(|t| !t.is_finished()) {
        thread::sleep(Duration::from_millis(10));
    }
    let mut s = shared.0.lock().unwrap();
    s.sched.take_results()
}
