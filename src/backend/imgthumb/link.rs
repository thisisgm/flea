// Backend link to `flea --image-thumb-worker`: lazy start, idle-exit respawn, and seamless exec fallback.
use super::{routes, zip_thumb, ImageFormat, PackReply, IDLE_ENV, RAW_PACK_FLAG, REQUEST_BYTES};
use crate::backend::child::Ran;
use crate::backend::jail::AtomicSandboxPid;
use crate::backend::thumbs::source::Source;
use crate::backend::thumbspec::Spec;
use crate::backend::workerlink::{
    gone_because, open_job_files, read_byte, reap_exited, settle_on_exit, spawn_worker_process,
    worker_exited_cleanly, Exit, Heard, JobFiles, IDLE_EXIT_WAIT,
};
use crate::fdpass;
use flea::forkjail::{BAD_IMAGE, FAILED, JOB_MACHINE, NO_CODEC, NO_SPACE, SUCCEEDED};
use std::io::Seek;
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const REPLY_GRACE: Duration = Duration::from_secs(5);
const WORKER_OFF_SWITCH: &str = "FLEA_THUMB_WORKER";
const IMAGE_OFF_SWITCH: &str = "FLEA_IMAGE_THUMB_WORKER";

#[cfg(test)]
type TestSpawner =
    Arc<dyn Fn() -> Result<(crate::backend::jail::Jailed, OwnedFd), String> + Send + Sync>;

enum State {
    Unstarted,
    Running {
        jailed: crate::backend::jail::Jailed,
        requests: OwnedFd,
        generation: u64,
    },
    Gone,
}

struct Inner {
    state: State,
    next_gen: u64,
}

pub struct ImageWorkerLink {
    inner: Arc<Mutex<Inner>>,
    #[cfg(test)]
    spawner: Option<TestSpawner>,
}

// Sample input: Spec { exec: ["/usr/bin/glycin-thumbnailer", "--input", "%u", "--output", "%o", "--size", "%s"] } with canonical MIME "image/jpeg".
pub fn image_worker_shape(spec: &Spec, canonical_mime: &str) -> Option<ImageFormat> {
    let format = routes::standard_image(canonical_mime)?;
    let program = Path::new(spec.exec.first()?).file_name()?.to_str()?;
    let args = &spec.exec[1..];
    match program {
        "glycin-thumbnailer" if valid_glycin_args(args) => Some(format),
        "gdk-pixbuf-thumbnailer" if valid_gdk_args(args) => Some(format),
        _ => None,
    }
}

// Sample input: ["--input", "%u", "--output", "%o", "--size", "%s"] or ["-i", "%i", "-o", "%o", "-s", "%s"] or ["--input=%u", "--output=%o", "--size=%s"].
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

// Sample input: ["-s", "%s", "%u", "%o"] or ["--size=%s", "%i", "%o"] from gdk-pixbuf-thumbnailer.thumbnailer.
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
            inner: Arc::new(Mutex::new(Inner {
                state: if off { State::Gone } else { State::Unstarted },
                next_gen: 1,
            })),
            #[cfg(test)]
            spawner: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn disabled() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                state: State::Gone,
                next_gen: 1,
            })),
            spawner: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_running_and_spawner(
        jailed: crate::backend::jail::Jailed,
        requests: OwnedFd,
        spawner: Option<TestSpawner>,
    ) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                state: State::Running {
                    jailed,
                    requests,
                    generation: 1,
                },
                next_gen: 2,
            })),
            spawner,
        }
    }

    #[cfg(test)]
    pub(crate) fn is_running(&self) -> bool {
        matches!(
            self.inner.lock().unwrap_or_else(|e| e.into_inner()).state,
            State::Running { .. }
        )
    }

    #[cfg(test)]
    pub(crate) fn is_unstarted(&self) -> bool {
        matches!(
            self.inner.lock().unwrap_or_else(|e| e.into_inner()).state,
            State::Unstarted
        )
    }

    pub(crate) fn is_gone(&self) -> bool {
        matches!(
            self.inner.lock().unwrap_or_else(|e| e.into_inner()).state,
            State::Gone
        )
    }

    #[cfg(test)]
    pub(crate) fn generation(&self) -> Option<u64> {
        match self.inner.lock().unwrap_or_else(|e| e.into_inner()).state {
            State::Running { generation, .. } => Some(generation),
            _ => None,
        }
    }

    fn spawn(&self) -> Result<(crate::backend::jail::Jailed, OwnedFd), String> {
        #[cfg(test)]
        if let Some(spawner) = &self.spawner {
            return spawner();
        }
        let idle_val = std::env::var(IDLE_ENV)
            .ok()
            .filter(|v| v.parse::<u64>().is_ok());
        let env_pair = idle_val.as_deref().map(|v| (IDLE_ENV, v));
        let on_exit = settle_on_exit(Arc::downgrade(&self.inner), Self::settle_exit);
        spawn_worker_process("--image-thumb-worker", env_pair, "libpng16.so.16", on_exit)
    }

    fn settle_exit(inner: &mut Inner, exited: &Arc<AtomicSandboxPid>) -> bool {
        let running = match &mut inner.state {
            State::Running { jailed, .. } => Some(jailed),
            _ => None,
        };
        match reap_exited(running, exited) {
            Exit::Pending => return false,
            Exit::Replaced => {}
            Exit::Clean => inner.state = State::Unstarted,
            Exit::Failed => Self::retire(&mut inner.state, "exited with a failure"),
        }
        true
    }

    // Waits up to wait_limit for bwrap teardown after an idle exit so a clean exit 0 recycles instead of retiring.
    fn recycle_if_idle_exited(state: &mut State, wait_limit: Duration) -> bool {
        let exited_ok = match state {
            State::Running { jailed, .. } => worker_exited_cleanly(jailed, wait_limit),
            _ => false,
        };
        if exited_ok {
            *state = State::Unstarted;
        }
        exited_ok
    }

    fn send(&self, payload: &[u8], fds: &[i32]) -> Option<u64> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        Self::recycle_if_idle_exited(&mut inner.state, Duration::ZERO);
        for attempt in 0..2 {
            if matches!(inner.state, State::Unstarted) {
                inner.state = match self.spawn() {
                    Ok((jailed, requests)) => {
                        let generation = inner.next_gen;
                        inner.next_gen = inner.next_gen.wrapping_add(1);
                        State::Running {
                            jailed,
                            requests,
                            generation,
                        }
                    }
                    Err(why) => {
                        eprintln!(
                            "flea: the image thumbnail worker did not start ({}), so images use the thumbnailer program",
                            why
                        );
                        State::Gone
                    }
                };
            }
            let (sent, generation) = match &inner.state {
                State::Running {
                    requests,
                    generation,
                    ..
                } => (
                    fdpass::send(requests.as_raw_fd(), payload, fds).is_ok(),
                    *generation,
                ),
                _ => return None,
            };
            if sent {
                return Some(generation);
            }
            if attempt == 0 && Self::recycle_if_idle_exited(&mut inner.state, IDLE_EXIT_WAIT) {
                continue;
            }
            Self::retire(&mut inner.state, "stopped taking requests");
            return None;
        }
        None
    }

    fn retire(state: &mut State, why: &str) {
        if let State::Running { jailed, .. } = state {
            // A reaped child's pid may already name another process, so only an unreaped one is signalled.
            if !matches!(jailed.child.try_wait(), Ok(Some(_))) {
                crate::backend::jail::kill_tree(jailed);
            }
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
        self.generate_job(input, output, size, format.as_byte(), limit, None)
            .map(|reply| matches!(reply, PackReply::Succeeded).then_some(Ran::Succeeded))
            .unwrap_or_else(Some)
    }

    pub(super) fn generate_job(
        &self,
        input: &Path,
        output: &Path,
        size: u32,
        format_byte: u8,
        limit: Duration,
        source: Option<&Source<'_>>,
    ) -> Result<PackReply, Ran> {
        if self.is_gone() {
            return Ok(PackReply::Gone);
        }
        let (input_file, mut output_file) = match open_job_files(input, output) {
            JobFiles::Ready(i, o) if source.is_none_or(|s| s.opened(&i)) => (i, o),
            JobFiles::Ready(..) | JobFiles::NotRegular => return Err(Ran::NotStarted),
            JobFiles::OutputUnopened => return Ok(PackReply::Gone),
        };
        let mut payload = [0u8; REQUEST_BYTES];
        payload[..4].copy_from_slice(&size.to_le_bytes());
        if format_byte & !RAW_PACK_FLAG == ImageFormat::ZipThumb.as_byte() {
            let named = source.map_or(input, Source::named);
            payload[3] = zip_thumb::Kind::for_path(named) as u8;
        }
        payload[4] = format_byte;
        for attempt in 0..2 {
            let Ok((reply, theirs)) = fdpass::pair() else {
                return Ok(PackReply::Gone);
            };
            let Some(sent_gen) = self.send(
                &payload,
                &[
                    input_file.as_raw_fd(),
                    output_file.as_raw_fd(),
                    theirs.as_raw_fd(),
                ],
            ) else {
                return Ok(PackReply::Gone);
            };
            drop(theirs);
            let heard = read_byte(&reply, limit + REPLY_GRACE);
            if matches!(heard, Heard::Byte(SUCCEEDED)) {
                return Ok(PackReply::Succeeded);
            }
            let (reply, retry) = match heard {
                Heard::Byte(JOB_MACHINE) => return Err(Ran::NotStarted),
                Heard::Byte(NO_CODEC) => (PackReply::NoCodec, false),
                Heard::Byte(BAD_IMAGE) => (PackReply::BadFile, false),
                Heard::Byte(FAILED) => (PackReply::Refused, false),
                Heard::Byte(NO_SPACE) => (PackReply::NoSpace, false),
                Heard::Closed if attempt == 0 => {
                    let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    let retry = match inner.state {
                        State::Unstarted => true,
                        State::Running { generation, .. } if generation != sent_gen => true,
                        State::Running { .. } => {
                            if Self::recycle_if_idle_exited(&mut inner.state, IDLE_EXIT_WAIT) {
                                true
                            } else {
                                Self::retire(&mut inner.state, gone_because(&Heard::Closed));
                                false
                            }
                        }
                        State::Gone => false,
                    };
                    (PackReply::Gone, retry)
                }
                heard => {
                    let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    if matches!(
                        inner.state,
                        State::Running { generation, .. } if generation == sent_gen
                    ) {
                        Self::retire(&mut inner.state, gone_because(&heard));
                    }
                    (PackReply::Gone, false)
                }
            };
            let _ = output_file.set_len(0);
            let _ = output_file.rewind();
            if !retry {
                return Ok(reply);
            }
        }
        Ok(PackReply::Gone)
    }
}

impl Drop for ImageWorkerLink {
    fn drop(&mut self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let State::Running { jailed, .. } = &mut inner.state {
            crate::backend::jail::kill_tree(jailed);
        }
        inner.state = State::Gone;
    }
}

#[cfg(test)]
#[path = "link_tests.rs"]
mod link_tests;
