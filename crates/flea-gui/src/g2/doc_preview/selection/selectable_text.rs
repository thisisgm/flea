use super::{input, Chunk, Selection};
use crate::g2::doc_preview::code::shape::{self, Elide};
use gpui::{
    canvas, point, prelude::*, size, App, Bounds, Context, ElementId, Font, Hsla, IntoElement,
    Pixels, Window,
};
use std::rc::Rc;

#[derive(Default)]
pub(crate) struct SelectableText {
    selection: Selection,
    shaped: Option<Shaped>,
}

struct Shaped {
    font: Font,
    size: Pixels,
    width: Pixels,
    run: Rc<gpui::GlyphRun>,
}

impl SelectableText {
    fn shaped(
        &mut self,
        text: &str,
        font: &Font,
        size: Pixels,
        width: Pixels,
        window: &Window,
    ) -> Rc<gpui::GlyphRun> {
        if let Some(cached) = &self.shaped {
            if cached.font == *font
                && cached.size == size
                && cached.width == width
                && self
                    .selection
                    .chunks
                    .get(&0)
                    .is_some_and(|chunk| chunk.raw == text)
            {
                return Rc::clone(&cached.run);
            }
        }
        let (_, run, _) = shape::elided(window, text, font, size, width, Elide::End);
        let run = Rc::new(run);
        self.shaped = Some(Shaped {
            font: font.clone(),
            size,
            width,
            run: Rc::clone(&run),
        });
        run
    }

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
                        let run = laid.update(cx, |view, _| {
                            view.shaped(&text, &font, font_size, bounds.size.width, window)
                        });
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

#[gpui::test]
fn r2_unchanged_selectable_text_repaint_reuses_the_glyph_run(cx: &mut gpui::TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
    cx.update(|window, _| {
        let mut view = SelectableText::default();
        let font = gpui::font("monospace");
        let size = gpui::px(14.);
        let width = gpui::px(35.);
        let text = "Long text to elide";
        let first = view.shaped(text, &font, size, width, window);
        let band = Bounds::new(point(gpui::px(0.), gpui::px(0.)), gpui::size(width, size));
        view.layout(text, &first, band, band);
        let second = view.shaped(text, &font, size, width, window);
        assert!(Rc::ptr_eq(&first, &second));
        let changed = view.shaped(text, &font, size, width * 2., window);
        assert!(!Rc::ptr_eq(&first, &changed));
    });
}
