//! The operator's side of renting: the account book and the messages renters
//! and owners send. The hub runs every job itself, so it decides who is paid.
//! Senders are identified by the network (EYabT), not by anything in the bytes.
use crate::market::{Milli, Offer, MAX_PRICE};
use crate::task::Task;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::Path;

/// EYabT carries requests up to this size.
pub const MAX_REQUEST: usize = 32 * 1024;
pub const MAX_REPLICAS: u8 = 5;

#[derive(Debug, PartialEq)]
pub enum Message {
    /// A device says what it rents out. Repeated while it is available.
    Announce(Offer),
    Submit { replicas: u8, max_price: Milli, budget: Milli, tasks: Vec<Task> },
    Status,
    Fetch(u32),
    Balance,
}

impl Message {
    pub fn encode(&self) -> Vec<u8> {
        let mut b = Vec::new();
        match self {
            Message::Announce(offer) => {
                b.push(1);
                b.extend(offer.encode());
            }
            Message::Submit { replicas, max_price, budget, tasks } => {
                b.extend([2, *replicas]);
                b.extend_from_slice(&max_price.to_le_bytes());
                b.extend_from_slice(&budget.to_le_bytes());
                for task in tasks {
                    let t = task.encode();
                    b.extend_from_slice(&(t.len() as u16).to_le_bytes());
                    b.extend(t);
                }
            }
            Message::Status => b.push(3),
            Message::Fetch(chunk) => {
                b.push(4);
                b.extend_from_slice(&chunk.to_le_bytes());
            }
            Message::Balance => b.push(5),
        }
        b
    }

    pub fn decode(b: &[u8]) -> Option<Message> {
        let (&kind, rest) = b.split_first()?;
        if b.len() > MAX_REQUEST {
            return None;
        }
        Some(match kind {
            1 => Message::Announce(Offer::decode(rest)?),
            2 => {
                let (&replicas, rest) = rest.split_first()?;
                let (max_price, rest) = rest.split_first_chunk::<8>()?;
                let (budget, mut rest) = rest.split_first_chunk::<8>()?;
                let mut tasks = Vec::new();
                while !rest.is_empty() {
                    let (len, tail) = rest.split_first_chunk::<2>()?;
                    let len = u16::from_le_bytes(*len) as usize;
                    tasks.push(Task::decode(tail.get(..len)?)?);
                    rest = &tail[len..];
                }
                if tasks.is_empty() || !(1..=MAX_REPLICAS).contains(&replicas) {
                    return None;
                }
                let max_price = u64::from_le_bytes(*max_price).min(MAX_PRICE);
                Message::Submit { replicas, max_price, budget: u64::from_le_bytes(*budget), tasks }
            }
            3 if rest.is_empty() => Message::Status,
            4 => Message::Fetch(u32::from_le_bytes(rest.try_into().ok()?)),
            5 if rest.is_empty() => Message::Balance,
            _ => return None,
        })
    }
}

/// A rented job as saved on the hub's disk, so a restart does not lose it or
/// charge the renter twice. Verified results go in a `Journal` beside it.
#[derive(Debug, PartialEq)]
pub struct SavedJob {
    pub spent: Milli,
    /// Chosen devices and the price each was quoted.
    pub devices: Vec<(String, Milli)>,
    /// The renter's submit message, as received.
    pub request: Vec<u8>,
}

impl SavedJob {
    pub fn encode(&self) -> Vec<u8> {
        let mut b = self.spent.to_le_bytes().to_vec();
        b.push(self.devices.len() as u8);
        for (id, price) in &self.devices {
            b.extend_from_slice(id.as_bytes());
            b.extend_from_slice(&price.to_le_bytes());
        }
        b.extend_from_slice(&self.request);
        b
    }

    pub fn decode(b: &[u8]) -> Option<SavedJob> {
        let (spent, b) = b.split_first_chunk::<8>()?;
        let (&count, mut b) = b.split_first()?;
        let mut devices = Vec::new();
        for _ in 0..count {
            let (id, rest) = b.split_first_chunk::<64>()?;
            let (price, rest) = rest.split_first_chunk::<8>()?;
            devices.push((String::from_utf8(id.to_vec()).ok()?, u64::from_le_bytes(*price)));
            b = rest;
        }
        Some(SavedJob { spent: u64::from_le_bytes(*spent), devices, request: b.to_vec() })
    }

    /// Replaces the file in one step: a crash leaves the old one or the new one.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let tmp = path.with_extension("tmp");
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut f = options.open(&tmp)?;
        f.write_all(&self.encode())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    }
}

/// The account book: one append-only text file kept by the operator.
/// Accounts are node IDs. There is no line that moves credit between renters.
#[derive(Debug, Default)]
pub struct Accounts {
    credit: BTreeMap<String, Milli>,
    spent: BTreeMap<String, Milli>,
    /// Owed to each device: (verified tasks, amount).
    pub owed: BTreeMap<String, (u64, Milli)>,
    /// Devices the operator lets earn.
    pub approved: BTreeSet<String>,
}

fn id_ok(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|c| c.is_ascii_hexdigit())
}

impl Accounts {
    pub fn balance(&self, renter: &str) -> Milli {
        let of = |m: &BTreeMap<String, Milli>| m.get(renter).copied().unwrap_or(0);
        of(&self.credit).saturating_sub(of(&self.spent))
    }

    pub fn renters(&self) -> impl Iterator<Item = &String> {
        self.credit.keys()
    }

    /// A damaged line is an error: money is not guessed at.
    pub fn read(path: &Path) -> io::Result<Accounts> {
        let text = match std::fs::read_to_string(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            other => other?,
        };
        let mut a = Accounts::default();
        for line in text.split_inclusive('\n') {
            let bad = || io::Error::new(io::ErrorKind::InvalidData, format!("damaged account line: {line:?}"));
            let parts: Vec<&str> = line.strip_suffix('\n').ok_or_else(bad)?.split(',').collect();
            let amount = |t: &str| t.parse::<Milli>().map_err(|_| bad());
            match parts[..] {
                ["credit", renter, m] if id_ok(renter) => {
                    let total = a.credit.entry(renter.into()).or_default();
                    *total = total.saturating_add(amount(m)?);
                }
                ["device", device] if id_ok(device) => {
                    a.approved.insert(device.into());
                }
                ["pay", renter, device, _units, m] if id_ok(renter) && id_ok(device) => {
                    let m = amount(m)?;
                    let spent = a.spent.entry(renter.into()).or_default();
                    *spent = spent.saturating_add(m);
                    let owed = a.owed.entry(device.into()).or_default();
                    *owed = (owed.0 + 1, owed.1.saturating_add(m));
                }
                _ => return Err(bad()),
            }
        }
        Ok(a)
    }

    fn append(path: &Path, line: String) -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut f = options.open(path)?;
        f.write_all(line.as_bytes())?;
        f.sync_data()
    }

    pub fn credit(path: &Path, renter: &str, amount: Milli) -> io::Result<()> {
        Self::append(path, format!("credit,{renter},{amount}\n"))
    }

    pub fn approve(path: &Path, device: &str) -> io::Result<()> {
        Self::append(path, format!("device,{device}\n"))
    }

    pub fn pay(path: &Path, renter: &str, device: &str, units: u64, price: Milli) -> io::Result<()> {
        Self::append(path, format!("pay,{renter},{device},{units},{}\n", units.saturating_mul(price)))
    }
}
