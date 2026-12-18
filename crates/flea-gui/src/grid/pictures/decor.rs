//! The production Decor: the Grid's language marks, the pictures one pane lends, and their faded copies.
use super::{image_key, Faded, Mode, Pictures, Slot};
use crate::grid::element::{Decor, Thumbnail};
use crate::row::marks::{Language, Mark};
use flea::protocol::RowFacts;
use gpui::{Bounds, Corners, ObjectFit, Pixels, RenderImage, SharedString, Window};
use std::{rc::Rc, sync::Arc};

// Names whose language slug is remembered; a folder change forgets them.
const NAMES: usize = 1024;

/// What the pictures did, so tests and the native run can read the policy back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub asked: usize,
    pub cancelled: usize,
    pub answered: usize,
    pub decoded: usize,
    pub refused: usize,
    pub retired: usize,
}

/// Paints a lent picture whole inside a row's mark slot: a picture larger than the slot fits it, a smaller one keeps its own pixels.
pub fn paint_in_slot(picture: &Thumbnail, slot: Bounds<Pixels>, window: &mut Window) {
    let fit = slot_rect(slot, picture.decoded(), window.scale_factor());
    let _ = window.paint_image(
        slot,
        fit,
        Corners::default(),
        Arc::clone(&picture.image),
        0,
        false,
    );
}

/// A raster that fits keeps one texel per device pixel on the device grid, never enlarged (GM 2026-10-31); a larger one fits whole.
pub(crate) fn slot_rect(slot: Bounds<Pixels>, pixels: (u32, u32), scale: f32) -> Bounds<Pixels> {
    let (w, h) = crate::preview_quality::own_size(pixels, scale.into());
    if w > f32::from(slot.size.width) || h > f32::from(slot.size.height) {
        return ObjectFit::Contain.get_bounds(
            slot,
            gpui::size(
                gpui::DevicePixels(pixels.0 as i32),
                gpui::DevicePixels(pixels.1 as i32),
            ),
        );
    }
    let at = |start: Pixels, room: Pixels, own: f32| {
        let device = ((f32::from(start) + (f32::from(room) - own) / 2.) * scale).round();
        gpui::px(device / scale)
    };
    Bounds::new(
        gpui::point(
            at(slot.origin.x, slot.size.width, w),
            at(slot.origin.y, slot.size.height, h),
        ),
        gpui::size(gpui::px(w), gpui::px(h)),
    )
}

// The decoded picture with every texel's straight alpha scaled, Row.qml's dimOpacity, since GPUI keeps element opacity crate-private.
fn fade(image: &RenderImage, level: f32) -> Option<Arc<RenderImage>> {
    let size = image.size(0);
    let mut bytes = image.as_bytes(0)?.to_vec();
    for texel in bytes.as_chunks_mut::<4>().0 {
        texel[3] = (f32::from(texel[3]) * level).round() as u8;
    }
    let buffer = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, bytes)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

// The GPU samples a texture linearly with no mipmaps, so a picture several times its slot steps; a Catmull-Rom reduction draws it smooth, as v0.3.12 does.
fn reduce(image: &RenderImage, width: u32, height: u32) -> Option<Arc<RenderImage>> {
    let size = image.size(0);
    let bytes = image.as_bytes(0)?.to_vec();
    let buffer = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, bytes)?;
    let reduced = image::imageops::resize(
        &buffer,
        width,
        height,
        image::imageops::FilterType::CatmullRom,
    );
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(reduced)])))
}

fn needs_mark(picture: &Thumbnail, side: u32, level: f32) -> bool {
    let (w, h) = picture.decoded();
    w.max(h) > side || level < 1.
}

fn make_mark(picture: &Thumbnail, side: u32, level: f32) -> Option<Arc<Thumbnail>> {
    let (w, h) = picture.decoded();
    let fit = f64::from(side) / f64::from(w.max(h).max(1));
    let image = if fit < 1. {
        let to = |edge: u32| ((f64::from(edge) * fit).round() as u32).max(1);
        reduce(&picture.image, to(w), to(h))?
    } else {
        Arc::clone(&picture.image)
    };
    let image = if level < 1. {
        fade(&image, level)?
    } else {
        image
    };
    Some(Arc::new(Thumbnail {
        identity: picture.identity.clone(),
        kind: picture.kind,
        image,
    }))
}

impl Faded {
    fn matches(&self, side: u32, level: f32) -> bool {
        self.side == side && self.level == level.to_bits()
    }
}

impl super::Map {
    fn keep_mark(
        &mut self,
        picture: &Thumbnail,
        side: u32,
        level: f32,
        copy: Option<Arc<Thumbnail>>,
        work: Option<gpui::Task<()>>,
    ) {
        let keep = copy.clone();
        let mark = Faded {
            level: level.to_bits(),
            side,
            _source: Arc::clone(&picture.image),
            copy,
            _work: work,
        };
        let old = self.faded.insert(image_key(&picture.image), mark);
        if let Some(copy) = old
            .and_then(|mark| mark.copy)
            .filter(|old| keep.as_ref().is_none_or(|keep| !Arc::ptr_eq(old, keep)))
        {
            self.retired.push(Arc::clone(&copy.image));
        }
    }
}

impl Pictures {
    pub(crate) fn record_paint(
        &self,
        row: usize,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        painted: bool,
    ) {
        if let Some((trace, full)) = self.trace(row) {
            trace.stage(window, painted, full);
        }
        if !painted || !crate::bench_thumbs::enabled() {
            return;
        }
        let map = self.map.borrow();
        if let Some(Slot::Ready { picture, .. }) = map.slots.get(&row) {
            crate::bench_thumbs::painted(
                "thumbnail",
                &crate::navigation::history::join(&map.path, &picture.identity.name),
                picture.decoded(),
                bounds,
                window,
            );
        }
    }

    /// Hands the tiles their clipboard marks, which outlive every picture this decor lends.
    pub fn set_clip(&self, marks: Rc<dyn Decor>) {
        *self.clip.borrow_mut() = Some(marks);
    }

    pub fn counters(&self) -> Counters {
        self.map.borrow().counters
    }
    /// Rows holding a decoded picture.
    pub fn lent(&self) -> usize {
        let map = self.map.borrow();
        map.slots
            .values()
            .filter(|slot| matches!(slot, Slot::Ready { .. }))
            .count()
    }
    /// Rows asked and not yet answered.
    pub fn waiting(&self) -> Vec<usize> {
        self.map.borrow().pending().collect()
    }
    /// List prepaint keeps a faded picture available while its exact slot raster is prepared.
    pub fn slotted(&self, picture: Arc<Thumbnail>, side: u32, level: f32) -> Arc<Thumbnail> {
        self.slot_mark(Arc::clone(&picture), side, level, true)
            .unwrap_or_else(|| {
                Arc::new(Thumbnail {
                    identity: picture.identity.clone(),
                    kind: picture.kind,
                    image: Arc::new(RenderImage::new(vec![image::Frame::new(
                        image::RgbaImage::new(1, 1),
                    )])),
                })
            })
    }

    /// Columns can draw its dimmed file icon while the cut thumbnail is being prepared.
    pub(crate) fn slotted_or_icon(
        &self,
        picture: Arc<Thumbnail>,
        side: u32,
        level: f32,
    ) -> Option<Arc<Thumbnail>> {
        self.slot_mark(picture, side, level, false)
    }

    fn slot_mark(
        &self,
        picture: Arc<Thumbnail>,
        side: u32,
        level: f32,
        fade_now: bool,
    ) -> Option<Arc<Thumbnail>> {
        if !needs_mark(&picture, side, level) {
            return Some(picture);
        }
        let mut map = self.map.borrow_mut();
        let key = image_key(&picture.image);
        let old = map.faded.get_mut(&key);
        let existing = old
            .as_ref()
            .filter(|mark| mark.level == level.to_bits())
            .and_then(|mark| mark.copy.clone());
        let fallback = existing.or_else(|| {
            if level >= 1. || !fade_now {
                return None;
            }
            let image = fade(&picture.image, level)?;
            Some(Arc::new(Thumbnail {
                identity: picture.identity.clone(),
                kind: picture.kind,
                image,
            }))
        });
        if let Some(mark) = old.filter(|mark| mark.matches(side, level)) {
            if mark.copy.is_none() {
                mark.copy = fallback.clone();
            }
            return fallback.or_else(|| (level >= 1.).then_some(picture));
        }
        let (w, h) = picture.decoded();
        if w.max(h) <= side
            && fallback
                .as_ref()
                .is_some_and(|mark| mark.decoded() == (w, h))
        {
            map.keep_mark(&picture, side, level, fallback.clone(), None);
            return fallback;
        }
        let Some((cx, owner)) = self.presentation.borrow().owner.clone() else {
            return fallback.or_else(|| (level >= 1.).then_some(picture));
        };
        let source = Arc::clone(&picture);
        let work = cx
            .background_executor()
            .spawn(async move { make_mark(&source, side, level) });
        let map_ref = Rc::downgrade(&self.map);
        let task = cx.spawn(async move |cx| {
            let Some(copy) = work.await else { return };
            cx.update(|cx| {
                let Some(map) = map_ref.upgrade() else {
                    return;
                };
                let mut map = map.borrow_mut();
                if let Some(mark) = map
                    .faded
                    .get_mut(&key)
                    .filter(|mark| mark.matches(side, level))
                {
                    if let Some(old) = mark.copy.replace(copy) {
                        map.retired.push(Arc::clone(&old.image));
                    }
                    cx.notify(owner);
                }
            });
        });
        map.keep_mark(&picture, side, level, fallback.clone(), Some(task));
        fallback.or_else(|| (level >= 1.).then_some(picture))
    }

    /// The picture a List row or the active Columns track draws, only while the row's facts are the ones it was made from.
    pub fn lend(&self, listing: usize, row: &RowFacts) -> Option<Arc<Thumbnail>> {
        self.thumbnail(listing)
            .filter(|picture| picture.identity.is(row))
    }

    #[cfg(test)]
    pub(crate) fn seed_ready(&self, row: usize, picture: Arc<Thumbnail>) {
        let mut map = self.map.borrow_mut();
        map.policy = Some(super::Policy {
            mode: Mode::Media,
            usb: false,
            network: false,
            phone: false,
            languages: false,
        });
        map.remember(
            row,
            Slot::Ready {
                file: String::new(),
                picture,
                image: true,
                capped: None,
                redecoding: None,
            },
        );
    }
}

impl Decor for Pictures {
    fn thumbnail(&self, listing: usize) -> Option<Arc<Thumbnail>> {
        let map = self.map.borrow();
        let mode = map.policy.map_or(Mode::Off, |policy| policy.mode);
        match map.slots.get(&listing)? {
            Slot::Ready { picture, image, .. }
                if mode == Mode::Media || (mode == Mode::Images && *image) =>
            {
                Some(Arc::clone(picture))
            }
            _ => None,
        }
    }

    // Mark::for_facts's gate, with each name's slug remembered so a still frame allocates nothing.
    fn language(&self, row: &RowFacts) -> Option<(SharedString, &'static [u8])> {
        let mut map = self.map.borrow_mut();
        if !map.policy.is_some_and(|policy| policy.languages)
            || row.dir
            || crate::row::is_symlink(row.mode)
        {
            return None;
        }
        let language = match map.names.get(row.name.as_str()) {
            Some(language) => *language,
            None => {
                if map.names.len() >= NAMES {
                    map.names.clear();
                }
                let language = Language::for_file(&row.name);
                map.names.insert(row.name.as_str().into(), language);
                language
            }
        };
        language.map(|language| Mark::Language(language).svg())
    }

    fn clip_row(
        &self,
        listing: usize,
        row: Option<&RowFacts>,
    ) -> Option<crate::grid::element::Clip> {
        self.clip.borrow().as_ref()?.clip_row(listing, row)
    }

    fn pictures(&self) -> Option<&Pictures> {
        Some(self)
    }
}
