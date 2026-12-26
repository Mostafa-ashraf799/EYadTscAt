//! What the device owner allows: how hard to work, how hot to get, and pause.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

pub const LINUX_THERMAL: &str = "/sys/class/thermal";
/// Work resumes once the device is this much below the limit (°C).
const COOL_BY: u32 = 5;

pub struct Limits {
    pub threads: usize,
    /// Share of each thread's time spent working, 1..=100.
    pub cpu_percent: u32,
    pub max_temp: Option<u32>,
    pub thermal_dir: PathBuf,
    pub paused: AtomicBool,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { threads: 1, cpu_percent: 100, max_temp: None, thermal_dir: LINUX_THERMAL.into(), paused: AtomicBool::new(false) }
    }
}

/// Hottest thermal zone in °C, if this system reports any (Linux).
pub fn temperature(dir: &Path) -> Option<u32> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| std::fs::read_to_string(e.path().join("temp")).ok()?.trim().parse::<u32>().ok())
        .max()
        .map(|milli| milli / 1000)
}

impl Limits {
    pub fn check(&self) -> Result<(), String> {
        if !(1..=256).contains(&self.threads) || !(1..=100).contains(&self.cpu_percent) {
            return Err("threads: 1 to 256, cpu: 1 to 100".into());
        }
        if self.max_temp.is_some() && temperature(&self.thermal_dir).is_none() {
            return Err("this system reports no temperature, so --max-temp cannot be honored".into());
        }
        Ok(())
    }

    /// Blocks while the owner paused us or the device is too hot.
    pub fn wait(&self) {
        while self.paused.load(Ordering::SeqCst) {
            sleep(Duration::from_millis(100));
        }
        if let Some(max) = self.max_temp {
            if temperature(&self.thermal_dir).is_some_and(|t| t >= max) {
                eprintln!("too hot: pausing");
                // An unreadable sensor keeps us paused: stopping is the safe side.
                while temperature(&self.thermal_dir).is_none_or(|t| t + COOL_BY > max) {
                    sleep(Duration::from_secs(2));
                }
                eprintln!("cooled down: continuing");
            }
        }
    }
}

/// One per working thread. Call `tick` between small pieces of work.
pub struct Pacer<'a> {
    limits: &'a Limits,
    since: Instant,
}

impl<'a> Pacer<'a> {
    pub fn new(limits: &'a Limits) -> Self {
        limits.wait();
        Pacer { limits, since: Instant::now() }
    }

    pub fn tick(&mut self) {
        let worked = self.since.elapsed();
        if worked < Duration::from_millis(20) && !self.limits.paused.load(Ordering::SeqCst) {
            return;
        }
        let p = self.limits.cpu_percent;
        sleep(worked * (100 - p) / p);
        self.limits.wait();
        self.since = Instant::now();
    }
}
