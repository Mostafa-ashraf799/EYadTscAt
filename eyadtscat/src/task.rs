//! Built-in task types. Workers run ONLY these: no code arrives over the network.
use crate::engine::Engine;
use crate::limits::{Limits, Pacer};
use std::sync::atomic::{AtomicU64, Ordering};

/// Largest range a single chunk may cover, and largest image side.
pub const MAX_SPAN: u64 = 10_000_000;
pub const MAX_PRIME_LIMIT: u64 = 1_000_000_000_000;
pub const MAX_SIDE: u32 = 4096;
pub const MAX_ITER: u32 = 2000;

pub const MAX_PROMPT: usize = 8 * 1024;
pub const MAX_TOKENS: u32 = 1024;
const MAX_ANSWER: usize = 64 * 1024;
/// Image limits keep the PNG well under the network's reply size.
pub const MIN_IMAGE_SIDE: u32 = 256;
pub const MAX_IMAGE_SIDE: u32 = 768;
pub const IMAGE_SIDE_MULTIPLE: u32 = 32;
pub const MAX_STEPS: u32 = 50;
const MAX_PNG: usize = 3 * 1024 * 1024;
const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

#[derive(Clone, Debug, PartialEq)]
pub enum Task {
    /// Count primes in [from, to).
    Primes { from: u64, to: u64 },
    /// Rows [y0, y1) of a grayscale Mandelbrot image.
    Render { width: u32, height: u32, y0: u32, y1: u32 },
    /// Text generation on the worker's own local AI engine (Sakmt).
    Generate { prompt: String, max_tokens: u32 },
    /// One PNG drawn by the worker's own local image model (colibri).
    Image { prompt: String, width: u32, height: u32, steps: u32, seed: u32 },
}

impl Task {
    /// A worker checks this before doing any work, so a bad coordinator
    /// cannot ask for unbounded CPU or memory.
    pub fn valid(&self) -> bool {
        match *self {
            Task::Primes { from, to } => from <= to && to - from <= MAX_SPAN && to <= MAX_PRIME_LIMIT,
            Task::Render { width, height, y0, y1 } => {
                width > 0 && height > 0 && width <= MAX_SIDE && height <= MAX_SIDE && y0 < y1 && y1 <= height
            }
            Task::Generate { ref prompt, max_tokens } => {
                !prompt.is_empty() && prompt.len() <= MAX_PROMPT && (1..=MAX_TOKENS).contains(&max_tokens)
            }
            Task::Image { ref prompt, width, height, steps, .. } => {
                let side = |v: u32| (MIN_IMAGE_SIDE..=MAX_IMAGE_SIDE).contains(&v) && v % IMAGE_SIDE_MULTIPLE == 0;
                !prompt.trim().is_empty()
                    && prompt.len() <= MAX_PROMPT
                    && side(width)
                    && side(height)
                    && (2..=MAX_STEPS).contains(&steps)
            }
        }
    }

    /// Runs within the owner's limits. The result does not depend on them.
    pub fn run(&self, engine: Option<&Engine>, limits: &Limits) -> Result<Vec<u8>, String> {
        Ok(match *self {
            Task::Generate { ref prompt, max_tokens } => {
                let engine = engine.ok_or("this device has no AI engine")?;
                // The engine's own CPU use is not throttled; pause and heat are honored.
                limits.wait();
                let mut text = engine.generate(prompt, max_tokens)?;
                while text.len() > MAX_ANSWER {
                    text.pop();
                }
                text.into_bytes()
            }
            Task::Image { ref prompt, width, height, steps, seed } => {
                let engine = engine.ok_or("this device has no AI engine")?;
                limits.wait();
                engine.image(prompt, width, height, steps, seed)?
            }
            Task::Primes { from, to } => {
                const BLOCK: u64 = 2_000;
                let found = in_parallel((to - from).div_ceil(BLOCK), limits, |i| {
                    let start = from + i * BLOCK;
                    (start..(start + BLOCK).min(to)).filter(|&n| is_prime(n)).count() as u64
                });
                found.iter().sum::<u64>().to_le_bytes().to_vec()
            }
            Task::Render { width, height, y0, y1 } => {
                in_parallel((y1 - y0) as u64, limits, |i| row(width, height, y0 + i as u32)).concat()
            }
        })
    }

    /// Whether `data` has the shape of a result for this task.
    pub fn accepts(&self, data: &[u8]) -> bool {
        match *self {
            Task::Primes { .. } => data.len() == 8,
            Task::Render { width, y0, y1, .. } => data.len() == (width * (y1 - y0)) as usize,
            Task::Generate { .. } => data.len() <= MAX_ANSWER && std::str::from_utf8(data).is_ok(),
            Task::Image { width, height, .. } => data.len() <= MAX_PNG && png_size(data) == Some((width, height)),
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut b = Vec::new();
        match *self {
            Task::Primes { from, to } => {
                b.push(0);
                b.extend_from_slice(&from.to_le_bytes());
                b.extend_from_slice(&to.to_le_bytes());
            }
            Task::Render { width, height, y0, y1 } => {
                b.push(1);
                for v in [width, height, y0, y1] {
                    b.extend_from_slice(&v.to_le_bytes());
                }
            }
            Task::Generate { ref prompt, max_tokens } => {
                b.push(2);
                b.extend_from_slice(&max_tokens.to_le_bytes());
                b.extend_from_slice(prompt.as_bytes());
            }
            Task::Image { ref prompt, width, height, steps, seed } => {
                b.push(3);
                for v in [width, height, steps, seed] {
                    b.extend_from_slice(&v.to_le_bytes());
                }
                b.extend_from_slice(prompt.as_bytes());
            }
        }
        b
    }

    /// `None` for anything malformed or over the limits.
    pub fn decode(bytes: &[u8]) -> Option<Task> {
        let (&kind, mut b) = bytes.split_first()?;
        let task = match kind {
            0 => Task::Primes { from: u64::from_le_bytes(take(&mut b)?), to: u64::from_le_bytes(take(&mut b)?) },
            1 => Task::Render {
                width: u32::from_le_bytes(take(&mut b)?),
                height: u32::from_le_bytes(take(&mut b)?),
                y0: u32::from_le_bytes(take(&mut b)?),
                y1: u32::from_le_bytes(take(&mut b)?),
            },
            2 => {
                let max_tokens = u32::from_le_bytes(take(&mut b)?);
                let prompt = std::str::from_utf8(b).ok()?.to_string();
                b = &[];
                Task::Generate { prompt, max_tokens }
            }
            3 => {
                let width = u32::from_le_bytes(take(&mut b)?);
                let height = u32::from_le_bytes(take(&mut b)?);
                let steps = u32::from_le_bytes(take(&mut b)?);
                let seed = u32::from_le_bytes(take(&mut b)?);
                let prompt = std::str::from_utf8(b).ok()?.to_string();
                b = &[];
                Task::Image { prompt, width, height, steps, seed }
            }
            _ => return None,
        };
        (b.is_empty() && task.valid()).then_some(task)
    }
}

/// Width and height from a PNG's header.
fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    let head = data.strip_prefix(PNG_MAGIC)?.strip_prefix(b"\0\0\0\rIHDR")?;
    let number = |at: usize| Some(u32::from_be_bytes(head.get(at..at + 4)?.try_into().ok()?));
    Some((number(0)?, number(4)?))
}

fn take<const N: usize>(b: &mut &[u8]) -> Option<[u8; N]> {
    let (head, rest) = b.split_first_chunk::<N>()?;
    *b = rest;
    Some(*head)
}

/// Runs `work(0..pieces)` on the allowed threads, results in order.
fn in_parallel<T: Send>(pieces: u64, limits: &Limits, work: impl Fn(u64) -> T + Sync) -> Vec<T> {
    let next = AtomicU64::new(0);
    let mut done: Vec<(u64, T)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..limits.threads.max(1))
            .map(|_| {
                scope.spawn(|| {
                    let mut pacer = Pacer::new(limits);
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= pieces {
                            return mine;
                        }
                        mine.push((i, work(i)));
                        pacer.tick();
                    }
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().expect("worker thread")).collect()
    });
    done.sort_unstable_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

fn row(width: u32, height: u32, y: u32) -> Vec<u8> {
    (0..width)
        .map(|x| {
            let cr = x as f64 / width as f64 * 3.0 - 2.2;
            let ci = y as f64 / height as f64 * 2.4 - 1.2;
            let (mut r, mut i, mut n) = (0.0f64, 0.0f64, 0u32);
            while n < MAX_ITER && r * r + i * i <= 4.0 {
                (r, i) = (r * r - i * i + cr, 2.0 * r * i + ci);
                n += 1;
            }
            if n == MAX_ITER { 0 } else { (n * 8).min(255) as u8 }
        })
        .collect()
}

fn is_prime(n: u64) -> bool {
    if n < 4 {
        return n > 1;
    }
    if n % 2 == 0 || n % 3 == 0 {
        return false;
    }
    let mut d = 5;
    while d * d <= n {
        if n % d == 0 || n % (d + 2) == 0 {
            return false;
        }
        d += 6;
    }
    true
}

pub fn split_primes(limit: u64, parts: u64) -> Vec<Task> {
    let step = limit.div_ceil(parts.max(1)).clamp(1, MAX_SPAN);
    (0..limit.div_ceil(step))
        .map(|i| Task::Primes { from: i * step, to: ((i + 1) * step).min(limit) })
        .collect()
}

pub fn split_render(width: u32, height: u32, parts: u32) -> Vec<Task> {
    let step = height.div_ceil(parts.max(1)).max(1);
    (0..height.div_ceil(step))
        .map(|i| Task::Render { width, height, y0: i * step, y1: ((i + 1) * step).min(height) })
        .collect()
}

/// 8-bit grayscale BMP, so the result opens on any system.
pub fn bmp(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    let row = (width as usize + 3) & !3;
    let offset = 14 + 40 + 1024;
    let size = offset + row * height as usize;
    let mut f = Vec::with_capacity(size);
    f.extend_from_slice(b"BM");
    for v in [size as u32, 0, offset as u32, 40, width, height] {
        f.extend_from_slice(&v.to_le_bytes());
    }
    f.extend_from_slice(&[1, 0, 8, 0]);
    for v in [0u32, (row * height as usize) as u32, 2835, 2835, 256, 0] {
        f.extend_from_slice(&v.to_le_bytes());
    }
    for i in 0..=255u8 {
        f.extend_from_slice(&[i, i, i, 0]);
    }
    for y in (0..height as usize).rev() {
        f.extend_from_slice(&pixels[y * width as usize..(y + 1) * width as usize]);
        f.resize(f.len() + row - width as usize, 0);
    }
    f
}
