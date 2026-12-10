//! File reads and palette-aware parses on the Markdown worker.
use super::{line_starts, Parsed, Reply, DEEP_CHECK_BYTES, MAX_BYTES};
use flea::ui_logic_doc_preview::markdown as md;
use std::{
    io::Read as _,
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
    thread,
};

/// What a read came to: refused as too large, failed, or the text and where each of its lines starts.
#[derive(Clone, Debug)]
pub enum Read {
    Large,
    Failed,
    Text(Arc<str>, Arc<Vec<usize>>),
}

/// What a parse is given beside the file: its folder, the chip and link colours and the placeholder sentence.
#[derive(Clone, Debug)]
pub struct Parse {
    pub dir: String,
    pub chrome: String,
    pub ink: String,
    pub words: md::Words,
    /// Hand the first blocks over ahead of the rest, for a document with nothing drawn yet.
    pub head: bool,
    pub max_bytes: u64,
    pub previous: Option<Arc<str>>,
    /// Already read by this view, when only the palette inputs changed.
    pub cached: Option<Arc<str>>,
}

pub(in crate::g2::doc_preview::markdown) fn read(path: &Path, limit: u64) -> Read {
    let Some(file) = flea::backend::regfile::open_regular(path) else {
        return Read::Failed;
    };
    if file.metadata().is_ok_and(|meta| meta.len() > limit) {
        return Read::Large;
    }
    let mut bytes = Vec::new();
    if file.take(limit + 1).read_to_end(&mut bytes).is_err() {
        return Read::Failed;
    }
    if bytes.len() as u64 > limit {
        return Read::Large;
    }
    let text: Arc<str> = flea::textdecode::decode(&bytes).into();
    let starts = Arc::new(line_starts(&text));
    Read::Text(text, starts)
}

pub(super) fn run(
    inbox: mpsc::Receiver<(u64, PathBuf, Parse, bool)>,
    outbox: async_channel::Sender<Reply>,
) {
    while let Ok(first) = inbox.recv() {
        // Only the newest load matters: one queued behind it is for a file no longer shown.
        let (seq, path, parse, remote) = inbox.try_iter().last().unwrap_or(first);
        let text = if let Some(text) = parse.cached.as_ref() {
            Arc::clone(text)
        } else {
            let limit = if remote {
                flea::ui_logic_doc_preview::code_view::REMOTE_GATE
            } else {
                MAX_BYTES
            };
            let read = read(&path, limit.min(parse.max_bytes));
            if matches!(&read, Read::Text(text, _) if parse.previous.as_ref().is_some_and(|previous| previous.as_ref() == text.as_ref()))
            {
                if outbox.send_blocking(Reply::Verified { seq }).is_err() {
                    return;
                }
                continue;
            }
            let text = match &read {
                Read::Text(text, _) => Some(Arc::clone(text)),
                _ => None,
            };
            if outbox.send_blocking(Reply::Read { seq, read }).is_err() {
                return;
            }
            let Some(text) = text else { continue };
            text
        };
        let ctx = md::Ctx {
            dir: &parse.dir,
            chrome: &parse.chrome,
            ink: &parse.ink,
            words: &parse.words,
        };
        let deep = text.len() > DEEP_CHECK_BYTES && md::deep_head(&text).0;
        let blocks = if deep {
            md::deep_blocks()
        } else {
            let head = if parse.head { md::HEAD_BLOCKS } else { 0 };
            md::blocks_headed(&text, &ctx, head, &mut |blocks| {
                let _ = outbox.send_blocking(Reply::Head {
                    seq,
                    parsed: Parsed::of(blocks.to_vec()),
                });
            })
        };
        let reply = Reply::Parsed {
            seq,
            parsed: Parsed::of(blocks),
            bytes: if deep { 0 } else { text.len() },
            off_ui: thread::current().name() == Some("flea-md-parse"),
        };
        if outbox.send_blocking(reply).is_err() {
            return;
        }
    }
}
