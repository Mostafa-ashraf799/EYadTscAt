//! A plain record of whose results were verified. It is a count of work, not
//! money or credit, and it is only as trustworthy as the machine holding it.
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;

#[derive(Debug, Default, PartialEq)]
pub struct Total {
    pub matched: u64,
    pub mismatched: u64,
}

/// Appends one line: worker,chunk,ok|bad
pub fn record(path: &Path, worker: &str, chunk: usize, matched: bool) -> io::Result<()> {
    let mut f = OpenOptions::new().append(true).create(true).open(path)?;
    let line = format!("{worker},{chunk},{}\n", if matched { "ok" } else { "bad" });
    f.write_all(line.as_bytes())
}

/// Sums per worker. Lines that are not ours are skipped.
pub fn totals(path: &Path) -> io::Result<BTreeMap<String, Total>> {
    let mut all: BTreeMap<String, Total> = BTreeMap::new();
    for line in BufReader::new(std::fs::File::open(path)?).lines() {
        let line = line?;
        let mut parts = line.split(',');
        let (Some(id), Some(_), Some(verdict), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else { continue };
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        match verdict {
            "ok" => all.entry(id.to_string()).or_default().matched += 1,
            "bad" => all.entry(id.to_string()).or_default().mismatched += 1,
            _ => {}
        }
    }
    Ok(all)
}
