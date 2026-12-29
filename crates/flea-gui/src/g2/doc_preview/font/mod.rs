//! Quick Look and the preview column display the selected font's own pixels. Only the
//! selectable facts line uses the window's typeface. The file never enters GPUI's font registry.
use super::code::{KindBar, Mark};
use super::markdown::style::hex;
use super::selection::selectable_text::SelectableText;
use flea::i18n::I18n;
use flea::ui_logic_doc_preview::font::{self, Page, Reply};
use flea::ui_logic_doc_preview::refusal::Refusal;
use gpui::{
    prelude::*, px, size, Context, Font, GlyphRun, Hsla, Pixels, Render, RenderImage, Task, Window,
};
use std::{cell::Cell, rc::Rc, sync::Arc};

mod examples;
mod layout;
mod lines;

/// One decoded sample and its pixel size.
pub type Decoded = (Arc<RenderImage>, (u32, u32));

/// The backend's `fontlook` route; its `fontlooked` answer comes back through `FontView::answered`.
pub trait FontHost {
    fn font_look(&self, ask: &font::Ask);
}

/// The theme the samples are drawn in: the foreground on the card's own colour, as hex, so the images carry no box.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub foreground: String,
    pub surface: String,
    pub muted: Hsla,
    /// Omarchy's text size over the stock size, which scales the board's sample sizes and spacing.
    pub size_ratio: f64,
    pub terminal_px: Option<f64>,
}

/// The caption face of the facts line.
#[derive(Clone, Debug, PartialEq)]
pub struct Metrics {
    pub font: Font,
    pub caption: Pixels,
}

impl Theme {
    pub(crate) fn for_face(
        foreground: Hsla,
        surface: Hsla,
        muted: Hsla,
        face: &crate::list::Typeface,
        cx: &gpui::App,
    ) -> Self {
        let size_ratio = cx
            .try_global::<crate::presentation::Fonts>()
            .filter(|fonts| fonts.base > 0)
            .map_or(1., |fonts| {
                f64::from(f32::from(face.base)) / f64::from(fonts.base)
            });
        Self {
            foreground: hex(foreground),
            terminal_px: cx
                .try_global::<crate::presentation::Fonts>()
                .and_then(|fonts| fonts.terminal_px()),
            surface: hex(surface),
            muted,
            size_ratio,
        }
    }
}

impl From<&crate::list::Typeface> for Metrics {
    fn from(face: &crate::list::Typeface) -> Self {
        Self {
            font: face.font.clone(),
            caption: face.caption,
        }
    }
}

/// The decoded sheet for one path.
pub struct Samples {
    pub path: String,
    pub images: Vec<Decoded>,
}

pub struct FontView {
    selection: SelectableText,
    pub page: Page,
    host: Option<Box<dyn FontHost>>,
    pub theme: Theme,
    pub metrics: Metrics,
    editor_radius: Pixels,
    pub mark: Mark,
    pub shown: Option<Samples>,
    released: Vec<Arc<RenderImage>>,
    decode: Option<Task<()>>,
    inks: Option<[Hsla; 6]>,
    examples: examples::Examples,
    visible: bool,
    window_events: Option<[gpui::Subscription; 2]>,
    catalog: Option<Arc<I18n>>,
    facts: Option<(String, Rc<GlyphRun>)>,
    /// The facts line's width and the samples' placement, computed at layout for the pane they were laid out in.
    facts_room: f32,
    placed: Option<((u32, u32, u32), layout::Placed)>,
    pub painted: Cell<usize>,
    pub decoded: usize,
}

impl FontView {
    pub fn new(theme: Theme, metrics: Metrics, mark: Mark, cx: &mut Context<Self>) -> Self {
        cx.on_release(|view, cx| {
            for image in view.take_images() {
                cx.drop_image(image, None);
            }
        })
        .detach();
        FontView {
            selection: SelectableText::default(),
            page: Page::default(),
            host: None,
            theme,
            metrics,
            editor_radius: px(0.),
            mark,
            shown: None,
            released: Vec::new(),
            decode: None,
            inks: None,
            examples: Default::default(),
            visible: true,
            window_events: None,
            catalog: None,
            facts: None,
            facts_room: 0.,
            placed: None,
            painted: Cell::new(0),
            decoded: 0,
        }
    }

    pub fn set_host(&mut self, host: Option<Box<dyn FontHost>>) {
        self.host = host;
    }

    pub(crate) fn set_column(&mut self, column: bool) {
        self.page.column = column;
    }

    pub(crate) fn set_editor_radius(&mut self, radius: Pixels, cx: &mut Context<Self>) {
        if self.editor_radius != radius {
            self.editor_radius = radius;
            cx.notify();
        }
    }

    pub(crate) fn set_inks(&mut self, inks: [Hsla; 6]) {
        if self.inks != Some(inks) {
            self.inks = Some(inks);
            self.page.inks = Some(inks.map(hex));
        }
    }

    pub(crate) fn restyle(
        &mut self,
        theme: Theme,
        metrics: Metrics,
        inks: [Hsla; 6],
        cx: &mut Context<Self>,
    ) {
        if self.theme == theme && self.metrics == metrics && self.inks == Some(inks) {
            return;
        }
        if self.metrics != metrics {
            self.facts = None;
            self.metrics = metrics;
        }
        self.set_inks(inks);
        self.set_theme(theme, cx);
    }

    pub fn set_catalog(&mut self, catalog: Arc<I18n>, cx: &mut Context<Self>) {
        self.catalog = Some(catalog);
        self.selection = SelectableText::default();
        self.facts = None;
        cx.notify();
    }

    pub fn set_subject(&mut self, path: &str, size: u64, cx: &mut Context<Self>) {
        if self.page.path != path || self.page.size != size {
            self.discard(cx);
            self.page.reset_subject(path, size);
        }
        self.selection = SelectableText::default();
        self.facts = None;
        cx.notify();
    }

    fn take_images(&mut self) -> Vec<Arc<RenderImage>> {
        self.clear_examples();
        self.decode = None;
        if let Some(shown) = self.shown.take() {
            self.released
                .extend(shown.images.into_iter().map(|(image, _)| image));
        }
        std::mem::take(&mut self.released)
    }

    // A loading or error body can replace this element without another paint.
    fn discard(&mut self, cx: &mut Context<Self>) {
        for image in self.take_images() {
            cx.defer(move |cx| cx.drop_image(image, None));
        }
    }

    pub fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        self.page.active = active;
        if !active {
            self.examples.pause();
            self.selection = SelectableText::default();
        }
        cx.notify();
    }

    /// A retained column under an overlay can keep its images without running its clock.
    pub(crate) fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible != visible {
            self.visible = visible;
            if !visible {
                self.examples.pause();
                self.selection = SelectableText::default();
            }
            cx.notify();
        }
    }

    /// Keep the old samples until the new sheet lands.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        self.placed = None;
        cx.notify();
    }

    /// Sends the ask the current path, colours and sizes need, at most once per change of any of them.
    pub fn refresh(&mut self, scale: f32) {
        let sizes = font::physical(self.theme.size_ratio, f64::from(scale));
        self.page.code_size = self
            .theme
            .terminal_px
            .map(|px| (px * f64::from(scale)).round().clamp(6., 400.) as u32);
        if let Some(ask) = self
            .page
            .ask(&self.theme.foreground, &self.theme.surface, sizes)
        {
            self.decode = None;
            self.examples.freeze();
            if let Some(host) = &self.host {
                host.font_look(&ask);
            }
        }
    }

    pub(crate) fn owns(&self, id: u64) -> bool {
        id != 0 && ((id == self.page.pending && self.decode.is_none()) || self.examples.owns(id))
    }

    /// Decode each batch off the UI thread, then swap it as a unit. Code errors leave the sheet alone.
    pub fn answered(&mut self, reply: Reply, cx: &mut Context<Self>) {
        if self.examples.owns(reply.id) {
            self.answer_examples(reply, cx);
            return;
        }
        if !self.owns(reply.id) {
            return;
        }
        if !reply.complete_sheet() {
            self.decoded(reply, None, cx);
            return;
        }
        let job = lines::decode(reply.files.clone(), lines::Batch::Sheet, cx);
        self.decode = Some(cx.spawn(async move |this, cx| {
            let images = job.await;
            let _ = this.update(cx, |view, cx| view.decoded(reply, images, cx));
        }));
    }

    fn decoded(&mut self, reply: Reply, images: Option<Vec<Decoded>>, cx: &mut Context<Self>) {
        // A restyle can reveal a file replaced at the same path. Commit the new facts
        // together with their own images, after checking the request is still current.
        if !self.page.answered(reply) {
            return;
        }
        self.decode = None;
        self.selection = SelectableText::default();
        self.facts = None;
        self.placed = None;
        let path = self.page.path.clone();
        match images {
            Some(mut images) => {
                self.clear_examples();
                if images.len() == font::FIRST_SHEET_FILES
                    && let Some(first) = images.pop()
                {
                    self.examples.start(first);
                }
                self.decoded += 1;
                if let Some(old) = self.shown.replace(Samples { path, images }) {
                    self.released
                        .extend(old.images.into_iter().map(|(image, _)| image));
                }
            }
            None => {
                self.page.samples_failed(&path);
                self.discard(cx);
            }
        }
        cx.notify();
    }

    /// The page shows only its own font, whole: the answer landed and the sheet decoded.
    pub fn drawn(&self) -> bool {
        self.page.drawn()
            && self
                .shown
                .as_ref()
                .is_some_and(|shown| shown.path == self.page.path)
    }

    pub fn refusal(&self) -> Option<Refusal> {
        self.page.refusal()
    }

    /// "loading" until the page draws, "font" once it does, or the unsupported sentence.
    pub fn status(&self, i18n: &I18n) -> String {
        match self.refusal().and_then(Refusal::status_key) {
            Some(key) => i18n.tr(key),
            None if self.drawn() => "font".into(),
            None => "loading".into(),
        }
    }

    pub fn fail_sentence(&self, i18n: &I18n) -> Option<String> {
        self.refusal()
            .and_then(Refusal::sentence_key)
            .map(|key| i18n.tr(key))
    }

    /// Quick Look's bar for a font: the type mark, the name and close; no count, no view words.
    pub fn bar(&self, i18n: &I18n) -> KindBar {
        KindBar::new(self.mark.clone(), &self.page.path, None, None, i18n)
    }

    /// The facts line's drawn width, for the probes.
    pub fn facts_width(&self) -> Option<f32> {
        self.facts
            .as_ref()
            .map(|(_, run)| f32::from(run.line().width))
    }

    /// The copyable facts, including any tail elided in a narrow pane.
    pub fn facts_text(&self) -> Option<&str> {
        self.facts.as_ref().map(|(text, _)| text.as_str())
    }

    pub(crate) fn select_all_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.page.active || !self.visible {
            return;
        }
        self.selection.select_all_in(window, cx);
        self.selection.arm(window, cx, Self::select_all_text);
        cx.notify();
    }
}

#[cfg(test)]
mod selection_tests;
