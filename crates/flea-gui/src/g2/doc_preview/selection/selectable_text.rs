use super::{input, Chunk, Selection};
use crate::g2::doc_preview::code::shape::{self, Elide};
use crate::row::filename;
use gpui::{
    canvas, point, prelude::*, size, App, Bounds, Context, ElementId, Font, Hsla, IntoElement,
    LineLayout, Pixels, ShapedGlyphs, Window,
};
use std::{borrow::Cow, rc::Rc};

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
    cut: Option<(usize, usize)>,
    filename_bytes: Option<Rc<FilenameBytes>>,
    filename: bool,
}

// The sanitized offset and raw end of each removed control.
pub(super) struct FilenameBytes(Vec<(usize, usize)>);

impl FilenameBytes {
    fn sanitize(text: &str) -> (Cow<'_, str>, Option<Rc<Self>>) {
        if !text.contains(filename::is_bidi_control) {
            return (Cow::Borrowed(text), None);
        }
        let mut clean = String::with_capacity(text.len());
        let mut removed = Vec::new();
        for (at, ch) in text.char_indices() {
            if filename::is_bidi_control(ch) {
                removed.push((clean.len(), at + ch.len_utf8()));
            } else {
                clean.push(ch);
            }
        }
        (Cow::Owned(clean), Some(Rc::new(Self(removed))))
    }

    pub(super) fn raw(&self, shown: usize) -> usize {
        if shown == 0 {
            return 0;
        }
        let at = self.0.partition_point(|&(clean, _)| clean <= shown);
        self.0[..at]
            .last()
            .map_or(shown, |&(clean, end)| shown + end - clean)
    }

    pub(super) fn shown(&self, raw: usize) -> usize {
        let at = self.0.partition_point(|&(_, end)| end <= raw);
        let removed = self.0[..at].last().map_or(0, |&(clean, end)| end - clean);
        let shown = raw - removed;
        self.0.get(at).map_or(shown, |&(clean, _)| shown.min(clean))
    }
}

fn shaped_filename(
    text: &str,
    font: &Font,
    size: Pixels,
    width: Pixels,
    window: &Window,
) -> (gpui::GlyphRun, Option<(usize, usize)>) {
    let system = window.text_system();
    let (label, run) = filename::fit(text, width, |label| {
        let style = gpui::TextRun {
            len: label.len(),
            font: font.clone(),
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        gpui::GlyphRun::new(system.layout_line(label, size, &[style], None))
    });
    let ellipsis = '\u{2026}';
    let cut = (label != text)
        .then(|| {
            label.match_indices(ellipsis).find_map(|(at, _)| {
                let tail = &label[at + ellipsis.len_utf8()..];
                (text.starts_with(&label[..at]) && text.ends_with(tail))
                    .then_some((at, text.len() - tail.len()))
            })
        })
        .flatten();
    let (_, indices) = filename::display_elided(text, &label, true);
    let line = run.line();
    let mut runs = line.runs.clone();
    for run in &mut runs {
        let mut glyphs = std::mem::take(&mut run.glyphs).into_vec();
        for glyph in &mut glyphs {
            glyph.index = indices.source(glyph.index, label.len());
        }
        run.glyphs = ShapedGlyphs::from_vec(glyphs);
    }
    let run = gpui::GlyphRun::new(std::sync::Arc::new(LineLayout {
        font_size: line.font_size,
        width: line.width,
        ascent: line.ascent,
        descent: line.descent,
        runs,
        len: label.len(),
    }));
    (run, cut)
}

impl SelectableText {
    fn shaped(
        &mut self,
        text: &str,
        font: &Font,
        size: Pixels,
        width: Pixels,
        window: &Window,
        filename: bool,
    ) -> (Rc<gpui::GlyphRun>, Option<(usize, usize)>) {
        if let Some(cached) = &self.shaped {
            if cached.font == *font
                && cached.size == size
                && cached.width == width
                && cached.filename == filename
                && self
                    .selection
                    .chunks
                    .get(&0)
                    .is_some_and(|chunk| chunk.raw == text)
            {
                return (Rc::clone(&cached.run), cached.cut);
            }
        }
        let (clean, filename_bytes) = if filename {
            FilenameBytes::sanitize(text)
        } else {
            (Cow::Borrowed(text), None)
        };
        let (run, cut) = if filename && filename::is_rtl(&clean) {
            shaped_filename(&clean, font, size, width, window)
        } else {
            let (shown, run, _) = shape::elided(window, &clean, font, size, width, Elide::End);
            let cut = (filename_bytes.is_some() && shown.as_str() != clean.as_ref())
                .then(|| (shown.len() - '\u{2026}'.len_utf8(), clean.len()));
            (run, cut)
        };
        let run = Rc::new(run);
        self.shaped = Some(Shaped {
            font: font.clone(),
            size,
            width,
            run: Rc::clone(&run),
            cut,
            filename_bytes,
            filename,
        });
        (run, cut)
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
        self.selection.filename_bytes = self
            .shaped
            .as_ref()
            .and_then(|shaped| shaped.filename_bytes.clone());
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
    line_element(id, text, style, window, cx, false)
}

pub(crate) fn filename_line(
    id: impl Into<ElementId>,
    text: String,
    style: TextStyle,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    line_element(id, text, style, window, cx, true)
}

fn line_element(
    id: impl Into<ElementId>,
    text: String,
    style: TextStyle,
    window: &mut Window,
    cx: &mut App,
    filename: bool,
) -> impl IntoElement {
    let id = id.into();
    #[cfg(test)]
    let capture = cx
        .try_global::<PaintedText>()
        .is_some_and(|probe| id == probe.0);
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
                        let (run, cut) = laid.update(cx, |view, _| {
                            view.shaped(
                                &text,
                                &font,
                                font_size,
                                bounds.size.width,
                                window,
                                filename,
                            )
                        });
                        let metrics = run.line();
                        let baseline = bounds.top()
                            + (line - metrics.ascent - metrics.descent) / 2.
                            + metrics.ascent;
                        let band = Bounds::new(bounds.origin, size(metrics.width, line));
                        laid.update(cx, |view, _| {
                            view.layout(&text, &run, band, bounds);
                            if let Some(span) = view.selection.spans.last_mut() {
                                span.middle_elision = cut;
                            }
                        });
                        (run, point(bounds.left(), window.pixel_snap(baseline)))
                    },
                    move |_, (run, at), window, cx| {
                        painted.read(cx).draw(&run, at, ink, window, cx);
                        #[cfg(test)]
                        if capture {
                            cx.global_mut::<PaintedText>().1 = Some(painted.clone());
                        }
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
        let first = view.shaped(text, &font, size, width, window, false).0;
        let band = Bounds::new(point(gpui::px(0.), gpui::px(0.)), gpui::size(width, size));
        view.layout(text, &first, band, band);
        let second = view.shaped(text, &font, size, width, window, false).0;
        assert!(Rc::ptr_eq(&first, &second));
        let changed = view.shaped(text, &font, size, width * 2., window, false).0;
        assert!(!Rc::ptr_eq(&first, &changed));
    });
}

#[cfg(test)]
pub(crate) struct PaintedText(
    pub(crate) ElementId,
    pub(crate) Option<gpui::Entity<SelectableText>>,
);

#[cfg(test)]
impl gpui::Global for PaintedText {}

#[cfg(test)]
impl SelectableText {
    pub(crate) fn assert_ltr_filename_glyphs_and_source_bytes(&self, raw: &str) {
        use crate::row::filename::tests::glyph_x;

        let shaped = self.shaped.as_ref().expect("the painted text run");
        assert!(shaped.cut.is_none());
        let line = shaped.run.line();
        assert_eq!(line.len, "notestxt.sh".len());
        let positions: Vec<_> = (0..line.len).map(|at| glyph_x(line, at)).collect();
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));

        let band = self.selection.spans[0].bounds;
        for (shown, raw) in [(5, 8), (8, 11)] {
            let at = point(band.left() + positions[shown], band.center().y);
            assert_eq!(self.selection.hit(at).unwrap().byte, raw);
        }
        assert_eq!(self.selection.chunks[&0].raw, raw);
    }
}
