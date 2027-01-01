//! Quick Look (pv1): the overlay's state, its ground policy and the card it draws over the listing.
mod act;
mod backdrop;
#[cfg(test)]
pub(crate) use backdrop::{BackdropMode, ResolvedBackdrop};
pub mod bar;
pub mod body;
pub mod button;
mod cache;
pub mod card;
mod catalog;
pub mod chrome;
mod close_chip;
pub mod column;
pub mod decode;
pub mod doc;
mod doc_card;
mod doc_keys;
mod geometry;
pub mod glyph;
mod hold;
mod info;
pub mod jail;
mod lifetime;
pub mod look;
mod media_strip;
pub(crate) mod observations;
pub(crate) mod observed_frames;
pub(crate) mod photo;
pub(crate) mod photo_frames;
mod photo_png;
mod photo_png_first;
pub(crate) mod photo_source;
#[cfg(test)]
mod photo_source_tests;
#[cfg(test)]
mod photo_tests;
mod picture;
mod picture_fit;
mod pinch;
mod pointer;
mod prefetch;
#[cfg(test)]
mod ready_tests;
pub(crate) use prefetch::prefetch_name;
#[cfg(test)]
mod quality_tests;
pub(crate) mod raster;
pub(crate) use flea::preview_resize as resize;
#[cfg(test)]
mod reuse_tests;
mod sample;
pub mod scroller;
pub mod shield;
mod svg;
mod viewport;
pub(crate) mod waiting;

pub use raster::{
    for_path as raster_for_path, run as raster_run, Job as RasterJob, RasterOutcome, RasterRefusal,
    RasterState, Rasterizer,
};

use flea::i18n::I18n;
use flea::ui_logic_preview_core::{
    ground::{Button, Effect, Ground, Pointer},
    keys::{self, Command, PdfCommand, Surface},
    kinds::State,
    rect::{self, Shape},
};
use gpui::{point, px, size, AnyWindowHandle, Bounds, Context, EventEmitter, Pixels, RenderImage};
use scroller::{Axis, Scroll};
use shield::Hand;
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Duration,
};

pub use act::{Event, Hit};
pub(crate) use body::MediaNameBar;
pub use body::{Body, Control, Subject};
pub use doc_keys::Outcome;
pub use look::Look;

/// An open vector picture rasterized for one request size: its path, scale and pixels (#336).
struct SvgPicture {
    path: PathBuf,
    scale: f64,
    size: (u32, u32),
    image: Option<Arc<RenderImage>>,
    refusal: Option<RasterRefusal>,
    quality: crate::preview_quality::Refinement,
    interim: bool,
    profile: Option<backdrop::ContentProfile>,
    identity: Option<photo_source::Identity>,
}

pub struct QuickLook {
    pub(crate) motion: crate::reveal::Reveal,
    held: Option<hold::Held>,
    /// A move from a shown card keeps its surface visible through a swap.
    pub(crate) kept_shown: bool,
    pub(crate) observations: observations::Shared,
    observation_origin: Option<std::time::Instant>,
    observation_frames: std::rc::Rc<std::cell::RefCell<observed_frames::Frames>>,
    observation_feedback: Option<gpui::Subscription>,
    pub(crate) languages: bool,
    pub(crate) i18n: Arc<I18n>,
    pub(crate) look: Option<Look>,
    scale: super::type_scale::TypeScale,
    /// The title bar the window draws itself; the card and its dim stay below it.
    pub(crate) band: Pixels,
    pub(crate) device_scale: f64,
    pub(crate) subject: Option<Subject>,
    chrome_generation: u64,
    pub(super) close_chip_generation: u64,
    info: info::Overlay,
    svg: Option<SvgPicture>,
    /// An animated GIF or WebP's frame clock; the file plays whatever Flea's motion switch says.
    gif: Option<crate::gif_clock::GifClock>,
    trace: Option<crate::preview_trace::Trace>,
    zoom: f64,
    /// The fingers' scale since the current pinch began.
    pinch: Option<f64>,
    /// preview.ctrlZoom: ctrl and the wheel zoom a picture, as they zoom the grid.
    ctrl_zoom: bool,
    /// preview.nameBar: show the header bar over plain pictures, video and audio.
    pub(crate) name_bar: MediaNameBar,
    raster: Option<Rasterizer>,
    raster_latest: Arc<AtomicU64>,
    raster_in_flight: bool,
    #[cfg(test)]
    manual_raster: bool,
    raster_cache: cache::Cache,
    prefetch_latest: Arc<AtomicU64>,
    /// The window the card last drew in; a retired tile is freed there even after the host unmounts.
    window: Option<AnyWindowHandle>,
    /// LATENCY-ATOMIC's hold ran out with the subject's answer still out, so the waiting mark draws.
    waiting_due: bool,
    waiting_hold: Option<gpui::Task<()>>,
    /// The frame that first drew the waiting card; a step to another waiting subject keeps it.
    waiting_since: Option<std::time::Instant>,
    retired: Vec<Arc<RenderImage>>,
    /// Every tile freed from the atlas, so a test can tell a freed interim from a kept one.
    #[cfg(test)]
    pub(crate) retired_ids: Vec<gpui::ImageId>,
    retire_scheduled: bool,
    ground: Ground,
    pub(crate) revealed: bool,
    pub(crate) expanded: bool,
    pub(crate) strip_shown: bool,
    strip_hide_task: Option<gpui::Task<()>>,
    backdrop: backdrop::State,
    pub(crate) focused: Option<Hit>,
    pub(crate) hovered: Option<Hit>,
    pub(crate) pressed: Option<Hit>,
    /// Survives the shield's release so a press taken while hidden cannot activate newly revealed chrome.
    pub(crate) chrome_armed: bool,
    pub(crate) scroll: Scroll,
    diff_widths: viewport::DiffWidths,
    /// The mounted view's notifications: each re-reads its readiness, its page shape and the PDF's opening page.
    doc_watch: Option<gpui::Subscription>,
    /// The view the host takes back as its warm entry, so the close leaves it built.
    pub(crate) kept: Option<gpui::EntityId>,
}

impl EventEmitter<Event> for QuickLook {}

impl QuickLook {
    pub fn new(i18n: Arc<I18n>) -> Self {
        Self {
            motion: Default::default(),
            held: None,
            kept_shown: false,
            kept: None,
            observations: Default::default(),
            observation_origin: None,
            observation_frames: Default::default(),
            observation_feedback: None,
            languages: true,
            i18n,
            look: None,
            scale: Default::default(),
            device_scale: 1.,
            subject: None,
            chrome_generation: 0,
            close_chip_generation: 0,
            info: Default::default(),
            svg: None,
            gif: None,
            trace: None,
            zoom: 1.,
            pinch: None,
            ctrl_zoom: true,
            name_bar: MediaNameBar::Hidden,
            raster: None,
            raster_latest: Arc::new(AtomicU64::new(0)),
            raster_in_flight: false,
            #[cfg(test)]
            manual_raster: false,
            raster_cache: cache::Cache::default(),
            prefetch_latest: Arc::new(AtomicU64::new(0)),
            window: None,
            waiting_due: false,
            band: px(0.),
            waiting_hold: None,
            waiting_since: None,
            retired: Vec::new(),
            #[cfg(test)]
            retired_ids: Vec::new(),
            retire_scheduled: false,
            ground: Ground::default(),
            revealed: false,
            expanded: false,
            strip_shown: false,
            strip_hide_task: None,
            backdrop: backdrop::State::default(),
            focused: None,
            hovered: None,
            pressed: None,
            chrome_armed: false,
            scroll: Scroll::default(),
            diff_widths: viewport::DiffWidths::default(),
            doc_watch: None,
        }
    }

    /// The host's theme roles; until it sets them the card draws from the inherited palette.
    pub fn set_look(&mut self, look: Look, cx: &mut Context<Self>) {
        self.look = Some(look);
        cx.notify();
    }

    /// The roles the card draws with: the host's when it set them, else the theme's inherited roles.
    pub(crate) fn look(&self, style: &gpui::TextStyle, theme: crate::palette::Theme) -> Look {
        self.look.unwrap_or_else(|| Look::of_text(style, theme))
    }

    pub(crate) fn visible(&self) -> bool {
        self.subject.is_some()
    }

    pub fn is_open(&self) -> bool {
        self.subject.is_some()
    }

    pub fn subject(&self) -> Option<&Subject> {
        self.subject.as_ref()
    }

    pub fn is_revealed(&self) -> bool {
        self.revealed
    }

    pub fn focused(&self) -> Option<Hit> {
        self.focused
    }

    pub fn pressed(&self) -> Option<Hit> {
        self.pressed
    }

    pub fn hovered(&self) -> Option<Hit> {
        self.hovered
    }

    pub(crate) fn quality_pixels(&self) -> Option<((u32, u32), bool)> {
        let picture = self.svg.as_ref()?;
        match &picture.quality.requested {
            Some(request) => Some((request.size, picture.quality.ready)),
            None => picture.quality.ready.then_some((picture.size, true)),
        }
    }

    /// Source decodes of the open picture's file, for the decodes-per-open reader.
    pub(crate) fn quality_decodes(&self) -> usize {
        self.svg.as_ref().map_or(0, |picture| {
            crate::preview_quality::reuse::decodes(&picture.path)
        })
    }

    #[doc(hidden)]
    pub fn svg_refused(&self) -> bool {
        self.svg.as_ref().is_some_and(|s| s.refusal.is_some())
    }

    /// An injected rasterizer for #336's tests; unset, the app's SVG renderer runs.
    #[doc(hidden)]
    pub fn set_svg_raster(&mut self, raster: Rasterizer) {
        self.raster_cache.clear();
        self.raster = Some(raster);
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    pub fn set_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        self.expanded = expanded;
        self.clear_hidden_close_focus(cx);
        self.sync_expanded(cx);
        cx.notify();
    }

    pub(super) fn sync_expanded(&self, cx: &mut Context<Self>) {
        if let Some(doc) = self.subject.as_ref().and_then(|s| s.body.doc()).cloned() {
            doc.sync_expanded(self.expanded, cx);
        }
    }

    /// Opens on a subject; revealed is false while the swap still holds the card back.
    pub fn open(&mut self, subject: Subject, revealed: bool, cx: &mut Context<Self>) {
        self.backdrop.cancel_pill();
        self.cancel_prefetch();
        self.chrome_generation = self.chrome_generation.wrapping_add(1);
        self.close_chip_generation = self.close_chip_generation.wrapping_add(1);
        // A move from a shown card stays shown; the old card draws until the new subject reveals.
        let moving = self.held.is_some()
            || self.subject.is_some() && self.revealed && self.content_ready(cx);
        // A view drawn twice in one frame is not held: the same mounted view simply redraws.
        let same_view = self
            .subject
            .as_ref()
            .and_then(|old| old.body.doc())
            .zip(subject.body.doc())
            .is_some_and(|(old, new)| old.id() == new.id());
        self.kept_shown = moving && same_view;
        let card_drawn = !revealed && self.waiting_drawn(cx);
        if moving && !revealed && self.held.is_none() && !same_view {
            self.hold_card(cx);
        }
        let now = self.observation_time(cx);
        self.observations.borrow_mut().opened(now, revealed);
        // A held subject is gone from here; its view closes when the hold lets go.
        let next_uses_code = subject.body.doc().is_some_and(doc::Doc::uses_code);
        let moved = self
            .subject
            .as_ref()
            .and_then(|s| s.body.doc())
            .filter(|old| subject.body.doc().is_none_or(|new| new.id() != old.id()));
        if let Some(old) = moved.cloned() {
            old.close_with(!next_uses_code, cx);
        }
        self.doc_watch = subject.body.doc().map(|doc| doc.observe(cx));
        self.trace = crate::preview_trace::Trace::begin("look", &subject.name);
        self.subject = Some(subject);
        self.sync_expanded(cx);
        // Let go only after the new subject is in place, so a held view it reuses stays open.
        if !moving || revealed || same_view {
            self.release_held(cx);
        }
        self.strip_hide_task = None;
        self.strip_shown = false;
        self.reveal_strip(cx);
        self.arm_waiting(card_drawn, cx);
        self.retire_svg(cx);
        self.zoom = 1.;
        self.pinch = None;
        self.revealed = revealed;
        self.focused = None;
        self.hovered = None;
        self.pressed = None;
        self.chrome_armed = false;
        self.scroll = Scroll::default();
        self.diff_widths = viewport::DiffWidths::default();
        self.reopen_raster(cx);
        cx.notify();
    }

    /// The swap's first whole frame: the card draws.
    pub fn reveal(&mut self, cx: &mut Context<Self>) {
        if !self.waiting(cx) && !self.holds_waiting(cx) {
            self.end_waiting();
            self.observe_reveal(false, cx);
            self.mark_revealed(cx);
        }
    }

    /// The new subject draws from this frame on, and the card a move held is let go in the same frame.
    pub(crate) fn mark_revealed(&mut self, cx: &mut Context<Self>) {
        self.revealed = true;
        self.release_held(cx);
        cx.notify();
    }
}
