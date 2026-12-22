//! The hero caption's painter: run from the window's overlay, or from the hero itself when it has none.
use super::super::caption::{paint_line, width};
use super::super::now_ms;
use super::EmptyHero;
use gpui::{
    point, size, App, Bounds, Context, Element, ElementId, Entity, Font, GlobalElementId, Hsla,
    InspectorElementId, LayoutId, Pixels, ShapedLine, SharedString, Style, TextRun, TruncateFrom,
    Window,
};

const ELLIPSIS: &str = "\u{2026}";

/// The caption's face as the last render resolved it; the painter shapes the current phrase with it.
#[derive(Clone, PartialEq)]
pub(super) struct Face {
    pub font: Font,
    pub size: Pixels,
    pub line: Pixels,
    pub tracking: Pixels,
    pub color: Hsla,
}

/// One phrase shaped for the slot it was placed in.
pub(super) struct Shaped {
    phrase: usize,
    room: Pixels,
    tracking: Pixels,
    line: ShapedLine,
}

impl Face {
    /// A pane too narrow for the tracked phrase drops the tracking first, then shortens the words.
    fn shape(&self, phrase: usize, text: SharedString, room: Pixels, window: &Window) -> Shaped {
        let run = TextRun {
            len: text.len(),
            font: self.font.clone(),
            color: self.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let system = window.text_system();
        let runs = [run];
        let mut line = system.shape_line(text.clone(), self.size, &runs, None);
        let mut tracking = self.tracking;
        // Layout snaps the slot to device pixels, which may take up to one pixel off its measured width.
        let limit = room + gpui::px(1.);
        if width(&line, tracking) > limit {
            tracking = Pixels::ZERO;
        }
        if width(&line, tracking) > limit {
            let (text, runs) = system
                .line_wrapper(self.font.clone(), self.size)
                .truncate_line(text, room, ELLIPSIS, &runs, TruncateFrom::End);
            line = system.shape_line(text, self.size, &runs, None);
        }
        Shaped {
            phrase,
            room,
            tracking,
            line,
        }
    }
}

impl EmptyHero {
    /// Swap the caption on the first paint at each beat and arm the next one.
    pub(crate) fn prepare_caption(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_visible() || !self.rotation.visible() {
            self.timer = None;
            return;
        }
        let now = now_ms(self.base, cx);
        self.sync_motion(now, window, cx);
        self.rotation.advance(now);
        let frame = self.rotation.frame(now);
        self.shown_frame = Some(frame);
        if let Some(deadline) = self.rotation.next_deadline() {
            self.arm(deadline, now, window.current_view(), cx);
        }
        let (Some(face), Some((slot, _))) = (self.face.as_ref(), self.place.get()) else {
            return;
        };
        let room = slot.size.width;
        let current = |shaped: &Shaped| shaped.phrase == frame.phrase && shaped.room == room;
        if !self.shaped.as_ref().is_some_and(current) {
            let text = self.phrases.get(frame.phrase).cloned().unwrap_or_default();
            self.shaped = Some(face.shape(frame.phrase, text, room, window));
        }
    }

    /// Paints the prepared caption centred in its slot, inside the pane's clip, and records what it drew.
    pub(crate) fn paint_caption(&self, window: &mut Window) {
        let (Some((slot, mask)), Some(face), Some(shaped)) =
            (self.place.get(), self.face.as_ref(), self.shaped.as_ref())
        else {
            return;
        };
        if !window.is_visible() || !self.rotation.visible() {
            return;
        }
        let (line, tracking) = (&shaped.line, shaped.tracking);
        let wide = width(line, tracking);
        let origin = point(
            window.pixel_snap(slot.center().x - wide / 2.),
            slot.origin.y,
        );
        let color = face.color;
        let bounds = Bounds::new(origin, size(wide, slot.size.height));
        window.with_content_mask(Some(mask), |window| {
            // Mirror only the caption box so glyphs keep their shaped bidi order.
            window.with_unmirrored(bounds, |window| {
                #[cfg(test)]
                if PROBE_LEFT.get() {
                    // A position receipt through the same window transform as the glyphs.
                    window.paint_quad(gpui::fill(
                        Bounds::new(origin, size(gpui::px(1.), face.line)),
                        color,
                    ));
                }
                paint_line(line, origin, face.line, tracking, color, window);
            });
        });
        self.painted.set(
            "caption",
            super::super::observe::Text {
                bounds,
                text: self.phrases.get(shaped.phrase).cloned().unwrap_or_default(),
                implicit_width: f32::from(wide),
                color: face.color,
                font_size: f32::from(face.size),
            },
        );
    }
}

#[cfg(test)]
thread_local! {
    static PROBE_LEFT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
#[path = "hero_rtl_tests.rs"]
mod rtl_tests;

/// A hero with no window overlay paints its own caption after its slot has been placed.
pub(super) struct Layer(pub Entity<EmptyHero>);

impl Element for Layer {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: gpui::Position::Absolute,
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0
            .update(cx, |hero, cx| hero.prepare_caption(window, cx));
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.read(cx).paint_caption(window);
    }
}
