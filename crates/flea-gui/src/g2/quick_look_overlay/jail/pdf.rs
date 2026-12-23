//! A PDF in the preview worker: one confined child holds one open document and answers the window's page questions until the window lets go.
use super::fdpass;
use super::forkjail::{self, Limits};
use super::wire;
use super::worker::{sealed_memfd, send_pixels};
use crate::g2::doc_preview::poppler::{Document, ExtractedText, Failure, PageText, Rectangle};
use image::Delay;
use std::fs::File;
use std::io::Write;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::time::Duration;

/// The request that opens a session; its length alone tells it from a picture's.
pub const SESSION: &[u8] = b"D";
/// A document's limits: the CPU covers many pages, and a child that spends it all is opened again by the next question.
pub const LIMITS: Limits = Limits {
    cpu_seconds: 120,
    address_space: 4 * 1024 * 1024 * 1024,
    file_size: wire::MAX_ANSWER_BYTES,
};
/// How long one child may hold a document; the window bounds each answer itself, see `ANSWER_WAIT`.
pub const LIFE: Duration = Duration::from_secs(24 * 60 * 60);
/// How long the window waits for one page, its size, its text or the open, before it kills the child.
pub const ANSWER_WAIT: Duration = Duration::from_secs(30);
/// The most pages a document may claim, since the window holds a size for each.
pub const MAX_PAGES: u32 = 1_000_000;

/// The open's answers: the page count as a little-endian u32 after the byte, or why there is no document.
pub const OPENED: u8 = b'O';
pub const UNREADABLE: u8 = b'U';
pub const NO_LIBRARY: u8 = b'L';
/// A page's answers: pixels, or text with its boxes, each in a sealed memfd.
pub const PAGE: u8 = b'P';
pub const TEXT: u8 = b'T';
pub const TEXT_EMPTY: u8 = b'E';
pub const TEXT_OVER_LIMIT: u8 = b'V';
pub const REFUSED: u8 = b'F';
// A page size answers as two little-endian f64s, the one answer this long.
const SIZE_BYTES: usize = 16;

/// One question about an open document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Size { page: u32 },
    Render { page: u32, width: u32 },
    Text { page: u32 },
}

const ASK_BYTES: usize = 9;

// Sample: Ask::Render { page: 2, width: 800 } is [b'R', 2, 0, 0, 0, 32, 3, 0, 0].
impl Ask {
    pub fn bytes(self) -> [u8; ASK_BYTES] {
        let (kind, page, width) = match self {
            Ask::Size { page } => (b'S', page, 0),
            Ask::Render { page, width } => (b'R', page, width),
            Ask::Text { page } => (b'T', page, 0),
        };
        let mut out = [kind; ASK_BYTES];
        out[1..5].copy_from_slice(&page.to_le_bytes());
        out[5..].copy_from_slice(&width.to_le_bytes());
        out
    }

    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let [kind, a, b, c, d, rest @ ..]: [u8; ASK_BYTES] = bytes.try_into().ok()?;
        let page = u32::from_le_bytes([a, b, c, d]);
        match (kind, u32::from_le_bytes(rest)) {
            (b'S', 0) => Some(Ask::Size { page }),
            (b'R', width) if width > 0 => Some(Ask::Render { page, width }),
            (b'T', 0) => Some(Ask::Text { page }),
            _ => None,
        }
    }
}

/// A page's size from its answer, only when it is one a page can have.
pub fn parse_size(bytes: &[u8]) -> Option<(f64, f64)> {
    let bytes: &[u8; SIZE_BYTES] = bytes.try_into().ok()?;
    let side = |at: usize| Some(f64::from_le_bytes(bytes[at..at + 8].try_into().ok()?));
    let (w, h) = (side(0)?, side(8)?);
    (w.is_finite() && h.is_finite() && w >= 0. && h >= 0.).then_some((w, h))
}

// A text answer is the page's points as two f64s, the text and box counts as u32s, the text, then four f64s a box.
const TEXT_HEAD: usize = 24;
const BOX_BYTES: usize = 32;

fn text_bytes(page: &PageText) -> Vec<u8> {
    let mut out = Vec::with_capacity(TEXT_HEAD + page.text.len() + page.boxes.len() * BOX_BYTES);
    out.extend_from_slice(&page.points.0.to_le_bytes());
    out.extend_from_slice(&page.points.1.to_le_bytes());
    out.extend_from_slice(&(page.text.len() as u32).to_le_bytes());
    out.extend_from_slice(&(page.boxes.len() as u32).to_le_bytes());
    out.extend_from_slice(page.text.as_bytes());
    for value in page.boxes.iter().flat_map(|b| [b.x1, b.y1, b.x2, b.y2]) {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

/// A page's text from its sealed answer, refusing any length or box count Poppler's own reader would not have passed on.
pub fn read_text(memfd: &File) -> Option<PageText> {
    use crate::g2::doc_preview::poppler::{MAX_RECTS, MAX_TEXT};
    let total = memfd.metadata().ok()?.len();
    if total > (TEXT_HEAD + MAX_TEXT + MAX_RECTS * BOX_BYTES) as u64 {
        return None;
    }
    let mut bytes = vec![0; total as usize];
    memfd.read_exact_at(&mut bytes, 0).ok()?;
    let (head, body) = bytes.split_at_checked(TEXT_HEAD)?;
    let points = parse_size(&head[..SIZE_BYTES]).filter(|(w, h)| *w > 0. && *h > 0.)?;
    let count = |at: usize| Some(u32::from_le_bytes(head[at..at + 4].try_into().ok()?) as usize);
    let (text, boxes) = body.split_at_checked(count(16)?)?;
    let text = String::from_utf8(text.to_vec()).ok()?;
    let (rows, []) = boxes.as_chunks::<BOX_BYTES>() else {
        return None;
    };
    if text.is_empty() || text.len() > MAX_TEXT || rows.len() != count(20)? {
        return None;
    }
    if !rows.is_empty() && rows.len() != text.chars().count() {
        return None;
    }
    let boxes = rows
        .iter()
        .map(|row| {
            let mut side = row
                .as_chunks::<8>()
                .0
                .iter()
                .map(|v| f64::from_le_bytes(*v));
            let mut next = || side.next().filter(|value| value.is_finite());
            Some(Rectangle {
                x1: next()?,
                y1: next()?,
                x2: next()?,
                y2: next()?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(PageText {
        text,
        points,
        boxes,
    })
}

/// Loads Poppler, cairo and the font tables ahead of the first fork by drawing one line of text in a font every box substitutes.
pub(super) fn warm() {
    let drawn = sealed_memfd(|memfd| memfd.write_all(WARM_PDF).ok())
        .and_then(|memfd| Document::open_file(memfd).ok())
        .and_then(|document| document.render(0, 16));
    if drawn.is_none() {
        eprintln!("flea-gui: the preview worker could not warm its PDF reader");
    }
}

// A cross reference table is left out, which Poppler rebuilds, so no offset here can go stale.
const WARM_PDF: &[u8] = b"%PDF-1.4
1 0 obj
<< /Type /Catalog /Pages 2 0 R >>
endobj
2 0 obj
<< /Type /Pages /Kids [3 0 R] /Count 1 >>
endobj
3 0 obj
<< /Type /Page /Parent 2 0 R /MediaBox [0 0 16 16] /Contents 4 0 R /Resources << /Font << /F 5 0 R >> >> >>
endobj
4 0 obj
<< /Length 28 >>
stream
BT /F 8 Tf 2 4 Td (Aa) Tj ET
endstream
endobj
5 0 obj
<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>
endobj
trailer
<< /Size 6 /Root 1 0 R >>
%%EOF
";

/// The confined child's whole life: open `input`, say so on `channel`, then answer each question until the window closes its end.
pub(super) fn serve(input: File, channel: OwnedFd) -> i32 {
    let say = |bytes: &[u8]| fdpass::send(channel.as_raw_fd(), bytes, &[]).ok();
    let document = match Document::open_file(input) {
        Ok(document) => document,
        Err(failure) => {
            let why = match failure {
                Failure::Library(_) => NO_LIBRARY,
                Failure::Unreadable | Failure::NoSandbox => UNREADABLE,
            };
            let _ = say(&[why]);
            return forkjail::CHILD_REFUSED;
        }
    };
    let count = u32::try_from(document.page_count()).unwrap_or(u32::MAX);
    let [a, b, c, d] = count.to_le_bytes();
    if say(&[OPENED, a, b, c, d]).is_none() {
        return forkjail::CHILD_OK;
    }
    loop {
        let message = match fdpass::recv(channel.as_raw_fd()) {
            Ok(Some(message)) => message,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            _ => return forkjail::CHILD_OK,
        };
        let Some(ask) = Ask::parse(&message.payload) else {
            return forkjail::CHILD_REFUSED;
        };
        if answer(&document, ask, &channel).is_none() {
            return forkjail::CHILD_MACHINE;
        }
    }
}

// None when the answer could not be sent, which ends the child; a page that cannot be drawn is an answer.
fn answer(document: &Document, ask: Ask, channel: &OwnedFd) -> Option<()> {
    let output = channel.as_raw_fd();
    let say = |byte: u8| fdpass::send(output, &[byte], &[]).ok();
    match ask {
        Ask::Size { page } => {
            let Some((w, h)) = document.page_size(page as usize) else {
                return say(REFUSED);
            };
            let mut bytes = [0; SIZE_BYTES];
            bytes[..8].copy_from_slice(&w.to_le_bytes());
            bytes[8..].copy_from_slice(&h.to_le_bytes());
            fdpass::send(output, &bytes, &[]).ok()
        }
        Ask::Render { page, width } => {
            let sent = document.render_with(page as usize, width, |w, h, bytes| {
                let view = wire::View {
                    size: (w, h),
                    delay: Delay::from_numer_denom_ms(0, 1),
                    bytes,
                };
                send_pixels(output, &[view], PAGE)
            });
            // The outer None is a page that did not draw, the inner a memfd this machine could not make.
            sent.unwrap_or_else(|| say(REFUSED))
        }
        Ask::Text { page } => match document.page_text(page as usize) {
            ExtractedText::Text(text) => {
                let memfd = sealed_memfd(|memfd| memfd.write_all(&text_bytes(&text)).ok())?;
                fdpass::send(output, &[TEXT], &[memfd.as_raw_fd()]).ok()
            }
            ExtractedText::Empty => say(TEXT_EMPTY),
            ExtractedText::OverLimit => say(TEXT_OVER_LIMIT),
            ExtractedText::Failed => say(REFUSED),
        },
    }
}

#[cfg(test)]
#[path = "pdf_tests.rs"]
mod tests;
