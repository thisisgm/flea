//! What the kernel tells every socket that listens, unasked.

use std::io::{
    self,
    ErrorKind::{Interrupted, WouldBlock},
};
use std::time::Duration;

use super::{align, u16_at, u32_at, unanswered, Socket, HEADER};

/// A change the kernel tells of.
#[derive(Debug, Clone)]
pub struct Event {
    pub ty: u16,
    /// The netlink port of the program that asked for the change, or 0 where
    /// the kernel made it by itself.
    pub port: u32,
    pub payload: Vec<u8>,
}

impl Socket {
    /// A socket that hears of the changes in `groups`, a mask, from now on.
    pub fn listening(protocol: i32, groups: u32) -> io::Result<Socket> {
        Socket::bound(protocol, groups)
    }

    /// The next changes, or none when `wait` ended without any.
    pub fn hear(&mut self, wait: Duration) -> io::Result<Vec<Event>> {
        // No timeout at all is what zero would mean.
        let wait = wait.max(Duration::from_millis(1));
        self.fd.set_read_timeout(Some(wait))?;
        let n = match std::io::Read::read(&mut &self.fd, &mut self.buf) {
            Ok(n) => n,
            // A signal cuts the wait short too, and is no reason to stop listening.
            Err(error) if matches!(error.kind(), WouldBlock | Interrupted) => {
                return Ok(Vec::new());
            }
            Err(error) => return Err(unanswered(error)),
        };
        let mut rest = &self.buf[..n];
        let mut out = Vec::new();
        while rest.len() >= HEADER {
            let len = u32_at(rest, 0) as usize;
            if len < HEADER || len > rest.len() {
                return Err(io::Error::other("a truncated netlink message"));
            }
            out.push(Event {
                ty: u16_at(rest, 4),
                port: u32_at(rest, 12),
                payload: rest[HEADER..len].to_vec(),
            });
            rest = &rest[align(len).min(rest.len())..];
        }
        Ok(out)
    }
}
