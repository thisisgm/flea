//! The query's selection, preedit and input-method rectangle share its shaped line.
use super::*;
use crate::path::field::Line;
use crate::strips::query_input::place;
use gpui::ElementInputHandler;
use std::cell::Cell;

/// The end of the last glyph that ends by `limit`, so a clip there never slices a character.
pub(super) fn whole_before(run: &GlyphRun, limit: Pixels) -> Pixels {
    let line = run.line();
    if line.width <= limit {
        return limit;
    }
    let starts = line.runs.iter().flat_map(|run| &run.glyphs);
    starts
        .map(|glyph| glyph.position.x)
        .filter(|x| *x <= limit)
        .fold(px(0.), Pixels::max)
}

#[derive(Default)]
pub struct QueryPaint {
    pub line: Rc<RefCell<Line>>,
    pub bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub input_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub caret: Option<Bounds<Pixels>>,
    pub marked: Option<Bounds<Pixels>>,
    pub selection: Option<Bounds<Pixels>>,
}

impl<R: crate::strips::query_input::Route> StripElement<R> {
    pub(super) fn paint_plate(
        &self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &App,
    ) -> crate::controls::Colors {
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let Palette {
            surface,
            foreground,
            ..
        } = self.palette;
        let colors = if self.picker {
            crate::controls::Colors::for_picker_search(theme, surface, foreground)
        } else {
            crate::controls::Colors::for_theme(theme, surface, foreground)
        };
        let active = self.input.as_ref().map_or(self.words.typing, |(input, _)| {
            window.is_window_active() && input.read(cx).focused(window, cx)
        });
        crate::controls::paint_field(
            bounds,
            colors,
            crate::compositor::corner(cx),
            active,
            false,
            window,
        );
        if !self.picker {
            let rule = Bounds::new(
                point(bounds.left(), bounds.bottom() - px(HAIRLINE)),
                size(bounds.size.width, px(HAIRLINE)),
            );
            window.paint_quad(fill(rule, foreground.opacity(RULE_OPACITY)));
        }
        colors
    }

    pub(super) fn prepaint_query(&self, bounds: Bounds<Pixels>, cx: &App) {
        let Some((input, _)) = &self.input else {
            return;
        };
        let input = input.read(cx);
        let entry = input.entry.borrow();
        let mut state = self.state.borrow_mut();
        let Some(prepared) = &state.prepared else {
            return;
        };
        let boxes = prepared.boxes;
        let run = prepared.query.clone();
        // A query wider than its room scrolls inside it instead of running under the count.
        let cut = f32::from(run.line().width) > boxes.query_w + 0.5;
        let height = crate::list::Metrics::for_typeface(&state.typeface).header;
        let scale = height / HEIGHT;
        let draw = &mut state.edit;
        let mut line = draw.line.borrow_mut();
        line.run = Some(run);
        line.right_to_left = crate::path::entry::right_to_left(&entry.text);
        let end = if cut {
            boxes.caret_x + CARET_W * scale
        } else {
            boxes.way_x - GAP * scale
        };
        let text = Bounds::new(
            point(bounds.left() + px(boxes.query_x), bounds.top()),
            size(px((end - boxes.query_x).max(0.)), px(height)),
        );
        let band = Bounds::new(
            point(
                text.left(),
                bounds.top() + px((height - CARET_H * scale) / 2.),
            ),
            size(text.size.width, px(CARET_H * scale)),
        );
        let mut placed = place(
            &mut line,
            &entry,
            band,
            px(CARET_W * scale),
            px(CARET_GAP * scale),
        );
        // A scrolled query starts on a whole character, its caret moving with it.
        let start = line
            .edges()
            .filter(|x| *x >= line.scroll)
            .reduce(Pixels::min)
            .unwrap_or(line.scroll);
        if line.scroll > px(0.) && start > line.scroll {
            for part in [&mut placed.caret, &mut placed.marked, &mut placed.selection]
                .into_iter()
                .flatten()
            {
                part.origin.x -= start - line.scroll;
            }
            line.scroll = start;
        }
        draw.bounds.set(Some(text));
        draw.input_bounds.set(Some(band));
        draw.caret = placed.caret;
        draw.marked = placed.marked;
        draw.selection = placed.selection;
    }

    /// The edited query's drawn extent, from the field's start to its last glyph, preedit or caret, clipped to the field.
    pub(super) fn query_unit(&self, window: &Window, cx: &App) -> Option<Bounds<Pixels>> {
        let (input, _) = self.input.as_ref()?;
        let state = self.state.borrow();
        let draw = &state.edit;
        let bounds = draw.bounds.get()?;
        let line = draw.line.borrow();
        let mut right =
            bounds.left() + line.run.as_ref().map_or(px(0.), |run| run.line().width) - line.scroll;
        if input.read(cx).focused(window, cx) {
            for edge in [draw.caret, draw.marked, draw.selection]
                .into_iter()
                .flatten()
            {
                right = right.max(edge.right());
            }
        }
        let width = (right.min(bounds.right()) - bounds.left()).max(px(0.));
        Some(Bounds::new(bounds.origin, size(width, bounds.size.height)))
    }

    pub(super) fn paint_query(
        &self,
        foreground: Hsla,
        colors: &crate::controls::Colors,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some((input, focus)) = &self.input else {
            return false;
        };
        let input_ref = input.read(cx);
        let active = input_ref.focused(window, cx);
        let session = input_ref.entry.borrow().session();
        let state = self.state.borrow();
        let draw = &state.edit;
        let Some(bounds) = draw.bounds.get() else {
            return false;
        };
        let height = crate::list::Metrics::for_typeface(&state.typeface).header;
        let line = draw.line.borrow();
        if let Some(run) = &line.run {
            let whole = whole_before(run, line.scroll + bounds.size.width) - line.scroll;
            let mask = Bounds::new(bounds.origin, size(whole, bounds.size.height));
            window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
                let paint = |ink, window: &mut Window| {
                    paint_line(
                        run,
                        bounds.left() - line.scroll,
                        bounds.top(),
                        ink,
                        height,
                        window,
                    );
                };
                paint(foreground, window);
                if active && let Some(selection) = draw.selection {
                    crate::path::field::paint_selection(selection, colors, window, paint);
                }
            });
        }
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if active {
                if let Some(marked) = draw.marked {
                    window.paint_quad(fill(marked, foreground));
                }
                if let Some(caret) = draw.caret {
                    window.paint_quad(fill(caret, colors.focus));
                }
            }
        });
        drop(line);
        draw.line.borrow_mut().registered = if active { session } else { None };
        if active {
            window.handle_input(focus, ElementInputHandler::new(bounds, input.clone()), cx);
            crate::strips::query_input::on_press(input.clone(), bounds, window);
            if let Some(session) = session {
                let adapter = input.read(cx);
                R::menu(adapter.owner.clone(), adapter.side, session, bounds, window);
            }
        }
        true
    }
}

impl super::Palette {
    pub fn from_list(list: &crate::list::Palette) -> Self {
        Self {
            surface: list.background,
            foreground: list.foreground,
            muted: list.muted,
            accent: list.accent,
        }
    }
}
