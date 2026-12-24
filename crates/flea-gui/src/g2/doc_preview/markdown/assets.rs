//! What a document's layout reads from its host: picture sizes, figure states, formula boxes and fence colours; and the thread that decodes pictures.
use super::{
    contained,
    drawn::{draw, Drawn, STILL_PIXELS},
};
use crate::g2::quick_look_overlay::jail::{
    self,
    art::{Ask, MAX_FILE_BYTES},
};
use flea::ui_logic_doc_preview::markdown::{
    markdown_flow::FormulaBox,
    markdown_layout::{Assets, FigureState},
};
use gpui::{RenderImage, SvgRenderer};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
    thread,
};

/// A fence's answered lines, each line its runs of colour role and text.
pub type CodeLines = Arc<Vec<Vec<(i64, String)>>>;

/// The assets as one layout job reads them; the view swaps in a fresh one when any lands.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub pictures: HashMap<String, (f32, f32)>,
    /// A figure not here is still asked.
    pub figures: HashMap<usize, FigureState>,
    pub formulas: HashMap<usize, FormulaBox>,
    /// A fence's answered lines by its ordinal, each line's runs; a line not yet answered draws plain.
    pub code: HashMap<usize, CodeLines>,
}

impl Assets for Snapshot {
    fn picture(&self, url: &str) -> Option<(f32, f32)> {
        self.pictures.get(url).copied()
    }

    fn figure(&self, ordinal: usize) -> FigureState {
        self.figures
            .get(&ordinal)
            .copied()
            .unwrap_or(FigureState::Waiting)
    }

    fn formula(&self, ordinal: usize) -> Option<FormulaBox> {
        self.formulas.get(&ordinal).copied()
    }

    fn code(&self, fence: usize, line: usize) -> Option<Vec<(i64, String)>> {
        self.code.get(&fence)?.get(line.checked_sub(1)?).cloned()
    }
}

/// What the decoder draws: a picture file by its address, or a figure's or formula's SVG by its ordinal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Art {
    Figure(usize),
    Formula(usize),
}

enum Job {
    Picture {
        seq: u64,
        url: String,
        path: PathBuf,
        folder: PathBuf,
        scale: f32,
        limit: u64,
    },
    Svg {
        seq: u64,
        art: Art,
        svg: Arc<str>,
        scale: f32,
    },
}

pub enum Decoded {
    /// The image and its natural size in logical pixels, None when the file is not a picture this decodes.
    Picture {
        seq: u64,
        url: String,
        image: Option<Drawn>,
    },
    Svg {
        seq: u64,
        art: Art,
        image: Option<Drawn>,
    },
}

// A document's pictures together hold this much before the rest are drawn small, and this much before the rest are not drawn.
const FULL_SIZE_BYTES: u64 = 1024 * 1_048_576;
const DOCUMENT_BYTES: u64 = 2 * FULL_SIZE_BYTES;
const SMALL_PIXELS: u32 = 1024 * 1024;

// What the open document's pictures hold, by the document they were drawn for.
#[derive(Default)]
struct Budget {
    seq: u64,
    held: u64,
}

impl Budget {
    // The pixels the next still of `seq` may have, None once the document has no room.
    fn pixels(&mut self, seq: u64) -> Option<u32> {
        if self.seq != seq {
            *self = Budget { seq, held: 0 };
        }
        match self.held {
            held if held < FULL_SIZE_BYTES => Some(STILL_PIXELS),
            held if held < DOCUMENT_BYTES => Some(SMALL_PIXELS),
            _ => None,
        }
    }

    fn hold(&mut self, image: &RenderImage) {
        self.held += (0..image.frame_count())
            .filter_map(|index| Some(image.as_bytes(index)?.len() as u64))
            .sum::<u64>();
    }
}

// A picture under the document's folder, drawn by the preview worker.
fn picture(path: &Path, folder: &Path, limit: u64, scale: f32, pixels: u32) -> Option<Drawn> {
    // A picture drawn before anybody opened the document stays off links, which may lead to a drive that sleeps.
    if limit < MAX_FILE_BYTES && path.is_symlink() {
        return None;
    }
    let file = contained::open(path, folder, limit)?;
    let name = path.extension().unwrap_or_default();
    let ask = Ask {
        scale,
        pixels,
        vector: name.eq_ignore_ascii_case("svg"),
    };
    jail::picture(file.as_file(), ask)
}

/// The decoder thread's handle; its results land on `decoded`.
pub struct Decoder {
    jobs: mpsc::Sender<Job>,
    pub decoded: async_channel::Receiver<Decoded>,
    #[cfg(test)]
    _inert: Option<async_channel::Sender<Decoded>>,
}

impl Decoder {
    pub fn spawn(svg: SvgRenderer) -> Self {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (outbox, decoded) = async_channel::unbounded();
        #[cfg(test)]
        if crate::g2::doc_preview::render::MARKDOWN_INERT.get() {
            return Decoder {
                jobs,
                decoded,
                _inert: Some(outbox),
            };
        }
        let _ = thread::Builder::new()
            .name("flea-md-pictures".into())
            .spawn(move || {
                let mut budget = Budget::default();
                while let Ok(job) = inbox.recv() {
                    let reply = match job {
                        Job::Picture {
                            seq,
                            url,
                            path,
                            folder,
                            scale,
                            limit,
                        } => {
                            let image = budget
                                .pixels(seq)
                                .and_then(|pixels| picture(&path, &folder, limit, scale, pixels));
                            if let Some((image, _)) = &image {
                                budget.hold(image);
                            }
                            Decoded::Picture { seq, url, image }
                        }
                        Job::Svg {
                            seq,
                            art,
                            svg: text,
                            scale,
                        } => Decoded::Svg {
                            seq,
                            art,
                            image: draw(text.as_bytes(), scale, STILL_PIXELS, &svg),
                        },
                    };
                    if outbox.send_blocking(reply).is_err() {
                        return;
                    }
                }
            });
        Decoder {
            jobs,
            decoded,
            #[cfg(test)]
            _inert: None,
        }
    }

    /// Asks for the picture at `path`, which must be under `folder` and no larger than `limit`.
    pub fn picture(
        &self,
        seq: u64,
        url: String,
        (path, folder): (PathBuf, PathBuf),
        scale: f32,
        limit: u64,
    ) {
        let _ = self.jobs.send(Job::Picture {
            seq,
            url,
            path,
            folder,
            scale,
            limit,
        });
    }

    pub fn svg(&self, seq: u64, art: Art, svg: Arc<str>, scale: f32) {
        let _ = self.jobs.send(Job::Svg {
            seq,
            art,
            svg,
            scale,
        });
    }
}

#[cfg(test)]
#[path = "assets_tests.rs"]
mod tests;
