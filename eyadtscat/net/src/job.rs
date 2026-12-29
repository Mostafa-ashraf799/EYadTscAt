//! One job in progress: who is asked for what, and what their answers settle.
//! Used by a coordinator running its own job and by the hub running a renter's.
use crate::{RETRY_AFTER, SERVICE, STALL, STATUS_BUSY, STATUS_WORKING, TASK_LIMIT};
use eyabt_sdk::{Event, Eyabt, NodeId};
use eyadtscat::{market::Milli, sched::Sched};
use std::time::Instant;

pub struct Peer {
    pub id: NodeId,
    /// What this device is paid per work unit, fixed when it was chosen.
    pub price: Milli,
    doing: Option<([u8; 16], usize)>,
    wait_until: Instant,
    gone: bool,
    banned: bool,
    /// When the current chunk was first handed to this worker.
    since: Instant,
}

impl Peer {
    pub fn new(id: NodeId, price: Milli) -> Self {
        Peer { id, price, doing: None, wait_until: Instant::now(), gone: false, banned: false, since: Instant::now() }
    }
}

/// A result came in that decided a chunk.
pub struct Settled {
    pub chunk: usize,
    /// This answer is what made the chunk verified.
    pub first: bool,
    /// (device, its price, whether it matched the accepted result)
    pub voters: Vec<(NodeId, Milli, bool)>,
}

pub struct Job {
    pub sched: Sched,
    peers: Vec<Peer>,
    replicas: usize,
    progress: Instant,
}

impl Job {
    pub fn new(sched: Sched, peers: Vec<Peer>, replicas: usize) -> Self {
        Job { sched, peers, replicas, progress: Instant::now() }
    }

    pub fn has(&self, id: NodeId) -> bool {
        self.peers.iter().any(|p| p.id == id)
    }

    /// Prices of the devices on this job.
    pub fn prices(&self) -> Vec<Milli> {
        self.peers.iter().map(|p| p.price).collect()
    }

    /// A device that became available after the job started.
    pub fn add(&mut self, peer: Peer) {
        self.peers.push(peer);
    }

    /// Hands work to every idle device.
    pub fn dispatch(&mut self, app: &mut Eyabt) {
        for (n, peer) in self.peers.iter_mut().enumerate() {
            if peer.gone || peer.doing.is_some() || Instant::now() < peer.wait_until {
                continue;
            }
            let Some(chunk) = self.sched.assign(n as u32) else { continue };
            match app.request(peer.id, SERVICE, &self.sched.task(chunk).encode()) {
                Ok(id) => {
                    peer.doing = Some((id, chunk));
                    peer.since = Instant::now();
                }
                Err(e) => {
                    self.sched.release(chunk);
                    peer.wait_until = Instant::now() + RETRY_AFTER;
                    eprintln!("cannot ask worker {n}: {e}");
                }
            }
        }
    }

    /// The link dropped: whatever was in flight goes back in the queue.
    pub fn disconnected(&mut self) {
        for peer in &mut self.peers {
            if let Some((_, chunk)) = peer.doing.take() {
                self.sched.release(chunk);
            }
            peer.wait_until = Instant::now() + RETRY_AFTER;
        }
        self.progress = Instant::now();
    }

    /// Events that are not answers to this job's requests are ignored.
    pub fn handle(&mut self, app: &mut Eyabt, event: Event) -> Option<Settled> {
        let (from, request, reply) = match event {
            Event::Response { from, id, status, body } => (from, id, Some((status, body))),
            Event::RequestFailed { to, id } => (to, id, None),
            _ => return None,
        };
        let n = self.peers.iter().position(|p| p.id == from && p.doing.is_some_and(|d| d.0 == request))?;
        let (_, chunk) = self.peers[n].doing.take()?;
        match reply {
            Some((0, data)) if self.sched.task(chunk).accepts(&data) => {
                self.progress = Instant::now();
                let was_open = self.sched.accepted(chunk).is_none();
                let verdict = self.sched.submit(chunk, n as u32, data);
                for &(voter, matched) in &verdict {
                    if !matched && self.sched.banned(voter) && !self.peers[voter as usize].banned {
                        self.peers[voter as usize].banned = true;
                        eprintln!("\nworker {voter} keeps returning wrong results and gets no more work");
                    }
                }
                let voters = verdict.iter().map(|&(v, matched)| (self.peers[v as usize].id, self.peers[v as usize].price, matched));
                return Some(Settled { chunk, first: was_open && self.sched.accepted(chunk).is_some(), voters: voters.collect() });
            }
            // No answer: maybe offline for a moment. Try again later.
            None => {
                self.sched.release(chunk);
                self.peers[n].wait_until = Instant::now() + RETRY_AFTER;
                eprintln!("worker {n} did not answer; its chunk goes back in the queue");
            }
            Some((STATUS_WORKING, _)) if self.peers[n].since.elapsed() < TASK_LIMIT => {
                // It is alive and computing: ask again for the same chunk.
                self.progress = Instant::now();
                match app.request(self.peers[n].id, SERVICE, &self.sched.task(chunk).encode()) {
                    Ok(id) => self.peers[n].doing = Some((id, chunk)),
                    Err(e) => {
                        self.sched.release(chunk);
                        self.peers[n].wait_until = Instant::now() + RETRY_AFTER;
                        eprintln!("cannot ask worker {n}: {e}");
                    }
                }
            }
            Some((STATUS_BUSY, _)) => {
                self.sched.release(chunk);
                self.peers[n].wait_until = Instant::now() + RETRY_AFTER;
            }
            Some((status, _)) => {
                self.sched.release(chunk);
                self.peers[n].gone = true;
                eprintln!("worker {n} failed (status {status}) and is no longer used");
            }
        }
        None
    }

    /// Gives up on a job that cannot finish.
    pub fn check(&mut self) {
        if !self.sched.over()
            && self.peers.iter().any(|p| p.banned)
            && self.peers.iter().filter(|p| !p.gone && !p.banned).count() < self.replicas
        {
            self.sched.fail("not enough trustworthy workers left; add another --worker".into());
        }
        if !self.sched.over() && (self.progress.elapsed() > STALL || self.peers.iter().all(|p| p.gone)) {
            self.sched.fail("no progress from the workers".into());
        }
    }
}
