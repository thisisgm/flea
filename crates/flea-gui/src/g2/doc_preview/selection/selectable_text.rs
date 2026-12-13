use super::{input, Chunk, Selection};
use crate::g2::doc_preview::code::shape::{self, Elide};
use gpui::{
    canvas, point, prelude::*, size, App, Bounds, Context, ElementId, Font, Hsla, IntoElement,
    Pixels, Window,
};

#[derive(Default)]
pub(crate) struct SelectableText {
    selection: Selection,
}

impl SelectableText {
    pub(crate) fn select_all_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selection.all_chunks(window, cx);
        self.selection.arm(window, cx, Self::select_all_text);
        cx.notify();
    }

    pub(crate) fn select_all_in(&self, window: &Window, cx: &mut App) {
        self.selection.all_chunks(window, cx);
    }

    pub(crate) fn arm<V: 'static>(
        &self,
        window: &Window,
        cx: &mut Context<V>,
        select_all: fn(&mut V, &mut Window, &mut Context<V>),
    ) {
        self.selection.arm(window, cx, select_all);
    }

    pub(crate) fn layout(
        &mut self,
        text: &str,
        run: &gpui::GlyphRun,
        band: Bounds<Pixels>,
        clip: Bounds<Pixels>,
    ) {
        let changed = self
            .selection
            .chunks
            .get(&0)
            .is_none_or(|chunk| chunk.raw != text);
        if changed {
            self.selection.clear();
            self.selection
                .chunks
                .insert(0, Chunk::literal(text.to_owned()));
        }
        self.selection.spans.clear();
        self.selection.span(0, 0, run, band, clip);
        if let Some(span) = self.selection.spans.last_mut() {
            span.end_byte = Some(text.len());
        }
    }

    pub(crate) fn draw(
        &self,
        run: &gpui::GlyphRun,
        origin: gpui::Point<Pixels>,
        ink: Hsla,
        window: &mut Window,
        cx: &App,
    ) {
        self.selection.draw(0, run, origin, ink, window, cx);
    }

    pub(crate) fn gestures<V: 'static>(
        cx: &mut Context<V>,
        text: fn(&mut V) -> &mut Self,
        select_all: fn(&mut V, &mut Window, &mut Context<V>),
    ) -> gpui::Div {
        input::selectable(cx, move_selection(text), select_all)
    }
}

fn move_selection<V>(
    text: fn(&mut V) -> &mut SelectableText,
) -> impl Fn(&mut V) -> &mut Selection + Copy {
    move |view| &mut text(view).selection
}

pub(crate) struct TextStyle {
    pub(crate) font: Font,
    pub(crate) size: Pixels,
    pub(crate) line: Pixels,
    pub(crate) ink: Hsla,
}

pub(crate) fn line(
    id: impl Into<ElementId>,
    text: String,
    style: TextStyle,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let state = window.use_keyed_state(id, cx, |_, _| SelectableText::default());
    let laid = state.clone();
    let painted = state.clone();
    let TextStyle {
        font,
        size: font_size,
        line,
        ink,
    } = style;
    state.update(cx, |_, cx| {
        SelectableText::gestures(cx, |view| view, SelectableText::select_all_text)
            .size_full()
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let (_, run) = shape::elided(
                            window,
                            &text,
                            &font,
                            font_size,
                            bounds.size.width,
                            Elide::End,
                        );
                        let metrics = run.line();
                        let baseline = bounds.top()
                            + (line - metrics.ascent - metrics.descent) / 2.
                            + metrics.ascent;
                        let band = Bounds::new(bounds.origin, size(metrics.width, line));
                        laid.update(cx, |view, _| view.layout(&text, &run, band, bounds));
                        (run, point(bounds.left(), window.pixel_snap(baseline)))
                    },
                    move |_, (run, at), window, cx| {
                        painted.read(cx).draw(&run, at, ink, window, cx)
                    },
                )
                .size_full(),
            )
    })
}
