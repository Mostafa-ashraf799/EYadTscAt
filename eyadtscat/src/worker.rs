//! Runs on a device that shares its CPU. One chunk at a time.
use crate::engine::Engine;
use crate::limits::Limits;
use crate::proto::{self, Msg};
use crate::transport::Link;
use std::io;

/// Serves until the coordinator says goodbye. Returns chunks completed.
pub fn run(link: &mut dyn Link, engine: Option<&Engine>, limits: &Limits) -> io::Result<u32> {
    proto::write(link, &Msg::Hello { version: proto::VERSION })?;
    let mut done = 0;
    loop {
        match proto::read(link)? {
            // `proto::read` already refused malformed or oversized tasks.
            Msg::Work { id, task } => {
                let data = task.run(engine, limits).map_err(io::Error::other)?;
                proto::write(link, &Msg::Done { id, data })?;
                done += 1;
            }
            Msg::Bye => return Ok(done),
            _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "refused message")),
        }
    }
}
