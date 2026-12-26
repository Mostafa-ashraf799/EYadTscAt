//! Saves verified chunks so a restarted coordinator does not redo them.
//! The file is the coordinator's own: whoever can edit it can edit the results.
use crate::task::Task;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

const MAGIC: &[u8] = b"EYJ1";

/// FNV-1a: catches a half-written or damaged record, not tampering.
fn checksum(parts: &[&[u8]]) -> u64 {
    parts.iter().flat_map(|p| p.iter()).fold(0xcbf29ce484222325, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

/// Everything that must match for saved results to belong to this job.
fn describe(tasks: &[Task], replicas: usize) -> Vec<u8> {
    let mut d = MAGIC.to_vec();
    d.extend_from_slice(&(replicas as u32).to_le_bytes());
    d.extend_from_slice(&(tasks.len() as u32).to_le_bytes());
    for t in tasks {
        let e = t.encode();
        d.extend_from_slice(&(e.len() as u32).to_le_bytes());
        d.extend(e);
    }
    d
}

pub struct Journal(File);

fn number(b: &[u8]) -> usize {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize
}

impl Journal {
    /// Opens or creates the journal; returns the results already saved.
    /// Refuses a file that belongs to a different job.
    pub fn open(path: &Path, tasks: &[Task], replicas: usize) -> io::Result<(Journal, Vec<(usize, Vec<u8>)>)> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(path)?;
        let mut old = Vec::new();
        file.read_to_end(&mut old)?;
        let head = describe(tasks, replicas);
        let mut saved = Vec::new();
        if old.len() < head.len() && head.starts_with(&old) {
            // New, or cut off while writing the header.
            file.set_len(0)?;
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&head)?;
        } else if !old.starts_with(&head) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "this journal belongs to another job"));
        } else {
            let mut at = head.len();
            // Record: index u32, length u32, data, checksum u64.
            while let Some(h) = old.get(at..at + 8) {
                let (i, len) = (number(h), number(&h[4..]));
                let Some(rest) = old.get(at + 8..).filter(|r| r.len() >= len.saturating_add(8)) else { break };
                let (data, sum) = (&rest[..len], &rest[len..len + 8]);
                if sum != checksum(&[h, data]).to_le_bytes() || !tasks.get(i).is_some_and(|t| t.accepts(data)) {
                    break;
                }
                saved.push((i, data.to_vec()));
                at += 16 + len;
            }
            // Drop a damaged tail so new records stay readable.
            file.set_len(at as u64)?;
            file.seek(SeekFrom::Start(at as u64))?;
        }
        Ok((Journal(file), saved))
    }

    pub fn save(&mut self, chunk: usize, data: &[u8]) -> io::Result<()> {
        let mut r = (chunk as u32).to_le_bytes().to_vec();
        r.extend_from_slice(&(data.len() as u32).to_le_bytes());
        r.extend_from_slice(data);
        let sum = checksum(&[&r]);
        r.extend_from_slice(&sum.to_le_bytes());
        self.0.write_all(&r)?;
        self.0.sync_data()
    }
}
