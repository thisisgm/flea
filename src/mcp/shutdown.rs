use std::io;
use std::net::Shutdown as SocketShutdown;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Default)]
pub(super) struct Shutdown(Mutex<State>);

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Waiting(Arc<UnixStream>),
    Stopped,
}

#[derive(Debug)]
pub(super) struct WaitCancelled;

impl std::fmt::Display for WaitCancelled {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Wait cancelled because MCP stdin closed")
    }
}

impl std::error::Error for WaitCancelled {}

impl Shutdown {
    pub(super) fn wait<T>(
        &self,
        socket: Arc<UnixStream>,
        exchange: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        {
            let mut state = self.state();
            if matches!(*state, State::Stopped) {
                return Err(io::Error::other(WaitCancelled));
            }
            *state = State::Waiting(socket);
        }
        let result = exchange();
        let mut state = self.state();
        if matches!(*state, State::Stopped) {
            return result.map_err(|_| io::Error::other(WaitCancelled));
        }
        *state = State::Idle;
        result
    }

    pub(super) fn is_stopped(&self) -> bool {
        matches!(*self.state(), State::Stopped)
    }

    pub(super) fn stop(&self) {
        let mut state = self.state();
        if let State::Waiting(socket) = &*state {
            let _ = socket.shutdown(SocketShutdown::Both);
        }
        *state = State::Stopped;
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}
