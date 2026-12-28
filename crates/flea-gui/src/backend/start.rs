use super::{command, transport, worker, Backend, Closing, Event, Failure, Writable};
use flea::protocol::Request;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::{
    io,
    process::Command,
    sync::{atomic::AtomicUsize, mpsc, Arc, Mutex, PoisonError},
    thread,
};

// Bound undrained replies while letting the worker backpressure the child pipe.
pub(super) const REPLY_CHANNEL_CAP: usize = 4096;

impl Backend {
    pub fn start_listing(listing: &crate::navigation::Listing) -> io::Result<Self> {
        let backend = Self::start_with(command(), transport::list_line(listing))?;
        // Pipeline fsinfo behind the initial list so folder class arrives before Frame 1 finishes
        // and first-viewport thumbnails can generate immediately on local drives.
        let _ = backend.line(r#"{"c":"fsinfo"}"#.into());
        Ok(backend)
    }

    pub(crate) fn start_idle() -> io::Result<Self> {
        Self::start_with(command(), r#"{"c":"clipWatch"}"#.into())
    }

    pub fn start_command(
        command: Command,
        path: String,
        select: Option<String>,
        first: usize,
    ) -> io::Result<Self> {
        let mut line = Vec::new();
        Request::List {
            path: &path,
            first,
            select: select.as_deref(),
        }
        .write_to(&mut line)?;
        let line = String::from_utf8_lossy(&line).trim_end().to_owned();
        Self::start_with(command, line)
    }

    // The first line is written before any control, so the child always lists first.
    pub fn start_with(command: Command, first_line: String) -> io::Result<Self> {
        let (requests, receiver) = mpsc::channel();
        #[cfg(unix)]
        let (wake, listener) = {
            let (wake, listener) = UnixStream::pair()?;
            wake.set_nonblocking(true)?;
            listener.set_nonblocking(true)?;
            (wake, listener)
        };
        #[cfg(not(unix))]
        let (wake, listener) = ((), ());
        let closing = Arc::new(Mutex::new(Closing::Open));
        let state = closing.clone();
        let closing_on_fail = closing.clone();
        let folders = Arc::new(Mutex::new(Writable::default()));
        let listed = folders.clone();
        let transfers = Arc::new(Mutex::new(super::transfers::Transfers::default()));
        let answered = transfers.clone();
        let exited = transfers.clone();
        let (output, replies) = async_channel::bounded(REPLY_CHANNEL_CAP);
        let (done, drained) = async_channel::bounded(1);
        let plugin_output = output.clone();
        let _worker = thread::Builder::new()
            .name("flea-backend".into())
            .spawn(move || {
                let worker =
                    worker::Worker::new(receiver, listener, state, (listed, answered), &output);
                if let Err(error) = worker.run(command, first_line) {
                    failed(&output, &closing_on_fail, error);
                }
                exited.lock().unwrap_or_else(PoisonError::into_inner).stop();
                let _ = output.send_blocking(Event::Drained);
                let _ = done.try_send(());
            })?;
        Ok(Self {
            plugin_route: Default::default(),
            plugin_output,
            formats_requests: AtomicUsize::new(0),
            requests,
            closing,
            wake,
            replies,
            drained,
            #[cfg(test)]
            worker: Mutex::new(Some(_worker)),
            thumbs: Default::default(),
            folders,
            transfers,
        })
    }
}

pub(super) fn failed(
    output: &async_channel::Sender<Event>,
    _closing: &Mutex<Closing>,
    error: Failure,
) {
    let _sent = output.send_blocking(Event::Failed(error));
    #[cfg(test)]
    if let Err(err) = _sent {
        let event = err.into_inner();
        let closing = *_closing.lock().unwrap_or_else(PoisonError::into_inner);
        let timed_out = matches!(
            &event,
            Event::Failed(Failure {
                key: "window.backend_timeout",
                ..
            })
        );
        if closing == Closing::Open || timed_out {
            panic!("backend fixture lost a worker failure: {event:?}");
        }
    }
}
