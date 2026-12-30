//! The window's side of a PDF: every page question goes to the document's own confined child, and no PDF is parsed in this process.
use super::poppler::{raster_size, ExtractedText, Failure, Raster, MAX_EDGE};
use crate::g2::quick_look_overlay::jail::{self, fdpass, pdf, pdf::Ask, wire};
use flea::backend::regfile;
use std::{
    cell::{Cell, RefCell},
    fs::File,
    os::fd::{AsRawFd, OwnedFd},
    path::Path,
};

// The child's channel, and the socket whose closing makes the worker kill the child whatever it is doing.
struct Session {
    channel: OwnedFd,
    _control: OwnedFd,
}

/// An open document. The file stays open here, so a child that died is replaced by one reading the same file.
pub struct Document {
    file: File,
    count: u32,
    session: RefCell<Option<Session>>,
    // The last size read, since a render asks for its page's size to hold the answer to it.
    sized: Cell<Option<(u32, (f64, f64))>>,
}

impl Document {
    /// Opens a regular file through its link if it is one; a fifo, a directory or a device is refused before anything reads it.
    pub fn open(path: &Path) -> Result<Self, Failure> {
        let file = regfile::open_regular(path)
            .ok_or(Failure::Unreadable)?
            .into_inner();
        let (session, count) = start(&file)?;
        Ok(Document {
            file,
            count,
            session: RefCell::new(Some(session)),
            sized: Cell::new(None),
        })
    }

    pub fn page_count(&self) -> usize {
        self.count as usize
    }

    /// A page's size in points, as the page shows after its own rotation.
    pub fn page_size(&self, index: usize) -> Option<(f64, f64)> {
        let page = self.page(index)?;
        if let Some((_, size)) = self.sized.get().filter(|(sized, _)| *sized == page) {
            return Some(size);
        }
        let size = self.ask(Ask::Size { page }, |answer| {
            pdf::parse_size(&answer.payload)
        })?;
        self.sized.set(Some((page, size)));
        Some(size)
    }

    /// One page at `width` device pixels on white paper, None when it cannot be drawn.
    pub fn render(&self, index: usize, width: u32) -> Option<Raster> {
        let page = self.page(index)?;
        let size = raster_size(self.page_size(index)?, width)?;
        self.ask(Ask::Render { page, width }, |answer| match answer {
            fdpass::Received { payload, fds } if *payload == [pdf::PAGE] => {
                read_page(fds.first()?, size)
            }
            _ => None,
        })
    }

    pub(super) fn page_text(&self, index: usize) -> ExtractedText {
        let text = self.page(index).and_then(|page| {
            self.ask(Ask::Text { page }, |answer| {
                match (answer.payload.as_slice(), answer.fds.as_slice()) {
                    ([pdf::TEXT], [memfd]) => {
                        pdf::read_text(&jail::sealed(memfd)?).map(ExtractedText::Text)
                    }
                    ([pdf::TEXT_EMPTY], []) => Some(ExtractedText::Empty),
                    ([pdf::TEXT_OVER_LIMIT], []) => Some(ExtractedText::OverLimit),
                    _ => None,
                }
            })
        });
        text.unwrap_or(ExtractedText::Failed)
    }

    fn page(&self, index: usize) -> Option<u32> {
        u32::try_from(index).ok().filter(|page| *page < self.count)
    }

    // One question and its checked answer. A dead child is replaced once; a silent one, or one that answers nonsense, is killed.
    fn ask<T>(&self, ask: Ask, read: impl Fn(&fdpass::Received) -> Option<T>) -> Option<T> {
        let mut held = self.session.borrow_mut();
        for _ in 0..2 {
            let session = match held.take() {
                Some(session) => session,
                None => {
                    start(&self.file)
                        .ok()
                        .filter(|(_, count)| *count == self.count)?
                        .0
                }
            };
            if fdpass::send(session.channel.as_raw_fd(), &ask.bytes(), &[]).is_err() {
                continue;
            }
            match hear(&session.channel) {
                Heard::Answer(answer) => {
                    let read = read(&answer);
                    if read.is_some() || answer.payload == [pdf::REFUSED] {
                        *held = Some(session);
                    }
                    return read;
                }
                Heard::Gone => {}
                Heard::Silent => return None,
            }
        }
        None
    }

    #[cfg(test)]
    fn hang_up(&self) {
        if let Some(session) = self.session.borrow().as_ref() {
            // SAFETY: shutdown(2) takes a descriptor this session owns and an integer, 2 for both directions.
            unsafe { shutdown(session.channel.as_raw_fd(), 2) };
        }
    }
}

#[cfg(test)]
unsafe extern "C" {
    fn shutdown(socket: std::ffi::c_int, how: std::ffi::c_int) -> std::ffi::c_int;
}

enum Heard {
    Answer(fdpass::Received),
    Gone,
    Silent,
}

fn hear(channel: &OwnedFd) -> Heard {
    if jail::wait(channel, pdf::ANSWER_WAIT).is_none() {
        return Heard::Silent;
    }
    match fdpass::recv(channel.as_raw_fd()) {
        Ok(Some(answer)) => Heard::Answer(answer),
        _ => Heard::Gone,
    }
}

// A new child for `file`, with the page count its open answered.
fn start(file: &File) -> Result<(Session, u32), Failure> {
    let pair = || fdpass::pair().map_err(|_| Failure::Unreadable);
    let ((channel, far), (control, far_control)) = (pair()?, pair()?);
    jail::open_pdf(file, &far, &far_control).map_err(|_| Failure::NoSandbox)?;
    // The worker and its child hold the only far ends now, so either one going reads as an end of file here.
    drop((far, far_control));
    let Heard::Answer(answer) = hear(&channel) else {
        return Err(Failure::Unreadable);
    };
    match answer.payload.as_slice() {
        [pdf::OPENED, count @ ..] => {
            let count = count.try_into().map(u32::from_le_bytes);
            let count = count.ok().filter(|count| *count <= pdf::MAX_PAGES);
            let session = Session {
                channel,
                _control: control,
            };
            count
                .map(|count| (session, count))
                .ok_or(Failure::Unreadable)
        }
        [pdf::NO_LIBRARY] => Err(Failure::Library(MISSING.into())),
        _ => Err(Failure::Unreadable),
    }
}

// The worker's own log names the exact library; this is what the page count's error carries.
const MISSING: &str = "libpoppler-glib is not loadable";

// The pixels, only from a sealed memfd that holds exactly the one frame this page renders at.
fn read_page(memfd: &OwnedFd, size: (u32, u32)) -> Option<Raster> {
    // A size this far out came from a child that lied about its page.
    if size.0 > MAX_EDGE || size.1 > MAX_EDGE {
        return None;
    }
    let mut frames = wire::read_frames(&jail::sealed(memfd)?, size)?.into_iter();
    let (Some(frame), None) = (frames.next(), frames.next()) else {
        return None;
    };
    let dimensions = frame.size();
    ((dimensions.width.0 as u32, dimensions.height.0 as u32) == size).then(|| Raster {
        width: size.0,
        height: size.1,
        bgra: frame.image.into_bytes(),
    })
}

#[cfg(test)]
#[path = "pdf_jail_tests.rs"]
mod tests;
