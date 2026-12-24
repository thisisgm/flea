// The video worker link and its bounded retry across an idle exit.
use super::{
    gone_because, open_job_files, read_byte, reap_exited, settle_on_exit, spawn_worker_process,
    worker_exited_cleanly, Exit, Heard, JobFiles, State, WorkerLink, IDLE_EXIT_WAIT,
};
use crate::backend::{
    child::Ran,
    jail::AtomicSandboxPid,
    thumbreq::identity,
    thumbworker::{FAILED, IDLE_ENV, REQUEST_BYTES, SONAME, SUCCEEDED, VIDEO_CANCELLED},
    workerlink::Cancelled,
};
use crate::fdpass;
use std::{
    io::Seek,
    os::fd::{AsRawFd, OwnedFd},
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

const REPLY_GRACE: Duration = Duration::from_secs(5);
const OFF_SWITCH: &str = "FLEA_THUMB_WORKER";

impl WorkerLink {
    pub fn new() -> WorkerLink {
        let off = std::env::var(OFF_SWITCH).is_ok_and(|v| v == "off");
        WorkerLink {
            state: Arc::new(Mutex::new(if off { State::Gone } else { State::Unstarted })),
            image: crate::backend::imgthumb::link::ImageWorkerLink::new(),
            #[cfg(test)]
            spawner: None,
        }
    }

    pub(crate) fn image(&self) -> &crate::backend::imgthumb::link::ImageWorkerLink {
        &self.image
    }

    #[cfg(test)]
    pub(crate) fn with_image_for_test(
        image: crate::backend::imgthumb::link::ImageWorkerLink,
    ) -> Self {
        WorkerLink {
            state: Arc::new(Mutex::new(State::Gone)),
            image,
            spawner: None,
        }
    }

    // The pool asks under its queue lock, so a link busy with another job counts as accepting and generate decides.
    pub(crate) fn may_accept(&self) -> bool {
        !self
            .state
            .try_lock()
            .is_ok_and(|state| matches!(*state, State::Gone))
    }

    fn spawn(&self) -> Result<(crate::backend::jail::Jailed, OwnedFd), String> {
        #[cfg(test)]
        if let Some(spawner) = &self.spawner {
            return spawner();
        }
        let idle = std::env::var(IDLE_ENV).ok();
        spawn_worker_process(
            "--thumb-worker",
            idle.as_deref().map(|value| (IDLE_ENV, value)),
            &SONAME.to_string_lossy(),
            settle_on_exit(Arc::downgrade(&self.state), Self::settle_exit),
        )
    }

    // A job that was in flight still hears its reply close, and Unstarted or Gone decides its retry.
    pub(super) fn settle_exit(state: &mut State, exited: &Arc<AtomicSandboxPid>) -> bool {
        let running = match state {
            State::Running { jailed, .. } => Some(jailed),
            _ => None,
        };
        match reap_exited(running, exited) {
            Exit::Pending => return false,
            Exit::Replaced => {}
            Exit::Clean => *state = State::Unstarted,
            Exit::Failed => Self::retire(state, "exited with a failure"),
        }
        true
    }

    fn recycle_if_idle_exited(state: &mut State) -> bool {
        let State::Running { jailed, .. } = state else {
            return false;
        };
        if !worker_exited_cleanly(jailed, IDLE_EXIT_WAIT) {
            return false;
        }
        *state = State::Unstarted;
        true
    }

    fn start_if_unstarted(&self, state: &mut State) {
        if !matches!(state, State::Unstarted) {
            return;
        }
        *state = match self.spawn() {
            Ok((jailed, requests)) => State::Running {
                jailed,
                requests: Arc::new(requests),
            },
            Err(why) => {
                eprintln!("flea: the thumbnail worker did not start ({}), so videos use the thumbnailer program", why);
                State::Gone
            }
        };
    }

    // Starts the process ahead of its first job; a job that arrives meanwhile waits on the same lock and uses it.
    pub(crate) fn warm(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        self.start_if_unstarted(&mut state);
    }

    // Hold the lock across each send so simultaneous requests share one replacement worker.
    fn send(&self, payload: &[u8], fds: &[i32], can_retry: &mut bool) -> Option<Arc<OwnedFd>> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        loop {
            self.start_if_unstarted(&mut state);
            let State::Running { requests, .. } = &*state else {
                return None;
            };
            if fdpass::send(requests.as_raw_fd(), payload, fds).is_ok() {
                return Some(Arc::clone(requests));
            }
            if Self::recycle_if_idle_exited(&mut state) {
                if std::mem::replace(can_retry, false) {
                    continue;
                }
                return None;
            }
            Self::retire(&mut state, "stopped taking requests");
            return None;
        }
    }

    fn retry_reply(&self, sent: &Arc<OwnedFd>, heard: &Heard, can_retry: &mut bool) -> bool {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let closed = matches!(heard, Heard::Closed);
        match &*state {
            State::Running { requests, .. } if Arc::ptr_eq(requests, sent) => {
                if closed && Self::recycle_if_idle_exited(&mut state) {
                    return std::mem::replace(can_retry, false);
                }
                Self::retire(&mut state, gone_because(heard));
                false
            }
            // A concurrent sender already recycled the worker that accepted this job.
            State::Running { .. } | State::Unstarted => {
                closed && std::mem::replace(can_retry, false)
            }
            State::Gone => false,
        }
    }

    fn retire(state: &mut State, why: &str) {
        if let State::Running { jailed, .. } = state {
            if !matches!(jailed.child.try_wait(), Ok(Some(_))) {
                crate::backend::jail::kill_tree(jailed);
            }
            eprintln!(
                "flea: the thumbnail worker {}, so videos use the thumbnailer program",
                why
            );
        }
        *state = State::Gone;
    }

    // Some only for a thumbnail the worker made or an input that is not a file to judge; None sends the job down the exec path; the caller settles cancellation first.
    pub fn generate(
        &self,
        input: &Path,
        output: &Path,
        size: u32,
        film_strip: bool,
        limit: Duration,
        identity: Option<&identity::Shared>,
    ) -> Result<Option<Ran>, Cancelled> {
        if identity.is_some_and(identity::video_cancelled) {
            return Err(Cancelled);
        }
        if matches!(
            *self
                .state
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()),
            State::Gone
        ) {
            return Ok(None);
        }
        let (input, mut output) = match open_job_files(input, output) {
            JobFiles::Ready(i, o) => (i, o),
            JobFiles::NotRegular => return Ok(Some(Ran::NotStarted)),
            JobFiles::OutputUnopened => return Ok(None),
        };
        let mut payload = [0u8; REQUEST_BYTES];
        payload[..4].copy_from_slice(&size.to_le_bytes());
        payload[4] = u8::from(film_strip);
        let mut can_retry = true;
        loop {
            let Ok((reply, theirs)) = fdpass::pair() else {
                return Ok(None);
            };
            let reply = Arc::new(reply);
            if identity.is_some_and(|shared| !identity::arm_video(shared, &reply)) {
                return Err(Cancelled);
            }
            let Some(sent) = self.send(
                &payload,
                &[input.as_raw_fd(), output.as_raw_fd(), theirs.as_raw_fd()],
                &mut can_retry,
            ) else {
                return Ok(None);
            };
            // Only the worker holds the far end so its death reads as a closed socket.
            drop(theirs);
            match read_byte(&reply, limit + REPLY_GRACE) {
                Heard::Byte(VIDEO_CANCELLED) => return Err(Cancelled),
                Heard::Byte(SUCCEEDED) => return Ok(Some(Ran::Succeeded)),
                Heard::Byte(FAILED) => return Ok(None),
                heard => {
                    let retry = self.retry_reply(&sent, &heard, &mut can_retry);
                    if identity.is_some_and(identity::video_cancelled) {
                        return Err(Cancelled);
                    }
                    if !retry || output.set_len(0).and_then(|()| output.rewind()).is_err() {
                        return Ok(None);
                    }
                }
            }
        }
    }
}
