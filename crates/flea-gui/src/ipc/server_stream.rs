use super::CLIENT_TIMEOUT;
use flea::i18n::I18n;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

pub(super) struct DeadlineStream<'a> {
    pub(super) stream: &'a UnixStream,
    pub(super) i18n: &'a I18n,
    deadline: Instant,
}

impl<'a> DeadlineStream<'a> {
    pub(super) fn new(stream: &'a UnixStream, i18n: &'a I18n) -> Self {
        Self {
            stream,
            i18n,
            deadline: Instant::now() + CLIENT_TIMEOUT,
        }
    }

    pub(super) fn restart(&mut self) {
        self.deadline = Instant::now() + CLIENT_TIMEOUT;
    }

    fn remaining(&self, message: impl FnOnce() -> String) -> io::Result<Duration> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|remaining| !remaining.is_zero())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, message()))
    }
}

impl Read for DeadlineStream<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(Some(
            self.remaining(|| self.i18n.tr("ipc.request_timed_out"))?,
        ))?;
        self.stream.read(bytes)
    }
}

impl Write for DeadlineStream<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.stream
            .set_write_timeout(Some(self.remaining(|| "Agent reply timed out".into())?))?;
        self.stream.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}
