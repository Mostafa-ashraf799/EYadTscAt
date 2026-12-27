//! Renting device resources for TER: what an owner offers, what a job costs,
//! and the renter's record of spending.
//!
//! TER here is consumption credit only. There is no way to move it between
//! wallets or to cash it out. What a device owner is owed is a record; paying
//! it in local currency is a later step that needs a licensed provider.
//! The wallet is a file on the renter's machine, so it is bookkeeping between
//! people who trust each other. A public market needs a trusted operator.
use crate::task::Task;
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::Path;

/// Request body that asks a worker for its offer. No task starts with it.
pub const ASK_OFFER: &[u8] = &[255];

/// Money is counted in thousandths of a TER, so sums are exact.
pub type Milli = u64;
/// 1000 TER per work unit is far above any real price; it keeps sums in range.
pub const MAX_PRICE: Milli = 1_000_000;

pub const PRIMES: u8 = 1;
pub const RENDER: u8 = 2;
pub const AI: u8 = 4;
pub const IMAGE: u8 = 8;
const NAMES: [(u8, &str); 4] = [(PRIMES, "primes"), (RENDER, "render"), (AI, "ai"), (IMAGE, "image")];

pub fn kind(task: &Task) -> u8 {
    match task {
        Task::Primes { .. } => PRIMES,
        Task::Render { .. } => RENDER,
        Task::Generate { .. } => AI,
        Task::Image { .. } => IMAGE,
    }
}

/// Size of a task, computed from the task itself: a device cannot inflate it by
/// being slow or by lying about its clock.
pub fn units(task: &Task) -> u64 {
    match *task {
        Task::Primes { from, to } => (to - from).div_ceil(10_000),
        Task::Render { width, y0, y1, .. } => (width as u64 * (y1 - y0) as u64).div_ceil(1_000),
        Task::Generate { max_tokens, .. } => max_tokens as u64,
        Task::Image { width, height, steps, .. } => (width as u64 * height as u64 * steps as u64).div_ceil(10_000),
    }
}

pub fn parse_kinds(list: &str) -> Option<u8> {
    list.split(',').try_fold(0, |all, name| Some(all | NAMES.iter().find(|n| n.1 == name.trim())?.0))
}

pub fn kind_names(kinds: u8) -> String {
    NAMES.iter().filter(|n| kinds & n.0 != 0).map(|n| n.1).collect::<Vec<_>>().join(",")
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offer {
    /// Which task kinds the owner accepts.
    pub kinds: u8,
    pub threads: u16,
    pub cpu_percent: u8,
    /// Price per work unit; 0 is free (your own devices).
    pub price: Milli,
}

impl Offer {
    pub fn encode(&self) -> Vec<u8> {
        let mut b = vec![self.kinds];
        b.extend_from_slice(&self.threads.to_le_bytes());
        b.push(self.cpu_percent);
        b.extend_from_slice(&self.price.to_le_bytes());
        b
    }

    pub fn decode(b: &[u8]) -> Option<Offer> {
        let b: &[u8; 12] = b.try_into().ok()?;
        let offer = Offer {
            kinds: b[0],
            threads: u16::from_le_bytes([b[1], b[2]]),
            cpu_percent: b[3],
            price: u64::from_le_bytes(b[4..].try_into().ok()?),
        };
        (offer.price <= MAX_PRICE).then_some(offer)
    }
}

/// The most a job can cost: each task is paid to `replicas` devices, at worst
/// the most expensive ones.
pub fn most(tasks: &[Task], prices: &[Milli], replicas: usize) -> Milli {
    let mut prices = prices.to_vec();
    prices.sort_unstable_by(|a, b| b.cmp(a));
    let per_unit: Milli = prices.iter().take(replicas).sum();
    tasks.iter().map(units).fold(0, |sum: u64, u| sum.saturating_add(u.saturating_mul(per_unit)))
}

/// Picks which offers to use: cheapest first, dropping the dearest while the
/// worst case is over `budget`. Returns indices into `offers`.
pub fn choose(tasks: &[Task], offers: &[Option<Offer>], replicas: usize, max_price: Milli, budget: Milli) -> Result<Vec<usize>, String> {
    let needed = tasks.iter().fold(0, |k, t| k | kind(t));
    let mut fit: Vec<(Milli, usize)> = offers
        .iter()
        .enumerate()
        .filter_map(|(i, o)| o.filter(|o| o.kinds & needed == needed && o.price <= max_price).map(|o| (o.price, i)))
        .collect();
    fit.sort_unstable();
    if fit.len() < replicas {
        return Err(format!("only {} devices offer this work at that price; {replicas} are needed", fit.len()));
    }
    loop {
        let prices: Vec<Milli> = fit.iter().map(|f| f.0).collect();
        let cost = most(tasks, &prices, replicas);
        if cost <= budget {
            return Ok(fit.into_iter().map(|f| f.1).collect());
        }
        if fit.len() == replicas {
            return Err(format!("the job can cost up to {} TER but only {} is available", show(cost), show(budget)));
        }
        fit.pop();
    }
}

/// "12", "0.5" or "1.250" TER.
pub fn parse_ter(text: &str) -> Option<Milli> {
    let (whole, part) = text.split_once('.').unwrap_or((text, ""));
    let digits = |s: &str| s.bytes().all(|c| c.is_ascii_digit());
    if whole.is_empty() || part.len() > 3 || !digits(whole) || !digits(part) {
        return None;
    }
    let part: u64 = format!("{part:0<3}").parse().ok()?;
    whole.parse::<u64>().ok()?.checked_mul(1000)?.checked_add(part)
}

pub fn show(m: Milli) -> String {
    format!("{}.{:03}", m / 1000, m % 1000)
}

#[derive(Debug, Default)]
pub struct Wallet {
    pub added: Milli,
    pub spent: Milli,
    /// Owed to each device: (verified tasks, amount).
    pub owed: BTreeMap<String, (u64, Milli)>,
}

impl Wallet {
    pub fn balance(&self) -> Milli {
        self.added.saturating_sub(self.spent)
    }

    /// Damaged or foreign lines are an error: money is not guessed at.
    pub fn read(path: &Path) -> io::Result<Wallet> {
        let mut w = Wallet::default();
        for line in std::fs::read_to_string(path)?.lines() {
            let parts: Vec<&str> = line.split(',').collect();
            let bad = || io::Error::new(io::ErrorKind::InvalidData, format!("damaged wallet line: {line:?}"));
            match parts[..] {
                ["add", amount] => w.added = w.added.saturating_add(amount.parse().map_err(|_| bad())?),
                ["pay", device, _units, amount] => {
                    let amount: Milli = amount.parse().map_err(|_| bad())?;
                    w.spent = w.spent.saturating_add(amount);
                    let owed = w.owed.entry(device.to_string()).or_default();
                    owed.0 += 1;
                    owed.1 = owed.1.saturating_add(amount);
                }
                _ => return Err(bad()),
            }
        }
        Ok(w)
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

    /// Test credit. Selling real credit is a later, licensed step.
    pub fn add(path: &Path, amount: Milli) -> io::Result<()> {
        Self::append(path, format!("add,{amount}\n"))
    }

    /// One verified task, at the price quoted before the job started.
    pub fn pay(path: &Path, device: &str, units: u64, price: Milli) -> io::Result<()> {
        Self::append(path, format!("pay,{device},{units},{}\n", units.saturating_mul(price)))
    }
}
