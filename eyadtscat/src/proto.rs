//! Wire format: u32 length (LE), u8 kind, body.
use crate::task::Task;
use std::io::{self, Read, Write};

pub const VERSION: u8 = 2;
const MAX_FRAME: usize = 17 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub enum Msg {
    Hello { version: u8 },
    Work { id: u32, task: Task },
    Done { id: u32, data: Vec<u8> },
    Bye,
}

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.to_string())
}

pub fn write(w: &mut (impl Write + ?Sized), m: &Msg) -> io::Result<()> {
    let mut b = Vec::new();
    match m {
        Msg::Hello { version } => b.extend_from_slice(&[0, *version]),
        Msg::Work { id, task } => {
            b.push(1);
            b.extend_from_slice(&id.to_le_bytes());
            b.extend_from_slice(&task.encode());
        }
        Msg::Done { id, data } => {
            b.push(2);
            b.extend_from_slice(&id.to_le_bytes());
            b.extend_from_slice(data);
        }
        Msg::Bye => b.push(3),
    }
    w.write_all(&(b.len() as u32).to_le_bytes())?;
    w.write_all(&b)?;
    w.flush()
}

fn take<const N: usize>(b: &mut &[u8]) -> io::Result<[u8; N]> {
    let (head, rest) = b.split_first_chunk::<N>().ok_or_else(|| bad("short frame"))?;
    *b = rest;
    Ok(*head)
}

pub fn read(r: &mut (impl Read + ?Sized)) -> io::Result<Msg> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len == 0 || len > MAX_FRAME {
        return Err(bad("bad frame length"));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf)?;
    let mut b = &buf[..];
    Ok(match take::<1>(&mut b)?[0] {
        0 => Msg::Hello { version: take::<1>(&mut b)?[0] },
        1 => {
            let id = u32::from_le_bytes(take(&mut b)?);
            Msg::Work { id, task: Task::decode(b).ok_or_else(|| bad("bad task"))? }
        }
        2 => {
            let id = u32::from_le_bytes(take(&mut b)?);
            Msg::Done { id, data: b.to_vec() }
        }
        3 => Msg::Bye,
        _ => return Err(bad("unknown message")),
    })
}
