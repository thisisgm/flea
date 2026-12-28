//! Windows media preview sandbox stub matching `media_preview::sandbox`.
use super::engine::{feed, Backend, Feed, Playback, Request};
use flea::ui_logic_media_preview::frame::{Command, Event, Failure};
use std::io;
use std::path::PathBuf;

pub struct Sandbox {
    pub executable: PathBuf,
    pub bwrap: PathBuf,
}

impl Sandbox {
    pub fn current() -> io::Result<Self> {
        Ok(Self {
            executable: std::env::current_exe()?,
            bwrap: PathBuf::new(),
        })
    }
}

struct NoopPlayback;
impl Playback for NoopPlayback {
    fn send(&mut self, _command: Command) {}
    fn pids(&self) -> Vec<u32> {
        Vec::new()
    }
}

impl Backend for Sandbox {
    fn start(&self, _request: &Request) -> Result<(Box<dyn Playback>, Feed), String> {
        let (sender, feed) = feed();
        sender.event(Event::Failed(Failure::Helper));
        sender.closed();
        Ok((Box::new(NoopPlayback), feed))
    }
}
