//! Who works on what, and when a result is believed. No networking here, so
//! every transport shares these rules.
use crate::task::Task;
use std::collections::HashMap;

/// This many wrong results on repeatable work and a worker gets no more.
pub const MAX_STRIKES: u32 = 3;

#[derive(Default)]
struct Chunk {
    running: usize,
    votes: Vec<(u32, Vec<u8>)>,
    accepted: Option<Vec<u8>>,
}

pub struct Sched {
    tasks: Vec<Task>,
    chunks: Vec<Chunk>,
    left: usize,
    replicas: usize,
    failed: Option<String>,
    strikes: HashMap<u32, u32>,
}

/// Size of the largest group of identical results.
fn agreement(c: &Chunk) -> usize {
    c.votes.iter().map(|(_, d)| c.votes.iter().filter(|(_, o)| o == d).count()).max().unwrap_or(0)
}

impl Sched {
    pub fn new(tasks: Vec<Task>, replicas: usize) -> Self {
        let chunks = tasks.iter().map(|_| Chunk::default()).collect();
        Sched { left: tasks.len(), tasks, chunks, replicas, failed: None, strikes: HashMap::new() }
    }

    pub fn task(&self, i: usize) -> &Task {
        &self.tasks[i]
    }

    /// Verified chunks, and how many there are.
    pub fn progress(&self) -> (usize, usize) {
        (self.tasks.len() - self.left, self.tasks.len())
    }

    pub fn over(&self) -> bool {
        self.left == 0 || self.failed.is_some()
    }

    pub fn fail(&mut self, why: String) {
        self.failed = Some(why);
    }

    /// Too many of this worker's results did not match what others agreed on.
    pub fn banned(&self, worker: u32) -> bool {
        self.strikes.get(&worker).is_some_and(|s| *s >= MAX_STRIKES)
    }

    /// Reserve the next chunk this worker may work on.
    pub fn assign(&mut self, worker: u32) -> Option<usize> {
        if self.banned(worker) {
            return None;
        }
        let replicas = self.replicas;
        let i = self.chunks.iter().position(|c| {
            c.accepted.is_none()
                && !c.votes.iter().any(|(w, _)| *w == worker)
                && c.running < replicas.saturating_sub(agreement(c))
        })?;
        self.chunks[i].running += 1;
        Some(i)
    }

    /// The worker never answered: hand the chunk out again.
    pub fn release(&mut self, i: usize) {
        self.chunks[i].running -= 1;
    }

    /// Put back a result verified in an earlier run.
    pub fn restore(&mut self, i: usize, data: Vec<u8>) {
        if let Some(c) = self.chunks.get_mut(i).filter(|c| c.accepted.is_none()) {
            c.accepted = Some(data);
            self.left -= 1;
        }
    }

    /// The verified result of a chunk, once there is one.
    pub fn accepted(&self, i: usize) -> Option<&[u8]> {
        self.chunks[i].accepted.as_deref()
    }

    /// When this vote settles the chunk, returns every voter and whether it
    /// matched the accepted result.
    pub fn submit(&mut self, i: usize, worker: u32, data: Vec<u8>) -> Vec<(u32, bool)> {
        let banned = self.banned(worker);
        let c = &mut self.chunks[i];
        c.running -= 1;
        if banned || c.accepted.is_some() {
            return Vec::new();
        }
        c.votes.push((worker, data.clone()));
        if c.votes.iter().filter(|(_, d)| *d == data).count() >= self.replicas {
            let verdict: Vec<(u32, bool)> = c.votes.iter().map(|(w, d)| (*w, *d == data)).collect();
            c.accepted = Some(data);
            self.left -= 1;
            // AI output may honestly differ between machines, so it earns no strikes.
            if !matches!(self.tasks[i], Task::Generate { .. } | Task::Image { .. }) {
                for &(w, _) in verdict.iter().filter(|v| !v.1) {
                    self.strike(w);
                }
            }
            return verdict;
        } else if c.votes.len() >= self.replicas + 3 {
            self.failed = Some(format!("chunk {i}: workers keep disagreeing"));
        }
        Vec::new()
    }

    fn strike(&mut self, worker: u32) {
        *self.strikes.entry(worker).or_default() += 1;
        if self.banned(worker) {
            // Its unconfirmed results must not help confirm anything.
            for c in self.chunks.iter_mut().filter(|c| c.accepted.is_none()) {
                c.votes.retain(|(w, _)| *w != worker);
            }
        }
    }

    /// Why the job was given up, if it was. Verified results are kept.
    pub fn take_failure(&mut self) -> Result<(), String> {
        self.failed.clone().map_or(Ok(()), Err)
    }

    /// One accepted result per task, in order.
    pub fn take_results(&mut self) -> Result<Vec<Vec<u8>>, String> {
        if let Some(e) = self.failed.take() {
            return Err(e);
        }
        self.chunks.iter_mut().map(|c| c.accepted.take().ok_or_else(|| "job not finished".to_string())).collect()
    }
}
