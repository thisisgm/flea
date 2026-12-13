use super::*;
use crate::g2::doc_preview::poppler::Document;
use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};

// A render is skipped once its document has a wanted list that no longer names it.
fn unwanted(wanted: &Wanted, doc: DocId, page: usize, width: u32) -> bool {
    wanted
        .lock()
        .is_ok_and(|w| w.0 == CLOSING || (w.0 == doc && !w.1.contains(&(page, width))))
}

// A dropping renderer opens nothing more.
fn closing(wanted: &Wanted) -> bool {
    wanted.lock().is_ok_and(|w| w.0 == CLOSING)
}

pub(super) fn work(
    inbox: mpsc::Receiver<Job>,
    outbox: async_channel::Sender<Reply>,
    wanted: &Wanted,
) {
    let mut docs: HashMap<DocId, Document> = HashMap::new();
    let mut pending: Vec<Pending> = Vec::new();
    loop {
        if closing(wanted) {
            return;
        }
        let first = if pending.is_empty() {
            match inbox.recv() {
                Ok(job) => job,
                Err(_) => return,
            }
        } else {
            match inbox.try_recv() {
                Ok(job) => job,
                Err(mpsc::TryRecvError::Disconnected) => return,
                Err(mpsc::TryRecvError::Empty) => {
                    if let Some(reply) = read_sizes(&docs, &mut pending) {
                        if outbox.send_blocking(reply).is_err() {
                            return;
                        }
                    }
                    continue;
                }
            }
        };
        // Everything queued behind the first job is read at once, so a closed document's work is skipped, never done.
        let batch: Vec<Job> = std::iter::once(first).chain(inbox.try_iter()).collect();
        let closed: HashSet<DocId> = batch
            .iter()
            .filter_map(|job| match job {
                Job::Close { doc } => Some(*doc),
                _ => None,
            })
            .collect();
        let mut done: HashSet<(DocId, usize, u32)> = HashSet::new();
        for job in batch {
            let reply = match job {
                Job::Text { doc, page } if !closed.contains(&doc) && !closing(wanted) => {
                    docs.get(&doc).map(|document| Reply::Text {
                        doc,
                        page,
                        text: document.page_text(page),
                    })
                }
                Job::Text { .. } => None,
                Job::Close { doc } => {
                    docs.remove(&doc);
                    pending.retain(|p| p.doc != doc);
                    None
                }
                Job::Open { doc, .. } if closed.contains(&doc) || closing(wanted) => None,
                Job::Open {
                    doc,
                    path,
                    continuous,
                } => Some(match Document::open(&path) {
                    Ok(document) => {
                        let count = document.page_count();
                        let opened = if continuous {
                            0
                        } else {
                            count.min(FIRST_SIZES)
                        };
                        let mut sizes = vec![(0., 0.); count];
                        for (page, size) in sizes.iter_mut().enumerate().take(opened) {
                            *size = document.page_size(page).unwrap_or((0., 0.));
                        }
                        if opened > 0 {
                            let first = sizes[0];
                            sizes.iter_mut().skip(opened).for_each(|size| *size = first);
                        }
                        let reply = if continuous {
                            Vec::new()
                        } else {
                            sizes.clone()
                        };
                        if opened < count {
                            pending.push(Pending {
                                doc,
                                sizes,
                                from: opened,
                                opened,
                            });
                        }
                        docs.insert(doc, document);
                        Reply::Opened {
                            doc,
                            sizes: reply,
                            read: opened,
                        }
                    }
                    Err(failure) => Reply::OpenFailed { doc, failure },
                }),
                Job::Render { doc, .. } if closed.contains(&doc) => None,
                Job::Render { doc, page, width } if unwanted(wanted, doc, page, width) => None,
                Job::Render { doc, page, width } => {
                    if !done.insert((doc, page, width)) {
                        continue;
                    }
                    docs.get(&doc)
                        .map(|document| render(document, doc, page, width))
                }
            };
            if let Some(reply) = reply {
                if outbox.send_blocking(reply).is_err() {
                    return;
                }
            }
        }
    }
}

// One idle step of the first pending size list, answering the whole list once its last size is read.
fn read_sizes(docs: &HashMap<DocId, Document>, pending: &mut Vec<Pending>) -> Option<Reply> {
    let Some(document) = docs.get(&pending[0].doc) else {
        pending.remove(0);
        return None;
    };
    let step = &mut pending[0];
    let end = (step.from + SIZE_STEP).min(step.sizes.len());
    for page in step.from..end {
        step.sizes[page] = document.page_size(page).unwrap_or((0., 0.));
    }
    step.from = end;
    if end < step.sizes.len() {
        return None;
    }
    let done = pending.remove(0);
    Some(Reply::Sizes {
        doc: done.doc,
        read: done.sizes.len() - done.opened,
        sizes: done.sizes,
    })
}

fn render(document: &Document, doc: DocId, page: usize, width: u32) -> Reply {
    let started = Instant::now();
    let image = document.render(page, width).and_then(|raster| {
        let buffer = image::RgbaImage::from_raw(raster.width, raster.height, raster.bgra)?;
        Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
    });
    match image {
        Some(image) => Reply::Rendered {
            doc,
            page,
            width,
            image,
            took: started.elapsed(),
        },
        None => Reply::RenderFailed { doc, page, width },
    }
}
