use std::io;
use std::net::Shutdown as SocketShutdown;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, Weak};

#[derive(Default)]
pub(super) struct Shutdown(Mutex<State>);

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Watching(Weak<UnixStream>),
    Stopped,
}

impl Shutdown {
    pub(super) fn watch(&self, socket: &Arc<UnixStream>) -> io::Result<()> {
        let mut state = self.0.lock().unwrap();
        if matches!(*state, State::Stopped) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        // The worker owns each connection and can drop it immediately on an IPC error.
        *state = State::Watching(Arc::downgrade(socket));
        Ok(())
    }

    pub(super) fn is_stopped(&self) -> bool {
        matches!(*self.0.lock().unwrap(), State::Stopped)
    }

    pub(super) fn stop(&self) {
        let previous = std::mem::replace(&mut *self.0.lock().unwrap(), State::Stopped);
        let State::Watching(socket) = previous else {
            return;
        };
        if let Some(socket) = socket.upgrade() {
            let _ = socket.shutdown(SocketShutdown::Both);
        }
    }
}
