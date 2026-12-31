//! A pane's production pictures and the Grid's marks: Thumbs.js's viewport asks from the Grid, the List or the active Columns track, the thumbed answers decoded off the UI thread, and LangMarks.js's slugs.
#[path = "pictures/carried.rs"]
mod carried;
#[path = "pictures/decode.rs"]
pub(crate) mod decode;
#[path = "pictures/decor.rs"]
mod decor;
#[path = "pictures/demand.rs"]
pub(crate) mod demand;
#[cfg(test)]
#[path = "pictures/faded_tests.rs"]
pub(super) mod faded_tests;
#[path = "pictures/first_frame.rs"]
mod first_frame;
#[cfg(test)]
#[path = "pictures/opacity_probe.rs"]
pub(crate) mod opacity_probe;
#[path = "pictures/policy.rs"]
pub(crate) mod policy;
#[cfg(test)]
#[path = "pictures/policy_readers_tests.rs"]
mod policy_readers_tests;
#[path = "pictures/presentation.rs"]
pub(super) mod presentation;
#[path = "pictures/quality.rs"]
mod quality;
#[cfg(test)]
#[path = "pictures/quality_tests.rs"]
mod quality_tests;
#[path = "pictures/readers.rs"]
mod readers;
#[path = "pictures/retain.rs"]
mod retain;
#[cfg(test)]
#[path = "pictures/retain_tests.rs"]
mod retain_tests;
#[path = "pictures/retarget.rs"]
mod retarget;
#[cfg(test)]
#[path = "pictures/settle_tests.rs"]
mod settle_tests;
#[cfg(test)]
#[path = "pictures/slot_decode_formats_tests.rs"]
mod slot_decode_formats_tests;
#[cfg(test)]
#[path = "pictures/slot_decode_tests.rs"]
mod slot_decode_tests;
#[cfg(test)]
#[path = "pictures/slot_refresh_tests.rs"]
mod slot_refresh_tests;
#[cfg(test)]
#[path = "pictures/slot_tests.rs"]
mod slot_tests;
#[path = "pictures/surface.rs"]
pub(crate) mod surface;
#[path = "pictures/wire.rs"]
mod wire;

pub use decor::{paint_in_slot, Counters};
pub use policy::{Mode, Policy};
pub(crate) use quality::{device_edge, picture_bounds};

use super::{Decor, Identity, Thumbnail};
use crate::{list::pane::Held, row::marks::Language};
use flea::protocol::RowFacts;
use foldhash::{HashMap, HashSet};
use gpui::{RenderImage, Task};
use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::{Rc, Weak},
    sync::Arc,
};

const SETTLE_MS: u64 = 120;
const FIRST_SETTLE_MS: u64 = 70;
const CAP: usize = 1024;
const LIST_CAP: usize = 128;
const GRID_CUSHION: usize = 192;

fn is_image(row: &RowFacts) -> bool {
    row.icon == "image-x-generic"
}

// One row's thumbnail as this listing has dealt with it; image records whether Images mode may draw it.
enum Slot {
    Asked {
        identity: Identity,
        image: bool,
        cache: bool,
    },
    Decoding {
        identity: Identity,
        image: bool,
        file: String,
        request: presentation::Request,
    },
    Ready {
        file: String,
        picture: Arc<Thumbnail>,
        image: bool,
        capped: Option<u32>,
        redecoding: Option<presentation::Request>,
    },
    Failed {
        identity: Identity,
        file: String,
    },
    // Answered with nothing, or with a file that would not decode: the mark stays.
    Refused {
        observed: Identity,
    },
    // A cache-only ask the shared cache could not answer.
    Missed {
        observed: Identity,
    },
}

impl Slot {
    fn pixels(&self) -> u64 {
        match self {
            Self::Decoding { request, .. } => request.pixels(),
            Self::Ready {
                picture,
                redecoding,
                ..
            } => {
                let (w, h) = picture.decoded();
                u64::from(w) * u64::from(h)
                    + redecoding.as_ref().map_or(0, presentation::Request::pixels)
            }
            _ => 0,
        }
    }

    fn identity(&self) -> Option<&Identity> {
        match self {
            Self::Asked { identity, .. }
            | Self::Decoding { identity, .. }
            | Self::Failed { identity, .. } => Some(identity),
            Self::Ready { picture, .. } => Some(&picture.identity),
            Self::Refused { .. } | Self::Missed { .. } => None,
        }
    }
}

// The asks one settle covers: a change to any of these starts the settle again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Key {
    listing: usize,
    span: (usize, usize),
    // A filter's drawn view positions and the identity of its shown rows, Filter.cut; None asks the whole span.
    only: Option<(usize, usize, usize)>,
    mode: Mode,
    // None until fsinfo names the folder's class.
    cache: Option<bool>,
}

struct Faded {
    level: u32,
    side: u32,
    _source: Arc<RenderImage>,
    copy: Option<Arc<Thumbnail>>,
    _work: Option<Task<()>>,
}

#[derive(Default)]
struct Map {
    listing: usize,
    path: String,
    slots: HashMap<usize, Slot>,
    order: VecDeque<usize>,
    carried: VecDeque<Slot>,
    // The visible pictures of the folders last left, oldest first, inside the same cap and pixel budget.
    left: VecDeque<carried::Left>,
    key: Option<Key>,
    drawn: Option<surface::Want>,
    settle: Option<Task<()>>,
    settled: bool,
    first_frame_presented: bool,
    class: Option<(String, String)>,
    pending_class: Option<(String, String)>,
    asked_fs: usize,
    // The held window last checked, so a window replaced in place is compared once.
    seen: Weak<Held>,
    policy: Option<Policy>,
    names: HashMap<Box<str>, Option<Language>>,
    retired: Vec<Arc<RenderImage>>,
    counters: Counters,
    motion: quality::Motion,
    refinements: HashMap<usize, crate::preview_quality::Refinement>,
    traces: HashMap<usize, crate::preview_trace::Trace>,
    bases: HashMap<usize, crate::preview_quality::Basis>,
    // A cut row's faded copy of each picture at one level, keyed by the source image it holds, so the key is never reused while kept.
    faded: HashMap<usize, Faded>,
    // Physical pixel ceiling for the active surface: its tile or mark slot times the window scale; None keeps full thumbnails.
    target: Option<u32>,
    // List, Dual and Columns draw row marks; otherwise the surface is a Grid of tiles.
    list: bool,
    // Rows whose capped upgrade failed once: drained into one backend refresh ask without looping.
    refresh: HashSet<usize>,
}

impl Map {
    fn set_class(&mut self, path: &str, class: &str) {
        if self
            .pending_class
            .as_ref()
            .is_some_and(|(pending, _)| pending == path)
        {
            self.pending_class = None;
        }
        self.class = Some((path.into(), class.into()));
    }

    fn class_for(&self, path: &str) -> Option<&str> {
        self.class
            .as_ref()
            .filter(|(answered, _)| answered == path)
            .or_else(|| {
                self.pending_class
                    .as_ref()
                    .filter(|(answered, _)| answered == path)
            })
            .map(|(_, class)| class.as_str())
    }

    fn forget(&mut self, row: usize) {
        self.forget_slot(row);
        self.order.retain(|kept| *kept != row);
    }

    fn forget_slot(&mut self, row: usize) {
        self.refresh.remove(&row);
        self.traces.remove(&row);
        self.bases.remove(&row);
        if let Some(mut refinement) = self.refinements.remove(&row) {
            refinement.cancel();
        }
        if let Some(Slot::Ready { picture, .. }) = self.slots.remove(&row) {
            self.retire(&picture);
        }
    }

    // A picture leaves the listing: its texture and its faded copy go to the atlas drop.
    fn retire(&mut self, picture: &Thumbnail) {
        self.retired.push(Arc::clone(&picture.image));
        self.counters.retired += 1;
        if let Some(copy) = self
            .faded
            .remove(&image_key(&picture.image))
            .and_then(|faded| faded.copy)
        {
            self.retired.push(Arc::clone(&copy.image));
        }
    }

    // Faded copies whose source no Ready slot holds, made by a paint the source had already left.
    fn sweep_faded(&mut self) {
        let held: HashSet<usize> = self
            .slots
            .values()
            .filter_map(|slot| match slot {
                Slot::Ready { picture, .. } => Some(image_key(&picture.image)),
                _ => None,
            })
            .collect();
        let gone: Vec<usize> = self
            .faded
            .keys()
            .copied()
            .filter(|key| !held.contains(key))
            .collect();
        for key in gone {
            if let Some(copy) = self.faded.remove(&key).and_then(|faded| faded.copy) {
                self.retired.push(Arc::clone(&copy.image));
            }
        }
    }

    // Thumbs.remember: retain drawn rows and backend jobs until the demand owner cancels them.
    fn remember(&mut self, row: usize, slot: Slot) {
        match self.slots.insert(row, slot) {
            None => self.order.push_back(row),
            Some(Slot::Ready { picture, .. }) => {
                // The basis and refinement belonged to the replaced picture.
                self.bases.remove(&row);
                if let Some(mut refinement) = self.refinements.remove(&row) {
                    refinement.cancel();
                }
                self.retire(&picture);
            }
            Some(_) => {}
        }
        self.trim();
    }

    pub(super) fn retained_pixels(&self) -> u64 {
        self.slots
            .values()
            .chain(self.carried.iter())
            .chain(self.left.iter().flat_map(carried::Left::slots))
            .map(Slot::pixels)
            .sum()
    }

    // A smaller slot or tile immediately retires offscreen and carried textures above its ceiling.
    pub(super) fn retire_oversized(&mut self, edge: u32) {
        self.retire_oversized_left(edge);
        let kept = std::mem::take(&mut self.carried);
        for slot in kept {
            if let Slot::Ready { ref picture, .. } = slot
                && decode::oversized(picture.decoded(), Some(edge))
            {
                self.retire(picture);
                continue;
            }
            self.carried.push_back(slot);
        }
        let oversized: Vec<usize> = self
            .order
            .iter()
            .copied()
            .filter(|row| {
                !self.drawn.as_ref().is_some_and(|want| want.contains(*row))
                    && matches!(
                        self.slots.get(row),
                        Some(Slot::Ready { picture, .. })
                            if decode::oversized(picture.decoded(), Some(edge))
                    )
            })
            .collect();
        for row in oversized {
            self.forget(row);
        }
    }

    // A recorded row whose held facts are no longer the ones it was asked for.
    fn stale(&self, held: &Held, row: usize) -> bool {
        let identity = self.slots.get(&row).and_then(Slot::identity);
        identity.is_some_and(|identity| held.row(row).is_some_and(|facts| !identity.is(facts)))
    }

    // The rows still waiting on the backend, the only ones a thumbcancel names.
    fn pending(&self) -> impl Iterator<Item = usize> + '_ {
        self.order
            .iter()
            .copied()
            .filter(|row| matches!(self.slots.get(row), Some(Slot::Asked { .. })))
    }

    // Forgets every record and every faded copy, and returns the rows the backend still holds jobs for.
    fn release(&mut self) -> Vec<usize> {
        self.forget_left();
        let pending = self.clear();
        self.sweep_faded();
        pending
    }

    fn clear(&mut self) -> Vec<usize> {
        while self.evict_carried() {}
        self.motion = Default::default();
        self.traces.clear();
        self.bases.clear();
        for (_, mut refinement) in self.refinements.drain() {
            refinement.cancel();
        }
        let pending = self.pending().collect();
        for row in std::mem::take(&mut self.order) {
            self.forget_slot(row);
        }
        self.slots.clear();
        self.refresh.clear();
        self.key = None;
        self.drawn = None;
        self.settle = None;
        self.settled = false;
        pending
    }
}

fn image_key(image: &Arc<RenderImage>) -> usize {
    Arc::as_ptr(image) as usize
}

/// The production Decor: the thumbnails one pane lends its Grid tiles, List rows and active Columns track, and the Grid's language marks.
#[derive(Default)]
pub struct Pictures {
    map: Rc<RefCell<Map>>,
    presentation: RefCell<presentation::Presentation>,
    // The clipboard marks the pane's tiles wear, which Pictures draws through; it never paints marks of its own.
    clip: RefCell<Option<Rc<dyn Decor>>>,
}
