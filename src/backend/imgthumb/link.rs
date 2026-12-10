// Backend link to `flea --image-thumb-worker`: lazy start, idle-exit respawn, and seamless exec fallback.
use super::{ImageFormat, IDLE_ENV, REQUEST_BYTES};
use crate::backend::child::Ran;
use crate::backend::thumbspec::Spec;
use crate::backend::workerlink::{
    gone_because, open_job_files, read_byte, spawn_worker_process, Heard, JobFiles,
};
use crate::fdpass;
use flea::forkjail::{FAILED, SUCCEEDED};
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

const REPLY_GRACE: Duration = Duration::from_secs(5);
const WORKER_OFF_SWITCH: &str = "FLEA_THUMB_WORKER";
const IMAGE_OFF_SWITCH: &str = "FLEA_IMAGE_THUMB_WORKER";

enum State {
    Unstarted,
    Running {
        jailed: crate::backend::jail::Jailed,
        requests: OwnedFd,
    },
    Gone,
}

pub struct ImageWorkerLink {
    state: Mutex<State>,
}

/// Accepts standard glycin-thumbnailer or gdk-pixbuf-thumbnailer specs for JPEG, PNG, and WebP.
pub fn image_worker_shape(spec: &Spec, canonical_mime: &str) -> Option<ImageFormat> {
    let format = match canonical_mime {
        "image/jpeg" => ImageFormat::Jpeg,
        "image/png" => ImageFormat::Png,
        "image/webp" => ImageFormat::Webp,
        _ => return None,
    };
    let program = Path::new(spec.exec.first()?).file_name()?.to_str()?;
    let args = &spec.exec[1..];
    match program {
        "glycin-thumbnailer" if valid_glycin_args(args) => Some(format),
        "gdk-pixbuf-thumbnailer" if valid_gdk_args(args) => Some(format),
        _ => None,
    }
}

fn valid_glycin_args(args: &[String]) -> bool {
    let (mut input, mut output, mut size) = (false, false, false);
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let next = args.get(i + 1).map(String::as_str);
        let (slot, step) = match a {
            "-i" | "--input" if matches!(next, Some("%i" | "%u")) => (&mut input, 2),
            "-o" | "--output" if next == Some("%o") => (&mut output, 2),
            "-s" | "--size" if next == Some("%s") => (&mut size, 2),
            "--input=%i" | "--input=%u" => (&mut input, 1),
            "--output=%o" => (&mut output, 1),
            "--size=%s" => (&mut size, 1),
            _ => return false,
        };
        if *slot {
            return false;
        }
        *slot = true;
        i += step;
    }
    input && output && size
}

fn valid_gdk_args(args: &[String]) -> bool {
    let (mut input, mut output, mut size) = (false, false, false);
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let next = args.get(i + 1).map(String::as_str);
        let (slot, step) = match a {
            "-s" | "--size" if next == Some("%s") => (&mut size, 2),
            "--size=%s" => (&mut size, 1),
            "%i" | "%u" => (&mut input, 1),
            "%o" => (&mut output, 1),
            _ => return false,
        };
        if *slot {
            return false;
        }
        *slot = true;
        i += step;
    }
    input && output && size
}

impl ImageWorkerLink {
    pub fn new() -> Self {
        let off = std::env::var(WORKER_OFF_SWITCH).is_ok_and(|v| v == "off")
            || std::env::var(IMAGE_OFF_SWITCH).is_ok_and(|v| v == "off");
        Self {
            state: Mutex::new(if off { State::Gone } else { State::Unstarted }),
        }
    }

    #[cfg(test)]
    pub(crate) fn disabled() -> Self {
        Self {
            state: Mutex::new(State::Gone),
        }
    }

    #[cfg(test)]
    pub(crate) fn is_running(&self) -> bool {
        matches!(
            *self.state.lock().unwrap_or_else(|e| e.into_inner()),
            State::Running { .. }
        )
    }

    #[cfg(test)]
    pub(crate) fn is_unstarted(&self) -> bool {
        matches!(
            *self.state.lock().unwrap_or_else(|e| e.into_inner()),
            State::Unstarted
        )
    }

    #[cfg(test)]
    pub(crate) fn is_gone(&self) -> bool {
        matches!(
            *self.state.lock().unwrap_or_else(|e| e.into_inner()),
            State::Gone
        )
    }

    fn spawn() -> Result<(crate::backend::jail::Jailed, OwnedFd), String> {
        let idle_val = std::env::var(IDLE_ENV)
            .ok()
            .filter(|v| v.parse::<u64>().is_ok());
        let env_pair = idle_val.as_deref().map(|v| (IDLE_ENV, v));
        spawn_worker_process("--image-thumb-worker", env_pair, "libpng16.so.16")
    }

    fn recycle_if_idle_exited(state: &mut State) -> bool {
        let exited_ok = match state {
            State::Running { jailed, .. } => {
                matches!(jailed.child.try_wait(), Ok(Some(status)) if status.success())
            }
            _ => false,
        };
        if exited_ok {
            *state = State::Unstarted;
        }
        exited_ok
    }

    fn send(&self, payload: &[u8], fds: &[i32]) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Self::recycle_if_idle_exited(&mut state);
        for attempt in 0..2 {
            if matches!(*state, State::Unstarted) {
                *state = match Self::spawn() {
                    Ok((jailed, requests)) => State::Running { jailed, requests },
                    Err(why) => {
                        eprintln!(
                            "flea: the image thumbnail worker did not start ({}), so images use the thumbnailer program",
                            why
                        );
                        State::Gone
                    }
                };
            }
            let sent = match &*state {
                State::Running { requests, .. } => {
                    fdpass::send(requests.as_raw_fd(), payload, fds).is_ok()
                }
                _ => return false,
            };
            if sent {
                return true;
            }
            if attempt == 0 && Self::recycle_if_idle_exited(&mut state) {
                continue;
            }
            Self::retire(&mut state, "stopped taking requests");
            return false;
        }
        false
    }

    fn retire(state: &mut State, why: &str) {
        if let State::Running { jailed, .. } = state {
            crate::backend::jail::kill_tree(jailed);
            eprintln!(
                "flea: the image thumbnail worker {}, so images use the thumbnailer program",
                why
            );
        }
        *state = State::Gone;
    }

    /// Generates an image thumbnail through the persistent confined worker; None falls back to exec path.
    pub fn generate(
        &self,
        input: &Path,
        output: &Path,
        size: u32,
        format: ImageFormat,
        limit: Duration,
    ) -> Option<Ran> {
        if matches!(
            *self.state.lock().unwrap_or_else(|e| e.into_inner()),
            State::Gone
        ) {
            return None;
        }
        let (input_file, output_file) = match open_job_files(input, output) {
            JobFiles::Ready(i, o) => (i, o),
            JobFiles::NotRegular => return Some(Ran::NotStarted),
            JobFiles::OutputUnopened => return None,
        };
        let mut payload = [0u8; REQUEST_BYTES];
        payload[..4].copy_from_slice(&size.to_le_bytes());
        payload[4] = format.as_byte();
        for attempt in 0..2 {
            let Ok((reply, theirs)) = fdpass::pair() else {
                return None;
            };
            if !self.send(
                &payload,
                &[
                    input_file.as_raw_fd(),
                    output_file.as_raw_fd(),
                    theirs.as_raw_fd(),
                ],
            ) {
                return None;
            }
            drop(theirs);
            match read_byte(&reply, limit + REPLY_GRACE) {
                Heard::Byte(SUCCEEDED) => return Some(Ran::Succeeded),
                Heard::Byte(FAILED) => {
                    let _ = output_file.set_len(0);
                    return None;
                }
                Heard::Closed if attempt == 0 => {
                    let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    if Self::recycle_if_idle_exited(&mut state) {
                        let _ = output_file.set_len(0);
                        continue;
                    }
                    Self::retire(&mut state, gone_because(&Heard::Closed));
                    let _ = output_file.set_len(0);
                    return None;
                }
                heard => {
                    let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                    Self::retire(&mut state, gone_because(&heard));
                    let _ = output_file.set_len(0);
                    return None;
                }
            }
        }
        None
    }
}

impl Drop for ImageWorkerLink {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let State::Running { jailed, .. } = &mut *state {
            crate::backend::jail::kill_tree(jailed);
        }
        *state = State::Gone;
    }
}
