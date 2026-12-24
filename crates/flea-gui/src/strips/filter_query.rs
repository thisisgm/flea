//! The filter query shares cached glyphs and caret geometry with its platform adapter.
use super::*;
use crate::strips::query_input::{menu_press, place};
use unicode_segmentation::UnicodeSegmentation;

/// The query's cached glyphs and platform geometry, shared by its painter and input adapter.
#[derive(Default)]
pub(crate) struct QueryLine {
    pub line: Rc<RefCell<crate::path::field::Line>>,
    pub bounds: Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    key: Option<(SharedString, Hsla, Pixels)>,
    face: Option<gpui::Font>,
    scale: u32,
    pub(super) shapings: usize,
    clip: Option<Bounds<Pixels>>,
    dots: Option<gpui::GlyphRun>,
    /// Where the typed text starts and ends when an ellipsis stands for what scrolled out of the clip on that side.
    cuts: [Option<Pixels>; 2],
    /// The standing query cut to its room: the full words, room, size and face it was cut for, then the words that fit.
    fitted: Option<((SharedString, Pixels, Pixels, gpui::Font), SharedString)>,
    pub(crate) marked: Option<Bounds<Pixels>>,
    selected: Option<Bounds<Pixels>>,
}

fn shape(text: &SharedString, size: Pixels, font: &gpui::Font, window: &Window) -> gpui::GlyphRun {
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    gpui::GlyphRun::new(window.text_system().layout_line(text, size, &[run], None))
}

impl QueryLine {
    /// The words a query without a caret draws in `room`: all of them, or the ones that fit and an ellipsis.
    pub(super) fn fit(
        &mut self,
        text: &SharedString,
        room: Pixels,
        size: Pixels,
        font: &gpui::Font,
        window: &Window,
    ) -> SharedString {
        let key = (text.clone(), room, size, font.clone());
        if let Some((held, words)) = &self.fitted
            && *held == key
        {
            return words.clone();
        }
        let fits = |words: &SharedString| shape(words, size, font, window).line().width <= room;
        let words = if fits(text) {
            text.clone()
        } else {
            // Whole candidates are shaped, for joined letters are narrower than the same letters alone.
            let ends: Vec<usize> = text.grapheme_indices(true).map(|(at, _)| at).collect();
            let cut = |end: usize| format!("{}{ELLIPSIS}", text[..end].trim_end()).into();
            let kept = ends.partition_point(|&end| fits(&cut(end)));
            cut(kept.checked_sub(1).map_or(0, |last| ends[last]))
        };
        self.fitted = Some((key, words.clone()));
        words
    }

    /// The words the last frame shaped, which end in an ellipsis when a standing query was cut.
    #[cfg(test)]
    pub(crate) fn words(&self) -> Option<&SharedString> {
        self.key.as_ref().map(|key| &key.0)
    }

    #[cfg(test)]
    pub(crate) fn cuts(&self) -> [Option<Pixels>; 2] {
        self.cuts
    }

    pub(super) fn get(
        &mut self,
        text: &SharedString,
        color: Hsla,
        size: Pixels,
        font: &gpui::Font,
        window: &Window,
    ) -> Pixels {
        let key = (text.clone(), color, size);
        if self.key.as_ref() != Some(&key)
            || self.face.as_ref() != Some(font)
            || self.scale != window.scale_factor().to_bits()
        {
            let mut line = self.line.borrow_mut();
            line.run = Some(Rc::new(shape(text, size, font, window)));
            line.right_to_left = crate::path::entry::right_to_left(text);
            self.dots = Some(shape(&ELLIPSIS.into(), size, font, window));
            self.key = Some(key);
            self.face = Some(font.clone());
            self.scale = window.scale_factor().to_bits();
            self.shapings += 1;
        }
        self.line.borrow().width()
    }

    pub(super) fn place(
        &mut self,
        clip: Bounds<Pixels>,
        band: Bounds<Pixels>,
        width: Pixels,
        gap: Pixels,
        entry: &crate::path::entry::Entry,
    ) -> Option<Bounds<Pixels>> {
        let mut line = self.line.borrow_mut();
        let mut placed = place(&mut line, entry, band, width, gap);
        let dots = self.dots.as_ref().map_or(px(0.), |run| run.line().width);
        let (whole, room) = (line.width(), clip.size.width);
        self.cuts = [None; 2];
        // A clip with no space for two ellipses, the caret and a letter only clips.
        if whole > room && room > dots * 4. {
            let caret = line.entry_caret(entry, entry.cursor()) - line.scroll;
            let over = caret + gap + width - (room - dots);
            let kept = line.scroll;
            if kept > px(0.) && caret < dots {
                line.scroll = (kept - (dots - caret)).max(px(0.));
            } else if whole - kept > room && over > px(0.) {
                line.scroll = kept + over;
            }
            if line.scroll != kept {
                placed = place(&mut line, entry, band, width, gap);
            }
            // The ellipsis stands beside a whole letter, and clear of a caret there; the slack forgives rounding.
            let (scroll, slack) = (line.scroll, px(0.5));
            let edges = line.edges().map(|x| x - scroll);
            let caret = placed.caret.map_or(clip.left(), |caret| caret.right());
            self.cuts = [
                (scroll > px(0.)).then(|| {
                    let fits = edges.clone().filter(|&x| x >= dots - slack);
                    clip.left() + fits.fold(room, |a, b| a.min(b))
                }),
                (whole - scroll > room).then(|| {
                    let fits = edges.clone().filter(|&x| x <= room - dots + slack);
                    (clip.left() + fits.fold(px(0.), |a, b| a.max(b))).max(caret)
                }),
            ];
        }
        drop(line);
        self.bounds.set(Some(band));
        self.clip = Some(clip);
        self.selected = placed.selection;
        self.marked = placed.marked;
        placed.caret
    }

    /// Bounds the paint of a query that takes no typing to its room.
    pub(super) fn stand(&mut self, clip: Bounds<Pixels>) {
        self.clip = Some(clip);
        self.cuts = [None; 2];
    }

    /// The room the typed query owns, from its start to the summary's gap; a right press there opens its text menu.
    pub(crate) fn room(&self) -> Option<Bounds<Pixels>> {
        self.clip
    }

    /// The mirror unit: the drawn line from the field's start with its caret, preedit and selection, clipped to the field.
    pub(super) fn unit(&self, laid: Laid, editing: bool) -> Bounds<Pixels> {
        let whole = laid
            .caret
            .map_or(laid.query, |caret| laid.query.union(&caret));
        let Some(clip) = self.clip.filter(|_| editing) else {
            return whole;
        };
        let line = self.line.borrow();
        let mut right = laid.query.left() + line.width() - line.scroll;
        for edge in [laid.caret, self.marked, self.selected]
            .into_iter()
            .flatten()
        {
            right = right.max(edge.right());
        }
        let width = (right.min(clip.right()) - laid.query.left()).max(px(0.));
        Bounds::new(laid.query.origin, size(width, laid.query.size.height))
    }

    pub(super) fn paint(
        &self,
        laid: Laid,
        palette: &Palette,
        input: Option<&gpui::Entity<crate::g2::listing_filter::input::FilterInput>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let active = input.is_none_or(|input| input.read(cx).focused(window, cx));
        let line = self.line.borrow();
        let clip = self.clip.unwrap_or(laid.query);
        let [start, end] = self.cuts;
        let baseline = |shaped: &gpui::LineLayout, window: &Window| {
            window.pixel_snap(
                laid.query.top()
                    + (laid.query.size.height - shaped.ascent - shaped.descent) / 2.
                    + shaped.ascent,
            )
        };
        let text = |window: &mut Window| {
            if let Some(run) = &line.run {
                let y = baseline(run.line(), window);
                let scroll = if input.is_some() { line.scroll } else { px(0.) };
                let draw = |ink, window: &mut Window| {
                    let _ = window.paint_glyph_run(point(laid.query.left() - scroll, y), run, ink);
                };
                draw(palette.foreground, window);
                if active
                    && input.is_some()
                    && let Some(selected) = self.selected
                {
                    crate::path::field::paint_selection(selected, &palette.controls, window, draw);
                }
            }
            if active
                && input.is_some()
                && let Some(marked) = self.marked
            {
                window.paint_quad(fill(marked, palette.foreground));
            }
        };
        window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
            let kept = Bounds::from_corners(
                point(start.unwrap_or(clip.left()), clip.top()),
                point(end.unwrap_or(clip.right()), clip.bottom()),
            );
            window.with_content_mask(Some(gpui::ContentMask { bounds: kept }), text);
            if let Some(dots) = &self.dots {
                let y = baseline(dots.line(), window);
                let before = start.map(|x| x - dots.line().width);
                for x in [before, end].into_iter().flatten() {
                    let _ = window.paint_glyph_run(point(x, y), dots, palette.foreground);
                }
            }
            if active && let Some(caret) = laid.caret {
                window.paint_quad(fill(caret, palette.controls.focus));
            }
        });
        drop(line);
        if let Some(input) = input {
            let adapter = input.read(cx);
            self.line.borrow_mut().registered = if active {
                adapter.entry.borrow().session()
            } else {
                None
            };
            if active {
                let (owner, side, session) = (
                    adapter.owner.clone(),
                    adapter.side,
                    adapter.entry.borrow().session(),
                );
                if let (Some(shell), Some(room)) = (owner.upgrade(), self.room()) {
                    window.handle_input(
                        &shell.read(cx).focus.clone(),
                        gpui::ElementInputHandler::new(room, input.clone()),
                        cx,
                    );
                    crate::strips::query_input::on_press(
                        input.clone(),
                        laid.query.intersect(&room),
                        window,
                    );
                }
                // The same room Shell::text_line_at reads, so the pane menu and this press never both claim it.
                if let (Some(session), Some(room)) = (session, self.room()) {
                    menu_press(owner, side, session, room, window);
                }
            }
        }
    }
}
