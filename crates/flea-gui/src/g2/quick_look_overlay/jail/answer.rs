//! What the window hears from one job: every answer checked before a byte of it is used.
use super::fdpass;
use super::forkjail::{PollFd, FAILED, NOT_STARTED, POLLIN, SUCCEEDED};
use super::wire;
use super::worker::{DEADLINE, FROZEN, F_GET_SEALS};
use crate::g2::quick_look_overlay::RasterRefusal;
use gpui::RenderImage;
use std::ffi::c_int;
use std::fs::File;
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::Arc;
use std::time::{Duration, Instant};

// Past the job's own deadline, the time the worker has to reap the child and answer.
const GRACE: Duration = Duration::from_secs(1);
// How often a waiting decode looks at whether it is still wanted.
const SLICE_MS: c_int = 5;
pub(super) const EINTR: i32 = 4;

unsafe extern "C" {
    fn fcntl(fd: c_int, command: c_int, ...) -> c_int;
    fn poll(fds: *mut PollFd, nfds: usize, timeout: c_int) -> c_int;
}

/// What a job answered: a whole picture and whether it is final, or an animation's lead with the rest still coming.
pub(super) enum Heard {
    Whole(Arc<RenderImage>, bool),
    Lead(Arc<RenderImage>),
}

// Sample: [PIXELS] or [PIXELS_FINAL] with a memfd, then [SUCCEEDED]; [TOO_LARGE] then [FAILED]; or [LEAD], [CHUNK]..., [END], [SUCCEEDED]. A refusal carries the reason the log line names.
pub(super) fn receive(
    socket: &OwnedFd,
    target: (u32, u32),
    current: &dyn Fn() -> bool,
    lead: bool,
) -> Result<Heard, (RasterRefusal, &'static str)> {
    let unreadable = |why| Err((RasterRefusal::Unreadable, why));
    let until = Instant::now() + DEADLINE + GRACE;
    let mut refusal = RasterRefusal::Unreadable;
    let mut frames: Vec<gpui::ImageFrame> = Vec::new();
    let mut spanned: u64 = 0;
    loop {
        // Returning drops the socket, and the worker ends a child whose caller hung up.
        if !current() {
            return unreadable("no longer wanted");
        }
        if Instant::now() >= until {
            return unreadable("the worker did not answer in time");
        }
        if wait(socket, Duration::from_millis(SLICE_MS as u64)).is_none() {
            continue;
        }
        let message = match fdpass::recv(socket.as_raw_fd()) {
            Ok(Some(message)) => message,
            Err(error) if error.raw_os_error() == Some(EINTR) => continue,
            _ => return unreadable("the worker went away mid-job"),
        };
        match (message.payload.as_slice(), message.fds.as_slice()) {
            // A checked sealed answer is the whole picture, so the window never waits for the child to exit and unmap its frames.
            ([kind @ (wire::PIXELS | wire::PIXELS_FINAL)], [memfd]) => {
                return match checked(memfd, target) {
                    Some(pixels) => Ok(Heard::Whole(pixels, *kind == wire::PIXELS_FINAL)),
                    None => unreadable("the answer failed its checks"),
                }
            }
            ([wire::LEAD], [memfd]) if lead => {
                return match checked(memfd, target) {
                    Some(pixels) if pixels.frame_count() == 1 => Ok(Heard::Lead(pixels)),
                    _ => unreadable("the lead failed its checks"),
                }
            }
            // A request that did not ask for a lead waits for the chunks, which start at the same frame.
            ([wire::LEAD], [_]) => {}
            // Each chunk is copied as it lands, while the child decodes the next; the sum is held to one answer's bounds before the copy.
            ([wire::CHUNK], [memfd]) => {
                let Some(file) = sealed(memfd) else {
                    return unreadable("a chunk failed its checks");
                };
                spanned =
                    spanned.saturating_add(file.metadata().map_or(u64::MAX, |meta| meta.len()));
                if spanned > wire::MAX_ANSWER_BYTES {
                    return unreadable("the animation spans past one answer's byte bound");
                }
                let Some(chunk) = wire::read_frames(&file, target) else {
                    return unreadable("a chunk failed its checks");
                };
                if frames.len() + chunk.len() > wire::MAX_FRAMES {
                    return unreadable("the animation is past one answer's frame bound");
                }
                frames.extend(chunk);
            }
            ([wire::END], []) if !frames.is_empty() => {
                return Ok(Heard::Whole(
                    Arc::new(RenderImage::from_frames(std::mem::take(&mut frames))),
                    true,
                ));
            }
            ([wire::TOO_LARGE], []) => refusal = RasterRefusal::TooLarge,
            ([SUCCEEDED], []) => return Err((refusal, "the worker sent no pixels")),
            ([FAILED], []) => return Err((refusal, "the decode failed")),
            ([NOT_STARTED], []) => return Err((refusal, "the job did not start")),
            _ => return unreadable("the worker sent an unknown answer"),
        }
    }
}

// The answer's pixels, only from a memfd whose size and bytes are sealed, so nothing changes after the checks.
fn checked(memfd: &OwnedFd, target: (u32, u32)) -> Option<Arc<RenderImage>> {
    wire::read(&sealed(memfd)?, target)
}

// The memfd as a file, only when its size and bytes are sealed.
pub(crate) fn sealed(memfd: &OwnedFd) -> Option<File> {
    // SAFETY: fcntl F_GET_SEALS on a descriptor this function borrows.
    let seals = unsafe { fcntl(memfd.as_raw_fd(), F_GET_SEALS) };
    if seals < 0 || seals & FROZEN != FROZEN {
        return None;
    }
    Some(File::from(memfd.try_clone().ok()?))
}

// Whether `socket` has something to read within `timeout`; None on a timeout or a broken poll.
pub(crate) fn wait(socket: &OwnedFd, timeout: Duration) -> Option<()> {
    let until = Instant::now() + timeout;
    loop {
        let left = until.saturating_duration_since(Instant::now()).as_millis() as c_int;
        let mut polled = PollFd {
            fd: socket.as_raw_fd(),
            events: POLLIN,
            revents: 0,
        };
        // SAFETY: one live PollFd for the length of the call.
        let ready = unsafe { poll(&mut polled, 1, left) };
        if ready > 0 {
            return Some(());
        }
        if ready == 0 || std::io::Error::last_os_error().raw_os_error() != Some(EINTR) {
            return None;
        }
    }
}
